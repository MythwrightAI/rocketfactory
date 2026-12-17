// The editor's check of opening and exporting (card rocketfactory-91, the open-and-export design), in a headless
// Chromium, apart from `check.mjs` so that it can be run alone. Each step a line:
//
// - every seed the readers keep, opened by File > Open and the browser's file box, each in a new worker that becomes
//   the document's, the one before ended;
// - each of the seven ways an open ends, said as written, the document before left as it was (its picture, its layers,
//   its undo), and no reading worker left running: over the cap (never read, at the cap's edge read), the browser
//   unable to read it, refused by its reader, the reading worker failing (a WebAssembly trap inside the read, and an
//   engine that does not start), past the deadline (a file the browser never gives, bytes never given, a worker never
//   ready), and stopped (Stop offered from its time, not before);
// - an answer that comes after its open has settled, by Stop or by a newer open, dropped;
// - "Reload the page" never said for a reading worker;
// - the Export panel's plan for canvases about the limits (raw at 8192 × 8192, deflate past the file cap, "may not" and
//   "will not" open again, a raw export past 1 GiB refused before the press), each as the engine says it;
// - exports by the panel's one press: the file written as the reply says, its progress shown row by row, a TIFF and a
//   PNG opened again and shown as before; called off; a save that fails; a part the page does not take and a file past
//   the most an export may be, each no file; no command or stroke taken meanwhile; a download where the browser has
//   no save dialog; pixels clipped counted;
// - opening and exporting held apart, each way: File > Open, and a file given, refused while an export is written or
//   its save dialog is up; Export not pressed while an open is under way; an export and a plan still asked of a worker
//   that stops being the document's settled, not stranded; a polygon, a drag or a panel's control (the opacity
//   slider, a layer's eye, an Adjustments button) held as a file opened reaching nothing of it, and kept where the
//   open was refused; a stroke, a transform and an adjustment's slider under way ending as before (check-apart.mjs).
//
//   node web/check-files.mjs [--webgpu] [--gpu webgl2|canvas2d] [--only opening|exporting|apart]   after web/build
//   node web/check-files.mjs --cost DIR [--json FILE]                     the cost table: each file in DIR opened and the
//                                                                          largest exported, time and memory
//
// The crafted files (a canvas past the limits holding small layers, a TIFF that declares 768 MiB in junk strips) are
// made from the readers' kept seeds into web/dist/check-files/ as it starts. Memory is the worker's WebAssembly memory,
// which only grows (its high mark), and, on Linux, the renderer process's high mark (VmHWM), which holds the page and
// every worker. What is past 3 GB is not measured here.

