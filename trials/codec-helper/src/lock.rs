//! The helper's lockdown on x86-64 Linux: rlimits, namespaces, `NO_NEW_PRIVS`, Landlock and a seccomp filter written
//! by hand as classic BPF. Each step is timed by the caller.

use std::collections::HashSet;
use std::io;

/// x86-64 system call numbers (asm/unistd_64.h).
pub mod nr {
    pub const READ: u32 = 0;
    pub const WRITE: u32 = 1;
    pub const OPEN: u32 = 2;
    pub const CLOSE: u32 = 3;
    pub const FSTAT: u32 = 5;
    pub const POLL: u32 = 7;
    pub const LSEEK: u32 = 8;
    pub const MMAP: u32 = 9;
    pub const MPROTECT: u32 = 10;
    pub const MUNMAP: u32 = 11;
    pub const BRK: u32 = 12;
    pub const RT_SIGACTION: u32 = 13;
    pub const RT_SIGPROCMASK: u32 = 14;
    pub const RT_SIGRETURN: u32 = 15;
    pub const IOCTL: u32 = 16;
    pub const PREAD64: u32 = 17;
    pub const SCHED_YIELD: u32 = 24;
    pub const MREMAP: u32 = 25;
    pub const MADVISE: u32 = 28;
    pub const DUP: u32 = 32;
    pub const GETPID: u32 = 39;
    pub const SENDTO: u32 = 44;
    pub const RECVFROM: u32 = 45;
    #[cfg(test)] // killed by the filter, so only its tests name it
    pub const SENDMSG: u32 = 46;
    pub const RECVMSG: u32 = 47;
    pub const EXIT: u32 = 60;
    pub const FCNTL: u32 = 72;
    pub const PTRACE: u32 = 101;
    pub const SIGALTSTACK: u32 = 131;
    pub const GETTID: u32 = 186;
    pub const FUTEX: u32 = 202;
    pub const CLOCK_GETTIME: u32 = 228;
    pub const EXIT_GROUP: u32 = 231;
    pub const TGKILL: u32 = 234;
    pub const OPENAT: u32 = 257;
    pub const NEWFSTATAT: u32 = 262;
    pub const PPOLL: u32 = 271;
    pub const SECCOMP: u32 = 317;
    pub const GETRANDOM: u32 = 318;
    pub const STATX: u32 = 332;
    pub const RSEQ: u32 = 334;
    pub const OPENAT2: u32 = 437;
    pub const LANDLOCK_CREATE_RULESET: u32 = 444;
    pub const LANDLOCK_RESTRICT_SELF: u32 = 446;
}

pub const F_SETOWN: i32 = 8;
pub const F_SETSIG: i32 = 10;
pub const F_SETLEASE: i32 = 1024;
pub const F_DUPFD_CLOEXEC: i32 = 1030;
pub const F_ADD_SEALS: i32 = 1033;
pub const F_GET_SEALS: i32 = 1034;
pub const F_SEAL_SEAL: i32 = 1;
pub const F_SEAL_SHRINK: i32 = 2;
pub const F_SEAL_GROW: i32 = 4;
pub const F_SEAL_WRITE: i32 = 8;
pub const O_ASYNC: u32 = 0o20000;
pub const PROT_EXEC: u32 = 4;
pub const TCGETS: u64 = 0x5401;

const AUDIT_ARCH_X86_64: u32 = 0xC000_003E;
const RET_KILL_PROCESS: u32 = 0x8000_0000;
const RET_ALLOW: u32 = 0x7FFF_0000;
const RET_ERRNO_EPERM: u32 = 0x0005_0000 | 1;
const LD_W_ABS: u16 = 0x20;
const JEQ_K: u16 = 0x15;
const JGE_K: u16 = 0x35;
const JSET_K: u16 = 0x45;
const RET_K: u16 = 0x06;

/// The offset of args[i]'s low word in struct seccomp_data (nr 0, arch 4, ip 8, args from 16).
const fn arg(i: u32) -> u32 {
    16 + 8 * i
}

