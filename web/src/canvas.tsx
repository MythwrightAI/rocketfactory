// The canvas (host M1): the surface adapter moon glass's image-editor template shows. One canvas on its own device
// ladder (WebGPU, WebGL2, the 2D canvas: moon glass's `gpuSurface`), the worker's frames shown on it with the present
// shader, moon glass's gestures and keys to pan and zoom it (`navigate`), and the kit's marks (`CanvasMarks`) drawn
// over it on a plane that follows the view. The view is moon glass's: a content point and a scale in the canvas's CSS
// pixels; the worker is asked for frames in the canvas's own pixels. The photo editor's tools hear the pointer on it
// (`tools.ts`), and the selection's bounds, and the marquee's box or the lasso's path while dragged, are marks too.

import { useEffect, useRef, useState } from 'preact/hooks';
import type { MoonGlass } from 'moonglass/src/core/app.ts';
import type { View2D } from 'moonglass/src/core/navigate.ts';
import { panBy, zoomAbout } from 'moonglass/src/core/navigate.ts';
import { fitInRoom } from 'moonglass/src/core/room.ts';
import { chooseTier } from 'moonglass/src/core/tiers.ts';
import { gpuSurface } from 'moonglass/src/gpu/index.ts';
import type { Device, Texture } from 'moonglass/src/gpu/index.ts';
import { navigate, roomOf } from 'moonglass/src/nav/index.ts';
import { CanvasMarks } from 'moonglass/src/preact/index.ts';
import type { Frame, RfEngine } from './engine.ts';
import { present } from './present.ts';
import type { ViewAsk } from './protocol.ts';
import { attachTools } from './tools.ts';
import type { Drag, Settings } from './tools.ts';

/** The least and most a CSS pixel may show of the document: a 64th of a pixel up to 32 pixels. */
const LIMITS = { min: 1 / 64, max: 32 };

/** What the page's checks read: the frames shown, each with when and what it showed. */
export interface Shown {
  at: number;
  sharp: boolean;
  coarser: number;
  blank: number;
  stood_in: number;
  made: number;
  idle: boolean;
  makeMs: number;
  frameMs: number;
  scale: number;
}

export const shownFrames: Shown[] = [];

/** How many of the canvas's frames the GPU may have unfinished before no more are drawn: past it, each would only wait
 *  behind the last, and a GPU that is behind would fall further behind with every frame asked of it. */
const MOST_AHEAD = 2;

/** What came of the animation frames the canvas was asked to draw in: drawn, or held because the GPU was behind. An
 *  animation frame that was held is on time and shows nothing new, so the measure says both. */
export const canvasFrames = { drawn: 0, held: 0 };

/** A stroke's latency: the page's time of the oldest pointer sample a frame was the first to show, when that frame was
 *  put on the canvas (the animation frame that drew it), and what laying the samples and making the tiles again took
 *  the worker. */
export interface StrokeShown {
  sampled: number;
  drawn: number;
  laidMs: number;
}

export const strokesShown: StrokeShown[] = [];

export interface CanvasStatus {
  zoom: number;
  rung: string;
  sharp: boolean;
  coarser: number;
  kept: number;
}

