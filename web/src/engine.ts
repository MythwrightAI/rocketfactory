// The page's side of the engine (host M1): starts the worker, sends it commands and the view, and hears its frames.

import type { FrameStats, FromWorker, HandleInfo, SessionState, ToWorker, ViewAsk } from './protocol.ts';

export interface Frame {
  view: ViewAsk;
  pixels: Uint8ClampedArray<ArrayBuffer>;
  stats: FrameStats;
  made: number;
  idle: boolean;
  makeMs: number;
  frameMs: number;
}

export interface Done {
  ok: boolean;
  said: string;
  changed: [number, number, number, number] | null;
  ms: number;
}

/** The engine in its worker. */
export class RfEngine {
  handles: HandleInfo[] = [];
  state: SessionState = { open: false, width: 0, height: 0, layers: [], undo: [], redo: [] };
  private worker: Worker;
  private next = 1;
  private waiting = new Map<number, (done: Done) => void>();
  private heard = new Set<() => void>();
  private framed = new Set<(frame: Frame) => void>();
  /** What the engine last refused of the view, said on the canvas's foot; empty once a frame comes. */
  refused = '';

  /** Starts the worker at `script`, which loads the module at `wasm`; resolves once it is ready. */
  static async start(script: string, wasm: string, kept = 256): Promise<RfEngine> {
    const engine = new RfEngine(new Worker(script, { type: 'module' }));
    await new Promise<void>((ready, failed) => {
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
      engine.send({ kind: 'open', wasm, kept });
    });
    return engine;
  }

  private constructor(worker: Worker) {
    this.worker = worker;
    worker.addEventListener('message', (event: MessageEvent<FromWorker>) => {
      const said = event.data;
      if (said.kind === 'done') {
        this.state = said.state;
        this.waiting.get(said.id)?.({ ok: said.ok, said: said.said, changed: said.changed, ms: said.ms });
        this.waiting.delete(said.id);
        for (const one of this.heard) one();
      } else if (said.kind === 'frame') {
        const frame = { view: said.view, pixels: new Uint8ClampedArray(said.pixels), stats: said.stats, made: said.made, idle: said.idle, makeMs: said.makeMs, frameMs: said.frameMs };
        this.refused = '';
        for (const one of this.framed) one(frame);
      } else if (said.kind === 'refused') {
        this.refused = said.said;
        for (const one of this.heard) one();
      }
    });
  }

  private send(message: ToWorker): void {
    this.worker.postMessage(message);
  }

  /** Runs a command: a handle's id and its parameters as `name=value` words. */
  command(line: string): Promise<Done> {
    const id = this.next++;
    return new Promise((done) => {
      this.waiting.set(id, done);
      this.send({ kind: 'command', id, line });
    });
  }

  /** The view the next frames are to show. */
  look(view: ViewAsk): void {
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

  /** Hears each frame. */
  onFrame(framed: (frame: Frame) => void): () => void {
    this.framed.add(framed);
    return () => void this.framed.delete(framed);
  }

  dispose(): void {
    this.worker.terminate();
  }
}
