// The image editor (host M1): moon glass's image-editor template, its data kept and its parts rocketfactory's own.
// The canvas is the engine's surface (`canvas.tsx`); every handle the engine's manifest lists is a command, in the
// palette and, with its keys, in the `?` sheet and a menu; the Layers and History panels show the session's state.
// The photo editor's tools (card rocketfactory-49) are moon glass's tools, each keyed, in the rail down the left,
// their settings in the options bar; a tool's handle, run from the palette, chooses the tool. A click on a layer
// chooses the one strokes paint. File > Open opens a file in a worker of its own, and the Export panel exports the
// picture, its one press asking where to save (card rocketfactory-91).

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
import { ExportView, pickAndOpen } from './files.tsx';
import { AdjustmentsView, LayersView } from './layers.tsx';
import { Transforming } from './selection.tsx';
import { gesture, Settings, TOOLS } from './tools.ts';

/** The keys each handle the page knows is given, as image editors key them; a handle not here is palette-only. */
export const HANDLE_KEYS: Record<string, string> = {
  'raster.document.open-test-image': 'mod+alt+o',
  // The Export panel, whose press asks where to save: a key alone cannot open a save dialog after a long wait.
  'raster.document.export': 'mod+shift+e',
  'raster.history.undo': 'mod+z',
  'raster.history.redo': 'mod+shift+z',
  // Not Ctrl+Shift+N, which a browser keeps for its own new window.
  'raster.layer.add': 'alt+shift+n',
  'raster.select.all': 'mod+a',
  'raster.select.none': 'mod+d',
  'raster.select.invert': 'mod+shift+i',
  'raster.select.feather': 'shift+f6',
  'raster.select.grow': 'mod+alt+=',
  'raster.select.shrink': 'mod+alt+-',
  'raster.select.transform': 'mod+t',
};

/** Which menu each handle is in, by the first word after the engine's; a tool's handle is in none, the rail has it. */
const MENUS: Record<string, string> = { document: 'File', history: 'Edit', layer: 'Layer', adjust: 'Layer', select: 'Select' };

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
    panels: [...imageInfo.panels.filter((one) => ['canvas', 'layers', 'adjustments', 'history'].includes(one.id)), { id: 'export', title: 'Export', kind: 'props', home: 'lower' }],
    chrome: { bar: true, tools: true, options: true },
    dock: () => dock(split('s-main', 'row', { secondPx: 280 }, group('main', ['canvas']), split('s-side', 'column', { ratio: 0.36 }, group('upper', ['layers']), split('s-low', 'column', { ratio: 0.6 }, group('middle', ['adjustments']), group('lower', ['history', 'export']))))),
    parts: (app: MoonGlass, _options: ImageOptions, kit: Kit): Parts => parts(app, kit, engine),
  };
}

