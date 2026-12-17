// The page's side of the engine (host M1): starts the worker, sends it commands, strokes and the view, and hears its
// frames. The module is compiled once and handed to each worker the page starts: a file is opened in a new worker
// (`opening.ts`), which becomes the document's once it has opened. An export is written in the document's worker, its
// parts handed here as they are made; from the press until the file is written, no command, stroke or open is taken,
// and no export is pressed while a file is being opened (`files.tsx`).

import { DEADLINE_MS, Opening, STOP_AT_MS } from './opening.ts';
import type { OpenFaults, Outcome, Readable } from './opening.ts';
import type { ExportPlan, ExportReply, FrameStats, FromWorker, HandleInfo, Region, SelectionPicture, SessionState, ToWorker, ViewAsk } from './protocol.ts';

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

/** What an export came to: the reply, and the file's parts in order where it made one (none where it did not: the parts
 *  taken of a failed export are no file, and are let go). */
export interface Exported {
  reply: ExportReply;
  parts: ArrayBuffer[];
  ms: number;
  memory: number;
}

/** The sentence a command or a stroke is refused with while an export is being written. */
export const EXPORTING = 'An export is being written: nothing else is taken until the file is written.';

/** The sentence Export is refused with while a file is being opened. */
export const OPENING = 'A file is being opened: nothing is exported until it has opened or been stopped.';

/** Compiles the module at `wasm` once, for every worker the page starts. */
async function compiled(wasm: string): Promise<WebAssembly.Module> {
  try {
    return await WebAssembly.compileStreaming(fetch(wasm));
  } catch {
    // A server that does not say the file is WebAssembly: compiled from its bytes.
    try {
      return await WebAssembly.compile(await (await fetch(wasm)).arrayBuffer());
    } catch (error) {
      throw new Error(`The engine could not start: its module (${wasm}) could not be compiled: ${(error as Error).message}. Reload the page; if it goes on, the page was not built whole.`);
    }
  }
}

