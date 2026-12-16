// The selection over the canvas (card rocketfactory-50): marching ants along its edge, or, switched by a key, a tinted
// mask over what is not selected; and the transform the person is setting, its box and handles moon glass's
// `CanvasMarks`. What is drawn comes from the engine's picture of the selection, found as it changes (`Picture` in
// the session crate); nothing here is computed a frame.

import { useEffect, useRef } from 'preact/hooks';
import type { SelectionDrawn } from './engine.ts';

/** A box in the document's pixels. */
export interface Box {
  x0: number;
  y0: number;
  x1: number;
  y1: number;
}

/** A transform being set: the box it began from, a scale about its middle, a turn about the same, then a move. */
export interface Setting {
  from: Box;
  sx: number;
  sy: number;
  angle: number;
  dx: number;
  dy: number;
}

/** The transform being set, if any, and who hears it change. */
export class Transforming {
  now: Setting | null = null;
  /** When the one being set began: a change of the selection answered after it is a change under it, and ends it. */
  began = 0;
  private heard = new Set<() => void>();

  listen(heard: () => void): () => void {
    this.heard.add(heard);
    return () => void this.heard.delete(heard);
  }

  tell(): void {
    for (const one of this.heard) one();
  }

  begin(from: Box): void {
    this.now = { from, sx: 1, sy: 1, angle: 0, dx: 0, dy: 0 };
    this.began = performance.now();
    this.tell();
  }

  end(): void {
    this.now = null;
    this.tell();
  }

  /** Whether the one being set does nothing: no scale, no turn, no move. */
  idle(): boolean {
    const t = this.now;
    return !!t && t.sx === 1 && t.sy === 1 && t.angle === 0 && t.dx === 0 && t.dy === 0;
  }

  /** Its edges as set, before the turn, unsorted: a side pulled past its opposite is still that side. */
  private edges(t: Setting): Box {
    const [cx, cy] = [(t.from.x0 + t.from.x1) / 2, (t.from.y0 + t.from.y1) / 2];
    const [hw, hh] = [(t.from.x1 - t.from.x0) / 2, (t.from.y1 - t.from.y0) / 2];
    return { x0: cx + t.dx - hw * t.sx, x1: cx + t.dx + hw * t.sx, y0: cy + t.dy - hh * t.sy, y1: cy + t.dy + hh * t.sy };
  }

  /** The box as it stands now, before the turn: scaled about the middle and moved, its edges in order to be drawn. */
  box(): Box | null {
    const t = this.now;
    if (!t) return null;
    const e = this.edges(t);
    return { x0: Math.min(e.x0, e.x1), y0: Math.min(e.y0, e.y1), x1: Math.max(e.x0, e.x1), y1: Math.max(e.y0, e.y1) };
  }

  /** The command that does it, every number whole as it stands: rounded, a scale near the least would be sent as
   *  another, or as none. */
  line(): string {
    const t = this.now!;
    const [cx, cy] = [(t.from.x0 + t.from.x1) / 2, (t.from.y0 + t.from.y1) / 2];
    return `raster.select.transform sx=${t.sx} sy=${t.sy} angle=${t.angle} cx=${cx} cy=${cy} dx=${t.dx} dy=${t.dy}`;
  }

  /** The same as an SVG transform, in the document's pixels, so the ants follow the box as it is dragged. */
  svg(): string {
    const t = this.now;
    if (!t) return '';
    const [cx, cy] = [(t.from.x0 + t.from.x1) / 2, (t.from.y0 + t.from.y1) / 2];
    return `translate(${cx + t.dx} ${cy + t.dy}) rotate(${t.angle}) scale(${t.sx} ${t.sy}) translate(${-cx} ${-cy})`;
  }

