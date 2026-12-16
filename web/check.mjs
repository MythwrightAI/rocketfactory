// The editor's end-to-end check and its frame times (host M1), in a headless Chromium: the page opens the 8k test
// picture in the engine's worker, is panned and zoomed a frame at a time, has a stroke of each brush drawn by a pen's
// events and its latency measured, has a layer added and undone, a pen stroke with pressure and tilt and each selection
// tool used by its key and the pointer, has layers blended and adjusted by its panels (`check-layers.mjs`), and lists
// every handle and tool in the palette and the `?` sheet. Each step a
// line, the figures at the end.
//
//   node web/check.mjs [--webgpu] [--gpu webgl2|canvas2d] [--size WxH] [--json FILE]   after web/build
//
// `--gpu` forces the canvas's rung, as `?gpu=` does in any browser. `--size` is the page's size in CSS pixels at a
// pixel ratio of 1 (1440 × 900 unless given): at 3840 × 2160 the opening view of the 8k picture is more tiles than
// are kept, and is made a level coarser. Frame times are held to a frame at the default size alone, where the
// software rungs keep up; at others they are said. A frame is late when it comes more than 2 ms after its 16.7 ms.
//
// The browser is moon glass's check's (`src/check/browser.mjs`): the newest headless shell, its software rungs
// (SwiftShader's WebGL2, and its WebGPU with --webgpu). Frame times are the page's own: the gap between one
// animation frame and the next while the view moves, the animation frames the canvas drew in and held (the GPU behind),
// and the frames the worker handed over. Beside each pan is what other work took of this run's processors meanwhile.

