# The codec helper's trial (card rocketfactory-6)

What the proposal *The sandboxed codec helper* (page @-topics-1407) rests on, for Linux. It's a native helper in Rust,
locked down as the page says, and the host that starts it, tries each escape and takes its frames. `libc` is its one
dependency, from the cargo cache. `sh run` builds it offline and keeps each part's lines in `results/`. The page's
figures come from the files there, and each part's raw output is attached to its row of the Experiments table
(rocketfactory-experiments-2, -3, -4, -7 and -8).

The host starts each helper with its socket at fd 3, its standard streams on `/dev/null`, and its own pid as an
argument. The helper asks for `PR_SET_PDEATHSIG` (`SIGKILL`) and checks that its parent is still the host. It closes
every other fd (`close_range`), opens its device, and locks itself down. If any step of the lockdown fails, it exits 3
before it says it is ready.

- `spawn`:
  - the exec of `/bin/true` (the floor);
  - a helper started three ways: no lockdown, the recommended set (rlimits, capabilities dropped, not dumpable,
    Landlock, seccomp with strict stat and the low-word close guard), and the same with user, network, IPC and UTS
    namespaces. Each lockdown step is timed inside the helper;
  - three checks: the helper fails closed (a broken filter), it dies with its host (`PR_SET_PDEATHSIG`), and the
    host can't open its `/proc/<pid>/mem` (`PR_SET_DUMPABLE` 0).
- `layers`: 41 attempts, each in a fresh helper, under 10 layer sets: none, rlimits, Landlock, seccomp, seccomp with
  strict stat, namespaces, all of them, the recommended set (with namespaces), and the recommended set with each
  weaker guard a review found a hole in: the full-word guard (the third review) and none (the second). The attempts:
  - files and network: open a file, reopen the input writable through `/proc/self/fd`, make an internet socket,
    connect to loopback;
  - processes and memory: exec, fork, map memory executable, ptrace, allocate 4 GiB;
  - the ring: shrink it, reseal it;
  - signalling the host: by `kill`, by `tgkill`, by `F_SETOWN`, `F_SETFL` with `O_ASYNC`, `F_SETSIG`, and
    `F_SETLEASE` on the input, all with signal 0 so nothing is sent;
  - `F_SETFL` with `O_DIRECT` on the input, after which the host checks its own fd's flags;
  - stat a path; `fstat` an fd;
  - `ioctl` on the device fd (must reach the driver) and on another fd (must be killed);
  - push an fd back at the host, which reads plainly or with `recvmsg`;
  - two that must still work: `tgkill` at itself, and the `fcntl` commands a helper needs;
  - aliasing (15): close the device fd (also by the raw syscall with the argument's high word set) or fd 0, 1 or
    2, put a socket on its number by `dup`, by `fcntl(F_DUPFD_CLOEXEC)` or by an fd the host sends, then ask that
    number `SIOCGIFCONF`, which only a socket answers.

  The device fd is `RF_RENDER_NODE` if set, else `/dev/dri/renderD128` if present, else `/dev/null`.
- `frames`: four frame sizes back from a locked helper, three reps with the order rotated each time. Each frame
  comes through a sealed three-slot ring, which the host either copies out of a mapping or reads with `pread`, or
  through the socket itself. The floor is one in-process copy.
- `bwrap`: bubblewrap's namespaces timed against the plain exec.

The seccomp filter (`src/lock.rs`) is classic BPF with labels, 70 instructions in the recommended set:
- The architecture is checked, and the x32 numbers are killed.
- 28 calls are allowed outright. `sendmsg` is not one of them.
- `open`, `openat` and `openat2` are refused with `EPERM`.
- These are allowed only with their arguments checked:
  - `close`, on any fd but the device's, which gets `EPERM`, judged on the argument's low word alone (the word the
    kernel's `close` reads);
  - `mmap` and `mprotect`, without `PROT_EXEC`;
  - `tgkill`, only at the helper's own pid;
  - `fcntl`, with five commands; any other, `F_SETFL` among them, gets `EPERM`;
  - `ioctl`, only on the device fd;
  - in the strict-stat filter, `newfstatat` and `statx`, only with a null path.
- Everything else kills the process.

`cargo test --offline --locked --release` runs the filter in a BPF interpreter, five tests. Two of them hold the
filter's two rules:
- `nothing_frees_or_replaces_the_device_fd`: the invariant that keeps a different file off the device's number;
- `a_set_high_word_never_turns_a_refusal_into_an_allow`: the rule for 32-bit arguments.

They fail with the close guard put back to the full-word compare, with `close_range` allowed, and with the stat rule's
null-path test on the low word alone (`results/mutation.txt`).

It is a trial, outside the workspace's members, its lock held by the gate's locks step as every lock is. Its lock holds
one outside crate, `libc` 0.2.191, admitted for the workspace (`docs/dependencies.md`, through wgpu); the owner gave
the word to commit it with the trial (2026-12-15, card rocketfactory-6). Its `unsafe`, each block with a `SAFETY`
comment, is what decision next-a-sandboxed-codec-helper-on-linux-one-crate-allowed-unsafe is about.
