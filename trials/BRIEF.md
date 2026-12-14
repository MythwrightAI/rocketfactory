# The trials' brief

Every language's kernels are written to this brief, and checked against one reference. The reference
([reference/ref.c](reference/ref.c)) is scalar, single-threaded C in f64, written to be read: where this text and the
reference seem to differ, the reference is right, and the difference is a fault of this text to be reported.

## What each language delivers

Under `trials/<lang>/` (`rust`, `mojo`, `cpp`), nothing outside it:

- The five kernels below, written as that language is written well: idiomatic, optimised, on the processor's threads
  and its vectors (SIMD). The code is what would be kept in rocketfactory, not a benchmark trick.
- `trials/<lang>/run`: an executable script that runs the native program, built for **x86-64-v3** (AVX2 and FMA, the
  baseline a shipped program can assume), and `trials/<lang>/build`: the script that builds it (release, optimised).
  `CPU=native ./build` may build for this machine's processor instead, into a separate folder.
- Where the language reaches WebAssembly: `trials/<lang>/run-wasm`, the same program as a WebAssembly module run by
  Node (`node` on the path, version 24), with SIMD, and threads where the language can.

Both runners take the same arguments and print the same lines:

```
run <composite|blur|colour|colour-lut|path> --size S --threads N [--reps R] [--out FILE] [--scene FILE]
```

- `--size S`: the image is S × S, S a multiple of 256 (8192 for the measures, 1024 for quick checks).
- `--threads N`: the number of threads the kernel runs on; 1 is one thread and no pool.
- `--reps R` (default 1): the kernel is run R times on the same inputs; each run prints one line to standard output,
  and nothing else is printed there:
  `{"lang":"rust","kernel":"blur","size":8192,"threads":16,"rep":0,"ms":123.456}`
- `--out FILE`: the last run's output is written there as raw RGBA, 16 bits a channel, little-endian, row-major,
  interleaved, S × S × 4 values and no header.
- `--scene FILE`: the path kernel's scene (below).

Only the kernel is timed (a monotonic clock around it): making the inputs, building tables that do not depend on the
image (blur weights, the LUT), untiling the output and writing the file are not. The output buffer and per-thread
scratch may be allocated and first touched before the clock. The figure reported is the median of five runs.

## Numbers every kernel shares

- `hash32(x)`, on unsigned 32-bit integers, every multiplication wrapping:
  `x ^= x >> 16; x *= 0x7feb352d; x ^= x >> 15; x *= 0x846ca68b; x ^= x >> 16`.
- `H(a, b) = hash32(a * 16 + b)`.
- Rounding a value v in [0, 1] to 16 bits: `floor(clamp(v, 0, 1) * 65535 + 0.5)`.
- Arithmetic is f32 in the kernels (the reference uses f64); integers are exact as written.

**The test image** (input to blur and colour), straight (not premultiplied) RGBA16, for pixel (x, y):
`R = x * 65535 / (S - 1)`, `G = y * 65535 / (S - 1)` (integer division, 64-bit), `B = hash32(y * S + x) & 0xFFFF`,
`A = 65535` where `(x / 64 + y / 64)` is even, else `32768`.

## Kernel 1: tiled composite

A document of S × S in tiles of 256 × 256, each tile's pixels contiguous (tile-major storage), 16-bit premultiplied
RGBA. Twenty layers, 0 at the bottom, composited onto transparent, tile by tile, layer by layer, in f32 kept for the
whole tile until the last layer, then rounded once (working a tile in strips of rows through every layer is the
same arithmetic and allowed). Layers are stored as tiles too, and only where they are (a layer
holds the tiles of its rectangle and no others); each layer above 0 has a 16-bit mask, also tiled.

Layer parameters, with `G = S / 256`:

- Layer 0: the whole document, mode normal, opacity 1, no mask (65535), and every pixel's alpha 65535.
- Layer i ≥ 1: width in tiles `wt = max(1, G * (8 + H(i,2) % 17) / 32)`, height `ht = max(1, G * (8 + H(i,3) % 17) / 32)`,
  first tile `xt = H(i,0) % (G - wt + 1)`, `yt = H(i,1) % (G - ht + 1)`; its rectangle in pixels is
  `x0 = xt*256, y0 = yt*256, w = wt*256, h = ht*256`. Mode `i % 8`. Opacity `op = (32768 + H(i,8) % 32768) / 65535`.
  Layer alpha `a = 16384 + H(i,7) % 49152`.
- Every layer: `base[c] = H(i, 4 + c) & 0xFFFF` for c = 0, 1, 2.

A layer's pixel at document (x, y) inside its rectangle:

```
p    = hash32((x >> 3) + (y >> 3) * 1024 + i * 1048576)
apx  = (i == 0) ? 65535 : a * (128 + ((p >> 24) & 127)) / 255
u[c] = (base[c] + ((p >> (8*c)) & 0xFF) * 97) & 0xFFFF          for c = 0, 1, 2
P[c] = (u[c] * apx + 32767) / 65535   (64-bit)                     premultiplied colour; P[3] = apx
mask = 65535 for layer 0; (x - x0) * 65535 / (w - 1) for odd i; (y - y0) * 65535 / (h - 1) for even i ≥ 2
```

Blending a layer onto the backdrop (cb premultiplied colour, ab alpha, both in [0, 1]):

