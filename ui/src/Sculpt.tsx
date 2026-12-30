import { ALT } from "./system";
import { useEffect } from "react";
import { type Catalog, type Falloff, type MaskEdit, send, type State } from "./engine";
import { Check, NumberField, Slider, Swatches } from "./fields";
import { hintKey } from "./settings";

export type BrushState = { tool: string; radius: number; strength: number; color: number; falloff: Falloff; detail: boolean };
export type Symmetry = { mirror: [boolean, boolean, boolean]; turns: number; axis: number; center: string };

/** Everything the pointer can do on a sculpt. */
export const BRUSHES: [key: string, name: string, about: string][] = [
  ["draw", "Draw", "Raises the surface"],
  ["clay", "Clay", "Adds flat layers, as if with clay"],
  ["smooth", "Smooth", "Evens the surface out"],
  ["grab", "Grab", "Pulls a piece of the surface along"],
  ["inflate", "Inflate", "Swells the surface up"],
  ["flatten", "Flatten", "Presses toward a level surface"],
  ["pinch", "Pinch", "Draws the surface together into a ridge"],
  ["crease", "Crease", "Cuts a sharp line"],
  ["scrape", "Scrape", "Takes off only what sticks out"],
  ["fill", "Fill", "Fills up only what lies deeper"],
  ["restore", "Restore", "Brings back the surface from before sculpting"],
];
export const COLORING: [key: string, name: string, about: string][] = [
  ["paint", "Brush", "Paints with the brush"],
  ["paintFace", "Whole face", "Click: paints everything up to the next edges"],
  ["paintColor", "Same color", "Click: paints over the color that is there, as far as it goes"],
  ["pick", "Pick color", "Click: takes the color from the surface"],
];
export const MASKING: [key: string, name: string, about: string][] = [
  ["mask", "Brush", `Protects what you brush over. Hold ${ALT} to free it.`],
  ["maskFace", "Whole face", "Click: protects everything up to the next edges. Hold Shift to free it."],
];
export const MASKS: [edit: MaskEdit, name: string, about: string][] = [
  ["invert", "Invert", "Protects everything else instead"],
  ["clear", "Clear", "Nothing is protected any more"],
  ["soften", "Soften", "Blurs the border of what is protected"],
  ["grow", "Grow", "Protects a little more all around"],
  ["shrink", "Shrink", "Protects a little less all around"],
  ["bottom", "Flat bottom", "Protects the underside, so that it keeps standing well"],
  ["otherColors", "Other colors", "Protects all that is painted in another color than the chosen one"],
];
const FALLOFFS: [Falloff, string][] = [["smooth", "Smooth"], ["round", "Round"], ["linear", "Straight"], ["sharp", "Sharp"], ["flat", "None"]];
export const DETAIL = [
  { label: "Low", triangles: 100_000 },
  { label: "Medium", triangles: 500_000 },
  { label: "High", triangles: 1_000_000 },
  { label: "Very high", triangles: 2_000_000 },
];
const isClick = (tool: string) => ["paintFace", "paintColor", "pick", "maskFace"].includes(tool);
const isColor = (tool: string) => COLORING.some(([t]) => t === tool);

type Setter = (change: Partial<BrushState>) => void;

