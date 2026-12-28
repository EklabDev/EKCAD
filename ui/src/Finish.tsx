import { save } from "@tauri-apps/plugin-dialog";
import { useEffect, useRef, useState } from "react";
import { type Amount, type Checked, type Filament, send, type State } from "./engine";
import { Dialog, NumberField, toClipboard } from "./fields";
import { area, length, output, putOutput, sameSpool, show, sizes, spools, unit } from "./settings";

const AXES = ["X", "Y", "Z"];
const many = (n: number) => n.toLocaleString("en");

// ---- Files for printing ----

const FORMATS = [
  ["3mf", "3MF", "Bodies with names and colors. Best for printing."],
  ["stl", "STL", "Shape only, for any slicer."],
  ["glb", "GLB", "With colors, for game engines and web pages."],
  ["step", "STEP", "Exact solids for other CAD apps. Sculpts, threads and other meshes are left out."],
] as const;
const QUALITY = [["draft", "Draft"], ["normal", "Normal"], ["fine", "Fine"]] as const;
const LIMITS = [null, 50_000, 100_000, 250_000, 500_000, 1_000_000];
const BEDS: [number, number, number][] = [[180, 180, 180], [220, 220, 250], [256, 256, 256], [300, 300, 300], [350, 320, 325]];

export function Printer() {
  const { bed, thin } = output.use();
  unit.use();
  const known = BEDS.some((b) => b.join() === bed.join());
  const [own, setOwn] = useState(!known);
  return (
    <>
      <label className="choice">
        Largest print, width × depth × height
        <select
          value={own ? "own" : bed.join()}
          onChange={(e) => {
            setOwn(e.target.value === "own");
            if (e.target.value !== "own") putOutput({ bed: BEDS.find((b) => b.join() === e.target.value)! });
          }}
        >
          {BEDS.map((b) => <option key={b.join()} value={b.join()}>{sizes(b)}</option>)}
          <option value="own">Other</option>
        </select>
      </label>
      <div className="numbers">
        {own && ["Width", "Depth", "Height"].map((name, i) => (
          <NumberField key={name} label={name} value={bed[i]} onChange={(v) => v >= 10 && v <= 2000 && putOutput({ bed: bed.map((b, k) => (k === i ? v : b)) as typeof bed })} />
        ))}
        <NumberField label="Thinnest wall" value={thin} onChange={(v) => v >= 0.1 && v <= 10 && putOutput({ thin: v })} />
      </div>
    </>
  );
}

/** One line for what may go wrong with a body, or that it is fine. */
function verdict(c: Checked) {
  const list = [
    ...(c.closed ? [] : ["has holes in its surface"]),
    ...(c.fits ? [] : [`is too large: ${sizes(c.size)}`]),
    ...(c.thin > 0.0005 ? ["has walls that are too thin, marked red"] : []),
  ];
  return list.length > 0 ? list.join(", ") : null;
}

export function Findings({ check }: { check: Checked[] }) {
  return (
    <ul className="findings">
      {check.map((c) => {
        const wrong = verdict(c);
        return (
          <li key={c.id.join()} data-wrong={wrong !== null}>
            <span>{c.name}{wrong && <small>{wrong}</small>}</span>
            <span>{wrong ? "Check" : "Good"}</span>
          </li>
        );
      })}
    </ul>
  );
}

