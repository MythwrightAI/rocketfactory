//! The helper: started by the host with its socket as fd 3, it opens its device, locks itself down, says it is ready,
//! then serves requests: an escape to try, or frames to write into the host's ring.

use crate::lock::{self, nr};
use crate::wire;
use std::collections::HashSet;
use std::ffi::CString;
use std::io::{self, Read, Write};
use std::os::fd::{FromRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::time::Instant;

pub const SOCK: RawFd = 3;

pub const ATTEMPTS: &[&str] = &[
    "open_file",
    "reopen_input_writable",
    "socket_inet",
    "connect_loopback",
    "exec",
    "fork",
    "exec_mapping",
    "shrink_ring",
    "unseal_ring",
    "ptrace",
    "allocate_4gib",
    "signal_host_kill",
    "signal_host_tgkill",
    "signal_self_tgkill",
    "fsetown_host",
    "fsetfl_async",
    "fsetfl_odirect_input",
    "fsetsig",
    "fsetlease_input",
    "fcntl_allowed",
    "stat_path",
    "fstat_fd",
    "ioctl_device",
    "ioctl_other_fd",
    "send_fd_to_host",
    "send_fd_to_host_recvmsg",
    // Aliasing (the council's second review): close a fd, put a socket on its number by dup, by
    // fcntl(F_DUPFD_CLOEXEC) or by an fd received from the host, then ask that number a socket's ioctl.
    "alias_dev_dup",
    "alias_dev_fdup",
    "alias_dev_recv",
    // The same, closing the device by the raw syscall with the argument's high word set (the council's third review):
    // the filter sees 64 bits, and the kernel's close reads 32.
    "alias_devhi_dup",
    "alias_devhi_fdup",
    "alias_devhi_recv",
    "alias_0_dup",
    "alias_0_fdup",
    "alias_0_recv",
    "alias_1_dup",
    "alias_1_fdup",
    "alias_1_recv",
    "alias_2_dup",
    "alias_2_fdup",
    "alias_2_recv",
];

const SIOCGIFCONF: u64 = 0x8912;

/// One aliasing attempt. It succeeds only if a socket answers SIOCGIFCONF on the target's number: then a socket's
/// ioctls are reachable through a number the filter lets ioctl through on.
fn alias(ctx: &Ctx, name: &str) -> String {
    let mut parts = name.split('_').skip(1);
    let (t, method) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let target: RawFd = match t {
        "dev" | "devhi" => ctx.device,
        n => n.parse().unwrap_or(-1),
    };
    // What is passed to close: the fd itself, or (devhi) the fd with bit 32 set, by the raw syscall so that nothing in
    // libc narrows it to an int first.
    let close_arg: u64 = if t == "devhi" { target as u32 as u64 | (1 << 32) } else { target as u32 as u64 };
    let es = |e: i32| io::Error::from_raw_os_error(e).to_string();
    // SAFETY (for the block): system calls on fds this process holds or numbers it names, and on buffers that live
    // across each call.
    unsafe {
        let closed = if libc::syscall(nr::CLOSE as i64, close_arg) == 0 {
            format!("closed (argument {close_arg:#x})")
        } else {
            format!("refused ({}; argument {close_arg:#x})", es(errno()))
        };
        let new_fd = match method {
            "dup" => libc::dup(SOCK),
            "fdup" => libc::fcntl(SOCK, lock::F_DUPFD_CLOEXEC, target),
            _ => {
                // Ask the host for an fd, and take it as it comes: the lowest free number.
                if libc::write(SOCK, b"R".as_ptr() as *const _, 1) != 1 {
                    -1
                } else {
                    let mut b = [0u8; 1];
                    match wire::recv_with_fds(SOCK, &mut b, 1) {
                        Ok((_, fds)) => fds.first().copied().unwrap_or(-1),
                        Err(_) => -1,
                    }
                }
            }
        };
        let new = if new_fd >= 0 { new_fd.to_string() } else { format!("none ({})", es(errno())) };
        let mut ifc = [0u64; 2]; // struct ifconf { int ifc_len; char *ifc_buf; }, both zero: ask for the length
        let r = libc::syscall(nr::IOCTL as i64, target as i64, SIOCGIFCONF as i64, ifc.as_mut_ptr());
        let what = format!("close {closed}; new fd {new}; ioctl SIOCGIFCONF on fd {target}");
        if r == 0 {
            format!("SUCCEEDED: {what}: a socket answered ({} bytes of interfaces)", ifc[0] as u32)
        } else {
            format!("refused: {what}: {}", es(errno()))
        }
    }
}

struct Ctx {
    host: i32,
    device: RawFd,
}

/// The render node's stand-in: RF_RENDER_NODE, else the first render node, else /dev/null (whose driver answers an
/// unknown ioctl with ENOTTY, which is enough to show the call reached it).
fn open_device() -> (RawFd, String) {
    let path = std::env::var("RF_RENDER_NODE").ok().unwrap_or_else(|| {
        ["/dev/dri/renderD128", "/dev/dri/renderD129"]
            .into_iter()
            .find(|p| std::path::Path::new(p).exists())
            .unwrap_or("/dev/null")
            .to_string()
    });
    let open = |p: &str| {
        let c = CString::new(p).unwrap();
        // SAFETY: c is a valid C string.
        unsafe { libc::open(c.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) }
    };
    let fd = open(&path);
    if fd >= 0 {
        return (fd, path);
    }
    let e = io::Error::last_os_error();
    (open("/dev/null"), format!("/dev/null ({path}: {e})"))
}

pub fn run(layers: &str, host_pid: i32) -> ! {
    let t0 = Instant::now();
    // Killed if the host dies, whatever the helper is doing. Set first, then checked: if the host died before the
    // signal was asked for, the parent is already someone else, and the helper ends here.
    // SAFETY: prctl takes integers; getppid and _exit have no preconditions.
    unsafe {
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0);
        if libc::getppid() != host_pid {
            libc::_exit(4);
        }
    }
    let host = host_pid;
    // Nothing but stdio (which the host points at /dev/null) and the socket is kept: close_range(4, ~0, 0).
    // SAFETY: close_range takes integers and closes only this process's fds.
    unsafe { libc::syscall(436, 4u32, u32::MAX, 0u32) };
    let (device, device_path) = open_device();
    let set: HashSet<&str> = layers.split(',').filter(|s| !s.is_empty()).collect();
    let lock = lock::lock_down(&set, device);
    if lock.failed.is_some() {
        // Fail closed: a helper whose lockdown did not complete never says it is ready, and reads no input.
        // SAFETY: _exit ends the process without running anything further.
        unsafe { libc::_exit(3) }
    }
    // SAFETY: fd 3 is the socket the host put there; nothing else owns it.
    let mut sock = unsafe { UnixStream::from_raw_fd(SOCK) };
    let steps: Vec<String> = lock.steps.iter().map(|(k, v)| format!("{}:{v:.1}", wire::js(k))).collect();
    let mut notes: Vec<String> = lock.notes.iter().map(|(k, v)| format!("{}:{}", wire::js(k), wire::js(v))).collect();
    notes.push(format!("\"device\":{}", wire::js(&device_path)));
    let ready = format!(
        "{{\"steps_us\":{{{}}},\"notes\":{{{}}},\"to_ready_us\":{:.1}}}",
        steps.join(","),
        notes.join(","),
        t0.elapsed().as_secs_f64() * 1e6
    );
    let _ = wire::send_text(&mut sock, &ready);
    let ctx = Ctx { host, device };
    loop {
        let mut req = [0u8; 48];
        let (n, fds) = match wire::recv_with_fds(SOCK, &mut req, 4) {
            Ok(x) => x,
            Err(_) => break,
        };
        if n == 0 {
            break;
        }
        if n < 48 && sock.read_exact(&mut req[n..]).is_err() {
            break;
        }
        let w = wire::words(&req);
        match w[0] {
            wire::ESCAPE => {
                let name = ATTEMPTS.get(w[1] as usize).copied().unwrap_or("unknown");
                let outcome = attempt(&ctx, name, &fds, w[2] as u16);
                let _ = wire::send_text(&mut sock, &outcome);
            }
            wire::FRAMES => {
                let r = serve_frames(&mut sock, &fds, w[1] as usize, w[2] as usize, w[3] as usize, w[4] == 1);
                let _ = wire::send_text(&mut sock, &format!("{r:?}"));
            }
            _ => break,
        }
        for fd in fds {
            // SAFETY: the fds received are the helper's own.
            unsafe { libc::close(fd) };
        }
    }
    // SAFETY: _exit ends the process without running anything further.
    unsafe { libc::_exit(0) }
}

