// The tools' rail and the options bar (card rocketfactory-49): moon glass's tool strip with the photo editor's tools,
// and the chosen tool's settings, the ones its handle takes, as moon glass's image editor lays them out.

import type { MoonGlass, Tool } from 'moonglass/src/core/app.ts';
import { ToolStrip, useHeard } from 'moonglass/src/preact/index.ts';
import type { Transforming } from './selection.tsx';
import type { CombineWord, Settings, ToolId } from './tools.ts';

const ICONS: Record<string, string> = {
  brush: 'M20.7 3.3a1 1 0 0 0-1.4 0L10 12.6l1.4 1.4 9.3-9.3a1 1 0 0 0 0-1.4zM8.6 13.4c-1.9 0-3.4 1.5-3.4 3.4 0 1.2-.8 2.1-2.2 2.6 1.1 1 2.5 1.6 4.1 1.6 2.6 0 4.6-2 4.6-4.6z',
  eraser: 'M16.2 3.6l4.2 4.2a2 2 0 0 1 0 2.8L11 20H6.5l-3-3a2 2 0 0 1 0-2.8L13.4 3.6a2 2 0 0 1 2.8 0zM9 11.6l-4.1 4.1 2.4 2.3h2.9l2.9-2.9z',
  smudge: 'M12 3c3 4 6 7.2 6 10.5A6 6 0 0 1 6 13.5C6 10.2 9 7 12 3zm0 3.4c-2 2.7-4 5-4 7.1a4 4 0 0 0 8 0c0-2.1-2-4.4-4-7.1z',
  marquee: 'M3 3h4v2H5v2H3zm6 0h6v2H9zm8 0h4v4h-2V5h-2zM3 9h2v6H3zm16 0h2v6h-2zM3 17h2v2h2v2H3zm16 0h2v4h-4v-2h2zM9 19h6v2H9z',
  lasso: 'M12 4c4.4 0 8 2.2 8 5s-3.6 5-8 5c-.8 0-1.6-.1-2.3-.2-.3 1.6-1.2 3.4-3.2 4.7l-1-1.6c1.3-.9 2-2 2.2-3.5C5.5 12.4 4 10.8 4 9c0-2.8 3.6-5 8-5zm0 2C8.7 6 6 7.4 6 9s2.7 3 6 3 6-1.4 6-3-2.7-3-6-3z',
  polygon: 'M5 4l14 3-3 11-9-2zm2 2.5L8.6 14l6-.2 2-7.6z',
  wand: 'M5 19l9.5-9.5 1.4 1.4L6.4 20.4zM16 3l.9 2.1L19 6l-2.1.9L16 9l-.9-2.1L13 6l2.1-.9zm4 6l.6 1.4L22 11l-1.4.6L20 13l-.6-1.4L18 11l1.4-.6zM10 2l.6 1.4L12 4l-1.4.6L10 6l-.6-1.4L8 4l1.4-.6z',
  hand: 'M9 3a1.5 1.5 0 0 1 3 0v7h1V4a1.5 1.5 0 0 1 3 0v6h1V6a1.5 1.5 0 0 1 3 0v8c0 4-3 7-7 7-2.4 0-4.4-1.2-5.7-3.1L4 13.6a1.5 1.5 0 0 1 2.5-1.6L8 14V5a1 1 0 0 1 1 0z',
};

function icon(tool: Tool) {
  return (
    <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">
      <path d={ICONS[tool.id] ?? ''} fill="currentColor" />
    </svg>
  );
}

export function ToolsRail({ app }: { app: MoonGlass }) {
  return <ToolStrip app={app} icon={icon} vertical label="Tools" />;
}

const HINTS: Record<ToolId, string> = {
  brush: '[ and ] change the size; a pen’s pressure sizes the dab and its tilt flattens it.',
  eraser: '[ and ] change the size.',
  smudge: '[ and ] change the size.',
  marquee: 'Drag a box: Shift adds, Alt takes away, both intersect. A click lets the selection go.',
  lasso: 'Drag round what to select: Shift adds, Alt takes away, both intersect.',
  polygon: 'Click for each corner; a double click, a click on the first or Enter closes it. Backspace takes one back.',
  wand: 'Click to select like colours: Shift adds, Alt takes away, both intersect.',
  hand: 'Drag to pan. Hold Space with any tool to pan too.',
};