export function ExportDialog({ state, name, onClose }: { state: State; name: string; onClose: () => void }) {
  const [format, setFormat] = useState<(typeof FORMATS)[number][0]>("3mf");
  const picked = state.selection.length > 0;
  const [selected, setSelected] = useState(false);
  const o = output.use();
  const { check, busy } = state;
  useEffect(() => send({ type: "checkPrint", selected }), [o, selected]);
  // The check is thrown away when a new shape comes.
  useEffect(() => {
    if (!check && !busy && !state.warning) send({ type: "checkPrint", selected });
  }, [!check, busy]);
  const old = state.steps.filter((s) => s.kind === "scad" && s.active && !s.suppressed && s.problem);
  const total = check?.reduce((n, c) => n + c.triangles, 0) ?? 0;
  const about = FORMATS.find((f) => f[0] === format)!;
  async function write(open: boolean) {
    const kind = open ? "3mf" : format;
    const path = await save({ defaultPath: `${name}.${kind}`, filters: [{ name: kind.toUpperCase(), extensions: [kind] }] });
    if (!path) return;
    send({ type: "export", path, open, selected });
    onClose();
  }
  return (
    <Dialog title="Export" wide onClose={onClose}>
      <div className="pair" role="group" aria-label="Format">
        {FORMATS.map(([key, label]) => <button key={key} aria-pressed={format === key} onClick={() => setFormat(key)}>{label}</button>)}
      </div>
      <p className="hint">{about[2]}</p>
      <div className="halves">
        <div>
          <label className="choice">
            What
            <select value={String(selected)} onChange={(e) => setSelected(e.target.value === "true")}>
              <option value="false">Everything that is shown</option>
              <option value="true" disabled={!picked}>Only what is selected</option>
            </select>
          </label>
          {format !== "step" && (
            <>
              <label className="choice">
                Round shapes
                <select value={o.quality} onChange={(e) => putOutput({ quality: e.target.value as typeof o.quality })}>
                  {QUALITY.map(([key, label]) => <option key={key} value={key}>{label}</option>)}
                </select>
              </label>
              <label className="choice">
                At most
                <select value={String(o.triangles)} onChange={(e) => putOutput({ triangles: e.target.value === "null" ? null : Number(e.target.value) })}>
                  {LIMITS.map((n) => <option key={String(n)} value={String(n)}>{n === null ? "As many as needed" : `${many(n)} triangles`}</option>)}
                </select>
              </label>
            </>
          )}
          <Printer />
        </div>
        <div aria-live="polite">
          <h3>Print check</h3>
          {check ? <Findings check={check} /> : <p className="hint">{state.warning ?? "Checking…"}</p>}
          {state.running ? (
            <p className="warning">OpenSCAD is still making the new shape. Exporting waits for it.</p>
          ) : (
            old.map((s) => <p key={s.id} className="warning">{s.name}: {s.problem} What you export is the shape from before.</p>)
          )}
          {check && format !== "step" && <p className="hint">{many(total)} triangles. Small holes in the surface are closed while exporting.</p>}
        </div>
      </div>
      <div className="answers">
        <button onClick={onClose}>Cancel</button>
        <span className="space" />
        <button disabled={state.running || (!!busy && !check)} onClick={() => void write(true)}>Open in Bambu Studio</button>
        <button className="primary" disabled={state.running || (!!busy && !check)} onClick={() => void write(false)}>Export {about[1]}</button>
      </div>
    </Dialog>
  );
}

/** What the check found stays in sight until the design changes. */
export function PrintCheck({ check }: { check: Checked[] }) {
  return (
    <section>
      <h2>Print check</h2>
      <Findings check={check} />
      <button className="wide" onClick={() => putOutput({})}>Hide</button>
    </section>
  );
}

// ---- Filaments ----

const hex = (c: number[]) => `#${c.map((v) => v.toString(16).padStart(2, "0")).join("")}`;

