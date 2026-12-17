// The Layers and Adjustments panels (card rocketfactory-91): the session's layers, each shown or hidden by its eye and
// chosen by a press, the chosen one's blend mode and opacity over them; and the chosen adjustment layer's levels, curves
// or hue and saturation, set by sliders and moon glass's CurveEditor. Each change is one command, and one step of the
// history: a slider or a curve's point tells the engine as it is let go, never as it moves (by the keys, each press is
// let go at once, and is a step). What the panels show is the
// session's state, so an undo, a refusal or another door's change is drawn as the engine says it is.

import { useEffect, useRef, useState } from 'preact/hooks';
import type { CurvePoint } from 'moonglass/src/core/curve.ts';
import { useHeard } from 'moonglass/src/preact/index.ts';
import { CurveEditor } from 'moonglass/src/preact/curve.tsx';
import type { RfEngine } from './engine.ts';
import type { AdjustState, HandleInfo, LayerState, LevelsChannel } from './protocol.ts';

/** A blend mode's name as a person reads it: `hard-light` as "Hard light". */
export const blendLabel = (mode: string): string => (mode.charAt(0).toUpperCase() + mode.slice(1)).replace(/-/g, ' ');

/** The words of a handle's choice, as the engine's manifest lists them. */
function choices(engine: RfEngine, id: string, param: string): string[] {
  return engine.handles.find((one: HandleInfo) => one.id === id)?.params.find((one) => one.name === param)?.of ?? [];
}

/** Runs `line` on the document `generation` names, and says what the engine said where it refused. Once another file
 *  has opened it runs nothing: a control's change that comes after the open (a range fires one as it is taken away
 *  under a held pointer) is of a document now closed, and reaches nothing of the new one. */
async function run(engine: RfEngine, generation: number, line: string, say: (text: string) => void): Promise<void> {
  if (engine.generation !== generation) return;
  const done = await engine.command(line);
  if (!done.ok) say(done.said);
}

function chosenOf(engine: RfEngine): LayerState | undefined {
  return engine.state.layers.find((one) => one.id === engine.state.active);
}

// Both panels are made anew for each document (keyed on `generation`, which another file opened changes): a control
// held as it opened (the opacity slider, a layer's eye, an Adjustments button) is no longer the one under the pointer,
// and what it showed while dragged goes with it. What the old control still says as it is taken away is of the
// document it was made for (`run` drops it). An open that is refused changes nothing, and a drag kept through it lands
// on the document it began on.

export function LayersView({ engine, say }: { engine: RfEngine; say: (text: string) => void }) {
  useHeard((heard) => engine.listen(heard));
  return <LayersOf key={engine.generation} generation={engine.generation} engine={engine} say={say} />;
}

