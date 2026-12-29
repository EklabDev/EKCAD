import { type ReactNode, useEffect, useRef, useState } from "react";
import {
  type Art, type BasicKind, type BasicShape, type Catalog, type Edge, gestureFor, type Lettering, type MountKind, type Plate, sign as edit, type SignHeight, type SignState, type State,
} from "./engine";
import { Check, Icon, NumberField, Slider, Swatches, TextField } from "./fields";

const SHAPES: [BasicKind, string][] = [["rectangle", "Rectangle"], ["ellipse", "Ellipse"], ["polygon", "Polygon"], ["star", "Star"], ["heart", "Heart"]];
const MOUNTS: [MountKind, string, string, string][] = [
  ["screw", "Screw hole", "Screw", "Head"],
  ["keyhole", "Keyhole", "Screw", "Head"],
  ["magnet", "Magnet", "Magnet", "Depth"],
  ["ring", "Key ring", "Hole", "Rim"],
];
const PLATES: [Plate["kind"], string][] = [
  ["rounded", "Rounded rectangle"],
  ["rectangle", "Rectangle"],
  ["circle", "Circle"],
  ["outline", "Around the artwork"],
  ["none", "No plate"],
];

/** The artwork that all picked segments belong to, if they are all of it. */
export function wholeArt(sign: SignState): Art | undefined {
  const id = sign.picked[0]?.[0];
  if (!id || sign.picked.some((s) => s[0] !== id)) return undefined;
  const count = sign.segments.filter((s) => s.spot[0] === id).length;
  return sign.picked.length >= count ? sign.sign.art.find((a) => a.id === id) : undefined;
}

/** Text that changes the sign with every letter. */
function LiveText(p: { value: string; onChange: (v: string) => void }) {
  const [typed, setTyped] = useState(p.value);
  const active = useRef(false);
  useEffect(() => {
    if (!active.current) setTyped(p.value);
  }, [p.value]);
  return (
    <textarea
      aria-label="Text"
      rows={2}
      value={typed}
      onFocus={() => (active.current = true)}
      onBlur={() => ((active.current = false), setTyped(p.value))}
      onChange={(e) => {
        setTyped(e.target.value);
        p.onChange(e.target.value);
      }}
    />
  );
}

const edgeKind = (e: Edge) => (e === "square" ? "square" : "chamfer" in e ? "chamfer" : "round");
const edgeSize = (e: Edge) => (e === "square" ? 0.4 : "chamfer" in e ? e.chamfer : e.round);

function EdgeField({ label, value, onChange }: { label: string; value: Edge; onChange: (e: Edge) => void }) {
  const make = (kind: string, size: number): Edge => (kind === "chamfer" ? { chamfer: size } : kind === "round" ? { round: size } : "square");
  return (
    <>
      <label className="choice">
        {label}
        <select value={edgeKind(value)} onChange={(e) => onChange(make(e.target.value, edgeSize(value)))}>
          <option value="square">Square</option>
          <option value="chamfer">Chamfered</option>
          <option value="round">Rounded</option>
        </select>
      </label>
      {value !== "square" && (
        <div className="numbers">
          <NumberField label="Edge size" value={edgeSize(value)} onChange={(v) => v > 0 && onChange(make(edgeKind(value), v))} />
        </div>
      )}
    </>
  );
}

