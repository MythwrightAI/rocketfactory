// The editor's frame times, measured in the page itself (host M1), so any browser can be measured by opening the page
// with `?measure`: the figures are written over the page and to the console as JSON. `web/check.mjs` runs the same.
//
// The path, as `frames.rs`'s: the whole picture made sharp, actual size at its middle, a pan of 120 frames 24 pixels
// each, a zoom out 6% a frame for 70 frames and back in, each animation frame moving the view. A frame's time is the
// gap between one animation frame and the next while the view moves.
//
// Then a stroke of each brush at actual size (card rocketfactory-49): a pen's pointer events, one each animation
// frame, 90 of them 6 pixels apart, pressure and tilt changing as they go. A stroke's latency is from a pointer
// event's time to the animation frame that put the first frame showing it on the canvas, read from the oldest sample a
// frame is the first to show. Then the brush again at Fit, the view the page opens in. The strokes are undone after.
//
// Then the selection drawn (card rocketfactory-50): an ellipse as large as the view, then the whole picture's, each
// timed from the command to its picture on the page, and a pan of 120 frames with its marching ants, then its tinted
// mask; a feather of the large one timed the same way. Each is undone after.

import { canvasFrames, shownFrames, strokesShown } from './canvas.tsx';

interface View2D {
  x: number;
  y: number;
  scale: number;
}

interface ViewHandle {
  get(): View2D;
  set(view: View2D): void;
  settled(): boolean;
  fit(): void;
}

export interface PhaseFigures {
  /** When it began and ended, in milliseconds since 1970, for what is measured of the machine beside it. */
  began: number;
  ended: number;
  frames: number;
  over: number;
  p50: number;
  p95: number;
  worst: number;
  /** Of those animation frames, the ones the canvas drew in and the ones it held, the GPU being behind. */
  drawn: number;
  held: number;
  handed: number;
  sharp: number;
  made: number;
  workerFrameP50: number;
}

export type Figures = Record<string, PhaseFigures | StrokeFigures | SelectionFigures | number | string>;

type Step = { kind: 'pan'; by: number } | { kind: 'zoom'; by: number } | { kind: 'at'; view: View2D };

const frame = () => new Promise<number>(requestAnimationFrame);

/** Waits until the view as it stands is shown sharp (or as sharp as what is kept allows), the document as the last
 *  command left it; how long it took, in milliseconds. */
async function sharp(limit = 120_000): Promise<number> {
  const started = performance.now();
  for (;;) {
    if ((window as unknown as { rocketfactoryView: ViewHandle }).rocketfactoryView.settled()) return performance.now() - started;
    if (performance.now() - started > limit) throw new Error(`the view was not sharp within ${limit} ms`);
    await frame();
  }
}

async function phase(view: ViewHandle, steps: Step[]): Promise<PhaseFigures> {
  const before = shownFrames.length;
  const { drawn, held } = canvasFrames;
  const began = Date.now();
  const gaps: number[] = [];
  let last = await frame();
  const host = document.querySelector('.ic-host')!.getBoundingClientRect();
  for (const step of steps) {
    const now = view.get();
    if (step.kind === 'pan') view.set({ ...now, x: now.x + step.by / now.scale });
    else if (step.kind === 'zoom') {
      const [cx, cy] = [host.width / 2, host.height / 2];
      const scale = now.scale * step.by;
      view.set({ x: now.x + cx / now.scale - cx / scale, y: now.y + cy / now.scale - cy / scale, scale });
    } else view.set(step.view);
    const at = await frame();
    gaps.push(at - last);
    last = at;
  }
  const shown = shownFrames.slice(before);
  const sorted = [...gaps].sort((a, b) => a - b);
  const pick = (values: number[], q: number) => values[Math.round((values.length - 1) * q)] ?? 0;
  return {
    began,
    ended: Date.now(),
    frames: gaps.length,
    over: gaps.filter((gap) => gap > 1000 / 60 + 2).length,
    p50: pick(sorted, 0.5),
    p95: pick(sorted, 0.95),
    worst: sorted.at(-1) ?? 0,
    drawn: canvasFrames.drawn - drawn,
    held: canvasFrames.held - held,
    handed: shown.length,
    sharp: shown.filter((one) => one.sharp).length,
    made: shown.reduce((sum, one) => sum + one.made, 0),
    workerFrameP50: pick(shown.map((one) => one.frameMs).sort((a, b) => a - b), 0.5),
  };
}

export interface StrokeFigures {
  events: number;
  shown: number;
  /** Animation frames the canvas held its drawing in while the stroke went on, the GPU being behind. */
  held: number;
  p50: number;
  p95: number;
  worst: number;
  laidP50: number;
  laidP95: number;
  frameP95: number;
  over: number;
}

