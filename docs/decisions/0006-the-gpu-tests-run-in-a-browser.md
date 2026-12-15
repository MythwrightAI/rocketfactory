# 0006: The GPU tests run in a browser, with wasm-bindgen's command line as a tool the gate uses

## Status

proposed

## Date

2026-12-14

## Context

wgpu's WebGPU backend is built for WebAssembly (decision 0005), and until card rocketfactory-32 nothing ran it. The
gate's WebAssembly runner gives a test binary an empty import object under node, and a binary that links
`rocketfactory-gpu` links the backend, which imports from the browser. So the gpu crate's WebAssembly tests were
built with none, and `test-counts` kept 0 for them. The owner asked for the backend to be tested ("We should be able
to test on windows"): in `./check` through headless Chromium's software WebGPU, as moonglass's GPU checks run, and on
the RTX 4070 Ti in Windows Chrome as a trial.

Three things stood in the way, each read in the sources or tried in lane rocketfactory-32:

- **A page needs glue.** A test binary that imports from the browser is made a page's module by wasm-bindgen's command
  line, whose generated JavaScript must match the wasm-bindgen crate compiled in. The lock holds 0.2.130, which wgpu
  31 needs (0.2.127 or later). The tool on the machine was 0.2.126, which refuses a binary from 0.2.130, and its
  sources are not in the cargo cache to build offline.
- **libtest cannot run a GPU test in a page.** A device and every readback are awaited from the browser's own loop.
  libtest calls each test and waits for it to return, and a test that blocks the page's only thread never lets that
  loop run. wasm-bindgen's own test harness (`wasm-bindgen-test`) solves this, but it is not in the lock, and it
  replaces libtest, which decision 0004 says needs a decision of its own.
- **A browser to drive, and a browser to run.** moonglass's checks drive Chromium with playwright-core, borrowed from
  another repository's `node_modules`, a package fetched by npm for someone else. The browser itself is borrowed the
  same way: Playwright's headless shell, already on the machine in Playwright's cache, which Mythwright's and
  moonglass's browser checks use. Nothing here fetched it.

**The owner's word, 2026-12-14**, on card rocketfactory-32: wasm-bindgen 0.2.130, matching the lock, put on the machine
(`wasm-bindgen-cli`, in the cargo home's `bin`), to be recorded as a tool the gate uses like node, pinned to the lock.
That part has the word. The browser has no word yet: making Playwright's headless shell a tool of the gate, like node,
is put to the owner below. The rest of this entry, how the tests are run in a page and counted, is proposed with the
card's change and goes to the council with it.

## Decision

- **wasm-bindgen's command line is a tool the gate uses, like node.** It is installed on the machine, never fetched by
  the gate, and pinned to the lock: the gate reads the version of the `wasm-bindgen` package in `Cargo.lock` and
  refuses any other (`wasm-bindgen --version`), saying in a sentence what to install. A new version of the crate in the
  lock is a new version of the tool, installed with the owner's word, as the crate is admitted with it (decision 0004).
- **The browser is a tool too, by the owner's word, still to be given.** The gate runs the tests in the Chromium
  `RF_BROWSER` names, else the newest headless shell in Playwright's cache, with WebGPU on SwiftShader's Vulkan (the
  flags moonglass's checks use), on 127.0.0.1. On the machine this was built on, that is Playwright's headless shell
  149.0.7827.55, already there, the one Mythwright's and moonglass's browser checks use. The gate never fetches it.
  It is borrowed and not pinned: its version is whichever Playwright put in the cache last. The runner prints it on
  every run, so a change shows in the log. A machine with no browser fails the step, saying so; nothing is skipped
  and nothing passes silently.
- **The browser is kept off the network, as far as flags can.** The runner starts it with its background services off:
  background networking, component updates, sync, default apps, extensions, domain reliability, safe browsing's
  phishing checks, crash reports and pings. A resolver rule (`--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE
  127.0.0.1`) maps every host name to "not found", and before any test the runner checks that `localhost` does not
  resolve. It uses no proxy (`--proxy-server=direct://`) and is given none of the runner's own proxy variables
  (`http_proxy`, `https_proxy`, `all_proxy`, `no_proxy`, `ftp_proxy`, `socks_proxy`, `auto_proxy`, `SOCKS_SERVER` and
  `SOCKS_VERSION`, in either case), so a proxy cannot carry a name past the rule. `--no-proxy-server` was tried first
  and does not hold in the headless shell: given a proxy in its environment, the browser went through it. So the
  runner checks it on every run, with a trap: a listener on 127.0.0.1, which the only proxy variables the browser is
  given (`http_proxy`, `https_proxy` and `all_proxy`, in either case) all name. Before any test the browser is sent to
  `http://rf-proxy-canary.invalid/`, which a browser using a proxy would hand to the trap. It must fail as not
  resolved (`NAME_NOT_RESOLVED`), and any connection to the trap in the run fails the step. Every browser the runner
  launches is checked so before its first test, one started again after a page was ended among them. With the proxy
  flag removed and the runner's environment passed whole, the trap caught the browser's request, and the step failed.
  The check has a limit that depends on the environment: the trap proves something only where the browser reads the
  proxy variables (on Linux, outside a GNOME or KDE session, whose own settings it reads instead). Where it does not
  (Windows, or a desktop's proxy settings), the strict `NAME_NOT_RESOLVED` is what shows no proxy took the name: a
  proxy from the system, working or dead, would answer with another error or a page of its own. That stops every
  connection by name. It does not stop a connection to an address written in numbers, which only a page could ask for;
  the pages served ask for none but 127.0.0.1's. A browser reached with `--cdp` (a trial's) is started by whoever runs
  the trial, without these flags, and is not checked.
- **No package drives it.** `tools/browser-tests.mjs` speaks the DevTools protocol over node's own WebSocket (node 22
  and later). Nothing is installed for node, as before.
- **libtest stays the harness natively; a page is the harness in the browser.** Each test of a browser crate is
  written once, in `tests!` (`crates/gpu/tests/browser/mod.rs`): natively a libtest test run to its end, and in
  WebAssembly an async function exported to the page. The runner opens a page for each test, calls it and awaits it.
  A test fails when its promise rejects, or when the page reports an error (a panic aborts, and the abort is a trap).
  A panic's words are kept by a hook and read back. The runner counts the tests it ran, and each binary's count is held
  in `test-counts` as `browser`. A function a binary exports named `rf_` and not one of the runner's helpers fails the
  binary, so a test cannot be named out of the count.
- **Time is held in node, not only in the page.** A test that yields is failed by a timer in the page (`--timeout`).
  That timer cannot fire while a test keeps the page's thread, so the runner also holds, in node, a limit around
  everything a page does: opening it, loading the module, listing the tests (60 s), and each test (`--beyond` past
  `--timeout`). A page that crashes, or is taken away, ends the same way. A page ended so fails its test, and the
  browser the runner launched is stopped by the PID it was started with and started again for the next test.
- **Two canaries.** Each fails after waiting once on the page's loop, and the gate runs them with a short limit
  (`--timeout 2 --beyond 2`). One panics: it must fail with its words read back. The other spins and never yields: it
  must be ended by node's limit. Both must come out failed, counted as two. A crash was tried by hand (a page sent to
  `chrome://crash`): the runner failed the test in 0.04 s, "the page crashed", and the next test ran in a new browser.
- **Which crates.** `BROWSER_PACKAGES` in `./check` lists them (`rocketfactory-gpu`). Every WebAssembly test binary of
  those runs in the browser and none under node. Every other crate's binaries run under node with nothing to import,
  as before: a binary there that imports is still refused.
- **Two direct edges, nothing new in the lock.** The gpu crate's tests name `wasm-bindgen` and `wasm-bindgen-futures` as
  dev-dependencies for `wasm32` alone, to export a test and await it. Both are already in the lock through wgpu's
  `webgpu` backend, admitted with it (`docs/dependencies.md`, admission 1). They are declared at the lock's versions
  with the features wgpu builds them with (`default-features = false`, `std`), so the lock's packages, their versions
  and their features are unchanged: `tools/dependency-table` writes the same table before and after.

## Alternatives that lost

- **wasm-bindgen-test.** It is the usual harness for this, with its own runner. It lost because it is not in the lock
  (a new admission of several crates), it replaces libtest for every test of a crate that uses it, and its runner finds
  and drives a browser driver of its own. The same work is one script of our own here, about 300 lines.
- **playwright-core, borrowed.** moonglass does this, and it works. It lost because the gate would rest on a package
  npm fetched for another repository, at a place only one machine has; node's own WebSocket speaks the protocol. The
  browser is still borrowed from Playwright's cache; only the driver is not.
- **Blocking on the device inside libtest.** A test in a worker could block with `Atomics.wait`, but the browser
  resolves a device and a readback on the same thread's loop, which a blocked thread never runs.
- **WebGPU under node.** node has no WebGPU, and the packages that add one are native code fetched from npm.
- **Leaving the backend untested.** The browser tests found a fault on their first run: a readback asked the device to
  wait, which a browser's WebGPU cannot do, so every readback in a browser failed.

## Consequences

- `./check` needs two more things installed: wasm-bindgen's command line at the lock's version, and a Chromium that
  offers WebGPU (Playwright's headless shell, or one `RF_BROWSER` names). AGENTS.md says so.
- **For the owner: the browser as a tool of the gate.** Playwright's headless shell, already on the machine and used
  by Mythwright's and moonglass's browser checks, would become a tool `./check` needs, like node, never fetched by the
  gate and not pinned. That is the open part of this entry.
- **A walled lane cannot pass the browser step yet.** A factory worker sees its lane and the cargo home, not
  Playwright's cache or wasm-bindgen's command line, so its `./check` fails there, saying so, until the owner widens
  what the workers may read. The council seats cannot see them either. The only passes so far ran outside the wall.
  Whether Chromium's own sandbox starts inside the factory's wall is untried. The merge waits for one walled pass.
- The sockets gate holds the crates' Rust sources and what they depend on, what ships. The runner is a tool of the
  gate: it listens on 127.0.0.1 and starts a browser, and review holds it.
- The gpu crate's WebAssembly tests run: its 3 list tests and 3 shader tests are counted as `browser` in
  `test-counts`, where they were 0 under node. In SwiftShader the display table came within 1.8e-6 of its oracle, inside
  the same 1e-5 bound llvmpipe is held to.
- Its tests are written in `tests!`, and a test there returns what it found and panics to fail.
- A trial on a hardware GPU runs the same binaries through the same runner (`--trial`, `--cdp`), where no bound is held
  and each is measured instead (`docs/trials-results.md`).
- The browser on Windows (Playwright's `chrome-headless-shell-win64`) is looked for, but the gate has not been run
  there: the Windows trial drove the person's own Chrome from WSL.