  /** Drags side `side` of the box (moon glass's handle names) to the document's point `at`: the far side stays where
   *  it is, also once the side is past it. Only `setting`, the one the drag began with: once that has ended, a drag
   *  goes on moving nothing. */
  pull(side: string, at: { x: number; y: number }, setting: Setting): void {
    const t = this.now;
    if (!t || t !== setting) return;
    let { x0, y0, x1, y1 } = this.edges(t);
    if (side.includes('w')) x0 = at.x;
    if (side.includes('e')) x1 = at.x;
    if (side.includes('n')) y0 = at.y;
    if (side.includes('s')) y1 = at.y;
    const moved = (lo: boolean, hi: boolean) => (lo ? 'lo' : hi ? 'hi' : null);
    [t.sx, x0, x1] = held(x0, x1, t.from.x1 - t.from.x0, t.sx, moved(side.includes('w'), side.includes('e')));
    [t.sy, y0, y1] = held(y0, y1, t.from.y1 - t.from.y0, t.sy, moved(side.includes('n'), side.includes('s')));
    t.dx = (x0 + x1) / 2 - (t.from.x0 + t.from.x1) / 2;
    t.dy = (y0 + y1) / 2 - (t.from.y0 + t.from.y1) / 2;
    this.tell();
  }
}

/** One axis of a pulled box: its scale from the edges `lo` and `hi` (the side pulled past its opposite flips it, as
 *  image editors do), held to the least raster's resampling applies, 1/64 (it averages 64 pixels into one at most), or
 *  a pixel where that is more. The side being pulled stops there, the other staying put: the box shows only what Enter
 *  can apply. */
function held(lo: number, hi: number, size: number, was: number, pulled: 'lo' | 'hi' | null): [number, number, number] {
  let scale = (hi - lo) / size;
  const least = Math.max(1 / 64, 1 / size);
  if (Math.abs(scale) >= least) return [scale, lo, hi];
  scale = (Math.sign(scale) || Math.sign(was) || 1) * least;
  if (pulled === 'hi') hi = lo + scale * size;
  else lo = hi - scale * size;
  return [scale, lo, hi];
}

/** The tint over what is not selected: the grid's cells on a canvas over its rect, and bands round it where all
 *  outside the rect is unselected. On the marks' plane, in the document's pixels. */
export function SelectionTint({ drawn, size }: { drawn: SelectionDrawn; size: { width: number; height: number } }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const { picture, cells } = drawn;
  useEffect(() => {
    const into = canvas.current;
    if (!into) return;
    into.width = picture.width;
    into.height = picture.height;
    const image = new ImageData(picture.width, picture.height);
    for (let i = 0; i < cells.length; i++) {
      image.data[i * 4] = 220;
      image.data[i * 4 + 1] = 40;
      image.data[i * 4 + 2] = 40;
      image.data[i * 4 + 3] = Math.round((255 - cells[i]!) * 0.55);
    }
    into.getContext('2d')?.putImageData(image, 0, 0);
  }, [drawn]);
  const [x0, y0, x1, y1] = picture.rect;
  const bands =
    picture.background === 0
      ? [
          { left: 0, top: 0, width: size.width, height: y0 },
          { left: 0, top: y1, width: size.width, height: size.height - y1 },
          { left: 0, top: y0, width: x0, height: y1 - y0 },
          { left: x1, top: y0, width: size.width - x1, height: y1 - y0 },
        ].filter((band) => band.width > 0 && band.height > 0)
      : [];
  return (
    <div class="rf-tint" data-tint="">
      {bands.map((band, i) => (
        <div key={i} class="rf-tint-band" style={{ left: `${band.left}px`, top: `${band.top}px`, width: `${band.width}px`, height: `${band.height}px` }} />
      ))}
      <canvas ref={canvas} class="rf-tint-cells" style={{ left: `${x0}px`, top: `${y0}px`, width: `${picture.width * picture.step}px`, height: `${picture.height * picture.step}px` }} />
    </div>
  );
}

/** Marching ants along the selection's edge, on the marks' plane in the document's pixels, so that a pan moves only
 *  the plane's transform and nothing here is drawn again. Lines and dashes are a screen pixel at the plane's zoom, and
 *  the transform being set is applied to them. */
export function SelectionAnts({ drawn, zoom, size, preview }: { drawn: SelectionDrawn; zoom: number; size: { width: number; height: number }; preview: string }) {
  const { picture } = drawn;
  if (picture.dense || !picture.outline) return null;
  return (
    <svg class="rf-ants" data-ants="" width={size.width} height={size.height} style={{ '--rf-px': String(1 / zoom) }} aria-hidden="true">
      <g transform={preview}>
        <path class="rf-ants-under" d={picture.outline} />
        <path class="rf-ants-over" d={picture.outline} />
      </g>
    </svg>
  );
}
