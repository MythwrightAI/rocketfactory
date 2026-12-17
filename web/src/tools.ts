// The photo editor's tools on the canvas (card rocketfactory-49): what the pointer does with each. A brush (paint,
// eraser, smudge) sends the engine its pointer samples as the pointer moves, with the pen's pressure and tilt and every
// coalesced event; the marquee and the lasso draw their shape as moon glass's marks while dragged and select it when
// let go; the wand selects at a click; the hand pans. Each tool's settings are the options bar's (`settings`).
//
// The polygonal lasso (card rocketfactory-50) puts a point at each click, its next side following the pointer, and
// closes on a double click, a click on its first point or Enter; Backspace takes back a point, Esc lets it go. A lasso
// is simplified to within a screen pixel and never more loosely: one that needs more than a command holds is
// refused in a sentence, not drawn as something else.

import type { MoonGlass } from 'moonglass/src/core/app.ts';
import type { View2D } from 'moonglass/src/core/navigate.ts';
import type { RfEngine } from './engine.ts';

/** The tools, as the rail lists them, each with its key and the handle it is. */
export const TOOLS = [
  { id: 'brush', name: 'Brush', key: 'b', handle: 'paint.brush' },
  { id: 'eraser', name: 'Eraser', key: 'e', handle: 'paint.eraser' },
  { id: 'smudge', name: 'Smudge', key: 'r', handle: 'paint.smudge' },
  { id: 'marquee', name: 'Marquee', key: 'm', handle: 'raster.select.marquee' },
  { id: 'lasso', name: 'Lasso', key: 'l', handle: 'raster.select.lasso' },
  { id: 'polygon', name: 'Polygonal lasso', key: 'p', handle: '' },
  { id: 'wand', name: 'Magic wand', key: 'w', handle: 'raster.select.wand' },
  { id: 'hand', name: 'Hand', key: 'h', handle: '' },
] as const;

export type ToolId = (typeof TOOLS)[number]['id'];
export type CombineWord = 'replace' | 'add' | 'subtract' | 'intersect';

/** The tools' settings, as the options bar shows them. */
export class Settings {
  radius = 24;
  hardness = 0.6;
  opacity = 1;
  flow = 1;
  strength = 0.6;
  colour = '#cc2a0d';
  pressure = true;
  tilt = 0.5;
  shape: 'rectangle' | 'ellipse' = 'rectangle';
  combine: CombineWord = 'replace';
  tolerance = 0.12;
  contiguous = true;
  feather = 8;
  /** How far grow and shrink reach, in pixels. */
  by = 4;
  /** Whether the selection shows as a tinted mask rather than marching ants. */
  mask = false;
  private heard = new Set<() => void>();

  listen(heard: () => void): () => void {
    this.heard.add(heard);
    return () => void this.heard.delete(heard);
  }

  tell(): void {
    for (const one of this.heard) one();
  }

  /** A brush's stroke-begin line: its handle and its parameters. */
  brushLine(tool: 'brush' | 'eraser' | 'smudge'): string {
    const shared = `radius=${this.radius} hardness=${this.hardness} pressure=${this.pressure} tilt=${this.tilt}`;
    if (tool === 'brush') return `paint.brush ${shared} opacity=${this.opacity} flow=${this.flow} colour=${this.colour}`;
    if (tool === 'eraser') return `paint.eraser ${shared} opacity=${this.opacity}`;
    return `paint.smudge ${shared} strength=${this.strength}`;
  }
}

/** What a selection tool shows while it is dragged: the marquee's box or the lasso's path, in the document's pixels. */
export type Drag = { kind: 'marquee'; x0: number; y0: number; x1: number; y1: number; ellipse: boolean } | { kind: 'lasso'; points: { x: number; y: number }[] } | null;

export interface ToolsHost {
  app: MoonGlass;
  element: HTMLElement;
  engine: RfEngine;
  settings: Settings;
  view(): View2D;
  panBy(dx: number, dy: number): void;
  drag(drag: Drag): void;
  say(text: string): void;
  /** Whether something else takes this press first (a transform being set); the tools then hear none of it. */
  intercept?(event: PointerEvent): boolean;
}

