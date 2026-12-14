// The math library's cost in WebAssembly, Rust's against Emscripten's (card rocketfactory-2): each function colour
// M1's scalar kernels call, ns a call (the median of five runs of 4M calls), and whether both did the same work (sums
// equal). Rust: libm_probe in the trial's module (trials/rust/build-wasm); C: probe.c (./build).
import { readFileSync } from 'node:fs';

const here = new URL('.', import.meta.url).pathname;
const glue = await import(`${here}../rust/target/wasm/pkg/rf_wasm.js`);
glue.initSync({ module: readFileSync(`${here}../rust/target/wasm/pkg/rf_wasm_bg.wasm`) });
const c = (await WebAssembly.instantiate(readFileSync(`${here}target/probe-c.wasm`), {
  wasi_snapshot_preview1: { proc_exit() {}, fd_close() { return 0; }, fd_write() { return 0; }, fd_seek() { return 0; } },
})).instance.exports;
const n = 4_000_000;
const time = (f) => {
  const ms = [];
  let sum;
  for (let r = 0; r < 5; r++) { const t = performance.now(); sum = f(); ms.push(performance.now() - t); }
  ms.sort((a, b) => a - b);
  return { ns: (ms[2] * 1e6) / n, sum };
};
for (const name of ['pow', 'powf32', 'exp', 'ln', 'sqrt', 'cbrt', 'atan2', 'cos', 'sin', 'hypot']) {
  const r = time(() => glue.libm_probe(name, n)), e = time(() => c[`probe_${name}`](n));
  console.log(JSON.stringify({ fn: name, rust_ns: +r.ns.toFixed(2), emscripten_ns: +e.ns.toFixed(2),
    ratio: +(r.ns / e.ns).toFixed(2), same_sum: Math.abs(r.sum - e.sum) <= 1e-9 * Math.abs(e.sum) }));
}