const pick = (values: number[], q: number) => [...values].sort((a, b) => a - b)[Math.round((values.length - 1) * q)] ?? 0;

/** A pen's stroke of `tool` across the middle of the canvas, an event each animation frame; its figures. */
async function stroke(tool: string): Promise<StrokeFigures> {
  const w = window as unknown as { moonglassDemo: { app: { useTool(id: string): void } }; rocketfactory: { engine: { state: { undo: string[] } } } };
  w.moonglassDemo.app.useTool(tool);
  const host = document.querySelector<HTMLElement>('.ic-host')!;
  const box = host.getBoundingClientRect();
  const before = strokesShown.length;
  const { held } = canvasFrames;
  const undone = w.rocketfactory.engine.state.undo.length;
  const count = 90;
  const [x0, y] = [box.left + box.width / 2 - (count * 6) / 2, box.top + box.height / 2];
  const pen = (type: string, i: number) =>
    new PointerEvent(type, {
      bubbles: true,
      cancelable: true,
      pointerId: 7,
      pointerType: 'pen',
      isPrimary: true,
      button: type === 'pointermove' ? -1 : 0,
      buttons: type === 'pointerup' ? 0 : 1,
      clientX: x0 + i * 6,
      clientY: y + 40 * Math.sin(i / 9),
      pressure: 0.2 + 0.8 * Math.abs(Math.sin(i / 20)),
      tiltX: -30 + (i * 60) / count,
      tiltY: 15,
    });
  const gaps: number[] = [];
  let last = await frame();
  host.dispatchEvent(pen('pointerdown', 0));
  for (let i = 1; i < count; i++) {
    const at = await frame();
    gaps.push(at - last);
    last = at;
    host.dispatchEvent(pen('pointermove', i));
  }
  host.dispatchEvent(pen('pointerup', count - 1));
  const started = performance.now();
  while (w.rocketfactory.engine.state.undo.length === undone) {
    if (performance.now() - started > 30_000) throw new Error(`the ${tool}'s stroke did not end within 30 s`);
    await frame();
  }
  for (let i = 0; i < 10; i++) await frame();
  const shown = strokesShown.slice(before);
  const latency = shown.map((one) => one.drawn - one.sampled);
  return {
    events: count,
    shown: shown.length,
    held: canvasFrames.held - held,
    p50: pick(latency, 0.5),
    p95: pick(latency, 0.95),
    worst: pick(latency, 1),
    laidP50: pick(shown.map((one) => one.laidMs), 0.5),
    laidP95: pick(shown.map((one) => one.laidMs), 0.95),
    frameP95: pick(gaps, 0.95),
    over: gaps.filter((gap) => gap > 1000 / 60 + 2).length,
  };
}

/** A stroke of each brush, then each undone; their figures. */
export async function strokes(): Promise<Record<string, StrokeFigures>> {
  const engine = (window as unknown as { rocketfactory: { engine: { command(line: string): Promise<unknown> } } }).rocketfactory.engine;
  const figures: Record<string, StrokeFigures> = {};
  for (const tool of ['brush', 'eraser', 'smudge']) figures[`stroke: ${tool}`] = await stroke(tool);
  // The same brush at Fit, the view the page opens in, where each tile under the stroke stands for many of the
  // document's: its kept tiles are made again in place, a part each, not whole from the finer tiles under them.
  const view = (window as unknown as { rocketfactoryView: ViewHandle }).rocketfactoryView;
  const was = view.get();
  view.fit();
  await sharp();
  figures['stroke at Fit: brush'] = await stroke('brush');
  view.set(was);
  await sharp();
  for (let i = 0; i < 4; i++) await engine.command('raster.history.undo');
  (window as unknown as { moonglassDemo: { app: { useTool(id: string): void } } }).moonglassDemo.app.useTool('brush');
  return figures;
}

export interface SelectionFigures {
  /** From the command to the selection's picture on the page, and what finding the picture took the worker. */
  shownMs: number;
  pictureMs: number;
  runs: number;
  cells: number;
  step: number;
  dense: boolean;
}

type Engine = { command(line: string): Promise<{ ok: boolean; said: string }>; selection: { picture: { outline: string; width: number; height: number; step: number; dense: boolean }; ms: number } | null; selectionAt: number };