/** What Enter, Esc and Backspace do to the gesture under way, set by whoever has one (`null` where none is). */
export const gesture: { apply: (() => boolean) | null; cancel: (() => boolean) | null; back: (() => boolean) | null } = { apply: null, cancel: null, back: null };

type Point = { x: number; y: number };

/** `points` simplified (Ramer, Douglas and Peucker): each point left out is within `tolerance` of the path kept. */
function simplified(points: Point[], tolerance: number): Point[] {
  if (points.length < 3) return points;
  const keep = new Uint8Array(points.length);
  keep[0] = keep[points.length - 1] = 1;
  const spans: [number, number][] = [[0, points.length - 1]];
  while (spans.length) {
    const [a, b] = spans.pop()!;
    const [p, q] = [points[a]!, points[b]!];
    const length = Math.hypot(q.x - p.x, q.y - p.y);
    let [far, at] = [0, -1];
    for (let i = a + 1; i < b; i++) {
      const r = points[i]!;
      const d = length > 0 ? Math.abs((q.x - p.x) * (p.y - r.y) - (p.x - r.x) * (q.y - p.y)) / length : Math.hypot(r.x - p.x, r.y - p.y);
      if (d > far) [far, at] = [d, i];
    }
    if (at >= 0 && far > tolerance) {
      keep[at] = 1;
      spans.push([a, at], [at, b]);
    }
  }
  return points.filter((_, i) => keep[i]);
}

/** A lasso's points as the command takes them, `x,y;x,y;…`: the path simplified to within `tolerance` (a screen
 *  pixel, in the document's pixels), never more loosely. One past what a parameter holds is the session's to refuse. */
export function lassoText(points: Point[], tolerance: number): string {
  return simplified(points, tolerance)
    .map((p) => `${Math.round(p.x)},${Math.round(p.y)}`)
    .join(';');
}

/** How a selection meets the one standing: Shift adds, Alt takes away, both intersect; else the options bar's. */
function combineOf(event: PointerEvent, settings: Settings): CombineWord {
  if (event.shiftKey && event.altKey) return 'intersect';
  if (event.shiftKey) return 'add';
  if (event.altKey) return 'subtract';
  return settings.combine;
}

