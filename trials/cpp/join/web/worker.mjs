// The Worker a moonglass page would run rocketfactory in: it loads the module, makes the trial's test image, runs
// the blur five times on `threads` threads and hands back the median time and the last output.
import createRocketfactory from './rf-web.mjs';

const hash32 = (x) => {
  x ^= x >>> 16; x = Math.imul(x, 0x7feb352d); x ^= x >>> 15; x = Math.imul(x, 0x846ca68b); x ^= x >>> 16;
  return x >>> 0;
};

onmessage = async ({ data: { size, threads } }) => {
  const rf = await createRocketfactory();
  const S = size, n = S * S * 4, radius = 20;
  const pool = rf._rf_pool_create(threads);
  const weights = rf._malloc(4 * (2 * radius + 1));
  const input = rf._malloc(2 * n), output = rf._malloc(2 * n);
  rf._rf_gaussian_weights(radius, radius / 3, weights);
  const img = rf.HEAPU16.subarray(input / 2, input / 2 + n);
  for (let y = 0, i = 0; y < S; y++)
    for (let x = 0; x < S; x++, i += 4) {
      img[i] = Math.floor(x * 65535 / (S - 1));
      img[i + 1] = Math.floor(y * 65535 / (S - 1));
      img[i + 2] = hash32(y * S + x) & 0xffff;
      img[i + 3] = ((x >> 6) + (y >> 6)) % 2 === 0 ? 65535 : 32768;
    }
  rf.HEAPU16.fill(0, output / 2, output / 2 + n); // the output's pages touched before the clock
  const times = [];
  for (let rep = 0; rep < 5; rep++) {
    const t0 = performance.now();
    const status = rf._rf_blur(pool, S, S, input, output, weights, radius);
    times.push(performance.now() - t0);
    if (status !== 0) throw new Error(rf.UTF8ToString(rf._rf_status_text(status)));
  }
  const out = rf.HEAPU16.slice(output / 2, output / 2 + n); // a copy: the module's memory is shared
  rf._free(input); rf._free(output); rf._free(weights);
  rf._rf_pool_destroy(pool);
  const ms = times.slice().sort((a, b) => a - b)[2];
  postMessage({ ms, times, out: out.buffer }, [out.buffer]);
};
