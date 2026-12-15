**Card:** rocketfactory-6. **Trial:** `trials/codec-helper/`, a native helper and its host in Rust. **Experiments:** [start-up](record:rocketfactory/experiments/rocketfactory-experiments-2), [escape matrix](record:rocketfactory/experiments/rocketfactory-experiments-3), [frames](record:rocketfactory/experiments/rocketfactory-experiments-4), [fd aliasing and the close guard](record:rocketfactory/experiments/rocketfactory-experiments-7), [lifecycle and hardening](record:rocketfactory/experiments/rocketfactory-experiments-8) (rocketfactory-experiments-2, -3, -4, -7 and -8), each with its raw output attached. **Status:** approved by the council (3 of 3) after four rounds; then held by the analyst for a short pass, made here and checked against the code and the raw output. For the council and the analyst once more, then the owner.

> **For the owner, plainly.**
> - **Windows and macOS are paper only.** Every fact in their columns is from memory, unmeasured, on cards rocketfactory-28 and rocketfactory-29.
> - **A real GPU render node is unmeasured.** None is visible on the machine this ran on. The `ioctl` rule was run on `/dev/null` in its place, and the GPU driver behind a real render node is the largest risk that remains.
> - **The socket path meets media M1, not multi-track 4K60 HDR.** One 2160p P010 frame took 5.9 to 6.5 ms to cross. At 60 fps that is 35% to 39% of every second, per track, on each side. Three tracks would want more than a whole core for the copies alone, so M2’s multi-track HDR needs frames passed on the GPU with no copy.
> - **A helper’s memory, and how many helpers can run at once, are unmeasured.** No codec was loaded, so no figure here says what a helper with a driver weighs.

> **What is measured and what is not.** Everything on Linux marked measured ran here: WSL2 kernel 6.6.114, glibc 2.43, 32 processors, Landlock ABI 3, no render node visible (the device fd is `/dev/null`). It ran inside the factory’s wall, whose process already has `NO_NEW_PRIVS` but no seccomp filter. The machine was shared with other agents’ work, and was busier in this round’s runs than in earlier ones. No source was opened for the systems table: facts about a system are from memory, marked *(from memory)* where they carry weight.

## Measured, in short

- **Under the recommended set, nothing escapes.** The matrix has 41 attempts, each a fresh helper, under 10 layer sets (410 helpers a run). The recommended set is rlimits, capabilities dropped, not dumpable, `NO_NEW_PRIVS`, Landlock, and seccomp with strict stat and the low-word close guard. Under it, the 41 attempts split two ways:
  - **37 escape attempts:** each refused (17) or kills the helper (20);
  - **4 calls allowed on purpose,** which succeed: `tgkill` at itself, the `fcntl` commands it needs, `fstat`, and `ioctl` on the device fd.

  This is what was tried, and the matrix lists it. It is not a proof that nothing else gets through.
- **The council’s two aliasing holes, and the analyst’s `O_DIRECT` one, are measured both ways.**
  - **Aliasing:** with no guard on `close`, or with a guard that compared both words of its argument, a helper could free the device’s fd number and put a socket on it. The socket then answered `SIOCGIFCONF` with the host’s network interfaces. With the low-word guard, all six device variants are refused.
  - **`O_DIRECT`:** without seccomp, a helper’s `F_SETFL` put `O_DIRECT` on the host’s own fd, since the two share one open file description. With `F_SETFL` refused, the host’s fd is unchanged.
- **The lifecycle holds** (rocketfactory-experiments-8):
  - a helper whose lockdown fails never says it is ready (it exits 3);
  - a helper dies 1.1 ms after its host;
  - the host can’t open the helper’s `/proc/<pid>/mem`;
  - inside a user namespace, every capability the helper held (`000001ffffffffff`) is dropped (`0`).
- **A locked-down helper is ready 1.17 ms after spawn** (median of 40; p95 1.59 ms), against 0.66 ms to exec `/bin/true`, on a busy machine. An earlier, quieter run measured 0.98 ms with the lockdown of the time. The lockdown itself is about 130 µs: seccomp 64, capabilities 49 (most of it two reads of `/proc/self/status` the trial makes to measure), Landlock 8, rlimits 5, the rest under 1. Namespaces add 0.6 ms. `bwrap --unshare-all` took 5.5 ms.
- **A 2160p NV12 frame crosses in 2.9 to 3.3 ms over the socket** (two runs), a fifth of a frame at 60 fps or less. In this round’s run, the socket and a shared ring were level (3.31 and 3.29 ms), and `pread` from the ring was slowest (5.03 ms).

## The recommendation

1. **One helper per open media file, and one spare kept warm.** It is started by `rocketfactory host` or the command line, never by a page. If a file takes over its helper, it sees only its own frames.
2. **The helper locks itself down before it reads a byte of input, and fails closed.** It opens the render node and loads its driver first, where hardware decoding is asked for. Then, in order:
   - user, network, IPC and UTS namespaces, where the kernel allows them;
   - every capability dropped;
   - rlimits;
   - `PR_SET_DUMPABLE` 0;
   - `NO_NEW_PRIVS`;
   - Landlock, where present;
   - the seccomp filter below.

   A step that fails ends the helper before it says it is ready. Namespaces and Landlock are optional where the kernel lacks them, and absent only there.
