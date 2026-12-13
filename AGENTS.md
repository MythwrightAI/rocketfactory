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
- **Isolation, for good.** A codec written in C, or reached through a foreign interface, is isolated permanently, not
  only until it is fuzzed. It is compiled to WebAssembly and run under wasmtime, capped by default in memory, fuel
  and time.
- **The system's codecs in a sandboxed helper.** The system's own media codecs and hardware decoding cannot become
  WebAssembly. They run only in a separate helper process the system sandboxes: seccomp and rlimits on Linux, a Job
  Object or AppContainer on Windows, Seatbelt on macOS. Input is handed to it as file descriptors.
- **Limits before allocation.** What a file decodes to is limited before anything is allocated: pixel count, layers,
  frames, tiles, decompressed bytes, the complexity of a colour profile, and time on the processor.
- **An allowlist of formats.** Only formats on an explicit allowlist are read, each known by its magic bytes, never
  by its extension or media type, and none is guessed at by probing. SVG and metadata are stripped of anything
  active before they go further: scripts, external entities and addresses.
- **Fuzzing from the start.** Each parser of our own gets a fuzz target and a kept corpus with its first commit, and
  every crash found becomes a test. A parser not yet fuzzed never reads a file from outside. The fuzzing tool is
  fetched only with the owner's word.
- **The cost, measured.** What WebAssembly costs in speed is measured for each codec and written beside it. It is
  weighed, never a reason to run a codec unwalled.
- **No network.** No engine opens a connection or fetches anything. Mythwright runs its work as walled pipeline
  steps, and moonglass shows what it computes; whatever needs a factory goes through them.
- **The native helper, when it comes.** `rocketfactory host` proves who is calling and decides nothing else. It
  listens on a Unix socket only the person may open (mode 0600), or on Windows a named pipe whose access list names
  only its owner. It asks a secret made as it starts on every request, handed only to its starter, never in an
  address. It holds no authority: it computes what its starter asks.
- **What guards it.** Nothing yet, since nothing is built. The workspace's gate comes with its first crate, and holds
  this section: a fuzz run for each parser, a check that each format is read only by its magic bytes from the
  allowlist, and a check that no crate but `host` opens a socket.