export function FilamentDialog({ filaments, onClose }: { filaments: Filament[]; onClose: () => void }) {
  const [list, setList] = useState(filaments);
  const set = (i: number, change: Partial<Filament>) => setList(list.map((f, k) => (k === i ? { ...f, ...change } : f)));
  return (
    <Dialog title="Your filaments" onClose={onClose}>
      <p>Tick what is in the printer. Only those are offered as colors. Changing a color here changes it everywhere in the design.</p>
      <ul className="spools">
        {list.map((f, i) => (
          <li key={i}>
            <input type="checkbox" aria-label={`${f.name} is in the printer`} checked={f.loaded} onChange={(e) => set(i, { loaded: e.target.checked })} />
            <input
              type="color"
              aria-label={`Color of ${f.name}`}
              value={hex(f.color)}
              onChange={(e) => set(i, { color: [1, 3, 5].map((k) => parseInt(e.target.value.slice(k, k + 2), 16)) as Filament["color"] })}
            />
            <input type="text" aria-label={`Name of filament ${i + 1}`} value={f.name} maxLength={40} onChange={(e) => set(i, { name: e.target.value })} />
          </li>
        ))}
      </ul>
      <div className="answers">
        <span className="space" />
        <button onClick={onClose}>Cancel</button>
        <button
          className="primary"
          disabled={!list.some((f) => f.loaded) || list.some((f) => f.name.trim() === "")}
          onClick={() => {
            // Another color is another filament, which nobody has measured yet.
            const now = list.map((f, i) => (String(f.color) === String(filaments[i].color) ? f : { ...f, light: undefined }));
            // A value from another design stays saved.
            const kept = spools.get() ?? [];
            spools.set(now.map((f) => ({ ...f, light: f.light ?? kept.find((k) => sameSpool(k, f))?.light })));
            send({ type: "filaments", filaments: now });
            onClose();
          }}
        >
          Save
        </button>
      </div>
    </Dialog>
  );
}

// ---- Measuring, lining up, looking inside ----

const HINTS = ["Click an edge, a face or a corner.", "Click a second one for the distance and the angle between them. Hold Shift to add up any number.", "Click again to start over. Shift-click adds one or takes it away."];
const FEW = 5;

/** A result with everything that is known of it, for use elsewhere. */
const plain = (a: Amount) => {
  const inches = unit.get() === "in";
  if ("mm" in a) return show(inches ? a.mm / 25.4 : a.mm, 6);
  return "mm2" in a ? show(inches ? a.mm2 / 645.16 : a.mm2, 6) : show(a.degrees, 6);
};

export function InspectCard({ measured: m }: { measured: NonNullable<State["measured"]> }) {
  unit.use();
  const [copied, setCopied] = useState<string | null>(null);
  const timer = useRef(0);
  const copy = async (label: string, text: string) => {
    if (!(await toClipboard(text))) return;
    setCopied(label);
    clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setCopied(null), 1200);
  };
  const told = (a: Amount) => ("mm" in a ? length(a.mm) : "mm2" in a ? area(a.mm2) : `${show(a.degrees, 2)}°`);
  return (
    <div className="card inspect" role="group" aria-label="Inspect">
      <h2>Inspect</h2>
      {m.items.length > 0 && (
        <ul className="picked">
          {m.items.slice(0, FEW).map((name, i) => <li key={i}>{name}</li>)}
          {m.items.length > FEW && <li>and {m.items.length - FEW} more</li>}
        </ul>
      )}
      {m.rows.length > 0 && (
        <dl className="facts" aria-live="polite">
          {m.rows.map(([label, amount]) => (
            <div key={label}>
              <dt>{label}</dt>
              <dd>
                <button title={`Copy ${plain(amount)}`} onClick={() => void copy(label, plain(amount))}>{copied === label ? "Copied" : told(amount)}</button>
              </dd>
            </div>
          ))}
        </dl>
      )}
      {m.note && <p className="hint">{m.note}</p>}
      <p className="hint">{HINTS[Math.min(2, m.spots)]}</p>
      <div className="answers">
        <button disabled={m.spots === 0} onClick={() => send({ type: "clearMeasure" })}>Clear</button>
        <button disabled={m.rows.length === 0} title="Copy all values, for a table" onClick={() => void copy("", m.rows.map(([l, a]) => `${l}\t${plain(a)}`).join("\n"))}>{copied === "" ? "Copied" : "Copy all"}</button>
        <span className="space" />
        <button onClick={() => send({ type: "mode", mode: "select" })}>Done</button>
      </div>
    </div>
  );
}

