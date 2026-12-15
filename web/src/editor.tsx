// The image editor (host M1): moon glass's image-editor template, its data kept and its parts rocketfactory's own.
// The canvas is the engine's surface (`canvas.tsx`); every handle the engine's manifest lists is a command, in the
// palette and, with its keys, in the `?` sheet and a menu; the Layers and History panels show the session's state.
// The photo editor's tools (card rocketfactory-49) are moon glass's tools, each keyed, in the rail down the left,
// their settings in the options bar; a tool's handle, run from the palette, chooses the tool. A click on a layer
// chooses the one strokes paint.

import { dock, group, split } from 'moonglass/src/core/dock.ts';
import type { MoonGlass } from 'moonglass/src/core/app.ts';
import { useHeard } from 'moonglass/src/preact/index.ts';
import type { Kit, Parts, Template } from 'moonglass/src/templates/kit.tsx';
import { imageInfo } from 'moonglass/src/templates/image/info.ts';
import type { ImageOptions } from 'moonglass/src/templates/image/info.ts';
import { CanvasView } from './canvas.tsx';
import type { RfEngine } from './engine.ts';
import { OptionsBar, ToolsRail } from './options.tsx';
import type { HandleInfo } from './protocol.ts';
import { Settings, TOOLS } from './tools.ts';

/** The keys each handle the page knows is given, as image editors key them; a handle not here is palette-only. */
export const HANDLE_KEYS: Record<string, string> = {
  'raster.document.open-test-image': 'mod+alt+o',
  'raster.history.undo': 'mod+z',
  'raster.history.redo': 'mod+shift+z',
  // Not Ctrl+Shift+N, which a browser keeps for its own new window.
  'raster.layer.add': 'alt+shift+n',
  'raster.select.all': 'mod+a',
  'raster.select.none': 'mod+d',
  'raster.select.invert': 'mod+shift+i',
  'raster.select.feather': 'shift+f6',
};

/** Which menu each handle is in, by the first word after the engine's; a tool's handle is in none, the rail has it. */
const MENUS: Record<string, string> = { document: 'File', history: 'Edit', layer: 'Layer', select: 'Select' };

function LayersView({ engine }: { engine: RfEngine }) {
  useHeard((heard) => engine.listen(heard));
  const layers = engine.state.layers;
  return (
    <ul class="rf-list" aria-label="Layers">
      {layers.length ? (
        layers.map((one) => (
          <li key={one.id} data-layer={one.id} aria-current={one.id === engine.state.active ? 'true' : undefined} class={one.id === engine.state.active ? 'rf-active' : undefined} onClick={() => void engine.command(`raster.layer.choose layer=${one.id}`)}>
            {one.name}
          </li>
        ))
      ) : (
        <li class="rf-none">No document open</li>
      )}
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
    chrome: { bar: true, tools: true, options: true },
    dock: () => dock(split('s-main', 'row', { secondPx: 280 }, group('main', ['canvas']), split('s-side', 'column', { ratio: 0.5 }, group('upper', ['layers']), group('lower', ['history'])))),
    parts: (app: MoonGlass, _options: ImageOptions, kit: Kit): Parts => parts(app, kit, engine),
  };
}

function parts(app: MoonGlass, kit: Kit, engine: RfEngine): Parts {
  const settings = new Settings();
  app.views.add({ id: 'canvas', title: 'Canvas', home: 'main', body: { kind: 'custom', component: () => <CanvasView app={app} engine={engine} settings={settings} say={kit.say} /> } });
  app.views.add({ id: 'layers', title: 'Layers', home: 'upper', body: { kind: 'custom', component: () => <LayersView engine={engine} /> } });
  app.views.add({ id: 'history', title: 'History', home: 'lower', body: { kind: 'custom', component: () => <HistoryView engine={engine} /> } });
  for (const tool of TOOLS) app.tools.add({ id: tool.id, name: tool.name, key: tool.key });
  app.useTool('brush');
  const menus = new Map<string, string[]>([['File', []], ['Edit', []], ['Select', []], ['Layer', []]]);
  for (const handle of engine.handles) {
    const key = HANDLE_KEYS[handle.id];
    const tool = TOOLS.find((one) => one.handle === handle.id);
    const runs = tool ? () => app.useTool(tool.id) : () => void run(engine, handle, kit, settings);
    app.commands.add({ id: handle.id, name: handle.title, run: runs, paletteOnly: !key });
    if (key) kit.bind({ [key]: handle.id }, 'not-typing');
    if (!tool) menus.get(MENUS[handle.id.split('.')[1] ?? ''] ?? 'Edit')?.push(handle.id);
  }
  const resize = (by: number) => () => {
    settings.radius = Math.min(500, Math.max(0.5, Math.round(settings.radius * by * 2) / 2));
    settings.tell();
  };
  app.commands.add({ id: 'rf.brush.bigger', name: 'Bigger brush', run: resize(1.2) });
  app.commands.add({ id: 'rf.brush.smaller', name: 'Smaller brush', run: resize(1 / 1.2) });
  kit.bind({ ']': 'rf.brush.bigger', '[': 'rf.brush.smaller' }, 'not-typing');
  return {
    menus: [...menus].map(([name, items]) => ({ name, items })),
    tools: () => <ToolsRail app={app} />,
    options: () => <OptionsBar app={app} settings={settings} />,
  };
}

/** Runs a handle, the feather with the options bar's radius and the rest with their parameters' defaults, and says
 *  what it did. */
async function run(engine: RfEngine, handle: HandleInfo, kit: Kit, settings: Settings): Promise<void> {
  const line = handle.id === 'raster.select.feather' ? `${handle.id} radius=${settings.feather}` : handle.id;
  const done = await engine.command(line);
  kit.say(done.said);
}