function parts(app: MoonGlass, kit: Kit, engine: RfEngine): Parts {
  const settings = new Settings();
  const transform = new Transforming();
  app.views.add({ id: 'canvas', title: 'Canvas', home: 'main', body: { kind: 'custom', component: () => <CanvasView app={app} engine={engine} settings={settings} transform={transform} say={kit.say} /> } });
  app.views.add({ id: 'layers', title: 'Layers', home: 'upper', body: { kind: 'custom', component: () => <LayersView engine={engine} say={kit.say} /> } });
  app.views.add({ id: 'adjustments', title: 'Adjustments', home: 'middle', body: { kind: 'custom', component: () => <AdjustmentsView engine={engine} say={kit.say} /> } });
  app.views.add({ id: 'history', title: 'History', home: 'lower', body: { kind: 'custom', component: () => <HistoryView engine={engine} /> } });
  app.views.add({ id: 'export', title: 'Export', home: 'lower', body: { kind: 'custom', component: () => <ExportView engine={engine} say={kit.say} /> } });
  for (const tool of TOOLS) app.tools.add({ id: tool.id, name: tool.name, key: tool.key });
  app.useTool('brush');
  const menus = new Map<string, string[]>([['File', ['rf.document.open']], ['Edit', []], ['Select', []], ['Layer', []]]);
  app.commands.add({ id: 'rf.document.open', name: 'Open…', run: () => void pickAndOpen(engine, kit.say) });
  kit.bind({ 'mod+o': 'rf.document.open' }, 'not-typing');
  for (const handle of engine.handles) {
    const key = HANDLE_KEYS[handle.id];
    const tool = TOOLS.find((one) => one.handle === handle.id);
    // The transform's handle begins one to set by its box and handles; Enter applies it.
    const begin = () => {
      const bounds = engine.state.selection;
      if (!bounds) return void kit.say('Nothing is selected to transform: select something first.');
      transform.begin({ x0: bounds[0], y0: bounds[1], x1: bounds[2], y1: bounds[3] });
    };
    const runs = tool ? () => app.useTool(tool.id) : handle.id === 'raster.select.transform' ? begin : handle.id === 'raster.document.export' ? () => app.openView('export') : () => void run(engine, handle, kit, settings);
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
  // A transform is of the selection it began from: any change of that selection (undo, redo, Ctrl+D, Ctrl+A, a new
  // marquee, its own applying) ends it, heard here alone, as the worker hands the change over. A change answered
  // before the transform began is the one it began from.
  engine.onSelection(() => {
    if (transform.now && transform.began < engine.doneAt) transform.end();
  });
  // Enter, Esc and Backspace act on the gesture under way: the transform being set, else the polygonal lasso.
  let applying = false;
  const apply = () => {
    if (transform.now) {
      if (applying) return true;
      // Nothing set is nothing done: no step, and what can be redone is kept.
      if (transform.idle()) return (transform.end(), true);
      applying = true;
      const setting = transform.now;
      // The box and the ants stay as set until the command is answered, so nothing jumps back first. Refused, it stays
      // open to be set again; applied, the selection it changed ends it.
      void engine.command(transform.line()).then((done) => {
        applying = false;
        if (!done.ok) kit.say(done.said);
        else if (transform.now === setting) transform.end();
      });
      return true;
    }
    return gesture.apply?.() ?? false;
  };
  const cancel = () => (transform.now ? (transform.end(), true) : (gesture.cancel?.() ?? false));
  app.commands.add({ id: 'rf.apply', name: 'Apply the transform, or close the polygon', run: apply });
  app.commands.add({ id: 'rf.cancel', name: 'Cancel the transform, or let the polygon go', run: cancel });
  app.commands.add({ id: 'rf.back', name: "Take back the polygon's last point", run: () => gesture.back?.() ?? false });
  app.commands.add({ id: 'rf.selection.mask', name: 'Show the selection as a tinted mask, or as marching ants', run: () => ((settings.mask = !settings.mask), settings.tell()) });
  kit.bind({ enter: 'rf.apply', escape: 'rf.cancel', backspace: 'rf.back', q: 'rf.selection.mask' }, 'not-typing');
  menus.get('Select')?.push('-', 'rf.selection.mask');
  // A mask from the selection, beside the mask handle the palette runs with its default (showing all).
  app.commands.add({ id: 'rf.mask.selection', name: 'Add a layer mask from the selection', run: () => void engine.command('raster.layer.mask from=selection').then((done) => kit.say(done.said)), paletteOnly: true });
  menus.get('Layer')?.push('-', 'rf.mask.selection');
  return {
    menus: [...menus].map(([name, items]) => ({ name, items })),
    tools: () => <ToolsRail app={app} />,
    options: () => <OptionsBar app={app} settings={settings} transform={transform} />,
  };
}

/** Runs a handle, the feather with the options bar's radius and the rest with their parameters' defaults, and says
 *  what it did. */
async function run(engine: RfEngine, handle: HandleInfo, kit: Kit, settings: Settings): Promise<void> {
  const by: Record<string, number> = { 'raster.select.feather': settings.feather, 'raster.select.grow': settings.by, 'raster.select.shrink': settings.by };
  const line = handle.id in by ? `${handle.id} radius=${by[handle.id]}` : handle.id;
  const done = await engine.command(line);
  kit.say(done.said);
}
