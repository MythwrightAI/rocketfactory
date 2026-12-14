# Outside crates

Every package in a `Cargo.lock` of the repository that is not one of the workspace's own crates comes in only by the
owner's word ([decision 0004](decisions/0004-outside-crates-by-the-owners-word.md)). This file keeps each admission:
the owner's words and date, what the crate is for, how it is declared, every package it adds with its version, where
it is built and how it runs, the features each is built with, and what runs code on the machine at build time. The
lists are taken from cargo, never from memory: `cargo metadata --offline --locked` (each package's `custom-build`
and `proc-macro` targets, its `links` key, and the lock's edges), `cargo tree --offline --locked --workspace -e
normal,build,dev[,features] --target <triple>` for Linux (`x86_64-unknown-linux-gnu`), WebAssembly
(`wasm32-unknown-unknown`), Windows (`x86_64-pc-windows-msvc`) and macOS (`aarch64-apple-darwin`), and the build
scripts and procedural macros the lane's own builds compiled and ran (`target/debug/build/`, `target/debug/deps/*.so`).

The trials' locks (98 outside packages in `trials/gpu-rust`, 18 in `trials/rust`, 3 in `trials/cpp/join/desktop`, and
`trials/display-gpu`'s, seeded from gpu-rust's) are a named set of their own, still to be put to the owner (decision
0004, Where).

## 1. wgpu 31.0.1, for rocketfactory-gpu (card rocketfactory-31)

**The owner's word, 2026-12-14**, on decision 0004 ("yeah lets do that, accept recommendations") and as card
rocketfactory-31 records it: "bring wgpu in now, as the start of raster M1, instead of a naga check. wgpu 31.0.1 is in
the cargo cache (31 and 30); admitted under decision 0004 as the workspace's first outside dependency: minimal
features (default-features = false) plus a backend per platform (vulkan on Linux and Windows, dx12 on Windows, metal
on macOS, webgpu for wasm32), and wgsl." The council reviews it before it lands. Two things in the tree are refused
by decision 0004 whatever the word, or are near enough to it to be put to the owner on their own (below, What the
owner is asked).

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
101. Linux builds 64 of them, WebAssembly 50, Windows 75, macOS 65 (from cargo tree; Windows and macOS were resolved,
not built, in this lane). 14 are in the lock and built for none of those with the features asked for: optional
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

**What the owner is asked, beside the word already given:**

1. **A `links` key.** wasm-bindgen-shared 0.2.130 (WebAssembly only, through wgpu's `webgpu`) declares `links =
   "wasm_bindgen"`, which decision 0004 refuses whatever the word unless a later decision admits it. It links
   nothing: wasm-bindgen uses the key so that two versions of itself can never be built into one program, and its
   build script prints environment variables and nothing about linking. Decision 0005 (proposed) would admit a
   `links` key whose build script links nothing, by name, with the owner's word. Without it, `webgpu` comes out and
   the WebAssembly build has no backend until it is decided.
2. **Native code at run time, in the process.** Nothing is compiled from C at build time, but a native backend calls
   the system's graphics driver, inside the engine's process: on Linux the Vulkan loader, opened at run time
   (`libvulkan.so.1`, through ash and libloading), and the driver it loads; on Windows `d3d12.dll`, `dxgi.dll` and the
   Vulkan loader, the first two named as imports through windows-link's `raw-dylib`; on macOS the Metal and QuartzCore
   frameworks, linked through objc2's `#[link(kind = "framework")]`. wgpu turns on wgpu-core's `renderdoc` feature
   for every native build, and no feature of ours can turn it off; it attaches to RenderDoc's library only if it is
   already loaded in the process (`RTLD_NOLOAD` on Unix), and loads nothing itself. AGENTS.md keeps the system's media
   codecs in a sandboxed helper, and says nothing yet of a graphics driver; the spec's GPU rung (and its native
   viewport) puts one in the process. The owner's word on wgpu is taken to cover it; it is said here so that it is
   said.
3. **It ships.** Unlike naga as a dev-dependency, wgpu is a normal dependency of an engine crate, so its code is
   compiled into what rocketfactory ships, natively and in WebAssembly. Decision 0004 names vendoring the sources as
   "the next step if outside crates ever ship in an engine". It is not done here: it would commit about a hundred
   crates' sources, and reaching them needs a source replacement, which the gate refuses as a `.cargo` folder until
   a decision admits one.

**tokio, in the lock.** tokio 1.54.2 is there only through wasm-bindgen-futures, for `cfg(all(target_os =
"emscripten", wasm_bindgen_unstable_tokio))`, a target and an unstable cfg nothing here builds, with its `rt` and
`time` features. tokio's sockets are all behind its `net` feature, which brings mio and socket2. The sockets gate,
which refused tokio by name, now refuses it when `net` is on anywhere in the tree (or when cargo cannot say), and
still refuses mio, socket2 and the rest by name. A path crate named tokio planted with `net` as a dev-dependency was
refused (FAIL sockets), and without `net` let through.

**The packages**, each with its version, the platforms that build it, how it runs, and the features it is built with
on them (one list where they agree, else each platform's). "Compiled in" is code compiled into the crate's builds;
"no target built with these features" is in the lock alone.

| package | version | built for | how it runs | features |
|---|---|---|---|---|
| allocator-api2 | 0.2.22 | Linux, Windows | compiled in | `alloc` |
| android_system_properties | 0.1.7 | no target built with these features | compiled in | none |
| arrayvec | 0.7.9 | Linux, wasm32, Windows, macOS | compiled in | none |
| ash | 0.38.0+1.3.281 | Linux, Windows | build script | `debug`, `default`, `libloading`, `loaded`, `std` |
| autocfg | 1.5.1 | Linux, Windows, macOS | used at build time | `default` |
| bit-set | 0.11.1 | Linux, Windows, macOS | compiled in | none |
| bit-vec | 0.10.2 | Linux, Windows, macOS | compiled in | none |
| bitflags | 2.13.2 | Linux, wasm32, Windows, macOS | compiled in | Linux/wasm32/Windows: `default`; macOS: `default`, `std` |
| block2 | 0.6.2 | macOS | compiled in | `alloc`, `default`, `std` |
| bumpalo | 3.20.4 | wasm32 | used at build time | `default` |
| bytemuck | 1.25.2 | Linux, wasm32, Windows, macOS | compiled in | `bytemuck_derive`, `default`, `derive`, `extern_crate_alloc`, `min_const_generics` |
| bytemuck_derive | 1.12.1 | Linux, wasm32, Windows, macOS | procedural macro | `default` |
| cfg-if | 1.0.5 | Linux, wasm32, Windows, macOS | compiled in | `default` |
| cfg_aliases | 0.2.2 | Linux, wasm32, Windows, macOS | used at build time | `default` |
| codespan-reporting | 0.13.1 | Linux, Windows, macOS | compiled in | none |
| concurrent-queue | 2.5.0 | Linux, wasm32, Windows, macOS | compiled in | `std` |
| crossbeam-utils | 0.8.23 | Linux, wasm32, Windows, macOS | build script | none |
| crunchy | 0.2.4 | no target built with these features | build script (not run here) | none |
| dispatch2 | 0.3.1 | no target built with these features | compiled in | none |
| document-features | 0.2.12 | Linux, wasm32, Windows, macOS | procedural macro | `default` |
| equivalent | 1.0.3 | Linux, wasm32, Windows, macOS | compiled in | none |
| foldhash | 0.2.0 | Linux, wasm32, Windows, macOS | compiled in | none |
| futures-core | 0.3.34 | wasm32 | compiled in | `alloc`, `std` |
| futures-task | 0.3.34 | wasm32 | compiled in | `alloc`, `std` |
| futures-util | 0.3.34 | wasm32 | compiled in | `alloc`, `slab`, `std` |
| gpu-allocator | 0.28.0 | Linux, Windows | compiled in | Linux: `hashbrown`, `vulkan`; Windows: `d3d12`, `hashbrown`, `vulkan` |
| half | 2.7.1 | Linux, Windows, macOS | compiled in | `num-traits` |
| hashbrown | 0.16.1 | Linux, Windows | compiled in | `allocator-api2`, `default`, `default-hasher`, `equivalent`, `inline-more`, `raw-entry` |
| hashbrown | 0.17.2 | Linux, wasm32, Windows, macOS | compiled in | Linux/Windows: `allocator-api2`, `default`, `default-hasher`, `equivalent`, `inline-more`, `raw-entry`; wasm32/macOS: `default-hasher`, `inline-more` |
| indexmap | 2.15.0 | Linux, wasm32, Windows, macOS | compiled in | none |
| js-sys | 0.3.107 | wasm32 | compiled in | `futures-util`, `std` |
| libc | 0.2.191 | Linux, macOS | build script | `default`, `std` |
| libloading | 0.8.9 | Linux, Windows, macOS | compiled in | `default` |
| libm | 0.2.16 | Linux, Windows, macOS | build script | `arch`, `default` |
| litrs | 1.1.0 | Linux, wasm32, Windows, macOS | used at build time | `default` |
| lock_api | 0.4.14 | Linux, wasm32, Windows, macOS | compiled in | `atomic_usize`, `default` |
| log | 0.4.35 | Linux, wasm32, Windows, macOS | compiled in | `default` |
| macro_rules_attribute | 0.2.3 | Linux, wasm32, Windows, macOS | compiled in | `default` |
| macro_rules_attribute-proc_macro | 0.2.3 | Linux, wasm32, Windows, macOS | procedural macro | `default` |
| naga | 31.0.1 | Linux, Windows, macOS | build script | Linux: `default`, `spv-out`, `wgsl-in`; Windows: `default`, `hlsl-out`, `spv-out`, `wgsl-in`; macOS: `default`, `msl-out`, `wgsl-in` |
| naga-types | 31.0.1 | Linux, wasm32, Windows, macOS | compiled in | `default`, `std` |
| num-traits | 0.2.19 | Linux, Windows, macOS | build script | `libm` |
| objc2 | 0.6.5 | macOS | build script (not run here) | `alloc`, `default`, `std` |
| objc2-core-foundation | 0.3.2 | macOS | compiled in | `CFArray`, `CFAttributedString`, `CFCGTypes`, `CFCalendar`, `CFCharacterSet`, `CFData`, `CFDate`, `CFDictionary`, `CFError`, `CFFileSecurity`, `CFLocale`, `CFMachPort`, `CFMessagePort`, `CFRunLoop`, `CFSet`, `CFStream`, `CFURL`, `alloc`, `bitflags`, `objc2`, `std` |
| objc2-core-graphics | 0.3.2 | macOS | compiled in | `CGColor`, `CGColorSpace`, `CGContext`, `CGPath`, `alloc`, `objc2`, `std` |
| objc2-encode | 4.1.0 | macOS | compiled in | `alloc`, `std` |
| objc2-foundation | 0.3.2 | macOS | compiled in | `NSArray`, `NSBundle`, `NSData`, `NSDictionary`, `NSEnumerator`, `NSError`, `NSGeometry`, `NSKeyValueObserving`, `NSNull`, `NSObjCRuntime`, `NSObject`, `NSProcessInfo`, `NSRange`, `NSString`, `NSThread`, `NSURL`, `NSValue`, `alloc`, `bitflags`, `objc2-core-foundation`, `std` |
| objc2-io-surface | 0.3.2 | no target built with these features | compiled in | none |
| objc2-metal | 0.3.2 | macOS | compiled in | `MTLAccelerationStructure`, `MTLAccelerationStructureCommandEncoder`, `MTLAccelerationStructureTypes`, `MTLAllocation`, `MTLArgument`, `MTLArgumentEncoder`, `MTLBlitCommandEncoder`, `MTLBlitPass`, `MTLBuffer`, `MTLCaptureManager`, `MTLCaptureScope`, `MTLCommandBuffer`, `MTLCommandEncoder`, `MTLCommandQueue`, `MTLComputeCommandEncoder`, `MTLComputePass`, `MTLComputePipeline`, `MTLCounters`, `MTLDataType`, `MTLDepthStencil`, `MTLDevice`, `MTLDrawable`, `MTLEvent`, `MTLGPUAddress`, `MTLIndirectCommandBuffer`, `MTLIndirectCommandEncoder`, `MTLLibrary`, `MTLLogState`, `MTLPipeline`, `MTLPixelFormat`, `MTLRenderCommandEncoder`, `MTLRenderPass`, `MTLRenderPipeline`, `MTLResidencySet`, `MTLResource`, `MTLSampler`, `MTLStageInputOutputDescriptor`, `MTLTexture`, `MTLTypes`, `MTLVertexDescriptor`, `alloc`, `bitflags`, `block2`, `std` |
| objc2-quartz-core | 0.3.2 | macOS | compiled in | `CALayer`, `CAMetalLayer`, `alloc`, `bitflags`, `objc2-core-foundation`, `objc2-core-graphics`, `objc2-metal`, `std` |
| once_cell | 1.21.4 | Linux, wasm32, Windows, macOS | compiled in | `alloc`, `race`, `std` |
| ordered-float | 5.5.1 | Linux, Windows | compiled in | none |
| parking_lot | 0.12.5 | Linux, wasm32, Windows, macOS | compiled in | `default` |
| parking_lot_core | 0.9.12 | Linux, wasm32, Windows, macOS | build script | `default` |
| pastey | 0.2.3 | Linux, wasm32, Windows, macOS | procedural macro | `default` |
| pin-project-lite | 0.2.19 | wasm32 | compiled in | `default` |
| portable-atomic | 1.15.0 | no target built with these features | build script (not run here) | none |
| portable-atomic-util | 0.2.8 | no target built with these features | build script (not run here) | none |
| presser | 0.3.1 | Linux, Windows | compiled in | none |
| proc-macro2 | 1.0.107 | Linux, wasm32, Windows, macOS | build script; used at build time | `default`, `proc-macro` |
| profiling | 1.0.18 | Linux, wasm32, Windows, macOS | compiled in | none |
| quote | 1.0.47 | Linux, wasm32, Windows, macOS | build script; used at build time | `default`, `proc-macro` |
| range-alloc | 0.1.5 | Windows | compiled in | `default` |
| raw-window-handle | 0.6.2 | Linux, wasm32, Windows, macOS | compiled in | `alloc`, `std` |
| raw-window-metal | 1.1.0 | macOS | compiled in | `alloc`, `default`, `std` |
| redox_syscall | 0.5.18 | no target built with these features | compiled in | none |
| renderdoc-sys | 1.1.0 | Linux, Windows | compiled in | `default` |
| rustc-hash | 1.1.0 | Linux, wasm32, Windows, macOS | compiled in | none |
| rustversion | 1.0.23 | wasm32 | build script; procedural macro | `default` |
| scopeguard | 1.2.0 | Linux, wasm32, Windows, macOS | compiled in | none |
| serde | 1.0.230 | no target built with these features | build script (not run here) | none |
| serde_core | 1.0.230 | no target built with these features | build script (not run here) | none |
| serde_derive | 1.0.230 | no target built with these features | procedural macro (not run here) | none |
| slab | 0.4.12 | wasm32 | compiled in | `std` |
| smallvec | 1.16.6 | Linux, wasm32, Windows, macOS | compiled in | Linux/Windows/macOS: `default`, `union`; wasm32: `default` |
| spirv | 0.4.0+sdk-1.4.341.0 | Linux, Windows | compiled in | `default` |
| static_assertions | 1.1.0 | Linux, wasm32, Windows, macOS | compiled in | `default` |
| syn | 2.0.119 | Linux, Windows, macOS | used at build time | `clone-impls`, `default`, `derive`, `full`, `parsing`, `printing`, `proc-macro` |
| syn | 3.0.10 | Linux, wasm32, Windows, macOS | used at build time | Linux/Windows/macOS: `clone-impls`, `default`, `derive`, `full`, `parsing`, `printing`, `proc-macro`; wasm32: `clone-impls`, `default`, `derive`, `extra-traits`, `full`, `parsing`, `printing`, `proc-macro`, `visit`, `visit-mut` |
| termcolor | 1.4.1 | no target built with these features | compiled in | none |
| thiserror | 2.0.21 | Linux, Windows, macOS | build script | none |
| thiserror-impl | 2.0.21 | Linux, Windows, macOS | procedural macro | `default` |
| tokio | 1.54.2 | no target built with these features | compiled in | none |
| unicode-ident | 1.0.27 | Linux, wasm32, Windows, macOS | used at build time | `default` |
| unicode-width | 0.2.3 | Linux, Windows, macOS | compiled in | `cjk`, `default` |
| wasm-bindgen | 0.2.130 | wasm32 | build script | `std` |
| wasm-bindgen-futures | 0.4.80 | wasm32 | compiled in | `std` |
| wasm-bindgen-macro | 0.2.130 | wasm32 | procedural macro | `default` |
| wasm-bindgen-macro-support | 0.2.130 | wasm32 | used at build time | `default` |
| wasm-bindgen-shared | 0.2.130 | wasm32 | build script; used at build time; `links = "wasm_bindgen"` | `default` |
| web-sys | 0.3.107 | wasm32 | compiled in | `Document`, `Element`, `Event`, `EventTarget`, `HtmlCanvasElement`, `HtmlElement`, `HtmlImageElement`, `HtmlMediaElement`, `HtmlVideoElement`, `ImageBitmap`, `ImageData`, `MediaQueryList`, `Navigator`, `Node`, `NodeList`, `OffscreenCanvas`, `VideoFrame`, `Window`, `WorkerGlobalScope`, `WorkerNavigator`, `std` |
| wgpu | 31.0.1 | Linux, wasm32, Windows, macOS | build script | Linux: `std`, `vulkan`, `wgsl`; wasm32: `std`, `web`, `web-sys`, `webgpu`, `wgsl`; Windows: `dx12`, `std`, `vulkan`, `wgsl`; macOS: `metal`, `std`, `wgsl` |
| wgpu-core | 31.0.1 | Linux, Windows, macOS | build script | Linux: `default`, `portable-atomic`, `renderdoc`, `std`, `vulkan`, `wgpu-core-deps-linux-android-bsd`, `wgsl`; Windows: `default`, `dx12`, `portable-atomic`, `renderdoc`, `std`, `vulkan`, `wgpu-core-deps-windows`, `wgsl`; macOS: `default`, `metal`, `portable-atomic`, `renderdoc`, `std`, `wgpu-core-deps-apple`, `wgsl` |
| wgpu-core-deps-apple | 31.0.1 | macOS | compiled in | `default`, `metal` |
| wgpu-core-deps-linux-android-bsd | 31.0.1 | Linux | compiled in | `default`, `renderdoc`, `vulkan` |
| wgpu-core-deps-windows | 31.0.1 | Windows | compiled in | `default`, `dx12`, `renderdoc`, `vulkan` |
| wgpu-hal | 31.0.1 | Linux, Windows, macOS | build script | Linux: `default`, `gpu-allocator`, `portable-atomic`, `renderdoc`, `vulkan`; Windows: `default`, `dx12`, `gpu-allocator`, `portable-atomic`, `renderdoc`, `vulkan`, `windows`; macOS: `default`, `metal`, `portable-atomic` |
| wgpu-naga-bridge | 31.0.1 | Linux, Windows, macOS | compiled in | `default` |
| wgpu-sync | 31.0.1 | Linux, wasm32, Windows, macOS | compiled in | `portable-atomic`, `std` |
| wgpu-types | 31.0.1 | Linux, wasm32, Windows, macOS | compiled in | Linux/Windows/macOS: `std`; wasm32: `std`, `web` |
| winapi-util | 0.1.11 | no target built with these features | compiled in | none |
| windows | 0.62.2 | Windows | compiled in | `Win32`, `Win32_Devices`, `Win32_Devices_DeviceAndDriverInstallation`, `Win32_Devices_Display`, `Win32_Foundation`, `Win32_Graphics`, `Win32_Graphics_Direct3D`, `Win32_Graphics_Direct3D12`, `Win32_Graphics_Direct3D_Dxc`, `Win32_Graphics_Direct3D_Fxc`, `Win32_Graphics_DirectComposition`, `Win32_Graphics_Dxgi`, `Win32_Graphics_Dxgi_Common`, `Win32_Graphics_Gdi`, `Win32_Security`, `Win32_System`, `Win32_System_Diagnostics`, `Win32_System_Diagnostics_Debug`, `Win32_System_Kernel`, `Win32_System_Performance`, `Win32_System_Threading`, `Win32_UI`, `Win32_UI_WindowsAndMessaging`, `default`, `std` |
| windows-collections | 0.3.2 | Windows | compiled in | `std` |
| windows-core | 0.62.2 | Windows | compiled in | `std` |
| windows-future | 0.3.2 | Windows | compiled in | `std` |
| windows-implement | 0.60.2 | Windows | procedural macro (not run here) | none |
| windows-interface | 0.59.3 | Windows | procedural macro (not run here) | none |
| windows-link | 0.2.1 | Windows | compiled in | `default` |
| windows-numerics | 0.3.1 | Windows | compiled in | `std` |
| windows-result | 0.4.1 | Windows | compiled in | `std` |
| windows-strings | 0.5.1 | Windows | compiled in | `std` |
| windows-sys | 0.61.2 | no target built with these features | compiled in | none |
| windows-threading | 0.2.1 | Windows | compiled in | none |
| zerocopy | 0.8.66 | Linux, Windows, macOS | build script | `derive`, `simd`, `zerocopy-derive` |
| zerocopy-derive | 0.8.66 | Linux, Windows, macOS | procedural macro | `default` |