```
k  = mask / 65535 * op;   as = P[3] / 65535 * k;   cs = P[c] / 65535 * k
normal (mode 0):  co = cs + cb * (1 - as)
other modes:      Cs = as > 0 ? clamp(cs / as) : 0;   Cb = ab > 0 ? clamp(cb / ab) : 0
                  co = cs * (1 - ab) + cb * (1 - as) + as * ab * B(Cb, Cs)
ao = as + ab - as * ab
```

with `B` by mode: 1 multiply `Cb*Cs`; 2 screen `Cb + Cs - Cb*Cs`; 3 overlay `Cb <= 0.5 ? 2*Cb*Cs : 1 - 2*(1-Cb)*(1-Cs)`;
4 darken `min`; 5 lighten `max`; 6 difference `|Cb - Cs|`; 7 add `min(1, Cb + Cs)`. The output is premultiplied.

## Kernel 2: separable Gaussian blur

The test image, each channel on its own. Radius 20, `sigma = 20 / 3`, weights `w[k] = exp(-k² / (2 sigma²))` for
k = -20 … 20, normalised to sum 1 (computed in f64, used in f32). Edges clamp. A horizontal pass whose result is
rounded to 16 bits (`floor(v + 0.5)`), then a vertical pass over that, rounded the same way. Plain row-major storage;
how it is tiled or blocked for the cache is the implementation's choice.

## Kernel 3: colour transform (`colour`) and its 3D LUT variant (`colour-lut`)

`colour`: the test image's RGB, each divided by 65535, through
`lin(v) = v <= 0.04045 ? v/12.92 : ((v + 0.055)/1.055)^2.4`, then the matrix (linear sRGB to linear Display P3)

```
0.8224621 0.1775380 0.0000000
0.0331941 0.9668058 0.0000000
0.0170827 0.0723974 0.9105199
```

then clamped to [0, 1], then `enc(v) = v <= 0.0031308 ? 12.92*v : 1.055 * v^(1/2.4) - 0.055`, rounded to 16 bits.
Alpha passes through. As an ICC engine would, the input curve may be a table of 65,536 entries (exact for 16-bit
input), and the output curve a table of at least 4,096 entries with linear interpolation.

`colour-lut`: a 33 × 33 × 33 LUT, entry `(ri, gi, bi)` at index `((ri*33 + gi)*33 + bi) * 3`, built in f64 and stored
as f32: the `colour` transform of `(ri/32, gi/32, bi/32)` without rounding, giving o, then
`l = 0.2126*o0 + 0.7152*o1 + 0.0722*o2` and `clamp(l + 1.25*(o[c] - l))`. Each pixel: `v = value/65535 * 32`,
`i = min(floor(v), 31)`, `f = v - i` per channel, then **tetrahedral** interpolation exactly as the reference's
`colour_lut` writes it (six cases by the order of fr, fg, fb, ties to the later branches), rounded to 16 bits. Alpha
passes through.

## Kernel 4: anti-aliased path fill

The scene is a file (`--scene`, made by `ref scene --size S`), little-endian: `u32` magic `0x43534652`, `u32` size,
`u32` path count, then for each path `u16 r, g, b, a` (premultiplied colour), `u32 n`, and n points as `f32 x, f32 y`
in pixels; each path is a closed polygon (the last point joins the first). At 8192 it is 500 paths of 20 segments,
10,000 segments in all, many reaching past the canvas's edges.

Onto an opaque white canvas (every channel 1.0), each path in order, src-over with its coverage:
`d[c] = src[c] * cov + d[c] * (1 - src_a * cov)`. **Coverage is the exact area** of the pixel's square inside the
polygon, clamped to [0, 1] (the polygons are simple, so the fill rule does not matter). Sampling (supersampling,
multisampling) is not exact and fails the check; the reference uses signed-area accumulation, as font rasterisers
do. Work into 256 × 256 tiles (paths binned to the tiles their bounds touch), the tiles in parallel, the canvas kept in
f32 per tile and rounded once at the end.

## Kernel 5: the composite on the GPU

Prepared, not run here: this machine has no GPU. Brief given separately.

## Correct means

`trials/check/check.sh <lang> <size> [kernel…]` runs `trials/<lang>/run` for each kernel and compares the output
with the reference's (golden files in `target/golden/`), value by value. Every value must be within the tolerance,
in 16-bit steps: composite 8, blur 2, colour 4, colour-lut 4, path 64. `check.sh` with `WASM=1` checks `run-wasm`.

## Rules for whoever writes them

- Nothing is fetched: no crate, package, module or file from the network. Rust uses only crates already in
  `~/.cargo/registry` (`cargo build --offline`); C++ uses the standard library and the system's; Mojo uses its
  standard library. Reading documentation on the web is fine.
- Heavy runs (any run at 8192, any build) go through the memory cap: the machine's script that runs a command in a
  slice held to a memory cap and eight processors, which `RF_CAPPED` names (`"$RF_CAPPED" <command>`; no script in
  the trials sets it or guesses where it is). Quick runs at 1024 need not.
- Runs on the Windows host (`run-windows`, `WINDOWS=1`) copy the program to a folder on the Windows side and run it
  there: `RF_WINDOWS_SCRATCH` names that folder as WSL sees it, and must be set; no script guesses a Windows user's
  folder.
- Never use `pgrep`, `pkill` or `killall`. Touch nothing outside `trials/<lang>/` (and `target/` for build output).
- Keep `trials/<lang>/making.json`: for each kernel, the wall time from starting it to its first passing check, the
  tool calls it took, whether the first check of the first build passed, each failure and its cause in one line, and
  the kernel's lines of code. Honest numbers: they are a measure of the trial.