/** Everything that can be put on a sign, and what is on it. */
export function SignTools({ state, sign, catalog, onImport }: { state: State; sign: SignState; catalog: Catalog; onImport: () => void }) {
  const art = sign.sign.art;
  const last = sign.picked[sign.picked.length - 1]?.[0];
  const current = art.find((a) => a.id === last);
  return (
    <aside className="library" aria-label="Artwork">
      <section>
        <h2>Add</h2>
        <div className="toolgrid">
          <button className="tool" onClick={() => edit({ do: "addText" })}>
            <Icon name="art-text" />
            <span>Text</span>
          </button>
          {SHAPES.map(([kind, name]) => (
            <button key={kind} className="tool" onClick={() => edit({ do: "addShape", kind })}>
              <Icon name={kind} />
              <span>{name}</span>
            </button>
          ))}
          <button className="tool long" title="SVG and DXF drawings, or a PNG or JPG picture to trace" onClick={onImport}>
            <Icon name="import" />
            <span>Import drawing or picture</span>
          </button>
        </div>
        {state.sketches.length > 0 && (
          <select className="wide" aria-label="Add a sketch" value="" onChange={(e) => edit({ do: "addSketch", step: Number(e.target.value) })}>
            <option value="" disabled>Add a sketch…</option>
            {state.sketches.map((s) => <option key={s.id} value={s.id}>{s.name}</option>)}
          </select>
        )}
      </section>
      {sign.step === null && sign.others.length > 0 && (
        <section>
          <h2>Open a sign</h2>
          <div className="stack">
            {sign.others.map(([step, name]) => <button key={step} onClick={() => edit({ do: "open", step })}>{name}</button>)}
          </div>
        </section>
      )}
      {art.length > 0 && (
        <section>
          <h2>Artwork, front to back</h2>
          <ul className="arts">
            {art.map((a, i) => (
              <li key={a.id} className="row" data-selected={a.id === last}>
                <span className="mark"><Icon name={`art-${a.source.type}`} /></span>
                <button className="name" onClick={() => edit({ do: "pickArt", art: a.id })}>
                  {a.source.type === "text" ? a.source.text.replace(/\n/g, " ") || "Empty text" : a.name}
                </button>
                <button title="Bring forward" aria-label="Bring forward" disabled={i === art.length - 1} onClick={() => edit({ do: "moveArt", art: a.id, to: i + 1 })}>↑</button>
                <button title="Send backward" aria-label="Send backward" disabled={i === 0} onClick={() => edit({ do: "moveArt", art: a.id, to: i - 1 })}>↓</button>
                <button title="Remove" aria-label="Remove" onClick={() => edit({ do: "removeArt", art: a.id })}>×</button>
              </li>
            )).reverse()}
          </ul>
        </section>
      )}
      {current && <ArtFields key={current.id} art={current} state={state} catalog={catalog} />}
      {sign.step !== null && (
        <section>
          <h2>Mounting</h2>
          <div className="toolgrid">
            {MOUNTS.map(([kind, name]) => (
              <button key={kind} className="tool" onClick={() => edit({ do: "addMount", kind })}>
                <Icon name={kind} />
                <span>{name}</span>
              </button>
            ))}
          </div>
          {sign.sign.mounts.map((m) => {
            const [, name, size, more] = MOUNTS.find((k) => k[0] === m.kind)!;
            const set = (change: Partial<typeof m>) => edit({ do: "setMount", mount: { ...m, ...change } });
            return (
              <div key={m.id}>
                <div className="objects mount"><h2>{name}<button onClick={() => edit({ do: "removeMount", id: m.id })}>Remove</button></h2></div>
                <div className="numbers">
                  <NumberField label={`${size} width`} value={m.size} onChange={(v) => v > 0 && set({ size: v })} />
                  <NumberField label={more} value={m.more} onChange={(v) => v >= 0 && set({ more: v })} />
                  <NumberField label="X" value={m.at[0]} onChange={(v) => set({ at: [v, m.at[1]] })} />
                  <NumberField label="Y" value={m.at[1]} onChange={(v) => set({ at: [m.at[0], v] })} />
                </div>
              </div>
            );
          })}
          {sign.sign.mounts.length > 0 && <p className="hint">Drag the blue circles in the flat view. Keyholes and magnets go in from the back.</p>}
        </section>
      )}
    </aside>
  );
}

