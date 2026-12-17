// The page (host M1): starts the engine's worker, mounts the editor, and opens the test picture unless `?open=0`.
// `?deadline=` and `?stopAt=` lower an open's deadline and when Stop is offered, in milliseconds, for a check.

import 'moonglass/src/templates/templates.css';
import 'moonglass/src/templates/image/image.css';
import './editor.css';
import { mountTemplate } from 'moonglass/src/templates/kit.tsx';
import { RfEngine } from './engine.ts';
import { editorTemplate } from './editor.tsx';
import { shownFrames, strokesShown } from './canvas.tsx';
import { measure } from './measure.ts';

const query = new URLSearchParams(location.search);
const root = document.getElementById('root')!;
try {
  // `?faults` lets a check ask the worker for a fault; `?faults=load` starts it from a script that is not there.
  const faults = query.get('faults');
  const script = faults === 'load' ? './no-such-worker.js' : './worker.js';
  const engine = await RfEngine.start(new URL(script, import.meta.url).href, new URL('./pkg/rocketfactory_wasm_bg.wasm', import.meta.url).href, 256, faults !== null);
  const lowered = (name: string, was: number) => {
    const asked = Number(query.get(name));
    return Number.isFinite(asked) && asked > 0 && asked < was ? asked : was;
  };
  engine.deadlineMs = lowered('deadline', engine.deadlineMs);
  engine.stopAtMs = lowered('stopAt', engine.stopAtMs);
  const handle = mountTemplate(editorTemplate(engine), root, { options: { title: 'rocketfactory', document: { name: 'test picture', width: 8192, height: 8192 } }, keep: false });
  (window as unknown as Record<string, unknown>).moonglassTemplate = handle;
  (window as unknown as Record<string, unknown>).moonglassDemo = { app: handle.app };
  (window as unknown as Record<string, unknown>).rocketfactory = { engine, shownFrames, strokesShown, measure };
  if (query.get('open') !== '0') {
    const side = Number(query.get('side') ?? 8192);
    const done = await engine.command(`raster.document.open-test-image width=${side} height=${side}`);
    if (done.ok) engine.name = 'test picture';
    (window as unknown as Record<string, unknown>).rocketfactoryOpened = done;
  }
  if (query.has('measure')) {
    const figures = await measure();
    const said = JSON.stringify(figures, null, 2);
    console.log(said);
    const shown = Object.assign(document.createElement('pre'), { id: 'rf-measured', textContent: said });
    shown.style.cssText = 'position:fixed;inset:auto 12px 40px auto;max-height:80vh;overflow:auto;z-index:99;padding:12px;background:#000c;color:#fff;font:12px monospace';
    document.body.append(shown);
  }
} catch (error) {
  root.textContent = (error as Error).message;
  root.dataset.failed = '';
}
