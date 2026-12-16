// The page's side of the engine (host M1): starts the worker, sends it commands, strokes and the view, and hears its
// frames.

import type { FrameStats, FromWorker, HandleInfo, Region, SelectionPicture, SessionState, ToWorker, ViewAsk } from './protocol.ts';

/** The selection as the page draws it: its picture and cells, and what finding them took the worker. */
export interface SelectionDrawn {
  picture: SelectionPicture;
  cells: Uint8Array;
  ms: number;
}

export interface Frame {
  view: ViewAsk;
  pixels: Uint8ClampedArray<ArrayBuffer>;
  stats: FrameStats;
  made: number;
  idle: boolean;
  makeMs: number;
  frameMs: number;
  strokeAt: number | null;
  strokeFirst: number | null;
  laidMs: number;
}

export interface Done {
  /** The end of a stroke the engine had not accepted: it did nothing, and nobody is told. */
  dropped?: boolean;
  ok: boolean;
  said: string;
  changed: Region | null;
  selection: boolean;
  ms: number;
}

/** The engine in its worker. */
export class RfEngine {
  handles: HandleInfo[] = [];
  state: SessionState = { open: false, width: 0, height: 0, layers: [], active: null, selected: false, selection: null, stroking: false, undo: [], redo: [] };
  private worker: Worker;
  private next = 1;
  private nextStroke = 1;
  private waiting = new Map<number, (done: Done) => void>();
  private heard = new Set<() => void>();
  private framed = new Set<(frame: Frame) => void>();
  private pictured = new Set<() => void>();
  /** What the engine last refused (a view past its limits, a stroke's samples), said on the canvas's foot; empty once
   *  a frame comes. */
  refused = '';
  /** Why the engine is gone, once it is: every command after is refused with it. */
  dead = '';
  /** When the last command was answered: a frame that came before it may not show what it did. */
  doneAt = 0;
  /** What the engine said last, done or refused. */
  lastSaid = '';
  /** The selection as the page draws it, `null` with none, and when it came. */
  selection: SelectionDrawn | null = null;
  selectionAt = 0;

  /** Starts the worker at `script`, which loads the module at `wasm`; resolves once it is ready, and fails in a
   *  sentence where the worker cannot start. `faults` lets a check ask the worker for a fault. */
  static async start(script: string, wasm: string, kept = 256, faults = false): Promise<RfEngine> {
    const engine = new RfEngine(new Worker(script, { type: 'module' }));
    await new Promise<void>((ready, failed) => {
      engine.worker.addEventListener('error', () => failed(new Error(`The engine could not start: its worker (${script}) did not load. Reload the page; if it goes on, the page was not built whole.`)), { once: true });
      engine.worker.addEventListener('message', function first(event: MessageEvent<FromWorker>) {
        if (event.data.kind === 'ready') {
          engine.handles = event.data.handles;
          engine.state = event.data.state;
          engine.worker.removeEventListener('message', first);
          ready();
        } else if (event.data.kind === 'failed') {
          failed(new Error(event.data.why));
        }
      });
      engine.send({ kind: 'open', wasm, kept, faults });
    });
    return engine;
  }

  private constructor(worker: Worker) {
    this.worker = worker;
    worker.addEventListener('message', (event: MessageEvent<FromWorker>) => {
      const said = event.data;
      if (said.kind === 'done' && said.dropped) {
        this.waiting.get(said.id)?.({ dropped: true, ok: false, said: '', changed: null, selection: false, ms: 0 });
        this.waiting.delete(said.id);
      } else if (said.kind === 'done') {
        this.doneAt = performance.now();
        this.state = said.state;
        this.lastSaid = said.said;
        this.waiting.get(said.id)?.({ ok: said.ok, said: said.said, changed: said.changed, selection: said.selection, ms: said.ms });
        this.waiting.delete(said.id);
        for (const one of this.heard) one();
      } else if (said.kind === 'frame') {
        const frame = { view: said.view, pixels: new Uint8ClampedArray(said.pixels), stats: said.stats, made: said.made, idle: said.idle, makeMs: said.makeMs, frameMs: said.frameMs, strokeAt: said.strokeAt, strokeFirst: said.strokeFirst, laidMs: said.laidMs };
        this.refused = '';
        for (const one of this.framed) one(frame);
      } else if (said.kind === 'selection') {
        this.selection = said.picture ? { picture: said.picture, cells: new Uint8Array(said.cells), ms: said.ms } : null;
        this.selectionAt = performance.now();
        for (const one of this.pictured) one();
        for (const one of this.heard) one();
      } else if (said.kind === 'refused') {
        this.refused = said.said;
        for (const one of this.heard) one();
      } else if (said.kind === 'dead') {
        this.die(said.why);
      }
    });
    // A trap the worker's own catch does not reach (its script, a stray task) ends it too.
    worker.addEventListener('error', (event) => {
      event.preventDefault();
      this.die(`The engine stopped: ${event.message || 'its worker failed'}. Reload the page to start it again; what was not saved is lost.`);
    });
  }