function ArtFields({ art, state, catalog }: { art: Art; state: State; catalog: Catalog }) {
  // A pattern has areas, but no line.
  const lines = state.sketches.filter((k) => k.kind === "sketch");
  const s = art.source;
  let own: ReactNode = null;
  if (s.type === "text") {
    const { type: _, ...text } = s;
    const set = (change: Partial<Lettering>, live?: string) => edit({ do: "setText", art: art.id, text: { ...text, ...change } }, live ? gestureFor(`${live} ${art.id}`) : 0);
    own = (
      <>
        <div className="text">
          <LiveText value={text.text} onChange={(v) => set({ text: v }, "text")} />
          <select aria-label="Font" value={text.font} onChange={(e) => set({ font: e.target.value })}>
            {!catalog.fonts.includes(text.font) && <option>{text.font}</option>}
            {catalog.fonts.map((f) => <option key={f}>{f}</option>)}
          </select>
          <div className="triple" role="group" aria-label="Align">
            {["Left", "Center", "Right"].map((name, i) => (
              <button key={name} aria-pressed={text.align === i} onClick={() => set({ align: i })}>{name}</button>
            ))}
          </div>
        </div>
        <div className="numbers">
          <NumberField label="Letter height" value={text.size} onChange={(size) => size > 0 && set({ size })} />
          <NumberField label="Letter gap" value={text.spacing} onChange={(spacing) => set({ spacing })} />
          {text.text.includes("\n") && <NumberField label="Line distance" unit="×" value={text.leading} onChange={(leading) => leading > 0 && set({ leading })} />}
        </div>
        {text.along === null && <Slider label="Bend" unit="°" min={-360} max={360} step={5} value={text.bend} onChange={(bend) => set({ bend }, "bend")} />}
        {lines.length > 0 && (
          <label className="choice">
            Follow a line
            <select value={text.along ?? ""} onChange={(e) => set({ along: e.target.value ? Number(e.target.value) : null })}>
              <option value="">No</option>
              {lines.map((k) => <option key={k.id} value={k.id}>{k.name}</option>)}
            </select>
          </label>
        )}
      </>
    );
  } else if (s.type === "basic") {
    const { type: _, ...shape } = s;
    const set = (change: Partial<BasicShape>) => edit({ do: "setShape", art: art.id, shape: { ...shape, ...change } });
    own = (
      <div className="numbers">
        <NumberField label="Width" value={shape.width} onChange={(width) => width > 0 && set({ width })} />
        <NumberField label="Height" value={shape.height} onChange={(height) => height > 0 && set({ height })} />
        {shape.kind === "rectangle" && <NumberField label="Corners" value={shape.corner} onChange={(corner) => corner >= 0 && set({ corner })} />}
        {(shape.kind === "polygon" || shape.kind === "star") && (
          <NumberField label={shape.kind === "star" ? "Points" : "Sides"} unit="" value={shape.sides} onChange={(v) => v >= 3 && set({ sides: Math.min(60, Math.round(v)) })} />
        )}
      </div>
    );
  } else if (s.type === "import" && s.picture) {
    const { colors, backdrop } = s.picture;
    const trace = (change: { colors?: number; backdrop?: boolean }) => edit({ do: "trace", art: art.id, colors, backdrop, ...change });
    own = (
      <>
        <div className="numbers">
          <NumberField label="Colors" unit="" value={colors} onChange={(v) => trace({ colors: Math.min(8, Math.max(1, Math.round(v))) })} />
        </div>
        <Check label="Leave out the background" on={backdrop} onChange={(on) => trace({ backdrop: on })} />
      </>
    );
  }
  const set = (change: { at?: [number, number]; turn?: number; scale?: number }) => edit({ do: "setArt", art: art.id, ...change });
  return (
    <section>
      <h2>{art.name}</h2>
      {own}
      <div className="numbers">
        <NumberField label="X" value={art.at[0]} onChange={(v) => set({ at: [v, art.at[1]] })} />
        <NumberField label="Y" value={art.at[1]} onChange={(v) => set({ at: [art.at[0], v] })} />
        <NumberField label="Turn" unit="°" value={art.turn} onChange={(turn) => set({ turn })} />
        <NumberField label="Scale" unit="%" value={art.scale * 100} onChange={(v) => v > 0 && set({ scale: v / 100 })} />
      </div>
      <button className="wide" onClick={() => edit({ do: "copyArt", art: art.id })}>Duplicate</button>
    </section>
  );
}

/** Heights, colors, the plate and print settings. */
type Segment = SignState["segments"][number];
const isPlate = (s: Segment) => s.spot[0] === 0 && s.spot[1] === 0 && s.spot[2] === 0;

/** The segments that are picked. Null if none are. */
export function signPicked(sign: SignState, catalog: Catalog): { title: string; panel: ReactNode } | null {
  const picked = sign.picked.map((s) => sign.segments.find((x) => x.spot.every((v, i) => v === s[i]))).filter((s) => s !== undefined);
  if (picked.length === 0 || sign.step === null) return null;
  const title = picked.length > 1 ? `${picked.length} segments` : isPlate(picked[0]) ? "Plate" : "1 segment";
  return { title, panel: <SegmentFields key={sign.picked.join("|")} sign={sign} picked={picked} catalog={catalog} /> };
}

