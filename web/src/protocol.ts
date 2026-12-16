// What the page and the engine's worker say to each other (host M1, decision 0024): commands go in as data, each a
// handle's id and its parameters, and frames come out as pixels. Plain objects, posted; a frame's pixels are handed
// over (transferred), never copied twice.

/** A part of the document shown: its top-left corner in the document's pixels, how many of them a frame pixel
 *  spans, and the frame's size in its own pixels. */
export interface ViewAsk {
  x: number;
  y: number;
  scale: number;
  width: number;
  height: number;
}

/** What a frame showed: tiles from their own level, from a coarser one, as nothing, and tiles kept. */
export interface FrameStats {
  own: number;
  stood_in: number;
  blank: number;
  sharp: boolean;
  /** Levels coarser than the view's its tiles are made at, where the view's own would be more than are kept. */
  coarser: number;
  kept: number;
}

/** A region of the document: `[x0, y0, x1, y1]`, in its pixels. */
export type Region = [number, number, number, number];

/** Levels of one channel: input black, input white, gamma, output black, output white. */
export type LevelsChannel = [number, number, number, number, number];

/** An adjustment layer's parameters, by channel where it has them (`rgb` the master over all three). */
export type AdjustState =
  | { kind: 'levels'; rgb: LevelsChannel; r: LevelsChannel; g: LevelsChannel; b: LevelsChannel }
  | { kind: 'curves'; rgb: [number, number][]; r: [number, number][]; g: [number, number][]; b: [number, number][] }
  | { kind: 'hue-saturation'; hue: number; saturation: number; lightness: number };

/** An entry of the document as the session says it: its kind, how it blends, and an adjustment layer's parameters. */
export interface LayerState {
  id: number;
  name: string;
  kind: 'pixel' | 'adjustment' | 'group';
  blend: string;
  opacity: number;
  visible: boolean;
  mask: boolean;
  adjust?: AdjustState;
}

/** The session as the worker says it: the document's size, its layers top first, the layer strokes paint, the bounds
 *  of what is selected, whether a stroke is being drawn, undo's and redo's steps. */
export interface SessionState {
  open: boolean;
  width: number;
  height: number;
  layers: LayerState[];
  active: number | null;
  /** Whether a selection stands, and the bounds of what of the document it selects (`null` where none of it). */
  selected: boolean;
  selection: Region | null;
  stroking: boolean;
  undo: string[];
  redo: string[];
}

/** The selection as the page draws it (card rocketfactory-50): a grid over `rect` of cells `step` pixels a side, how
 *  much of each is selected handed beside it as bytes, and its edge as an SVG path in the document's pixels. */
export interface SelectionPicture {
  rect: Region;
  step: number;
  width: number;
  height: number;
  /** How much of everything outside `rect` is selected: 0 or 255. */
  background: number;
  outline: string;
  outline_step: number;
  /** Whether the edge had too many runs to draw even on coarse cells. */
  dense: boolean;
}

/** A handle of the manifest (docs/spec.md, How agents see the handles), as much of it as the page reads. */
export interface HandleInfo {
  id: string;
  kind: string;
  title: string;
  summary: string;
  /** A choice's words (`of`), and a scalar's range and step, as the manifest gives them. */
  params: { name: string; label: string; type: string; default: unknown; of?: string[]; min?: number; max?: number; step?: number }[];
}

export type ToWorker =
  /** `faults`: whether a check may ask for a fault (`fault`), to see what the page does with a worker that traps. */
  | { kind: 'open'; wasm: string; kept: number; faults: boolean }
  | { kind: 'fault'; at: 'command' | 'work' }
  | { kind: 'command'; id: number; line: string }
  /** `stroke` is the stroke's own number, apart from the request's `id`: the worker takes samples and an end only for
   *  the stroke it accepted, so what follows a refused or an abandoned one reaches no other. */
  | { kind: 'stroke-begin'; id: number; stroke: number; line: string }
  /** Pointer samples, six numbers each (x, y, pressure, tilt across, tilt down, time); `first` and `at`
   *  the page's times of the oldest and the newest, which the frame that first shows them carries back. Those of a
   *  stroke not accepted are dropped without a word. */
  | { kind: 'stroke-to'; stroke: number; samples: Float32Array<ArrayBuffer>; first: number; at: number }
  | { kind: 'stroke-end'; id: number; stroke: number }
  /** The view frames are to show; `null` once nothing shows them (the canvas closed): the worker stops. */
  | { kind: 'view'; view: ViewAsk | null }
  | { kind: 'shown' };

export type FromWorker =
  | { kind: 'ready'; handles: HandleInfo[]; state: SessionState }
  | { kind: 'failed'; why: string }
  /** The engine trapped: it is gone, and every command after is refused. */
  | { kind: 'dead'; why: string }
  /** `dropped`: the end of a stroke that was not accepted. It did nothing and is nobody's news; it is answered so that
   *  what waits for it does not wait for good. */
  | { kind: 'done'; id: number; dropped?: boolean; ok: boolean; said: string; changed: Region | null; selection: boolean; state: SessionState; ms: number }
  /** What the engine refused, said once on the canvas's foot: a view past its limits, or a stroke's samples (the
   *  stroke goes on without them). */
  | { kind: 'refused'; said: string }
  /** The selection changed: how to draw it, its cells, or `null` with none selected. */
  | { kind: 'selection'; picture: SelectionPicture | null; cells: ArrayBuffer; ms: number }
  /** A frame; `idle` once nothing is left to make for its view (it is sharp, or as sharp as what is kept allows);
   *  `strokeAt` the page's time of the newest pointer sample it is the first to show, `laidMs` what laying and making
   *  it again took the worker. */
  | { kind: 'frame'; view: ViewAsk; pixels: ArrayBuffer; stats: FrameStats; made: number; makeMs: number; frameMs: number; idle: boolean; strokeAt: number | null; strokeFirst: number | null; laidMs: number };
