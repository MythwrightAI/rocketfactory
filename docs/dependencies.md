# Outside crates

Every package in a `Cargo.lock` of the repository that is not one of the workspace's own crates comes in only by the
owner's word ([decision 0004](decisions/0004-outside-crates-by-the-owners-word.md)). This file keeps each admission:
the owner's words and date, what the crate is for, how it is declared, every package it adds with its version and its
checksum, where it is built and how it runs, the features each is built with, and what runs code on the machine at
build time. The lists are taken from cargo, never from memory or by hand. The table of packages under each admission
is written by `tools/dependency-table` from the lock (each package's checksum), `cargo metadata --offline --locked`
(each package's `custom-build` and `proc-macro` targets, its `links` key, and the lock's edges) and `cargo tree
--offline --locked --workspace -e normal,build,dev --target <triple> --format '{p}|{f}'` (each version's features as
cargo turns them on) for Linux (`x86_64-unknown-linux-gnu`), WebAssembly (`wasm32-unknown-unknown`), Windows
(`x86_64-pc-windows-msvc`) and macOS (`aarch64-apple-darwin`); `tools/dependency-table --counts` gives the counts the
prose cites, and `tools/dependency-table <folder>` writes the same for another Cargo project of the repository. What a
lane's own builds compiled and ran (`target/debug/build/`, `target/debug/deps/*.so`) is said beside it.

**The gate reads this file.** `./check`'s `locks` step (card rocketfactory-27) holds every `Cargo.lock` in the
repository to it, the workspace's, a tool's own project's and the trials' (`target/` and `.lanes/` aside):

- An admission is a heading `## <n>. ...` with a line under it that begins `**The owner's word, <date>**`. Its
  packages are the rows of a table headed `| package | version | checksum |` (more columns may follow). A package in
  a lock must be such a row, at that name, version and checksum; a lock that has any other fails, and the failure
  gives the row to write. The set is one for the whole repository: a package admitted at a version and checksum is
  the same code in whichever lock has it. Which project may use it, and with which features, the lock does not show:
  the review of each change holds that (decision 0004, What counts).
- A `links` key is let in only for a package named in the table under "The `links` keys admitted under decision
  0005", at that version, with that key.
- The trials' packages that no admission covers are the rows under "The trials' locks: held as they came in, not
  admitted". They are not admitted. The gate lets a lock under `trials/` have exactly those and says so on every run,
  until the owner's word turns them into an admission or takes them out.
- A table with any other heading (what runs at build time, below) is prose to the gate.

## 1. wgpu 31.0.1, for rocketfactory-gpu (card rocketfactory-31)

**The owner's word, 2026-12-14**, on decision 0004 ("yeah lets do that, accept recommendations") and as card
rocketfactory-31 records it: "bring wgpu in now, as the start of raster M1, instead of a naga check. wgpu 31.0.1 is in
the cargo cache (31 and 30); admitted under decision 0004 as the workspace's first outside dependency: minimal
features (default-features = false) plus a backend per platform (vulkan on Linux and Windows, dx12 on Windows, metal
on macOS, webgpu for wasm32), and wgsl." The council reviews it before it lands. Its review (three seats, reject at 99fc8a3)
asked the owner four things, answered below (What the owner answered).

**What it is for.** The GPU rung of every op (docs/spec.md, The architecture: `gpu`, wgpu passes, one WGSL source
for native and the browser). It is the device the engines draw and compute on, natively through the system's own
graphics API and in a browser through WebGPU, and it brings naga, which compiles and validates every WGSL shader. In
`./check` it runs every shader the crates ship on a software adapter against its CPU oracle, which a parse alone
(naga by itself, card rocketfactory-23) could not do. Nothing admitted does any of this, and writing a WebGPU
implementation over Vulkan, Direct3D 12 and Metal is not a job to take on beside the engines.

**How it is declared.** Once, in the root `Cargo.toml`: `wgpu = { version = "31.0.1", default-features = false,
features = ["std", "wgsl"] }`. `rocketfactory-gpu` takes it as `{ workspace = true }`, and turns on one backend for
each platform in its own `[target.'cfg(...)'.dependencies]`: `vulkan` on Linux and Windows, `dx12` on Windows,
`metal` on macOS, `webgpu` on `wasm32`. Cargo's resolver (3) turns a target's features on only for that target, so a
Linux build has Vulkan and nothing else. No OpenGL (`gles`), no `webgl`, no SPIR-V or GLSL input, no `static-dxc`.
`std` is named because wgpu's `std` feature is its standard library support; nothing smaller builds the backends.

**What it adds.** The lock had no outside package; it now has 115, all from crates.io, each with a checksum, none
from git, a path or another registry, and no `[patch]` or `[replace]`. Built for at least one of the four platforms:
101. Linux builds 64 of them, WebAssembly 50, Windows 75, macOS 65 (`tools/dependency-table --counts`; Windows and
macOS were resolved, not built, in this lane). The lock regenerated from nothing (`cargo generate-lockfile
--offline`, from the cargo cache) is the committed lock, byte for byte. 14 are in the lock and built for none of those with the features asked for: optional
dependencies of a feature nobody turns on (serde, serde_core and serde_derive, termcolor, winapi-util and windows-sys,
under codespan-reporting's; dispatch2 and objc2-io-surface, under the Apple crates'), or dependencies of another
target (android_system_properties for Android, redox_syscall for Redox, crunchy for `spirv`, portable-atomic and
portable-atomic-util for a target without native atomics, and tokio, below). They count all the same, as crunchy did
in decision 0004.

**What runs code on the machine at build time**, from cargo metadata, checked against what this lane's builds (Linux
and WebAssembly) compiled and ran:

| How it runs | Ran in this lane's builds | Only in a build for Windows or macOS, or for no target here |
|---|---|---|
| A build script (23) | ash, crossbeam-utils, libc, libm, naga, num-traits, parking_lot_core, proc-macro2, quote, rustversion, thiserror, wasm-bindgen, wasm-bindgen-shared, wgpu, wgpu-core, wgpu-hal, zerocopy (17) | objc2 (macOS); crunchy, portable-atomic, portable-atomic-util, serde, serde_core (no target built here) |
| A procedural macro (11) | bytemuck_derive, document-features, macro_rules_attribute-proc_macro, pastey, rustversion, thiserror-impl, wasm-bindgen-macro, zerocopy-derive (8) | windows-implement, windows-interface (Windows); serde_derive (none) |
| Used by those, so run at build time too | autocfg, bumpalo, cfg_aliases, litrs, proc-macro2, quote, syn 2.0.119, syn 3.0.10, unicode-ident, wasm-bindgen-macro-support, wasm-bindgen-shared | |