function SegmentFields({ sign, picked, catalog }: { sign: SignState; picked: Segment[]; catalog: Catalog }) {
  const { plate, levels, layer } = sign.sign;
  const main = picked[picked.length - 1];
  const onPlate = isPlate(main);
  const thickness = onPlate && picked.length === 1;
  const mixed = picked.some((s) => Math.abs(s.raise - main.raise) > 1e-6);
  const height = (h: SignHeight, live = false) => edit({ do: "height", height: h }, live ? gestureFor("height") : 0);
  const now = thickness ? plate.thickness : main.raise;
  const art = sign.sign.art.find((a) => a.id === main.spot[0]);
  const edge: Edge = main.look.edge ?? (art ? (art.look.edge ?? "square") : onPlate ? plate.edge : main.spot[1] === 1 ? plate.borderEdge : "square");
  return (
    <section>
      <div className="stepper">
        <NumberField label={thickness ? "Thickness" : mixed ? "Height (mixed)" : "Height"} value={now} onChange={(mm) => height({ mm })} />
        <button aria-label="One layer lower" title="One layer lower" onClick={() => height({ mm: Number((now - layer).toFixed(3)) }, true)}>−</button>
        <button aria-label="One layer higher" title="One layer higher" onClick={() => height({ mm: Number((now + layer).toFixed(3)) }, true)}>+</button>
      </div>
      {!thickness && (
        <div className="chips">
          {levels.map((l) => (
            <button key={l.id} aria-pressed={picked.every((s) => { const h = s.look.height ?? sign.sign.art.find((a) => a.id === s.spot[0])?.look.height; return typeof h === "object" && h !== null && "level" in h && h.level === l.id; })} onClick={() => height({ level: l.id })}>{l.name}</button>
          ))}
          <button onClick={() => height("through")}>Cut through</button>
        </div>
      )}
      <p className="label">Color</p>
      <Swatches label="Color" colors={catalog.colors} value={picked.every((s) => s.color === main.color) ? main.color : null} onChange={(color) => edit({ do: "color", color })} />
      <EdgeField label="Top edge" value={edge} onChange={(e) => edit({ do: "edge", edge: e })} />
      <p className="label">Select also</p>
      <div className="chips">
        <button onClick={() => edit({ do: "pickColor", color: main.color })}>Same color</button>
        <button onClick={() => edit({ do: "pickHeight" })}>Same height</button>
        {main.spot[0] > 0 && <button onClick={() => edit({ do: "pickArt", art: main.spot[0] })}>Whole artwork</button>}
      </div>
      {!thickness && <p className="hint">Measured from the top of the plate. A minus goes into it.</p>}
    </section>
  );
}

