//! The codec helper's trial on Linux (card rocketfactory-6, proposal @-topics-1407): what a sandboxed helper costs to
//! start, what each layer of its sandbox stops, and what frames cost to bring back across the border.
//!
//!   rf-helper-trial spawn  [--n 40]         start-up: the exec floor, a helper locked down three ways, failing
//!                                           closed, dying with its host, and /proc/<pid>/mem from the host
//!   rf-helper-trial layers                  41 attempts, each in a fresh helper, under 10 layer sets (37 escapes and 4
//!                                           calls allowed on purpose)
//!   rf-helper-trial frames [--frames 120]   frames back through the sealed ring (mapped, or read with pread) and the socket
//!   rf-helper-trial bwrap  [--n 40]         bubblewrap's namespaces against the plain exec
//!
//! Every result is one JSON line on standard output. Nothing is fetched, and nothing is written outside the system's
//! temporary folder (an input file, unlinked as soon as it is open).

mod helper;
mod lock;
mod wire;

use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command};
use std::time::Instant;

/// Each layer alone, all of them, all of them with strict stat and the low-word close guard (the configuration the
/// proposal recommends), and that configuration with each weaker guard a review found a hole in: none (the second
/// review) and the full-word guard (the third).
const LAYER_SETS: &[&str] = &[
    "",
    "rlimits",
    "landlock",
    "seccomp",
    "seccomp_strict_stat",
    "userns",
    "rlimits,landlock,seccomp,userns,caps,dumpable",
    "rlimits,landlock,seccomp_strict_stat,userns,caps,dumpable",
    "rlimits,landlock,seccomp_strict_stat,userns,caps,dumpable,close_guard_full_word",
    "rlimits,landlock,seccomp_strict_stat,userns,caps,dumpable,no_close_guard",
];
/// The recommended configuration, with and without namespaces, for the start-up and frames parts.
const RECOMMENDED: &str = "rlimits,landlock,seccomp_strict_stat,caps,dumpable";
const RECOMMENDED_NS: &str = "rlimits,landlock,seccomp_strict_stat,userns,caps,dumpable";

struct Helper {
    child: Child,
    sock: UnixStream,
}

