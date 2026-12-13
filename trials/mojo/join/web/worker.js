// Makes the brief's test image, has the loopback host blur it, and PUTs the output to /out.
function hash32(x) {
  x ^= x >>> 16; x = Math.imul(x, 0x7feb352d); x ^= x >>> 15; x = Math.imul(x, 0x846ca68b); x ^= x >>> 16;
  return x >>> 0;
}

function testImage(S) {
  const img = new Uint16Array(S * S * 4);
  for (let y = 0; y < S; y++)
    for (let x = 0; x < S; x++) {
      const o = (y * S + x) * 4;
      img[o] = Math.floor((x * 65535) / (S - 1));
      img[o + 1] = Math.floor((y * 65535) / (S - 1));
      img[o + 2] = hash32(y * S + x) & 0xffff;
      img[o + 3] = (Math.floor(x / 64) + Math.floor(y / 64)) % 2 === 0 ? 65535 : 32768;
    }
  return img;
}

async function roundTrip(host, size, threads, img) {
  const t0 = performance.now();
  const res = await fetch(`${host}/blur?size=${size}&threads=${threads}`, {
    method: 'POST', mode: 'cors', headers: { 'Content-Type': 'application/octet-stream' }, body: img,
  });
  const head = performance.now() - t0;
  if (!res.ok) throw new Error(`the host said ${res.status}: ${await res.text()}`);
  const out = await res.arrayBuffer();
  return { out, ms: performance.now() - t0, head, kernel: Number(res.headers.get('X-Kernel-Ms')) };
}

onmessage = async ({ data: { host, threads, size } }) => {
  try {
    // Sent as a Blob: Chromium took ~700 ms to start sending the same 8 MB given as a typed array, ~40 ms as a Blob.
    const img = new Blob([testImage(size)]); // little-endian, as every browser's typed arrays are on the machines it runs on
    // Twice: the first call pays for the connection and the CORS preflight, the second is a call in steady use.
    const first = await roundTrip(host, size, threads, img);
    const again = await roundTrip(host, size, threads, img);
    const { out, ms, head, kernel } = again;
    const put = await fetch('/out', { method: 'PUT', body: out });
    if (!put.ok) throw new Error(`PUT /out said ${put.status}`);
    postMessage({ ms, note: `round trip ${ms.toFixed(1)} ms (the first call ${first.ms.toFixed(1)} ms), of which the kernel ${kernel.toFixed(1)} ms and moving 8 MB each way ${(ms - kernel).toFixed(1)} ms (until the answer's head ${head.toFixed(1)} ms, reading its body ${(ms - head).toFixed(1)} ms)` });
  } catch (e) {
    postMessage({ error: String(e) });
  }
};