/** Hears the pointer on `element` for the chosen tool; what takes it away again. */
export function attachTools(host: ToolsHost): () => void {
  const { app, element, engine, settings } = host;
  let stroke: { id: number; start: number; last: number } | null = null;
  /** The pointer a stroke or a drag began with: another (a palm, a second finger) adds nothing to it and ends nothing. */
  let pointer: number | null = null;
  let drag: { tool: ToolId; combine: CombineWord; start: { x: number; y: number }; points: { x: number; y: number }[]; last: { x: number; y: number } } | null = null;
  const local = (event: PointerEvent) => {
    const box = element.getBoundingClientRect();
    return { x: event.clientX - box.left, y: event.clientY - box.top };
  };
  const inDocument = (at: { x: number; y: number }) => {
    const view = host.view();
    return { x: view.x + at.x / view.scale, y: view.y + at.y / view.scale };
  };
  /** A pointer event as a stroke's samples: each coalesced event, in the document's pixels, its time in milliseconds
   *  from the stroke's start (small enough to stay exact as a 32-bit float) and never going back. */
  const samples = (event: PointerEvent): { out: number[]; first: number } => {
    const coalesced = event.getCoalescedEvents?.() ?? [];
    const all = coalesced.length ? coalesced : [event];
    const out: number[] = [];
    for (const one of all) {
      const at = inDocument(local(one));
      const pressure = one.pointerType === 'mouse' ? 1 : Math.min(1, Math.max(0, one.pressure));
      const time = Math.max(stroke!.last, one.timeStamp - stroke!.start);
      stroke!.last = time;
      out.push(at.x, at.y, pressure, one.tiltX ?? 0, one.tiltY ?? 0, time);
    }
    // The oldest's own time, not the event's that brought it: a pen's samples wait for the frame that hands them over.
    return { out, first: all[0]!.timeStamp };
  };
  /** Sends `event`'s samples to the stroke being drawn. */
  const draw = (event: PointerEvent) => {
    const { out, first } = samples(event);
    engine.strokeTo(stroke!.id, out, first, event.timeStamp);
  };
  const said = (done: Promise<{ dropped?: boolean; ok: boolean; said: string }>) => void done.then((one) => !one.ok && !one.dropped && host.say(one.said));
  /** Ends the stroke being drawn, once. Where the engine refused it, the end is dropped there and nothing is said. */
  const endStroke = () => {
    if (!stroke) return;
    const { id } = stroke;
    stroke = null;
    said(engine.strokeEnd(id));
  };
  /** The polygonal lasso's points, in the document's pixels, and how it meets the selection. */
  let polygon: { points: Point[]; combine: CombineWord; pressed: number } | null = null;
  const showPolygon = (cursor?: Point) => host.drag(polygon ? { kind: 'lasso', points: cursor ? [...polygon.points, cursor] : [...polygon.points] } : null);
  const closePolygon = () => {
    const was = polygon;
    polygon = null;
    host.drag(null);
    if (!was || was.points.length < 3) return false;
    said(engine.command(`raster.select.lasso points=${lassoText(was.points, 1 / host.view().scale)} combine=${was.combine}`));
    return true;
  };
  const owned = {
    apply: () => (polygon ? closePolygon() : false),
    cancel: () => (polygon ? ((polygon = null), host.drag(null), true) : false),
    back: () => {
      if (!polygon) return false;
      polygon.points.pop();
      if (!polygon.points.length) polygon = null;
      showPolygon();
      return true;
    },
  };
  Object.assign(gesture, owned);
  // Another file opened makes the canvas another document's: a polygon or a drag begun on the one before is let go,
  // its mark with it, so that nothing of it reaches the new one. An open that is refused changes nothing, and keeps
  // them. A stroke needs nothing here: the new worker never took its number, and drops the rest of it.
  const adoptions = () => engine.generation;
  let adopted = adoptions();
  const unadopted = engine.listen(() => {
    if (adoptions() === adopted) return;
    adopted = adoptions();
    owned.cancel();
    if (drag) {
      drag = null;
      host.drag(null);
    }
  });
  // Another tool chosen lets an unfinished polygon go: it would otherwise take that tool's moves as its own.
  const unchosen = app.listen(() => {
    if (polygon && app.tool !== 'polygon') owned.cancel();
  });

  const onDown = (event: PointerEvent) => {
    // A press navigate took (Space held, the middle button) is a pan, not a tool's.
    if (event.button !== 0 || event.defaultPrevented || stroke || drag) return;
    pointer = event.pointerId;
    const tool = app.tool as ToolId | null;
    if (!tool || !engine.state.open) return;
    if (host.intercept?.(event)) {
      event.preventDefault();
      return;
    }
    event.preventDefault();
    if (tool === 'polygon') {
      const at = inDocument(local(event));
      if (!polygon) {
        polygon = { points: [at], combine: combineOf(event, settings), pressed: event.timeStamp };
      } else {
        const scale = host.view().scale;
        const [first, last] = [polygon.points[0]!, polygon.points.at(-1)!];
        const near = Math.hypot(first.x - at.x, first.y - at.y) * scale < 6;
        // A double click, counted here: a press within half a second and a few pixels of the one that put the last
        // point. A pointer's press says nothing of the clicks before it (its `detail` is not theirs to count).
        const again = event.timeStamp - polygon.pressed < 500 && Math.hypot(last.x - at.x, last.y - at.y) * scale < 4;
        polygon.pressed = event.timeStamp;
        if (again && polygon.points.length < 3) return;
        if (again || near) {
          closePolygon();
          return;
        }
        polygon.points.push(at);
      }
      showPolygon();
      return;
    }
    try {
      element.setPointerCapture(event.pointerId);
    } catch {
      // A pointer the browser does not know as pressed (an event a check made) cannot be captured; it is heard anyway.
    }
    if (tool === 'brush' || tool === 'eraser' || tool === 'smudge') {
      const begun = engine.strokeBegin(settings.brushLine(tool));
      said(begun.done);
      stroke = { id: begun.stroke, start: event.timeStamp, last: 0 };
      draw(event);
      return;
    }
    const at = local(event);
    drag = { tool, combine: combineOf(event, settings), start: at, points: [inDocument(at)], last: at };
    if (tool === 'wand') {
      const p = inDocument(at);
      said(engine.command(`raster.select.wand x=${p.x.toFixed(2)} y=${p.y.toFixed(2)} tolerance=${settings.tolerance} contiguous=${settings.contiguous} combine=${drag.combine}`));
      drag = null;
    }
  };

  const onMove = (event: PointerEvent) => {
    if ((stroke || drag) && event.pointerId !== pointer) return;
    if (polygon) {
      showPolygon(inDocument(local(event)));
      return;
    }
    if (stroke) {
      draw(event);
      return;
    }
    if (!drag) return;
    const at = local(event);
    if (drag.tool === 'hand') {
      host.panBy(at.x - drag.last.x, at.y - drag.last.y);
      drag.last = at;
      return;
    }
    if (Math.hypot(at.x - drag.last.x, at.y - drag.last.y) < 2) return;
    drag.last = at;
    if (drag.tool === 'lasso') {
      drag.points.push(inDocument(at));
      host.drag({ kind: 'lasso', points: [...drag.points] });
    } else if (drag.tool === 'marquee') {
      const [a, b] = [inDocument(drag.start), inDocument(at)];
      host.drag({ kind: 'marquee', x0: Math.min(a.x, b.x), y0: Math.min(a.y, b.y), x1: Math.max(a.x, b.x), y1: Math.max(a.y, b.y), ellipse: settings.shape === 'ellipse' });
    }
  };

  const onUp = (event: PointerEvent) => {
    if ((stroke || drag) && event.pointerId !== pointer) return;
    if (stroke) {
      endStroke();
      return;
    }
    if (!drag) return;
    const was = drag;
    drag = null;
    host.drag(null);
    if (event.type === 'pointercancel') return;
    if (was.tool === 'marquee') {
      const [a, b] = [inDocument(was.start), inDocument(local(event))];
      const [x0, y0, x1, y1] = [Math.min(a.x, b.x), Math.min(a.y, b.y), Math.max(a.x, b.x), Math.max(a.y, b.y)].map(Math.round) as [number, number, number, number];
      // A click with no box lets the selection go, as image editors do.
      if (x1 - x0 < 1 || y1 - y0 < 1) {
        if (engine.state.selected && was.combine === 'replace') said(engine.command('raster.select.none'));
        return;
      }
      said(engine.command(`raster.select.marquee x0=${x0} y0=${y0} x1=${x1} y1=${y1} shape=${settings.shape} combine=${was.combine}`));
    } else if (was.tool === 'lasso') {
      if (was.points.length < 3) return;
      said(engine.command(`raster.select.lasso points=${lassoText(was.points, 1 / host.view().scale)} combine=${was.combine}`));
    }
  };

  element.addEventListener('pointerdown', onDown);
  element.addEventListener('pointermove', onMove);
  element.addEventListener('pointerup', onUp);
  element.addEventListener('pointercancel', onUp);
  return () => {
    // The canvas closed with the pointer down: no pointer is heard from here on, so its stroke ends where it is.
    endStroke();
    unchosen();
    unadopted();
    if (gesture.apply === owned.apply) Object.assign(gesture, { apply: null, cancel: null, back: null });
    element.removeEventListener('pointerdown', onDown);
    element.removeEventListener('pointermove', onMove);
    element.removeEventListener('pointerup', onUp);
    element.removeEventListener('pointercancel', onUp);
  };
}
