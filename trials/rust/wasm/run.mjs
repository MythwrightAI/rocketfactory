// run-wasm's program: run <kernel> --size S --threads N [--reps R] [--out FILE] [--scene FILE]
// Prepares the kernel inside the module, times each run around the call, and writes the last output.
import { readFileSync, writeFileSync } from 'node:fs';
import { Worker } from 'node:worker_threads';
import { availableParallelism } from 'node:os';

const here = new URL('.', import.meta.url).pathname;
const [kernel, ...rest] = process.argv.slice(2);
const opt = {};
for (let i = 0; i < rest.length; i += 2) opt[rest[i].replace(/^--/, '')] = rest[i + 1];
const size = Number(opt.size), threads = Number(opt.threads), reps = Math.max(1, Number(opt.reps ?? 1));
if (!kernel || !size || !threads) {
  console.error('usage: run-wasm <kernel> --size S --threads N [--reps R] [--out FILE]');
  process.exit(2);
}

const threaded = threads > 1;
const dir = `${here}../target/${threaded ? 'wasm-threads' : 'wasm'}/pkg/`;
const glue = await import(`${dir}rf_wasm.js`);
const module = new WebAssembly.Module(readFileSync(`${dir}rf_wasm_bg.wasm`));
let workers = [];
if (threaded) {
  // Shared memory, made here so the workers can be given it; each worker runs the same module on it and
  // waits in `worker` for one of the pool's threads.
  const memory = new WebAssembly.Memory({ initial: 256, maximum: 65536, shared: true });
  glue.initSync({ module, memory });
  workers = Array.from({ length: threads }, () =>
    new Worker(`${here}worker.mjs`, { workerData: { glue: `${dir}rf_wasm.js`, module, memory } }));
} else {
  glue.initSync({ module });
}

try {
  glue.prepare(kernel, size, threads, opt.scene ? readFileSync(opt.scene) : new Uint8Array(0));
} catch (e) {
  console.error(`run-wasm: ${e}`);
  process.exit(2);
}
for (let rep = 0; rep < reps; rep++) {
  const began = performance.now();
  glue.run();
  const ms = performance.now() - began;
  console.log(JSON.stringify({ lang: 'rust', kernel, size, threads, rep, ms: Number(ms.toFixed(3)) }));
}
if (opt.out) {
  const out = glue.output();
  writeFileSync(opt.out, new Uint8Array(out.buffer, out.byteOffset, out.byteLength));
}
for (const w of workers) w.terminate();
process.exit(0);