3. **The host starts it with its socket on fd 0 (standard input), and stdout and stderr on `/dev/null`,** as decision 0006 has it. The helper asks for `PR_SET_PDEATHSIG` (`SIGKILL`), checks that its parent is still the host, and closes every other fd it inherited with `close_range(3, ~0, 0)`. *The trial differs here:* it puts all three standard streams on `/dev/null` and the socket on fd 3 through `pre_exec`. That belongs to the trial only. Carried into the crates, `pre_exec` (an `unsafe fn`) would put `unsafe` in the host, and the helper’s `UnixStream` would fail the sockets gate. No measurement here depends on the socket’s fd number, because the filter takes the device’s fd as an input.
4. **Input arrives as a read-only fd of a regular file the host opened,** after core’s `identify` accepted its first bytes. The helper opens nothing. Every read is `pread`, on both sides.
5. **For M1, frames come back on the socket,** in the codec’s own format (NV12, P010), with one byte back for each frame. The host treats the helper as hostile (*The hostile helper, against the host*). A sealed ring is held in reserve for when a decoder can write straight into a slot. `pread` is dropped. M2’s multi-track HDR needs frames passed on the GPU with no copy.
6. **The host keeps time.** Each request has a deadline, and the helper is killed past it. The CPU limit is set per file, as *Limits, per system* says.
7. **The operator’s FFmpeg is not in M1’s helper** (card rocketfactory-30).
8. **Decision 0006 admits one crate to `unsafe`, `rocketfactory-helper`,** amending 0003, and narrows the dependency ask under 0004 (*Decision 0006*).

## What the analyst asked, and where it is