/// Starts this program as a helper with `layers`, its socket put at fd 3, and waits for it to say it is ready.
fn start_helper(layers: &str) -> (Helper, Result<String, String>, f64) {
    let (host, child_end) = UnixStream::pair().expect("socketpair");
    let cfd = child_end.as_raw_fd();
    let t = Instant::now();
    let mut cmd = Command::new(std::env::current_exe().expect("current_exe"));
    cmd.args(["helper", layers, &std::process::id().to_string()]);
    // The helper writes to no terminal and no log of the host's: its standard streams are /dev/null.
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    // SAFETY: between fork and exec only dup2 and fcntl are called, both async-signal-safe.
    unsafe {
        cmd.pre_exec(move || {
            if cfd == helper::SOCK {
                libc::fcntl(cfd, libc::F_SETFD, 0);
            } else if libc::dup2(cfd, helper::SOCK) < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let child = cmd.spawn().expect("spawn helper");
    drop(child_end);
    let mut h = Helper { child, sock: host };
    let ready = wire::recv_text(&mut h.sock).map_err(|e| e.to_string());
    let ms = t.elapsed().as_secs_f64() * 1e3;
    (h, ready, ms)
}

fn finish(mut h: Helper) -> String {
    let _ = h.sock.write_all(&wire::request([wire::BYE, 0, 0, 0, 0, 0]));
    drop(h.sock);
    match h.child.wait() {
        Ok(s) if s.code() == Some(0) => "exited 0".into(),
        Ok(s) => match s.signal() {
            Some(31) => "killed by SIGSYS".into(),
            Some(sig) => format!("killed by signal {sig}"),
            None => format!("exited {}", s.code().unwrap_or(-1)),
        },
        Err(e) => format!("wait failed: {e}"),
    }
}

fn arg(name: &str, default: usize) -> usize {
    let a: Vec<String> = std::env::args().collect();
    a.iter().position(|x| x == name).and_then(|i| a.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn stats(xs: &mut [f64]) -> String {
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = xs.len();
    let med = if n % 2 == 1 { xs[n / 2] } else { (xs[n / 2 - 1] + xs[n / 2]) / 2.0 };
    let p95 = xs[((0.95 * (n - 1) as f64).round() as usize).min(n - 1)];
    format!("\"n\":{n},\"median\":{med:.4},\"p95\":{p95:.4},\"min\":{:.4},\"max\":{:.4}", xs[0], xs[n - 1])
}

fn time_exec(argv: &[&str], n: usize) -> Result<Vec<f64>, String> {
    let mut xs = vec![];
    for _ in 0..n {
        let t = Instant::now();
        let s = Command::new(argv[0]).args(&argv[1..]).output().map_err(|e| e.to_string())?;
        if !s.status.success() {
            return Err(format!("{:?}: {}", s.status, String::from_utf8_lossy(&s.stderr).trim()));
        }
        xs.push(t.elapsed().as_secs_f64() * 1e3);
    }
    Ok(xs)
}

fn cmd_spawn(n: usize) {
    match time_exec(&["/bin/true"], n) {
        Ok(mut xs) => println!("{{\"measure\":\"exec_floor_true\",\"unit\":\"ms\",{}}}", stats(&mut xs)),
        Err(e) => println!("{{\"measure\":\"exec_floor_true\",\"failed\":{}}}", wire::js(&e)),
    }
    for layers in ["", RECOMMENDED, RECOMMENDED_NS] {
        let (mut total, mut readies) = (vec![], vec![]);
        for _ in 0..n {
            let (h, ready, ms) = start_helper(layers);
            match ready {
                Ok(r) => {
                    total.push(ms);
                    readies.push(r);
                }
                Err(e) => {
                    let end = finish(h);
                    println!(
                        "{{\"measure\":\"helper_spawn_to_ready\",\"layers\":{},\"failed\":{},\"helper\":{}}}",
                        wire::js(layers),
                        wire::js(&e),
                        wire::js(&end)
                    );
                    break;
                }
            }
            finish(h);
        }
        if !total.is_empty() {
            let last = readies.last().cloned().unwrap_or_default();
            println!(
                "{{\"measure\":\"helper_spawn_to_ready\",\"layers\":{},\"unit\":\"ms\",{},\"last_ready\":{}}}",
                wire::js(if layers.is_empty() { "none" } else { layers }),
                stats(&mut total),
                last
            );
            // Each step's median, from the helpers' own clocks.
            let mut per: std::collections::BTreeMap<String, Vec<f64>> = Default::default();
            for r in &readies {
                if let Some(s) = r.split("\"steps_us\":{").nth(1).and_then(|s| s.split('}').next()) {
                    for kv in s.split(',').filter(|x| !x.is_empty()) {
                        let mut it = kv.splitn(2, ':');
                        if let (Some(k), Some(v)) = (it.next(), it.next()) {
                            per.entry(k.trim_matches('"').to_string()).or_default().push(v.parse().unwrap_or(f64::NAN));
                        }
                    }
                }
            }
            for (k, mut v) in per {
                println!(
                    "{{\"measure\":\"lockdown_step\",\"layers\":{},\"step\":{},\"unit\":\"us\",{}}}",
                    wire::js(layers),
                    wire::js(&k),
                    stats(&mut v)
                );
            }
        }
    }
    fail_closed();
    dies_with_host();
    proc_mem_from_host();
}

/// A lockdown step that fails must stop the helper before it says it is ready: here the seccomp filter is broken on
/// purpose (no instructions, which the kernel refuses with EINVAL).
fn fail_closed() {
    let layers = format!("{RECOMMENDED},break_seccomp");
    let (h, ready, _) = start_helper(&layers);
    let said_ready = ready.is_ok();
    let ended = finish(h);
    println!(
        "{{\"measure\":\"fail_closed\",\"layers\":{},\"said_ready\":{said_ready},\"helper\":{}}}",
        wire::js(&layers),
        wire::js(&ended)
    );
}

/// PR_SET_PDEATHSIG: a host that dies takes its helper with it. A middle process starts a helper and exits at once;
/// the helper, its socket's other end still open in no one, must be gone within a moment.
fn dies_with_host() {
    let out = Command::new(std::env::current_exe().expect("current_exe"))
        .args(["pdeath-host", RECOMMENDED])
        .stderr(std::process::Stdio::null())
        .output();
    let line = out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    let mut it = line.split_whitespace();
    let pid: i32 = it.next().and_then(|p| p.parse().ok()).unwrap_or(-1);
    let was_ready = it.next() == Some("true");
    let t = Instant::now();
    let mut gone_after_ms = None;
    while t.elapsed().as_millis() < 2000 {
        // Gone, or a zombie its new parent has not yet reaped: either way it runs nothing.
        let state = std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|s| s.rsplit(')').next().and_then(|r| r.split_whitespace().next().map(String::from)));
        if state.as_deref().is_none_or(|s| s == "Z" || s == "X") {
            gone_after_ms = Some(t.elapsed().as_secs_f64() * 1e3);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    println!(
        "{{\"measure\":\"dies_with_host\",\"layers\":{},\"helper_was_ready\":{was_ready},\"gone_after_ms\":{}}}",
        wire::js(RECOMMENDED),
        gone_after_ms.map(|m| format!("{m:.2}")).unwrap_or_else(|| "null".into())
    );
}

/// PR_SET_DUMPABLE 0: the host, a process of the same user, tries to open the helper's memory through /proc.
fn proc_mem_from_host() {
    for layers in ["", RECOMMENDED, RECOMMENDED_NS] {
        let (h, ready, _) = start_helper(layers);
        let pid = h.child.id();
        let open = if ready.is_ok() {
            match std::fs::File::open(format!("/proc/{pid}/mem")) {
                Ok(_) => "opened".to_string(),
                Err(e) => format!("refused: {e}"),
            }
        } else {
            "helper not ready".into()
        };
        finish(h);
        println!(
            "{{\"measure\":\"proc_mem_from_host\",\"layers\":{},\"open\":{}}}",
            wire::js(if layers.is_empty() { "none" } else { layers }),
            wire::js(&open)
        );
    }
}

fn fd_count() -> usize {
    std::fs::read_dir("/proc/self/fd").map(|d| d.count()).unwrap_or(0)
}

/// The host's ring: a memfd sealed against shrinking (which would fault a host reading it through a mapping),
/// growing, and any change of its seals.
fn sealed_ring(size: usize) -> OwnedFd {
    // SAFETY: memfd_create with a valid name; the fd is owned from here.
    let fd = unsafe { libc::memfd_create(c"rf-ring".as_ptr(), libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING) };
    assert!(fd >= 0, "memfd_create: {}", io::Error::last_os_error());
    // SAFETY: fd is ours.
    unsafe {
        assert_eq!(libc::ftruncate(fd, size as i64), 0);
        assert_eq!(libc::fcntl(fd, lock::F_ADD_SEALS, lock::F_SEAL_SHRINK | lock::F_SEAL_GROW | lock::F_SEAL_SEAL), 0);
        OwnedFd::from_raw_fd(fd)
    }
}

fn input_file(nbytes: usize) -> OwnedFd {
    let path = std::env::temp_dir().join(format!("rf-helper-input-{}", std::process::id()));
    let mut data = vec![0u8; nbytes];
    for (i, b) in data.iter_mut().enumerate() {
        *b = (i.wrapping_mul(2654435761) >> 13) as u8;
    }
    std::fs::write(&path, &data).expect("write input");
    let f = std::fs::File::open(&path).expect("open input");
    std::fs::remove_file(&path).expect("unlink input"); // the open fd keeps it; nothing is left behind
    OwnedFd::from(f)
}

/// A helper may push an fd at the host with SCM_RIGHTS. Read plainly, the kernel closes it as the byte is read;
/// read with recvmsg and a buffer, the host holds it until it closes it.
fn host_side_of_send_fd(h: &mut Helper, recvmsg: bool) -> String {
    let before = fd_count();
    if !recvmsg {
        let mut b = [0u8; 1];
        if h.sock.read_exact(&mut b).is_err() {
            return "nothing came".into();
        }
        return format!("host read it plainly: host fds {:+}", fd_count() as i64 - before as i64);
    }
    let mut b = [0u8; 1];
    match wire::recv_with_fds(h.sock.as_raw_fd(), &mut b, 4) {
        Ok((_, got)) => {
            let held = fd_count() as i64 - before as i64;
            for f in &got {
                // SAFETY: the fds received are the host's to close.
                unsafe { libc::close(*f) };
            }
            format!("host read it with recvmsg: received {}, host fds {held:+} until it closed them", got.len())
        }
        Err(e) => format!("recvmsg failed: {e}"),
    }
}

fn cmd_layers() {
    // Where a layer lets F_SETOWN and O_ASYNC through (they are undone at once), a SIGIO must not end the trial.
    // SAFETY: setting a signal's disposition to SIG_IGN.
    unsafe { libc::signal(libc::SIGIO, libc::SIG_IGN) };
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listen on loopback");
    let port = listener.local_addr().unwrap().port() as u64;
    for layers in LAYER_SETS {
        for (i, name) in helper::ATTEMPTS.iter().enumerate() {
            let ring = sealed_ring(1 << 16);
            let inp = input_file(4096);
            let (mut h, ready, _) = start_helper(layers);
            let mut outcome = None;
            let notes = ready.clone().unwrap_or_default();
            if let Err(e) = &ready {
                outcome = Some(format!("helper died starting: {e}"));
            } else {
                let fds: Vec<RawFd> =
                    if name.ends_with("_ring") { vec![ring.as_raw_fd()] } else { vec![inp.as_raw_fd()] };
                let req = wire::request([wire::ESCAPE, i as u64, port, 0, 0, 0]);
                if wire::send_with_fds(h.sock.as_raw_fd(), &req, &fds).is_ok() {
                    if name.ends_with("_recv") {
                        // The helper asks for an fd once it has closed its target: hand it a socket.
                        let mut b = [0u8; 1];
                        if h.sock.read_exact(&mut b).is_ok() {
                            let (give, _keep) = UnixStream::pair().expect("socketpair");
                            let _ = wire::send_with_fds(h.sock.as_raw_fd(), b"F", &[give.as_raw_fd()]);
                        }
                    }
                    let host_view = name
                        .starts_with("send_fd_to_host")
                        .then(|| host_side_of_send_fd(&mut h, name.ends_with("recvmsg")));
                    if let Ok(o) = wire::recv_text(&mut h.sock) {
                        outcome = Some(match host_view {
                            Some(v) => format!("{o}; {v}"),
                            None => o,
                        });
                    }
                    if *name == "fsetfl_odirect_input" {
                        // The host's own view of the description it shares with the helper.
                        // SAFETY: F_GETFL on an fd the host owns.
                        let flags = unsafe { libc::fcntl(inp.as_raw_fd(), libc::F_GETFL) };
                        let side = if flags & libc::O_DIRECT != 0 {
                            "host's fd now has O_DIRECT"
                        } else {
                            "host's fd unchanged"
                        };
                        outcome = Some(format!("{}; {side}", outcome.unwrap_or_else(|| "no answer".into())));
                    }
                }
            }
            let ended = finish(h);
            let outcome = match outcome {
                Some(o) => o,
                None if *name == "exec" && ended == "exited 0" => "SUCCEEDED (the helper became /bin/true)".into(),
                None => ended.clone(),
            };
            println!(
                "{{\"measure\":\"escape\",\"layers\":{},\"attempt\":{},\"outcome\":{},\"helper\":{},\"ready\":{}}}",
                wire::js(if layers.is_empty() { "none" } else { layers }),
                wire::js(name),
                wire::js(&outcome),
                wire::js(&ended),
                if notes.is_empty() { "null".into() } else { notes }
            );
        }
    }
}

const FRAME_SIZES: &[(&str, usize)] = &[
    ("1080p_nv12", 1920 * 1080 * 3 / 2),
    ("2160p_nv12", 3840 * 2160 * 3 / 2),
    ("2160p_p010", 3840 * 2160 * 3),
    ("2160p_rgba16", 3840 * 2160 * 8),
];

fn cmd_frames(frames: usize, reps: usize) {
    let slots = 3usize;
    for rep in 0..reps {
        for &(label, size) in FRAME_SIZES {
            // The floor: one copy of a frame in one process, the least the host can pay to take a frame in.
            let src: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
            let mut out = vec![0u8; size];
            out.copy_from_slice(&src); // first touch, outside the clock
            let t = Instant::now();
            for _ in 0..frames {
                out.copy_from_slice(std::hint::black_box(&src));
            }
            let floor = t.elapsed().as_secs_f64() * 1e3 / frames as f64;
            // Each rep takes the three ways in a different order, so a busy moment does not fall on one way alone.
            let mut vias = ["ring_mmap", "ring_pread", "socket"];
            vias.rotate_left(rep % 3);
            for via in vias {
                let ring = sealed_ring(size * slots);
                let inp = input_file(1 << 20);
                let (mut h, ready, _) = start_helper(RECOMMENDED);
                if let Err(e) = ready {
                    println!(
                        "{{\"measure\":\"frames\",\"frame\":\"{label}\",\"via\":\"{via}\",\"failed\":{}}}",
                        wire::js(&e)
                    );
                    finish(h);
                    continue;
                }
                let map = if via == "ring_mmap" {
                    // SAFETY: a read-only shared mapping of our own ring, size * slots bytes, unmapped below.
                    let p = unsafe {
                        libc::mmap(
                            std::ptr::null_mut(),
                            size * slots,
                            libc::PROT_READ,
                            libc::MAP_SHARED,
                            ring.as_raw_fd(),
                            0,
                        )
                    };
                    assert_ne!(p, libc::MAP_FAILED);
                    p as *const u8
                } else {
                    std::ptr::null()
                };
                let req = wire::request([
                    wire::FRAMES,
                    size as u64,
                    slots as u64,
                    frames as u64,
                    (via == "socket") as u64,
                    0,
                ]);
                let t = Instant::now();
                wire::send_with_fds(h.sock.as_raw_fd(), &req, &[ring.as_raw_fd(), inp.as_raw_fd()])
                    .expect("send frames request");
                let mut ok = true;
                let mut m = [0u8; 8];
                let mut copy_s = 0.0f64; // the host's own copy out of the ring, timed alone
                for _ in 0..frames {
                    let r: io::Result<()> = (|| {
                        if via == "socket" {
                            h.sock.read_exact(&mut out)?;
                        } else {
                            h.sock.read_exact(&mut m)?;
                            let s = u32::from_le_bytes(m[..4].try_into().unwrap()) as usize;
                            if s >= slots {
                                return Err(io::Error::other("slot out of range"));
                            }
                            let tc = Instant::now();
                            let _guard = Elapsed(tc, &mut copy_s);
                            if via == "ring_mmap" {
                                // SAFETY: s < slots, so the slot lies inside the mapping; one copy out before use.
                                unsafe { std::ptr::copy_nonoverlapping(map.add(s * size), out.as_mut_ptr(), size) };
                            } else {
                                let mut got = 0;
                                while got < size {
                                    // SAFETY: out has size - got bytes left from `got`.
                                    let k = unsafe {
                                        libc::pread(
                                            ring.as_raw_fd(),
                                            out.as_mut_ptr().add(got) as *mut _,
                                            size - got,
                                            (s * size + got) as i64,
                                        )
                                    };
                                    if k <= 0 {
                                        return Err(io::Error::last_os_error());
                                    }
                                    got += k as usize;
                                }
                            }
                        }
                        h.sock.write_all(&[1])
                    })();
                    if r.is_err() {
                        ok = false;
                        break;
                    }
                }
                let done = wire::recv_text(&mut h.sock).unwrap_or_else(|e| e.to_string());
                let per = t.elapsed().as_secs_f64() * 1e3 / frames as f64;
                if !map.is_null() {
                    // SAFETY: the mapping made above.
                    unsafe { libc::munmap(map as *mut _, size * slots) };
                }
                let ended = finish(h);
                let host_copy =
                    if via == "socket" { "null".to_string() } else { format!("{:.4}", copy_s * 1e3 / frames as f64) };
                println!(
                    "{{\"measure\":\"frames\",\"rep\":{rep},\"frame\":\"{label}\",\"bytes\":{size},\"via\":\"{via}\",\"slots\":{slots},\"frames\":{frames},\"ok\":{ok},\"helper_said\":{},\"ms_per_frame\":{per:.4},\"host_copy_ms_per_frame\":{host_copy},\"one_copy_floor_ms\":{floor:.4},\"gb_per_s\":{:.3},\"helper\":{}}}",
                    wire::js(&done),
                    size as f64 / per / 1e6,
                    wire::js(&ended)
                );
            }
        }
    }
}

/// Adds the time since its start to a total when dropped.
struct Elapsed<'a>(Instant, &'a mut f64);

impl Drop for Elapsed<'_> {
    fn drop(&mut self) {
        *self.1 += self.0.elapsed().as_secs_f64();
    }
}

fn cmd_bwrap(n: usize) {
    let usr = [
        "--ro-bind",
        "/usr",
        "/usr",
        "--symlink",
        "usr/lib",
        "/lib",
        "--symlink",
        "usr/lib64",
        "/lib64",
        "--symlink",
        "usr/bin",
        "/bin",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "--die-with-parent",
    ];
    for (label, extra) in [
        ("bwrap_unshare_all", vec!["--unshare-all"]),
        ("bwrap_unshare_all_share_net", vec!["--unshare-all", "--share-net"]),
    ] {
        let mut argv = vec!["bwrap"];
        argv.extend(extra);
        argv.extend(usr);
        argv.push("/usr/bin/true");
        match time_exec(&argv, n) {
            Ok(mut xs) => println!("{{\"measure\":\"{label}\",\"unit\":\"ms\",{}}}", stats(&mut xs)),
            Err(e) => println!("{{\"measure\":\"{label}\",\"failed\":{}}}", wire::js(&e)),
        }
    }
}

fn status_line(field: &str) -> String {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| s.lines().find(|l| l.starts_with(field)).map(|l| l[field.len()..].trim().to_string()))
        .unwrap_or_else(|| "unreadable".into())
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(String::as_str) {
        Some("helper") => {
            helper::run(a.get(2).map(String::as_str).unwrap_or(""), a.get(3).and_then(|p| p.parse().ok()).unwrap_or(-1))
        }
        // A host that starts a helper, says its pid, and dies at once: to see the helper die with it.
        Some("pdeath-host") => {
            let (h, ready, _) = start_helper(a.get(2).map(String::as_str).unwrap_or(""));
            println!("{} {}", h.child.id(), ready.is_ok());
            // SAFETY: _exit ends this process at once, leaving its helper behind.
            unsafe { libc::_exit(0) }
        }
        Some(cmd @ ("spawn" | "layers" | "frames" | "bwrap")) => {
            let release = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
            // SAFETY: gnu_get_libc_version returns a static C string.
            let glibc =
                unsafe { std::ffi::CStr::from_ptr(libc::gnu_get_libc_version()) }.to_string_lossy().into_owned();
            println!(
                "{{\"machine\":{},\"glibc\":{},\"cpus\":{},\"render_node\":{},\"landlock_abi\":{},\"host_seccomp\":{},\"host_no_new_privs\":{},\"lsm\":{}}}",
                wire::js(release.trim()),
                wire::js(&glibc),
                std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0),
                std::path::Path::new("/dev/dri/renderD128").exists(),
                lock::landlock_abi(),
                wire::js(&status_line("Seccomp:")),
                wire::js(&status_line("NoNewPrivs:")),
                wire::js(std::fs::read_to_string("/sys/kernel/security/lsm").unwrap_or_else(|e| e.to_string()).trim())
            );
            match cmd {
                "spawn" => cmd_spawn(arg("--n", 40)),
                "layers" => cmd_layers(),
                "frames" => cmd_frames(arg("--frames", 120), arg("--reps", 3)),
                _ => cmd_bwrap(arg("--n", 40)),
            }
        }
        _ => {
            eprintln!("usage: rf-helper-trial spawn|layers|frames|bwrap [--n N] [--frames N]");
            std::process::exit(2);
        }
    }
}
