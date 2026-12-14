// Opens one language's joining demo in a headless Chromium, as a moonglass page would run it: a page that starts a
// Web Worker, which runs the blur kernel at 1024 and hands the output back; the page sends it here, and it is compared
// with the reference's. Language-neutral: each language brings only its page's folder.
//
//   node trials/join/browser-check.mjs <folder with index.html> [--threads N]
//
// The folder is served on 127.0.0.1 with the headers that make SharedArrayBuffer (and so threads) available
// (cross-origin isolation). The page is opened as index.html?threads=N and must, when done, PUT the raw RGBA16 output
// to /out and set window.rfDone = { ms, threads, note }. A loopback host (for a language with no WebAssembly) may be
// started beside it; the page then reaches it at whatever address it was told in the query (?host=...).
// The browser is launched with moonglass's helper, read in place: nothing of moonglass is changed or depended on.
// RF_MOONGLASS is the moonglass checkout to read it from, and must be set; BROWSER_LIBS, when set, is the helper's own
// setting: folders of libraries the browser needs that the system lacks.

import { createServer } from 'node:http';
import { readFile, writeFile } from 'node:fs/promises';
import { extname, join, resolve } from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';

const root = fileURLToPath(new URL('../..', import.meta.url)); // the repository, from trials/join/
const moonglass = process.env.RF_MOONGLASS;
if (!moonglass) {
  console.error('browser-check.mjs: RF_MOONGLASS is unset; set it to the moonglass checkout whose browser helper launches the page');
  process.exit(2);
}
const folder = resolve(process.argv[2]);
const ti = process.argv.indexOf('--threads');
const threads = ti > 0 ? Number(process.argv[ti + 1]) : 1;
const hi = process.argv.indexOf('--host');
const host = hi > 0 ? process.argv[hi + 1] : '';
const out = join(root, 'target/out/join-' + folder.split('/').slice(-3).join('-') + `-t${threads}.raw`);
const types = { '.html': 'text/html', '.js': 'text/javascript', '.mjs': 'text/javascript', '.wasm': 'application/wasm', '.json': 'application/json' };

const server = createServer(async (req, res) => {
  res.setHeader('Cross-Origin-Opener-Policy', 'same-origin');
  res.setHeader('Cross-Origin-Embedder-Policy', 'require-corp');
  res.setHeader('Cross-Origin-Resource-Policy', 'same-origin');
  const path = decodeURIComponent(new URL(req.url, 'http://x').pathname);
  if (req.method === 'PUT' && path === '/out') {
    const parts = [];
    for await (const p of req) parts.push(p);
    await writeFile(out, Buffer.concat(parts));
    res.end('ok');
    return;
  }
  const file = join(folder, path === '/' ? 'index.html' : path);
  if (!file.startsWith(folder)) { res.statusCode = 403; res.end(); return; }
  try {
    const body = await readFile(file);
    res.setHeader('Content-Type', types[extname(file)] ?? 'application/octet-stream');
    res.end(body);
  } catch {
    res.statusCode = 404;
    res.end();
  }
});
await new Promise((done) => server.listen(0, '127.0.0.1', done));
const port = server.address().port;

const { launch } = await import(pathToFileURL(join(moonglass, 'src/check/browser.mjs')).href);
const browser = await launch();
let code = 1;
try {
  const page = await browser.newPage();
  const logs = [];
  page.on('console', (m) => logs.push(m.text()));
  page.on('pageerror', (e) => logs.push('page error: ' + e.message));
  const opened = Date.now();
  await page.goto(`http://127.0.0.1:${port}/index.html?threads=${threads}${host ? '&host=' + encodeURIComponent(host) : ''}`);
  const done = await page.waitForFunction(() => window.rfDone, null, { timeout: 120000 }).then((h) => h.jsonValue());
  // From opening the page to the result back in it: loading the module, starting threads or reaching a host, the
  // kernel and handing the image back, as a person opening an editor would wait for a first result.
  const firstResultMs = Date.now() - opened;
  const isolated = await page.evaluate(() => self.crossOriginIsolated);
  let verdict;
  try {
    verdict = JSON.parse(execFileSync(join(root, 'target/bin/compare'), [out, join(root, 'target/golden/blur-1024.raw'), '2']).toString());
  } catch (e) {
    verdict = JSON.parse(e.stdout.toString());
  }
  code = verdict.ok ? 0 : 1;
  console.log(JSON.stringify({ folder: folder.replace(root + '/', ''), threads, isolated, firstResultMs, ...done, compare: verdict }));
  if (!verdict.ok) console.log(logs.join('\n'));
} catch (e) {
  console.log(JSON.stringify({ folder, threads, ok: false, error: String(e) }));
} finally {
  await browser.close();
  server.close();
}
process.exit(code);