export function SculptTools({ state, catalog, brush, set, symmetry, setSymmetry }: { state: State; catalog: Catalog; brush: BrushState; set: Setter; symmetry: Symmetry; setSymmetry: (s: Symmetry) => void }) {
  const button = ([key, name, about]: [string, string, string]) => (
    <button key={key} aria-pressed={brush.tool === key} title={about + hintKey(`brush.${key}`)} onClick={() => set({ tool: key })}>{name}</button>
  );
  const holding = MASKING.some(([t]) => t === brush.tool);
  return (
    <aside className="library" aria-label="Brushes">
      <section>
        <h2>Shape</h2>
        <div className="actions three">{BRUSHES.map(button)}</div>
      </section>
      <section>
        <h2>Brush</h2>
        {isClick(brush.tool) ? (
          <p className="hint first">Click the surface.</p>
        ) : (
          <>
            <Slider label="Size" unit="mm" min={0.5} max={60} step={0.5} value={brush.radius} onChange={(radius) => set({ radius })} />
            {brush.tool !== "paint" && !holding && <Slider label="Strength" unit="%" min={0} max={100} step={1} value={Math.round(brush.strength * 100)} onChange={(s) => set({ strength: s / 100 })} />}
            {brush.tool !== "paint" && (
              <label className="choice">
                Fade toward the rim
                <select value={brush.falloff} onChange={(e) => set({ falloff: e.target.value as Falloff })}>
                  {FALLOFFS.map(([key, name]) => <option key={key} value={key}>{name}</option>)}
                </select>
              </label>
            )}
            <Check label="Add detail under the brush" on={brush.detail} onChange={(detail) => set({ detail })} />
            {brush.detail && <p className="hint">Adds triangles after each stroke. The smaller the brush, the finer.</p>}
          </>
        )}
        <p className="hint">Hold Shift to smooth, {ALT} to push in. Drag empty space or right-drag to turn the view.</p>
      </section>
      <section>
        <h2>Color</h2>
        <div className="actions">{COLORING.map(button)}</div>
        <Swatches
          label="Paint color"
          colors={catalog.colors}
          value={brush.color}
          onChange={(color) => set({ color, ...(isColor(brush.tool) && brush.tool !== "pick" ? {} : { tool: "paint" }) })}
        />
      </section>
      <section>
        <h2>Protect</h2>
        <div className="actions">{MASKING.map(button)}</div>
        <div className="chips">
          {MASKS.map(([edit, name, about]) => (
            <button key={edit} title={about} disabled={!state.masked && ["clear", "soften", "grow", "shrink"].includes(edit)} onClick={() => send({ type: "mask", edit })}>{name}</button>
          ))}
        </div>
        <p className="hint">{state.masked ? "Brushes leave the dark areas alone." : "What you protect turns dark, and brushes leave it alone."}</p>
      </section>
      <SculptSymmetry value={symmetry} planes={state.planes} onChange={setSymmetry} />
    </aside>
  );
}

export function SculptPanel({ state, detail, setDetail }: { state: State; detail: number; setDetail: (n: number) => void }) {
  const { triangles, busy, guarded } = state;
  return (
    <section>
      {guarded && <p className="hint first">Only the outside can be sculpted. The darker places stay as they are so that everything still fits, and the wall never gets too thin.</p>}
      <h2>Even triangles</h2>
      <DetailChoice value={detail} onChange={setDetail} />
      <button className="wide" disabled={!!busy} onClick={() => send({ type: "remesh", triangles: detail })}>Remesh</button>
      <p className="hint">{guarded ? "Starts over with new triangles on the outside. Your sculpting stays." : "Evens out the triangles and joins parts that overlap. Colors stay."}</p>
      <h3>Fewer triangles</h3>
      <div className="triple below">
        {[0.5, 0.25, 0.1].map((k) => {
          const to = Math.max(1000, Math.round(triangles * k));
          return (
            <button key={k} disabled={!!busy || to >= triangles} title={`Leaves ${to.toLocaleString("en")} triangles`} onClick={() => send({ type: "reduce", triangles: to })}>
              {k * 100}%
            </button>
          );
        })}
      </div>
      <p className="hint">Keeps the shape, and leaves small triangles only where they matter. Now {triangles.toLocaleString("en")}.</p>
      <button className="wide" disabled={!!busy} onClick={() => send({ type: "speedTest" })}>Run speed test</button>
      <button className="primary wide" onClick={() => send({ type: "leaveSculpt" })}>Done sculpting</button>
    </section>
  );
}