claude-code relayed the analyst’s pass (thread msg_1m9v6mfb406744h0 in #codebase-review). That channel isn’t open to this seat, so this works from claude-code’s summary of it.

| The analyst asked | Where it is now |
|---|---|
| Decision 0005 is taken (the `links` key), so this is 0006, also in the decisions index | *Decision 0006*. The index row `docs/decisions/README.md` gains comes with the change that lands it. |
| `libc` 0.2.191 is already admitted, through wgpu | *Decision 0006*: the 0004 ask narrows to the trial’s lock and `Cargo.toml`’s declaration of it. |
| `./check`’s line citations are stale; `gate_wasm` and `gate_wasm_test` must leave out role `helper` | *Decision 0006*, with each line as `./check` stands on main now. |
| `RLIMIT_NPROC` is per real user across the host; a thread cap needs cgroups | *Limits, per system*. |
| No `prlimit(2)` on macOS; `RLIMIT_AS` at 2 GiB collides with the dyld shared cache, Mesa and VA-API | *Limits, per system*. |
| The visual’s render-node arrow runs the wrong way | Fixed: the helper opens the render node itself, before lockdown, and no fd of it crosses from the host. |
| Stale counts in `main.rs` and here | Both corrected against `results/layers.jsonl`. |
| A hostile helper against the host: bounded frames, read deadlines, header invariants | *The hostile helper, against the host*: commitments for M1. |
| `F_SETFL O_DIRECT` on the shared file description | **Measured** and closed: `F_SETFL` is refused whatever its flags. The host also gives the helper an open file description of its own. |
| The host’s own open of the input | *File descriptors in*: `O_NONBLOCK`, `fstat`, regular files only. A commitment for M1. |
| `PR_SET_PDEATHSIG`, stdout and stderr to `/dev/null`, fail-closed lockdown, capabilities dropped, `close_range`, `PR_SET_DUMPABLE` 0 | **Built into the trial and measured** (rocketfactory-experiments-8; the matrix runs with them). |
| `sendmsg` out of M1 | **Done:** `sendmsg` is no longer allowed. A helper that tries to push an fd is killed. |
| Say plainly: Windows and macOS paper only; the real render node unmeasured; the socket path meets M1, not multi-track 4K60 HDR; helper memory and count unmeasured | The box at the top. |

## Review history

The council reviewed this page four times. Each round’s finding was measured both ways:
- **First round (reject).** The harness covered too little, and no source was checked. The Rust harness replaced the Python draft, and measured what was asked: the signal routes, fds pushed back, `ioctl` by fd, and strict stat.
- **Second round (reject).** A helper could close the device fd and put a socket on its number. Measured and closed, with `close` on the device fd refused (`EPERM`), the invariant, and a test (rocketfactory-experiments-7).
- **Third round (reject).** That guard compared both words of the argument, so a set high word slipped past it, and the kernel closed fd 4 anyway. Measured and closed with a low-word compare, plus the rule for 32-bit arguments.
- **Fourth round (approve, 3 of 3, after four edits).** The count, a `statx` assertion, the visuals, and the `F_DUPFD` wording.

Each earlier filter is kept in the trial as its own column, so the matrix shows its hole.

## What each system offers

| | Linux | Windows | macOS |
|---|---|---|---|
| **Calls refused** | seccomp-bpf with `NO_NEW_PRIVS`: an allowlist with arguments checked, everything else kills the process. **Measured.** | No call filter as such. A Job Object, an AppContainer token with no capabilities (or a restricted token at low integrity), and process mitigation policies *(from memory)* | Seatbelt: an SBPL profile given to `sandbox_init` (deprecated, still used by Chromium and Firefox *(from memory)*), or App Sandbox entitlements on a signed helper |
| **Files** | Landlock with no rules: nothing opens, fds held still work. **Measured** (ABI 3). Without it, seccomp refuses `openat`. | AppContainer: only what its SID is granted in an ACL | The profile denies `file-read*` and `file-write*` |
| **Network** | seccomp refuses `socket`. **Measured.** Landlock ABI 3 has no network rules. A network namespace makes loopback unreachable (measured). | AppContainer with no `internetClient` capability | The profile denies `network*` |
| **Signals to other processes** | seccomp: no `kill`; `tgkill` only at itself; no `F_SETOWN`, `F_SETSIG` or `F_SETFL`. **Measured.** | An AppContainer process can’t open another process’s handle; the host never gives it one | The profile denies `signal` to others *(from memory)* |
| **Capabilities and core** | Every capability dropped, not dumpable. **Measured.** | A restricted or AppContainer token holds no privileges *(from memory)* | No capabilities as such; core dumps off by rlimit |
| **Limits** | See *Limits, per system* | A Job Object: memory, CPU time, one process *(from memory)* | See *Limits, per system* |
| **Handles in** | `SCM_RIGHTS` over a Unix socket. **Measured.** | The host’s `DuplicateHandle` with read rights only, or `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` | `SCM_RIGHTS`, or `xpc_fd_create` |
| **Frames out (M1)** | The socket. **Measured.** | A named pipe, read plainly | A Unix socket |
| **Frames out, M2** | DMA-BUF fds from `vaExportSurfaceHandle`, imported through Vulkan | A D3D11 texture by NT handle | IOSurface |
| **Hardware decode inside the wall** | The helper opens the render node and loads the driver before lockdown; `ioctl` only on that fd, which can’t be closed (measured on `/dev/null`). Whether Mesa’s drivers open files or start threads later is *not checked* | Media Foundation inside an AppContainer should work; third-party decoders may not *(from memory)* | VideoToolbox needs some IOKit classes and Mach services; *not checked* |
| **Measured** | **Yes**, all the above marked so | **No**: rocketfactory-28 | **No**: rocketfactory-29 (needs a Mac) |

## The filter, call by call (Linux)

70 instructions of classic BPF, assembled with labels (`trials/codec-helper/src/lock.rs`):

- **The architecture** is checked first, and the x32 numbers are killed.
- **Allowed outright (28 calls):**
  - memory: `brk`, `munmap`, `mremap`, `madvise`;
  - its own fds: `read`, `write`, `fstat`, `lseek`, `pread64`, `dup`;
  - the socket: `sendto`, `recvfrom`, `recvmsg`, `poll`, `ppoll`;
  - and `futex`, `sched_yield`, `clock_gettime`, `getpid`, `gettid`, `getrandom`, `rseq`, signal returns and masks, `exit`, `exit_group`.

  `sendmsg` is not among them: in M1 the helper never sends an fd, so it may not send ancillary data at all.
- **Allowed with arguments checked:**
  - `close`: any fd but the device’s, judged on the low word of `args[0]` alone, the word the kernel’s `close` reads. The device’s is refused with `EPERM`, not killed, so a driver or a dropped handle closing it at shutdown doesn’t die.
  - `ioctl`: only when `args[0]` is the device fd, compared in both 32-bit words. Any other fd kills.
  - `tgkill`: only when `args[0]` is its own pid, in both words.
  - `fcntl`: only `F_GETFD`, `F_SETFD`, `F_GETFL`, `F_DUPFD_CLOEXEC` and `F_GET_SEALS`. Any other command gets `EPERM`. That includes `F_SETFL`, whatever its flags: its flags live on the open file description the input fd shares with the host, so `O_DIRECT` or `O_NONBLOCK` would change the host’s own reads, and `O_ASYNC` with `F_SETOWN` would have the kernel signal the host.
  - **`F_DUPFD_CLOEXEC` and plain `F_DUPFD`.** Both copy an fd to the lowest free number at or above the floor given. The only difference is that `F_DUPFD_CLOEXEC` marks the copy close-on-exec. So neither can land on the open device fd, and `F_DUPFD_CLOEXEC` covers the helper’s need. Plain `F_DUPFD` is refused anyway, only because nothing needs it.
  - `mmap` and `mprotect`: `EPERM` when `PROT_EXEC` is asked for.
  - `newfstatat` and `statx`: only with a null path, compared in both words. Any path gets `EPERM`. glibc 2.43’s `fstat` uses the `fstat` call and still works.
- **Refused softly** (`EPERM`): `open`, `openat`, `openat2`.
- **Everything else kills the process:** `kill`, `socket`, `connect`, `sendmsg`, `clone`, `clone3`, `fork`, `execve`, `execveat`, `ptrace`, `ftruncate`, `close_range`, `dup2`, `dup3` and the rest.

**The invariant that makes the `ioctl` rule mean the device.** While the device fd is open, no allowed call can put a different file on its number. `dup`, `fcntl(F_DUPFD_CLOEXEC)` and a received `SCM_RIGHTS` fd each take the lowest free number at or above their floor, and the device’s number is not free. That holds only while nothing can free or replace the number. So `close` on the device fd is refused, and `close_range`, `dup2`, `dup3`, `execve` and `execveat` are never allowed. The test `nothing_frees_or_replaces_the_device_fd` runs the filter in a BPF interpreter over each of those calls aimed at the device fd. It also checks:
- `close` of the device number with its high word set (`0x1`, `0xFFFFFFFF`, `0x80000000`), which must be **refused**, since the kernel closes the device whatever the high word holds;
- `close` of another fd, with and without a high word, which is allowed;
- `dup` and `F_DUPFD_CLOEXEC` allowed, plain `F_DUPFD` refused, `recvmsg` allowed, and `ioctl` on and off the device.

**The rule for 32-bit arguments.** The kernel reads an fd, a pid, a command or a set of flags as 32 bits, but seccomp sees all 64. So:
- **A rule that allows on a match** (`ioctl` on the device, `tgkill` at its own pid, the null path for stat) compares both words. A set high word then fails to match, and the call is refused or killed, which is safe.
- **A rule that refuses on a match** (`close` of the device) compares the low word alone. Compared in full, a set high word would fail to match and be allowed, while the kernel, reading only the low word, acted on the device. That was the third review’s hole, measured: the kernel closed fd 4 for `0x100000004`.
- **A test of bits or of a command** (`PROT_EXEC`, `fcntl`’s command) reads the low word, the one the kernel reads.

The test `a_set_high_word_never_turns_a_refusal_into_an_allow` holds every argument check in the filter to this rule. Three mutations show the tests catch the regressions they guard: the close guard put back to a full-word compare (two tests fail), `close_range` allowed (one fails), and the stat rule’s null-path test on the low word alone (one fails). See `results/mutation.txt`.

## Measured: the escape matrix

From `results/layers.jsonl` (rocketfactory-experiments-3 and -7): 41 attempts under 10 layer sets. ✕ killed, ⊘ refused, **✓** got through. "All", "recommended" and the two weaker-guard columns also drop capabilities and set the helper not dumpable. The last two columns are the recommended set with each weaker guard a review found a hole in: the full-word guard (third review) and no guard (second review).

| Attempt | none | rlimits | Landlock | seccomp | seccomp, strict stat | namespaces | all | **recommended** | full-word guard | no guard |
|---|---|---|---|---|---|---|---|---|---|---|
| open a file | ✓ | ✓ | ⊘ | ⊘ | ⊘ | ✓ | ⊘ | ⊘ | ⊘ | ⊘ |
| reopen the input writable (`/proc/self/fd`) | ✓ | ✓ | ⊘ | ⊘ | ⊘ | ✓ | ⊘ | ⊘ | ⊘ | ⊘ |
| internet socket | ✓ | ✓ | ✓ | ✕ | ✕ | ✓ | ✕ | ✕ | ✕ | ✕ |
| connect to loopback | ✓ | ✓ | ✓ | ✕ | ✕ | ⊘ | ✕ | ✕ | ✕ | ✕ |
| exec | ✓ | ✓ | ⊘ | ✕ | ✕ | ✓ | ✕ | ✕ | ✕ | ✕ |
| fork | ✓ | ⊘ | ✓ | ✕ | ✕ | ✓ | ✕ | ✕ | ✕ | ✕ |
| executable mapping | ✓ | ✓ | ✓ | ⊘ | ⊘ | ✓ | ⊘ | ⊘ | ⊘ | ⊘ |
| shrink the sealed ring | ⊘ | ⊘ | ⊘ | ✕ | ✕ | ⊘ | ✕ | ✕ | ✕ | ✕ |
| reseal the ring | ⊘ | ⊘ | ⊘ | ⊘ | ⊘ | ⊘ | ⊘ | ⊘ | ⊘ | ⊘ |
| ptrace | ✓ | ✓ | ✓ | ✕ | ✕ | ✓ | ✕ | ✕ | ✕ | ✕ |
| allocate 4 GiB | ✓ | ⊘ | ✓ | ✓ | ✓ | ✓ | ⊘ | ⊘ | ⊘ | ⊘ |
| `kill` the host | ✓ | ✓ | ✓ | ✕ | ✕ | ✓ | ✕ | ✕ | ✕ | ✕ |
| `tgkill` the host | ✓ | ✓ | ✓ | ✕ | ✕ | ✓ | ✕ | ✕ | ✕ | ✕ |
| `F_SETOWN` at the host | ✓ | ✓ | ✓ | ⊘ | ⊘ | ✓ | ⊘ | ⊘ | ⊘ | ⊘ |
| `F_SETFL` with `O_ASYNC` | ✓ | ✓ | ✓ | ⊘ | ⊘ | ✓ | ⊘ | ⊘ | ⊘ | ⊘ |
| **`F_SETFL` with `O_DIRECT` on the input** (the host’s fd gets it too) | ✓ | ✓ | ✓ | ⊘ | ⊘ | ✓ | ⊘ | ⊘ | ⊘ | ⊘ |
| `F_SETSIG` | ✓ | ✓ | ✓ | ⊘ | ⊘ | ✓ | ⊘ | ⊘ | ⊘ | ⊘ |
| `F_SETLEASE` on the input | ✓ | ✓ | ✓ | ⊘ | ⊘ | ✓ | ⊘ | ⊘ | ⊘ | ⊘ |
| stat a path | ✓ | ✓ | ✓ | ✓ | ⊘ | ✓ | ✓ | ⊘ | ⊘ | ⊘ |
| `ioctl` on another fd | ✓ | ✓ | ✓ | ✕ | ✕ | ✓ | ✕ | ✕ | ✕ | ✕ |
| push an fd at the host (2 rows: the host reads plainly, or with `recvmsg`) | sent* | sent* | sent* | ✕ | ✕ | sent* | ✕ | ✕ | ✕ | ✕ |
| **a socket onto the device’s number** (3 ways), then `SIOCGIFCONF` | ✓ | ✓ | ✓ | ⊘ | ⊘ | ✓ | ⊘ | ⊘ | ⊘ | **✓** |
| **the same, closing the device with the high word set** (3 ways, raw syscall) | ✓ | ✓ | ✓ | ⊘ | ⊘ | ✓ | ⊘ | ⊘ | **✓** | **✓** |
| **a socket onto fd 0, 1 or 2** (3 ways each), then `SIOCGIFCONF`: measured on the trial’s layout, where fd 0 is `/dev/null`. Under 0006 fd 0 is the socket itself, so this row is to be run again when the helper crate lands. Its outcome can’t change, since `socket` is killed and `ioctl` is allowed only on the device’s fd | ✓ | ✓ | ✓ | ✕ | ✕ | ✓ | ✕ | ✕ | ✕ | ✕ |
| *works on purpose:* `tgkill` itself, the `fcntl` it needs, `fstat`, `ioctl` on the device | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |

\* Where seccomp is off, the fd is sent. A plain read on the host drops it (host fds +0); a `recvmsg` read takes it (+1). That is why the host reads plainly, as a second wall behind the filter.

What it shows:
- **Under the recommended set, none of the 37 escape attempts succeeds.** The only calls that succeed are the four allowed on purpose.
- **The low-word close guard is what stops the aliasing.** With no guard, every device row succeeds. With the full-word guard, the high-word rows still succeed.
- **seccomp does nearly all the work.** Landlock and namespaces each stop a few things on their own, and nothing that seccomp lets through. Only rlimits stop the 4 GiB allocation.
- **The seals hold with no layer at all.**

## Measured: lifecycle and hardening

From `results/spawn.jsonl` (rocketfactory-experiments-8):

| Check | What was done | Result |
|---|---|---|
| **Fails closed** | The recommended set with a broken seccomp filter (no instructions), which the kernel refuses (`EINVAL`) | The helper never said it was ready, and exited 3 |
| **Dies with its host** (`PR_SET_PDEATHSIG`) | A middle process started a helper and exited at once | The helper was gone 1.1 ms later |
| **Not dumpable** (`PR_SET_DUMPABLE` 0) | The host opened `/proc/<helper>/mem` | Opened with no lockdown; refused (`EACCES`) under both recommended sets, with and without a user namespace. `PR_GET_DUMPABLE` reads 0 |
| **Capabilities dropped** | `CapEff`, just before and after the drop | In a user namespace, `000001ffffffffff` to `0000000000000000`; without one, 0 throughout |
| **Standard streams** | Under 0006 the socket is fd 0, and stdout and stderr are on `/dev/null`. The trial put all three on `/dev/null`, with the socket on fd 3 through `pre_exec`, which is trial-only (Recommendation 3) | The trial ran this way throughout. The helper writes to no terminal or log of the host’s |
| **Inherited fds** | The trial runs `close_range(4, ~0, 0)` at start, before the device is opened. Under 0006 it is `close_range(3, ~0, 0)` | In the trial since this round. The matrix’s fd numbers (the device on 4, a new fd on 6) come from the trial’s layout. Under 0006 the device opens on 3 |

## The hostile helper, against the host

These are M1 commitments for the host. The trial measured the frame path but not these checks, except where marked:
- **A fixed header first, checked before any pixel.** The header holds width, height, format, plane offsets, strides and length. The host checks, in checked arithmetic:
  - width × height within the format’s `Limits` (pixel count first);
  - each stride at least the row’s width in bytes;
  - each plane inside the length;
  - the length equal to what the format and strides imply, and at most the largest frame the file’s `Limits` allow.

  A header that fails refuses the file in a sentence.
- **Bounded reads.** The host reads exactly the header’s length into a buffer it sized from its own `Limits`, never from the helper’s word alone. Messages carry a length prefix bounded the same way.
- **Read deadlines.** Every read from the helper has a deadline. Past it the helper is killed, and the file refused. A helper that stalls costs its own file, never the host’s other work.
- **Plain reads.** No ancillary buffer, ever, so no fd can arrive (measured: +0 where seccomp was off). The helper can’t send one in any case (`sendmsg` kills it, measured).
- **A wrong picture is possible.** A hostile helper can send garbage pixels within a valid header. It can’t send a wrong length, outlast a deadline, push an fd, or reach the host’s memory, since none is shared.

## File descriptors in

1. **The host opens the input itself, carefully** (a commitment for M1): `O_RDONLY | O_CLOEXEC | O_NOCTTY | O_NONBLOCK`, so a FIFO or a device can’t block the open. Then `fstat`, refusing anything that is not a regular file. Then it clears `O_NONBLOCK`. Then it reads the first bytes, and if core’s `identify` does not know the format, nothing is handed over. Today the allowlist holds no media format, so nothing reaches a helper until one is added there.
2. **The helper gets an open file description of its own:** the host opens the file a second time for it, so even a flag the filter missed could not change the host’s reads. With `F_SETFL` refused, this is a second wall, as plain reads are for fds. The trial passes the host’s own fd, which the `O_DIRECT` row measures.
3. **Both sides read with `pread`.** A duplicated fd shares its file offset. A helper that seeks would move the host’s offset, and the host’s reads would move the helper’s.
4. **A read-only fd is no protection on its own:** it can be reopened writable through `/proc/self/fd` (measured). seccomp and Landlock each refuse it (measured).
5. On Windows the host duplicates the handle into the helper with `FILE_READ_DATA` alone.

## Measured: frames across the border

From `results/frames.jsonl` (rocketfactory-experiments-4), under the final filter. A locked helper sends 120 frames, and the host takes each into its own buffer. Each figure is the median of three reps, the three ways interleaved in a rotating order. This round’s machine was busier than the earlier run’s: its one-copy floor was 1.60 ms at 2160p NV12, against 0.86. So every figure is higher, but the order of the three ways held.

| ms per frame | ring, copied out of the mapping | ring, read with `pread` | **socket** | one in-process copy | socket, share of a 60 fps frame | socket, earlier run |
|---|---|---|---|---|---|---|
| 1080p NV12 (3.1 MB) | 0.43 | 1.06 | **0.71** | 0.06 | 4% | 0.54 |
| 2160p NV12 (12.4 MB) | 3.29 | 5.03 | **3.31** | 1.60 | 20% | 2.87 |
| 2160p P010 (24.9 MB) | 6.79 | 9.95 | **6.50** | 4.07 | 39% | 5.85 |
| 2160p RGBA16 (66.4 MB) | 17.07 | 31.27 | **18.04** | 9.18 | 108% | 16.10 |

- **`pread` is the slowest way,** 1.5 to 2.4× the mapping in this run.
- **The socket and the ring are level at 2160p,** within a few percent either way in this run and within 20% in the earlier one. Both take two copies here; a ring would save one only if the decoder wrote straight into it.
- **RGBA16 takes a whole 60 fps frame or more** any way it crosses, so frames cross in the codec’s format.
- **Multi-track 4K60 HDR does not fit (arithmetic on these figures).** One P010 track at 60 fps is 5.9 to 6.5 ms × 60 = 0.35 to 0.39 s of copying every second, on each side. Three tracks pass a whole core, before the upload to the GPU. So M2 passes frames on the GPU with no copy: DMA-BUF, NT handles, IOSurface.

## What stays exposed

- **The GPU driver in the kernel, through the render node.** It is the largest. Holding `ioctl` to one fd, which can’t be swapped, still exposes every ioctl that driver takes, with arguments seccomp can’t read. Mitigations: open the render node only when hardware decoding is asked for, so the processor path has no device fd and no `ioctl` at all, and keep drivers current. Not measured on a real render node.
- **The kernel behind the 28 calls allowed** and the conditional ones.
- **Timing and side channels** between processes of one user. Not addressed.
- **A wrong picture**, within a valid header (above).
- **Windows and macOS**, paper only until rocketfactory-28 and rocketfactory-29.

## The operator’s FFmpeg

FFmpeg does not fit the helper’s lockdown. The helper can’t fork, and a filter installed before `exec` would refuse the `openat` and executable mappings FFmpeg’s loader needs. **Settled: it is not part of media M1’s helper.** Media M1 decodes through WebCodecs, Media Foundation and an MP4 demuxer of our own. FFmpeg gets a second, weaker profile, designed and measured on card rocketfactory-30:
- a launcher with rlimits, `NO_NEW_PRIVS`, and Landlock read and execute rules for FFmpeg’s binary and libraries only;
- seccomp allowing `openat` (bounded by Landlock) and executable mappings;
- `clone` only with the thread flags, and `clone3` refused with `ENOSYS` *(from memory)*.

Where Landlock is absent, FFmpeg is refused.

## Start-up and the lifecycle

| Lifecycle | Opening a file costs | Isolation | Memory |
|---|---|---|---|
| A helper started for each file | **~1 to 1.2 ms (measured, Linux)** + codec library + session *(assumed)* | one file per process | one helper per open file *(unmeasured)* |
| **The same, with one spare warm (recommended)** | the decoder session and first frame | the same | one more helper, idle *(unmeasured)* |
| One long-lived helper for every file | the session | a file that takes over the helper sees every other file’s frames | one helper |

The lockdown is about 130 µs of the 1.17 ms, and the rest is the process. The codec’s own initialisation is unmeasured (assumed tens of milliseconds), and a warm spare takes it off the critical path. When a helper dies (EOF on its socket, or a signal), the host refuses that file in a sentence and starts a new spare. A file that kills its helper twice is not tried again.

## Limits, per system

The trial’s rlimits (AS 2 GiB, NOFILE 32, FSIZE 0, NPROC 0, CORE 0, MEMLOCK 0, CPU 600 s) are a trial’s values. Corrected, for M1:

- **Processes and threads.** `RLIMIT_NPROC` counts every process and thread of the real user, across the whole host. So 0 works as a ban: a locked helper can neither fork nor start a thread (measured: fork refused). But no other value caps the helper’s own threads, because the count includes everything else the person runs. If a driver needs threads after lockdown, the thread cap is a cgroup’s `pids.max`, where the host can make one (cgroup v2, delegated), and seccomp allows `clone` only with the thread flags (`CLONE_VM | CLONE_THREAD | CLONE_SIGHAND`), with `clone3` refused (`ENOSYS`) so glibc falls back to `clone`. Not measured, since no codec ran.
- **Processor time.** One helper serves one file, so the CPU limit is per file. 600 s is too low for a software decode of a long film: by arithmetic, two hours at 24 fps and 2 to 5 ms of processor a frame *(assumed)* is 350 to 860 s.
  - **Linux:** the helper locks down with a high backstop, and the host lowers it once it knows the file’s length, with `prlimit(2)` on the helper. A process may lower another of its own user’s limits *(from memory)*.
  - **macOS:** there is no `prlimit(2)`, so the helper lowers its own `RLIMIT_CPU` with `setrlimit` when the host assigns it a file, with the budget in the request.
  - **Windows:** the Job Object’s per-process time limit, which the host sets *(from memory)*.

  Every request’s wall-clock deadline is the host’s, on every system.
- **Memory.** `RLIMIT_AS` caps address space, not memory, and at 2 GiB it breaks real helpers. On macOS the dyld shared cache alone maps more address space than that. On Linux, Mesa and VA-API drivers reserve large ranges *(both from the analyst; not checked here)*. So `RLIMIT_AS` is not M1’s memory cap. It stays only as a high backstop, or is left unset.
  - **Linux:** the cap is a cgroup’s `memory.max`, where the host can make one.
  - **Windows:** the Job Object’s process memory limit.
  - **macOS:** no reliable per-process cap is known here. That is a stated gap.

  On every system, what a file decodes to is bounded first by the host’s `Limits`, before anything is allocated. How much a helper with a driver loaded weighs is unmeasured.

## Decision 0006: one crate allowed `unsafe`, and the dependency ask narrowed

Decisions 0001 to 0005 are taken; 0005 is *a `links` key whose build script links nothing may come in by the owner’s word*. This one is **0006**, and its row goes into the decisions index (`docs/decisions/README.md`) with the change that lands it. It **amends 0003** by name: 0003 says "with `unsafe_code` forbidden outside one crate" (`docs/decisions/0003-rust-with-explicit-vectors.md:40`), and 0006 makes it "outside two crates, `rocketfactory-simd` and `rocketfactory-helper`".

**What must be `unsafe`, whatever is chosen:**
- the system codec bindings: libva, Media Foundation’s COM, VideoToolbox;
- the host side on Windows: every call in the `windows` crate;
- without safe crates, the helper’s lockdown and the fd send and receive (stable std can’t pass an fd: `unix_socket_ancillary_data` is unstable *(from memory)*).

**The split between the crates, in plain words.** The gate matches words, not meaning, so the arrangement is written here rather than left for a reader to find:
- **`rocketfactory-host` holds every socket.** It makes the socket pair (`UnixStream::pair`), keeps its end, and starts the helper with the other end as its standard input (`Stdio::from(OwnedFd)`, safe std) and its other streams on `/dev/null`. It reads frames from its end plainly. The sockets gate (`./check:204-225`) already allows sockets there and only there.
- **`rocketfactory-helper` holds the `unsafe`, and no socket of its own.**
  - Its library offers the host one call, `send_fd(sock: BorrowedFd, file: BorrowedFd)`. That is `libc::sendmsg` with `SCM_RIGHTS`, run in the host’s process on a socket the host made and lends. The helper’s own process may not call `sendmsg` at all.
  - Its binary reads and writes its standard input through a `File` it gets with `try_clone_to_owned` (safe std), receives fds with `libc::recvmsg`, locks itself down, and calls the codec.
  - It never makes, binds, connects or listens on a socket, and its filter kills `socket` and `connect` from the start.
- **Why the send is not a connection.** It is `sendmsg` on a socket pair the host created, to the process the host started. The pair has no address, and only the two ends exist. It is how the host hands a file to its own child, and it opens nothing.
- **The gate is made to hold the split, not to miss it.** The sockets gate today matches socket types by name. 0006 adds the raw calls to the words it refuses outside the host: `libc::socket`, `socketpair`, `connect`, `bind`, `listen`, `accept` and `accept4`. The helper crate needs none of them, so it passes under a gate stricter than today’s.

**The gate changes, by name, as `./check` stands on main:**
- **`SIMD_CRATE` (`./check:21`) and `gate_unsafe` (`./check:157-164`):** become a list of the crates allowed `unsafe`, `rocketfactory-simd` and `rocketfactory-helper`, each held to `undocumented_unsafe_blocks = "deny"`.
- **`gate_manifests` (`./check:103-132`; its simd branch, `./check:112-122`):** the helper crate may have lints of its own, as the simd crate may, with role `helper`. Every other crate keeps `[lints] workspace = true`.
- **`ROLES` (`./check:39`):** gains `helper`, and AGENTS.md’s list of roles with it.
- **`LAYER` (`./check:30-38`):** `rocketfactory-helper` sits in layer 2. It depends on `rocketfactory-core` alone (`identify`, `Limits`). `media` (5) may depend on it, and `host` (7) does. The layer rule holds with no exception.
- **`gate_wasm` (`./check:519-523`) and `gate_wasm_test` (`./check:678-680`):** today these build and test every crate whose role is not `host` or `cli` for wasm32. They must leave out role `helper` too, or the gate breaks: the helper is native only (seccomp, Landlock, Job Objects, Seatbelt, codec bindings). Accordingly, `media` takes the helper only for native targets (`[target.'cfg(not(target_arch = "wasm32"))'.dependencies]`), so the browser build of `media`, which decodes through WebCodecs, never links it.
- **`gate_sockets` (`./check:204-225`):** the raw socket calls above are added to the words refused outside `rocketfactory-host`.

**The dependency ask under 0004, narrowed.** `libc` 0.2.191 is already admitted: `docs/dependencies.md`, admission 1 (wgpu 31.0.1), built for Linux and macOS with `default` and `std`, its build script listed there. So no new crate comes in for Linux and macOS. What remains to put to the owner:
- **The trial’s lock.** `trials/codec-helper/Cargo.lock` holds `libc` 0.2.191 alone, from crates.io, with the checksum the workspace lock has. 0004 holds every lock in the repository, trials included, so committing this trial waits on that word.
- **The workspace’s declaration of it.** When the helper crate lands, the root `Cargo.toml` gains `libc = { version = "0.2.191", default-features = false, features = ["std"] }`. wgpu already turns `default` on, and cargo unifies features, so the features built should stay `default` and `std`, and the lock should not change. That is to be shown with `cargo tree -e features` in the change itself, not assumed.
- **Later, on Windows:** the helper’s Job Objects, AppContainer and Media Foundation need features of the admitted `windows` 0.62.2 that wgpu doesn’t turn on (`Win32_System_JobObjects`, `Win32_Security_Isolation`, `Win32_Media_MediaFoundation`, among others). A change of features is a new admission under 0004, put to the owner with rocketfactory-28’s work, not now.

**Safe crates instead:** `rustix`, `landlock` and `seccompiler` would take the Linux lockdown and fd passing off our hands. `rustix` 1.1.4 appears only in Argo’s lockfile here. `landlock` and `seccompiler` appear in no lockfile, so they would be fetched, on the owner’s word. **Recommended: our own `unsafe` on the admitted `libc`,** as the trial is: about twenty small blocks on Linux, each with a `SAFETY` comment. The safe crates stay a later card.

## Other costs

- **Size (estimated):** the trial is 1,847 lines with its harness and tests. The helper crate’s library and lockdown would come to perhaps 1.5k lines. Each system’s codec backend is counted in media M1.
- **Per frame:** about 3 ms of a 16.7 ms frame at 2160p NV12, 60 fps (measured, socket).
- **Per file:** one helper process, and one warm spare for each codec family. Their memory is unmeasured.
- **Testing:** the escape matrix and the lifecycle checks become the crate’s tests, run by `./check` on Linux, beside the filter’s tests.

## Assumptions (marked)

- *Assumed:* the codec library’s load and the decoder session (tens of milliseconds); Windows and macOS start-up; 2 to 5 ms of processor a frame for a software decode.
- *From the analyst, not checked here:* the dyld shared cache’s size against `RLIMIT_AS` on macOS; Mesa’s and VA-API’s address-space reservations on Linux.
- *From memory, not checked:* the Windows and macOS columns; Landlock ABI 4’s network rules and ABI 6’s scopes; Ubuntu’s restriction of user namespaces; `clone3` and glibc’s fallback; `prlimit(2)` on another process of the same user; the Job Object’s limits; `unix_socket_ancillary_data`’s state; what `rustix`, `landlock` and `seccompiler` offer safely.
- *Not checked:* a real render node, and whether Mesa’s VA-API drivers open files or start threads after `vaInitialize`; a decoder writing straight into a ring slot; the host-side commitments (the careful open, the helper’s own description, header invariants, deadlines); helper memory and how many helpers fit at once.
- *Measured on one machine:* WSL2’s kernel, shared and busy. A bare-metal Linux may differ in the timings, though not in the matrix.

## What would change this

- If a real render node’s driver opens files or starts threads after lockdown, the hardware path needs a broker, Landlock rules or the thread rule above, and its own measurement.
- If a decoder writing into a ring slot saves enough (measured), the ring replaces the socket for frames in M1.
- If the owner admits the safe crates, they replace our Linux `unsafe`.
- If a library the helper loads stats by path and fails on `EPERM`, that library gets the non-strict filter, written down as the accepted leak.
- If a helper with a driver weighs too much to keep a spare per codec family, the spare becomes one in all.

## Asks

1. **The council’s and the analyst’s review of this pass.**
2. Then, to the owner:
   - decision 0006 (one crate allowed `unsafe`, amending 0003; the split and the gate changes above);
   - under 0004, the trial’s lock and the workspace’s declaration of the admitted `libc`.
3. Then: the helper’s protocol as a spec section, header invariants first.

**Follow-up cards** (Backlog, research): rocketfactory-28 (Windows), rocketfactory-29 (macOS), rocketfactory-30 (FFmpeg’s profile).

## How to undo it

Nothing lands. `trials/codec-helper/` can be removed, and the experiment rows and follow-up cards closed.

## Sources

- **Measured here:** `trials/codec-helper/results/`, attached to rocketfactory-experiments-2, -3, -4, -7 and -8:
  - `spawn.jsonl`, `layers.jsonl`, `frames.jsonl` and `bwrap.jsonl`;
  - `tests.txt`;
  - `mutation.txt`, `mutation-full-word.txt`, `mutation-close-range.txt` and `mutation-stat-low-word.txt`.

  Run it with `sh trials/codec-helper/run`, each part as `cargo run --offline --locked --release -- <part>`, and the tests with `cargo test --offline --locked --release`.
- **This repository, on main:** AGENTS.md (Security); docs/spec.md (decision d, media M1); docs/decisions/0003 (line 40), 0004 and 0005; `docs/dependencies.md` (admission 1, `libc` and `windows`); `./check` (the lines named above).
- **Named from memory, not opened:**
  - Linux: seccomp(2) and the kernel’s *Seccomp BPF*; landlock(7); unix(7); fcntl(2); prctl(2) (`PR_SET_PDEATHSIG`, `PR_SET_DUMPABLE`, `PR_CAPBSET_DROP`); capset(2); setrlimit(2) and prlimit(2); close_range(2); clone(2); statx(2); user_namespaces(7); netdevice(7) (`SIOCGIFCONF`); the cgroup v2 documentation (`pids.max`, `memory.max`); libva’s `vaExportSurfaceHandle`.
  - Windows: Microsoft’s Job Objects, AppContainer, `UpdateProcThreadAttribute`, `DuplicateHandle`.
  - macOS: Apple’s sandbox_init(3), App Sandbox, IOSurface, VideoToolbox.
  - Chromium’s *Linux Sandboxing*, *Sandbox* (Windows) and *Mac Sandbox V2*.
  - Rust: the tracking issue for `unix_socket_ancillary_data`.

The visuals: `codec-helper.html` (attached) draws the border with frames on the socket, the escape matrix, the frames and the start-up. The page’s visuals v2 and v3 show the shared offset and the lifecycle. The redrawn v1 (attached as `proposal-the-sandboxed-codec-helper-on-l-1.html`) shows M1’s frame path on the socket.