/// Allowed with any arguments: memory, its own fds, the socket, time, signal returns, exit. `close` is not here: it is
/// allowed on any fd but the device's (see `program`).
pub const ALLOWED: &[u32] = &[
    nr::READ,
    nr::WRITE,
    nr::FSTAT,
    nr::LSEEK,
    nr::PREAD64,
    nr::BRK,
    nr::MUNMAP,
    nr::MREMAP,
    nr::MADVISE,
    nr::RT_SIGACTION,
    nr::RT_SIGPROCMASK,
    nr::RT_SIGRETURN,
    nr::SIGALTSTACK,
    nr::DUP,
    nr::SENDTO,
    nr::RECVFROM,
    // sendmsg is not here: in M1 the helper never sends an fd, so it may not send ancillary data at all. recvmsg is,
    // because the host sends it the input fd.
    nr::RECVMSG,
    nr::POLL,
    nr::PPOLL,
    nr::FUTEX,
    nr::SCHED_YIELD,
    nr::CLOCK_GETTIME,
    nr::GETPID,
    nr::GETTID,
    nr::GETRANDOM,
    nr::RSEQ,
    nr::EXIT,
    nr::EXIT_GROUP,
];
/// Refused with EPERM, so a library probing a path fails rather than dies.
const REFUSED_SOFTLY: &[u32] = &[nr::OPEN, nr::OPENAT, nr::OPENAT2];
/// fcntl commands allowed. F_SETFL is not among them: its flags live on the open file description, which the helper's
/// input fd shares with the host's, so O_DIRECT or O_NONBLOCK set by the helper would change the host's own reads; and
/// O_ASYNC with F_SETOWN would have the kernel signal the host.
const FCNTL_ALLOWED: &[u32] =
    &[libc::F_GETFD as u32, libc::F_SETFD as u32, libc::F_GETFL as u32, F_DUPFD_CLOEXEC as u32, F_GET_SEALS as u32];

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SockFilter {
    code: u16,
    jt: u8,
    jf: u8,
    k: u32,
}

#[repr(C)]
struct SockFprog {
    len: u16,
    filter: *const SockFilter,
}

