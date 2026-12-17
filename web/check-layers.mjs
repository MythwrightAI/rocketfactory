// The editor check's steps for card rocketfactory-91: the Layers panel's blend mode, opacity and eyes, the Adjustments
// panel's levels, curves and hue and saturation, a mask from the selection, each by the pointer or the palette as a
// person does it, each one step of History however long it was dragged, a value the engine refuses not left showing,
// and all undone back to where they began.
// web/check.mjs runs them, its page open on the 8k test picture.

/** Runs the steps on `page`; `said(ok, line)` reports each, `state()` reads the session, `steps(n)` waits for n steps. */
export async function layersSteps({ page, said, state, steps }) {
  const begun = (await state()).undo.length;
  const wait = (test, arg) => page.waitForFunction(test, arg, { timeout: 30_000, polling: 50 });
  const last = async () => (await state()).undo.at(-1);
  const chosen = async () => {
    const now = await state();
    return now.layers.find((one) => one.id === now.active);
  };
  const box = (selector) =>
    page.evaluate((selector) => {
      const found = document.querySelector(selector)?.getBoundingClientRect();
      return found ? { x: found.left, y: found.top, width: found.width, height: found.height } : null;
    }, selector);
  // A slider dragged by the pointer from one share of its width to another, let go once.
  const slide = async (selector, from, to) => {
    const at = await box(selector);
    const y = at.y + at.height / 2;
    await page.mouse.move(at.x + at.width * from, y);
    await page.mouse.down();
    for (let i = 1; i <= 8; i++) await page.mouse.move(at.x + at.width * (from + ((to - from) * i) / 8), y);
    await page.mouse.up();
  };
  const palette = async (words) => {
    await page.evaluate(() => document.querySelector('.ic-host').focus());
    await page.keyboard.press('Control+K');
    await page.waitForTimeout(200);
    await page.keyboard.type(words);
    await page.keyboard.press('Enter');
  };

  // The test picture chosen by a press on its row, then multiply chosen in the bar's blend mode.
  await page.click('.rf-layers [data-layer="1"]');
  await wait(() => window.rocketfactory.engine.state.active === 1);
  await page.selectOption('.rf-layers .il-blend', 'multiply');
  await steps(begun + 1);
  const meta = await page.evaluate(() => document.querySelector('.rf-layers [data-layer="1"] .il-meta')?.textContent);
  said((await chosen()).blend === 'multiply' && (await last()) === 'Blend mode' && meta === 'Multiply', `the blend mode chosen in Layers is one step, "Blend mode", the row saying "${meta}"`);

  // The opacity dragged from 100% to 40% in eight moves: one step, as it is let go.
  await slide('.rf-layers .il-opacity input', 0.99, 0.4);
  await steps(begun + 2);
  const opacity = (await chosen()).opacity;
  const slider = await page.evaluate(() => Number(document.querySelector('.rf-layers .il-opacity input').value));
  said(opacity === slider / 100 && opacity < 0.6 && (await last()) === 'Opacity', `the opacity dragged in eight moves is one step, "Opacity", at ${Math.round(opacity * 100)}%, where the slider was let go`);

  // The eye hides the layer and shows it again, a step each, without choosing another.
  await page.click('.rf-layers [data-layer="1"] .il-eye');
  await steps(begun + 3);
  const hidden = (await chosen()).visible === false && (await last()) === 'Hide layer';
  await page.click('.rf-layers [data-layer="1"] .il-eye');
  await steps(begun + 4);
  said(hidden && (await chosen()).visible && (await last()) === 'Show layer', 'the eye hides the layer and shows it again, "Hide layer" then "Show layer"');

  // Levels from the Adjustments panel: an adjustment layer above the chosen one, chosen; its gamma dragged, one step.
  await page.click('.rf-adjust-none button:first-of-type');
  await steps(begun + 5);
  await wait(() => document.querySelector('.rf-adjust[data-adjust="levels"]'));
  const levels = await chosen();
  // Input black dragged past the slider's end, onto 1, where white is: raster refuses black that is not below white.
  // The refusal is said, no step is added, and the slider and its number show the engine's 0 again.
  const said0 = await page.evaluate(() => window.rocketfactory.engine.lastSaid);
  await slide('.rf-adjust[data-adjust="levels"] .rf-slider:nth-of-type(1) input', 0.01, 1.05);
  await wait((was) => window.rocketfactory.engine.lastSaid !== was && /input black must be below its input white/.test(window.rocketfactory.engine.lastSaid), said0);
  const refusedSaid = await page.evaluate(() => window.rocketfactory.engine.lastSaid);
  await wait(() => {
    const slider = document.querySelector('.rf-adjust[data-adjust="levels"] .rf-slider:nth-of-type(1)');
    return slider.querySelector('input').value === '0' && slider.querySelector('b').textContent === '0';
  });
  const footSays = await page.evaluate((said) => document.body.innerText.includes(said), refusedSaid);
  said(
    (await state()).undo.length === begun + 5 && (await chosen()).adjust.rgb[0] === 0 && footSays,
    `Input black dragged onto white is refused, said ("${refusedSaid}"), no step added, and the slider and its number back at the engine's 0`,
  );
  const framesBefore = await page.evaluate(() => window.rocketfactory.shownFrames.length);
  await slide('.rf-adjust[data-adjust="levels"] .rf-slider:nth-of-type(3) input', 0.1, 0.3);
  await steps(begun + 6);
  const gamma = (await chosen()).adjust.rgb[2];
  await wait((n) => window.rocketfactory.shownFrames.length > n, framesBefore);
  said(levels.kind === 'adjustment' && levels.name === 'Levels' && gamma > 1 && (await last()) === 'Levels', `Levels from the Adjustments panel adds a layer above the chosen one, and its gamma dragged is one step, at ${gamma}, the canvas drawn again`);

  // Curves from the palette: a point added by a double press, dragged up, and grabbed again and dragged further; the
  // curve's ends stay where they are, and each is one step.
  await palette('Curves');
  await steps(begun + 7);
  await wait(() => document.querySelector('.rf-adjust[data-adjust="curves"] .mg-curve-point'));
  const plot = await box('.rf-adjust[data-adjust="curves"] .mg-curve-edge');
  await page.mouse.dblclick(plot.x + plot.width / 2, plot.y + plot.height / 2);
  await steps(begun + 8);
  const pointAt = (index) =>
    page.evaluate((index) => {
      const found = document.querySelectorAll('.rf-adjust[data-adjust="curves"] .mg-curve-point')[index].getBoundingClientRect();
      return { x: found.left, y: found.top, width: found.width, height: found.height };
    }, index);
  const drag = async (index, dy) => {
    const at = await pointAt(index);
    const [x, y] = [at.x + at.width / 2, at.y + at.height / 2];
    await page.mouse.move(x, y);
    await page.mouse.down();
    for (let i = 1; i <= 6; i++) await page.mouse.move(x, y + (dy * i) / 6);
    await page.mouse.up();
  };
  await page.waitForFunction(() => document.querySelectorAll('.rf-adjust[data-adjust="curves"] .mg-curve-point').length === 3, null, { timeout: 10_000 });
  await drag(1, -plot.height * 0.2);
  await steps(begun + 9);
  const once = (await chosen()).adjust.rgb;
  await drag(1, -plot.height * 0.1);
  await steps(begun + 10);
  const twice = (await chosen()).adjust.rgb;
  const ends = (points) => JSON.stringify([points[0], points.at(-1)]);
  said(
    once.length === 3 && twice.length === 3 && twice[1][1] > once[1][1] && once[1][1] > 0.55 && ends(twice) === ends(once) && ends(once) === '[[0,0],[1,1]]' && (await last()) === 'Curves',
    `Curves from the palette: a point added by a double press, dragged up and grabbed again further, a step each, the ends kept: ${JSON.stringify(once)} then ${JSON.stringify(twice)}`,
  );

  // Hue and saturation from the palette, its saturation dragged down: one step.
  await palette('Hue/Saturation');
  await steps(begun + 11);
  await wait(() => document.querySelector('.rf-adjust[data-adjust="hue-saturation"]'));
  await slide('.rf-adjust[data-adjust="hue-saturation"] .rf-slider:nth-of-type(2) input', 0.5, 0.2);
  await steps(begun + 12);
  const saturation = (await chosen()).adjust.saturation;
  said(saturation < -0.3 && (await last()) === 'Hue/Saturation', `Hue/Saturation from the palette, its saturation dragged down, one step, at ${saturation}`);

  // A mask from the selection: everything selected, then the Layer menu's command, on the chosen layer.
  await page.evaluate(() => document.querySelector('.ic-host').focus());
  await page.keyboard.press('Control+A');
  await steps(begun + 13);
  await palette('Add a layer mask from the selection');
  await steps(begun + 14);
  const masked = await chosen();
  said(masked.mask && (await last()) === 'Layer mask', `a layer mask from the selection is one step, "Layer mask", the row saying "${await page.evaluate((id) => document.querySelector(`.rf-layers [data-layer="${id}"] .il-meta`)?.textContent, masked.id)}"`);

  // Everything undone by Ctrl+Z: the layers as they began, the test picture blended normally at full opacity.
  for (let i = 0; i < 14; i++) await page.keyboard.press('Control+Z');
  await steps(begun);
  const back = await state();
  const first = back.layers.find((one) => one.id === 1);
  said(
    !back.layers.some((one) => one.kind === 'adjustment') && first.blend === 'normal' && first.opacity === 1 && !first.mask,
    `Ctrl+Z fourteen times takes every one back: ${back.layers.length} layer${back.layers.length === 1 ? '' : 's'}, none an adjustment, the test picture normal at 100% with no mask`,
  );
}