export function OptionsBar({ app, settings, transform }: { app: MoonGlass; settings: Settings; transform: Transforming }) {
  useHeard((heard) => app.listen(heard));
  useHeard((heard) => settings.listen(heard));
  useHeard((heard) => transform.listen(heard));
  if (transform.now) {
    const t = transform.now;
    return (
      <>
        <span class="io-tool">Transform</span>
        <span class="io-hint">
          {Math.round(t.sx * 1000) / 10}% × {Math.round(t.sy * 1000) / 10}%, moved {Math.round(t.dx)}, {Math.round(t.dy)}
        </span>
        <label class="io-range">
          Turn
          <input type="number" step="1" min="-360" max="360" value={t.angle} aria-label="Turn, degrees clockwise" onInput={(event) => ((t.angle = Number(event.currentTarget.value) || 0), transform.tell())} />°
        </label>
        <button type="button" class="io-button io-apply" onClick={() => app.run('rf.apply')}>
          Apply (Enter)
        </button>
        <button type="button" class="io-button" onClick={() => app.run('rf.cancel')}>
          Cancel (Esc)
        </button>
        <span class="io-hint">Drag the box to move it, a handle to size it.</span>
      </>
    );
  }
  const tool = (app.tool ?? 'brush') as ToolId;
  const name = app.tools.get(tool)?.name ?? tool;
  const range = (label: string, value: number, min: number, max: number, set: (n: number) => void, shown: string) => (
    <label class="io-range">
      {label}
      <input type="range" min={min} max={max} value={value} aria-label={label} onInput={(event) => (set(Number(event.currentTarget.value)), settings.tell())} />
      <b>{shown}</b>
    </label>
  );
  const percent = (label: string, value: number, set: (n: number) => void, least = 0) => range(label, Math.round(value * 100), least, 100, (n) => set(n / 100), `${Math.round(value * 100)}%`);
  const combine = (
    <label class="io-range">
      Combine
      <select value={settings.combine} aria-label="Combine" onChange={(event) => ((settings.combine = event.currentTarget.value as CombineWord), settings.tell())}>
        {['replace', 'add', 'subtract', 'intersect'].map((one) => (
          <option key={one} value={one}>
            {one}
          </option>
        ))}
      </select>
    </label>
  );
  const brush = tool === 'brush' || tool === 'eraser' || tool === 'smudge';
  return (
    <>
      <span class="io-tool">{name}</span>
      {brush && range('Size', settings.radius * 2, 1, 600, (n) => (settings.radius = Math.max(0.5, n / 2)), `${settings.radius * 2} px`)}
      {brush && percent('Hardness', settings.hardness, (n) => (settings.hardness = n))}
      {(tool === 'brush' || tool === 'eraser') && percent('Opacity', settings.opacity, (n) => (settings.opacity = n), 1)}
      {tool === 'brush' && percent('Flow', settings.flow, (n) => (settings.flow = n), 1)}
      {tool === 'smudge' && percent('Strength', settings.strength, (n) => (settings.strength = n))}
      {tool === 'brush' && (
        <span class="io-swatches">
          <input type="color" value={settings.colour} aria-label="Brush colour" onInput={(event) => ((settings.colour = event.currentTarget.value), settings.tell())} />
        </span>
      )}
      {brush && (
        <label class="io-range">
          <input type="checkbox" checked={settings.pressure} aria-label="Size follows pressure" onChange={(event) => ((settings.pressure = event.currentTarget.checked), settings.tell())} />
          Pressure
        </label>
      )}
      {tool === 'marquee' && (
        <label class="io-range">
          Shape
          <select value={settings.shape} aria-label="Shape" onChange={(event) => ((settings.shape = event.currentTarget.value as 'rectangle' | 'ellipse'), settings.tell())}>
            <option value="rectangle">rectangle</option>
            <option value="ellipse">ellipse</option>
          </select>
        </label>
      )}
      {tool === 'wand' && percent('Tolerance', settings.tolerance, (n) => (settings.tolerance = n))}
      {tool === 'wand' && (
        <label class="io-range">
          <input type="checkbox" checked={settings.contiguous} aria-label="Joined only" onChange={(event) => ((settings.contiguous = event.currentTarget.checked), settings.tell())} />
          Joined only
        </label>
      )}
      {(tool === 'marquee' || tool === 'lasso' || tool === 'polygon' || tool === 'wand') && combine}
      {(tool === 'marquee' || tool === 'lasso' || tool === 'polygon' || tool === 'wand') && range('Feather', settings.feather, 0, 250, (n) => (settings.feather = n), `${settings.feather} px (Shift+F6)`)}
      {(tool === 'marquee' || tool === 'lasso' || tool === 'polygon' || tool === 'wand') && range('Grow or shrink by', settings.by, 0, 100, (n) => (settings.by = n), `${settings.by} px`)}
      <span class="io-hint">{HINTS[tool] ?? ''}</span>
    </>
  );
}