/// A jump: a count, or a label further on.
#[derive(Clone, Copy)]
enum J {
    N(u8),
    L(&'static str),
}

enum Item {
    I(u16, J, J, u32),
    Label(&'static str),
}

fn ins(code: u16, jt: J, jf: J, k: u32) -> Item {
    Item::I(code, jt, jf, k)
}

fn ret(k: u32) -> Item {
    ins(RET_K, J::N(0), J::N(0), k)
}

fn ld(off: u32) -> Item {
    ins(LD_W_ABS, J::N(0), J::N(0), off)
}

/// Labels become forward jump counts; a jump backwards or past 255 is a bug here, and panics.
fn assemble(items: &[Item]) -> Vec<SockFilter> {
    let mut pos = std::collections::HashMap::new();
    let mut n = 0usize;
    for it in items {
        match it {
            Item::Label(l) => {
                pos.insert(*l, n);
            }
            Item::I(..) => n += 1,
        }
    }
    let mut out = Vec::with_capacity(n);
    for it in items {
        if let Item::I(code, jt, jf, k) = it {
            let i = out.len();
            let rel = |j: &J| match j {
                J::N(c) => *c,
                J::L(l) => {
                    let d = pos[l] as isize - (i as isize + 1);
                    assert!((0..=255).contains(&d), "jump to {l} is backwards or too far ({d})");
                    d as u8
                }
            };
            out.push(SockFilter { code: *code, jt: rel(jt), jf: rel(jf), k: *k });
        }
    }
    out
}

/// args[i] == value, as two 32-bit compares (low word, then high), jumping to `then` or `otherwise`.
fn arg_equals(i: u32, value: u64, then: &'static str, otherwise: &'static str) -> Vec<Item> {
    vec![
        ld(arg(i)),
        ins(JEQ_K, J::N(0), J::L(otherwise), value as u32),
        ld(arg(i) + 4),
        ins(JEQ_K, J::L(then), J::L(otherwise), (value >> 32) as u32),
    ]
}

/// How `close` of the device fd is guarded. The two weaker forms are kept so the matrix can show each one's hole:
/// `None` is the filter the council's second review read; `FullWord` is the guard the third review read, which
/// compared both 32-bit words of the argument, so a high word set slipped past it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CloseGuard {
    None,
    FullWord,
    LowWord,
}

/// What a filter is built with.
#[derive(Clone, Copy)]
pub struct Filter {
    pub pid: u32,
    pub device_fd: Option<i32>,
    pub strict_stat: bool,
    pub close_guard: CloseGuard,
}

/// The filter the proposal describes.
///
/// The invariant that makes `ioctl` on the device's number mean the device: while the device fd is open, no allowed
/// call can put a different file on its number. `dup`, `fcntl(F_DUPFD_CLOEXEC)` and a received `SCM_RIGHTS` fd each
/// take the lowest free number at or above their floor, and the device's number is not free. That holds only while
/// nothing can free or replace the number: `close` on the device fd is refused (`EPERM`, so a clean shutdown that
/// closes it does not die), and `close_range`, `dup2`, `dup3`, `execve` and `execveat` are not allowed at all. The test
/// `nothing_frees_or_replaces_the_device_fd` runs the filter over each of those calls.
///
/// The rule for an argument the kernel reads as 32 bits (an fd, a pid, a command, flags), since seccomp sees all 64:
/// - a rule that **allows** on a match (`ioctl` on the device, `tgkill` at its own pid) compares both words. A set high
///   word then fails to match, and the call is refused or killed, which is safe;
/// - a rule that **refuses** on a match (`close` of the device) compares the low word alone. Compared in full, a set
///   high word would fail to match and be allowed, and the kernel, which reads only the low word, would act on the
///   device. That is the hole the council's third review found;
/// - a test of bits (`O_ASYNC`, `PROT_EXEC`) or a command (`fcntl`) reads the low word, the one the kernel reads.
pub fn program(f: Filter) -> Vec<SockFilter> {
    let Filter { pid, device_fd, strict_stat, close_guard } = f;
    let guarded = close_guard != CloseGuard::None;
    use J::{L, N};
    let mut p = vec![
        ld(4),
        ins(JEQ_K, N(0), L("kill"), AUDIT_ARCH_X86_64),
        ld(0),
        ins(JGE_K, L("kill"), N(0), 0x4000_0000), // the x32 ABI's numbers
    ];
    p.extend(ALLOWED.iter().map(|&n| ins(JEQ_K, L("allow"), N(0), n)));
    p.extend(REFUSED_SOFTLY.iter().map(|&n| ins(JEQ_K, L("errno"), N(0), n)));
    p.extend([nr::MMAP, nr::MPROTECT].map(|n| ins(JEQ_K, L("exec_check"), N(0), n)));
    p.push(ins(JEQ_K, L("tgkill"), N(0), nr::TGKILL));
    p.push(ins(JEQ_K, L("fcntl"), N(0), nr::FCNTL));
    p.push(ins(JEQ_K, L("stat"), N(0), nr::NEWFSTATAT));
    p.push(ins(JEQ_K, L("stat"), N(0), nr::STATX));
    match (device_fd, guarded) {
        (Some(_), true) => p.push(ins(JEQ_K, L("close"), N(0), nr::CLOSE)),
        _ => p.push(ins(JEQ_K, L("allow"), N(0), nr::CLOSE)),
    }
    if device_fd.is_some() {
        p.push(ins(JEQ_K, L("ioctl"), N(0), nr::IOCTL));
    }
    p.push(ret(RET_KILL_PROCESS)); // anything else
    p.push(Item::Label("exec_check"));
    p.push(ld(arg(2)));
    p.push(ins(JSET_K, L("errno"), L("allow"), PROT_EXEC));
    // tgkill(tgid, tid, sig): only at its own process.
    p.push(Item::Label("tgkill"));
    p.extend(arg_equals(0, pid as u64, "allow", "kill"));
    // fcntl(fd, cmd, arg): the listed commands; any other command, F_SETFL among them, EPERM.
    p.push(Item::Label("fcntl"));
    p.push(ld(arg(1)));
    p.extend(FCNTL_ALLOWED.iter().map(|&c| ins(JEQ_K, L("allow"), N(0), c)));
    p.push(ret(RET_ERRNO_EPERM));
    // newfstatat(dirfd, path, ..) and statx(dirfd, path, ..): the path is args[1] in both.
    p.push(Item::Label("stat"));
    if strict_stat {
        p.extend(arg_equals(1, 0, "allow", "errno"));
    } else {
        p.push(ret(RET_ALLOW)); // any path: the accepted leak of metadata
    }
    if let Some(fd) = device_fd {
        p.push(Item::Label("ioctl"));
        p.extend(arg_equals(0, fd as u32 as u64, "allow", "kill"));
        // close(fd): any fd but the device's; the device's is refused, not killed. The kernel's close takes an
        // unsigned int, so the low word alone decides which fd it closes, and the low word alone is compared.
        match close_guard {
            CloseGuard::LowWord => {
                p.push(Item::Label("close"));
                p.push(ld(arg(0)));
                p.push(ins(JEQ_K, L("errno"), L("allow"), fd as u32));
            }
            CloseGuard::FullWord => {
                p.push(Item::Label("close"));
                p.extend(arg_equals(0, fd as u32 as u64, "errno", "allow"));
            }
            CloseGuard::None => {}
        }
    }
    p.push(Item::Label("allow"));
    p.push(ret(RET_ALLOW));
    p.push(Item::Label("errno"));
    p.push(ret(RET_ERRNO_EPERM));
    p.push(Item::Label("kill"));
    p.push(ret(RET_KILL_PROCESS));
    assemble(&p)
}

fn check(r: i64, what: &str) -> io::Result<i64> {
    if r < 0 {
        let e = io::Error::last_os_error();
        Err(io::Error::new(e.kind(), format!("{what}: {e}")))
    } else {
        Ok(r)
    }
}

pub fn no_new_privs() -> io::Result<()> {
    // SAFETY: prctl with PR_SET_NO_NEW_PRIVS takes integers only.
    check(unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } as i64, "prctl(NO_NEW_PRIVS)").map(|_| ())
}

