// The engine's worker (host M1, decision 0024): rocketfactory as WebAssembly, a document's session behind
// wasm-bindgen's exports, so the page never waits on it. It answers commands, makes tiles of the view it was last
// given between frames (within a budget of time, nearest the view's middle first), and hands the page a frame whenever
// the view changed or more of it was made, one frame at a time: the next waits until the page says it drew the last.
// A trap in the engine, in a command or between frames, ends it: the page is told, and nothing more is asked of it.
//
// A stroke's samples come as the pointer moves (card rocketfactory-49). Each batch is laid at once, and the session
// makes the part of each kept tile it reached again in place, so the next frame shows it; that frame carries back the
// page's times of the oldest and newest samples it is the first to show, which is how the page measures latency.
//
// A file is opened in a worker of its own (card rocketfactory-91, the open-and-export design): the page starts one for
// each open, hands it the file's bytes (`read`), and it answers `opened` or `unread` with the open's number. Opened, it
// is the document's worker from then on; otherwise the page ends it. An export runs here too: written in numbered
// parts, each handed to the page as it is made, part 0 last, and each row done told.

import init, { Engine, manifest } from '../dist/pkg/rocketfactory_wasm.js';
import type { ExportPlan, ExportReply, FromWorker, HandleInfo, Region, SelectionPicture, SessionState, ToWorker, ViewAsk } from './protocol.ts';

/** How long the worker makes tiles before it hands over a frame, in milliseconds. */
const BUDGET_MS = 12;

const self_ = globalThis as unknown as { postMessage(message: FromWorker, transfer?: Transferable[]): void; onmessage: ((event: MessageEvent<ToWorker>) => void) | null };
let engine: Engine | null = null;
/** The module's memory, whose size is the worker's high mark: WebAssembly memory only grows. */
let memory: WebAssembly.Memory | null = null;
const memoryNow = () => memory?.buffer.byteLength ?? 0;
let view: ViewAsk | null = null;
/** Whether the page has drawn the last frame handed over. */
let drawn = true;
/** Whether something changed since the last frame: a view, a command, tiles made. */
let owed = false;
let scheduled = false;
/** Whether the last frame handed over said nothing was left to make. */
let idleSaid = false;
/** The page's time of the newest stroke sample laid and not yet in a frame handed over, and what laying it took. */
let strokeAt: number | null = null;
/** The page's time of the oldest stroke sample laid and not yet in a frame: what a frame's latency is read from once
 *  several calls' samples meet in one frame. */
let strokeFirst: number | null = null;
let laidMs = 0;
/** The stroke the engine is drawing, by the number the page gave it; none while it draws none. Messages come in order,
 *  so this alone says whose the samples and the end that follow are. */
let accepted: number | null = null;

const post = (message: FromWorker, transfer: Transferable[] = []) => self_.postMessage(message, transfer);
const stateOf = (): SessionState => JSON.parse(engine!.state()) as SessionState;

/** Makes tiles for the view within the budget, then hands over a frame if the page is ready for one. */
function work(): void {
  scheduled = false;
  if (!engine || !view) return;
  const started = performance.now();
  let made = 0;
  let more = true;
  while (performance.now() - started < BUDGET_MS) {
    const n = engine.make(view.x, view.y, view.scale, view.width, view.height, 1);
    if (n < 0) {
      refuse(engine.said());
      more = false;
      break;
    }
    if (n === 0) {
      more = false;
      break;
    }
    made += n;
  }
  const makeMs = performance.now() - started;
  if (made > 0) owed = true;
  // The page is told once that nothing is left to make, even by a frame that made nothing.
  if (!more && !idleSaid) owed = true;
  if (owed && drawn) {
    const at = performance.now();
    const words = engine.frame(view.x, view.y, view.scale, view.width, view.height);
    // A refused view gives no pixels: it is said on the page, and the page is not handed an empty frame.
    if (words.length === 0 && view.width * view.height > 0) {
      refuse(engine.said());
      owed = false;
      return;
    }
    const frameMs = performance.now() - at;
    const stats = JSON.parse(engine.stats());
    owed = false;
    drawn = false;
    idleSaid = !more;
    post({ kind: 'frame', view, pixels: words.buffer as ArrayBuffer, stats, made, makeMs, frameMs, idle: !more, strokeAt, strokeFirst, laidMs }, [words.buffer as ArrayBuffer]);
    strokeAt = null;
    strokeFirst = null;
    laidMs = 0;
  }
  if (more) schedule();
}