import { createServer } from 'node:http';
import { mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { readFile, writeFile } from 'node:fs/promises';
import { execFileSync } from 'node:child_process';
import { basename, dirname, extname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..');
const main = resolve(execFileSync('git', ['-C', root, 'rev-parse', '--path-format=absolute', '--git-common-dir'], { encoding: 'utf8' }).trim(), '..');
const moonglass = process.env.ROCKETFACTORY_MOONGLASS ?? resolve(main, '../moonglass');
const { launch, reporter } = await import(pathToFileURL(join(moonglass, 'src/check/browser.mjs')).href);
const apart = await import('./check-apart.mjs');
const args = process.argv.slice(2);
const webgpu = args.includes('--webgpu');
const gpuAt = args.indexOf('--gpu');
const rung = gpuAt >= 0 ? `gpu=${args[gpuAt + 1]}&` : '';
const costAt = args.indexOf('--cost');
const onlyAt = args.indexOf('--only');
const only = onlyAt >= 0 ? args[onlyAt + 1] : '';
const jsonAt = args.indexOf('--json');
const MIB = 1 << 20;

const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.wasm': 'application/wasm' };
const server = createServer(async (ask, answer) => {
  const path = join(here, 'dist', decodeURIComponent(new URL(ask.url, 'http://x').pathname).replace(/\/$/, '/index.html'));
  if (!path.startsWith(join(here, 'dist'))) return answer.writeHead(403).end();
  let body;
  try {
    body = await readFile(path);
  } catch {
    return answer.writeHead(404).end();
  }
  answer.writeHead(200, { 'content-type': TYPES[extname(path)] ?? 'application/octet-stream' }).end(body);
});
await new Promise((up) => server.listen(0, '127.0.0.1', up));
const address = `http://127.0.0.1:${server.address().port}`;

// The crafted files, made from the readers' kept seeds.
const seeds = join(root, 'crates/readers/fuzz/corpus');
const made = join(here, 'dist/check-files');
mkdirSync(made, { recursive: true });
/** The layered seed with its canvas made `width` × `height` and its composite PackBits rows of nothing. */
function canvasFile(width, height) {
  const seed = readFileSync(join(seeds, 'psd/layers-8.psd'));
  const channels = seed.readUInt16BE(12);
  let at = 26;
  for (let i = 0; i < 3; i++) at += 4 + seed.readUInt32BE(at);
  const head = Buffer.from(seed.subarray(0, at));
  head.writeUInt32BE(height, 14);
  head.writeUInt32BE(width, 18);
  const row = [];
  for (let left = width; left >= 2; left -= Math.min(128, left)) row.push((257 - Math.min(128, left)) & 255, 0);
  if (width % 128 === 1) row.push(0, 0);
  const rows = height * channels;
  const counts = Buffer.alloc(rows * 2);
  for (let i = 0; i < rows; i++) counts.writeUInt16BE(row.length, i * 2);
  const path = join(made, `canvas-${width}x${height}.psd`);
  writeFileSync(path, Buffer.concat([head, Buffer.from([0, 1]), counts, Buffer.concat(Array.from({ length: rows }, () => Buffer.from(row)))]));
  return path;
}
/** A TIFF declaring `width` × `height` RGBA at 16 bits, deflated in strips of a row, each 64 bytes of junk: enough
 *  stored bytes that the reader reserves the whole declared image, and refused at its first strip. */
function manyStrips(width, height) {
  const entries = 11;
  const after = 8 + 2 + entries * 12 + 4;
  const bitsAt = after;
  const offsetsAt = bitsAt + 8;
  const countsAt = offsetsAt + 4 * height;
  const dataAt = countsAt + 4 * height;
  const file = Buffer.alloc(dataAt + 64 * height, 0xff);
  file.write('II*\0', 0, 'latin1');
  file.writeUInt32LE(8, 4);
  file.writeUInt16LE(entries, 8);
  const fields = [[256, 4, 1, width], [257, 4, 1, height], [258, 3, 4, bitsAt], [259, 3, 1, 8], [262, 3, 1, 2], [273, 4, height, offsetsAt], [277, 3, 1, 4], [278, 4, 1, 1], [279, 4, height, countsAt], [284, 3, 1, 1], [338, 3, 1, 2]];
  fields.forEach(([tag, type, count, value], i) => {
    const at = 10 + i * 12;
    file.writeUInt16LE(tag, at);
    file.writeUInt16LE(type, at + 2);
    file.writeUInt32LE(count, at + 4);
    file.writeUInt32LE(0, at + 8);
    if (type === 3 && count === 1) file.writeUInt16LE(value, at + 8);
    else file.writeUInt32LE(value, at + 8);
  });
  file.writeUInt32LE(0, 10 + entries * 12);
  for (let i = 0; i < 4; i++) file.writeUInt16LE(16, bitsAt + 2 * i);
  for (let i = 0; i < height; i++) {
    file.writeUInt32LE(dataAt + 64 * i, offsetsAt + 4 * i);
    file.writeUInt32LE(64, countsAt + 4 * i);
  }
  const path = join(made, `many-strips-${width}x${height}.tif`);
  writeFileSync(path, file);
  return path;
}

/** Each renderer process this run started, by its process id, and its high mark of memory, in bytes (Linux alone
 *  says). */
function renderers() {
  const out = new Map();
  const parents = new Map();
  let entries = [];
  try {
    entries = readdirSync('/proc').filter((one) => /^\d+$/.test(one));
  } catch {
    return out;
  }
  for (const pid of entries) {
    try {
      const stat = readFileSync(`/proc/${pid}/stat`, 'utf8');
      parents.set(Number(pid), Number(stat.slice(stat.lastIndexOf(')') + 2).split(' ')[1]));
    } catch {} // It ended as it was read.
  }
  const ours = (pid) => {
    for (let up = pid, deep = 0; up && deep < 16; deep++, up = parents.get(up)) if (up === process.pid) return true;
    return false;
  };
  for (const pid of entries) {
    try {
      if (!ours(Number(pid)) || !readFileSync(`/proc/${pid}/cmdline`, 'utf8').includes('--type=renderer')) continue;
      const high = /^VmHWM:\s+(\d+) kB/m.exec(readFileSync(`/proc/${pid}/status`, 'utf8'));
      if (high) out.set(Number(pid), Number(high[1]) * 1024);
    } catch {} // It ended as it was read.
  }
  return out;
}

// In every page: the browser's file box in place of its open picker (which a check cannot fill), and its save
// dialog played by the page itself, keeping what is written, or called off, or failing, as the check asks.
const PLAYED = () => {
  window.showOpenFilePicker = undefined;
  window.rfSaved = [];
  window.rfSaveMode = 'keep';
  window.rfAsked = 0;
  if (new URLSearchParams(location.search).has('nosave')) window.showSaveFilePicker = undefined;
  else
    window.showSaveFilePicker = async ({ suggestedName } = {}) => {
      window.rfAsked += 1;
      // Held: the dialog stays up until the check lets it go (`rfRelease`), as a person choosing a folder does.
      if (window.rfSaveMode === 'hold') await new Promise((done) => (window.rfRelease = done));
      if (window.rfSaveMode === 'abort') throw new DOMException('The person called it off.', 'AbortError');
      return {
        name: suggestedName,
        getFile: async () => window.rfSaved.at(-1)?.blob,
        createWritable: async () => ({
          async write(blob) {
            if (window.rfSaveMode === 'fail') throw new Error('The disk is full.');
            window.rfSaved.push({ name: suggestedName, blob });
          },
          async close() {},
        }),
      };
    };
};

const browser = await launch({ webgpu });
const { said, end } = reporter();
const figures = { webgpu, rung };
/** A page of its own at `query`, its errors kept, ready once the test picture (or none) is open. */
async function page(query) {
  const one = await browser.newPage({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 1, acceptDownloads: true });
  one.errors = [];
  one.on('pageerror', (error) => one.errors.push(error.message));
  one.on('console', (message) => message.type() === 'error' && one.errors.push(message.text()));
  await one.addInitScript(PLAYED);
  await one.goto(`${address}/?${rung}${query}`);
  // A machine whose other work starves the browser has been seen to take a minute to compile the module.
  await one.waitForFunction(() => window.rocketfactory && (window.rocketfactoryOpened || new URLSearchParams(location.search).get('open') === '0'), null, { timeout: 300_000 });
  return one;
}
const engineOf = (one) => one.evaluate(() => {
  const e = window.rocketfactory.engine;
  return { state: e.state, name: e.name, opens: e.opens, reads: e.reads, dropped: e.dropped, readers: e.readers, generation: e.generation, memory: e.memory, last: e.lastOpened, opening: e.opening ? e.opening.number : null };
});
const settled = (one) => one.waitForFunction(() => window.rocketfactoryView.settled(), null, { timeout: 120_000, polling: 50 });
/** The canvas alone as the page shows it, nothing over it. */
async function shot(one) {
  await settled(one);
  const box = await one.evaluate(() => {
    const at = document.querySelector('.ic-host canvas').getBoundingClientRect();
    return { x: at.left, y: at.top, width: at.width, height: at.height };
  });
  const style = await one.addStyleTag({ content: 'body * { visibility: hidden !important } .ic-host canvas { visibility: visible !important }' });
  const picture = await one.screenshot({ clip: box });
  await style.evaluate((node) => node.remove());
  return picture;
}
/** What the document is: its state as the session says it, and its picture. */
async function fingerprint(one) {
  const { state } = await engineOf(one);
  return { state: JSON.stringify({ ...state, stroking: undefined }), picture: (await shot(one)).toString('base64') };
}
const same = (a, b) => a.state === b.state && a.picture === b.picture;
/** Opens `bytes` as a file named `name` through the engine's own open, as the picker hands one over; `how` makes the
 *  file the browser gives stall or fail, `faults` are the open's. Waits for it to settle; its outcome. */
function opened(one, name, bytes, { how = 'whole', size = null, faults = {} } = {}) {
  return one.evaluate(
    async ({ name, bytes, how, size, faults }) => {
      const data = new Uint8Array(bytes);
      window.rfArrayBuffers = 0;
      const file = {
        name,
        blob: async () => {
          if (how === 'no file') return new Promise(() => {});
          if (how === 'file refused') throw new DOMException('The file could not be found.', 'NotFoundError');
          return {
            size: size ?? data.length,
            arrayBuffer: async () => {
              window.rfArrayBuffers += 1;
              if (how === 'stalled') return new Promise(() => {});
              if (how === 'unreadable') throw new DOMException('The file could not be read.', 'NotReadableError');
              return data.slice().buffer;
            },
          };
        },
      };
      const opening = window.rocketfactory.engine.open(file, faults);
      // Bounded: an open that never settles is a failure said, not a check that waits for good.
      const outcome = await Promise.race([opening.settled, new Promise((done) => setTimeout(() => done({ kind: 'never settled', said: '' }), 90_000))]);
      return { ...outcome, arrayBuffers: window.rfArrayBuffers };
    },
    { name, bytes: [...bytes], how, size, faults },
  );
}
/** Opens the file at `path` as a person does: File > Open by its keys, and the file given to the browser's file box. */
async function picked(one, path) {
  await one.evaluate(() => document.querySelector('.ic-host').focus());
  const [chooser] = await Promise.all([one.waitForEvent('filechooser', { timeout: 30_000 }), one.keyboard.press('Control+O')]);
  const before = (await engineOf(one)).opens;
  await chooser.setFiles(path);
  await one.waitForFunction((was) => window.rocketfactory.engine.opens > was && !window.rocketfactory.engine.opening, before, { timeout: 180_000, polling: 50 });
  return (await engineOf(one)).last;
}
const workersOf = (one) => one.workers().length;

try {
  if (costAt >= 0) await cost(args[costAt + 1]);
  else await steps();
} catch (error) {
  const lines = error.message.split('\n');
  said(false, `the check stopped: ${[lines[0], ...lines.filter((line) => /intercepts|not visible|not stable|not enabled|waiting for/.test(line)).slice(-3)].join(' | ')}`);
} finally {
  // Bounded: a browser whose page is stuck has been seen never to close.
  await Promise.race([browser.close(), new Promise((done) => setTimeout(done, 30_000))]);
  server.close();
}
console.log(JSON.stringify(figures, null, 2));
if (jsonAt >= 0) await writeFile(args[jsonAt + 1], JSON.stringify(figures, null, 2));
process.exit(end('the files check'));

async function steps() {
  if (only === 'exporting') return exportSteps();
  if (only === 'apart') return apartSteps();
  // Opening: a page with its faults on, a small test picture, Stop offered from 1 s and the deadline at 3 s.
  const one = await page('faults&side=512&stopAt=1000&deadline=3000');
  const bodies = [];
  const seen = async () => bodies.push(await one.evaluate(() => document.body.innerText));
  // Every seed the readers keep, by File > Open: each opened in a new worker, the one before ended.
  const opens = [];
  for (const format of ['png', 'tiff', 'psd']) {
    for (const file of readdirSync(join(seeds, format)).sort()) {
      const before = await engineOf(one);
      const outcome = await picked(one, join(seeds, format, file));
      const after = await engineOf(one);
      opens.push({ file, ok: outcome.kind === 'opened' && /^Opened .+, \d+ × \d+, \d+ layers?\.$/.test(outcome.said) && after.generation === before.generation + 1 && after.readers === 0 && workersOf(one) === 1, said: outcome.said });
    }
  }
  const failedOpens = opens.filter((o) => !o.ok);
  said(opens.length === 12 && failedOpens.length === 0, `the readers' 12 kept seeds each opened by Ctrl+O and the file box, each in a new worker that is the document's, one worker left${failedOpens.length ? `: ${failedOpens.map((o) => `${o.file} "${o.said}"`).join('; ')}` : ''}`);
  await one.evaluate(() => window.rocketfactory.engine.command('raster.layer.add'));
  const before = await fingerprint(one);
  const seed = readFileSync(join(seeds, 'png/rgba-8.png'));
  const kept = async (outcome, kind, sentence, what) => {
    await seen();
    const now = await engineOf(one);
    const ok = outcome.kind === kind && outcome.said === sentence && same(before, await fingerprint(one)) && now.readers === 0 && workersOf(one) === 1;
    said(ok, `${what}: ${outcome.kind}, "${outcome.said}"${outcome.said === sentence ? '' : ` (wanted "${sentence}")`}; the document before as it was, no reading worker left (${now.readers}, ${workersOf(one)} workers)`);
    return ok;
  };

  // Over the cap, from the file's size alone: never read; at the cap exactly, read.
  let outcome = await opened(one, 'big.png', seed, { size: 520 * MIB + 1 });
  await kept(outcome, 'over the cap', 'big.png is 520.0 MiB, more than the 520 MiB a file may be here.', 'a file 1 byte past 520 MiB');
  said(outcome.arrayBuffers === 0, `a file past the cap is never read: its bytes asked for ${outcome.arrayBuffers} times`);
  outcome = await opened(one, 'edge.png', Buffer.from('not a picture at all'), { size: 520 * MIB });
  said(outcome.arrayBuffers === 1 && outcome.kind === 'refused', `a file of exactly 520 MiB is read: its bytes asked for once, then ${outcome.kind}, "${outcome.said}"`);
  // The browser unable to give the file, or its bytes.
  outcome = await opened(one, 'gone.png', seed, { how: 'unreadable' });
  await kept(outcome, 'unreadable', 'gone.png could not be read from this computer: The file could not be read.', "bytes the browser cannot read");
  outcome = await opened(one, 'moved.png', seed, { how: 'file refused' });
  await kept(outcome, 'unreadable', 'moved.png could not be read from this computer: The file could not be found.', 'a file the browser cannot give');
  // Refused by its reader: a picture cut short, and bytes that are no picture this reads, each the reader's own sentence.
  outcome = await opened(one, 'cut.png', seed.subarray(0, 300));
  await kept(outcome, 'refused', outcome.said, 'a PNG cut short');
  said(/png/i.test(outcome.said) && !/stopped the engine/.test(outcome.said), `its sentence is the reader's: "${outcome.said}"`);
  outcome = await opened(one, 'notes.txt', Buffer.from('These are notes, not a picture.'));
  await kept(outcome, 'refused', outcome.said, 'a text file');
  // The many-strip TIFF: refused at its first strip after reserving the image it declares, its worker ended.
  const strips = readFileSync(manyStrips(8192, 12287));
  outcome = await opened(one, 'many-strips.tif', strips);
  await kept(outcome, 'refused', outcome.said, 'a TIFF declaring 767.9 MiB in 12,287 junk strips');
  figures.manyStrips = { said: outcome.said, memory: outcome.memory, ms: outcome.ms };
  said(outcome.memory >= 805_240_832, `it reserved its declared samples before its first strip was refused: the reading worker's memory came to ${(outcome.memory / MIB).toFixed(0)} MiB`);
  // The reading worker failing: a trap inside the read, and an engine that does not start.
  outcome = await opened(one, 'trap.png', seed, { faults: { trap: true } });
  await kept(outcome, 'failed', 'trap.png could not be opened: reading it stopped the engine. What was open before is as it was.', 'a WebAssembly trap inside the read');
  outcome = await opened(one, 'nostart.png', seed, { faults: { script: './no-such-worker.js' } });
  await kept(outcome, 'failed', 'nostart.png could not be opened: the engine to read it did not start. What was open before is as it was.', 'a reading worker whose engine does not start');
  // Past the deadline, counted from the moment the file was given.
  for (const [how, faults, what] of [['no file', {}, 'a file the browser never gives'], ['stalled', {}, 'bytes the browser never gives'], ['whole', { silent: true }, 'a reading worker never ready']]) {
    outcome = await opened(one, 'slow.png', seed, { how, faults });
    await kept(outcome, 'deadline', 'slow.png took longer than 3 s to read and was let go. What was open before is as it was.', `${what}, the deadline lowered to 3 s`);
    said(outcome.ms >= 3000 && outcome.ms < 4500, `${what}: let go ${Math.round(outcome.ms)} ms after the file was given`);
  }
  // Stopped: Stop offered from its time (1 s here), not before, and pressed.
  const stopped = one.evaluate(() => window.rocketfactory.engine.open({ name: 'stop.png', blob: async () => ({ size: 10, arrayBuffer: () => new Promise(() => {}) }) }).settled);
  await one.waitForTimeout(500);
  const early = await one.evaluate(() => !!document.querySelector('[data-stop]'));
  await one.waitForSelector('[data-stop]', { timeout: 5000 });
  const offeredAt = await one.evaluate(() => performance.now() - window.rocketfactory.engine.opening.began);
  await one.click('[data-stop]');
  outcome = await stopped;
  await kept(outcome, 'stopped', 'Opening stop.png was stopped.', 'Stop pressed');
  said(!early && offeredAt >= 1000, `Stop is not offered at 500 ms, and is at ${Math.round(offeredAt)} ms`);

  // An answer after its open settled is dropped: one held 1.5 s and stopped at once, and one passed by a newer open.
  const dropped = (await engineOf(one)).dropped;
  outcome = await one.evaluate(async (bytes) => {
    const e = window.rocketfactory.engine;
    const opening = e.open({ name: 'late.png', blob: async () => new Blob([new Uint8Array(bytes)]) }, { hold: 1500, keep: true });
    await new Promise((done) => setTimeout(done, 200));
    opening.stop();
    return opening.settled;
  }, [...seed]);
  await one.waitForFunction((was) => window.rocketfactory.engine.dropped > was, dropped, { timeout: 10_000 }).catch(() => {});
  const afterLate = await engineOf(one);
  said(outcome.kind === 'stopped' && afterLate.dropped === dropped + 1 && same(before, await fingerprint(one)) && workersOf(one) === 1, `a late "opened" after Stop is dropped (${afterLate.dropped - dropped} dropped), the document before as it was, its worker ended`);
  const second = readFileSync(join(seeds, 'png/rgb-16.png'));
  const newer = await one.evaluate(async ({ first, second }) => {
    const e = window.rocketfactory.engine;
    const older = e.open({ name: 'older.png', blob: async () => new Blob([new Uint8Array(first)]) }, { hold: 1500, keep: true });
    await new Promise((done) => setTimeout(done, 200));
    const younger = e.open({ name: 'newer.png', blob: async () => new Blob([new Uint8Array(second)]) });
    return { older: await older.settled, younger: await younger.settled };
  }, { first: [...seed], second: [...second] });
  await one.waitForFunction((was) => window.rocketfactory.engine.dropped > was, dropped + 1, { timeout: 10_000 }).catch(() => {});
  const afterNewer = await engineOf(one);
  said(newer.older.kind === 'stopped' && newer.younger.kind === 'opened' && afterNewer.dropped === dropped + 2 && afterNewer.name === 'newer.png' && workersOf(one) === 1, `a late "opened" of an open a newer one passed is dropped: the document is ${afterNewer.name} ("${newer.younger.said}"), ${afterNewer.dropped - dropped - 1} more dropped`);
  await seen();
  said(!bodies.some((text) => /Reload the page/.test(text)) && one.errors.length === 0, `"Reload the page" never said for a reading worker${one.errors.length ? `; errors: ${one.errors.join(' | ')}` : ''}`);
  await one.close();

  if (only !== 'opening') {
    await exportSteps();
    await apartSteps();
  }
}

/** The apart half (`check-apart.mjs`), given this check's page, reporter and helpers. */
function apartSteps() {
  return apart.apartSteps({ page, engineOf, picked, said, settled, canvasFile, seeds, made });
}

/** The Export panel and its press. */
async function exportSteps() {
  const one = await page('faults&side=1024');
  await one.evaluate(() => window.moonglassDemo.app.openView('export'));
  await one.waitForSelector('[data-export]');
  const panel = () => one.evaluate(() => ({
    compression: document.querySelector('[data-compression]')?.textContent ?? '',
    reopen: document.querySelector('[data-reopen]')?.dataset.reopen ?? 'opens',
    reopenSaid: document.querySelector('[data-reopen]')?.textContent ?? '',
    refused: document.querySelector('[data-plan-refused]')?.textContent ?? '',
    warning: document.querySelector('[data-warning]')?.textContent ?? '',
    pressable: !document.querySelector('[data-export]').disabled,
    exported: document.querySelector('[data-exported]')?.textContent ?? '',
  }));
  // The panel shows a plan only for the line and the canvas it answers: waited for, never a while.
  const planShown = () => one.waitForFunction(() => {
    const panel = document.querySelector('.rf-export');
    return panel && panel.dataset.planned === panel.dataset.asked;
  }, null, { timeout: 60_000, polling: 50 });
  const choose = async (label, value) => {
    await one.selectOption(`.rf-export [aria-label="${label}"]`, value);
    await planShown();
  };
  // The plan for canvases about the limits, each a crafted file of small layers.
  const plans = [];
  for (const [w, h, settings, want] of [
    [8192, 8192, [], { compression: 'Raw, 512 MiB.', reopen: 'opens' }],
    [8192, 10000, [], { compression: 'Deflated: raw would be 625 MiB, past the 520 MiB this editor opens.', reopen: 'may not' }],
    [8192, 10000, [['Compression', 'raw']], { compression: 'Raw, 625 MiB.', reopen: 'will not' }],
    [12000, 12000, [['Compression', 'auto']], { compression: 'Deflated: raw would be 1099 MiB, past the 520 MiB this editor opens.', reopen: 'will not' }],
    [12000, 12000, [['Compression', 'raw']], { refused: 'A raw TIFF of this picture would be 1099 MiB, past the 1 GiB an export may be here: choose deflate.' }],
    [12000, 12000, [['Compression', 'auto'], ['Format', 'png']], { compression: 'Deflated, as every PNG is.', reopen: 'will not' }],
  ]) {
    const name = `canvas-${w}x${h}.psd`;
    if ((await engineOf(one)).name !== name) await picked(one, canvasFile(w, h));
    for (const [label, value] of settings) await choose(label, value);
    await planShown();
    const shown = await panel();
    const ok = want.refused ? shown.refused === want.refused && !shown.pressable : shown.compression === want.compression && shown.reopen === want.reopen && shown.pressable && /takes about \d+ s, an estimate/.test(shown.warning);
    plans.push(ok);
    said(ok, `${w} × ${h}, ${settings.map((s) => s[1]).join(', ') || 'TIFF 16-bit chosen for the size'}: ${shown.refused ? `refused before the press, "${shown.refused}"` : `"${shown.compression}"; ${shown.reopen}${shown.reopenSaid ? ` ("${shown.reopenSaid}")` : ''}; "${shown.warning}"`}`);
  }
  await choose('Format', 'tiff');
  await choose('Compression', 'auto');
  // Back to a picture of its own to export, fitted to the view as an opened one is.
  const testPicture = async (side) => {
    await one.evaluate(async (side) => {
      const e = window.rocketfactory.engine;
      await e.command(`raster.document.open-test-image width=${side} height=${side}`);
      e.name = 'test picture';
      window.rocketfactoryView.fit();
    }, side);
    await one.waitForFunction((side) => window.rocketfactory.engine.state.width === side, side, { timeout: 60_000 });
  };
  // 2048 × 2048: a raw 16-bit TIFF of it is three parts of the file, so parts out of order would show.
  await testPicture(2048);
  // Compared at 100%, level 0: a coarser level averages what the document holds, where a file holds it clipped.
  const actual = async () => {
    await one.evaluate(() => window.rocketfactoryView.set({ x: 600, y: 600, scale: 1 }));
    return shot(one);
  };
  const original = await actual();
  const clippedSaid = [];
  /** Presses Export once; what the panel said, the progress it showed, and what was saved. */
  const press = async () => {
    await planShown();
    await one.evaluate(() => {
      window.rfProgress = [];
      window.rfWatch?.disconnect();
      window.rfWatch = new MutationObserver(() => {
        const at = document.querySelector('[data-progress]')?.dataset.progress;
        if (at && window.rfProgress.at(-1) !== at) window.rfProgress.push(at);
      });
      window.rfWatch.observe(document.querySelector('.rf-export'), { subtree: true, childList: true, attributes: true });
      window.rfSavedBefore = window.rfSaved.length;
    });
    const presses = await one.evaluate(() => Number(document.querySelector('.rf-export').dataset.settled));
    const began = Date.now();
    await one.click('[data-export]');
    await one.waitForFunction((was) => Number(document.querySelector('.rf-export').dataset.settled) > was, presses, { timeout: 300_000, polling: 50 });
    return { ms: Date.now() - began, ...(await panel()), progress: await one.evaluate(() => window.rfProgress), saved: await one.evaluate(() => window.rfSaved.slice(window.rfSavedBefore).map((one) => ({ name: one.name, size: one.blob.size }))) };
  };
  const rowsMoved = (progress, all) => new Set(progress).size >= 3 && progress.at(-1) === `${all}/${all}`;
  // A raw TIFF, a deflated TIFF and a PNG, each written as its reply says, its progress shown, and opened again.
  for (const [settings, file, what] of [
    [[['Format', 'tiff'], ['Compression', 'raw']], 'test picture.tif', 'a 16-bit TIFF', 'raw'],
    [[['Format', 'tiff'], ['Compression', 'deflate']], 'test picture.tif', 'a 16-bit TIFF', 'deflated'],
    [[['Format', 'png']], 'test picture.png', 'a 16-bit PNG', 'PNG'],
  ]) {
    for (const [label, value] of settings) await choose(label, value);
    const done = await press();
    // The test picture holds colours past what a file holds: each export counts the same pixels clipped.
    const reply = new RegExp(`^Exported 2048 × 2048 as ${what}: the picture, its 1 layer flattened\\. (No colour was clipped|(\\d+) pixels? had a colour clipped to what the file holds)\\.$`).exec(done.exported);
    clippedSaid.push(reply?.[2] ?? '0');
    said(!!reply && done.saved.length === 1 && done.saved[0].name === file && rowsMoved(done.progress, 2048), `${settings.map((s) => s[1]).join(' ')}: one press, the save dialog first, "${done.exported}", ${done.saved[0]?.size ?? 0} bytes saved as ${done.saved[0]?.name}; progress shown ${new Set(done.progress).size} times, ending ${done.progress.at(-1)}; ${done.ms} ms`);
    const back = await one.evaluate(async () => {
      const saved = window.rfSaved.at(-1);
      const opening = window.rocketfactory.engine.open({ name: `again-${saved.name}`, blob: async () => saved.blob });
      return opening.settled;
    });
    await one.waitForFunction((n) => window.rocketfactory.engine.generation === n, (await engineOf(one)).generation, { timeout: 30_000 });
    const again = await actual();
    const differs = pixelsDiffer(original, again);
    said(back.kind === 'opened' && differs <= 1, `it opens again: "${back.said}", shown as the picture was (largest difference ${differs} of 255)`);
    await testPicture(2048);
  }
  said(new Set(clippedSaid).size === 1, `each export of the same picture counts the same pixels clipped: ${clippedSaid.join(', ')}`);
  await choose('Format', 'tiff');
  await choose('Compression', 'raw');
  // Called off, and a save that fails: nothing kept.
  await one.evaluate(() => (window.rfSaveMode = 'abort'));
  let done = await press();
  said(done.exported === 'Export called off.' && done.saved.length === 0 && done.progress.length === 0, `the save dialog called off: "${done.exported}", nothing written`);
  await one.evaluate(() => (window.rfSaveMode = 'fail'));
  done = await press();
  said(done.exported === 'The disk is full. The export was not kept: export again to try once more.' && done.saved.length === 0, `a save that fails: "${done.exported}"`);
  await one.evaluate(() => (window.rfSaveMode = 'keep'));
  // A part the page does not take, and a file past the most an export may be: no file, the parts let go.
  await testPicture(2560);
  await one.evaluate(() => (window.rocketfactory.engine.failPartAt = 1));
  done = await press();
  said(/^The export failed, and no file was made: .*part 1/.test(done.exported) && done.saved.length === 0, `a raw TIFF of 50 MiB whose part 1 the page does not take: "${done.exported}", nothing saved`);
  await one.evaluate(() => {
    window.rocketfactory.engine.failPartAt = null;
    window.rocketfactory.engine.holdExports(1 << 20);
  });
  done = await press();
  said(/^The export failed, and no file was made: .*the file would pass the 1\.0 MiB an export may be here/.test(done.exported) && done.saved.length === 0, `an export held to 1 MiB passing it partway: "${done.exported}", nothing saved`);
  await one.evaluate(() => window.rocketfactory.engine.holdExports(2 ** 30));
  // Nothing taken while an export is written: a command and a stroke refused at once, nothing queued to land after.
  await choose('Format', 'png');
  const steps = (await engineOf(one)).state.undo.length;
  await one.evaluate(() => {
    window.rfRefused = [];
    window.rfTried = false;
    window.rfWatchExport = setInterval(async () => {
      const e = window.rocketfactory.engine;
      if (!e.exporting || window.rfTried) return;
      window.rfTried = true;
      window.rfRefused.push((await e.command('raster.layer.add')).said);
      const stroke = e.strokeBegin('paint.brush radius=20 hardness=1 pressure=false tilt=0 opacity=1 flow=1 colour=#ffffff');
      e.strokeTo(stroke.stroke, [100, 100, 1, 0, 0, 0, 200, 200, 1, 0, 0, 10], 0, 10);
      window.rfRefused.push((await stroke.done).said, (await e.strokeEnd(stroke.stroke)).said);
    }, 100);
  });
  done = await press();
  const refused = await one.evaluate(() => (clearInterval(window.rfWatchExport), window.rfRefused));
  await one.waitForTimeout(500);
  const after = (await engineOf(one)).state;
  said(refused.length === 3 && refused.every((one) => one === 'An export is being written: nothing else is taken until the file is written.') && after.undo.length === steps && after.layers.length === 1 && /^Exported 2560 × 2560/.test(done.exported), `during a PNG export of 2560 × 2560 (${done.ms} ms) a command, a stroke's start and its end are refused at once, and nothing lands after: ${after.undo.length - steps} steps added`);
  // Pixels clipped: white added over the picture, exported at 8 bits.
  await one.evaluate(async () => {
    const e = window.rocketfactory.engine;
    await e.command('raster.document.open-test-image width=1024 height=1024');
    e.name = 'test picture';
    await e.command('raster.layer.add');
    const top = e.state.active;
    await e.command(`raster.layer.blend layer=${top} mode=add`);
    const stroke = e.strokeBegin('paint.brush radius=120 hardness=1 pressure=false tilt=0 opacity=1 flow=1 colour=#ffffff');
    await stroke.done;
    e.strokeTo(stroke.stroke, [300, 512, 1, 0, 0, 0, 700, 512, 1, 0, 0, 50], 0, 50);
    await e.strokeEnd(stroke.stroke);
  });
  await choose('Bits a sample', '8');
  done = await press();
  said(/^Exported 1024 × 1024 as an 8-bit PNG: the picture, its 2 layers flattened\. \d+ pixels had a colour clipped to what the file holds\.$/.test(done.exported), `white added over the picture, exported at 8 bits: "${done.exported}"`);
  said(one.errors.length === 0, `no error on the page${one.errors.length ? `: ${one.errors.join(' | ')}` : ''}`);
  await one.close();

  // Where the browser has no save dialog, the file is downloaded once written, however long after the press.
  const plain = await page('side=2048&nosave');
  await plain.evaluate(() => window.moonglassDemo.app.openView('export'));
  await plain.waitForSelector('[data-export]');
  await plain.selectOption('.rf-export [aria-label="Format"]', 'png');
  await plain.waitForFunction(() => {
    const panel = document.querySelector('.rf-export');
    return panel.dataset.planned === panel.dataset.asked && /png/.test(panel.dataset.asked);
  }, null, { timeout: 60_000, polling: 50 });
  const began = Date.now();
  const [download] = await Promise.all([plain.waitForEvent('download', { timeout: 300_000 }), plain.click('[data-export]')]);
  const path = await download.path();
  const size = path ? readFileSync(path).length : 0;
  const reply = await plain.waitForFunction(() => document.querySelector('[data-exported]')?.textContent, null, { timeout: 30_000 }).then((one) => one.jsonValue());
  said(download.suggestedFilename() === 'test picture.png' && size > 0 && /^Exported 2048 × 2048 as a 16-bit PNG/.test(reply), `no save dialog: the PNG downloaded ${Date.now() - began} ms after the press, ${size} bytes as ${download.suggestedFilename()}, "${reply}"`);
  await plain.close();
}

/** The largest difference of any channel between two screenshots of the same size, decoded here (8-bit PNGs). */
function pixelsDiffer(a, b) {
  const [x, y] = [decodePng(a), decodePng(b)];
  if (x.width !== y.width || x.height !== y.height) return 255;
  let most = 0;
  for (let i = 0; i < x.pixels.length; i++) most = Math.max(most, Math.abs(x.pixels[i] - y.pixels[i]));
  return most;
}

/** An 8-bit, non-interlaced PNG's samples, as the browser's screenshots are. */
function decodePng(bytes) {
  const { inflateSync } = process.getBuiltinModule('node:zlib');
  let at = 8;
  let width = 0;
  let height = 0;
  let channels = 0;
  const data = [];
  while (at < bytes.length) {
    const length = bytes.readUInt32BE(at);
    const type = bytes.toString('latin1', at + 4, at + 8);
    const body = bytes.subarray(at + 8, at + 8 + length);
    if (type === 'IHDR') {
      width = body.readUInt32BE(0);
      height = body.readUInt32BE(4);
      channels = { 2: 3, 6: 4, 0: 1, 4: 2 }[body[9]];
    } else if (type === 'IDAT') data.push(body);
    at += 12 + length;
  }
  const raw = inflateSync(Buffer.concat(data));
  const line = width * channels;
  const pixels = new Uint8Array(line * height);
  for (let row = 0; row < height; row++) {
    const filter = raw[row * (line + 1)];
    for (let i = 0; i < line; i++) {
      const value = raw[row * (line + 1) + 1 + i];
      const left = i >= channels ? pixels[row * line + i - channels] : 0;
      const up = row > 0 ? pixels[(row - 1) * line + i] : 0;
      const corner = row > 0 && i >= channels ? pixels[(row - 1) * line + i - channels] : 0;
      const p = left + up - corner;
      const paeth = Math.abs(p - left) <= Math.abs(p - up) && Math.abs(p - left) <= Math.abs(p - corner) ? left : Math.abs(p - up) <= Math.abs(p - corner) ? up : corner;
      pixels[row * line + i] = (value + [0, left, up, (left + up) >> 1, paeth][filter]) & 255;
    }
  }
  return { width, height, pixels };
}

/** The cost table: each file in `dir` opened by File > Open in a page of its own, with the time from the choice, the
 *  read's own, the reading worker's memory and the renderer's high mark; the largest exported each way; the many-strip
 *  TIFF refused; and a worker started with the module compiled once against compiling it again. */
async function cost(dir) {
  const rows = [];
  figures.cost = rows;
  const row = (one) => {
    rows.push(one);
    said(one.ok, `${one.what}: ${one.said ? `"${one.said}", ` : ''}${Math.round(one.ms)} ms${one.readMs != null ? ` (the read ${Math.round(one.readMs)} ms)` : ''}; the worker's memory ${one.memory != null ? `${(one.memory / MIB).toFixed(0)} MiB` : 'not said'}; the renderer's high mark ${one.renderer ? `${(one.renderer / MIB).toFixed(0)} MiB` : 'not read'}`);
  };
  const fresh = async () => {
    const was = new Set(renderers().keys());
    const one = await page('side=256');
    const mine = [...renderers().keys()].filter((pid) => !was.has(pid));
    one.high = () => Math.max(0, ...mine.map((pid) => renderers().get(pid) ?? 0));
    return one;
  };
  // A worker started with the module the page compiled, against one compiling it again from its address.
  {
    const one = await fresh();
    const starts = await one.evaluate(async () => {
      const wasm = new URL('./pkg/rocketfactory_wasm_bg.wasm', location.href).href;
      const time = async (given) => {
        const at = performance.now();
        const worker = new Worker(new URL('./worker.js', location.href).href, { type: 'module' });
        await new Promise((ready) => {
          worker.onmessage = (event) => event.data.kind === 'ready' && ready();
          worker.postMessage({ kind: 'open', wasm: given, kept: 256, faults: false });
        });
        worker.terminate();
        return performance.now() - at;
      };
      const out = { handed: [], compiled: [] };
      for (let i = 0; i < 3; i++) {
        out.handed.push(await time(window.rocketfactory.engine.module));
        out.compiled.push(await time(wasm));
      }
      return out;
    });
    figures.workerStart = starts;
    said(true, `a worker ready with the module handed over: ${starts.handed.map((ms) => Math.round(ms)).join(', ')} ms; compiling it again: ${starts.compiled.map((ms) => Math.round(ms)).join(', ')} ms`);
    await one.close();
  }
  const files = readdirSync(dir).filter((name) => /\.(png|tif|psd)$/.test(name)).sort();
  for (const name of files) {
    const one = await fresh();
    const outcome = await picked(one, join(dir, name));
    row({ what: `open ${name} (${(readFileSync(join(dir, name)).length / MIB).toFixed(1)} MiB)`, ok: outcome.kind === 'opened' && outcome.ms <= 20_000 && workersOf(one) === 1, said: outcome.said, ms: outcome.ms, readMs: outcome.readMs, memory: outcome.memory, renderer: one.high() });
    await one.close();
  }
  {
    const one = await fresh();
    const outcome = await picked(one, manyStrips(8192, 12287));
    row({ what: 'open many-strips (8192 × 12287 RGBA16 declared, 12,287 junk strips), refused', ok: outcome.kind === 'refused' && outcome.memory >= 805_240_832 && workersOf(one) === 1 && (await engineOf(one)).readers === 0, said: outcome.said, ms: outcome.ms, readMs: outcome.readMs, memory: outcome.memory, renderer: one.high() });
    await one.close();
  }
  // The largest exports: the 8192 × 8192 16-bit PNG opened, then written each way.
  const largest = files.find((name) => /8k-16\.png$/.test(name)) ?? files[0];
  if (!largest) return;
  const one = await fresh();
  await picked(one, join(dir, largest));
  await one.evaluate(() => window.moonglassDemo.app.openView('export'));
  await one.waitForSelector('[data-export]');
  for (const [settings, what] of [
    [[['Format', 'tiff'], ['Bits a sample', '16'], ['Compression', 'raw']], 'TIFF 16-bit raw'],
    [[['Format', 'tiff'], ['Bits a sample', '16'], ['Compression', 'deflate']], 'TIFF 16-bit deflated'],
    [[['Format', 'tiff'], ['Bits a sample', '8'], ['Compression', 'raw']], 'TIFF 8-bit raw'],
    [[['Format', 'tiff'], ['Bits a sample', '8'], ['Compression', 'deflate']], 'TIFF 8-bit deflated'],
    [[['Format', 'png'], ['Bits a sample', '16']], 'PNG 16-bit'],
    [[['Format', 'png'], ['Bits a sample', '8']], 'PNG 8-bit'],
  ]) {
    for (const [label, value] of settings) await one.selectOption(`.rf-export [aria-label="${label}"]`, value);
    await one.waitForFunction(() => {
      const panel = document.querySelector('.rf-export');
      return panel.dataset.planned === panel.dataset.asked;
    }, null, { timeout: 60_000, polling: 50 });
    const estimate = await one.evaluate(() => document.querySelector('[data-warning]')?.textContent ?? '');
    await one.evaluate(() => (window.rfSaved = []));
    const presses = await one.evaluate(() => Number(document.querySelector('.rf-export').dataset.settled));
    const began = Date.now();
    await one.click('[data-export]');
    await one.waitForFunction((was) => Number(document.querySelector('.rf-export').dataset.settled) > was, presses, { timeout: 600_000, polling: 100 });
    const shown = await one.evaluate(() => ({ said: document.querySelector('[data-exported]').textContent, size: window.rfSaved.at(-1)?.blob.size ?? 0, memory: window.rocketfactory.engine.memory }));
    await one.evaluate(() => (window.rfSaved = []));
    row({ what: `export ${basename(largest)} as ${what} (${(shown.size / MIB).toFixed(1)} MiB; the panel said ${/about (\d+) s/.exec(estimate)?.[1] ?? '?'} s)`, ok: /^Exported 8192 × 8192/.test(shown.said), said: shown.said, ms: Date.now() - began, readMs: null, memory: shown.memory, renderer: one.high() });
  }
  await one.close();
}