pub fn install_seccomp(prog: &[SockFilter]) -> io::Result<()> {
    let fprog = SockFprog { len: prog.len() as u16, filter: prog.as_ptr() };
    // SAFETY: fprog points at `prog`, which outlives the call; the kernel copies the program.
    let r = unsafe { libc::syscall(nr::SECCOMP as i64, 1i64, 0i64, &fprog as *const SockFprog) };
    check(r, "seccomp(SET_MODE_FILTER)").map(|_| ())
}

pub fn landlock_abi() -> i64 {
    // SAFETY: the version query takes a null attribute and size 0.
    let v = unsafe { libc::syscall(nr::LANDLOCK_CREATE_RULESET as i64, 0usize, 0usize, 1u32) };
    if v < 0 { -(io::Error::last_os_error().raw_os_error().unwrap_or(0) as i64) } else { v }
}

/// Every filesystem right the kernel's ABI knows, handled with no rule: nothing may be opened. TCP bind and connect
/// from ABI 4, abstract sockets and signals from ABI 6.
pub fn install_landlock() -> io::Result<i64> {
    let abi = landlock_abi();
    if abi < 1 {
        return Err(io::Error::from_raw_os_error((-abi) as i32));
    }
    let fs_bits = match abi {
        1 => 13,
        2 => 14,
        3 | 4 => 15,
        _ => 16,
    };
    let attr: [u64; 3] = [(1u64 << fs_bits) - 1, if abi >= 4 { 0b11 } else { 0 }, if abi >= 6 { 0b11 } else { 0 }];
    let size: usize = if abi < 4 {
        8
    } else if abi < 6 {
        16
    } else {
        24
    };
    // SAFETY: attr is at least `size` bytes and lives across the call.
    let fd = check(
        unsafe { libc::syscall(nr::LANDLOCK_CREATE_RULESET as i64, attr.as_ptr(), size, 0u32) },
        "landlock_create_ruleset",
    )?;
    // SAFETY: fd is the ruleset just made; restrict_self takes it and flags 0.
    let r = unsafe { libc::syscall(nr::LANDLOCK_RESTRICT_SELF as i64, fd, 0u32) };
    // SAFETY: fd is ours to close.
    unsafe { libc::close(fd as i32) };
    check(r, "landlock_restrict_self")?;
    Ok(abi)
}