/** What was last said of a refused view, so each refusal is said once. */
let refusedLast = '';

function refuse(said: string): void {
  if (said === refusedLast) return;
  refusedLast = said;
  post({ kind: 'refused', said });
}

/** Whether a check may ask for a fault, and a fault asked for between frames. */
let faults = false;
let faultInWork = false;

/** The engine trapped: it is let go, and the page told once. */
function die(error: unknown): void {
  if (!engine) return;
  engine = null;
  view = null;
  post({ kind: 'dead', why: `The engine stopped: ${(error as Error)?.message ?? String(error)}. Reload the page to start it again; what was not saved is lost.` });
}

type Reply = { ok: boolean; said: string; changed: Region | null; selection: boolean };

/** The selection's picture last handed to the page, so a change is handed once. */
let pictured = 'null';

/** Hands the page the selection's picture: where the selection changed, or its picture did (a document opened). */
function picture(changed: boolean): void {
  if (!engine) return;
  const at = performance.now();
  const said = engine.selection_picture();
  if (!changed && said === pictured) return;
  pictured = said;
  const cells = engine.selection_cells();
  post({ kind: 'selection', picture: JSON.parse(said) as SelectionPicture | null, cells: cells.buffer as ArrayBuffer, ms: performance.now() - at }, [cells.buffer as ArrayBuffer]);
}

function done(id: number, at: number, reply: Reply): void {
  post({ kind: 'done', id, ...reply, state: stateOf(), ms: performance.now() - at });
  picture(reply.ok && reply.selection);
  owed = true;
  schedule();
}

function schedule(): void {
  if (scheduled) return;
  scheduled = true;
  setTimeout(() => {
    try {
      if (faultInWork) throw new Error('a fault asked for between frames');
      work();
    } catch (error) {
      die(error);
    }
  }, 0);
}

self_.onmessage = async (event) => {
  const said = event.data;
  if (said.kind === 'open') {
    try {
      memory = (await init({ module_or_path: said.wasm })).memory;
      engine = new Engine(said.kept);
      faults = said.faults;
      if (faults) engine.faults_on();
      // A fault: a worker that never says it is ready, which the page's deadline ends.
      if (faults && said.silent) return;
      const handles = (JSON.parse(manifest()) as { handle: HandleInfo[] }).handle;
      post({ kind: 'ready', handles, state: stateOf(), memory: memoryNow() });
    } catch (error) {
      post({ kind: 'failed', why: `The engine could not start: ${(error as Error).message}` });
    }
    return;
  }
  if (!engine) return;
  if (said.kind === 'read') return read(said);
  try {
    heard(said);
  } catch (error) {
    die(error);
  }
};

/** Reads a file's bytes and makes it the document, answering with the open's number. A trap inside the read is said
 *  as one, never as the reader's refusal; the page ends this worker then, and nothing more is asked of it. */
function read(said: Extract<ToWorker, { kind: 'read' }>): void {
  const at = performance.now();
  let answer: FromWorker;
  try {
    const reply = JSON.parse(engine!.read(new Uint8Array(said.bytes), said.name, said.trap)) as Reply;
    answer = reply.ok
      ? { kind: 'opened', number: said.number, said: reply.said, state: stateOf(), memory: memoryNow(), ms: performance.now() - at }
      : { kind: 'unread', number: said.number, said: reply.said, trapped: false, memory: memoryNow(), ms: performance.now() - at };
  } catch (error) {
    engine = null;
    answer = { kind: 'unread', number: said.number, said: (error as Error)?.message ?? String(error), trapped: true, memory: memoryNow(), ms: performance.now() - at };
  }
  // A fault: the answer held back, so that it comes after the page has settled the open (stopped, or a newer one).
  if (faults && said.hold > 0) setTimeout(() => post(answer), said.hold);
  else post(answer);
}

