// Opening a file and exporting the picture (card rocketfactory-91, the open-and-export design): File > Open picks a
// file on this computer and opens it in a worker of its own, the bar over the canvas saying how long it has taken and
// offering Stop from 5 s; the Export panel says what the export will write before the press that starts it (the format,
// its compression and why, whether this editor would open the file again, and about how long it takes), and its one
// press asks where to save, then writes, showing its progress row by row, then saves.
//
// The picker has no list of kinds: what a file is, the readers say from its first bytes. moon glass's `browserHost` is
// the browser's own pickers, or a file box and a download where it has none.

import { useEffect, useState } from 'preact/hooks';
import { browserHost } from 'moonglass/src/core/localfiles.ts';
import type { LocalHost } from 'moonglass/src/core/localfiles.ts';
import { useHeard } from 'moonglass/src/preact/index.ts';
import { EXPORTING, OPENING } from './engine.ts';
import type { RfEngine } from './engine.ts';
import type { ExportPlan } from './protocol.ts';

/** The browser's pickers, made once. */
let host: LocalHost | null = null;
const browser = () => (host ??= browserHost());

/** File > Open: the person picks a file, and it is opened from the moment the picker gives it. Refused while an export
 *  is being written, before the picker is shown, and again for a file given once one has begun. */
export async function pickAndOpen(engine: RfEngine, say: (text: string) => void): Promise<void> {
  if (engine.exporting) return say(EXPORTING);
  let picked;
  try {
    picked = await browser().pick();
  } catch (error) {
    return say(`No file was picked: ${(error as Error).message}`);
  }
  if (!picked) return;
  const { name, read } = picked;
  const opening = engine.open({ name, blob: read });
  if (!opening) return say(EXPORTING);
  const outcome = await opening.settled;
  say(outcome.said);
}

/** How long the bar says how the last open ended. */
const ENDED_SHOWN_MS = 8000;

/** The open under way, over the canvas: its name and how long it has taken, Stop once offered, and for a few seconds
 *  how the last one ended. */
export function OpeningBar({ engine }: { engine: RfEngine }) {
  useHeard((heard) => engine.listen(heard));
  const [, tick] = useState(0);
  const opening = engine.opening;
  const last = engine.lastOpened;
  useEffect(() => {
    if (!opening) return;
    const timer = setInterval(() => tick((n) => n + 1), 500);
    return () => clearInterval(timer);
  }, [opening]);
  useEffect(() => {
    if (!last) return;
    const timer = setTimeout(() => tick((n) => n + 1), ENDED_SHOWN_MS);
    return () => clearTimeout(timer);
  }, [last]);
  if (opening) {
    const seconds = Math.floor((performance.now() - opening.began) / 1000);
    return (
      <div class="rf-opening" data-opening={opening.number} role="status">
        <span>
          Opening {opening.name}… {seconds} s
        </span>
        {opening.stopOffered && (
          <button type="button" data-stop onClick={() => opening.stop()}>
            Stop
          </button>
        )}
      </div>
    );
  }
  return last && performance.now() - engine.lastOpenedAt < ENDED_SHOWN_MS ? (
    <div class="rf-opening" data-opened={last.kind} role="status">
      {last.said}
    </div>
  ) : null;
}

/** How long an export takes in this worker, in microseconds a pixel of the canvas, by what is written: measured in
 *  headless Chromium on a loaded machine, an 8192 × 8192 picture of one layer exported each way from the press to the
 *  file saved (the cost table, card rocketfactory-91), so an estimate. Layers and adjustments make it longer, and
 *  deflate's speed follows the picture's content. */
const RATES: Record<string, number> = {
  'tiff raw 16': 0.15,
  'tiff raw 8': 0.15,
  'tiff deflate 16': 0.31,
  'tiff deflate 8': 0.17,
  'png 16': 0.3,
  'png 8': 0.2,
};

/** A file's name for the document: its name without what followed its last dot, and the format's. */
export const fileName = (name: string, format: string) => `${name.replace(/\.[^.]*$/, '') || 'picture'}.${format === 'png' ? 'png' : 'tif'}`;

/** What is under way: the rows done, of all, and when the press was. */
interface Progress {
  done: number;
  all: number;
  began: number;
}