export function SectionCard({ section: s }: { section: NonNullable<State["section"]> }) {
  const set = (change: Partial<{ axis: number; at: number | null; flip: boolean }>) => send({ type: "section", section: { axis: s.axis, at: s.at, flip: s.flip, ...change } });
  const [low, high] = s.range;
  // The slider follows the hand, not what comes back a moment later.
  const [at, setAt] = useState(s.at);
  const held = useRef(false);
  useEffect(() => {
    if (!held.current) setAt(s.at);
  }, [s.at]);
  return (
    <div className="card" role="group" aria-label="Look inside">
      <h2>Look inside</h2>
      <div className="triple">
        {AXES.map((a, i) => <button key={a} aria-pressed={s.axis === i} title={`Cut across ${a}`} onClick={() => set({ axis: i, at: null })}>{a}</button>)}
        <button title="Show the other half" aria-pressed={s.flip} onClick={() => set({ flip: !s.flip })}>Flip</button>
      </div>
      <input
        type="range"
        aria-label="Where to cut"
        min={low}
        max={high}
        step={(high - low) / 400 || 1}
        value={at}
        onPointerDown={() => (held.current = true)}
        onPointerUp={() => (held.current = false)}
        onChange={(e) => {
          setAt(Number(e.target.value));
          set({ at: Number(e.target.value) });
        }}
      />
      <div className="numbers">
        <NumberField label="Cut at" value={s.at} onChange={(v) => set({ at: v })} />
      </div>
      <p className="hint">Only the view is cut, not the design.</p>
      <button className="wide" onClick={() => send({ type: "section", section: null })}>Close the cut</button>
    </div>
  );
}

const SIDES = [["Left", "Middle", "Right"], ["Front", "Middle", "Back"], ["Bottom", "Middle", "Top"]];

export function LineUp({ count }: { count: number }) {
  return (
    <section>
      <h2>Line up</h2>
      {AXES.map((axis, i) => (
        <div className="lineup" key={axis} role="group" aria-label={`Line up along ${axis}`}>
          <span>{axis}</span>
          {SIDES[i].map((side, to) => <button key={side} onClick={() => send({ type: "align", axis: i, to })}>{side}</button>)}
          <button disabled={count < 3} title={count < 3 ? "Select three or more bodies" : `Equal gaps along ${axis}`} onClick={() => send({ type: "distribute", axis: i })}>Spread</button>
        </div>
      ))}
      <p className="hint">Locked bodies stay where they are, and the others line up with them.</p>
    </section>
  );
}

const SCALES: [number, string][] = [[1, "Millimeters"], [10, "Centimeters"], [1000, "Meters"], [25.4, "Inches"]];

export function ImportInfo({ step, name, scale }: { step: number; name: string; scale: number }) {
  const known = SCALES.some(([k]) => k === scale);
  return (
    <section>
      <h2>Imported file</h2>
      <p className="hint first">{name}</p>
      <label className="choice">
        Its numbers are
        <select value={known ? scale : "own"} onChange={(e) => e.target.value !== "own" && send({ type: "setImport", step, scale: Number(e.target.value) })}>
          {SCALES.map(([k, label]) => <option key={k} value={k}>{label}</option>)}
          {!known && <option value="own">Something else</option>}
        </select>
      </label>
      <div className="numbers">
        <NumberField label="One is" value={scale} onChange={(v) => v > 0 && send({ type: "setImport", step, scale: v })} />
      </div>
    </section>
  );
}

/** Volume and surface, in units one can picture. */
export function Amounts({ volume, area }: { volume: number; area: number }) {
  const inches = unit.use() === "in";
  const say = (v: number, power: 2 | 3) => {
    const k = inches ? 25.4 ** power : 10 ** power;
    return `${Number((v / k).toPrecision(4))} ${inches ? "in" : "cm"}${power === 2 ? "²" : "³"}`;
  };
  return <p className="hint">Volume {say(volume, 3)}, surface {say(area, 2)}</p>;
}

export const Units = () => {
  const u = unit.use();
  return (
    <>
      <div className="pair" role="group" aria-label="Units">
        <button aria-pressed={u === "mm"} onClick={() => unit.set("mm")}>Millimeters</button>
        <button aria-pressed={u === "in"} onClick={() => unit.set("in")}>Inches</button>
      </div>
      <p className="hint">Only how sizes are shown and typed. In formulas a plain number is always millimeters; write 1.5in for inches.</p>
    </>
  );
};