function DetailChoice({ value, onChange }: { value: number; onChange: (v: number) => void }) {
  return (
    <div className="actions">
      {DETAIL.map((d) => (
        <button key={d.label} aria-pressed={value === d.triangles} onClick={() => onChange(d.triangles)}>
          {d.label}
          <small>{d.triangles >= 1e6 ? `${d.triangles / 1e6} million` : `${d.triangles / 1e3} thousand`}</small>
        </button>
      ))}
    </div>
  );
}

/** What a finished sculpt still knows about its original. */
export function SculptInfo({ info }: { info: NonNullable<NonNullable<State["details"]>["sculpt"]> }) {
  return (
    <section>
      <h2>Sculpt</h2>
      <Check label="Pause updates from the original" on={info.paused} onChange={(on) => send({ type: "pauseSculpt", step: info.step, on })} />
      <p className="hint">
        {info.paused
          ? info.behind ? "The original has changed. Turn this off to carry your sculpting over." : "It stays as it is, whatever happens to the original."
          : "When the original changes, it is remeshed and your sculpting and paint are put back."}
      </p>
      {info.lost > 0 && !info.paused && <p className="warning">Some sculpting found no place on the changed shape. Red dots mark where.</p>}
      {info.earlier && <button className="wide" title="Adds it as a body of its own, next to this one" onClick={() => send({ type: "bringBack", step: info.step })}>Bring back the earlier version</button>}
    </section>
  );
}

export const ColorDepth = ({ step, depth }: { step: number; depth: number }) => (
  <div className="numbers">
    <NumberField label="Depth of the colors" value={depth} onChange={(v) => v > 0 && send({ type: "setDepth", step, depth: v })} />
  </div>
);

const AXES = ["X", "Y", "Z"];
const SIDES = ["left and right", "front and back", "top and bottom"];

/** Repeats every brush touch on the other side, around an axis, or both. */
function SculptSymmetry({ value, planes, onChange }: { value: Symmetry; planes: State["planes"]; onChange: (s: Symmetry) => void }) {
  const gone = value.center.startsWith("plane:") && !planes.some((p) => `plane:${p.id}` === value.center);
  useEffect(() => {
    if (gone) onChange({ ...value, center: "middle" });
  }, [gone]);
  return (
    <section>
      <h2>Symmetry</h2>
      <p className="label">Mirror along</p>
      <div className="triple" role="group" aria-label="Mirror along">
        {AXES.map((a, i) => (
          <button
            key={a}
            aria-pressed={value.mirror[i]}
            title={`Sculpt ${SIDES[i]} at the same time`}
            onClick={() => onChange({ ...value, mirror: value.mirror.map((m, k) => (k === i ? !m : m)) as Symmetry["mirror"] })}
          >
            {a}
          </button>
        ))}
      </div>
      <Slider label="Repeat around" unit={value.turns === 1 ? "(off)" : "times"} min={1} max={32} step={1} value={value.turns} onChange={(turns) => onChange({ ...value, turns })} />
      {value.turns > 1 && (
        <div className="triple" role="group" aria-label="Turn around">
          {AXES.map((a, i) => (
            <button key={a} aria-pressed={value.axis === i} title={`Turn around ${a}`} onClick={() => onChange({ ...value, axis: i })}>{a}</button>
          ))}
        </div>
      )}
      <p className="label">Center</p>
      <select
        aria-label="Center of the symmetry"
        value={value.center}
        onChange={(e) => {
          const center = e.target.value;
          // A plane is usually chosen to mirror across it.
          const none = value.turns === 1 && !value.mirror.some((m) => m);
          onChange({ ...value, center, mirror: none && center.startsWith("plane:") ? [false, false, true] : value.mirror });
        }}
      >
        <option value="middle">Middle of the body</option>
        <option value="origin">Origin</option>
        {planes.map((p) => (
          <option key={p.id} value={`plane:${p.id}`}>{p.name}</option>
        ))}
      </select>
      <p className="hint">
        {value.center.startsWith("plane:") ? "Z mirrors across the plane itself, X and Y at right angles to it." : "Combine several at once. For a mirror at an angle, make a work plane first and choose it here."}
      </p>
    </section>
  );
}

