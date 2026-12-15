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
    this.tell();
  }

  end(): void {
    this.now = null;
    this.tell();
  }

  /** The box as it stands now, before the turn: scaled about the middle and moved. */
  box(): Box | null {
    const t = this.now;
    if (!t) return null;
    const [cx, cy] = [(t.from.x0 + t.from.x1) / 2, (t.from.y0 + t.from.y1) / 2];
    const [hw, hh] = [((t.from.x1 - t.from.x0) / 2) * t.sx, ((t.from.y1 - t.from.y0) / 2) * t.sy];
    const [x0, x1] = [cx + t.dx - hw, cx + t.dx + hw].sort((a, b) => a - b) as [number, number];
    const [y0, y1] = [cy + t.dy - hh, cy + t.dy + hh].sort((a, b) => a - b) as [number, number];
    return { x0, y0, x1, y1 };
  }

  /** The command that does it. */
  line(): string {
    const t = this.now!;
    const [cx, cy] = [(t.from.x0 + t.from.x1) / 2, (t.from.y0 + t.from.y1) / 2];
    const n = (v: number) => (Math.round(v * 1000) / 1000).toString();
    return `raster.select.transform sx=${n(t.sx)} sy=${n(t.sy)} angle=${n(t.angle)} cx=${n(cx)} cy=${n(cy)} dx=${n(t.dx)} dy=${n(t.dy)}`;
  }

  /** The same as an SVG transform, in the document's pixels, so the ants follow the box as it is dragged. */
  svg(): string {
    const t = this.now;
    if (!t) return '';
    const [cx, cy] = [(t.from.x0 + t.from.x1) / 2, (t.from.y0 + t.from.y1) / 2];
    return `translate(${cx + t.dx} ${cy + t.dy}) rotate(${t.angle}) scale(${t.sx} ${t.sy}) translate(${-cx} ${-cy})`;
  }

  /** Drags side `side` of the box (moon glass's handle names) to the document's point `at`: the far side stays. */
  pull(side: string, at: { x: number; y: number }): void {
    const t = this.now;
    const box = this.box();
    if (!t || !box) return;
    let { x0, y0, x1, y1 } = box;
    if (side.includes('w')) x0 = at.x;
    if (side.includes('e')) x1 = at.x;
    if (side.includes('n')) y0 = at.y;
    if (side.includes('s')) y1 = at.y;
    const [fw, fh] = [t.from.x1 - t.from.x0, t.from.y1 - t.from.y0];
    // A side pulled past its opposite flips the box, as image editors do; a box never goes to nothing.
    const least = 1;
    t.sx = Math.abs(x1 - x0) < least ? Math.sign(t.sx) * (least / fw) : (x1 - x0) / fw;
    t.sy = Math.abs(y1 - y0) < least ? Math.sign(t.sy) * (least / fh) : (y1 - y0) / fh;
    t.dx = (x0 + x1) / 2 - (t.from.x0 + t.from.x1) / 2;
    t.dy = (y0 + y1) / 2 - (t.from.y0 + t.from.y1) / 2;
    this.tell();
  }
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
