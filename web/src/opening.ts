// A file opened in a worker of its own (card rocketfactory-91, the open-and-export design, version three): the page
// starts a new worker for each open, given the module it compiled once, hands it the file's bytes, and the document
// open before stays in its own worker until the new one has opened. An open settles once, as exactly one of seven
// outcomes, each said in a sentence:
//
// - opened: the new worker is the document's, and the old one is ended;
// - over the cap: a file past 520 MiB, refused from its size before a byte of it is read;
// - the browser cannot read it: its bytes refused by the browser;
// - refused by its reader: the reader's own sentence (not a picture this reads, past a limit, a kind not read yet);
// - the reading worker failed: its engine did not start, or stopped inside the read (a WebAssembly trap);
// - past the deadline: 60 s from the moment the picker gave the file, whatever it was waiting for;
// - stopped: by the person, offered from 5 s, or by a newer open.
//
// The reading worker is ended in every outcome but opened. An answer that comes after its open has settled is dropped,
// by its number: it never replaces the document. "What was open before is as it was" holds while the page lives: both
// workers live in the tab's one process, and a browser that ends it ends the old document too (a dead page says
// nothing, so the sentence is never false when shown). What two workers come to at once is not measured: it is an
// assumption, by arithmetic, until it is measured outside the lanes.

import type { FromWorker, HandleInfo, ReadFaults, SessionState, ToWorker } from './protocol.ts';

export const MIB = 1 << 20;

/** The most bytes a file may be to be opened here: the worker's `FILE_CAP` (crates/wasm/src/opening.rs). */
export const FILE_CAP = 520 * MIB;

/** How long an open may take from the moment the picker gave the file, and when Stop is offered, in milliseconds. */
export const DEADLINE_MS = 60_000;
export const STOP_AT_MS = 5_000;

/** The most characters of a name shown: as the session's `shown_name`. */
const MOST_NAME = 200;

export type OutcomeKind = 'opened' | 'over the cap' | 'unreadable' | 'refused' | 'failed' | 'deadline' | 'stopped';

/** How an open ended: its kind, its sentence, and what it took from the moment the file was given. */
export interface Outcome {
  kind: OutcomeKind;
  said: string;
  number: number;
  name: string;
  ms: number;
  /** The reading worker's WebAssembly memory once it answered, where it did: its high mark. */
  memory: number | null;
  /** What the read itself took in the worker, where it answered. */
  readMs: number | null;
}

/** A file as the picker gives it: its name, and its contents, asked for once the open has begun. */
export interface Readable {
  name: string;
  blob(): Promise<{ size: number; arrayBuffer(): Promise<ArrayBuffer> }>;
}

/** What a check may ask of an open, in a page started with `?faults` alone: the read's faults, a reading worker started
 *  from another script, and a stopped worker kept, so that its late answer comes and is seen to be dropped. */
export interface OpenFaults extends ReadFaults {
  script?: string;
  keep?: boolean;
}

/** How a reading worker is started, and the open's deadline and Stop's offer. */
export interface Starts {
  module: WebAssembly.Module;
  script: string;
  kept: number;
  faults: boolean;
  deadlineMs: number;
  stopAtMs: number;
}

/** What an open tells the engine: a worker that opened its file, each answer dropped, each file's bytes asked for, and
 *  any change to be shown. */
export interface Told {
  adopt(worker: Worker, handles: HandleInfo[], state: SessionState, name: string): void;
  dropped(): void;
  read(): void;
  workers(by: number): void;
  changed(): void;
}

/** A name as a sentence shows it: control characters and marks that set which way text runs dropped, and cut to 200
 *  characters, as the session's `shown_name` does. */
export function shownName(name: string): string {
  return [...name].filter((c) => !/[\p{Cc}\u202A-\u202E\u2066-\u2069\u200E\u200F\u061C]/u.test(c)).slice(0, MOST_NAME).join('');
}

/** Bytes as a sentence says them: whole mebibytes, or to a tenth where not whole. */
export function mib(bytes: number): string {
  const n = bytes / MIB;
  return `${Number.isInteger(n) ? n : n.toFixed(1)} MiB`;
}

/** One open, from the moment the picker gave the file until it settles. */
export class Opening {
  readonly began = performance.now();
  readonly name: string;
  /** Whether Stop is offered: from `stopAtMs` after the file was given, until it settles. */
  stopOffered = false;
  outcome: Outcome | null = null;
  readonly settled: Promise<Outcome>;
  private resolve!: (outcome: Outcome) => void;
  private timers: ReturnType<typeof setTimeout>[] = [];
  private worker: Worker | null = null;

