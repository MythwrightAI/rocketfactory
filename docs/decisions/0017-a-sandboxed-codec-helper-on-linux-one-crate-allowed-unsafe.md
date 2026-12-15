# 0017: The system's codecs run in a sandboxed helper process on Linux, its own crate allowed `unsafe`, with the dependency ask narrowed to the admitted `libc`

## Status

proposed

## Date

2026-12-15

## Context

Card rocketfactory-6 asks how the system's own media codecs (VA-API on Linux, Media Foundation on Windows,
VideoToolbox on macOS) run without trusting them. AGENTS.md says a codec written in C, or reached through a foreign
interface, is isolated for good. The system's codecs cannot be compiled to WebAssembly, so they run in a helper process
of their own, locked down. The proposal is page @-topics-1407, with its trial in `trials/codec-helper/`. The trial is
a native helper and its host in Rust, with `libc` its one dependency. It is committed with this entry, as it stands,
its results under `results/`; the page is the record of the proposal, and no draft of it is kept beside the trial.

The council approved the page, 3 of 3, after four rounds, each finding measured both ways. The analyst then made a
short pass. What the trial measured, on Linux under WSL2 (kernel 6.6.114, Landlock ABI 3, no render node visible), is
in `trials/codec-helper/results/` and on the experiment rows rocketfactory-experiments-2, -3, -4, -7 and -8:

- **Nothing escapes the recommended set** in the 41 attempts tried, each in a fresh helper. Of them, 37 escape attempts
  are refused (17) or kill the helper (20). Four calls are allowed on purpose: `tgkill` at itself, the `fcntl`
  commands it needs, `fstat`, and `ioctl` on the device fd. This is what was tried, not a proof that nothing else gets
  through.