/** Runs `line` and waits for the selection's picture it makes; its figures. */
async function selected(engine: Engine, line: string): Promise<SelectionFigures> {
  const started = performance.now();
  const before = engine.selectionAt;
  const done = await engine.command(line);
  if (!done.ok) throw new Error(done.said);
  while (engine.selectionAt === before) {
    if (performance.now() - started > 60_000) throw new Error(`no picture of the selection within 60 s of ${line}`);
    await frame();
  }
  const drawn = engine.selection!;
  return {
    shownMs: engine.selectionAt - started,
    pictureMs: drawn.ms,
    runs: drawn.picture.outline.split('M').length - 1,
    cells: drawn.picture.width * drawn.picture.height,
    step: drawn.picture.step,
    dense: drawn.picture.dense,
  };
}

/** The selection drawn: its pictures timed, and pans with its ants and with its tint. */
export async function selections(view: ViewHandle): Promise<Figures> {
  const w = window as unknown as { rocketfactory: { engine: Engine & { state: { width: number; height: number } } }; moonglassDemo: { app: { run(id: string): void } } };
  const engine = w.rocketfactory.engine;
  const host = document.querySelector('.ic-host')!.getBoundingClientRect();
  const now = view.get();
  const [x0, y0] = [Math.round(now.x), Math.round(now.y)];
  const [x1, y1] = [Math.round(now.x + host.width / now.scale), Math.round(now.y + host.height / now.scale)];
  const figures: Figures = {};
  const there = () => phase(view, Array.from({ length: 120 }, (_, i) => ({ kind: 'pan' as const, by: i < 60 ? 6 : -6 })));
  // The strokes just undone left their tiles to be made again: the view is let become sharp first, so the pans are
  // not sharing the processor with that work.
  figures['sharp: after the strokes are undone, ms'] = await sharp();
  // The same pan with nothing selected, before and after, beside which the overlays' pans are read.
  figures['pan with nothing selected'] = await there();
  figures['selection: the view\'s ellipse'] = await selected(engine, `raster.select.marquee x0=${x0} y0=${y0} x1=${x1} y1=${y1} shape=ellipse`);
  figures['pan with ants'] = await phase(view, Array.from({ length: 120 }, (_, i) => ({ kind: 'pan' as const, by: i < 60 ? 6 : -6 })));
  w.moonglassDemo.app.run('rf.selection.mask');
  for (let i = 0; i < 5; i++) await frame();
  figures['pan with the tint'] = await phase(view, Array.from({ length: 120 }, (_, i) => ({ kind: 'pan' as const, by: i < 60 ? 6 : -6 })));
  w.moonglassDemo.app.run('rf.selection.mask');
  const [width, height] = [engine.state.width, engine.state.height];
  figures['selection: the whole picture\'s ellipse'] = await selected(engine, `raster.select.marquee x0=0 y0=0 x1=${width} y1=${height} shape=ellipse`);
  figures['selection: feather 20 px of it'] = await selected(engine, 'raster.select.feather radius=20');
  for (let i = 0; i < 3; i++) await engine.command('raster.history.undo');
  for (let i = 0; i < 10; i++) await frame();
  figures['pan with nothing selected, after'] = await there();
  return figures;
}

/** Runs the path on the open picture; its figures. */
export async function measure(): Promise<Figures> {
  const view = (window as unknown as { rocketfactoryView: ViewHandle }).rocketfactoryView;
  const figures: Figures = { rung: document.querySelector('[data-rung]')?.textContent ?? '', agent: navigator.userAgent };
  await sharp();
  const host = document.querySelector('.ic-host')!.getBoundingClientRect();
  const side = (window as unknown as { rocketfactory: { engine: { state: { width: number } } } }).rocketfactory.engine.state.width;
  figures['to actual size'] = await phase(view, [{ kind: 'at', view: { x: side / 2 - host.width / 2, y: side / 2 - host.height / 2, scale: 1 } }]);
  figures['sharp: at actual size, ms'] = await sharp();
  figures['pan at 100%'] = await phase(view, Array.from({ length: 120 }, () => ({ kind: 'pan' as const, by: 24 })));
  figures['zoom out'] = await phase(view, Array.from({ length: 70 }, () => ({ kind: 'zoom' as const, by: 1 / 1.06 })));
  figures['zoom in'] = await phase(view, Array.from({ length: 70 }, () => ({ kind: 'zoom' as const, by: 1.06 })));
  figures['sharp: after the zoom, ms'] = await sharp();
  figures['to actual size again'] = await phase(view, [{ kind: 'at', view: { x: side / 2 - host.width / 2, y: side / 2 - host.height / 2, scale: 1 } }]);
  figures['sharp: at actual size again, ms'] = await sharp();
  Object.assign(figures, await strokes());
  Object.assign(figures, await selections(view));
  return figures;
}
