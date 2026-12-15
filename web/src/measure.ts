// The editor's frame times, measured in the page itself (host M1), so any browser can be measured by opening the page
// with `?measure`: the figures are written over the page and to the console as JSON. `web/check.mjs` runs the same.
//
// The path, as `frames.rs`'s: the whole picture made sharp, actual size at its middle, a pan of 120 frames 24 pixels
// each, a zoom out 6% a frame for 70 frames and back in, each animation frame moving the view. A frame's time is the
// gap between one animation frame and the next while the view moves.

import { canvasFrames, shownFrames } from './canvas.tsx';

interface View2D {
  x: number;
  y: number;
  scale: number;
}

interface ViewHandle {
  get(): View2D;
  set(view: View2D): void;
  settled(): boolean;
}

export interface PhaseFigures {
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

export type Figures = Record<string, PhaseFigures | number | string>;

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
  return figures;
}