pub fn install_rlimits() -> io::Result<()> {
    let lim: [(libc::__rlimit_resource_t, u64); 7] = [
        (libc::RLIMIT_AS, 2 << 30), // 2 GiB; a hardware decoder's driver may want more (assumed)
        (libc::RLIMIT_NOFILE, 32),
        (libc::RLIMIT_FSIZE, 0), // writes no regular file
        (libc::RLIMIT_NPROC, 0), // forks nothing
        (libc::RLIMIT_CORE, 0),
        (libc::RLIMIT_MEMLOCK, 0),
        (libc::RLIMIT_CPU, 600), // a lifetime backstop; each request's deadline is the host's to keep
    ];
    for (res, v) in lim {
        let mut cur = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        // SAFETY: cur is a valid rlimit to fill.
        unsafe { libc::getrlimit(res, &mut cur) };
        let v = v.min(cur.rlim_max);
        let new = libc::rlimit { rlim_cur: v, rlim_max: v };
        // SAFETY: new is a valid rlimit.
        check(unsafe { libc::setrlimit(res, &new) } as i64, "setrlimit")?;
    }
    Ok(())
}

pub fn install_userns() -> io::Result<()> {
    let flags = libc::CLONE_NEWUSER | libc::CLONE_NEWNET | libc::CLONE_NEWIPC | libc::CLONE_NEWUTS;
    // SAFETY: unshare takes flags; the helper is single-threaded here, as CLONE_NEWUSER needs.
    check(unsafe { libc::unshare(flags) } as i64, "unshare").map(|_| ())
}

/// The effective capabilities, as /proc/self/status says them (read before Landlock, which stops the open).
pub fn cap_eff() -> String {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| s.lines().find(|l| l.starts_with("CapEff:")).map(|l| l[7..].trim().to_string()))
        .unwrap_or_else(|| "unreadable".into())
}

/// Every capability dropped: the bounding set where the process may change it (inside its own user namespace it
/// holds them all, and may), the ambient set, then the effective, permitted and inheritable sets to nothing.
pub fn drop_caps() -> io::Result<()> {
    const PR_CAPBSET_DROP: i32 = 24;
    const PR_CAP_AMBIENT: i32 = 47;
    const PR_CAP_AMBIENT_CLEAR_ALL: u64 = 4;
    const SYS_CAPSET: i64 = 126;
    for cap in 0..64u64 {
        // SAFETY: prctl takes integers; past the last capability it returns EINVAL, and without CAP_SETPCAP EPERM,
        // either of which ends the loop (a process without it holds no capability to lose).
        if unsafe { libc::prctl(PR_CAPBSET_DROP, cap, 0, 0, 0) } != 0 {
            break;
        }
    }
    // SAFETY: prctl takes integers.
    check(unsafe { libc::prctl(PR_CAP_AMBIENT, PR_CAP_AMBIENT_CLEAR_ALL, 0, 0, 0) } as i64, "clear ambient caps")?;
    #[repr(C)]
    struct Header {
        version: u32,
        pid: i32,
    }
    let header = Header { version: 0x2008_0522, pid: 0 }; // _LINUX_CAPABILITY_VERSION_3, this process
    let data = [0u32; 6]; // two struct __user_cap_data_struct, all zero: no capability in any set
    // SAFETY: header and data are the layout capset(2) takes for version 3 and live across the call.
    check(unsafe { libc::syscall(SYS_CAPSET, &header as *const Header, data.as_ptr()) }, "capset")?;
    Ok(())
}

/// Not dumpable: no core, and /proc/<pid> and ptrace closed to other processes of the user (those without
/// CAP_SYS_PTRACE in the helper's user namespace).
pub fn not_dumpable() -> io::Result<()> {
    // SAFETY: prctl with PR_SET_DUMPABLE takes integers only.
    check(unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) } as i64, "prctl(SET_DUMPABLE, 0)").map(|_| ())
}