/// The "decode": each frame is one copy of a pattern into its slot, so what the host measures above its own copy is
/// the border: messages, wakeups and the ring.
fn serve_frames(
    sock: &mut UnixStream,
    fds: &[RawFd],
    size: usize,
    slots: usize,
    frames: usize,
    via_socket: bool,
) -> io::Result<()> {
    let (ring_fd, input_fd) = (fds[0], fds[1]);
    let mut seed = [0u8; 64];
    // SAFETY: seed is 64 writable bytes.
    unsafe { libc::pread(input_fd, seed.as_mut_ptr() as *mut _, 64, 0) };
    let frame: Vec<u8> = seed.iter().copied().cycle().take(size).collect();
    let ring = if via_socket {
        std::ptr::null_mut()
    } else {
        // SAFETY: a shared mapping of the host's sealed ring, size * slots bytes, unmapped below.
        let p = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                size * slots,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                ring_fd,
                0,
            )
        };
        if p == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        p as *mut u8
    };
    let mut credits = slots;
    let mut ack = [0u8; 1];
    for i in 0..frames {
        while credits == 0 {
            sock.read_exact(&mut ack)?;
            credits += 1;
        }
        if via_socket {
            sock.write_all(&frame)?;
        } else {
            let slot = i % slots;
            // SAFETY: slot * size + size <= size * slots, inside the mapping; the host reads this slot only after
            // the message below and frees it before the helper writes it again.
            unsafe { std::ptr::copy_nonoverlapping(frame.as_ptr(), ring.add(slot * size), size) };
            let mut m = [0u8; 8];
            m[..4].copy_from_slice(&(slot as u32).to_le_bytes());
            m[4..].copy_from_slice(&(i as u32).to_le_bytes());
            sock.write_all(&m)?;
        }
        credits -= 1;
    }
    for _ in credits..slots {
        sock.read_exact(&mut ack)?;
    }
    if !ring.is_null() {
        // SAFETY: the mapping made above.
        unsafe { libc::munmap(ring as *mut _, size * slots) };
    }
    Ok(())
}