function LayersOf({ engine, generation, say }: { engine: RfEngine; generation: number; say: (text: string) => void }) {
  const layers = engine.state.layers;
  const chosen = chosenOf(engine);
  // The opacity shown while its slider is dragged; the engine's once the engine answers the drag let go, done or
  // refused. An answer to an older drag never clears a newer one (`drags` counts them).
  const [dragging, setDragging] = useState<number | null>(null);
  const drags = useRef(0);
  useEffect(() => setDragging(null), [chosen?.id, chosen?.opacity]);
  const opacity = Math.round((dragging ?? chosen?.opacity ?? 1) * 100);
  return (
    <div class="il rf-layers">
      <div class="il-bar">
        {chosen && (
          <>
            <select class="il-blend" aria-label="Blend mode" value={chosen.blend} onChange={(event) => void run(engine, generation, `raster.layer.blend layer=${chosen.id} mode=${event.currentTarget.value}`, say)}>
              {choices(engine, 'raster.layer.blend', 'mode').map((mode) => (
                <option key={mode} value={mode}>
                  {blendLabel(mode)}
                </option>
              ))}
            </select>
            <label class="il-opacity">
              Opacity
              <input
                type="range"
                min={0}
                max={100}
                value={opacity}
                aria-label="Layer opacity"
                onInput={(event) => {
                  drags.current += 1;
                  setDragging(Number(event.currentTarget.value) / 100);
                }}
                onChange={(event) => {
                  const drag = drags.current;
                  void run(engine, generation, `raster.layer.opacity layer=${chosen.id} opacity=${Number(event.currentTarget.value) / 100}`, say).then(() => drags.current === drag && setDragging(null));
                }}
              />
              <b>{opacity}%</b>
            </label>
          </>
        )}
      </div>
      <ul class="rf-list" aria-label="Layers">
        {layers.length ? (
          layers.map((one) => (
            <li key={one.id} data-layer={one.id} data-kind={one.kind} aria-current={one.id === engine.state.active ? 'true' : undefined} class={one.id === engine.state.active ? 'rf-active' : undefined} onClick={() => engine.generation === generation && void engine.command(`raster.layer.choose layer=${one.id}`)}>
              <button
                type="button"
                class="il-eye"
                aria-pressed={one.visible}
                aria-label={one.visible ? `Hide ${one.name}` : `Show ${one.name}`}
                onClick={(event) => {
                  event.stopPropagation();
                  void run(engine, generation, `raster.layer.visible layer=${one.id} visible=${!one.visible}`, say);
                }}
              >
                {one.visible ? '◉' : '○'}
              </button>
              <span class="il-name">{one.name}</span>
              <span class="il-meta">
                {[one.kind === 'adjustment' ? 'adjustment' : '', one.mask ? 'mask' : '', one.blend === 'normal' ? '' : blendLabel(one.blend), one.opacity < 1 ? `${Math.round(one.opacity * 100)}%` : ''].filter(Boolean).join(' · ')}
              </span>
            </li>
          ))
        ) : (
          <li class="rf-none">No document open</li>
        )}
      </ul>
    </div>
  );
}

type Channel = 'rgb' | 'r' | 'g' | 'b';
const CHANNELS: [Channel, string][] = [
  ['rgb', 'RGB'],
  ['r', 'Red'],
  ['g', 'Green'],
  ['b', 'Blue'],
];
const LEVELS_NAMES = ['input_black', 'input_white', 'gamma', 'output_black', 'output_white'] as const;
const LEVELS_LABELS = ['Input black', 'Input white', 'Gamma', 'Output black', 'Output white'];

/** A slider of one parameter: what it shows while dragged is its own, and the engine is told once as it is let go.
 *  Once the engine answers, done or refused, it shows the engine's value again, so a value refused is not left showing;
 *  an answer to an older drag never clears a newer one. A change from another door (an undo) shows at once. */
function Slider({ label, value, min, max, step, onSet }: { label: string; value: number; min: number; max: number; step: number; onSet: (value: number) => Promise<void> }) {
  const [moving, setMoving] = useState<number | null>(null);
  const drags = useRef(0);
  useEffect(() => setMoving(null), [value]);
  const shown = moving ?? value;
  return (
    <label class="rf-slider">
      <span>{label}</span>
      <input
        type="range"
        min={min}
        max={max}
        step={step}
        value={shown}
        aria-label={label}
        onInput={(event) => {
          drags.current += 1;
          setMoving(Number(event.currentTarget.value));
        }}
        onChange={(event) => {
          const drag = drags.current;
          void onSet(Number(event.currentTarget.value)).then(() => drags.current === drag && setMoving(null));
        }}
      />
      <b>{+shown.toFixed(3)}</b>
    </label>
  );
}

function ChannelChoice({ channel, setChannel }: { channel: Channel; setChannel: (one: Channel) => void }) {
  return (
    <select class="il-blend" aria-label="Channel" value={channel} onChange={(event) => setChannel(event.currentTarget.value as Channel)}>
      {CHANNELS.map(([value, name]) => (
        <option key={value} value={value}>
          {name}
        </option>
      ))}
    </select>
  );
}

/** A number as a command's word: short, and never in an exponent's form. */
const word = (value: number): string => String(Math.round(value * 10000) / 10000);