pub struct Lockdown {
    pub steps: Vec<(&'static str, f64)>,
    pub notes: Vec<(String, String)>,
    /// The first step that failed. The helper then exits before it says it is ready: it fails closed.
    pub failed: Option<String>,
}

/// The lockdown in the order a native helper takes it, each step timed in microseconds.
pub fn lock_down(layers: &HashSet<&str>, device_fd: i32) -> Lockdown {
    let strict = layers.contains("seccomp_strict_stat");
    let seccomp = strict || layers.contains("seccomp");
    let mut order: Vec<&'static str> = vec![];
    for s in ["userns", "caps", "rlimits", "dumpable"] {
        if layers.contains(s) {
            order.push(s);
        }
    }
    if seccomp || layers.contains("landlock") {
        order.push("no_new_privs");
    }
    if layers.contains("landlock") {
        order.push("landlock");
    }
    if seccomp {
        order.push("seccomp");
    }
    let mut out = Lockdown { steps: vec![], notes: vec![], failed: None };
    // The filter is built before the clock: a native helper would build it at compile time.
    let close_guard = if layers.contains("no_close_guard") {
        CloseGuard::None
    } else if layers.contains("close_guard_full_word") {
        CloseGuard::FullWord
    } else {
        CloseGuard::LowWord
    };
    let prog = program(Filter {
        // SAFETY: getpid has no preconditions.
        pid: unsafe { libc::getpid() } as u32,
        device_fd: Some(device_fd),
        strict_stat: strict,
        close_guard,
    });
    // A deliberately broken filter (no instructions), which the kernel refuses with EINVAL: to show the helper fails
    // closed when a step of its lockdown fails.
    let broken = layers.contains("break_seccomp");
    for step in order {
        let t = std::time::Instant::now();
        let r = match step {
            "userns" => install_userns(),
            "caps" => {
                // Read just before the drop: inside a new user namespace the helper holds every capability there.
                out.notes.push(("cap_eff_before_drop".into(), cap_eff()));
                drop_caps().map(|()| {
                    out.notes.push(("cap_eff_after_drop".into(), cap_eff()));
                })
            }
            "rlimits" => install_rlimits(),
            "dumpable" => not_dumpable().map(|()| {
                // SAFETY: PR_GET_DUMPABLE takes no further argument.
                let d = unsafe { libc::prctl(libc::PR_GET_DUMPABLE, 0, 0, 0, 0) };
                out.notes.push(("dumpable".into(), d.to_string()));
            }),
            "no_new_privs" => no_new_privs(),
            "landlock" => install_landlock().map(|abi| {
                out.notes.push(("landlock_abi".into(), abi.to_string()));
            }),
            _ if broken => install_seccomp(&[]),
            _ => install_seccomp(&prog),
        };
        let us = t.elapsed().as_secs_f64() * 1e6;
        out.steps.push((step, us));
        if let Err(e) = r {
            // Fail closed: the first step that fails ends the lockdown, and the helper never says it is ready.
            out.failed = Some(format!("{step}: {e}"));
            return out;
        }
    }
    if seccomp {
        out.notes.push(("seccomp_instructions".into(), prog.len().to_string()));
        out.notes
            .push(("seccomp_stat".into(), if strict { "null path only" } else { "any path (accepted leak)" }.into()));
        out.notes.push(("close_guard".into(), format!("{close_guard:?}")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PID: u32 = 1234;
    const DEVICE: i32 = 5;
    const ALLOW: u32 = RET_ALLOW;
    const EPERM: u32 = RET_ERRNO_EPERM;
    const KILL: u32 = RET_KILL_PROCESS;

    fn recommended() -> Filter {
        Filter { pid: PID, device_fd: Some(DEVICE), strict_stat: true, close_guard: CloseGuard::LowWord }
    }

    /// Runs a classic BPF program the way the kernel does, over one struct seccomp_data (x86-64). Only the
    /// instructions `program` emits are known; any other fails the test.
    fn run(p: &[SockFilter], nr: u32, args: [u64; 6]) -> u32 {
        let mut data = [0u8; 64];
        data[0..4].copy_from_slice(&nr.to_le_bytes());
        data[4..8].copy_from_slice(&AUDIT_ARCH_X86_64.to_le_bytes());
        for (i, a) in args.iter().enumerate() {
            data[16 + 8 * i..24 + 8 * i].copy_from_slice(&a.to_le_bytes());
        }
        let (mut a, mut pc) = (0u32, 0usize);
        loop {
            let SockFilter { code, jt, jf, k } = p[pc];
            pc += 1;
            match code {
                LD_W_ABS => a = u32::from_le_bytes(data[k as usize..k as usize + 4].try_into().unwrap()),
                JEQ_K => pc += if a == k { jt } else { jf } as usize,
                JGE_K => pc += if a >= k { jt } else { jf } as usize,
                JSET_K => pc += if a & k != 0 { jt } else { jf } as usize,
                RET_K => return k,
                _ => panic!("instruction {code:#x} is not one program emits"),
            }
        }
    }

    fn call(p: &[SockFilter], nr: u32, a0: u64, a1: u64, a2: u64) -> u32 {
        run(p, nr, [a0, a1, a2, 0, 0, 0])
    }

    #[test]
    fn the_filter_assembles_and_ends_in_returns() {
        for strict_stat in [false, true] {
            for close_guard in [CloseGuard::None, CloseGuard::FullWord, CloseGuard::LowWord] {
                let p = program(Filter { strict_stat, close_guard, ..recommended() });
                assert!(p.len() < 120, "{} instructions", p.len());
                let last = &p[p.len() - 3..];
                assert_eq!([last[0].k, last[1].k, last[2].k], [ALLOW, EPERM, KILL]);
            }
        }
    }

    /// The invariant behind holding `ioctl` to the device's number. Every call that could free the device's number,
    /// or put another file on it, is refused or killed when aimed at the device fd. A later change that lets one
    /// through (allowing `close_range`, say) fails here, not in the wall.
    #[test]
    fn nothing_frees_or_replaces_the_device_fd() {
        let p = program(recommended());
        let d = DEVICE as u64;
        assert_eq!(call(&p, nr::CLOSE, d, 0, 0), EPERM, "close(device) is refused, not killed");
        assert_eq!(call(&p, nr::CLOSE, 7, 0, 0), ALLOW, "close of any other fd works");
        // The kernel's close reads only the low 32 bits, so whatever the high word holds, a low word that names the
        // device closes the device: each of these must be refused.
        for high in [1u64, 0xFFFF_FFFF, 0x8000_0000] {
            assert_eq!(call(&p, nr::CLOSE, d | (high << 32), 0, 0), EPERM, "close(device | {high:#x} << 32)");
        }
        assert_eq!(call(&p, nr::CLOSE, 7 | (1 << 32), 0, 0), ALLOW, "another fd with a high word set is still not it");
        // close_range, dup2, dup3, execve, execveat: never allowed, whatever their arguments.
        for (name, n) in [("close_range", 436), ("dup2", 33), ("dup3", 292), ("execve", 59), ("execveat", 322)] {
            for (a0, a1) in [(d, d), (0, u32::MAX as u64), (3, d), (d, 0)] {
                assert_eq!(call(&p, n, a0, a1, 0), KILL, "{name}({a0}, {a1}) must be killed");
            }
        }
        // The calls that make a new fd take the lowest free number, so they cannot land on an open device fd.
        assert_eq!(call(&p, nr::DUP, 3, 0, 0), ALLOW);
        assert_eq!(call(&p, nr::FCNTL, 3, F_DUPFD_CLOEXEC as u64, d), ALLOW);
        assert_eq!(call(&p, nr::FCNTL, 3, 0, d), EPERM, "F_DUPFD is not on the list");
        assert_eq!(call(&p, nr::RECVMSG, 3, 0, 0), ALLOW);
        // ioctl: only on the device's number.
        assert_eq!(call(&p, nr::IOCTL, d, 0x8912, 0), ALLOW);
        assert_eq!(call(&p, nr::IOCTL, 3, 0x8912, 0), KILL);
        assert_eq!(call(&p, nr::IOCTL, d | (1 << 32), 0x8912, 0), KILL);
        // No allowed-outright call is one that frees or replaces an fd number.
        for n in [nr::CLOSE, 436, 33, 292, 59, 322] {
            assert!(!ALLOWED.contains(&n), "syscall {n} must not be allowed outright");
        }
    }

    /// The two weaker guards, kept for the matrix, each have the hole a review found. Without a guard (the filter the
    /// second review read), close(device) is allowed. With the full-word guard (the one the third review read), a high
    /// word set slips past it.
    #[test]
    fn the_weaker_guards_have_their_holes() {
        let none = program(Filter { close_guard: CloseGuard::None, ..recommended() });
        assert_eq!(call(&none, nr::CLOSE, DEVICE as u64, 0, 0), ALLOW);
        let full = program(Filter { close_guard: CloseGuard::FullWord, ..recommended() });
        assert_eq!(call(&full, nr::CLOSE, DEVICE as u64, 0, 0), EPERM);
        assert_eq!(call(&full, nr::CLOSE, DEVICE as u64 | (1 << 32), 0, 0), ALLOW, "the third review's bypass");
    }

    /// The 32-bit rule, held over every argument check in the filter: a rule that allows on a match must refuse a set
    /// high word, and a rule that refuses on a match must still refuse with one.
    #[test]
    fn a_set_high_word_never_turns_a_refusal_into_an_allow() {
        let p = program(recommended());
        let hi = 1u64 << 32;
        // Allow-on-match rules: a high word makes them fail to match, which is refused or killed.
        assert_eq!(call(&p, nr::TGKILL, PID as u64 | hi, PID as u64, 0), KILL);
        assert_eq!(call(&p, nr::IOCTL, DEVICE as u64 | hi, 0x8912, 0), KILL);
        // The null-path rule for stat is a 64-bit pointer: a path at an address whose low word is zero (one mmap can
        // give it) must still be refused, so both words are compared.
        assert_eq!(call(&p, nr::STATX, 3, hi, 0), EPERM);
        assert_eq!(call(&p, nr::NEWFSTATAT, 3, hi, 0), EPERM);
        // Refuse-on-match and bit tests: the high word changes nothing.
        assert_eq!(call(&p, nr::CLOSE, DEVICE as u64 | hi, 0, 0), EPERM);
        assert_eq!(call(&p, nr::FCNTL, 3, F_SETOWN as u64 | hi, 1), EPERM);
        assert_eq!(call(&p, nr::FCNTL, 3, libc::F_SETFL as u64 | hi, O_ASYNC as u64 | hi), EPERM);
        assert_eq!(call(&p, nr::MMAP, 0, 4096, PROT_EXEC as u64 | hi), EPERM);
    }

    #[test]
    fn the_signal_routes_and_strict_stat() {
        let p = program(recommended());
        assert_eq!(call(&p, nr::TGKILL, PID as u64, PID as u64, 0), ALLOW);
        assert_eq!(call(&p, nr::TGKILL, 1, 1, 0), KILL);
        assert_eq!(call(&p, 62, PID as u64, 0, 0), KILL, "kill is never allowed");
        for cmd in [F_SETOWN, F_SETSIG, F_SETLEASE, F_ADD_SEALS] {
            assert_eq!(call(&p, nr::FCNTL, 3, cmd as u64, 1), EPERM, "fcntl command {cmd}");
        }
        // F_SETFL is refused whatever its flags: O_ASYNC (a signal route), O_DIRECT (the host's reads), or none.
        assert_eq!(call(&p, nr::FCNTL, 3, libc::F_SETFL as u64, O_ASYNC as u64), EPERM);
        assert_eq!(call(&p, nr::FCNTL, 3, libc::F_SETFL as u64, libc::O_DIRECT as u64), EPERM);
        assert_eq!(call(&p, nr::FCNTL, 3, libc::F_SETFL as u64, 0), EPERM);
        // sendmsg is killed: the helper sends no fd in M1. recvmsg takes the host's input fd.
        assert_eq!(call(&p, nr::SENDMSG, 3, 0, 0), KILL);
        assert_eq!(call(&p, nr::RECVMSG, 3, 0, 0), ALLOW);
        assert_eq!(call(&p, nr::NEWFSTATAT, 0, 0x1000, 0), EPERM, "a path pointer, whatever it points at");
        assert_eq!(call(&p, nr::STATX, 3, 0, 0), ALLOW, "a null path");
        assert_eq!(call(&p, nr::MMAP, 0, 4096, PROT_EXEC as u64), EPERM);
        assert_eq!(call(&p, nr::MMAP, 0, 4096, 3), ALLOW);
    }
}