/** The Export panel. */
export function ExportView({ engine, say }: { engine: RfEngine; say: (text: string) => void }) {
  useHeard((heard) => engine.listen(heard));
  const [format, setFormat] = useState('tiff');
  const [depth, setDepth] = useState('16');
  const [encoding, setEncoding] = useState('srgb');
  const [alpha, setAlpha] = useState(true);
  const [compression, setCompression] = useState('auto');
  /** The plan last answered, with what it answers: a line and a canvas. One of another is never shown. */
  const [planned, setPlanned] = useState<{ asked: string; plan: ExportPlan } | null>(null);
  const [progress, setProgress] = useState<Progress | null>(null);
  const [said, setSaid] = useState('');
  /** Presses settled, however each ended: for a check, which waits for the next. */
  const [settled, setSettled] = useState(0);
  const tiff = format === 'tiff';
  const line = `raster.document.export format=${format} depth=${depth} encoding=${tiff ? encoding : 'srgb'} alpha=${alpha} compression=${tiff ? compression : 'auto'}`;
  const { width, height } = engine.state;
  const asked = `${line} on ${engine.generation} ${width}x${height}`;
  useEffect(() => {
    let live = true;
    void engine.exportPlan(line).then((one) => live && setPlanned({ asked, plan: one }));
    return () => void (live = false);
  }, [asked]);
  const plan = planned?.asked === asked ? planned.plan : null;
  const kind = tiff ? `tiff ${plan?.said.startsWith('Raw') ? 'raw' : 'deflate'} ${depth}` : `png ${depth}`;
  const seconds = Math.max(1, Math.round((width * height * (RATES[kind] ?? 1)) / 1e6));
  const tell = (text: string) => {
    setSaid(text);
    say(text);
  };
  const opening = engine.opening !== null;
  const press = async () => {
    if (!plan?.ok || engine.exporting) return;
    // An open settling while the save dialog is up would make the file another document's: none is pressed meanwhile.
    if (engine.opening) return tell(OPENING);
    engine.exporting = true;
    const name = fileName(engine.name, format);
    const type = tiff ? 'image/tiff' : 'image/png';
    try {
      setSaid('');
      // The save dialog first, while the press is near: a browser opens one only shortly after a press.
      const saveAs = browser().saveAs;
      const place = saveAs ? await saveAs(name, type) : undefined;
      if (place === null) return tell('Export called off.');
      setProgress({ done: 0, all: height, began: performance.now() });
      const out = await engine.export(line, (done, all) => setProgress((now) => (now ? { ...now, done, all } : now)));
      if (!out.reply.ok) return tell(out.reply.said);
      const file = new Blob(out.parts, { type });
      try {
        if (place?.write) await place.write(file);
        else browser().download(name, file);
      } catch (error) {
        return tell(`${(error as Error).message} The export was not kept: export again to try once more.`);
      }
      tell(out.reply.said);
    } catch (error) {
      tell(`Nothing was exported: ${(error as Error).message}`);
    } finally {
      engine.exporting = false;
      setProgress(null);
      setSettled((n) => n + 1);
    }
  };
  const busy = engine.exporting || progress !== null;
  const shown = progress ? Math.round((performance.now() - progress.began) / 1000) : 0;
  return (
    <div class="rf-export" aria-label="Export" data-settled={settled} data-asked={asked} data-planned={plan ? asked : ''}>
      <label>
        Format
        <select aria-label="Format" value={format} disabled={busy} onChange={(event) => setFormat(event.currentTarget.value)}>
          <option value="tiff">TIFF</option>
          <option value="png">PNG</option>
        </select>
      </label>
      <label>
        Bits a sample
        <select aria-label="Bits a sample" value={depth} disabled={busy} onChange={(event) => setDepth(event.currentTarget.value)}>
          <option value="16">16</option>
          <option value="8">8</option>
        </select>
      </label>
      <label>
        Colours
        <select aria-label="Colours" value={tiff ? encoding : 'srgb'} disabled={busy || !tiff} onChange={(event) => setEncoding(event.currentTarget.value)}>
          <option value="srgb">sRGB</option>
          <option value="linear">Linear light</option>
        </select>
      </label>
      <label>
        Compression
        <select aria-label="Compression" value={tiff ? compression : 'auto'} disabled={busy || !tiff} onChange={(event) => setCompression(event.currentTarget.value)}>
          <option value="auto">Chosen for the size</option>
          <option value="raw">Raw</option>
          <option value="deflate">Deflate</option>
        </select>
      </label>
      <label class="rf-check">
        <input type="checkbox" aria-label="Alpha" checked={alpha} disabled={busy} onChange={(event) => setAlpha(event.currentTarget.checked)} />
        Alpha (without it, the picture is laid over white)
      </label>
      {plan && !plan.ok && <p data-plan-refused>{plan.said}</p>}
      {plan?.ok && <p data-compression>{plan.said}</p>}
      {plan?.ok && plan.reopen !== 'opens' && <p data-reopen={plan.reopen}>{plan.reopen_said}</p>}
      {opening && <p data-opening-refused>{OPENING}</p>}
      {plan?.ok && (
        <p data-warning>
          Exporting {width} × {height} takes about {seconds} s, an estimate: layers, adjustments and the picture's content change it. It cannot be
          stopped, and nothing else is taken until the file is written.
        </p>
      )}
      <button type="button" class="rf-press" data-export disabled={!plan?.ok || busy || opening} onClick={() => void press()}>
        Export…
      </button>
      {progress && (
        <div data-progress={`${progress.done}/${progress.all}`}>
          <progress max={progress.all || 1} value={progress.done} />
          <span>
            Writing row {progress.done} of {progress.all}, {shown} s
          </span>
        </div>
      )}
      {said && <p data-exported>{said}</p>}
    </div>
  );
}
