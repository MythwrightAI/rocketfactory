# rocketfactory: a guide for agents

How to work on this repository. [README.md](README.md) says what rocketfactory is, [docs/spec.md](docs/spec.md) what
it is to become, and [docs/decisions/](docs/decisions/README.md) what has been decided and why. Read the entries that
touch an area before you propose new structure there. Nothing is built yet: the trials in `trials/` chose the
language (decision 0003).

## Security

Mythwright is the only authority (its decision 0043): it alone decides who may do what. rocketfactory is a compute
layer, and holds nothing: no credential, no session, no key, and no rule of its own about who may do what.

- **What it exposes.** Its engines read files from anywhere: pictures, documents, media and fonts. They run as a
  library, a command line, WebAssembly in a browser's worker and, later, a native host over loopback.
- **Every file is hostile.** A parser is where an attack lands, so every read is bounded by what remains, and each
  format declares its limits of memory, depth and time. A file past a limit is refused in a sentence, never half read.
- **Fuzzing from the start.** Each parser gets a fuzz target and a kept corpus with its first commit, and every crash
  found becomes a test. A parser not yet fuzzed never reads a file from outside. The fuzzing tool is fetched only
  with the owner's word. A decoder somebody else wrote stays behind a process until it is fuzzed as ours are.
- **No network.** No engine opens a connection or fetches anything. Mythwright runs its work as walled pipeline
  steps, and moonglass shows what it computes; whatever needs a factory goes through them.
- **The loopback host, when it comes.** `rocketfactory host` listens on 127.0.0.1 alone, answers only its own host
  and origin, and asks for a credential on every request. That credential is a secret made as it starts, handed only
  to whoever started it, and never put in an address. It holds no authority: it computes what its starter asks.
- **What guards it.** Nothing yet, since nothing is built. The workspace's gate comes with its first crate, and holds
  this section: a fuzz run for each parser, and a check that no crate but `host` opens a socket.
