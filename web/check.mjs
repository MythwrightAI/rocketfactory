// The editor's end-to-end check and its frame times (host M1), in a headless Chromium: the page opens the 8k test
// picture in the engine's worker, is panned and zoomed a frame at a time, has a layer added and undone, and lists
// every handle in the palette and the `?` sheet. Each step a line, the figures at the end.
//
//   node web/check.mjs [--webgpu] [--gpu webgl2|canvas2d] [--json FILE]   after web/build; serves web/dist/ itself
//
// `--gpu` forces the canvas's rung, as `?gpu=` does in any browser.
//
// The browser is moon glass's check's (`src/check/browser.mjs`): the newest headless shell, its software rungs
// (SwiftShader's WebGL2, and its WebGPU with --webgpu). Frame times are the page's own: the gap between one
// animation frame and the next while the view moves, and the frames the worker handed over.

import { createServer } from 'node:http';
import { readFile, writeFile } from 'node:fs/promises';
import { execFileSync } from 'node:child_process';
import { dirname, extname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..');
const main = resolve(execFileSync('git', ['-C', root, 'rev-parse', '--path-format=absolute', '--git-common-dir'], { encoding: 'utf8' }).trim(), '..');
const moonglass = process.env.ROCKETFACTORY_MOONGLASS ?? resolve(main, '../moonglass');
const { launch, reporter, unreachable } = await import(pathToFileURL(join(moonglass, 'src/check/browser.mjs')).href);
const args = process.argv.slice(2);
const webgpu = args.includes('--webgpu');
const jsonAt = args.indexOf('--json');
const gpuAt = args.indexOf('--gpu');
const forced = gpuAt >= 0 ? `?gpu=${args[gpuAt + 1]}` : '';

const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.wasm': 'application/wasm' };
const server = createServer(async (ask, answer) => {
  const path = join(here, 'dist', decodeURIComponent(new URL(ask.url, 'http://x').pathname).replace(/\/$/, '/index.html'));
  if (!path.startsWith(join(here, 'dist'))) return answer.writeHead(403).end();
  try {
    const body = await readFile(path);
    answer.writeHead(200, { 'content-type': TYPES[extname(path)] ?? 'application/octet-stream' }).end(body);
  } catch {
    answer.writeHead(404).end();
  }
});
await new Promise((up) => server.listen(0, '127.0.0.1', up));
const address = `http://127.0.0.1:${server.address().port}`;

const browser = await launch({ webgpu });
const { said, end } = reporter();
const figures = { webgpu, forced };
try {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  page.on('console', (message) => message.type() === 'error' && errors.push(message.text()));
  let t = Date.now();
  await page.goto(`${address}/${forced}`);
  await page.waitForFunction(() => window.rocketfactoryOpened, null, { timeout: 120_000 });
  figures.openMs = Date.now() - t;
  const opened = await page.evaluate(() => window.rocketfactoryOpened);
  said(opened.ok && /8192 × 8192/.test(opened.said), `the 8k test picture opens in the worker (${opened.said}, ${figures.openMs} ms with the page)`);
  figures.rung = await page.evaluate(() => document.querySelector('[data-rung]')?.textContent ?? '');
  said(figures.rung && !/No graphics/.test(figures.rung), `the canvas got a rung of its own ladder: ${figures.rung}`);

  // The path, measured by the page itself (src/measure.ts), as `?measure` measures it in any browser.
  const measured = await page.evaluate(() => window.rocketfactory.measure());
  Object.assign(figures, measured);
  said(true, `the whole picture is sharp ${Math.round(measured['sharp: the whole picture, ms'])} ms after it opened`);
  for (const name of ['pan at 100%', 'zoom out', 'zoom in']) {
    const one = measured[name];
    said(one.p95 <= 1000 / 60 + 2, `${name}: ${one.frames} frames, p50 ${one.p50.toFixed(1)} ms, p95 ${one.p95.toFixed(1)} ms, worst ${one.worst.toFixed(1)} ms, ${one.over} over 16.7 ms; ${one.handed} frames from the worker, ${one.sharp} sharp, ${one.made} tiles made`);
  }
  said(true, `sharp again ${Math.round(measured['sharp: after the zoom, ms'])} ms after the zoom ended`);
  const sharpAfter = async () => page.waitForFunction(() => window.rocketfactory.shownFrames.at(-1)?.sharp, null, { timeout: 120_000, polling: 50 });

  // A layer added and undone, by their keys, in the Layers and History panels.
  const rows = () => page.evaluate(() => document.querySelectorAll('[aria-label="Layers"] [data-layer]').length);
  await page.click('.ic-host');
  await page.keyboard.press('Control+Shift+N');
  await page.waitForFunction(() => document.querySelectorAll('[aria-label="Layers"] [data-layer]').length === 2, null, { timeout: 10_000 });
  const history = await page.evaluate(() => document.querySelector('[aria-label="History"] [data-step="done"]')?.textContent);
  said((await rows()) === 2 && history === 'New layer', `Ctrl+Shift+N adds a layer: two in Layers, "New layer" in History`);
  await page.keyboard.press('Control+Z');
  await page.waitForFunction(() => document.querySelectorAll('[aria-label="Layers"] [data-layer]').length === 1, null, { timeout: 10_000 });
  const undone = await page.evaluate(() => document.querySelector('[aria-label="History"] [data-step="undone"]')?.textContent);
  said((await rows()) === 1 && undone === 'New layer', 'Ctrl+Z undoes it: one layer, the step undone in History');
  await sharpAfter();
  await page.screenshot({ path: join(here, 'dist', `check${webgpu ? '-webgpu' : ''}.png`) });

  // Every handle in the palette and the ? sheet.
  const titles = await page.evaluate(() => window.rocketfactory.engine.handles.map((one) => one.title));
  await page.keyboard.press('Control+K');
  await page.waitForTimeout(300);
  const palette = await page.evaluate(() => document.body.innerText);
  await page.keyboard.press('Escape');
  said(titles.every((title) => palette.includes(title)), `every handle is in the palette: ${titles.join(', ')}`);
  await page.click('.ic-host');
  await page.keyboard.press('Shift+?');
  await page.waitForTimeout(300);
  const sheet = await page.evaluate(() => document.body.innerText);
  await page.keyboard.press('Escape');
  said(titles.every((title) => sheet.includes(title)), 'every handle is in the ? sheet with its keys');
  const missing = await unreachable(page);
  said(missing.length === 0, `every command has keys or is palette-only${missing.length ? `: ${missing.join(', ')}` : ''}`);
  said(errors.length === 0, `no error on the page${errors.length ? `: ${errors.join(' | ')}` : ''}`);
} finally {
  await browser.close();
  server.close();
}
console.log(JSON.stringify(figures, null, 2));
if (jsonAt >= 0) await writeFile(args[jsonAt + 1], JSON.stringify(figures, null, 2));
process.exit(end('the editor check'));