  /** The engine is gone: every command waiting, and every one after, is refused with `why`, and it is said. */
  private die(why: string): void {
    if (this.dead) return;
    this.dead = why;
    this.refused = why;
    for (const [, done] of this.waiting) done({ ok: false, said: why, changed: null, selection: false, ms: 0 });
    this.waiting.clear();
    this.worker.terminate();
    for (const one of this.heard) one();
  }

  /** Asks the worker for a fault, where it was started with `faults`: a check of what the page does then. */
  fault(at: 'command' | 'work'): void {
    this.send({ kind: 'fault', at });
  }

  private send(message: ToWorker): void {
    if (this.dead) return;
    this.worker.postMessage(message);
  }

  private asked(make: (id: number) => ToWorker): Promise<Done> {
    if (this.dead) return Promise.resolve({ ok: false, said: this.dead, changed: null, selection: false, ms: 0 });
    const id = this.next++;
    return new Promise((done) => {
      this.waiting.set(id, done);
      this.send(make(id));
    });
  }

  /** Runs a command: a handle's id and its parameters as `name=value` words. */
  command(line: string): Promise<Done> {
    return this.asked((id) => ({ kind: 'command', id, line }));
  }

  /** Begins a stroke of a brush: its handle's id and its parameters as `name=value` words. The stroke's number, which
   *  its samples and its end are given with, is known at once; whether the engine took it, once it answers. */
  strokeBegin(line: string): { stroke: number; done: Promise<Done> } {
    const stroke = this.nextStroke++;
    return { stroke, done: this.asked((id) => ({ kind: 'stroke-begin', id, stroke, line })) };
  }

  /** `stroke`'s pointer samples since the last, six numbers each; `first` and `at` the page's times of the oldest and
   *  the newest. */
  strokeTo(stroke: number, samples: number[], first: number, at: number): void {
    if (this.dead) return;
    const words = new Float32Array(samples);
    this.worker.postMessage({ kind: 'stroke-to', stroke, samples: words, first, at } satisfies ToWorker, [words.buffer]);
  }

  /** Ends `stroke`: one undo step. Of one the engine did not take, nothing, and the answer says it was dropped. */
  strokeEnd(stroke: number): Promise<Done> {
    return this.asked((id) => ({ kind: 'stroke-end', id, stroke }));
  }

  /** The view the next frames are to show, or `null` once nothing shows them. */
  look(view: ViewAsk | null): void {
    this.send({ kind: 'view', view });
  }

  /** Says the last frame was drawn: the worker may hand over the next. */
  shown(): void {
    this.send({ kind: 'shown' });
  }

  /** Hears the session change. */
  listen(heard: () => void): () => void {
    this.heard.add(heard);
    return () => void this.heard.delete(heard);
  }

  /** Hears each change of the selection, a command's, an undo's or a redo's, as the worker hands its picture over:
   *  once a change, just after the answer to the command that made it (`doneAt`). */
  onSelection(heard: () => void): () => void {
    this.pictured.add(heard);
    return () => void this.pictured.delete(heard);
  }

  /** Hears each frame. */
  onFrame(framed: (frame: Frame) => void): () => void {
    this.framed.add(framed);
    return () => void this.framed.delete(framed);
  }

  dispose(): void {
    this.worker.terminate();
  }
}