No build script compiles C or calls a C toolchain: none of `cc`, `cmake`, `pkg-config` or `bindgen` is in the lock.
ash's build script links the Vulkan library only under its `linked` feature, which nothing turns on (wgpu-hal takes
ash `loaded`, and opens the library at run time). wasm-bindgen-shared's runs `git rev-parse HEAD` in its own folder,
and hashes two of its own files. Each build script and procedural macro runs with the rights of whoever builds; the
workspace's `forbid(unsafe_code)` does not reach these crates, and wgpu, wgpu-hal, ash, the `windows` and `objc2`
crates and others use `unsafe` throughout, as a binding to a graphics API must.

**What the owner answered, 2026-12-14**, on the four things the council asked of them before it would approve
(review of lane rocketfactory-31 at 99fc8a3; claude, codex and opus):

1. **A `links` key: kept, and decision 0005 accepted.** wasm-bindgen-shared 0.2.130 (WebAssembly only, through
   wgpu's `webgpu`) declares `links = "wasm_bindgen"`, which decision 0004 refuses whatever the word unless a later
   decision admits it. It links nothing: wasm-bindgen uses the key so that two versions of itself can never be built
   into one program, and its build script prints environment variables and nothing about linking. The council
   preferred taking `webgpu` out; the owner kept the WebGPU backend, so [decision
   0005](decisions/0005-a-links-key-that-links-nothing.md) is accepted, wasm-bindgen-shared its first. Nothing runs
   the backend yet: card rocketfactory-32 runs every shader through it in headless Chromium's software WebGPU in
   `./check`, and on the RTX 4070 Ti in Windows Chrome as a trial ("We should be able to test on windows"). Until it
   lands the gpu crate's WebAssembly tests are built with none, and AGENTS.md says the backend is untested.
2. **The graphics driver in the engine's process: yes.** Nothing is compiled from C at build time, but a native
   backend calls the system's graphics driver, inside the engine's process: on Linux the Vulkan loader, opened at
   run time (`libvulkan.so.1`, through ash and libloading), and the driver it loads; on Windows `d3d12.dll`,
   `dxgi.dll` and the Vulkan loader, the first two named as imports through windows-link's `raw-dylib`; on macOS the
   Metal and QuartzCore frameworks, linked through objc2's `#[link(kind = "framework")]`. wgpu turns on wgpu-core's
   `renderdoc` feature for every native build, and no feature of ours can turn it off; it attaches to RenderDoc's
   library only if it is already loaded in the process (`RTLD_NOLOAD` on Unix), and loads nothing itself. AGENTS.md
   (Security, The graphics driver, in the process) records the answer.
3. **No vendoring.** wgpu is a normal dependency of an engine crate, so its code ships, natively and in WebAssembly,
   and decision 0004 named vendoring the sources as "the next step if outside crates ever ship in an engine". The
   owner's answer: crates come from the cargo cache, held by the lock's checksums, and are not vendored. AGENTS.md
   (Security, Outside crates from the cargo cache) records it.
4. **A gate that cannot pass on macOS: accepted.** The GPU tests hold every shader to its oracle on a software
   adapter, and Metal has none. `./check` says so in a sentence first when it runs on macOS (its `platform` step),
   and AGENTS.md says so.

The council's last condition was in the code: `Adapter::Fastest`'s documentation says the bounds the tests hold a
shader to hold on llvmpipe alone (the RTX 4070 Ti was 2.2e-3 from the display table's oracle).

**Named directly by the browser tests (card rocketfactory-32).** `rocketfactory-gpu`'s tests name `wasm-bindgen`
0.2.130 and `wasm-bindgen-futures` 0.4.80 as dev-dependencies for `wasm32` alone, to export each test to a page and
await it ([decision 0018](decisions/0018-the-gpu-tests-run-in-a-browser.md)). Both came into the lock with wgpu's
`webgpu` backend under this admission, and are declared in the root at those versions with the features wgpu builds them
with (`default-features = false`, `std`). The lock gains the two edges and no package, and `tools/dependency-table`
writes the same table and counts before and after, so no version or feature changes. The browser tests ran the
backend for the first time, and the `links` key's crate with it.

**tokio, in the lock.** tokio 1.54.2 is there only through wasm-bindgen-futures, for `cfg(all(target_os =
"emscripten", wasm_bindgen_unstable_tokio))`, a target and an unstable cfg nothing here builds, with its `rt` and
`time` features. tokio's sockets are all behind its `net` feature, which brings mio and socket2. The sockets gate,
which refused tokio by name, now refuses it when `net` is on anywhere in the tree (or when cargo cannot say), and
still refuses mio, socket2 and the rest by name. A path crate named tokio planted with `net` as a dev-dependency was
refused (FAIL sockets), and without `net` let through.

**The packages**, each with its version, its checksum in the lock, the platforms that build it, how it runs, and the
features it is built with on them (one list where they agree, else each platform's), as `tools/dependency-table`
writes it. "Compiled in" is code compiled into the crate's builds; "no target built with these features" is in the
lock alone. The table first given here was read from cargo's feature graph by crate name: it ran two versions of a
crate together (hashbrown 0.16 and 0.17, syn 2 and 3) and named a `default` feature, or a `dep:` edge, where none is
turned on. This one is each version's own, as cargo builds it.

| package | version | checksum | built for | how it runs | features |
|---|---|---|---|---|---|
| allocator-api2 | 0.2.22 | `57b212daf2e827b1ccdd778b7eb48ba433e58cb0e4f27b43cd6b7a608425a014` | Linux, Windows | compiled in | `alloc` |
| android_system_properties | 0.1.7 | `204ddd8b860c1ff4b89d3cef1d23180caa4d0c34d34c9c2b009bc441ffb94d0f` | no target built with these features | compiled in | none |
| arrayvec | 0.7.9 | `47a64a0fd06e123e9e3cf3ad01432af17dcab8185e8023edcf184fe696f9675d` | Linux, wasm32, Windows, macOS | compiled in | none |
| ash | 0.38.0+1.3.281 | `0bb44936d800fea8f016d7f2311c6a4f97aebd5dc86f09906139ec848cf3a46f` | Linux, Windows | build script | `debug`, `default`, `libloading`, `loaded`, `std` |
| autocfg | 1.5.1 | `f2032f911046de80f0a198e0901378627c33f59ea0ac00e363d481118bd70a53` | Linux, Windows, macOS | used at build time | none |
| bit-set | 0.11.1 | `56d87354e4229f54a44f7bf2435906a4656dba36026ab6eaca629a2c436a691c` | Linux, Windows, macOS | compiled in | none |
| bit-vec | 0.10.2 | `72503af1e72be411d74ca45cd6b309878fcb35354e252fc2a3a8bda3a97082a0` | Linux, Windows, macOS | compiled in | none |
| bitflags | 2.13.2 | `3ded4057c258ba199e2d26386d3af3780957ecaee6c4ef4041c6b4b8b97c0b06` | Linux, wasm32, Windows, macOS | compiled in | Linux/wasm32/Windows: none; macOS: `std` |
| block2 | 0.6.2 | `cdeb9d870516001442e364c5220d3574d2da8dc765554b4a617230d33fa58ef5` | macOS | compiled in | `alloc`, `default`, `std` |
| bumpalo | 3.20.4 | `87a0cf66fd1eb2fb7b822cb78370d82303750809bc6ba855f3f58e517d3238db` | wasm32 | used at build time | `default` |
| bytemuck | 1.25.2 | `95832e849adfb21180ccb6826a99da14e5d266ae5c2e668e1602cf234f153797` | Linux, wasm32, Windows, macOS | compiled in | `bytemuck_derive`, `derive`, `extern_crate_alloc`, `min_const_generics` |
| bytemuck_derive | 1.12.1 | `6a1f896587b6f2c069c73d2f0913e2d590c3990285cd2f0b6aa02b786b4c679c` | Linux, wasm32, Windows, macOS | procedural macro | none |
| cfg-if | 1.0.5 | `4e7648175b45a9a48536d676f68d918270699102aa8dab5496df06904c914600` | Linux, wasm32, Windows, macOS | compiled in | none |
| cfg_aliases | 0.2.2 | `f079e83a288787bcd14a6aea84cee5c87a67c5a3e660c30f557a3d24761b3527` | Linux, wasm32, Windows, macOS | used at build time | none |
| codespan-reporting | 0.13.1 | `af491d569909a7e4dee0ad7db7f5341fef5c614d5b8ec8cf765732aba3cff681` | Linux, Windows, macOS | compiled in | none |
| concurrent-queue | 2.5.0 | `4ca0197aee26d1ae37445ee532fefce43251d24cc7c166799f4d46817f1d3973` | Linux, wasm32, Windows, macOS | compiled in | `std` |
| crossbeam-utils | 0.8.23 | `a31eee39dddec8330830986fcd7625edb5a24ec90ea038215273bbc3adb08ac6` | Linux, wasm32, Windows, macOS | build script | none |
| crunchy | 0.2.4 | `460fbee9c2c2f33933d720630a6a0bac33ba7053db5344fac858d4b8952d77d5` | no target built with these features | build script | none |
| dispatch2 | 0.3.1 | `1e0e367e4e7da84520dedcac1901e4da967309406d1e51017ae1abfb97adbd38` | no target built with these features | compiled in | none |
| document-features | 0.2.12 | `d4b8a88685455ed29a21542a33abd9cb6510b6b129abadabdcef0f4c55bc8f61` | Linux, wasm32, Windows, macOS | procedural macro | `default` |
| equivalent | 1.0.3 | `00d174d5400e5e8fd687ad1049e2f578285fa914201b1af7e8b112a4546bd826` | Linux, wasm32, Windows, macOS | compiled in | none |
| foldhash | 0.2.0 | `77ce24cb58228fbb8aa041425bb1050850ac19177686ea6e0f41a70416f56fdb` | Linux, wasm32, Windows, macOS | compiled in | none |
| futures-core | 0.3.34 | `92d699e522242e69e3003b94ecc1f960f3a5e015aa7c5d7486e65ad01dd94f5e` | wasm32 | compiled in | `alloc`, `std` |
| futures-task | 0.3.34 | `cd417de3d1d015fc3bfd2b1ea46dfc7bab72ef86f1cc7cc9c78e728b34a6d1fd` | wasm32 | compiled in | `alloc`, `std` |
| futures-util | 0.3.34 | `0d50a92467f8ba5dd6e3ee5d4bd04d73ab2e4e1c44474a0674821dfce14b79bc` | wasm32 | compiled in | `alloc`, `slab`, `std` |
| gpu-allocator | 0.28.0 | `51255ea7cfaadb6c5f1528d43e92a82acb2b96c43365989a28b2d44ee38f8795` | Linux, Windows | compiled in | Linux: `hashbrown`, `vulkan`; Windows: `d3d12`, `hashbrown`, `vulkan` |
| half | 2.7.1 | `6ea2d84b969582b4b1864a92dc5d27cd2b77b622a8d79306834f1be5ba20d84b` | Linux, Windows, macOS | compiled in | `num-traits` |
| hashbrown | 0.16.1 | `841d1cc9bed7f9236f321df977030373f4a4163ae1a7dbfe1a51a2c1a51d9100` | Linux, Windows | compiled in | `allocator-api2`, `default`, `default-hasher`, `equivalent`, `inline-more`, `raw-entry` |
| hashbrown | 0.17.2 | `735eaa21a6a5ffb2e84362faaeb90c05ba8e19797ca30428478cb6ea3a4921bc` | Linux, wasm32, Windows, macOS | compiled in | `default-hasher`, `inline-more` |
| indexmap | 2.15.0 | `79f7d9f3c5adb32b20c91a75e49ba642d67cf8a0c3df7432e685f2bfefa14b78` | Linux, wasm32, Windows, macOS | compiled in | none |
| js-sys | 0.3.107 | `8dc09d2154098bbf4ef54eab6b117a3c24cbbffe94046b16ee6d6d4510584d3a` | wasm32 | compiled in | `std` |
| libc | 0.2.191 | `65cd87c9a6d60536580b316ad985726104730a5151c99845f2490428ef91240a` | Linux, macOS | build script | `default`, `std` |
| libloading | 0.8.9 | `d7c4b02199fee7c5d21a5ae7d8cfa79a6ef5bb2fc834d6e9058e89c825efdc55` | Linux, Windows, macOS | compiled in | none |
| libm | 0.2.16 | `b6d2cec3eae94f9f509c767b45932f1ada8350c4bdb85af2fcab4a3c14807981` | Linux, Windows, macOS | build script | `arch`, `default` |
| litrs | 1.1.0 | `02b614978e47ce529faee66579f2b2fe19c94aa96d910a6a9a8043b2b02d8175` | Linux, wasm32, Windows, macOS | used at build time | none |
| lock_api | 0.4.14 | `224399e74b87b5f3557511d98dff8b14089b3dadafcab6bb93eab67d3aace965` | Linux, wasm32, Windows, macOS | compiled in | `atomic_usize`, `default` |
| log | 0.4.35 | `5d15f86d12da44cd8d4ec3c73984537eb7f4cadcb9776a575a0a8a05ca11005c` | Linux, wasm32, Windows, macOS | compiled in | none |
| macro_rules_attribute | 0.2.3 | `b3ae8f6d608c795738406608304d30a2dfbdc8e58e44f7ba43236da5208ded3c` | Linux, wasm32, Windows, macOS | compiled in | `default` |
| macro_rules_attribute-proc_macro | 0.2.3 | `fc04a4c58212d57930a24bf47d3fa87485264a3a054e9c10e042eb373573ad3c` | Linux, wasm32, Windows, macOS | procedural macro | none |
| naga | 31.0.1 | `17ba9a16a6cd50901d4f029de1ad351bd014bcc23d883c66f1911b0f27b7f508` | Linux, Windows, macOS | build script | Linux: `default`, `spv-out`, `wgsl-in`; Windows: `default`, `hlsl-out`, `spv-out`, `wgsl-in`; macOS: `default`, `msl-out`, `wgsl-in` |
| naga-types | 31.0.1 | `2428c828d90a9e4a88a0ad1a1e963136a5ae7e852c3bd9c120d6e0cdafa80cc3` | Linux, wasm32, Windows, macOS | compiled in | `std` |
| num-traits | 0.2.19 | `071dfc062690e90b734c0b2273ce72ad0ffa95f0c74596bc250dcfd960262841` | Linux, Windows, macOS | build script | `libm` |
| objc2 | 0.6.5 | `08849bbd4767dfae9457696856ae1c84fe4e0281bbe4a7abff2d0e06fb7981f8` | macOS | build script | `alloc`, `default`, `std` |
| objc2-core-foundation | 0.3.2 | `2a180dd8642fa45cdb7dd721cd4c11b1cadd4929ce112ebd8b9f5803cc79d536` | macOS | compiled in | `CFArray`, `CFAttributedString`, `CFCGTypes`, `CFCalendar`, `CFCharacterSet`, `CFData`, `CFDate`, `CFDictionary`, `CFError`, `CFFileSecurity`, `CFLocale`, `CFMachPort`, `CFMessagePort`, `CFRunLoop`, `CFSet`, `CFStream`, `CFURL`, `alloc`, `bitflags`, `objc2`, `std` |
| objc2-core-graphics | 0.3.2 | `e022c9d066895efa1345f8e33e584b9f958da2fd4cd116792e15e07e4720a807` | macOS | compiled in | `CGColor`, `CGColorSpace`, `CGContext`, `CGPath`, `alloc`, `objc2`, `std` |
| objc2-encode | 4.1.0 | `ef25abbcd74fb2609453eb695bd2f860d389e457f67dc17cafc8b8cbc89d0c33` | macOS | compiled in | `alloc`, `std` |
| objc2-foundation | 0.3.2 | `e3e0adef53c21f888deb4fa59fc59f7eb17404926ee8a6f59f5df0fd7f9f3272` | macOS | compiled in | `NSArray`, `NSBundle`, `NSData`, `NSDictionary`, `NSEnumerator`, `NSError`, `NSGeometry`, `NSKeyValueObserving`, `NSNull`, `NSObjCRuntime`, `NSObject`, `NSProcessInfo`, `NSRange`, `NSString`, `NSThread`, `NSURL`, `NSValue`, `alloc`, `bitflags`, `objc2-core-foundation`, `std` |
| objc2-io-surface | 0.3.2 | `180788110936d59bab6bd83b6060ffdfffb3b922ba1396b312ae795e1de9d81d` | no target built with these features | compiled in | none |
| objc2-metal | 0.3.2 | `a0125f776a10d00af4152d74616409f0d4a2053a6f57fa5b7d6aa2854ac04794` | macOS | compiled in | `MTLAccelerationStructure`, `MTLAccelerationStructureCommandEncoder`, `MTLAccelerationStructureTypes`, `MTLAllocation`, `MTLArgument`, `MTLArgumentEncoder`, `MTLBlitCommandEncoder`, `MTLBlitPass`, `MTLBuffer`, `MTLCaptureManager`, `MTLCaptureScope`, `MTLCommandBuffer`, `MTLCommandEncoder`, `MTLCommandQueue`, `MTLComputeCommandEncoder`, `MTLComputePass`, `MTLComputePipeline`, `MTLCounters`, `MTLDataType`, `MTLDepthStencil`, `MTLDevice`, `MTLDrawable`, `MTLEvent`, `MTLGPUAddress`, `MTLIndirectCommandBuffer`, `MTLIndirectCommandEncoder`, `MTLLibrary`, `MTLLogState`, `MTLPipeline`, `MTLPixelFormat`, `MTLRenderCommandEncoder`, `MTLRenderPass`, `MTLRenderPipeline`, `MTLResidencySet`, `MTLResource`, `MTLSampler`, `MTLStageInputOutputDescriptor`, `MTLTexture`, `MTLTypes`, `MTLVertexDescriptor`, `alloc`, `bitflags`, `block2`, `std` |
| objc2-quartz-core | 0.3.2 | `96c1358452b371bf9f104e21ec536d37a650eb10f7ee379fff67d2e08d537f1f` | macOS | compiled in | `CALayer`, `CAMetalLayer`, `alloc`, `bitflags`, `objc2-core-foundation`, `objc2-core-graphics`, `objc2-metal`, `std` |
| once_cell | 1.21.4 | `9f7c3e4beb33f85d45ae3e3a1792185706c8e16d043238c593331cc7cd313b50` | Linux, wasm32, Windows, macOS | compiled in | `alloc`, `race`, `std` |
| ordered-float | 5.5.1 | `7f59006ce1e204c30956638535b74d317bca99477b9356dfaec54c37f6f600ab` | Linux, Windows | compiled in | none |
| parking_lot | 0.12.5 | `93857453250e3077bd71ff98b6a65ea6621a19bb0f559a85248955ac12c45a1a` | Linux, wasm32, Windows, macOS | compiled in | `default` |
| parking_lot_core | 0.9.12 | `2621685985a2ebf1c516881c026032ac7deafcda1a2c9b7850dc81e3dfcb64c1` | Linux, wasm32, Windows, macOS | build script | none |
| pastey | 0.2.3 | `2ee67f1008b1ba2321834326597b8e186293b049a023cdef258527550b9935b4` | Linux, wasm32, Windows, macOS | procedural macro | none |
| pin-project-lite | 0.2.19 | `f120c8d5021b34abd2f2ffd7ee96687cbcd6c54a3e68d86b6169f4a5cd480ffe` | wasm32 | compiled in | none |
| portable-atomic | 1.15.0 | `05c8b63e8d9609db387f0324918f81d68fe27748f084ef092fb35954d0539a85` | no target built with these features | build script | none |
| portable-atomic-util | 0.2.8 | `10ab3eb7f3becc3a1cbc4f2c6f20267996cfc1a6467a873763411b136a122715` | no target built with these features | build script | none |
| presser | 0.3.1 | `e8cf8e6a8aa66ce33f63993ffc4ea4271eb5b0530a9002db8455ea6050c77bfa` | Linux, Windows | compiled in | none |
| proc-macro2 | 1.0.107 | `985e7ec9bb745e6ce6535b544d84d6cd6f7ad8bd711c398938ae983b91a766d9` | Linux, wasm32, Windows, macOS | build script; used at build time | `default`, `proc-macro` |
| profiling | 1.0.18 | `3d595e54a326bc53c1c197b32d295e14b169e3cfeaa8dc82b529f947fba6bcf5` | Linux, wasm32, Windows, macOS | compiled in | none |
| quote | 1.0.47 | `1fbf4db142a473a8d80c26bbf18454ed458bf8d26c8219c331daecfdbd079001` | Linux, wasm32, Windows, macOS | build script; used at build time | `default`, `proc-macro` |
| range-alloc | 0.1.5 | `ca45419789ae5a7899559e9512e58ca889e41f04f1f2445e9f4b290ceccd1d08` | Windows | compiled in | none |
| raw-window-handle | 0.6.2 | `20675572f6f24e9e76ef639bc5552774ed45f1c30e2951e1e99c59888861c539` | Linux, wasm32, Windows, macOS | compiled in | `alloc`, `std` |
| raw-window-metal | 1.1.0 | `40d213455a5f1dc59214213c7330e074ddf8114c9a42411eb890c767357ce135` | macOS | compiled in | `alloc`, `default`, `std` |
| redox_syscall | 0.5.18 | `ed2bf2547551a7053d6fdfafda3f938979645c44812fbfcda098faae3f1a362d` | no target built with these features | compiled in | none |
| renderdoc-sys | 1.1.0 | `19b30a45b0cd0bcca8037f3d0dc3421eaf95327a17cad11964fb8179b4fc4832` | Linux, Windows | compiled in | none |
| rustc-hash | 1.1.0 | `08d43f7aa6b08d49f382cde6a7982047c3426db949b1424bc4b7ec9ae12c6ce2` | Linux, wasm32, Windows, macOS | compiled in | none |
| rustversion | 1.0.23 | `cf54715a573b99ac80df0bc206da022bcd442c974952c7b9720069370852e21f` | wasm32 | build script; procedural macro | none |
| scopeguard | 1.2.0 | `94143f37725109f92c262ed2cf5e59bce7498c01bcc1502d7b9afe439a4e9f49` | Linux, wasm32, Windows, macOS | compiled in | none |
| serde | 1.0.230 | `8437a8b4601ee770ce0c773480d21c760ee62f8fd64acfa662c4ab70a984f7a9` | no target built with these features | build script | none |
| serde_core | 1.0.230 | `10d1b8f4d9b0d838d1d99669695e4f1624eee663c864b8082bf19e9ee97d9d28` | no target built with these features | build script | none |
| serde_derive | 1.0.230 | `b0ae7ca74a3d1f19b1f0505dd53c9be96d8f4b54175516764124da7422cfb85e` | no target built with these features | procedural macro | none |
| slab | 0.4.12 | `0c790de23124f9ab44544d7ac05d60440adc586479ce501c1d6d7da3cd8c9cf5` | wasm32 | compiled in | `std` |
| smallvec | 1.16.6 | `3244542535d5de959d90ec55d1b5ff0fd2bb7b1310223907d5f11932847f7b59` | Linux, wasm32, Windows, macOS | compiled in | Linux/Windows/macOS: `union`; wasm32: none |
| spirv | 0.4.0+sdk-1.4.341.0 | `d9571ea910ebd84c86af4b3ed27f9dbdc6ad06f17c5f96146b2b671e2976744f` | Linux, Windows | compiled in | none |
| static_assertions | 1.1.0 | `a2eb9349b6444b326872e140eb1cf5e7c522154d69e7a0ffb0fb81c06b37543f` | Linux, wasm32, Windows, macOS | compiled in | none |
| syn | 2.0.119 | `872831b642d1a07999a962a351ed35b955ea2cfc8f3862091e2a240a84f17297` | Linux, Windows, macOS | used at build time | `clone-impls`, `default`, `derive`, `full`, `parsing`, `printing`, `proc-macro` |
| syn | 3.0.10 | `4ae9ccbea3a7b0b09443036490c8f34a8b1b760fd345e5c0dae0aac718faea79` | Linux, wasm32, Windows, macOS | used at build time | Linux/Windows/macOS: `clone-impls`, `default`, `derive`, `parsing`, `printing`, `proc-macro`; wasm32: `clone-impls`, `default`, `derive`, `extra-traits`, `full`, `parsing`, `printing`, `proc-macro`, `visit`, `visit-mut` |
| termcolor | 1.4.1 | `06794f8f6c5c898b3275aebefa6b8a1cb24cd2c6c79397ab15774837a0bc5755` | no target built with these features | compiled in | none |
| thiserror | 2.0.21 | `09e52cb86a36cede5cb101bf8908837b3e4c6e5e59fe7fd85c23fb56200d189e` | Linux, Windows, macOS | build script | none |
| thiserror-impl | 2.0.21 | `fe5197923287db20a58125f0bc85c062f7f2c892de97b18c356f9efb14b28524` | Linux, Windows, macOS | procedural macro | none |
| tokio | 1.54.2 | `f7702d3d4e86c25d85d951165f46c3ca888d603a63ed730268bec62f60d67312` | no target built with these features | compiled in | none |
| unicode-ident | 1.0.27 | `a2c754d6c33795a1c324727428e5a7dedb5b06195f9890bdbcba760d3e246563` | Linux, wasm32, Windows, macOS | used at build time | none |
| unicode-width | 0.2.3 | `ca718471876992059f251e33aafc334346ada08042b7661dd1fe313a9bced557` | Linux, Windows, macOS | compiled in | `cjk`, `default` |
| wasm-bindgen | 0.2.130 | `a0181c14ddd6c7b8b0b0132a5f1ea2f32be0d893cd3ea97b6e3b28886b8a3d1c` | wasm32 | build script | `std` |
| wasm-bindgen-futures | 0.4.80 | `5e14e0327cb5368ad60ccb22d04a9827a693c95a926d8d125e9fa39e0baec501` | wasm32 | compiled in | `std` |
| wasm-bindgen-macro | 0.2.130 | `6e931a02a39abdbf66966fc35902b5ed58344750a70885bed4ebb3d8eaf28ed9` | wasm32 | procedural macro | none |
| wasm-bindgen-macro-support | 0.2.130 | `2ca4b54280e455bd831e33a6b8e734baf432fe63fbc35c42ac14ce67a043a53a` | wasm32 | used at build time | none |
| wasm-bindgen-shared | 0.2.130 | `3b1f9c3798725016c6ee5f2f57869ec0831e8bbc0ab0310a86e787e97f41389e` | wasm32 | build script; used at build time; `links = "wasm_bindgen"` | none |
| web-sys | 0.3.107 | `d7d179596ff5ec0f6de4db64d54011bde6289cc49603d3a6e4ce3f329207ab88` | wasm32 | compiled in | `Document`, `Element`, `Event`, `EventTarget`, `HtmlCanvasElement`, `HtmlElement`, `HtmlImageElement`, `HtmlMediaElement`, `HtmlVideoElement`, `ImageBitmap`, `ImageData`, `MediaQueryList`, `Navigator`, `Node`, `NodeList`, `OffscreenCanvas`, `VideoFrame`, `Window`, `WorkerGlobalScope`, `WorkerNavigator`, `std` |
| wgpu | 31.0.1 | `317ad7329421c30fe5a69a906f730dc07af8a20df6341d9289fcff9af7a9b4cf` | Linux, wasm32, Windows, macOS | build script | Linux: `std`, `vulkan`, `wgsl`; wasm32: `std`, `web`, `webgpu`, `wgsl`; Windows: `dx12`, `std`, `vulkan`, `wgsl`; macOS: `metal`, `std`, `wgsl` |
| wgpu-core | 31.0.1 | `6db6d9be1e22e62742c9471baaa551f6a24accc60ae49deb1c57e43555072827` | Linux, Windows, macOS | build script | Linux: `default`, `portable-atomic`, `renderdoc`, `std`, `vulkan`, `wgpu-core-deps-linux-android-bsd`, `wgsl`; Windows: `default`, `dx12`, `portable-atomic`, `renderdoc`, `std`, `vulkan`, `wgpu-core-deps-windows`, `wgsl`; macOS: `default`, `metal`, `portable-atomic`, `renderdoc`, `std`, `wgpu-core-deps-apple`, `wgsl` |
| wgpu-core-deps-apple | 31.0.1 | `a7e39e024e1959e515a4f8d25a9b5210e0dc241d9fba1db8d1dd627dfa3f5b58` | macOS | compiled in | `metal` |
| wgpu-core-deps-linux-android-bsd | 31.0.1 | `6678f1b473c26671bcf09fe0e751e56e99a474292e5db391d4fbd459840c520b` | Linux | compiled in | `renderdoc`, `vulkan` |
| wgpu-core-deps-windows | 31.0.1 | `e74fbf1552b6da5fde02f849a941b88f3758e739f1a4d28eef9a5bce03b7a0c9` | Windows | compiled in | `dx12`, `renderdoc`, `vulkan` |
| wgpu-hal | 31.0.1 | `97ba5a341557bbb85a670e1f710ea500d069013d4add5b23eea7548a3755e2db` | Linux, Windows, macOS | build script | Linux: `portable-atomic`, `renderdoc`, `vulkan`; Windows: `dx12`, `portable-atomic`, `renderdoc`, `vulkan`; macOS: `metal`, `portable-atomic` |
| wgpu-naga-bridge | 31.0.1 | `c4f06350741a4f03d1e075819766f5424b5fd5dafa7b3d150db2d1bda3901229` | Linux, Windows, macOS | compiled in | none |
| wgpu-sync | 31.0.1 | `3d69b34b28350a5c6690d7023ebf72be32c9d1abed381045a0b6bdc067f20ba8` | Linux, wasm32, Windows, macOS | compiled in | `portable-atomic`, `std` |
| wgpu-types | 31.0.1 | `0862eb6089dfbf04cf0a669346e700bd80299dba6c523c648b0d3fa57b155878` | Linux, wasm32, Windows, macOS | compiled in | Linux/Windows/macOS: `std`; wasm32: `std`, `web` |
| winapi-util | 0.1.11 | `c2a7b1c03c876122aa43f3020e6c3c3ee5c05081c9a00739faf7503aeba10d22` | no target built with these features | compiled in | none |
| windows | 0.62.2 | `527fadee13e0c05939a6a05d5bd6eec6cd2e3dbd648b9f8e447c6518133d8580` | Windows | compiled in | `Win32`, `Win32_Devices`, `Win32_Devices_DeviceAndDriverInstallation`, `Win32_Devices_Display`, `Win32_Foundation`, `Win32_Graphics`, `Win32_Graphics_Direct3D`, `Win32_Graphics_Direct3D12`, `Win32_Graphics_Direct3D_Dxc`, `Win32_Graphics_Direct3D_Fxc`, `Win32_Graphics_DirectComposition`, `Win32_Graphics_Dxgi`, `Win32_Graphics_Dxgi_Common`, `Win32_Graphics_Gdi`, `Win32_Security`, `Win32_System`, `Win32_System_Diagnostics`, `Win32_System_Diagnostics_Debug`, `Win32_System_Kernel`, `Win32_System_Performance`, `Win32_System_Threading`, `Win32_UI`, `Win32_UI_WindowsAndMessaging`, `default`, `std` |
| windows-collections | 0.3.2 | `23b2d95af1a8a14a3c7367e1ed4fc9c20e0a26e79551b1454d72583c97cc6610` | Windows | compiled in | `std` |
| windows-core | 0.62.2 | `b8e83a14d34d0623b51dce9581199302a221863196a1dde71a7663a4c2be9deb` | Windows | compiled in | `std` |
| windows-future | 0.3.2 | `e1d6f90251fe18a279739e78025bd6ddc52a7e22f921070ccdc67dde84c605cb` | Windows | compiled in | `std` |
| windows-implement | 0.60.2 | `053e2e040ab57b9dc951b72c264860db7eb3b0200ba345b4e4c3b14f67855ddf` | Windows | procedural macro | none |
| windows-interface | 0.59.3 | `3f316c4a2570ba26bbec722032c4099d8c8bc095efccdc15688708623367e358` | Windows | procedural macro | none |
| windows-link | 0.2.1 | `f0805222e57f7521d6a62e36fa9163bc891acd422f971defe97d64e70d0a4fe5` | Windows | compiled in | none |
| windows-numerics | 0.3.1 | `6e2e40844ac143cdb44aead537bbf727de9b044e107a0f1220392177d15b0f26` | Windows | compiled in | `std` |
| windows-result | 0.4.1 | `7781fa89eaf60850ac3d2da7af8e5242a5ea78d1a11c49bf2910bb5a73853eb5` | Windows | compiled in | `std` |
| windows-strings | 0.5.1 | `7837d08f69c77cf6b07689544538e017c1bfcf57e34b4c0ff58e6c2cd3b37091` | Windows | compiled in | `std` |
| windows-sys | 0.61.2 | `ae137229bcbd6cdf0f7b80a31df61766145077ddf49416a728b02cb3921ff3fc` | no target built with these features | compiled in | none |
| windows-threading | 0.2.1 | `3949bd5b99cafdf1c7ca86b43ca564028dfe27d66958f2470940f73d86d75b37` | Windows | compiled in | none |
| zerocopy | 0.8.66 | `cba8a86aee14fc8cc6c208af60854b3d4ab7185a9a369a12c648faa2716ff42a` | Linux, Windows, macOS | build script | `derive`, `simd`, `zerocopy-derive` |
| zerocopy-derive | 0.8.66 | `f89bca3b96ceb3cfcb4572790402f977442270d252b9a8504ebc258760c55f94` | Linux, Windows, macOS | procedural macro | none |

## wasm-bindgen used directly by rocketfactory-wasm (card rocketfactory-44): the owner's go-ahead, 2026-12-15

Host M1 (decision next-a-session-served-by-a-worker-and-a-native-host) puts the engine in a browser's worker behind wasm-bindgen's exports. `rocketfactory-wasm`
names `wasm-bindgen` directly, declared once in the root `Cargo.toml` as `wasm-bindgen = { version = "0.2.130",
default-features = false, features = ["std"] }`. That is the version and checksum admission 1 already holds through
wgpu, so the lock gains no package, and the locks step passes. It is a new use of an admitted crate all the same:
until then only wgpu's WebGPU backend used it, and the browser tests since (decision 0018). Decision 0004 leaves such a use to the owner, whose word was asked here
and on card rocketfactory-44. **The owner gave the go-ahead on 2026-12-15**, with their word on the native host (it
speaks over its own standard input and output, on every system), as decision next-a-session-served-by-a-worker-and-a-native-host records.

- **Why it is needed.** A function exported from WebAssembly needs `#[unsafe(no_mangle)]`, which the workspace
  forbids outside `rocketfactory-simd`. wasm-bindgen's macro writes it in its own expansion, so the crate that uses it
  stays under `forbid(unsafe_code)`.
- **What else it brings.** At build time, `web/build` runs wasm-bindgen's command line, which writes the JavaScript
  the module imports. It must be the lock's version, 0.2.130, and is a program already on the machine: nothing is
  fetched. `./check` does not run it.

## The `links` keys admitted under decision 0005

[Decision 0005](decisions/0005-a-links-key-that-links-nothing.md): a crate with a `links` key may be admitted by the
owner's word when its build script links nothing, and each is named here with its admission. A new version is a new
row, its build script read again. `./check` asks cargo for every `links` key in the workspace's lock (and in any other
lock outside `trials/`) and fails on one that is not a row here.

| package | version | links | admitted | what its build script does (read in its source) |
|---|---|---|---|---|
| wasm-bindgen-shared | 0.2.130 | `wasm_bindgen` | 2026-12-14, with wgpu 31.0.1 (1, above; decision 0005) | prints two `cargo:rustc-env` lines (a hash of its own `src/lib.rs` and `src/tys.rs`, and the output of `git rev-parse HEAD` run in its own folder) and `cargo:rerun-if-changed`; links, searches for and compiles nothing |

## The trials' locks: held as they came in, not admitted

**Nothing in this section is admitted.** The trials' locks came into the repository with the trials (decisions 0002
and 0003, and the GPU trials after them), before decision 0004, which puts them to the owner "as a named set of their
own". That word has not been given. Until it is, `./check` holds the set exactly as it stands: a lock under `trials/`
may have the rows below, each at this version and checksum, and nothing else that is not admitted; no lock outside
`trials/` may have them; a row that no trial's lock has any more must be taken out; and every run of the gate says how
many are held so, and names the ones the decisions refuse whatever the word. When the owner speaks, this section
becomes an admission (a numbered heading, the owner's words and date, and a decision for what 0004 refuses), or the
rows go, with the locks that need them.

The trials' seven locks hold 111 outside packages between them, all from crates.io, each with a checksum:
`trials/gpu-rust` and `trials/display-gpu` 98 (the same 98: wgpu 30.0.0 with Vulkan alone, pollster and bytemuck),
`trials/rust` 18 (rayon and wasm-bindgen 0.2.126), `trials/cpp/join/desktop` 3 (cc and the two crates it uses),
`trials/codec-helper` 1 (`libc`, which the GPU trials' locks hold too), `trials/display-range` and
`trials/mojo/join/desktop` none. 77 of the 111 are packages admitted with wgpu 31.0.1 (1, above) at the same version
and checksum. The 34 below are covered by no admission.

**What the owner is asked**, since three of the 34 are refused by decision 0004 whatever the word, unless a decision
admits them:

- **cc 1.11.1, a crate that builds native code** (`trials/cpp/join/desktop`, with find-msvc-tools and shlex, which
  only it uses). The C++ trial's desktop join is a Rust host whose build script compiles the trial's C++ kernels with
  the system's C++ compiler and links them (`cc::Build`, in `build.rs` there). It is what the trial measured, and
  C++ lost (decision 0003). Either a decision admits cc for that trial alone, or the trial's Cargo project and its
  lock are taken out and its results kept.
- **Two `links` keys**, each of the kind decision 0005 admits by name, neither named yet: rayon-core 1.13.0
  (`links = "rayon-core"`; its build script prints `cargo:rerun-if-changed=build.rs` and nothing else, and its own
  comment says the key is there so that one rayon-core alone is in a program) and wasm-bindgen-shared 0.2.126
  (`links = "wasm_bindgen"`; its build script prints `cargo:rustc-env` twice, a hash of its own `src/lib.rs` and the
  output of `git rev-parse HEAD`, and nothing that links, searches for or compiles a library). Both are in
  `trials/rust`, and both scripts were read in the cargo cache's sources.
- **The other 31**, as a set or not: the table names each, with the locks that have it.

How each runs is `tools/dependency-table <the trial's folder>`'s account of it, from `cargo metadata`, run where cargo
can describe the trial's lock (a copy of the repository outside the lanes, the trials' crates unpacked from the cargo
cache into a cargo home of its own; nothing fetched). The same command writes each trial's whole table, with the
features every package is built with on each platform, for the ask.

| package | version | checksum | in the lock of | how it runs |
|---|---|---|---|---|
| android_system_properties | 0.1.5 | `819e7219dbd41043ac279b19830f2efc897156490d7fd6ea916720117ee66311` | `trials/display-gpu`, `trials/gpu-rust` | compiled in |
| arrayvec | 0.7.8 | `d3fb67a6e08acf24fdeccbac2cb6ac4305825bd1f117462e0e6f2f193345ad56` | `trials/display-gpu`, `trials/gpu-rust` | compiled in |
| bit-set | 0.10.0 | `09ec2f926cc3060f09db9ebc5b52823d85268d24bb917e472c0c4bea35780a7d` | `trials/display-gpu`, `trials/gpu-rust` | compiled in |
| bit-vec | 0.9.1 | `b71798fca2c1fe1086445a7258a4bc81e6e49dcd24c8d0dd9a1e57395b603f51` | `trials/display-gpu`, `trials/gpu-rust` | compiled in |
| bumpalo | 3.20.3 | `72f5acc6cb2ba439de613abc23857ec3d78374d8ed5ac84e9d11336e87da8649` | `trials/display-gpu`, `trials/gpu-rust`, `trials/rust` | used at build time |
| cc | 1.11.1 | `4ff2a8126fff0f8c839080d619675a585e61720bb12d2baceae45769fd66f155` | `trials/cpp/join/desktop` | used at build time |
| crossbeam-deque | 0.8.8 | `622f3fc73690be383c7214310406f28a90e6edeadc3cea882f9d71e495b9711a` | `trials/rust` | build script |
| crossbeam-epoch | 0.9.21 | `dc74980687109a3b14c72fd458107bf0baa1da1a1a805e178d15501ba9b86d9d` | `trials/rust` | build script |
| either | 1.19.0 | `0e9c71c2167ca323c882b99918929403426e2373ea17242ff5653e0d5e1058be` | `trials/rust` | compiled in |
| find-msvc-tools | 0.1.15 | `1c66915cc5391097de7a2b0b972e8505aa33c0df401fd3a6811dbdb32881ba48` | `trials/cpp/join/desktop` | used at build time |
| hashbrown | 0.17.1 | `ed5909b6e89a2db4456e54cd5f673791d7eca6732202bbf2a9cc504fe2f9b84a` | `trials/display-gpu`, `trials/gpu-rust` | compiled in |
| indexmap | 2.14.2 | `cc4e190f5d26ca7051642629da2c52fc03bde85a03197c99408dcd291734c855` | `trials/display-gpu`, `trials/gpu-rust` | compiled in |
| litrs | 1.0.0 | `11d3d7f243d5c5a8b9bb5d6dd2b1602c0cb0b9db1621bafc7ed66e35ff9fe092` | `trials/display-gpu`, `trials/gpu-rust` | used at build time |
| naga | 30.0.0 | `23bf0a141a9ab6f07dbb492db53245e464bc9db42f407772d9ae03d83a2c1033` | `trials/display-gpu`, `trials/gpu-rust` | build script |
| naga-types | 30.0.0 | `658200ddc25c6c7b860747516d132d1b284c0fafb7a380233acee9a72fb30e11` | `trials/display-gpu`, `trials/gpu-rust` | compiled in |
| ordered-float | 5.3.0 | `b7d950ca161dc355eaf28f82b11345ed76c6e1f6eb1f4f4479e0323b9e2fbd0e` | `trials/display-gpu`, `trials/gpu-rust` | compiled in |
| pollster | 0.4.0 | `2f3a9f18d041e6d0e102a0a46750538147e5e8992d3b4873aaafee2520b00ce3` | `trials/display-gpu`, `trials/gpu-rust` | compiled in |
| rayon | 1.12.0 | `fb39b166781f92d482534ef4b4b1b2568f42613b53e5b6c160e24cfbfa30926d` | `trials/rust` | compiled in |
| rayon-core | 1.13.0 | `22e18b0f0062d30d4230b2e85ff77fdfe4326feb054b9783a3460d8435c8ab91` | `trials/rust` | build script; `links = "rayon-core"` |
| shlex | 2.0.1 | `f8fadd59c855ef2080decdef8ff161eb6661b86933c9d82e5ba29dc602a55aba` | `trials/cpp/join/desktop` | used at build time |
| smallvec | 1.16.5 | `149309498a5f7334b12ddae0cad8aba81ce785fe91755068867e017cf98fee46` | `trials/display-gpu`, `trials/gpu-rust` | compiled in |
| tokio | 1.54.1 | `b52fd3255258d26fac7264ab5a76b53c13367136dc011d3d6ad4f8ed070396a3` | `trials/display-gpu`, `trials/gpu-rust` | compiled in |
| wasm-bindgen | 0.2.126 | `4b067c0c11094aef6b7a801c1e34a26affafdf3d051dba08456b868789aaf9a4` | `trials/rust` | build script |
| wasm-bindgen-macro | 0.2.126 | `167ce5e579f6bcf889c4f7175a8a5a585de84e8ff93976ce393efa5f2837aab1` | `trials/rust` | procedural macro |
| wasm-bindgen-macro-support | 0.2.126 | `f3997c7839262f4ef12cf90b818d6340c18e80f263f1a94bf157d0ec4420380e` | `trials/rust` | used at build time |
| wasm-bindgen-shared | 0.2.126 | `dc1b4cb0cc549fcf58d7dfc081778139b3d283a081644e833e84682ad71cea24` | `trials/rust` | build script; used at build time; `links = "wasm_bindgen"` |
| wgpu | 30.0.0 | `6d8f4bd44d92da5270f03409dba9f952dab24f128e05d6a554926101d1bf9114` | `trials/display-gpu`, `trials/gpu-rust` | build script |
| wgpu-core | 30.0.0 | `08763620e76fc980bca7bf84de82568614487a53172dd968d89187282eb87fa2` | `trials/display-gpu`, `trials/gpu-rust` | build script |
| wgpu-core-deps-windows-linux-android | 30.0.0 | `f76bc9c1c186ff3d9054e0d224c93c8c1c79d6653907c5249a5c1ea1a2cb1e43` | `trials/display-gpu`, `trials/gpu-rust` | compiled in |
| wgpu-hal | 30.0.0 | `cf765132d8d5f50e192e7880464890c13f4e7457aafe8e5466e8174586e9f101` | `trials/display-gpu`, `trials/gpu-rust` | build script |
| wgpu-naga-bridge | 30.0.0 | `c9eaac644e5008925c78567d272b9d66ef83da55a53cc17fc7daade7bb6e66e5` | `trials/display-gpu`, `trials/gpu-rust` | compiled in |
| wgpu-types | 30.0.0 | `1a9c93c2b35edde326df60ffdee4c0f5864eac3011d6768b70d43f028ad93565` | `trials/display-gpu`, `trials/gpu-rust` | compiled in |
| zerocopy | 0.8.56 | `556764e583adb45a9f8d413c2a147fa7e8d821e48e12b14fd560b607998b75eb` | `trials/display-gpu`, `trials/gpu-rust` | build script |
| zerocopy-derive | 0.8.56 | `f2ab42fc20575779bd240faa45f94a74256f755c0fa9e89f0ede20d91d0cdfc1` | `trials/display-gpu`, `trials/gpu-rust` | procedural macro |
