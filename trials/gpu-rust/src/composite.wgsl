// Kernel 5: the brief's composite, one invocation a pixel. A workgroup is one row of one tile; the backdrop is kept in
// f32 registers through every layer that reaches the tile, and rounded once.
//
// One dispatch works one chunk: a run of the document's tiles whose layers' tiles were packed into `pixels` and
// `masks` in that order. `spans[t]` says which `entries` are tile t's layers, bottom first.

struct Entry {
    pixels: u32, // where the layer's tile starts in `pixels`, in pixels
    mask: u32,   // where its mask's tile starts in `masks`, in words of two values; NO_MASK for layer 0
    mode: u32,
    opacity: f32,
}

struct Span {
    first: u32,
    count: u32,
}

const NO_MASK: u32 = 0xffffffffu;
const TILE: u32 = 256u;
const INV16: f32 = 1.0 / 65535.0;

@group(0) @binding(0) var<storage, read> pixels: array<vec2<u32>>;  // RGBA16: (R | G << 16, B | A << 16)
@group(0) @binding(1) var<storage, read> masks: array<u32>;         // two 16-bit values a word, the first low
@group(0) @binding(2) var<storage, read> spans: array<Span>;
@group(0) @binding(3) var<storage, read> entries: array<Entry>;
@group(0) @binding(4) var<storage, read_write> out: array<vec2<u32>>; // the chunk's tiles, RGBA16 as `pixels`

fn blend(mode: u32, b: vec3<f32>, s: vec3<f32>) -> vec3<f32> {
    switch mode {
        case 1u: { return b * s; }
        case 2u: { return b + s - b * s; }
        case 3u: { return select(1.0 - 2.0 * (1.0 - b) * (1.0 - s), 2.0 * b * s, b <= vec3(0.5)); }
        case 4u: { return min(b, s); }
        case 5u: { return max(b, s); }
        case 6u: { return abs(b - s); }
        case 7u: { return min(vec3(1.0), b + s); }
        default: { return s; }
    }
}

fn to16(v: f32) -> u32 {
    return u32(floor(clamp(v, 0.0, 1.0) * 65535.0 + 0.5));
}

@compute @workgroup_size(256)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_id) local: vec3<u32>) {
    let tile = wg.y;
    let p = wg.x * TILE + local.x; // the pixel inside the tile, row-major
    let span = spans[tile];
    var cb = vec3<f32>(0.0);
    var ab = 0.0;
    for (var j = 0u; j < span.count; j++) {
        let e = entries[span.first + j];
        let w = pixels[e.pixels + p];
        let src = vec4<f32>(vec4<u32>(w.x & 0xffffu, w.x >> 16u, w.y & 0xffffu, w.y >> 16u));
        var m = 65535u;
        if e.mask != NO_MASK {
            m = (masks[e.mask + (p >> 1u)] >> ((p & 1u) * 16u)) & 0xffffu;
        }
        let k = f32(m) * INV16 * e.opacity;
        let sa = src.w * INV16 * k;
        let cs = src.xyz * INV16 * k;
        if e.mode == 0u {
            cb = cs + cb * (1.0 - sa);
        } else {
            var s = vec3<f32>(0.0);
            if sa > 0.0 { s = clamp(cs / sa, vec3(0.0), vec3(1.0)); }
            var b = vec3<f32>(0.0);
            if ab > 0.0 { b = clamp(cb / ab, vec3(0.0), vec3(1.0)); }
            cb = cs * (1.0 - ab) + cb * (1.0 - sa) + sa * ab * blend(e.mode, b, s);
        }
        ab = sa + ab - sa * ab;
    }
    out[tile * TILE * TILE + p] = vec2<u32>(to16(cb.x) | (to16(cb.y) << 16u), to16(cb.z) | (to16(ab) << 16u));
}