function Adjusting({ engine, generation, layer, adjust, say }: { engine: RfEngine; generation: number; layer: LayerState; adjust: AdjustState; say: (text: string) => void }) {
  const [channel, setChannel] = useState<Channel>('rgb');
  if (adjust.kind === 'levels') {
    const now: LevelsChannel = adjust[channel];
    const set = (at: number, value: number) => {
      const next = [...now];
      next[at] = value;
      const words = LEVELS_NAMES.map((name, i) => `${name}=${word(next[i]!)}`).join(' ');
      return run(engine, generation, `raster.adjust.levels layer=${layer.id} channel=${channel} ${words}`, say);
    };
    return (
      <div class="rf-adjust" data-adjust="levels">
        <ChannelChoice channel={channel} setChannel={setChannel} />
        {LEVELS_LABELS.map((label, i) => (
          <Slider key={`${channel}${i}`} label={label} value={now[i]!} min={i === 2 ? 0.1 : 0} max={i === 2 ? 10 : 1} step={i === 2 ? 0.01 : 0.001} onSet={(value) => set(i, value)} />
        ))}
      </div>
    );
  }
  if (adjust.kind === 'curves') {
    const points: CurvePoint[] = adjust[channel].map(([x, y]) => ({ x, y }));
    const axis = { min: 0, max: 1, step: 0.001 };
    return (
      <div class="rf-adjust" data-adjust="curves">
        <ChannelChoice channel={channel} setChannel={setChannel} />
        <CurveEditor
          key={`${layer.id}${channel}`}
          label={`Curves, ${CHANNELS.find(([one]) => one === channel)?.[1] ?? channel}`}
          points={points}
          x={axis}
          y={axis}
          shape="smooth"
          most={16}
          height={200}
          onChange={(next) => void run(engine, generation, `raster.adjust.curves layer=${layer.id} channel=${channel} points=${next.map((p) => `${word(p.x)},${word(p.y)}`).join(';')}`, say)}
        />
      </div>
    );
  }
  const values = { hue: adjust.hue, saturation: adjust.saturation, lightness: adjust.lightness };
  const set = (name: keyof typeof values, value: number) => {
    const next = { ...values, [name]: value };
    return run(engine, generation, `raster.adjust.hue-saturation layer=${layer.id} hue=${word(next.hue)} saturation=${word(next.saturation)} lightness=${word(next.lightness)}`, say);
  };
  return (
    <div class="rf-adjust" data-adjust="hue-saturation">
      <Slider label="Hue" value={values.hue} min={-180} max={180} step={1} onSet={(value) => set('hue', value)} />
      <Slider label="Saturation" value={values.saturation} min={-1} max={1} step={0.01} onSet={(value) => set('saturation', value)} />
      <Slider label="Lightness" value={values.lightness} min={-1} max={1} step={0.01} onSet={(value) => set('lightness', value)} />
    </div>
  );
}

export function AdjustmentsView({ engine, say }: { engine: RfEngine; say: (text: string) => void }) {
  useHeard((heard) => engine.listen(heard));
  return <AdjustmentsOf key={engine.generation} generation={engine.generation} engine={engine} say={say} />;
}

function AdjustmentsOf({ engine, generation, say }: { engine: RfEngine; generation: number; say: (text: string) => void }) {
  const chosen = chosenOf(engine);
  if (chosen?.adjust) return <Adjusting key={chosen.id} engine={engine} generation={generation} layer={chosen} adjust={chosen.adjust} say={say} />;
  return (
    <div class="rf-adjust rf-adjust-none">
      <p>{engine.state.open ? 'Add an adjustment layer above the chosen layer:' : 'No document open'}</p>
      {engine.state.open &&
        (
          [
            ['raster.adjust.levels', 'Levels'],
            ['raster.adjust.curves', 'Curves'],
            ['raster.adjust.hue-saturation', 'Hue/Saturation'],
          ] as const
        ).map(([id, name]) => (
          <button key={id} type="button" class="mg-button" onClick={() => void run(engine, generation, id, say)}>
            {name}
          </button>
        ))}
    </div>
  );
}