/** Writes the document as `line` asks, each part handed to the page as it is made, each row done told at most every
 *  50 ms (and the last), and the reply after. */
function exported(said: Extract<ToWorker, { kind: 'export' }>): void {
  const at = performance.now();
  let told = 0;
  const sink = {
    part(number: number, bytes: Uint8Array): void {
      // Thrown as words, which the engine says as the reason no file was made.
      if (faults && said.failAt === number) throw `the page could not take part ${number} (a fault asked for)`;
      const buffer = bytes.buffer as ArrayBuffer;
      try {
        post({ kind: 'part', id: said.id, number, bytes: buffer }, [buffer]);
      } catch (error) {
        throw `the page could not take part ${number}: ${(error as Error)?.message ?? String(error)}`;
      }
    },
    rows(done: number, all: number): void {
      const now = performance.now();
      if (done < all && now - told < 50) return;
      told = now;
      post({ kind: 'rows', id: said.id, done, all });
    },
  };
  const reply = JSON.parse(engine!.export(said.line, sink)) as ExportReply;
  post({ kind: 'exported', id: said.id, reply, memory: memoryNow(), ms: performance.now() - at });
}

function heard(said: ToWorker): void {
  if (!engine) return;
  if (said.kind === 'fault') {
    if (!faults) return;
    if (said.at === 'most') return void engine.faults_most(said.bytes);
    if (said.at === 'command') throw new Error('a fault asked for in a command');
    faultInWork = true;
    schedule();
  } else if (said.kind === 'export-plan') {
    post({ kind: 'planned', id: said.id, plan: JSON.parse(engine.export_plan(said.line)) as ExportPlan });
  } else if (said.kind === 'export') {
    exported(said);
    // What was shown may be made again, and the page waits for frames again.
    owed = true;
    schedule();
  } else if (said.kind === 'command') {
    done(said.id, performance.now(), JSON.parse(engine.command(said.line)) as Reply);
  } else if (said.kind === 'stroke-begin') {
    const at = performance.now();
    const reply = JSON.parse(engine.stroke_begin(said.line)) as Reply;
    if (reply.ok) accepted = said.stroke;
    done(said.id, at, reply);
  } else if (said.kind === 'stroke-end') {
    if (said.stroke !== accepted) {
      post({ kind: 'done', id: said.id, dropped: true, ok: false, said: '', changed: null, selection: false, state: stateOf(), ms: 0 });
      return;
    }
    accepted = null;
    done(said.id, performance.now(), JSON.parse(engine.stroke_end()) as Reply);
  } else if (said.kind === 'stroke-to') {
    if (said.stroke !== accepted) return;
    const at = performance.now();
    const reply = JSON.parse(engine.stroke_to(said.samples)) as Reply;
    if (!reply.ok) {
      post({ kind: 'refused', said: reply.said });
      return;
    }
    // The session made the kept tiles the samples reached again in place (its `remade`): nothing waits to be made.
    strokeAt = said.at;
    strokeFirst ??= said.first;
    laidMs += performance.now() - at;
    owed = true;
    if (drawn) work();
    else schedule();
  } else if (said.kind === 'view') {
    view = said.view;
    refusedLast = '';
    if (!view) {
      // Nothing shows frames now: none is owed, and none is waited for.
      drawn = true;
      owed = false;
      return;
    }
    owed = true;
    schedule();
  } else if (said.kind === 'shown') {
    drawn = true;
    if (owed) schedule();
  }
}
