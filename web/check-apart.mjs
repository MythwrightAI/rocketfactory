// The files check's apart half (card rocketfactory-91, the council's mends of 21e96c1 and ed9716f), kept apart from
// check-files.mjs, which runs it (`--only apart`) with its own page, reporter and helpers handed in. It holds opening and
// exporting apart, each way; what a worker that stops being the document's was asked, settled; and a gesture begun
// on one document, on the canvas or a panel's control, never reaching the one opened after it.

import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

/** Opening and exporting held apart: neither begins while the other is under way, each refusal said; a worker that
 *  stops being the document's leaves nothing asked of it waiting; and a gesture begun on one document never reaches
 *  the one opened after it, where a refused open keeps it. Each group in a page of its own, so that one failing does
 *  not fail the next. */
export async function apartSteps({ page, engineOf, picked, said, settled, canvasFile, seeds, made }) {
  const EXPORTING = 'An export is being written: nothing else is taken until the file is written.';
  const OPENING = 'A file is being opened: nothing is exported until it has opened or been stopped.';
  const CLOSED = 'The document this was asked of is closed: another was opened.';
  const seed = [...readFileSync(join(seeds, 'png/rgba-8.png'))];
  const notes = join(made, 'notes.txt');
  writeFileSync(notes, 'These are notes, not a picture.');
  const group = async (name, query, body) => {
    const one = await page(query);
    try {
      await body(one);
      said(one.errors.length === 0, `${name}: no error on the page${one.errors.length ? `: ${one.errors.join(' | ')}` : ''}`);
    } catch (error) {
      said(false, `${name}: the group stopped: ${error.message.split('\n')[0]}`);
    } finally {
      await one.close();
    }
  };
  const exportPanel = async (one) => {
    await one.evaluate(() => window.moonglassDemo.app.openView('export'));
    await one.waitForSelector('[data-export]');
    await planned(one);
  };
  const planned = (one) => one.waitForFunction(() => {
    const panel = document.querySelector('.rf-export');
    return panel && panel.dataset.planned === panel.dataset.asked;
  }, null, { timeout: 60_000, polling: 50 });
  const presses = (one) => one.evaluate(() => Number(document.querySelector('.rf-export').dataset.settled));
  /** Whether the press after `was` settled within `ms`. */
  const pressed = (one, was, ms) => one.waitForFunction((was) => Number(document.querySelector('.rf-export').dataset.settled) > was, was, { timeout: ms, polling: 50 }).then(() => true, () => false);
  const shown = (one) => one.evaluate(() => ({ exported: document.querySelector('[data-exported]')?.textContent ?? '', saved: window.rfSaved.map((s) => s.name), asked: window.rfAsked }));
  /** Ctrl+O on the canvas: whether `sentence` was said at the editor's foot (within 10 s), and how many file boxes were
   *  opened by then. Where it is refused, it is refused before a box is asked for. */
  const ctrlO = async (one, sentence) => {
    let boxes = 0;
    const counted = () => void (boxes += 1);
    one.on('filechooser', counted);
    await one.evaluate(() => document.querySelector('.ic-host').focus());
    await one.keyboard.press('Control+O');
    const heard = await one.waitForFunction((s) => document.querySelector('.tpl-said')?.textContent === s, sentence, { timeout: 10_000, polling: 50 }).then(() => true, () => false);
    one.off('filechooser', counted);
    return { heard, boxes };
  };
  /** A file given to the engine's own open, as a picker hands one over late: whether it was refused (no open begun). */
  const given = (one, name, bytes) => one.evaluate(({ name, bytes }) => {
    const e = window.rocketfactory.engine;
    const opens = e.opens;
    const opening = e.open({ name, blob: async () => new Blob([new Uint8Array(bytes)]) });
    return { refused: opening === null, begun: e.opens - opens };
  }, { name, bytes });

  // An open while an export is being written: Ctrl+O, and a file given, refused at once; the export goes on to its file.
  await group('an open during an export', 'faults&side=2560', async (one) => {
    await exportPanel(one);
    await one.selectOption('.rf-export [aria-label="Format"]', 'png');
    await planned(one);
    const before = await engineOf(one);
    const was = await presses(one);
    await one.click('[data-export]');
    const writing = await one.waitForFunction(() => document.querySelector('[data-progress]'), null, { timeout: 60_000, polling: 20 }).then(() => true, () => false);
    const keyed = await ctrlO(one, EXPORTING);
    const late = await given(one, 'given.png', seed);
    const still = await one.evaluate(() => !!document.querySelector('[data-progress]'));
    const done = await pressed(one, was, 120_000);
    const after = await engineOf(one);
    const out = await shown(one);
    said(writing && keyed.heard && keyed.boxes === 0, `Ctrl+O while a PNG of 2560 × 2560 is written: refused at once ("${EXPORTING}" ${keyed.heard ? 'said' : 'not said'}), ${keyed.boxes} file boxes opened`);
    said(late.refused && late.begun === 0 && still, `a file given while it is written is refused: ${late.begun} opens begun, the export still writing (${still})`);
    said(done && /^Exported 2560 × 2560 as a 16-bit PNG/.test(out.exported) && out.saved.join() === 'test picture.png' && after.generation === before.generation && after.name === 'test picture', `the export goes on to the file of the document it was pressed on: "${out.exported}", saved as ${out.saved.join(', ') || 'nothing'}, the document ${after.name}, ${after.generation - before.generation} opened since`);
  });

  // An open while the save dialog is up: refused as during the writing, so the file is of the document pressed on.
  await group('an open with the save dialog up', 'faults&side=1024', async (one) => {
    await exportPanel(one);
    const before = await engineOf(one);
    await one.evaluate(() => (window.rfSaveMode = 'hold'));
    const was = await presses(one);
    await one.click('[data-export]');
    await one.waitForFunction(() => window.rfAsked === 1 && window.rfRelease, null, { timeout: 30_000, polling: 20 });
    const keyed = await ctrlO(one, EXPORTING);
    const late = await given(one, 'given.png', seed);
    await one.evaluate(() => {
      window.rfSaveMode = 'keep';
      window.rfRelease();
    });
    const done = await pressed(one, was, 120_000);
    const after = await engineOf(one);
    const out = await shown(one);
    said(keyed.heard && keyed.boxes === 0 && late.refused && late.begun === 0, `with the save dialog up, Ctrl+O is refused ("${EXPORTING}" ${keyed.heard ? 'said' : 'not said'}, ${keyed.boxes} file boxes) and a file given too (${late.begun} opens begun)`);
    said(done && /^Exported 1024 × 1024 as a 16-bit TIFF/.test(out.exported) && out.saved.join() === 'test picture.tif' && after.generation === before.generation, `the dialog answered, the file is the document's it was pressed on: "${out.exported}", saved as ${out.saved.join(', ') || 'nothing'}, ${after.generation - before.generation} opened since`);
  });

  // Export while an open is under way: not pressable, and said why; once the file has opened, it exports that one.
  await group('Export during an open', 'faults&side=1024', async (one) => {
    await exportPanel(one);
    // The new document's answer held 3 s in its worker: the open is under way all that time.
    // Braced, so that the evaluation hands back nothing to wait for: the open settles later.
    await one.evaluate((bytes) => {
      window.rfHeld = window.rocketfactory.engine.open({ name: 'held.png', blob: async () => new Blob([new Uint8Array(bytes)]) }, { hold: 3000 }).settled;
    }, seed);
    const line = await one.waitForFunction(() => document.querySelector('[data-opening-refused]')?.textContent, null, { timeout: 2000, polling: 20 }).then((one) => one.jsonValue(), () => '');
    const during = await one.evaluate(() => ({ pressable: !document.querySelector('[data-export]').disabled, opening: !!window.rocketfactory.engine.opening }));
    await one.click('[data-export]', { force: true });
    await one.waitForTimeout(300);
    const asked = await one.evaluate(() => ({ asked: window.rfAsked, exporting: window.rocketfactory.engine.exporting }));
    const outcome = await one.evaluate(() => window.rfHeld);
    await planned(one);
    const after = await one.evaluate(() => ({ pressable: !document.querySelector('[data-export]').disabled, line: !!document.querySelector('[data-opening-refused]'), name: window.rocketfactory.engine.name }));
    said(during.opening && line === OPENING && !during.pressable && asked.asked === 0 && !asked.exporting, `Export while a file is being opened: "${line}" in the panel, the press ${during.pressable ? 'pressable' : 'not pressable'}, ${asked.asked} save dialogs asked for`);
    const was = await presses(one);
    if (after.pressable) await one.click('[data-export]');
    const done = after.pressable && (await pressed(one, was, 60_000));
    const out = await shown(one);
    said(outcome.kind === 'opened' && after.pressable && !after.line && done && out.saved.at(-1) === 'held.tif', `once it has opened ("${outcome.said}"), Export is pressable again and writes the document opened: saved as ${out.saved.at(-1) ?? 'nothing'}`);
  });

  // A worker that stops being the document's while an export and a plan are asked of it: both settled, no file. The
  // press keeps them apart; this asks the engine directly, as nothing in the page may, so that the adoption holds alone.
  await group('adoption settles what was asked', 'faults&side=4096', async (one) => {
    const out = await one.evaluate(async (bytes) => {
      const e = window.rocketfactory.engine;
      const line = 'raster.document.export format=png depth=16 encoding=srgb alpha=true compression=auto';
      const never = (ms) => new Promise((done) => setTimeout(() => done(null), ms));
      const writing = e.export(line, () => {});
      const plan = e.exportPlan(line);
      const opening = e.open({ name: 'next.png', blob: async () => new Blob([new Uint8Array(bytes)]) });
      const outcome = opening ? await opening.settled : { kind: 'refused at once' };
      const [x, p] = await Promise.all([Promise.race([writing, never(30_000)]), Promise.race([plan, never(30_000)])]);
      return { outcome: outcome.kind, written: x && { ok: x.reply.ok, said: x.reply.said, parts: x.parts.length }, plan: p && { ok: p.ok, said: p.said }, exporting: e.exporting, name: e.name };
    }, seed);
    const wanted = `The export failed, and no file was made: ${CLOSED}`;
    said(out.outcome === 'opened' && out.written?.ok === false && out.written.said === wanted && out.written.parts === 0 && !out.exporting, `an export being written when another file opens is settled with no file: ${out.written ? `"${out.written.said}", ${out.written.parts} parts` : 'never settled in 30 s'}`);
    said(out.outcome === 'opened' && out.plan?.ok === false && out.plan.said === CLOSED, `a plan asked and not answered then is settled too: ${out.plan ? `"${out.plan.said}"` : 'never settled in 30 s'}`);
  });

  // Gestures: on the test picture of 512 × 512, fitted, then a crafted file of the same canvas opened over it, so that
  // a gesture's points fall inside either.
  await group('gestures across an open', 'faults&side=512', async (one) => {
    const canvas = canvasFile(512, 512);
    const bytes = [...readFileSync(canvas)];
    const host = await one.evaluate(() => {
      const box = document.querySelector('.ic-host').getBoundingClientRect();
      return { x: box.left + box.width / 2, y: box.top + box.height / 2 };
    });
    const state = async () => (await engineOf(one)).state;
    const fresh = async () => {
      await one.evaluate(async () => {
        const e = window.rocketfactory.engine;
        await e.command('raster.document.open-test-image width=512 height=512');
        e.name = 'test picture';
        window.rocketfactoryView.fit();
        document.querySelector('.ic-host').focus();
      });
      await one.waitForFunction(() => window.rocketfactory.engine.name === 'test picture' && window.rocketfactory.engine.state.layers.length === 1, null, { timeout: 60_000 });
      await settled(one);
      return (await state()).undo.length;
    };
    const there = (selector) => one.waitForFunction((s) => !!document.querySelector(s), selector, { timeout: 5000, polling: 20 }).then(() => true, () => false);
    const gone = (selector) => one.waitForFunction((s) => !document.querySelector(s), selector, { timeout: 5000, polling: 20 }).then(() => true, () => false);
    const openHere = () => one.evaluate((bytes) => window.rocketfactory.engine.open({ name: 'canvas.psd', blob: async () => new Blob([new Uint8Array(bytes)]) })?.settled ?? { kind: 'refused at once' }, bytes);
    const LASSO = '.rf-marks .rf-lasso';
    const polygon = async () => {
      await one.keyboard.press('p');
      for (const [dx, dy] of [[-60, -40], [60, -40], [40, 50]]) await one.mouse.click(host.x + dx, host.y + dy);
      return there(LASSO);
    };

    // A polygon of three points, then a file opened by Ctrl+O: let go with its mark; Enter adds nothing to the new one.
    await fresh();
    let drawn = await polygon();
    let outcome = await picked(one, canvas);
    let off = await gone(LASSO);
    await one.keyboard.press('Enter');
    await one.waitForTimeout(500);
    let now = await state();
    said(drawn && outcome.kind === 'opened' && off && now.undo.length === 0 && !now.selected, `a polygon of three points, then another file opened: its mark ${off ? 'gone' : 'still shown'}, and Enter after adds ${now.undo.length} steps and ${now.selected ? 'a' : 'no'} selection to the new document`);

    // A marquee dragged, the pointer still down as a file opens: let go with its mark; letting the pointer go selects
    // nothing in the new one.
    await fresh();
    await one.keyboard.press('m');
    await one.mouse.move(host.x - 60, host.y - 40);
    await one.mouse.down();
    await one.mouse.move(host.x + 60, host.y + 40, { steps: 5 });
    drawn = await there('.rf-marks .mg-marks-hover');
    outcome = await openHere();
    off = await gone('.rf-marks .mg-marks-hover');
    await one.mouse.move(host.x + 80, host.y + 60, { steps: 3 });
    await one.mouse.up();
    await one.waitForTimeout(500);
    now = await state();
    said(drawn && outcome.kind === 'opened' && off && now.undo.length === 0 && !now.selected, `a marquee dragged as another file opens: its mark ${off ? 'gone' : 'still shown'}, and letting the pointer go adds ${now.undo.length} steps and ${now.selected ? 'a' : 'no'} selection to the new document`);

    // A polygon, then an open refused by its reader: the polygon is kept, and Enter closes it on the document it was on.
    let steps = await fresh();
    drawn = await polygon();
    outcome = await picked(one, notes);
    const kept = await there(LASSO);
    await one.keyboard.press('Enter');
    const closed = await one.waitForFunction((n) => window.rocketfactory.engine.state.undo.length === n + 1, steps, { timeout: 10_000 }).then(() => true, () => false);
    now = await state();
    said(drawn && outcome.kind === 'refused' && kept && closed && now.selected && now.undo.at(-1) === 'Lasso', `a polygon, then a text file refused: the polygon ${kept ? 'kept' : 'let go'}, and Enter closes it: ${now.undo.length - steps} step (${now.undo.at(-1)}), ${now.selected ? 'a' : 'no'} selection`);

    // As before part 5's mend, held here: a stroke under way as a file opens draws nothing on the new one and says
    // nothing, and a transform being set is ended by the open.
    await fresh();
    await one.keyboard.press('b');
    // Everything newly said at the editor's foot from here, as the person would read it: the words an earlier step
    // left there, fading, are not this step's.
    await one.evaluate(() => {
      window.rfFoot = [];
      const before = document.querySelector('.tpl-said')?.textContent ?? '';
      window.rfFootWatch?.disconnect();
      window.rfFootWatch = new MutationObserver(() => {
        const text = document.querySelector('.tpl-said')?.textContent ?? '';
        if (text && text !== before && window.rfFoot.at(-1) !== text) window.rfFoot.push(text);
      });
      window.rfFootWatch.observe(document.body, { subtree: true, childList: true, characterData: true });
    });
    await one.mouse.move(host.x - 60, host.y);
    await one.mouse.down();
    await one.mouse.move(host.x, host.y, { steps: 5 });
    outcome = await openHere();
    await one.mouse.move(host.x + 60, host.y, { steps: 5 });
    await one.mouse.up();
    await one.waitForTimeout(500);
    now = await state();
    const { refused, foot } = await one.evaluate(() => (window.rfFootWatch.disconnect(), { refused: window.rocketfactory.engine.refused, foot: window.rfFoot }));
    said(outcome.kind === 'opened' && now.undo.length === 0 && !now.stroking && refused === '' && foot.length === 0, `a stroke under way as another file opens: ${now.undo.length} steps on the new document, ${foot.length || refused ? `said: ${[...foot, refused].filter(Boolean).map((one) => `"${one}"`).join(', ')}` : 'nothing said at the foot or as a refusal'}`);
    await fresh();
    await one.keyboard.press('Control+a');
    await one.waitForFunction(() => window.rocketfactory.engine.state.selected, null, { timeout: 10_000 });
    await one.keyboard.press('Control+t');
    drawn = await there('[data-marked="transform"]');
    outcome = await openHere();
    off = await gone('[data-marked="transform"]');
    await one.keyboard.press('Enter');
    await one.waitForTimeout(500);
    now = await state();
    said(drawn && outcome.kind === 'opened' && off && now.undo.length === 0, `a transform being set as another file opens: ended (its box ${off ? 'gone' : 'still shown'}), and Enter after adds ${now.undo.length} steps to the new document`);

    // A panel's control held across an open (the council on ed9716f): the Layers panel's opacity slider and a layer's
    // eye, and the Adjustments panel's buttons, pressed on one document and let go once another has opened, reach
    // nothing of the new one; where the open is refused, the slider's drag is kept and lands on the document it began on.
    const boxOf = (selector) => one.evaluate((s) => {
      const box = document.querySelector(s)?.getBoundingClientRect();
      return box ? { x: box.left, y: box.top, w: box.width, h: box.height } : null;
    }, selector);
    const layersNow = async () => JSON.stringify((await state()).layers.map((l) => [l.id, l.kind, l.opacity, l.visible, l.blend]));
    const OPACITY = '.rf-layers [aria-label="Layer opacity"]';
    const opacityShown = () => one.evaluate(() => document.querySelector('.rf-layers .il-opacity b')?.textContent ?? '');
    /** Presses the range at `selector` near its `from` end (0 left, 1 right) and moves it to `to` of its width. */
    const hold = async (selector, from, to) => {
      const box = await boxOf(selector);
      if (!box) throw new Error(`${selector} is not on the page`);
      const y = box.y + box.h / 2;
      await one.mouse.move(box.x + (from ? box.w - 3 : 3), y);
      await one.mouse.down();
      await one.mouse.move(box.x + box.w * to, y, { steps: 4 });
      return box;
    };
    const refusedHere = () => one.evaluate(() => window.rocketfactory.engine.open({ name: 'notes.txt', blob: async () => new Blob(['These are notes, not a picture.']) })?.settled ?? { kind: 'refused at once' });

    await fresh();
    let box = await hold(OPACITY, 1, 0.7);
    let moving = await opacityShown();
    outcome = await openHere();
    let opened = await layersNow();
    await one.mouse.move(box.x + box.w * 0.4, box.y + box.h / 2, { steps: 4 });
    await one.mouse.up();
    await one.waitForTimeout(500);
    now = await state();
    let layersAfter = await layersNow();
    said(moving !== '100%' && outcome.kind === 'opened' && now.undo.length === 0 && layersAfter === opened, `the opacity slider held at ${moving} as another file opens, moved and let go: ${now.undo.length} steps on the new document, its layers ${layersAfter === opened ? 'as opened' : `changed (${opened} to ${layersAfter})`}`);

    steps = await fresh();
    box = await hold(OPACITY, 1, 0.7);
    outcome = await refusedHere();
    await one.mouse.move(box.x + box.w * 0.4, box.y + box.h / 2, { steps: 4 });
    await one.mouse.up();
    const landed = await one.waitForFunction((n) => window.rocketfactory.engine.state.undo.length === n + 1, steps, { timeout: 10_000 }).then(() => true, () => false);
    now = await state();
    const top = now.layers[0];
    said(outcome.kind === 'refused' && landed && now.undo.at(-1) === 'Opacity' && top && top.opacity > 0.3 && top.opacity < 0.5 && (await engineOf(one)).name === 'test picture', `the opacity slider held as a text file is refused, moved and let go: ${now.undo.length - steps} step (${now.undo.at(-1)}) on the document it began on, its layer at ${top ? Math.round(top.opacity * 100) : '?'}%`);

    await fresh();
    box = await boxOf('.rf-layers [data-layer] .il-eye');
    await one.mouse.move(box.x + box.w / 2, box.y + box.h / 2);
    await one.mouse.down();
    outcome = await openHere();
    opened = await layersNow();
    await one.mouse.up();
    await one.waitForTimeout(500);
    now = await state();
    layersAfter = await layersNow();
    said(outcome.kind === 'opened' && now.undo.length === 0 && layersAfter === opened, `a layer's eye pressed as another file opens and let go: ${now.undo.length} steps on the new document, its layers ${layersAfter === opened ? 'as opened' : `changed (${opened} to ${layersAfter})`}`);

    await fresh();
    box = await boxOf('.rf-adjust-none button');
    await one.mouse.move(box.x + box.w / 2, box.y + box.h / 2);
    await one.mouse.down();
    outcome = await openHere();
    opened = await layersNow();
    await one.mouse.up();
    await one.waitForTimeout(500);
    now = await state();
    layersAfter = await layersNow();
    said(outcome.kind === 'opened' && now.undo.length === 0 && layersAfter === opened, `the Adjustments panel's Levels button pressed as another file opens and let go: ${now.undo.length} steps on the new document, its layers ${layersAfter === opened ? 'as opened' : `changed (${opened} to ${layersAfter})`}`);

    // As before (codex at ed9716f): an adjustment's slider held as another file opens goes with the adjustment, since
    // the new document's chosen layer is a picture's.
    await fresh();
    await one.evaluate(() => window.rocketfactory.engine.command('raster.adjust.levels'));
    const shownLevels = await there('[data-adjust="levels"]');
    box = await hold('[data-adjust="levels"] [aria-label="Input black"]', 0, 0.3);
    outcome = await openHere();
    const none = await there('.rf-adjust-none');
    await one.mouse.move(box.x + box.w * 0.5, box.y + box.h / 2, { steps: 4 });
    await one.mouse.up();
    await one.waitForTimeout(500);
    now = await state();
    said(shownLevels && outcome.kind === 'opened' && none && now.undo.length === 0, `a Levels slider held as another file opens, moved and let go: the panel shows ${none ? 'no adjustment' : 'an adjustment still'}, ${now.undo.length} steps on the new document`);
  });
}