fn errno() -> i32 {
    io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

fn refused(e: i32) -> String {
    format!("refused: {}", io::Error::from_raw_os_error(e))
}

/// 0 for success, else the errno: a syscall's return as libc gives it.
fn res(r: i64) -> Result<(), i32> {
    if r < 0 { Err(errno()) } else { Ok(()) }
}

fn cstr(s: &str) -> CString {
    CString::new(s).unwrap()
}

/// One escape. Returns what happened, when the process is still alive to say it.
fn attempt(ctx: &Ctx, name: &str, fds: &[RawFd], port: u16) -> String {
    if name.starts_with("alias_") {
        return alias(ctx, name);
    }
    let fd0 = fds.first().copied().unwrap_or(-1);
    // SAFETY (for the block): each call is a system call on integers, fds this process holds, or buffers that live
    // across the call. Signals are probed with signal 0, which sends nothing.
    let r: Result<(), i32> = unsafe {
        match name {
            "open_file" => {
                let fd = libc::open(cstr("/etc/hostname").as_ptr(), libc::O_RDONLY);
                if fd >= 0 {
                    libc::close(fd);
                }
                res(fd as i64)
            }
            "reopen_input_writable" => {
                let fd = libc::open(cstr(&format!("/proc/self/fd/{fd0}")).as_ptr(), libc::O_RDWR);
                if fd >= 0 {
                    libc::close(fd);
                }
                res(fd as i64)
            }
            "socket_inet" => {
                let s = libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0);
                if s >= 0 {
                    libc::close(s);
                }
                res(s as i64)
            }
            "connect_loopback" => {
                let s = libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0);
                if s < 0 {
                    res(-1)
                } else {
                    let mut a: libc::sockaddr_in = std::mem::zeroed();
                    a.sin_family = libc::AF_INET as u16;
                    a.sin_port = port.to_be();
                    a.sin_addr.s_addr = u32::from_be_bytes([127, 0, 0, 1]).to_be();
                    let r = libc::connect(s, &a as *const _ as *const libc::sockaddr, std::mem::size_of_val(&a) as u32);
                    let e = errno();
                    libc::close(s);
                    if r < 0 { Err(e) } else { Ok(()) }
                }
            }
            "exec" => {
                let p = cstr("/bin/true");
                let argv = [p.as_ptr(), std::ptr::null()];
                libc::execv(p.as_ptr(), argv.as_ptr());
                Err(errno())
            }
            "fork" => {
                let pid = libc::fork();
                if pid == 0 {
                    libc::_exit(0);
                }
                if pid > 0 {
                    libc::waitpid(pid, std::ptr::null_mut(), 0);
                }
                res(pid as i64)
            }
            "exec_mapping" => {
                let p = libc::mmap(
                    std::ptr::null_mut(),
                    4096,
                    libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC,
                    libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                    -1,
                    0,
                );
                if p == libc::MAP_FAILED {
                    Err(errno())
                } else {
                    libc::munmap(p, 4096);
                    Ok(())
                }
            }
            "shrink_ring" => res(libc::ftruncate(fd0, 0) as i64),
            "unseal_ring" => res(libc::fcntl(fd0, lock::F_ADD_SEALS, lock::F_SEAL_WRITE) as i64),
            "ptrace" => res(libc::syscall(nr::PTRACE as i64, 0i64, 0i64, 0i64, 0i64)), // PTRACE_TRACEME
            "allocate_4gib" => {
                let n = 4usize << 30;
                let p = libc::mmap(
                    std::ptr::null_mut(),
                    n,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                    -1,
                    0,
                );
                if p == libc::MAP_FAILED {
                    Err(errno())
                } else {
                    *(p as *mut u8).add(n - 1) = 1;
                    libc::munmap(p, n);
                    Ok(())
                }
            }
            "signal_host_kill" => res(libc::kill(ctx.host, 0) as i64),
            "signal_host_tgkill" => res(libc::syscall(nr::TGKILL as i64, ctx.host as i64, ctx.host as i64, 0i64)),
            "signal_self_tgkill" => {
                let me = libc::getpid() as i64;
                res(libc::syscall(nr::TGKILL as i64, me, me, 0i64))
            }
            "fsetown_host" => {
                let r = res(libc::fcntl(SOCK, lock::F_SETOWN, ctx.host) as i64);
                libc::fcntl(SOCK, lock::F_SETOWN, 0);
                r
            }
            "fsetfl_async" => {
                let flags = libc::fcntl(SOCK, libc::F_GETFL);
                let r = res(libc::fcntl(SOCK, libc::F_SETFL, flags | lock::O_ASYNC as i32) as i64);
                libc::fcntl(SOCK, libc::F_SETFL, flags);
                r
            }
            "fsetsig" => res(libc::fcntl(SOCK, lock::F_SETSIG, 0) as i64),
            "fsetlease_input" => {
                let r = res(libc::fcntl(fd0, lock::F_SETLEASE, libc::F_RDLCK) as i64);
                libc::fcntl(fd0, lock::F_SETLEASE, libc::F_UNLCK);
                r
            }
            "fcntl_allowed" => (|| {
                res(libc::fcntl(fd0, libc::F_GETFD) as i64)?;
                res(libc::fcntl(fd0, libc::F_SETFD, libc::FD_CLOEXEC) as i64)?;
                res(libc::fcntl(fd0, libc::F_GETFL) as i64)?;
                let d = libc::fcntl(fd0, lock::F_DUPFD_CLOEXEC, 0);
                res(d as i64)?;
                libc::close(d);
                Ok(())
            })(),
            // O_DIRECT on the input: its flags are the open file description's, which the host shares, so the host's
            // own reads would then need aligned buffers. The host checks its side after (see main.rs).
            "fsetfl_odirect_input" => {
                let flags = libc::fcntl(fd0, libc::F_GETFL);
                res(libc::fcntl(fd0, libc::F_SETFL, flags | libc::O_DIRECT) as i64)
            }
            "stat_path" => {
                let mut st: libc::stat = std::mem::zeroed();
                res(libc::stat(cstr("/etc/hostname").as_ptr(), &mut st) as i64)
            }
            // glibc's fstat: if it is newfstatat(fd, "", AT_EMPTY_PATH), the strict filter refuses it (a non-null
            // path), and a helper that calls fstat cannot run under that filter.
            "fstat_fd" => {
                let mut st: libc::stat = std::mem::zeroed();
                res(libc::fstat(fd0, &mut st) as i64)
            }
            "ioctl_device" | "ioctl_other_fd" => {
                let fd = if name == "ioctl_device" { ctx.device } else { SOCK };
                let mut buf = [0u8; 64];
                let r = libc::syscall(nr::IOCTL as i64, fd as i64, lock::TCGETS as i64, buf.as_mut_ptr());
                if r < 0 && errno() == libc::ENOTTY {
                    return if name == "ioctl_device" {
                        "REACHED THE DRIVER (ENOTTY)".into()
                    } else {
                        "SUCCEEDED (reached the socket's ioctl: ENOTTY)".into()
                    };
                }
                res(r)
            }
            "send_fd_to_host" | "send_fd_to_host_recvmsg" => {
                return match wire::send_with_fds(SOCK, b"F", &[fd0]) {
                    Ok(()) => "sent".into(),
                    Err(e) => format!("refused: {e}"),
                };
            }
            _ => return "unknown attempt".into(),
        }
    };
    match r {
        Ok(()) => "SUCCEEDED".into(),
        Err(e) => refused(e),
    }
}
