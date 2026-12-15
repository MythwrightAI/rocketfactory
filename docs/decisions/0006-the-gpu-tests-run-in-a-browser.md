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
- **A browser to drive.** moonglass's checks drive Chromium with playwright-core, borrowed from another repository's
  `node_modules`. That is a package fetched by npm for someone else, and its place is a folder of one machine.

**The owner's word, 2026-12-14**, on card rocketfactory-32: wasm-bindgen 0.2.130, matching the lock, put on the machine
(`wasm-bindgen-cli`, in the cargo home's `bin`), to be recorded as a tool the gate uses like node, pinned to the lock.
That part has the word. The rest of this entry, how the tests are run in a page and counted, is proposed with the
card's change and goes to the council with it.

## Decision

- **wasm-bindgen's command line is a tool the gate uses, like node.** It is installed on the machine, never fetched by
  the gate, and pinned to the lock: the gate reads the version of the `wasm-bindgen` package in `Cargo.lock` and
  refuses any other (`wasm-bindgen --version`), saying in a sentence what to install. A new version of the crate in the
  lock is a new version of the tool, installed with the owner's word, as the crate is admitted with it (decision 0004).
- **The browser is a tool too.** The gate runs the tests in the Chromium `RF_BROWSER` names, else the newest headless
  shell in Playwright's cache, with WebGPU on SwiftShader's Vulkan (the flags moonglass's checks use), on 127.0.0.1. A
  machine with no browser fails the step, saying so; nothing is skipped and nothing passes silently.
- **No package drives it.** `tools/browser-tests.mjs` speaks the DevTools protocol over node's own WebSocket (node 22
  and later). Nothing is installed for node, as before.
- **libtest stays the harness natively; a page is the harness in the browser.** Each test of a browser crate is
  written once, in `tests!` (`crates/gpu/tests/browser/mod.rs`): natively a libtest test run to its end, and in
  WebAssembly an async function exported to the page. The runner opens a page for each test, calls it and awaits it;
  it fails when the promise rejects, when the page reports an error (a panic aborts, and the abort is a trap), or when
  it does not end in time. A panic's words are kept by a hook and read back. The runner counts the tests it ran, each
  binary's count is held in `test-counts` as `browser`, and a canary that fails after waiting once on the page's loop
  must come out failed, counted as one, with its words read back.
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
  npm fetched for another repository, at a place only one machine has; node's own WebSocket speaks the protocol.
- **Blocking on the device inside libtest.** A test in a worker could block with `Atomics.wait`, but the browser
  resolves a device and a readback on the same thread's loop, which a blocked thread never runs.
- **WebGPU under node.** node has no WebGPU, and the packages that add one are native code fetched from npm.
- **Leaving the backend untested.** The browser tests found a fault on their first run: a readback asked the device to
  wait, which a browser's WebGPU cannot do, so every readback in a browser failed.

## Consequences

- `./check` needs two more things installed: wasm-bindgen's command line at the lock's version, and a Chromium that
  offers WebGPU (Playwright's headless shell, or one `RF_BROWSER` names). AGENTS.md says so.
- The gpu crate's WebAssembly tests run: its 3 list tests and 3 shader tests are counted as `browser` in
  `test-counts`, where they were 0 under node. In SwiftShader the display table came within 1.8e-6 of its oracle, inside
  the same 1e-5 bound llvmpipe is held to.
- Its tests are written in `tests!`, and a test there returns what it found and panics to fail.
- A trial on a hardware GPU runs the same binaries through the same runner (`--trial`, `--cdp`), where no bound is held
  and each is measured instead (`docs/trials-results.md`).
- The browser on Windows (Playwright's `chrome-headless-shell-win64`) is looked for, but the gate has not been run
  there: the Windows trial drove the person's own Chrome from WSL.