- **Each hole a review found is closed and measured both ways**: a socket put on the device fd's number after `close`
  (closed by refusing `close` on it, judged on the argument's low word), and `F_SETFL` putting `O_DIRECT` on the
  host's own open file (closed by refusing `F_SETFL`).
- **The lifecycle holds**: a helper whose lockdown fails never says it is ready, a helper dies 1.1 ms after its host,
  the host cannot open the helper's `/proc/<pid>/mem`, and every capability is dropped.
- **A locked-down helper is ready 1.17 ms after it is started** (median of 40), against 0.66 ms to start `/bin/true`.
  The lockdown itself is about 130 µs.
- **A 2160p NV12 frame crosses the socket in 2.9 to 3.3 ms**, a fifth of a frame at 60 fps.

**The owner's word, 2026-12-15**, on card rocketfactory-6: "ill take your recommendations". The helper is approved for
Linux, where it was built and its escape matrix measured. Windows and macOS come back once measured, as cards
rocketfactory-28 and rocketfactory-29.

## Decision

**Scope: Linux.** Everything below is for Linux, measured there. The Windows and macOS columns of @-topics-1407 are
from memory and unmeasured, and decide nothing here.

- **One helper per open media file, and one spare kept warm.** `rocketfactory host` or the command line starts it,
  never a page. A file that takes over its helper sees only its own frames.
- **The helper locks itself down before it reads a byte of input, and fails closed.** Where hardware decoding is
  asked for, it first opens the render node and loads its driver. Then, in order:
  1. user, network, IPC and UTS namespaces, where the kernel allows them;
  2. every capability dropped;
  3. rlimits;
  4. `PR_SET_DUMPABLE` 0;
  5. `NO_NEW_PRIVS`;
  6. Landlock, where present;
  7. the seccomp filter of `trials/codec-helper/src/lock.rs`.

  A step that fails ends the helper before it says it is ready. Namespaces and Landlock are left out only where the
  kernel lacks them.
- **The filter** is an allowlist with arguments checked, everything else killing the process.
  - The rule for 32-bit arguments: a check that allows on a match compares both words, and one that refuses on a
    match (`close` of the device) compares the low word the kernel reads.
  - The invariant behind the `ioctl` rule: while the device fd is open, no allowed call can put another file on its
    number. So `close` on it is refused, and `close_range`, `dup2`, `dup3`, `execve` and `execveat` are never allowed.
  - Both are held by the trial's tests, run in a BPF interpreter, and three mutations show the tests catch what they
    guard.
- **The host starts it** with its socket on fd 0, and stdout and stderr on `/dev/null`. The helper asks for
  `PR_SET_PDEATHSIG` (`SIGKILL`), checks that its parent is still the host, and closes every other fd it inherited
  (`close_range(3, ~0, 0)`). The trial put the socket on fd 3 through `pre_exec`; that is the trial's alone.
- **Input arrives as a read-only fd of a regular file the host opened**, after core's `identify` accepted its first
  bytes. The host opens it `O_NONBLOCK`, checks it with `fstat`, and gives the helper an open file description of its
  own. The helper opens nothing, and every read is `pread`.
- **For media M1, frames come back on the socket**, in the codec's own format (NV12, P010), one byte back for each
  frame. The host treats the helper as hostile: frames are bounded, each read has a deadline, and a header's
  invariants are checked before a byte of it is trusted. The host keeps time, and kills a helper past a request's
  deadline.
- **The operator's FFmpeg is not in M1's helper** (card rocketfactory-30).
- **One more crate is allowed `unsafe`: `rocketfactory-helper`**, role `helper`. This amends decision 0003, which
  forbids `unsafe_code` outside one crate, by name: outside two crates, `rocketfactory-simd` and
  `rocketfactory-helper`. Nothing of 0003 is superseded, so its status stays as it is.
  - What must be `unsafe` whatever is chosen: the system codecs' bindings, and, without safe crates, the lockdown and
    the fd passing (stable std cannot pass an fd). On Linux that is about twenty small blocks on the admitted `libc`,
    each with a `SAFETY` comment, held to `undocumented_unsafe_blocks = "deny"`.
  - `rocketfactory-host` holds every socket. It makes the socket pair, keeps its end, and starts the helper with the
    other as its standard input, all in safe std.
  - `rocketfactory-helper` holds the `unsafe` and no socket of its own. Its library offers the host one call,
    `send_fd`, `sendmsg` with `SCM_RIGHTS` on the pair the host made. Its binary receives with `recvmsg`, locks
    itself down and calls the codec; it never makes, binds, connects or listens on a socket.
- **The gate changes come with the helper crate, not with this entry**, each as @-topics-1407 names it against
  `./check` on main:
  - the one crate allowed `unsafe` becomes a list of two;
  - the helper crate may have lints of its own, with role `helper`, which `ROLES` and AGENTS.md gain;
  - the helper sits in layer 2, on `rocketfactory-core` alone;
  - `gate_wasm` and `gate_wasm_test` leave out role `helper`, which is native only, and `media` takes it only for
    native targets;
  - the sockets gate refuses the raw calls (`libc::socket`, `socketpair`, `connect`, `bind`, `listen`, `accept`,
    `accept4`) outside `rocketfactory-host`, so the helper passes a stricter gate than today's.
- **The dependency ask under decision 0004 is narrowed.** `libc` 0.2.191 is already admitted, through wgpu, for Linux
  and macOS with `default` and `std`. So no new crate comes in. With the owner's word, this lane commits the trial's
  lock, which holds `libc` 0.2.191 alone with the workspace lock's checksum. When the helper crate lands, the root
  `Cargo.toml` declares it (`default-features = false`, `features = ["std"]`), shown unchanged in the lock and its
  features with `cargo tree -e features` in that change.

## Alternatives that lost

- **The codecs in the host's process.** A decoder is where an attack on a media file lands, and a system codec is C
  behind a foreign interface: AGENTS.md walls such code for good.
- **The codecs under wasmtime, as other C is.** A system codec cannot be compiled to WebAssembly; it is the system's.
- **bubblewrap around each helper.** `bwrap --unshare-all` took 5.5 ms to start, against 1.17 ms for a helper that
  locks itself down, and it is a tool every machine would need.
- **Safe crates for the lockdown** (`rustix`, `landlock`, `seccompiler`). They would take the `unsafe` off our hands,
  but none is admitted, and two are in no lockfile here, so they would be fetched. They stay a later card.
- **Frames through a sealed shared ring in M1.** It measured level with the socket (3.29 against 3.31 ms) while no
  decoder writes straight into a slot. It is held in reserve for when one does; `pread` from it was slowest.
- **One helper for all files.** A file that took it over would see every other file's frames.

## Consequences

- **Measured only here**: WSL2's kernel on one shared, busy machine. Bare-metal Linux may differ in the timings,
  though not in the matrix.
- **A real GPU render node is unmeasured.** None is visible on the machine this ran on, and the `ioctl` rule was run on
  `/dev/null` in its place. Whether Mesa's VA-API drivers open files or start threads after `vaInitialize` is the
  largest risk that remains. If they do, the hardware path needs a broker, Landlock rules or a thread rule, measured.
- **The socket path meets media M1, not multi-track 4K60 HDR.** One 2160p P010 frame took 5.9 to 6.5 ms to cross. M2's
  multi-track HDR needs frames passed on the GPU with no copy.
- **A helper's memory, and how many can run at once, are unmeasured**: no codec was loaded.
- **The fd 0 to 2 aliasing row was measured on the trial's layout**, where fd 0 is `/dev/null`, and is to be run
  again when the helper crate puts the socket on fd 0.
- Windows and macOS are cards rocketfactory-28 and rocketfactory-29, each measured before it is decided. The helper's
  protocol becomes a spec section, header invariants first.
- To undo it: nothing ships with this entry but the trial, which can be removed.