export function SignPanel({ sign, catalog }: { sign: SignState; catalog: Catalog }) {
  const { plate, levels, layer, snap, line, bands, inlay } = sign.sign;
  const done = <button className="primary wide first" onClick={() => edit({ do: "close" })}>Done</button>;
  if (sign.step === null) return <section>{done}</section>;
  const main = sign.picked.length > 0 ? sign.segments.find((x) => x.spot.every((v, i) => v === sign.picked[sign.picked.length - 1][i])) : undefined;
  const thickness = !!main && sign.picked.length === 1 && main.spot[0] === 0 && main.spot[1] === 0 && main.spot[2] === 0;
  const setPlate = (change: Partial<Plate>) => edit({ do: "plate", plate: { ...plate, ...change } });
  const settings = (change: Partial<SignState["sign"]>) => edit({ do: "settings", layer, snap, line, bands, inlay, ...change });
  const colors = catalog.colors
    .map(([name, css], i) => ({ name, css, i, own: sign.segments.filter((s) => s.color === i && !(s.spot[0] === 0 && s.spot[1] === 0)) }))
    .filter((c) => c.own.length > 0);
  return (
    <>
      <section>{done}</section>
      {(sign.problem || sign.warnings.length > 0) && (
        <section>
          <h2>Check before printing</h2>
          <ul className="alerts">
            {sign.problem && <li>{sign.problem} The last working result is shown.</li>}
            {sign.warnings.map((w) => <li key={w}>{w}</li>)}
          </ul>
        </section>
      )}
      {colors.length > 0 && (
        <section>
          <h2>Height by color</h2>
          {colors.map((c) => (
            <div className="group" key={c.i}>
              <span className="dot" style={{ background: c.css }} />
              <span>{c.name}</span>
              <NumberField label={`Height of ${c.name}`} value={c.own[0].raise} onChange={(mm) => edit({ do: "colorHeight", color: c.i, height: { mm } })} />
              <button onClick={() => edit({ do: "pickColor", color: c.i })}>Select</button>
            </div>
          ))}
        </section>
      )}
      <section>
        <h2>Saved heights</h2>
        {levels.map((l) => (
          <div className="group" key={l.id}>
            <span />
            <TextField label="Name" value={l.name} onChange={(name) => edit({ do: "setLevel", level: { ...l, name } })} />
            <NumberField label={`Height of ${l.name}`} value={l.height} onChange={(h) => edit({ do: "setLevel", level: { ...l, height: h } })} />
            <button aria-label={`Remove ${l.name}`} onClick={() => edit({ do: "removeLevel", id: l.id })}>×</button>
          </div>
        ))}
        <button className="wide" onClick={() => edit({ do: "addLevel", height: main && !thickness ? main.raise : 1 })}>Save a height</button>
        <p className="hint">Changing a saved height changes every segment that uses it.</p>
      </section>
      <section>
        <h2>Base plate</h2>
        <select aria-label="Plate shape" value={plate.kind} onChange={(e) => setPlate({ kind: e.target.value as Plate["kind"] })}>
          {PLATES.map(([kind, name]) => <option key={kind} value={kind}>{name}</option>)}
        </select>
        {plate.kind !== "none" && (
          <>
            {plate.kind !== "outline" && <Check label="Size it to the artwork" on={plate.fit} onChange={(fit) => setPlate({ fit })} />}
            <div className="numbers">
              {plate.fit || plate.kind === "outline" ? (
                <NumberField label="Margin" value={plate.margin} onChange={(margin) => margin >= 0 && setPlate({ margin })} />
              ) : (
                <>
                  <NumberField label={plate.kind === "circle" ? "Diameter" : "Width"} value={plate.width} onChange={(width) => width > 0 && setPlate({ width })} />
                  {plate.kind !== "circle" && <NumberField label="Height" value={plate.height} onChange={(h) => h > 0 && setPlate({ height: h })} />}
                </>
              )}
              {plate.kind === "rounded" && <NumberField label="Corners" value={plate.corner} onChange={(corner) => corner >= 0 && setPlate({ corner })} />}
              <NumberField label="Thickness" value={plate.thickness} onChange={(t) => t > 0 && setPlate({ thickness: t })} />
            </div>
            <p className="label">Color</p>
            <Swatches label="Plate color" colors={catalog.colors} value={plate.color} onChange={(color) => setPlate({ color })} />
            <EdgeField label="Top edge" value={plate.edge} onChange={(e) => setPlate({ edge: e })} />
            <Check label="Raised border" on={plate.border > 0} onChange={(on) => setPlate({ border: on ? 2 : 0 })} />
            {plate.border > 0 && (
              <>
                <div className="numbers">
                  <NumberField label="Border width" value={plate.border} onChange={(border) => border > 0 && setPlate({ border })} />
                  <NumberField label="Border height" value={plate.borderHeight} onChange={(borderHeight) => setPlate({ borderHeight })} />
                </div>
                <p className="label">Border color</p>
                <Swatches label="Border color" colors={catalog.colors} value={plate.borderColor} onChange={(borderColor) => setPlate({ borderColor })} />
              </>
            )}
          </>
        )}
      </section>
      <section>
        <h2>Printing</h2>
        <div className="numbers">
          <NumberField label="Layer height" value={layer} onChange={(v) => v > 0 && settings({ layer: v })} />
          <NumberField label="Thinnest line" value={line} onChange={(v) => v > 0 && settings({ line: v })} />
        </div>
        <Check label="Round heights to whole layers" on={snap} onChange={(on) => settings({ snap: on })} />
        <Check label="One color per layer" on={bands} onChange={(on) => settings({ bands: on })} />
        {bands && <p className="hint">Tall segments take the color of each height on the way up, so filament only changes between layers.</p>}
        <Check label="Inlay: separate pieces to press in" on={!!inlay} onChange={(on) => settings({ inlay: on ? { clearance: 0.1, depth: 1 } : null })} />
        {inlay && (
          <div className="numbers">
            <NumberField label="Gap around" value={inlay.clearance} onChange={(clearance) => clearance >= 0 && settings({ inlay: { ...inlay, clearance } })} />
            <NumberField label="Pocket depth" value={inlay.depth} onChange={(depth) => depth > 0 && settings({ inlay: { ...inlay, depth } })} />
          </div>
        )}
      </section>
    </>
  );
}