export function CanvasView({ app, engine, settings, say }: { app: MoonGlass; engine: RfEngine; settings: Settings; say: (text: string) => void }) {
  const holder = useRef<HTMLDivElement>(null);
  const [status, setStatus] = useState<CanvasStatus>({ zoom: 1, rung: 'opening graphics…', sharp: false, coarser: 0, kept: 0 });
  const [plane, setPlane] = useState<View2D>({ x: 0, y: 0, scale: 1 });
  const [size, setSize] = useState({ width: engine.state.width, height: engine.state.height });
  const [selection, setSelection] = useState(engine.state.selection);
  const [drag, setDrag] = useState<Drag>(null);

  useEffect(() => {
    const into = holder.current!;
    let view: View2D = { x: 0, y: 0, scale: 0.1 };
    let css = { width: 1, height: 1 };
    let fitted = false;
    let device: Device | null = null;
    let texture: Texture | null = null;
    let empty: Texture | null = null;
    /** A frame to put on the canvas, `again` where it was shown before (a device made again) and is not acknowledged. */
    let pending: (Frame & { again?: boolean }) | null = null;
    let shown: (Frame & { again?: boolean }) | null = null;
    let asked = '';
    let invalidate = () => {};
    const ground = (): [number, number, number] => {
      const said = getComputedStyle(document.documentElement).getPropertyValue('--mg-bg-2').trim() || '#1a1d27';
      const hex = /^#([0-9a-f]{6})$/i.exec(said);
      if (!hex) return [0.1, 0.11, 0.15];
      const n = Number.parseInt(hex[1]!, 16);
      return [(n >> 16) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255];
    };
    const look = (next: View2D) => {
      view = next;
      setPlane(view);
      invalidate();
    };
    const fit = () => {
      const { width, height } = engine.state;
      if (width && height) look(fitInRoom({ x: 0, y: 0, width, height }, roomOf(into), 36, LIMITS));
    };
    const middle = () => {
      const room = roomOf(into);
      return { x: room.x + room.width / 2, y: room.y + room.height / 2 };
    };

    const mount = gpuSurface(
      {
        frames: app.frames,
        tier: (rung) => chooseTier({ path: rung, reducedMotion: false }),
        ask: { shaders: [present] },
        leastDetail: 1,
        build(made) {
          device = made;
          texture = null;
          // A device made again (the last one lost) draws the last frame again at once, and asks for the view again.
          if (shown && !pending) pending = { ...shown, again: true };
          asked = '';
          empty = made.texture(new ImageData(1, 1));
          setStatus((now) => ({ ...now, rung: made.name }));
          return {
            draw(width, height) {
              const k = width / Math.max(1, css.width);
              const ask: ViewAsk = { x: view.x, y: view.y, scale: 1 / (view.scale * k), width, height };
              const said = JSON.stringify(ask);
              if (said !== asked) {
                asked = said;
                engine.look(ask);
              }
              // The GPU is behind: nothing is drawn now, and the view as it then stands is, once it has caught up.
              if (made.inFlight() >= MOST_AHEAD) {
                canvasFrames.held += 1;
                requestAnimationFrame(() => invalidate());
                return;
              }
              if (pending) {
                const image = new ImageData(pending.pixels, pending.view.width, pending.view.height);
                if (texture && texture.width === image.width && texture.height === image.height) texture.update(image);
                else {
                  texture?.dispose();
                  texture = made.texture(image);
                }
                const again = pending.again;
                shown = { ...pending, again: false };
                pending = null;
                if (!again) engine.shown();
                if (shown.strokeFirst !== null) strokesShown.push({ sampled: shown.strokeFirst, drawn: performance.now(), laidMs: shown.laidMs });
              }
              const g = ground();
              let uniforms = [2, 2, 1, 1, g[0], g[1], g[2], 1];
              if (shown) {
                const f = shown.view;
                const [fw, fh] = [f.width, f.height];
                uniforms = [(ask.x - f.x) / f.scale / fw, (ask.y - f.y) / f.scale / fh, (ask.scale * width) / f.scale / fw, (ask.scale * height) / f.scale / fh, g[0], g[1], g[2], 1];
              }
              made.pass(present, { into: 'screen', inputs: [shown && texture ? texture : empty!], uniforms, sampler: nearest(made) });
              made.fence();
              canvasFrames.drawn += 1;
            },
            dispose() {
              texture?.dispose();
              empty?.dispose();
              texture = null;
              device = null;
            },
          };
        },
        report(made, why) {
          setStatus((now) => ({ ...now, rung: made ? made.name : why }));
        },
      },
      (handle) => (invalidate = handle ? handle.invalidate : () => {}),
    );
    const surface = mount(into);
    const samplers = new WeakMap<Device, ReturnType<Device['sampler']>>();
    const nearest = (made: Device) => {
      let one = samplers.get(made);
      if (!one) samplers.set(made, (one = made.sampler({ filter: 'nearest', wrap: 'clamp' })));
      return one;
    };

    let cameAt = -1;
    const unframe = engine.onFrame((frame) => {
      pending = frame;
      cameAt = performance.now();
      shownFrames.push({ at: performance.now(), sharp: frame.stats.sharp, coarser: frame.stats.coarser, blank: frame.stats.blank, stood_in: frame.stats.stood_in, made: frame.made, idle: frame.idle, makeMs: frame.makeMs, frameMs: frame.frameMs, scale: frame.view.scale });
      setStatus((now) => ({ ...now, sharp: frame.stats.sharp, kept: frame.stats.kept, coarser: frame.stats.coarser }));
      invalidate();
    });
    const unhear = engine.listen(() => {
      setStatus((now) => ({ ...now }));
      setSize({ width: engine.state.width, height: engine.state.height });
      setSelection(engine.state.selection);
      if (!fitted && engine.state.open) {
        fitted = true;
        fit();
      }
      invalidate();
    });
    const unnav = navigate(app, into, {
      zoomBy: (factor, at) => look(zoomAbout(view, factor, at ?? middle(), LIMITS)),
      panBy: (dx, dy) => look(panBy(view, dx, dy)),
      fit,
      actualSize: () => look(zoomAbout(view, 1 / view.scale, middle(), LIMITS)),
    }, { leftPans: false });
    const untool = attachTools({ app, element: into, engine, settings, view: () => view, panBy: (dx, dy) => look(panBy(view, dx, dy)), drag: setDrag, say });
    const watch = new ResizeObserver(([entry]) => {
      if (!entry || entry.contentRect.width <= 0 || entry.contentRect.height <= 0) return;
      css = { width: entry.contentRect.width, height: entry.contentRect.height };
      surface.resize(css.width, css.height, window.devicePixelRatio || 1);
      if (!fitted && engine.state.open) {
        fitted = true;
        fit();
      }
    });
    watch.observe(into);
    // Whether the last frame is of the view as it stands and of the document as the last command left it, and is sharp
    // (or as sharp as what is kept allows): for a check, which must not take a frame of a moment ago for one of now.
    const settled = () => {
      const last = pending ?? shown;
      if (!last || css.width <= 1 || cameAt <= engine.doneAt) return false;
      const k = last.view.width / css.width;
      const now = [view.x, view.y, 1 / (view.scale * k)];
      const was = [last.view.x, last.view.y, last.view.scale];
      return now.every((v, i) => Math.abs(v - was[i]!) < 1e-6 * Math.max(1, Math.abs(v))) && (last.stats.sharp || (last.stats.coarser > 0 && last.stats.blank === 0 && last.idle));
    };
    (window as unknown as Record<string, unknown>).rocketfactoryView = { get: () => view, set: look, fit, settled, device: () => device };
    return () => {
      // Nothing shows frames now: the worker stops making them, and waits for none to be drawn.
      engine.look(null);
      watch.disconnect();
      unnav();
      untool();
      unhear();
      unframe();
      surface.dispose();
    };
  }, []);

  const marks = selection
    ? [{ id: 'selection', box: { x: selection[0], y: selection[1], width: selection[2] - selection[0], height: selection[3] - selection[1] }, name: `Selection ${selection[2] - selection[0]} × ${selection[3] - selection[1]}` }]
    : size.width
      ? [{ id: 'document', box: { x: 0, y: 0, width: size.width, height: size.height }, name: `${size.width} × ${size.height}` }]
      : [];
  const dragged = drag?.kind === 'marquee' ? { box: { x: drag.x0, y: drag.y0, width: drag.x1 - drag.x0, height: drag.y1 - drag.y0 }, name: `${drag.ellipse ? 'Ellipse' : 'Box'} ${Math.round(drag.x1 - drag.x0)} × ${Math.round(drag.y1 - drag.y0)}` } : null;
  const path = drag?.kind === 'lasso' ? drag.points.map((p) => `${p.x},${p.y}`).join(' ') : '';
  return (
    <div class="ic rf-canvas">
      <div class="ic-host" ref={holder} aria-label="Canvas: the document" role="img" />
      <div class="rf-marks" aria-hidden="true">
        <div class="rf-plane" style={{ transform: `translate(${-plane.x * plane.scale}px, ${-plane.y * plane.scale}px) scale(${plane.scale})`, transformOrigin: '0 0' }}>
          <CanvasMarks zoom={plane.scale} selected={marks} hover={dragged} handles={false}>
            {/* Nothing, not an empty text: that would be written again at every render. */}
            {path ? (
              <svg class="rf-lasso" width={size.width} height={size.height} aria-hidden="true">
                <polyline points={path} style={{ strokeWidth: `${1 / plane.scale}px` }} />
              </svg>
            ) : null}
          </CanvasMarks>
        </div>
      </div>
      <div class="ic-status">
        <span data-zoom>{Math.round(plane.scale * 100)}%</span>
        <span>
          {size.width} × {size.height} px
        </span>
        {engine.refused ? (
          <span data-refused>{engine.refused}</span>
        ) : (
          <span data-sharp={String(status.sharp)}>{status.sharp ? 'sharp' : status.coarser ? `drawn ${status.coarser === 1 ? 'a level' : `${status.coarser} levels`} coarser: more than ${status.kept} tiles kept` : 'making tiles…'}</span>
        )}
        {engine.state.selected && !engine.state.selection && <span data-selected-nothing>a selection stands with nothing of the picture in it: Ctrl+D lets it go</span>}
        <span data-rung>{status.rung}</span>
        <span>{status.kept} tiles kept</span>
      </div>
    </div>
  );
}
