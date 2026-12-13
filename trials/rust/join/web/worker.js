// The Web Worker that runs rocketfactory's blur: the wasm-bindgen module, and for threads, a helper worker for
// each of the pool's threads on the same shared memory. Atomics.wait is allowed here, not on the page.
onmessage = async ({ data: { threads } }) => {
  try {
    const dir = threads > 1 ? './pkg-threads/' : './pkg/';
    const glue = await import(dir + 'rf_wasm.js');
    const module = await WebAssembly.compileStreaming(fetch(dir + 'rf_wasm_bg.wasm'));
    if (threads > 1) {
      const memory = new WebAssembly.Memory({ initial: 256, maximum: 65536, shared: true });
      glue.initSync({ module, memory });
      // Every helper is running the module before the pool is made, so none is waited for while this worker
      // blocks in the kernel.
      await Promise.all(Array.from({ length: threads }, () => new Promise((ready) => {
        const helper = new Worker('./helper.js', { type: 'module' });
        helper.onmessage = ready;
        helper.postMessage({ glue: dir + 'rf_wasm.js', module, memory });
      })));
    } else {
      glue.initSync({ module });
    }
    glue.prepare('blur', 1024, threads, new Uint8Array(0));
    // Five runs and their median, as the other languages' pages report; the first is partly in V8's baseline tier.
    const times = [];
    for (let i = 0; i < 5; i++) {
      const began = performance.now();
      glue.run();
      times.push(performance.now() - began);
    }
    const ms = [...times].sort((a, b) => a - b)[2];
    const out = glue.output();
    postMessage({ ms, out: out.buffer, note: `wasm32 simd128${threads > 1 ? ', rayon on shared memory' : ''}, median of 5: ${times.map((t) => t.toFixed(1)).join(' ')} ms` }, [out.buffer]);
  } catch (e) {
    postMessage({ error: String(e) });
  }
};
