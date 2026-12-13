# Language trials: Rust, Mojo, C++

Decision 0002 asks for data before a language is chosen. The same kernels are written in each language by agents
under one brief, on the same machines, and measured the same way.

## Kernels

1. **Tiled composite:** an 8k × 8k document in 256-pixel tiles, 16 bits a channel, 20 layers with 8 blend modes and
   masks, composited on the processor's threads and vectors.
2. **Separable blur:** a Gaussian of radius 20 over 8k × 8k, 16-bit.
3. **Colour transform:** a matrix-and-curve (ICC-shaped) transform of 8k × 8k, with a 3D LUT variant.
4. **Path fill:** anti-aliased fill and stroke of a complex vector scene (an SVG of about 10,000 segments) into tiles.
5. **GPU composite:** kernel 1 on the GPU, where the language can reach it (Rust: wgpu; C++: Dawn or wgpu-native;
   Mojo: its GPU programming model), run on the owner's Windows machine, since this one has no GPU.

## Measures

- Speed native, on one thread and on all of them; speed in the browser (WebAssembly), where the language can get
  there at all; peak memory.
- Where it runs: Linux, Windows native, macOS, browser, headless. A language that cannot reach the browser or Windows
  natively fails a requirement, which the table says plainly.
- Build: time cold and warm, binary and WebAssembly size, toolchain size, and how much must be fetched.
- Correctness: every kernel checked against one reference output, pixel for pixel within a tolerance; sanitizers or
  their equivalent run; faults found per kernel.
- Making it: the agent's time and turns to a passing kernel, its first-pass test rate and lines written, since agents
  write this code.
- Joining: the cost of calling it from moonglass (a WebAssembly worker) and from the desktop window (native, over
  FFI or a loopback host).

## What it needs fetched

Rust's WebAssembly target, the Mojo toolchain and Emscripten for C++ are not on this machine. Each is fetched only on
the owner's word.