/** The engine in its worker. */
export class RfEngine {
  handles: HandleInfo[] = [];
  state: SessionState = { open: false, width: 0, height: 0, layers: [], active: null, selected: false, selection: null, stroking: false, undo: [], redo: [] };
  private worker: Worker;
  /** The module, compiled once, and how a worker is started. */
  readonly module: WebAssembly.Module;
  private script: string;
  private kept: number;
  private faults: boolean;
  /** How long an open may take, and when Stop is offered: lowered by a check (`?deadline=`, `?stopAt=`). */
  deadlineMs = DEADLINE_MS;
  stopAtMs = STOP_AT_MS;
  /** The document's name, as a sentence shows it: what an export's file is called. */
  name = 'picture';
  /** The open under way, and the last one settled. */
  opening: Opening | null = null;
  lastOpened: Outcome | null = null;
  lastOpenedAt = 0;
  /** For a check: opens begun, files whose bytes were asked for, answers dropped as late, reading workers alive, and
   *  documents opened (each a new worker). */
  opens = 0;
  reads = 0;
  dropped = 0;
  readers = 0;
  generation = 0;
  /** The document's worker's WebAssembly memory, as it last said: its high mark. */
  memory = 0;
  /** Whether an export is being written: from the press until the file is written. */
  exporting = false;
  /** A check's fault, heeded by a worker started with `?faults` alone: the part of that number not taken. */
  failPartAt: number | null = null;
  private view: ViewAsk | null = null;
  private planned = new Map<number, (plan: ExportPlan) => void>();
  private writing: { id: number; parts: ArrayBuffer[]; rows: (done: number, all: number) => void; done: (out: Exported) => void } | null = null;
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
    // Compiled before the worker is made: its listeners must be on it in the task that makes it, or a script that
    // does not load fails unheard while the module compiles.
    const module = await compiled(wasm);
    const engine = new RfEngine(new Worker(script, { type: 'module' }), module, script, kept, faults);
    await new Promise<void>((ready, failed) => {
      engine.worker.addEventListener('error', () => failed(new Error(`The engine could not start: its worker (${script}) did not load. Reload the page; if it goes on, the page was not built whole.`)), { once: true });
      engine.worker.addEventListener('message', function first(event: MessageEvent<FromWorker>) {
        if (event.data.kind === 'ready') {
          engine.handles = event.data.handles;
          engine.state = event.data.state;
          engine.memory = event.data.memory;
          engine.worker.removeEventListener('message', first);
          ready();
        } else if (event.data.kind === 'failed') {
          failed(new Error(event.data.why));
        }
      });
      engine.send({ kind: 'open', wasm: engine.module, kept, faults });
    });
    return engine;
  }

  private constructor(worker: Worker, module: WebAssembly.Module, script: string, kept: number, faults: boolean) {
    this.worker = worker;
    this.module = module;
    this.script = script;
    this.kept = kept;
    this.faults = faults;
    this.attach(worker);
  }

  private attach(worker: Worker): void {
    worker.addEventListener('message', this.hear);
    worker.addEventListener('error', this.failed);
  }

  // A trap the worker's own catch does not reach (its script, a stray task) ends it too.
  private failed = (event: ErrorEvent) => {
    event.preventDefault();
    this.die(`The engine stopped: ${event.message || 'its worker failed'}. Reload the page to start it again; what was not saved is lost.`);
  };

  private hear = (event: MessageEvent<FromWorker>) => {
    const said = event.data;
    if (said.kind === 'planned') {
      this.planned.get(said.id)?.(said.plan);
      this.planned.delete(said.id);
    } else if (said.kind === 'part' && this.writing?.id === said.id) {
      this.writing.parts[said.number] = said.bytes;
    } else if (said.kind === 'rows' && this.writing?.id === said.id) {
      this.writing.rows(said.done, said.all);
    } else if (said.kind === 'exported' && this.writing?.id === said.id) {
      const { parts, done } = this.writing;
      this.writing = null;
      this.memory = said.memory;
      // A file made is every part from 0; the parts of one not made are let go.
      const count = said.reply.parts ?? 0;
      const whole = said.reply.ok && parts.length === count && Array.from({ length: count }, (_, i) => parts[i]).every((one) => one instanceof ArrayBuffer);
      done({ reply: said.reply.ok && !whole ? { ok: false, said: 'The export failed, and no file was made: a part of it did not reach the page.' } : said.reply, parts: whole ? parts : [], ms: said.ms, memory: said.memory });
    } else if (said.kind === 'done' && said.dropped) {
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
  };

  /** Opens a file in a worker of its own: the document before stays until it has opened. A newer open stops one under
   *  way. Refused (`null`, nothing begun) while an export is being written, from its press until its file is written:
   *  the export is of the document it was pressed on. `faults` are heeded in a page started with `?faults` alone. */
  open(file: Readable, faults: OpenFaults = {}): Opening | null {
    if (this.exporting) return null;
    this.opening?.stop();
    const number = ++this.opens;
    const starts = { module: this.module, script: this.script, kept: this.kept, faults: this.faults, deadlineMs: this.deadlineMs, stopAtMs: this.stopAtMs };
    const opening = new Opening(number, file, starts, faults, {
      adopt: (worker, handles, state, name) => this.adopt(worker, handles, state, name),
      dropped: () => void (this.dropped += 1),
      read: () => void (this.reads += 1),
      workers: (by) => void (this.readers += by),
      changed: () => this.tell(),
    });
    this.opening = opening;
    void opening.settled.then((outcome) => {
      this.lastOpened = outcome;
      this.lastOpenedAt = performance.now();
      if (outcome.kind === 'opened' && outcome.memory !== null) this.memory = outcome.memory;
      if (this.opening === opening) this.opening = null;
      this.tell();
    });
    this.tell();
    return opening;
  }

  /** Makes `worker`, which has opened a file, the document's: the one before is ended, everything asked of it and not
   *  answered (commands, strokes, plans and an export) is refused, and the view is asked of the new one. */
  private adopt(worker: Worker, handles: HandleInfo[], state: SessionState, name: string): void {
    const old = this.worker;
    old.removeEventListener('message', this.hear);
    old.removeEventListener('error', this.failed);
    old.terminate();
    this.settleAsked('The document this was asked of is closed: another was opened.');
    this.worker = worker;
    this.attach(worker);
    this.readers -= 1;
    this.handles = handles.length ? handles : this.handles;
    this.state = state;
    this.name = name;
    this.selection = null;
    this.selectionAt = performance.now();
    this.doneAt = performance.now();
    this.dead = '';
    this.refused = '';
    this.generation += 1;
    if (this.view) this.send({ kind: 'view', view: this.view });
    for (const one of this.pictured) one();
    this.tell();
  }

  private tell(): void {
    for (const one of this.heard) one();
  }

  /** What `raster.document.export` with `line` would write, before anything is: for the panel. */
  exportPlan(line: string): Promise<ExportPlan> {
    if (this.dead) return Promise.resolve({ ok: false, said: this.dead });
    const id = this.next++;
    return new Promise((done) => {
      this.planned.set(id, done);
      this.send({ kind: 'export-plan', id, line });
    });
  }

  /** Writes the document as `line` asks, `rows` told each row done; the parts in order where a file was made. Call it
   *  with `exporting` set: nothing else is taken until it is done. `failAt` is a check's fault. */
  export(line: string, rows: (done: number, all: number) => void, failAt: number | null = null): Promise<Exported> {
    if (this.dead) return Promise.resolve({ reply: { ok: false, said: this.dead }, parts: [], ms: 0, memory: this.memory });
    const id = this.next++;
    return new Promise((done) => {
      this.writing = { id, parts: [], rows, done };
      this.send({ kind: 'export', id, line, failAt: failAt ?? this.failPartAt });
    });
  }

  /** A check's fault: every export after is held to `bytes`, in a page started with `?faults`. */
  holdExports(bytes: number): void {
    this.send({ kind: 'fault', at: 'most', bytes });
  }

  /** Refuses with `why` everything asked of the document's worker and not answered: commands and strokes, plans, and
   *  the export being written, which makes no file. Both ways a worker stops being the document's (`die`, `adopt`)
   *  settle them here, so that neither leaves one waiting for an answer that cannot come. */
  private settleAsked(why: string): void {
    for (const [, done] of this.waiting) done({ ok: false, said: why, changed: null, selection: false, ms: 0 });
    this.waiting.clear();
    for (const [, done] of this.planned) done({ ok: false, said: why });
    this.planned.clear();
    const writing = this.writing;
    this.writing = null;
    writing?.done({ reply: { ok: false, said: `The export failed, and no file was made: ${why}` }, parts: [], ms: 0, memory: this.memory });
  }

  /** The engine is gone: every command waiting, and every one after, is refused with `why`, and it is said. */
  private die(why: string): void {
    if (this.dead) return;
    this.dead = why;
    this.refused = why;
    this.settleAsked(why);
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
    // Nothing queues behind an export to land after it: it is refused at once.
    if (this.exporting) return Promise.resolve({ ok: false, said: EXPORTING, changed: null, selection: false, ms: 0 });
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
    if (this.dead || this.exporting) return;
    const words = new Float32Array(samples);
    this.worker.postMessage({ kind: 'stroke-to', stroke, samples: words, first, at } satisfies ToWorker, [words.buffer]);
  }

  /** Ends `stroke`: one undo step. Of one the engine did not take, nothing, and the answer says it was dropped. */
  strokeEnd(stroke: number): Promise<Done> {
    return this.asked((id) => ({ kind: 'stroke-end', id, stroke }));
  }

  /** The view the next frames are to show, or `null` once nothing shows them. */
  look(view: ViewAsk | null): void {
    this.view = view;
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
