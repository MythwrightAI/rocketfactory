// The image editor (host M1): moon glass's image-editor template, its data kept and its parts rocketfactory's own.
// The canvas is the engine's surface (`canvas.tsx`); every handle the engine's manifest lists is a command, in the
// palette and, with its keys, in the `?` sheet and a menu; the Layers and History panels show the session's state.

import { dock, group, split } from 'moonglass/src/core/dock.ts';
import type { MoonGlass } from 'moonglass/src/core/app.ts';
import { useHeard } from 'moonglass/src/preact/index.ts';
import type { Kit, Parts, Template } from 'moonglass/src/templates/kit.tsx';
import { imageInfo } from 'moonglass/src/templates/image/info.ts';
import type { ImageOptions } from 'moonglass/src/templates/image/info.ts';
import { CanvasView } from './canvas.tsx';
import type { RfEngine } from './engine.ts';
import type { HandleInfo } from './protocol.ts';

/** The keys each handle the page knows is given, as image editors key them; a handle not here is palette-only. */
export const HANDLE_KEYS: Record<string, string> = {
  'raster.document.open-test-image': 'mod+alt+o',
  'raster.history.undo': 'mod+z',
  'raster.history.redo': 'mod+shift+z',
  // Not Ctrl+Shift+N, which a browser keeps for its own new window.
  'raster.layer.add': 'alt+shift+n',
};

/** Which menu each handle is in, by the first word after the engine's. */
const MENUS: Record<string, string> = { document: 'File', history: 'Edit', layer: 'Layer' };

function LayersView({ engine }: { engine: RfEngine }) {
  useHeard((heard) => engine.listen(heard));
  const layers = engine.state.layers;
  return (
    <ul class="rf-list" aria-label="Layers">
      {layers.length ? layers.map((one) => <li key={one.id} data-layer={one.id}>{one.name}</li>) : <li class="rf-none">No document open</li>}
    </ul>
  );
}

function HistoryView({ engine }: { engine: RfEngine }) {
  useHeard((heard) => engine.listen(heard));
  const { undo, redo } = engine.state;
  return (
    <ul class="rf-list" aria-label="History">
      <li class="rf-none">Opened</li>
      {undo.map((label, i) => (
        <li key={`u${i}`} data-step="done">
          {label}
        </li>
      ))}
      {[...redo].reverse().map((label, i) => (
        <li key={`r${i}`} data-step="undone" class="rf-undone">
          {label}
        </li>
      ))}
    </ul>
  );
}

/** The template: moon glass's image editor's data, with the panels this editor has, and its parts. */
export function editorTemplate(engine: RfEngine): Template<ImageOptions> {
  return {
    ...imageInfo,
    description: 'An image editor on rocketfactory: the document drawn by the engine in a worker, every handle a command.',
    panels: imageInfo.panels.filter((one) => ['canvas', 'layers', 'history'].includes(one.id)),
    chrome: { bar: true, tools: false, options: false },
    dock: () => dock(split('s-main', 'row', { secondPx: 280 }, group('main', ['canvas']), split('s-side', 'column', { ratio: 0.5 }, group('upper', ['layers']), group('lower', ['history'])))),
    parts: (app: MoonGlass, _options: ImageOptions, kit: Kit): Parts => parts(app, kit, engine),
  };
}

function parts(app: MoonGlass, kit: Kit, engine: RfEngine): Parts {
  app.views.add({ id: 'canvas', title: 'Canvas', home: 'main', body: { kind: 'custom', component: () => <CanvasView app={app} engine={engine} /> } });
  app.views.add({ id: 'layers', title: 'Layers', home: 'upper', body: { kind: 'custom', component: () => <LayersView engine={engine} /> } });
  app.views.add({ id: 'history', title: 'History', home: 'lower', body: { kind: 'custom', component: () => <HistoryView engine={engine} /> } });
  const menus = new Map<string, string[]>([['File', []], ['Edit', []], ['Layer', []]]);
  for (const handle of engine.handles) {
    const key = HANDLE_KEYS[handle.id];
    app.commands.add({ id: handle.id, name: handle.title, run: () => void run(engine, handle, kit), paletteOnly: !key });
    if (key) kit.bind({ [key]: handle.id }, 'not-typing');
    const menu = MENUS[handle.id.split('.')[1] ?? ''] ?? 'Edit';
    menus.get(menu)?.push(handle.id);
  }
  return { menus: [...menus].map(([name, items]) => ({ name, items })) };
}

/** Runs a handle with its parameters' defaults, and says what it did. */
async function run(engine: RfEngine, handle: HandleInfo, kit: Kit): Promise<void> {
  const done = await engine.command(handle.id);
  kit.say(done.said);
}