import { createServer } from 'node:http';
import { readFileSync, readdirSync } from 'node:fs';
import { readFile, writeFile } from 'node:fs/promises';
import { execFileSync } from 'node:child_process';
import { dirname, extname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..');
const main = resolve(execFileSync('git', ['-C', root, 'rev-parse', '--path-format=absolute', '--git-common-dir'], { encoding: 'utf8' }).trim(), '..');
const moonglass = process.env.ROCKETFACTORY_MOONGLASS ?? resolve(main, '../moonglass');
const { launch, reporter, unreachable } = await import(pathToFileURL(join(moonglass, 'src/check/browser.mjs')).href);
const { layersSteps } = await import(pathToFileURL(join(here, 'check-layers.mjs')).href);
const args = process.argv.slice(2);
const webgpu = args.includes('--webgpu');
const jsonAt = args.indexOf('--json');
const gpuAt = args.indexOf('--gpu');
const forced = gpuAt >= 0 ? `?gpu=${args[gpuAt + 1]}` : '';
const sizeAt = args.indexOf('--size');
const [pageWidth, pageHeight] = sizeAt >= 0 ? args[sizeAt + 1].split('x').map(Number) : [1440, 900];
const atDefault = sizeAt < 0;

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

// What other work takes of the processors this run may use (Linux alone says): a software rung draws on them, and falls
// behind when they are shared (host M1's decision). It is said beside each pan, and excuses nothing.
const others = await (async () => {
  const read = (path) => readFileSync(path, 'utf8');
  const mine = [];
  try {
    for (const part of /^Cpus_allowed_list:\s*(\S+)/m.exec(read('/proc/self/status'))[1].split(',')) {
      const [from, to = from] = part.split('-').map(Number);
      for (let one = from; one <= to; one++) mine.push(one);
    }
  } catch {
    return { said: () => '', stop() {} };
  }
  // Processor time in hundredths of a second: of those processors, and of this process with all it started.
  const sample = () => {
    const lines = read('/proc/stat').split('\n').slice(1);
    const busy = mine.reduce((sum, one) => {
      const [user, nice, system, , , irq, soft] = lines[one].split(' ').slice(1).map(Number);
      return sum + user + nice + system + irq + soft;
    }, 0);
    const all = new Map();
    for (const entry of readdirSync('/proc')) {
      if (!/^\d+$/.test(entry)) continue;
      try {
        const stat = read(`/proc/${entry}/stat`);
        const rest = stat.slice(stat.lastIndexOf(')') + 2).split(' ');
        all.set(Number(entry), { parent: Number(rest[1]), took: Number(rest[11]) + Number(rest[12]) });
      } catch {} // It ended as it was read.
    }
    const own = new Map();
    for (const [pid, one] of all) {
      let up = pid;
      for (let deep = 0; up && up !== process.pid && deep < 16; deep++) up = all.get(up)?.parent;
      if (up === process.pid) own.set(pid, one.took);
    }
    return { at: Date.now(), busy, own };
  };
  const samples = [sample()];
  const timer = setInterval(() => samples.push(sample()), 100);
  return {
    stop: () => clearInterval(timer),
    said({ began, ended }) {
      const within = samples.filter((one) => one.at >= began && one.at <= ended);
      if (within.length < 2) return '';
      const [first, last] = [within[0], within.at(-1)];
      let own = 0;
      for (const [pid, took] of last.own) own += took - (first.own.get(pid) ?? 0);
      const took = Math.max(0, last.busy - first.busy - own) / ((last.at - first.at) / 10);
      return `; other work took ${took.toFixed(1)} of its ${mine.length} processors`;
    },
  };
})();

const browser = await launch({ webgpu });
const { said, end } = reporter();
const figures = { webgpu, forced, size: `${pageWidth} × ${pageHeight}` };
try {
  const page = await browser.newPage({ viewport: { width: pageWidth, height: pageHeight }, deviceScaleFactor: 1 });
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  page.on('crash', () => console.log('the page crashed'));
  page.on('console', (message) => message.type() === 'error' && errors.push(message.text()));
  let t = Date.now();
  await page.goto(`${address}/${forced}`);
  await page.waitForFunction(() => window.rocketfactoryOpened, null, { timeout: 120_000 });
  figures.openMs = Date.now() - t;
  const opened = await page.evaluate(() => window.rocketfactoryOpened);
  said(opened.ok && /8192 × 8192/.test(opened.said), `the 8k test picture opens in the worker (${opened.said}, ${figures.openMs} ms with the page)`);
  figures.rung = await page.evaluate(() => document.querySelector('[data-rung]')?.textContent ?? '');
  said(figures.rung && !/No graphics/.test(figures.rung), `the canvas got a rung of its own ladder: ${figures.rung}`);
  // The opening view, Fit, is made whole whatever the page's size: never refused for its tile count.
  t = Date.now();
  await page.waitForFunction(() => window.rocketfactoryView.settled(), null, { timeout: 120_000, polling: 50 });
  figures.wholeMs = Date.now() - t;
  const opening = await page.evaluate(() => ({ last: window.rocketfactory.shownFrames.at(-1), refused: document.querySelector('[data-refused]')?.textContent ?? '' }));
  figures.openingCoarser = opening.last.coarser;
  said(!opening.refused && opening.last.blank === 0, `the opening view is drawn whole${opening.last.coarser ? `, ${opening.last.coarser} level coarser than its own, its own tiles being more than are kept` : ''}${opening.refused ? `; refused: ${opening.refused}` : ''}`);

  // The path, measured by the page itself (src/measure.ts), as `?measure` measures it in any browser.
  const measured = await page.evaluate(() => window.rocketfactory.measure());
  Object.assign(figures, measured);
  said(true, `the whole picture is ${figures.openingCoarser ? 'made as far as the tiles kept allow' : 'sharp'} ${figures.wholeMs} ms after it opened`);
  for (const name of ['pan at 100%', 'zoom out', 'zoom in']) {
    const one = measured[name];
    said(!atDefault || one.p95 <= 1000 / 60 + 2, `${name}: ${one.frames} animation frames, p50 ${one.p50.toFixed(1)} ms, p95 ${one.p95.toFixed(1)} ms, worst ${one.worst.toFixed(1)} ms, ${one.over} late (over 18.7 ms); drawn in ${one.drawn}, held in ${one.held}; ${one.handed} frames from the worker, ${one.sharp} sharp, ${one.made} tiles made${others.said(one)}`);
    // A floor, not a rate: a pan that skips up to half its draws, the GPU being behind, still passes. What makes
    // software WebGPU skip them is not known yet (host M1's decision).
    said(!atDefault || one.drawn >= one.frames / 2, `${name}: the canvas drew in ${one.drawn} of ${one.frames} animation frames, at least half`);
  }
  said(true, `sharp again ${Math.round(measured['sharp: after the zoom, ms'])} ms after the zoom ended`);
  for (const name of ["selection: the view's ellipse", "selection: the whole picture's ellipse", 'selection: feather 20 px of it']) {
    const one = measured[name];
    said(one.shownMs < 10_000, `${name}: on the page ${one.shownMs.toFixed(0)} ms after its command (the selection made and its picture found), handed over in ${one.pictureMs.toFixed(1)} ms; ${one.cells} cells of ${one.step} px, ${one.runs} runs of ants${one.dense ? ', too dense to draw' : ''}`);
  }
  // The overlays' pans are read beside the same pan with nothing selected, before and after. Where those are on time
  // the overlays' must be too; where the rung is late with nothing selected (SwiftShader's WebGPU, sharing the
  // processor), the overlays' are said, not held, since what they would cost cannot be told from what the rung does.
  const plain = [measured['pan with nothing selected'], measured['pan with nothing selected, after']];
  const plainOnTime = plain.every((one) => one.p95 <= 1000 / 60 + 2);
  for (const name of ['pan with nothing selected', 'pan with ants', 'pan with the tint', 'pan with nothing selected, after']) {
    const one = measured[name];
    const held = name.includes('nothing') || !atDefault || !plainOnTime || one.p95 <= 1000 / 60 + 2;
    const note = !name.includes('nothing') && !plainOnTime ? ' (not held: the same pan is late with nothing selected)' : '';
    said(held, `${name}: ${one.frames} animation frames, p50 ${one.p50.toFixed(1)} ms, p95 ${one.p95.toFixed(1)} ms, worst ${one.worst.toFixed(1)} ms, ${one.over} late (over 18.7 ms); drawn in ${one.drawn}, held in ${one.held}${note}`);
  }
  for (const tool of ['brush', 'eraser', 'smudge', 'at Fit: brush']) {
    const one = measured[`stroke: ${tool}`] ?? measured[`stroke ${tool}`];
    said(one.shown > one.events / 2 && one.p95 <= 3 * (1000 / 60), `${tool.startsWith('at') ? `stroke ${tool}` : `stroke: ${tool}`}: ${one.events} pen events, ${one.shown} frames showing them, ${one.held} held, latency p50 ${one.p50.toFixed(1)} ms, p95 ${one.p95.toFixed(1)} ms, worst ${one.worst.toFixed(1)} ms; laid and made again p50 ${one.laidP50.toFixed(1)} ms, p95 ${one.laidP95.toFixed(1)} ms; frames p95 ${one.frameP95.toFixed(1)} ms, ${one.over} late (over 18.7 ms)`);
  }
  // A picture kept for a person to look at; no step reads it. One that does not come is a failure said, and the steps
  // after it go on, so that a rung where the browser is slow to give one is still seen to its end.
  const picture = async (name) => {
    try {
      await page.screenshot({ path: join(here, 'dist', `${name}${webgpu ? '-webgpu' : ''}.png`), timeout: 30_000 });
    } catch (error) {
      said(false, `the picture ${name}.png: ${error.message.split('\n')[0]}`);
    }
  };
  const sharpAfter = async () => page.waitForFunction(() => window.rocketfactoryView.settled(), null, { timeout: 120_000, polling: 50 });

  // A layer added and undone, by their keys, in the Layers and History panels.
  const rows = () => page.evaluate(() => document.querySelectorAll('[aria-label="Layers"] [data-layer]').length);
  await page.evaluate(() => document.querySelector('.ic-host').focus());
  await page.keyboard.press('Alt+Shift+N');
  await page.waitForFunction(() => document.querySelectorAll('[aria-label="Layers"] [data-layer]').length === 2, null, { timeout: 10_000 });
  const history = await page.evaluate(() => document.querySelector('[aria-label="History"] [data-step="done"]')?.textContent);
  said((await rows()) === 2 && history === 'New layer', `Alt+Shift+N adds a layer (Ctrl+Shift+N is a browser's own): two in Layers, "New layer" in History`);
  await page.click('[aria-label="Layers"] [data-layer="1"]');
  await page.waitForFunction(() => window.rocketfactory.engine.state.active === 1, null, { timeout: 10_000 });
  const current = await page.evaluate(() => document.querySelector('[aria-label="Layers"] [aria-current="true"] .il-name')?.textContent);
  await page.click('[aria-label="Layers"] [data-layer="2"]');
  await page.waitForFunction(() => window.rocketfactory.engine.state.active === 2, null, { timeout: 10_000 });
  said(current === 'Test picture', 'a click on a layer chooses the one strokes paint, and Layers marks it');
  await page.keyboard.press('Control+Z');
  await page.waitForFunction(() => document.querySelectorAll('[aria-label="Layers"] [data-layer]').length === 1, null, { timeout: 10_000 });
  const undone = await page.evaluate(() => document.querySelector('[aria-label="History"] [data-step="undone"]')?.textContent);
  said((await rows()) === 1 && undone === 'New layer', 'Ctrl+Z undoes it: one layer, the step undone in History');
  await sharpAfter();
  await picture('check');

  // The graphics device lost with the view still (WebGL2, which a page can lose and get back): the canvas shows the same
  // picture again. The new device draws the last frame at once and asks the worker for the view again, and this does
  // not tell which of the two was seen.
  if (/WebGL2/.test(figures.rung)) {
    const canvasBox = await page.evaluate(() => {
      const box = document.querySelector('.ic-host canvas').getBoundingClientRect();
      return { x: box.left, y: box.top, width: box.width, height: box.height };
    });
    // The canvas alone, nothing over it (a sentence said, the marks).
    await page.addStyleTag({ content: 'body * { visibility: hidden !important } .ic-host canvas { visibility: visible !important }' });
    const before = await page.screenshot({ clip: canvasBox });
    const restored = await page.evaluate(async () => {
      const canvas = document.querySelector('.ic-host canvas');
      const lose = canvas.getContext('webgl2')?.getExtension('WEBGL_lose_context');
      if (!lose) return false;
      // A browser gives a lost context back only to a page that says it wants it back.
      canvas.addEventListener('webglcontextlost', (event) => event.preventDefault(), { once: true });
      const wait = (ms) => new Promise((done) => setTimeout(done, ms));
      lose.loseContext();
      await wait(500);
      lose.restoreContext();
      await wait(2000);
      return true;
    });
    const after = await page.screenshot({ clip: canvasBox });
    await page.evaluate(() => document.head.lastElementChild.remove());
    said(restored && before.equals(after), 'the WebGL2 context lost and given back, the view still: the canvas shows the same picture');
  }
  // The canvas closed while tiles are being made, then opened again: frames come again, sharp.
  const viewBefore = await page.evaluate(() => {
    const view = window.rocketfactoryView.get();
    window.rocketfactoryView.set({ x: view.x + 2000, y: view.y + 1500, scale: view.scale });
    window.moonglassDemo.app.closeTab('canvas');
    return view;
  });
  await page.waitForFunction(() => !document.querySelector('.ic-host'), null, { timeout: 10_000 });
  const handed = await page.evaluate(() => window.rocketfactory.shownFrames.length);
  await page.evaluate(() => window.moonglassDemo.app.openView('canvas'));
  await page.waitForFunction((n) => window.rocketfactory.shownFrames.length > n && window.rocketfactoryView.settled(), handed, { timeout: 60_000, polling: 100 });
  said(true, 'the canvas closed while tiles were made and opened again: its frames come again, sharp');
  // The panels as they began, the canvas where it was, for what follows.
  await page.evaluate(() => window.moonglassTemplate.reset());
  await page.waitForFunction(() => document.querySelector('.ic-host')?.getBoundingClientRect().width > 600, null, { timeout: 10_000 });
  await page.evaluate((view) => window.rocketfactoryView.set(view), viewBefore);
  await page.waitForFunction(() => window.rocketfactoryView.settled(), null, { timeout: 60_000, polling: 100 });

  // Every handle in the palette and the ? sheet.
  const titles = await page.evaluate(() => window.rocketfactory.engine.handles.map((one) => one.title));
  await page.keyboard.press('Control+K');
  await page.waitForTimeout(300);
  const palette = await page.evaluate(() => document.body.innerText);
  await page.keyboard.press('Escape');
  said(titles.every((title) => palette.includes(title)), `every handle is in the palette: ${titles.join(', ')}`);
  await page.evaluate(() => document.querySelector('.ic-host').focus());
  await page.keyboard.press('Shift+?');
  await page.waitForTimeout(300);
  const sheet = await page.evaluate(() => document.body.innerText);
  await page.keyboard.press('Escape');
  said(titles.every((title) => sheet.includes(title)), 'every handle is in the ? sheet with its keys');

  // The tools, each by its key, on the pointer. A pen's stroke, as the browser gives it (trusted, with its pressure
  // and tilt), is one step in History.
  const state = () => page.evaluate(() => window.rocketfactory.engine.state);
  const tool = () => page.evaluate(() => window.moonglassDemo.app.tool);
  const steps = (n) => page.waitForFunction((n) => window.rocketfactory.engine.state.undo.length === n, n, { timeout: 30_000 });
  const host = await page.evaluate(() => {
    const box = document.querySelector('.ic-host').getBoundingClientRect();
    return { x: box.left + box.width / 2, y: box.top + box.height / 2 };
  });
  await page.evaluate(() => document.querySelector('.ic-host').focus());
  const keyed = [];
  for (const [key, id] of [['m', 'marquee'], ['l', 'lasso'], ['w', 'wand'], ['h', 'hand'], ['r', 'smudge'], ['e', 'eraser'], ['b', 'brush']]) {
    await page.keyboard.press(key);
    keyed.push((await tool()) === id);
  }
  said(keyed.every(Boolean), 'M, L, W, H, R, E and B choose the marquee, lasso, wand, hand, smudge, eraser and brush');
  const cdp = await page.context().newCDPSession(page);
  const pen = (type, x, y, force) => cdp.send('Input.dispatchMouseEvent', { type, x, y, button: 'left', buttons: type === 'mouseReleased' ? 0 : 1, clickCount: 1, pointerType: 'pen', force, tiltX: 25, tiltY: -10 });
  const before = (await state()).undo.length;
  await pen('mousePressed', host.x - 200, host.y, 0.3);
  for (let i = 1; i <= 40; i++) await pen('mouseMoved', host.x - 200 + i * 10, host.y + 30 * Math.sin(i / 6), 0.3 + 0.6 * (i / 40));
  await pen('mouseReleased', host.x + 200, host.y, 0);
  await steps(before + 1);
  const sent = await page.evaluate(() => window.rocketfactory.engine.state.undo.at(-1));
  said(sent === 'Brush', `a pen's stroke (its pressure and tilt from the browser's pointer events) is one step in History: "${sent}"`);
  await sharpAfter();
  await picture('stroke');
  await page.keyboard.press('Control+Z');
  await steps(before);
  // The marquee: a box dragged, drawn as moon glass's marks while dragged and the selection's bounds after.
  await page.keyboard.press('m');
  await page.mouse.move(host.x - 150, host.y - 100);
  await page.mouse.down();
  await page.mouse.move(host.x, host.y, { steps: 5 });
  const hovering = await page.evaluate(() => !!document.querySelector('.rf-marks .mg-marks-hover'));
  await page.mouse.move(host.x + 150, host.y + 100, { steps: 5 });
  await page.mouse.up();
  await steps(before + 1);
  const marked = await page.waitForFunction(() => document.querySelector('.rf-marks [data-marked="selection"]')?.textContent, null, { timeout: 10_000 }).then((one) => one.jsonValue());
  said(hovering && /Selection 300 × 200/.test(marked) && (await state()).selection !== null, `the marquee's box is a mark while dragged, and the selection's bounds after: ${marked}`);
  await sharpAfter();
  await picture('selection');
  // The lasso with Shift adds; the wand with Alt takes away.
  await page.keyboard.press('l');
  await page.keyboard.down('Shift');
  await page.mouse.move(host.x + 100, host.y);
  await page.mouse.down();
  for (const [dx, dy] of [[200, 20], [260, 160], [150, 220], [90, 120]]) await page.mouse.move(host.x + dx, host.y + dy, { steps: 4 });
  const path = await page.evaluate(() => !!document.querySelector('.rf-marks .rf-lasso polyline'));
  await page.mouse.up();
  await page.keyboard.up('Shift');
  await steps(before + 2);
  await page.keyboard.press('w');
  await page.keyboard.down('Alt');
  await page.mouse.click(host.x - 100, host.y - 50);
  await page.keyboard.up('Alt');
  await steps(before + 3);
  // Feather, invert and none by their keys.
  await page.keyboard.press('Shift+F6');
  await steps(before + 4);
  await page.keyboard.press('Control+Shift+I');
  await steps(before + 5);
  await page.keyboard.press('Control+D');
  await steps(before + 6);
  const done = await page.evaluate(() => [...document.querySelectorAll('[aria-label="History"] [data-step="done"]')].map((one) => one.textContent));
  const want = ['Marquee', 'Lasso', 'Magic wand', 'Feather', 'Invert selection', 'Select none'];
  said(path && want.every((one, i) => done[i] === one), `the lasso's path is a mark while dragged; History: ${done.join(', ')}`);
  said((await state()).selection === null && !(await page.evaluate(() => document.querySelector('.rf-marks [data-marked="selection"]'))), 'Ctrl+D lets the selection go, and its mark with it');
  for (let i = 0; i < 6; i++) await page.keyboard.press('Control+Z');
  await steps(before);

  // A selection's bounds are what of the picture it selects: the left half inverted is the right half; the whole
  // picture inverted, or a box wholly off it, selects nothing of it, said, and a stroke is refused; a click of the
  // marquee lets it go all the same.
  const run = (line) => page.evaluate((line) => window.rocketfactory.engine.command(line), line);
  const side = (await state()).width;
  await run(`raster.select.marquee x0=0 y0=0 x1=${side / 2} y1=${side}`);
  await run('raster.select.invert');
  const right = (await state()).selection;
  await run(`raster.select.marquee x0=0 y0=0 x1=${side} y1=${side}`);
  await run('raster.select.invert');
  const inverted = await state();
  const refusedStroke = await page.evaluate(() => window.rocketfactory.engine.strokeBegin('paint.brush').done);
  await run(`raster.select.marquee x0=${-3000} y0=${-3000} x1=${-1000} y1=${-1000}`);
  const off = await state();
  const said49 = await page.evaluate(() => document.querySelector('[data-selected-nothing]')?.textContent ?? '');
  await page.keyboard.press('m');
  await page.mouse.click(host.x, host.y);
  await page.waitForFunction(() => !window.rocketfactory.engine.state.selected, null, { timeout: 10_000 });
  said(
    JSON.stringify(right) === JSON.stringify([side / 2, 0, side, side]) && inverted.selected && inverted.selection === null && !refusedStroke.ok && /Nothing in the picture/.test(refusedStroke.said) && off.selected && off.selection === null && /Ctrl\+D/.test(said49),
    `bounds: the left half inverted is ${JSON.stringify(right)}; the whole inverted and a box off the picture select nothing of it, said ("${said49}"), a stroke refused ("${refusedStroke.said}"), and a click of the marquee lets it go`,
  );
  for (let i = 0; i < 6; i++) await page.keyboard.press('Control+Z');
  await steps(before);
  // Two pointers: a pen's stroke, a finger put down, moved and lifted in the middle of it: the stroke is the pen's
  // alone, and ends when the pen lifts.
  await page.keyboard.press('b');
  const two = await page.evaluate(async () => {
    const host = document.querySelector('.ic-host');
    const box = host.getBoundingClientRect();
    const frame = () => new Promise(requestAnimationFrame);
    const event = (type, id, kind, x, y) => new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: id, pointerType: kind, isPrimary: id === 7, button: type === 'pointermove' ? -1 : 0, buttons: type === 'pointerup' ? 0 : 1, clientX: box.left + x, clientY: box.top + y, pressure: 0.6 });
    host.dispatchEvent(event('pointerdown', 7, 'pen', 100, 200));
    for (let i = 1; i <= 10; i++) { await frame(); host.dispatchEvent(event('pointermove', 7, 'pen', 100 + i * 10, 200)); }
    host.dispatchEvent(event('pointerdown', 8, 'touch', 300, 300));
    for (let i = 1; i <= 5; i++) { await frame(); host.dispatchEvent(event('pointermove', 8, 'touch', 300 + i * 10, 300)); }
    host.dispatchEvent(event('pointerup', 8, 'touch', 350, 300));
    const stroking = window.rocketfactory.engine.state.stroking;
    for (let i = 11; i <= 20; i++) { await frame(); host.dispatchEvent(event('pointermove', 7, 'pen', 100 + i * 10, 200)); }
    host.dispatchEvent(event('pointerup', 7, 'pen', 300, 200));
    const started = performance.now();
    while (window.rocketfactory.engine.state.undo.length === 0 || window.rocketfactory.engine.state.stroking) {
      if (performance.now() - started > 10_000) break;
      await frame();
    }
    return { stroking, said: window.rocketfactory.engine.lastSaid, undo: window.rocketfactory.engine.state.undo };
  });
  said(two.stroking && /of 21 samples/.test(two.said) && two.undo.length === before + 1, `a second pointer neither adds to a pen's stroke nor ends it: "${two.said}"`);
  await page.keyboard.press('Control+Z');
  await steps(before);

  // The canvas closed with the pen down, then opened again: the stroke ends where it was, one step, and the next is a
  // step of its own with its own samples alone.
  const dab = (type, x, y, more = {}) => page.evaluate(([type, x, y, more]) => {
    const host = document.querySelector('.ic-host');
    const box = host.getBoundingClientRect();
    host.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 7, pointerType: 'pen', isPrimary: true, button: type === 'pointermove' ? -1 : 0, buttons: type === 'pointerup' ? 0 : 1, clientX: box.left + x, clientY: box.top + y, pressure: 0.6, ...more }));
  }, [type, x, y, more]);
  const said1 = () => page.evaluate(() => window.rocketfactory.engine.lastSaid);
  await dab('pointerdown', 100, 260);
  for (let i = 1; i <= 8; i++) await dab('pointermove', 100 + i * 10, 260);
  await page.waitForFunction(() => window.rocketfactory.engine.state.stroking, null, { timeout: 10_000 });
  const viewHeld = await page.evaluate(() => window.rocketfactoryView.get());
  await page.evaluate(() => window.moonglassDemo.app.closeTab('canvas'));
  await page.waitForFunction(() => !document.querySelector('.ic-host'), null, { timeout: 10_000 });
  await steps(before + 1);
  const leftOff = { said: await said1(), stroking: (await state()).stroking };
  await page.evaluate(() => window.moonglassDemo.app.openView('canvas'));
  await page.waitForFunction(() => document.querySelector('.ic-host')?.getBoundingClientRect().width > 100 && window.rocketfactoryView.settled(), null, { timeout: 60_000, polling: 100 });
  await dab('pointerup', 180, 260);
  await dab('pointerdown', 100, 300);
  for (let i = 1; i <= 4; i++) await dab('pointermove', 100 + i * 10, 300);
  await dab('pointerup', 140, 300);
  await steps(before + 2);
  const nextOne = { said: await said1(), undo: (await state()).undo.slice(before) };
  said(!leftOff.stroking && /of 9 samples/.test(leftOff.said) && /of 5 samples/.test(nextOne.said) && nextOne.undo.join() === 'Brush,Brush', `the canvas closed with the pen down and opened again: "${leftOff.said}" is one step, and the next stroke one of its own, "${nextOne.said}"`);
  // The panels as they began and the view where it was, for what follows: the canvas opened again fits the picture to
  // the place it opened in, and card 50's marquee and transform are dragged at 100%.
  await page.evaluate(() => window.moonglassTemplate.reset());
  await page.waitForFunction(() => document.querySelector('.ic-host')?.getBoundingClientRect().width > 600, null, { timeout: 10_000 });
  await page.evaluate((view) => window.rocketfactoryView.set(view), viewHeld);
  await page.waitForFunction(() => window.rocketfactoryView.settled(), null, { timeout: 60_000, polling: 100 });
  await run('raster.history.undo');
  await run('raster.history.undo');
  await steps(before);
  // A click of the brush, let go at once, while nothing of the picture is selected: the refusal is the one thing said,
  // and no step is added.
  await run(`raster.select.marquee x0=${-3000} y0=${-3000} x1=${-1000} y1=${-1000}`);
  // First nothing is being said: a sentence of a step before (an undo's) stays at the foot for 2.6 s, and would be
  // counted as the click's.
  await page.waitForFunction(() => !document.querySelector('.tpl-said')?.textContent?.trim(), null, { timeout: 10_000 });
  await page.evaluate(() => {
    window.rfSaid = [];
    const words = () => document.querySelector('.tpl-said')?.textContent?.trim();
    new MutationObserver(() => words() && window.rfSaid.at(-1) !== words() && window.rfSaid.push(words())).observe(document.body, { subtree: true, childList: true, characterData: true });
  });
  await page.evaluate(() => window.moonglassDemo.app.useTool('brush'));
  await page.evaluate(() => {
    const host = document.querySelector('.ic-host');
    const box = host.getBoundingClientRect();
    for (const type of ['pointerdown', 'pointerup']) host.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 7, pointerType: 'pen', isPrimary: true, button: 0, buttons: type === 'pointerup' ? 0 : 1, clientX: box.left + 200, clientY: box.top + 200, pressure: 0.6 }));
  });
  await page.waitForFunction(() => window.rfSaid.length > 0, null, { timeout: 10_000 });
  await page.waitForTimeout(700);
  const heard = { all: await page.evaluate(() => window.rfSaid), foot: await page.evaluate(() => document.querySelector('[data-refused]')?.textContent ?? ''), ...(await state()) };
  said(heard.all.length === 1 && /^Nothing in the picture is selected/.test(heard.all[0]) && heard.foot === '' && !heard.stroking && heard.undo.length === before + 1, `a click of the brush with nothing of the picture selected says one thing, and adds no step: ${heard.all.map((one) => `"${one}"`).join(', ')}`);
  await run('raster.history.undo');
  await steps(before);
  // A pen's samples that came together are timed from the oldest's own time, not from the event that brought them.
  const together = await page.evaluate(async () => {
    const host = document.querySelector('.ic-host');
    const box = host.getBoundingClientRect();
    const wait = (ms) => new Promise((done) => setTimeout(done, ms));
    const event = (type, x, more = {}) => new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 7, pointerType: 'pen', isPrimary: true, button: type === 'pointermove' ? -1 : 0, buttons: type === 'pointerup' ? 0 : 1, clientX: box.left + x, clientY: box.top + 240, pressure: 0.6, ...more });
    host.dispatchEvent(event('pointerdown', 200));
    await wait(300);
    const was = window.rocketfactory.strokesShown.length;
    const first = event('pointermove', 220);
    await wait(40);
    const second = event('pointermove', 240);
    await wait(40);
    const brought = event('pointermove', 240, { coalescedEvents: [first, second] });
    host.dispatchEvent(brought);
    for (let i = 0; i < 100 && window.rocketfactory.strokesShown.length === was; i++) await wait(20);
    const sampled = window.rocketfactory.strokesShown[was]?.sampled;
    host.dispatchEvent(event('pointerup', 240));
    return { sampled, first: first.timeStamp, brought: brought.timeStamp };
  });
  await steps(before + 1);
  said(together.sampled === together.first && together.brought - together.first > 60, `samples that came together are timed from the oldest, ${(together.brought - together.first).toFixed(0)} ms before the event that brought them: "${await said1()}"`);
  await run('raster.history.undo');
  await steps(before);

  // Card rocketfactory-50: marching ants and the tint by Q, the transform by its box and handles, grow and shrink,
  // the polygonal lasso, and a lasso past what a command holds refused in a sentence.
  const steps50 = () => page.evaluate(() => [...document.querySelectorAll('[aria-label="History"] [data-step="done"]')].map((one) => one.textContent));
  await page.keyboard.press('m');
  await page.mouse.move(host.x - 200, host.y - 120);
  await page.mouse.down();
  await page.mouse.move(host.x + 200, host.y + 120, { steps: 6 });
  await page.mouse.up();
  await steps(before + 1);
  await page.waitForFunction(() => document.querySelector('[data-ants] .rf-ants-over')?.getAttribute('d')?.length > 0, null, { timeout: 10_000 });
  const ants = await page.evaluate(() => document.querySelector('[data-ants] .rf-ants-over').getAttribute('d'));
  said(/^M/.test(ants) && ants.split('M').length - 1 === 4, `the marquee's selection is drawn as marching ants along its four sides: ${ants}`);
  await picture('ants');
  await page.keyboard.press('q');
  await page.waitForFunction(() => document.querySelector('[data-tint]') && !document.querySelector('[data-ants]'), null, { timeout: 10_000 });
  await picture('tint');
  await page.keyboard.press('q');
  await page.waitForFunction(() => !document.querySelector('[data-tint]') && document.querySelector('[data-ants]'), null, { timeout: 10_000 });
  said(true, 'Q shows the selection as a tinted mask, and Q again as marching ants');
  // The transform: Ctrl+T, the bottom right handle dragged out, the box dragged across, Enter.
  await page.keyboard.press('Control+T');
  await page.waitForFunction(() => document.querySelectorAll('[data-marked="transform"] [data-handle]').length === 8, null, { timeout: 10_000 });
  const handle = await page.evaluate(() => {
    const box = document.querySelector('[data-marked="transform"] [data-handle="se"]').getBoundingClientRect();
    return { x: box.left + box.width / 2, y: box.top + box.height / 2 };
  });
  await page.mouse.move(handle.x, handle.y);
  await page.mouse.down();
  await page.mouse.move(handle.x + 100, handle.y + 80, { steps: 5 });
  await page.mouse.up();
  await page.mouse.move(host.x, host.y);
  await page.mouse.down();
  await page.mouse.move(host.x - 60, host.y - 30, { steps: 5 });
  await page.mouse.up();
  const named = await page.evaluate(() => document.querySelector('[data-marked="transform"]')?.textContent ?? '');
  await picture('transform');
  await page.keyboard.press('Enter');
  await steps(before + 2);
  const moved = (await state()).selection;
  said(/Transform 500 × 320/.test(named) && (await steps50()).at(-1) === 'Transform' && Math.abs(moved[2] - moved[0] - 500) <= 2 && Math.abs(moved[3] - moved[1] - 320) <= 2, `Ctrl+T, a handle and the box dragged, then Enter: "${named}", one step in History, the selection ${JSON.stringify(moved)}`);
  await page.keyboard.press('Control+Alt+=');
  await steps(before + 3);
  await page.keyboard.press('Control+Alt+-');
  await steps(before + 4);
  said((await steps50()).slice(-2).join(', ') === 'Grow, Shrink', 'Ctrl+Alt+= grows the selection and Ctrl+Alt+- shrinks it, a step each');
  {
    // The transform's ends and edges (the council on 108d0e0). Each leaves the selection and History as it found them.
    const transformShown = () => page.evaluate(() => !!document.querySelector('[data-marked="transform"]'));
    const tfOpened = () => page.waitForFunction(() => document.querySelectorAll('[data-marked="transform"] [data-handle]').length === 8, null, { timeout: 10_000 });
    const tfClosed = () => page.waitForFunction(() => !document.querySelector('[data-marked="transform"]'), null, { timeout: 10_000 });
    const tfHandle = (side) => page.evaluate((side) => {
      const box = document.querySelector(`[data-marked="transform"] [data-handle="${side}"]`).getBoundingClientRect();
      return { x: box.left + box.width / 2, y: box.top + box.height / 2 };
    }, side);
    // Where a document's point is on the page, at the view as it stands.
    const tfOnPage = (x, y) => page.evaluate(([x, y]) => {
      const view = window.rocketfactoryView.get();
      const box = document.querySelector('.ic-host').getBoundingClientRect();
      return { x: box.left + (x - view.x) * view.scale, y: box.top + (y - view.y) * view.scale };
    }, [x, y]);
    const near = (one, other) => !!one && one.every((v, i) => Math.abs(v - other[i]) <= 2);
    // Nothing set, applied: no step, and what can be redone is kept.
    await page.keyboard.press('Control+Z');
    await steps(before + 3);
    await page.keyboard.press('Control+T');
    await tfOpened();
    await page.keyboard.press('Enter');
    await tfClosed();
    const idle = await state();
    said(idle.undo.length === before + 3 && idle.redo.join() === 'Shrink', `Ctrl+T, then Enter with nothing set: no step, and Shrink can still be redone (History ${idle.undo.length - before} steps, redo: ${idle.redo.join(', ')})`);
    // Its selection changed under it, by Ctrl+Z: the transform ends, and Enter after does nothing.
    await page.keyboard.press('Control+Shift+Z');
    await steps(before + 4);
    const shrunk = (await state()).selection;
    await page.keyboard.press('Control+T');
    await tfOpened();
    const se = await tfHandle('se');
    await page.mouse.move(se.x, se.y);
    await page.mouse.down();
    await page.mouse.move(se.x + 60, se.y + 40, { steps: 4 });
    await page.mouse.up();
    await page.keyboard.press('Control+Z');
    await steps(before + 3);
    await tfClosed();
    await page.keyboard.press('Enter');
    await page.keyboard.press('Control+Shift+Z');
    await steps(before + 4);
    const undone = await state();
    said(undone.redo.length === 0 && (await steps50()).at(-1) === 'Shrink' && near(undone.selection, shrunk), 'Ctrl+Z with a transform set lets the transform go with the step it undoes; Enter after it applies nothing');
    // A drag inside the box ends with its transform: Esc in the middle of it throws nothing, and a transform begun again
    // before the pointer is let go is not moved by the old drag.
    const errorsBefore = errors.length;
    await page.keyboard.press('Control+T');
    await tfOpened();
    const middle = await tfOnPage((shrunk[0] + shrunk[2]) / 2, (shrunk[1] + shrunk[3]) / 2);
    await page.mouse.move(middle.x, middle.y);
    await page.mouse.down();
    await page.mouse.move(middle.x + 20, middle.y + 10, { steps: 3 });
    await page.keyboard.press('Escape');
    await tfClosed();
    await page.mouse.move(middle.x + 50, middle.y + 20, { steps: 3 });
    await page.keyboard.press('Control+T');
    await tfOpened();
    await page.mouse.move(middle.x + 90, middle.y + 40, { steps: 3 });
    await page.mouse.up();
    await page.keyboard.press('Enter');
    await tfClosed();
    const dragged = await state();
    said(errors.length === errorsBefore && dragged.undo.length === before + 4 && near(dragged.selection, shrunk), `a drag stops with the transform it began with: Esc mid-drag throws nothing, and Ctrl+T again under the same pointer is not moved by it (errors ${errors.length - errorsBefore}, History ${dragged.undo.length - before} steps)`);
    // A side dragged past its opposite and on: the opposite stays where it is. Let go, the box flipped, and its west
    // handle as drawn grabbed again and dragged further west: the east edge, never touched, still stays.
    await page.keyboard.press('Control+T');
    await tfOpened();
    const east = await tfHandle('e');
    const west = await tfOnPage(shrunk[0], 0);
    await page.mouse.move(east.x, east.y);
    await page.mouse.down();
    await page.mouse.move(west.x - 100, east.y, { steps: 5 });
    await page.mouse.move(west.x - 150, east.y, { steps: 5 });
    await page.mouse.up();
    const flipped = await page.evaluate(() => document.querySelector('[data-marked="transform"]')?.textContent ?? '');
    const regrab = await tfHandle('w');
    await page.mouse.move(regrab.x, regrab.y);
    await page.mouse.down();
    await page.mouse.move(regrab.x - 100, regrab.y, { steps: 5 });
    await page.mouse.up();
    const further = await page.evaluate(() => document.querySelector('[data-marked="transform"]')?.textContent ?? '');
    await page.keyboard.press('Enter');
    await steps(before + 5);
    const past = (await state()).selection;
    said(/Transform 150 × /.test(flipped) && /Transform 250 × /.test(further) && near(past, [shrunk[0] - 250, shrunk[1], shrunk[0], shrunk[3]]), `the east side dragged 150 pixels past the west, let go, and the west handle as drawn dragged 100 further: the east stays at ${shrunk[0]}, "${flipped}" then "${further}", the selection ${JSON.stringify(past)}`);
    await page.keyboard.press('Control+Z');
    await steps(before + 4);
    // Both ways at once: the south-east corner dragged past the north-west, let go, and the north-west corner as drawn
    // dragged further: the corner never touched stays where the box began.
    await page.keyboard.press('Control+T');
    await tfOpened();
    const corner = await tfHandle('se');
    const start = await tfOnPage(shrunk[0], shrunk[1]);
    await page.mouse.move(corner.x, corner.y);
    await page.mouse.down();
    await page.mouse.move(start.x - 100, start.y - 80, { steps: 8 });
    await page.mouse.up();
    const both = await page.evaluate(() => document.querySelector('[data-marked="transform"]')?.textContent ?? '');
    const nw = await tfHandle('nw');
    await page.mouse.move(nw.x, nw.y);
    await page.mouse.down();
    await page.mouse.move(nw.x - 50, nw.y - 40, { steps: 5 });
    await page.mouse.up();
    const bothFurther = await page.evaluate(() => document.querySelector('[data-marked="transform"]')?.textContent ?? '');
    await page.keyboard.press('Enter');
    await steps(before + 5);
    const cornered = (await state()).selection;
    said(/Transform 100 × 80/.test(both) && /Transform 150 × 120/.test(bothFurther) && near(cornered, [shrunk[0] - 150, shrunk[1] - 120, shrunk[0], shrunk[1]]), `the south-east corner dragged past the north-west, let go, and the north-west corner as drawn dragged further: the corner at (${shrunk[0]}, ${shrunk[1]}) stays, "${both}" then "${bothFurther}", the selection ${JSON.stringify(cornered)}`);
    await page.keyboard.press('Control+Z');
    await steps(before + 4);
    // A box pulled as small as it goes, each way: it stops at a 64th, what raster's resampling applies, or at a pixel
    // where that is more, its far edge kept, and Enter applies exactly that. Boxes of 640 and 48 pixels: raster samples
    // a pixel shrunk 64 times 4,096 times, so a box of thousands would take minutes in WebAssembly (rocketfactory-90).
    const least = [];
    for (const [box, to, want] of [
      [[3700, 4000, 4340, 4064], 3702, [3700, 4000, 3710, 4064]],
      [[3700, 4000, 4340, 4064], 3695, [3690, 4000, 3700, 4064]],
      [[4000, 4000, 4048, 4048], 4000.4, [4000, 4000, 4001, 4048]],
    ]) {
      await run(`raster.select.marquee x0=${box[0]} y0=${box[1]} x1=${box[2]} y1=${box[3]}`);
      await steps(before + 5);
      await page.keyboard.press('Control+T');
      await tfOpened();
      const from = await tfHandle('e');
      const goal = await tfOnPage(to, 0);
      await page.mouse.move(from.x, from.y);
      await page.mouse.down();
      await page.mouse.move(goal.x, from.y, { steps: 8 });
      await page.mouse.up();
      const named = await page.evaluate(() => document.querySelector('[data-marked="transform"]')?.textContent ?? '');
      const sent = Date.now();
      await page.keyboard.press('Enter');
      await page.waitForFunction((n) => window.rocketfactory.engine.state.undo.length === n, before + 6, { timeout: 120_000 });
      least.push({ named, got: (await state()).selection, want, ms: Date.now() - sent });
      await page.keyboard.press('Control+Z');
      await steps(before + 5);
      await page.keyboard.press('Control+Z');
      await steps(before + 4);
    }
    said(least.every((one) => one.named.startsWith(`Transform ${one.want[2] - one.want[0]} × `) && near(one.got, one.want)), `a box pulled to nothing stops at a 64th or a pixel, its far edge kept, each way, and Enter applies it: ${least.map((one) => `"${one.named}" ${JSON.stringify(one.got)} in ${one.ms} ms`).join(', ')}`);
    // A transform the session refuses stays open, to be set again.
    await page.keyboard.press('Control+T');
    await tfOpened();
    await page.fill('[aria-label="Turn, degrees clockwise"]', '400');
    await page.evaluate(() => document.querySelector('.ic-host').focus());
    const saidBefore = await page.evaluate(() => window.rocketfactory.engine.doneAt);
    await page.keyboard.press('Enter');
    await page.waitForFunction((was) => window.rocketfactory.engine.doneAt > was, saidBefore, { timeout: 10_000 });
    const refusal = await page.evaluate(() => window.rocketfactory.engine.lastSaid);
    const stillOpen = await transformShown();
    await page.keyboard.press('Escape');
    await tfClosed();
    said(stillOpen && (await state()).undo.length === before + 4 && refusal.length > 0, `a transform the session refuses stays open to be set again: "${refusal}"`);
  }
  // The polygonal lasso: four clicks, then a click on the first point.
  await page.keyboard.press('p');
  const corners = [[-150, -100], [150, -90], [120, 110], [-130, 90], [-150, -100]];
  for (const [dx, dy] of corners) await page.mouse.click(host.x + dx, host.y + dy);
  await steps(before + 5);
  said((await tool()) === 'polygon' && (await steps50()).at(-1) === 'Lasso', 'P, four clicks and a click on the first: the polygonal lasso selects, one step');
  {
    // A real double click closes it there: the browser's own two presses, counted by the page itself.
    await page.keyboard.press('Control+Z');
    await steps(before + 4);
    for (const [dx, dy] of [[-150, -100], [150, -90], [120, 110]]) await page.mouse.click(host.x + dx, host.y + dy);
    await page.mouse.dblclick(host.x - 130, host.y + 90);
    await steps(before + 5);
    const doubled = await state();
    said((await steps50()).at(-1) === 'Lasso' && !(await page.evaluate(() => document.querySelector('.rf-lasso'))) && doubled.selection && doubled.selection[0] <= 4096 - 150 + 1 && doubled.selection[3] >= 4096 + 110 - 1, `P, three clicks and a double click: the double click closes the polygon, one step, the selection ${JSON.stringify(doubled.selection)}`);
  }
  await page.keyboard.press('p');
  for (const [dx, dy] of [[-100, -50], [100, -50]]) await page.mouse.click(host.x + dx, host.y + dy);
  await page.keyboard.press('Escape');
  await page.mouse.click(host.x, host.y + 80);
  await page.keyboard.press('Escape');
  said((await state()).undo.length === before + 5, 'Esc lets a polygon go: nothing selected by it');
  // Another tool chosen in the middle of a polygon lets it go, and that tool draws at once.
  await page.keyboard.press('p');
  for (const [dx, dy] of [[-100, -50], [100, -50]]) await page.mouse.click(host.x + dx, host.y + dy);
  await page.keyboard.press('b');
  await page.mouse.move(host.x - 80, host.y);
  await page.mouse.down();
  await page.mouse.move(host.x + 80, host.y, { steps: 8 });
  await page.mouse.up();
  await steps(before + 6);
  const brushed = await page.evaluate(() => window.rocketfactory.engine.lastSaid);
  said(/^Brush stroke of (9|[1-9]\d) samples/.test(brushed) && !(await page.evaluate(() => document.querySelector('.rf-lasso'))), `the brush chosen in the middle of a polygon lets it go and draws at once: "${brushed}"`);
  await page.keyboard.press('Control+Z');
  await steps(before + 5);
  // A lasso of 400 turns a screen pixel apart and more: past what a command holds, refused in a sentence.
  await page.keyboard.press('l');
  await page.mouse.move(host.x - 300, host.y);
  await page.mouse.down();
  for (let i = 0; i <= 300; i++) await page.mouse.move(host.x - 300 + i * 2, host.y + (i % 2 ? 40 : -40));
  await page.mouse.up();
  const refusedSaid = await page.waitForFunction(() => /more than the 1024/.test(document.body.innerText) && document.body.innerText, null, { timeout: 10_000 }).then((one) => one.jsonValue());
  said((await state()).undo.length === before + 5 && /Shift/.test(refusedSaid), 'a lasso past what a command holds is refused in a sentence, nothing selected');
  for (let i = 0; i < 5; i++) await page.keyboard.press('Control+Z');
  await steps(before);

  // Card rocketfactory-91: the Layers panel's blend mode, opacity and eyes, the Adjustments panel, a mask, all undone.
  await layersSteps({ page, said, state, steps });

  // Every tool in the ? sheet with its key.
  await page.keyboard.press('Shift+?');
  await page.waitForTimeout(300);
  const toolSheet = await page.evaluate(() => document.body.innerText);
  await page.keyboard.press('Escape');
  const tools = ['Brush', 'Eraser', 'Smudge', 'Marquee', 'Lasso', 'Polygonal lasso', 'Magic wand', 'Hand'];
  said(tools.every((name) => toolSheet.includes(`Tool: ${name}`)), 'every tool is in the ? sheet with its key');
  const missing = await unreachable(page);
  said(missing.length === 0, `every command has keys or is palette-only${missing.length ? `: ${missing.join(', ')}` : ''}`);
  said(errors.length === 0, `no error on the page${errors.length ? `: ${errors.join(' | ')}` : ''}`);

  // The engine trapping, by each way it can: in a command, between frames, and its worker's script not loading. Each
  // ends in a sentence on the page, and a command after it is refused with that sentence.
  for (const at of ['command', 'work']) {
    const faulty = await browser.newPage({ viewport: { width: 1440, height: 900 } });
    await faulty.goto(`${address}/${forced ? `${forced}&` : '?'}faults&side=2048`);
    await faulty.waitForFunction(() => window.rocketfactoryOpened, null, { timeout: 120_000 });
    await faulty.evaluate((at) => window.rocketfactory.engine.fault(at), at);
    await faulty.waitForFunction(() => /The engine stopped/.test(document.querySelector('[data-refused]')?.textContent ?? ''), null, { timeout: 10_000 });
    const after = await faulty.evaluate(() => window.rocketfactory.engine.command('raster.layer.add'));
    said(!after.ok && /The engine stopped/.test(after.said), `a trap in ${at === 'command' ? 'a command' : 'the work between frames'} is said on the page, and a command after it refused: "${after.said}"`);
    await faulty.close();
  }
  const unloaded = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  await unloaded.goto(`${address}/?faults=load`);
  const failed = await unloaded.waitForFunction(() => document.querySelector('#root[data-failed]')?.textContent, null, { timeout: 30_000 }).then((one) => one.jsonValue());
  said(/did not load/.test(failed), `a worker whose script does not load is said on the page: "${failed}"`);
  await unloaded.close();
} finally {
  others.stop();
  await browser.close();
  server.close();
}
console.log(JSON.stringify(figures, null, 2));
if (jsonAt >= 0) await writeFile(args[jsonAt + 1], JSON.stringify(figures, null, 2));
process.exit(end('the editor check'));