  constructor(
    readonly number: number,
    private file: Readable,
    private starts: Starts,
    private asked: OpenFaults,
    private told: Told,
  ) {
    this.name = shownName(file.name);
    this.settled = new Promise((resolve) => (this.resolve = resolve));
    this.timers.push(
      setTimeout(() => this.settle('deadline', `${this.name} took longer than ${starts.deadlineMs / 1000} s to read and was let go. What was open before is as it was.`), starts.deadlineMs),
      setTimeout(() => {
        this.stopOffered = true;
        told.changed();
      }, starts.stopAtMs),
    );
    void this.run();
  }

  /** Stops the open: its worker is ended, and the document before stays. */
  stop(): void {
    this.settle('stopped', `Opening ${this.name} was stopped.`);
  }

  private async run(): Promise<void> {
    const faults = this.starts.faults ? this.asked : {};
    let given: { size: number; arrayBuffer(): Promise<ArrayBuffer> };
    try {
      given = await this.file.blob();
    } catch (error) {
      return this.settle('unreadable', this.unreadable(error));
    }
    if (this.outcome) return;
    if (given.size > FILE_CAP) return this.settle('over the cap', `${this.name} is ${mib(given.size)}, more than the ${mib(FILE_CAP)} a file may be here.`);
    this.told.read();
    let bytes: ArrayBuffer | null = null;
    let ready: HandleInfo[] | null = null;
    const worker = new Worker(faults.script ?? this.starts.script, { type: 'module' });
    this.worker = worker;
    this.told.workers(1);
    const send = () => {
      if (this.outcome || !bytes || !ready) return;
      const message: ToWorker = { kind: 'read', number: this.number, bytes, name: this.file.name, trap: !!faults.trap, hold: faults.hold ?? 0 };
      worker.postMessage(message, [bytes]);
      bytes = null;
    };
    worker.addEventListener('error', (event) => {
      event.preventDefault();
      this.settle('failed', ready ? this.trapped() : this.notStarted());
    });
    worker.addEventListener('message', (event: MessageEvent<FromWorker>) => {
      const said = event.data;
      if (said.kind === 'ready') {
        ready = said.handles;
        send();
      } else if (said.kind === 'failed') {
        this.settle('failed', this.notStarted());
      } else if (said.kind === 'opened' || said.kind === 'unread') {
        // An answer to an open already settled (stopped, past its deadline, or a newer one begun) never replaces the
        // document: it is dropped, and the worker that gave it ended.
        if (this.outcome || said.number !== this.number) {
          this.told.dropped();
          this.end(worker);
          return;
        }
        const took = { memory: said.memory, readMs: said.ms };
        if (said.kind === 'opened') {
          this.worker = null;
          this.told.adopt(worker, ready ?? [], said.state, this.name);
          this.settle('opened', said.said, took);
        } else this.settle(said.trapped ? 'failed' : 'refused', said.trapped ? this.trapped() : said.said, took);
      } else if (said.kind === 'dead') {
        this.settle('failed', this.trapped());
      }
    });
    worker.postMessage({ kind: 'open', wasm: this.starts.module, kept: this.starts.kept, faults: this.starts.faults, silent: !!faults.silent } satisfies ToWorker);
    try {
      bytes = await given.arrayBuffer();
    } catch (error) {
      return this.settle('unreadable', this.unreadable(error));
    }
    send();
  }

  private unreadable(error: unknown): string {
    const words = ((error as Error)?.message || String(error)).replace(/[.\s]+$/, '');
    return `${this.name} could not be read from this computer: ${words}.`;
  }

  private notStarted(): string {
    return `${this.name} could not be opened: the engine to read it did not start. What was open before is as it was.`;
  }

  private trapped(): string {
    return `${this.name} could not be opened: reading it stopped the engine. What was open before is as it was.`;
  }

  private end(worker: Worker): void {
    worker.terminate();
    this.told.workers(-1);
  }

  /** Settles the open once, as `kind`: its timers cleared, and its worker ended unless it opened (or a check keeps a
   *  stopped one, to see its late answer dropped). */
  private settle(kind: OutcomeKind, said: string, took: { memory: number; readMs: number } | null = null): void {
    if (this.outcome) return;
    for (const timer of this.timers) clearTimeout(timer);
    this.stopOffered = false;
    this.outcome = { kind, said, number: this.number, name: this.name, ms: performance.now() - this.began, memory: took?.memory ?? null, readMs: took?.readMs ?? null };
    const worker = this.worker;
    this.worker = null;
    if (worker && !(this.starts.faults && this.asked.keep)) this.end(worker);
    this.resolve(this.outcome);
    this.told.changed();
  }
}
