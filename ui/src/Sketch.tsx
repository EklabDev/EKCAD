import { ALT, signs } from "./system";
import { type CSSProperties, type PointerEvent, useEffect, useRef, useState } from "react";
import { useAddons } from "./addons";
import { type Catalog, type Draw, draw, type Label, make, send, type Rough, type SketchState, type State, type Tool } from "./engine";
import { Check, Icon, NumberField, Slider, TextField } from "./fields";
import { choosePicture } from "./files";
import { hintKey, unit } from "./settings";

const TOOLS: [tool: Tool, name: string][] = [
  ["select", "Select"],
  ["line", "Line"],
  ["rectangle", "Rectangle"],
  ["rectangleAround", "Centered"],
  ["circle", "Circle"],
  ["arc", "Arc"],
  ["polygon", "Polygon"],
  ["slot", "Slot"],
  ["spline", "Curve"],
  ["freehand", "Freehand"],
  ["control", "Pull curve"],
  ["text", "Text"],
  ["point", "Point"],
  ["dimension", "Dimension"],
  ["project", "Project"],
];
const EDITS: [tool: Tool, name: string][] = [
  ["trim", "Trim"],
  ["extend", "Extend"],
  ["round", "Fillet"],
  ["offset", "Offset"],
  ["addPoint", "Add point"],
];
const REPEATS: [tool: Tool, name: string][] = [
  ["mirror", "Mirror"],
  ["ring", "Circular pattern"],
  ["rows", "Rectangular pattern"],
];
const ABOUT: Partial<Record<Tool, string>> = {
  project: "Bring edges of bodies straight onto this plane",
  spline: "A smooth curve through the points you click",
  freehand: "Press and draw a curve by hand",
  control: "A soft curve that your points pull toward them",
  addPoint: "Give a line or a free curve one more point to pull on",
  mirror: "Copy curves to the other side of a line",
  ring: "Copies around a point",
  rows: "Copies in rows and columns",
};
export const DRAWING = [...TOOLS, ...EDITS, ...REPEATS];
const CONSTRAINTS: [key: string, name: string, about: string][] = [
  ["coincident", "Coincident", "Put points on each other, or a point on a curve"],
  ["horizontal", "Horizontal", "Make a line level, or put two points level"],
  ["vertical", "Vertical", "Make a line upright, or put two points above each other"],
  ["parallel", "Parallel", "Two lines"],
  ["perpendicular", "Perpendicular", "Two lines"],
  ["tangent", "Tangent", "Two curves that touch smoothly"],
  ["equal", "Equal", "Same length or same radius"],
  ["concentric", "Concentric", "Two round curves with the same center"],
  ["symmetric", "Symmetric", "Two points or curves, then the line between them"],
  ["midpoint", "Midpoint", "A point in the middle of a line"],
  ["fix", "Fix", "Keep a point where it is"],
];

export function ChoosePlane({ state }: { state: State }) {
  const start = (on: "bed" | "front" | "side" | "work" | `plane:${number}`) => () => send({ type: "startSketch", on });
  return (
    <aside className="library" aria-label="New sketch">
      <section>
        <h2>Draw on</h2>
        <div className="stack">
          <button onClick={start("bed")}>Bed, from above</button>
          <button onClick={start("front")}>Front</button>
          <button onClick={start("side")}>Right side</button>
          {state.customPlane && state.plane === null && <button onClick={start("work")}>Work plane</button>}
          {state.planes.map((p) => (
            <button key={p.id} onClick={start(`plane:${p.id}`)}>{p.name}</button>
          ))}
        </div>
        <p className="hint">Or click a flat face or a plane in the view. The sketch then moves along with it.</p>
      </section>
      {state.hasMeshes && <MeshFace state={state} />}
    </aside>
  );
}

/** What counts as one flat face on a body made of triangles. */
export function MeshFace({ state: { rough, surface } }: { state: State }) {
  const set = (change: Partial<Rough>) => send({ type: "rough", rough: { ...rough, ...change } });
  return (
    <section>
      <h2>Faces on meshes</h2>
      <p className="hint">Point at an imported or sculpted body. Triangles that lie flat together count as one face.</p>
      <div className="numbers">
        <NumberField label="May be uneven by" places={unit.use() === "in" ? 5 : 3} value={rough.uneven} onChange={(v) => v >= 0.001 && v <= 1 && set({ uneven: v })} />
      </div>
      <Check label="Only around the pointer" on={rough.reach !== null} onChange={(on) => set({ reach: on ? 5 : null })} />
      {rough.reach !== null && (
        <div className="numbers">
          <NumberField label="As far as" value={rough.reach} onChange={(v) => v > 0 && v <= 1000 && set({ reach: v })} />
        </div>
      )}
      <p className="hint" role="status">
        {surface
          ? `${surface.area < 10 ? surface.area.toFixed(2) : surface.area.toFixed(0)} mm² from ${surface.triangles} ${surface.triangles === 1 ? "triangle" : "triangles"}, uneven by ${surface.uneven.toFixed(3)} mm`
          : "Allow more for scanned or rough surfaces."}
      </p>
    </section>
  );
}

export function SketchTools({ state, sketch, catalog, onImport }: { state: State; sketch: SketchState; catalog: Catalog; onImport: () => void }) {
  const { tool, settings } = sketch;
  const set = (change: Partial<typeof settings>) => draw({ do: "settings", settings: { ...settings, ...change } });
  const repeating = tool === "mirror" || tool === "ring" || tool === "rows";
  const whole = (key: "count" | "count2" | "sides", least: number, most: number) => (v: string) =>
    Number(v) >= least && set({ [key]: Math.min(most, Math.round(Number(v))) });
  const button = ([t, name]: [Tool, string]) => (
    <button key={t} className={name.length > 11 ? "tool long" : "tool"} aria-pressed={tool === t} title={(ABOUT[t] ?? name) + hintKey(`draw.${t}`)} onClick={() => draw({ do: "tool", tool: t })}>
      <Icon name={`draw-${t}`} />
      <span>{name}</span>
    </button>
  );
  return (
    <aside className="library" aria-label="Drawing tools">
      <section>
        <h2>Draw</h2>
        <div className="toolgrid">
          {TOOLS.map(button)}
          <button className="tool long" title="Add an SVG or DXF drawing as lines, arcs and curves" onClick={onImport}>
            <Icon name="import" />
            <span>Import SVG or DXF</span>
          </button>
        </div>
        {tool === "project" && <Check label="As helper lines" on={settings.helper} onChange={(helper) => set({ helper })} />}
      </section>
      {tool === "project" && state.hasMeshes && <MeshFace state={state} />}
      <section>
        <h2>Change</h2>
        <div className="toolgrid">
          {EDITS.map(button)}
          <button
            className="tool"
            disabled={sketch.construction === null}
            aria-pressed={sketch.construction === true}
            title={`Helper lines that do not become part of the solid${hintKey("draw.construction")}`}
            onClick={() => draw({ do: "construction" })}
          >
            <Icon name="draw-construction" />
            <span>Helper line</span>
          </button>
        </div>
        {sketch.linked > 0 && (
          <button className="wide" title="It keeps its shape, and no longer changes with the body" onClick={() => draw({ do: "unlink" })}>Unlink from body</button>
        )}
        {tool === "round" && <Setting label="Radius" value={settings.radius} onChange={(radius) => set({ radius })} />}
        {tool === "offset" && <Setting label="Distance" value={settings.distance} onChange={(distance) => set({ distance })} />}
        {tool === "polygon" && <Setting label="Sides" unit="" value={String(settings.sides)} onChange={whole("sides", 3, 60)} />}
        {tool === "freehand" && <Slider label="Smoothing" unit="" min={1} max={15} step={0.5} value={settings.smooth} onChange={(smooth) => set({ smooth })} />}
        {tool === "text" && (
          <div className="text">
            <TextField label="Text" value={settings.text} onChange={(text) => set({ text })} />
            <select aria-label="Font" value={settings.font} onChange={(e) => set({ font: e.target.value })}>
              {catalog.fonts.map((f) => (
                <option key={f}>{f}</option>
              ))}
            </select>
            <Setting label="Height" value={String(settings.size)} onChange={(v) => Number(v) > 0 && set({ size: Number(v) })} />
          </div>
        )}
      </section>
      <section>
        <h2>Copy</h2>
        <div className="toolgrid">
          <button className="tool" disabled={sketch.picked === 0} title={`Copy what is selected (${signs("⌘C")})`} onClick={() => draw({ do: "copy" })}>
            <Icon name="copy" />
            <span>Copy</span>
          </button>
          <button className="tool" disabled={!sketch.canPaste} aria-pressed={tool === "paste"} title={`Paste, then click where it goes (${signs("⌘V")})`} onClick={() => draw({ do: "paste" })}>
            <Icon name="paste" />
            <span>Paste</span>
          </button>
          {REPEATS.map(button)}
        </div>
        {tool === "ring" && (
          <>
            <Setting label="How many" unit="" value={String(settings.count)} onChange={whole("count", 2, 100)} />
            <Setting label="Over" unit="°" value={settings.angle} onChange={(angle) => set({ angle })} />
          </>
        )}
        {tool === "rows" && (
          <>
            <Setting label="Across" unit="" value={String(settings.count)} onChange={whole("count", 1, 100)} />
            <Setting label="Distance" value={settings.gap} onChange={(gap) => set({ gap })} />
            <Setting label="Up" unit="" value={String(settings.count2)} onChange={whole("count2", 1, 100)} />
            <Setting label="Distance" value={settings.gap2} onChange={(gap2) => set({ gap2 })} />
          </>
        )}
        {repeating && !sketch.chosen && (
          <button className="primary wide" disabled={sketch.picked === 0} onClick={() => draw({ do: "enter" })}>
            {sketch.picked === 0 ? "Select curves in the view" : tool === "rows" ? "Make copies" : "Next"}
          </button>
        )}
        {tool === "rows" && sketch.chosen && <button className="primary wide" onClick={() => draw({ do: "enter" })}>Make copies</button>}
        {repeating && sketch.chosen && tool !== "rows" && (
          <p className="hint">{tool === "mirror" ? "Now click the line to mirror across." : "Now click the point to go around."}</p>
        )}
      </section>
      <Backdrop sketch={sketch} />
      <Symmetry symmetry={sketch.symmetry} drawn={sketch.areas > 0 || sketch.left > 0} />
      <section>
        <h2>Constraints</h2>
        <div className="actions">
          {CONSTRAINTS.map(([key, name, about]) => (
            <button key={key} title={about} disabled={!sketch.options.includes(key)} onClick={() => draw({ do: "constrain", key })}>
              {name}
            </button>
          ))}
        </div>
        <p className="hint">Select points and curves first. The ones that fit light up.</p>
      </section>
    </aside>
  );
}

/** A photo or drawing to trace, and how large it really is. */
function Backdrop({ sketch: { picture, pickedLength } }: { sketch: SketchState }) {
  if (!picture)
    return (
      <section>
        <h2>Picture to trace</h2>
        <button className="wide first" onClick={() => void choosePicture()}>Choose a picture</button>
        <p className="hint">It lies behind the drawing and never becomes part of the solid.</p>
      </section>
    );
  const [width, opacity] = picture;
  const move = (x: number, y: number) => draw({ do: "setPicture", by: [x * width / 50, y * width / 50] });
  return (
    <section>
      <h2>Picture to trace</h2>
      <div className="numbers first">
        <NumberField label="Width" value={width} onChange={(v) => v > 0 && draw({ do: "setPicture", width: v })} />
        {pickedLength !== null && <NumberField label="The line is really" value={pickedLength} onChange={(v) => v > 0 && draw({ do: "calibrate", length: v })} />}
      </div>
      {pickedLength === null && <p className="hint">For the right size, draw a line along something you know the length of, select it, and type that length here.</p>}
      <Slider label="Strength" unit="%" min={10} max={100} step={5} value={Math.round(opacity * 100)} onChange={(v) => draw({ do: "setPicture", opacity: v / 100 })} />
      <div className="four">
        {([["←", -1, 0, "left"], ["→", 1, 0, "right"], ["↑", 0, 1, "up"], ["↓", 0, -1, "down"]] as const).map(([sign, x, y, name]) => (
          <button key={name} aria-label={`Move the picture ${name}`} title={`Move the picture ${name}`} onClick={() => move(x, y)}>{sign}</button>
        ))}
      </div>
      <button className="wide" onClick={() => draw({ do: "removePicture" })}>Remove picture</button>
    </section>
  );
}

/** Repeats everything drawn from now on. */
function Symmetry({ symmetry: s, drawn }: { symmetry: SketchState["symmetry"]; drawn: boolean }) {
  const set = (change: Partial<{ x: boolean; y: boolean; turns: number }>) =>
    draw({ do: "symmetry", x: s.x, y: s.y, turns: s.turns, ...change } as Draw);
  const on = s.x || s.y || s.others > 0 || s.turns > 1;
  return (
    <section>
      <h2>Symmetry</h2>
      <p className="label">Mirror across</p>
      <div className="actions">
        <button aria-pressed={s.y} title="The green line: left and right match" onClick={() => set({ y: !s.y })}>Green axis (Y)</button>
        <button aria-pressed={s.x} title="The red line: top and bottom match" onClick={() => set({ x: !s.x })}>Red axis (X)</button>
        {s.others > 0 && !s.canLine ? (
          <button aria-pressed title="Stop mirroring across lines other than the axes" onClick={() => draw({ do: "symmetryLine" })}>
            {s.others === 1 ? "1 line" : `${s.others} lines`} ×
          </button>
        ) : (
          <button disabled={!s.canLine} title="Select any straight line first" onClick={() => draw({ do: "symmetryLine" })}>Selected line</button>
        )}
        <button
          disabled={!s.canCenter && !s.ownCenter}
          title="Select a point to repeat around. Otherwise it is the origin."
          onClick={() => draw({ do: "symmetryCenter" })}
        >
          {s.ownCenter && !s.canCenter ? "Center: origin" : "Center: point"}
        </button>
      </div>
      <Slider label="Repeat around" unit={s.turns === 1 ? "(off)" : "times"} min={1} max={24} step={1} value={s.turns} onChange={(turns) => set({ turns })} />
      {on && drawn && <button className="wide" title="Repeat what was drawn before the symmetry was on" onClick={() => draw({ do: "symmetrize" })}>Apply to what is drawn</button>}
      <p className="hint">{on ? "New curves appear on every side and stay matched." : "Turn on one or more to draw all sides at once."}</p>
    </section>
  );
}

function Setting(p: { label: string; unit?: string; value: string; onChange: (v: string) => void }) {
  return (
    <div className="numbers">
      <Formula label={p.label} unit={p.unit ?? "mm"} value={p.value} onChange={p.onChange} />
    </div>
  );
}

/** A size that can be a number or a formula. It is applied while typing. */
export function Formula(p: { label: string; unit: string; value: string; result?: string | null; problem?: string | null; autoFocus?: boolean; onChange: (v: string) => void; onEnter?: () => void }) {
  const [typed, setTyped] = useState(p.value);
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (document.activeElement !== ref.current) setTyped(p.value);
  }, [p.value]);
  return (
    <label className="number">
      <span>{p.label}</span>
      <input
        ref={ref}
        type="text"
        autoFocus={p.autoFocus}
        value={typed}
        title="A number, or a formula such as wall * 2"
        onMouseDown={(e) => {
          if (document.activeElement === e.currentTarget) return;
          e.preventDefault();
          e.currentTarget.focus();
        }}
        onFocus={(e) => e.target.select()}
        onChange={(e) => {
          setTyped(e.target.value);
          if (e.target.value.trim() !== "") p.onChange(e.target.value);
        }}
        onBlur={() => typed.trim() === "" && setTyped(p.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter") p.onEnter ? p.onEnter() : e.currentTarget.select();
          if (e.key === "Escape") e.currentTarget.blur();
        }}
      />
      <span className="unit">{p.unit}</span>
      {p.problem ? <small className="result warning">{p.problem}</small> : p.result != null && <small className="result">= {p.result}</small>}
    </label>
  );
}

export function SketchPanel({ state, sketch, color }: { state: State; sketch: SketchState; color: number }) {
  return (
    <>
      <section>
        <h2>{sketch.name}</h2>
        <p className={sketch.left === 0 ? "status done" : "status"}>
          {sketch.left === 0 ? "Fully constrained" : `Can still move in ${sketch.left} ${sketch.left === 1 ? "way" : "ways"}`}
        </p>
        <p className="hint">
          {sketch.left === 0
            ? "Every point has its place. Change a size to change the shape."
            : "White lines have their place. Blue ones still need a size or a constraint."}
        </p>
        <button className="wide" onClick={() => draw({ do: "look" })}>Look straight at it</button>
        <button className="primary wide" onClick={() => make({ do: "finish" })}>Finish sketch</button>
        <button className="wide" onClick={() => make({ do: "cancel" })}>Cancel</button>
      </section>
      {sketch.areas > 0 && (
        <section>
          <h2>Finish and make a solid</h2>
          <FeatureButtons kinds={["extrude", "revolve"]} color={color} />
        </section>
      )}
      {sketch.areas > 0 && <AddonButtons color={color} />}
      <Parameters state={state} />
    </>
  );
}

export const FEATURES: Record<string, [name: string, about: string]> = {
  extrude: ["Extrude", "Pull a drawn area up into a solid, or push it into a body to cut"],
  revolve: ["Revolve", "Turn a drawn area around a line"],
  sweep: ["Sweep", "Move a drawn area along a line"],
  loft: ["Loft", "Connect areas in different sketches"],
  voronoi: ["Voronoi", "Fill a flat face or a drawn area with irregular cells"],
  fillet: ["Fillet", "Round edges"],
  chamfer: ["Chamfer", "Bevel edges"],
  shell: ["Shell", "Hollow a body out"],
  plane: ["New plane", "A plane at a distance or an angle"],
  mirror: ["Mirror", "Copy bodies to the other side of a plane"],
  circular: ["Circular pattern", "Copies around an axis"],
  row: ["Rectangular pattern", "Copies in rows and columns"],
  path: ["Along a path", "Copies along a line you have drawn"],
};
const EDITABLE = [...Object.keys(FEATURES), "sketch", "sign", "mechanism", "track", "keys", "case", "head", "map", "blocks", "scad", "bevel", "worm"];
/** Whether a step can be opened again. */
export const canEdit = (kind: string) => EDITABLE.includes(kind) || kind.startsWith("object-");

export function FeatureButtons({ kinds, color }: { kinds: string[]; color: number }) {
  return (
    <div className="toolgrid">
      {kinds.map((kind) => (
        <button key={kind} className={FEATURES[kind][0].length > 11 ? "tool long" : "tool"} title={FEATURES[kind][1]} onClick={() => make({ do: "begin", kind, color })}>
          <Icon name={kind} />
          <span>{FEATURES[kind][0]}</span>
        </button>
      ))}
    </div>
  );
}

/** Steps that come from plugins, as long as those are switched on. */
export function AddonButtons({ color }: { color: number }) {
  const kinds = useAddons().flatMap((a) => a.steps);
  return kinds.length === 0 ? null : (
    <section>
      <h2>Patterns to extrude</h2>
      <FeatureButtons kinds={kinds} color={color} />
    </section>
  );
}

const JOINS = [
  ["new", "New body"],
  ["add", "Add"],
  ["cut", "Cut"],
  ["intersect", "Overlap"],
] as const;

export function FeaturePanel({ state, color }: { state: State; color: number }) {
  const f = state.feature!;
  const name = f.kind === "plane" ? "Work plane" : FEATURES[f.kind][0];
  const finish = () => f.ready && !f.problem && make({ do: "finish" });
  return (
    <>
      <section key={f.step}>
        <h2>{f.new ? name : `Edit ${f.kind === "voronoi" ? name : name.toLowerCase()}`}</h2>
        <p className="status">{f.picked}</p>
        <p className="hint">{f.hint}</p>
        {f.join && (
          <>
            <div className="actions joins" role="group" aria-label="Result">
              {JOINS.map(([join, name]) => (
                <button key={join} aria-pressed={f.join === join} onClick={() => make({ do: "join", join })}>{name}</button>
              ))}
            </div>
            {f.join !== "new" && f.targets.length > 1 && (
              <select className="wide" aria-label="Body" value={f.target?.join()} onChange={(e) => make({ do: "target", id: f.targets[e.target.selectedIndex][0] })}>
                {f.targets.map(([id, name]) => (
                  <option key={id.join()} value={id.join()}>{name}</option>
                ))}
              </select>
            )}
          </>
        )}
        {f.choices.map(([key, label, value, options]) => (
          <label key={key} className="choice">
            {label}
            <select value={value} onChange={(e) => make({ do: "choose", field: key, value: e.target.value })}>
              {options.map(([v, name]) => (
                <option key={v} value={v}>{name}</option>
              ))}
            </select>
          </label>
        ))}
        <div className="numbers">
          {f.fields.map(([key, label, unit, formula, value]) => (
            <Formula key={key} label={label} unit={unit} value={formula} result={value} onChange={(value) => make({ do: "set", field: key, value })} onEnter={finish} />
          ))}
          {f.toggles.map(([key, label, on]) => (
            <label key={key} className="check">
              <input type="checkbox" checked={on} onChange={(e) => make({ do: "toggle", field: key, on: e.target.checked })} /> {label}
            </label>
          ))}
        </div>
        {f.kind === "voronoi" && f.ready && (
          <button className="wide" title="Place the cells differently" onClick={() => another(f)}>Another variation</button>
        )}
        {f.problem && <p className="warning" role="alert">{f.problem}</p>}
        {!f.problem && f.note && <p className="warning">{f.note}</p>}
        <button className="primary wide" disabled={!f.ready || !!f.problem} onClick={finish}>OK</button>
        <button className="wide" onClick={() => make({ do: "cancel" })}>Cancel</button>
      </section>
      {f.kind === "voronoi" && f.new && f.ready && !f.problem && (
        <section>
          <h2>Finish and make a solid</h2>
          <FeatureButtons kinds={["extrude"]} color={color} />
        </section>
      )}
      <Parameters state={state} />
    </>
  );
}

/** The next variation, also if this one is a formula. */
function another(f: NonNullable<State["feature"]>) {
  const field = f.fields.find(([key]) => key === "variation")!;
  const now = Math.round(Number(field[4] ?? field[3])) || 0;
  make({ do: "set", field: "variation", value: String(now + 1) });
}

/** Named numbers for use in formulas. */
export function Parameters({ state }: { state: State }) {
  const [adding, setAdding] = useState(false);
  return (
    <section className="parameters">
      <h2>
        Named sizes
        <button onClick={() => setAdding(true)}>Add</button>
      </h2>
      {state.parameters.length === 0 && !adding && <p className="hint">Give a size a name, such as wall, and use it in any formula.</p>}
      {state.parameters.map(([name, formula, value]) => (
        <div className="parameter" key={name}>
          <TextField label={`Name of ${name}`} value={name} onChange={(n) => send({ type: "setParameter", old: name, name: n, formula })} />
          <TextField label={`Value of ${name}`} value={formula} onChange={(f) => send({ type: "setParameter", old: name, name, formula: f })} />
          <button aria-label={`Remove ${name}`} title="Remove" onClick={() => send({ type: "removeParameter", name })}>×</button>
          {value !== formula && <small className="result">= {value}</small>}
        </div>
      ))}
      {adding && (
        <form
          className="parameter"
          onSubmit={(e) => {
            e.preventDefault();
            const data = new FormData(e.currentTarget);
            const [name, formula] = [String(data.get("name")).trim(), String(data.get("formula")).trim()];
            if (name && formula) send({ type: "setParameter", old: null, name, formula });
            setAdding(false);
          }}
          onKeyDown={(e) => e.key === "Escape" && setAdding(false)}
        >
          <input type="text" name="name" aria-label="Name" placeholder="wall" autoFocus />
          <input type="text" name="formula" aria-label="Value" placeholder="2" />
          <button title="Add">✓</button>
        </form>
      )}
    </section>
  );
}

/** Dimensions and constraint signs, placed over the native view. */
export function Overlay({ sketch }: { sketch: SketchState }) {
  const free = sketch.tool === "select" || sketch.tool === "dimension";
  return (
    <div className="overlay" data-free={free}>
      {sketch.labels.map((l, i) =>
        sketch.editing?.[0] === l.id ? (
          <SizeInput key={`edit${l.id}`} id={l.id} formula={sketch.editing[1]} style={{ left: l.x, top: l.y }} />
        ) : (
          <Tag key={`${l.id}-${i}`} label={l} />
        ),
      )}
      {sketch.value && <ValueInput key={sketch.tool} label={sketch.value} />}
      <p className="tip">{sketch.hint}</p>
    </div>
  );
}

function Tag({ label }: { label: Label }) {
  const last = useRef<[number, number] | null>(null);
  const moved = useRef(false);
  const size = label.kind === "size";
  const move = (e: PointerEvent) => {
    if (!last.current || !size) return;
    const by: [number, number] = [e.clientX - last.current[0], e.clientY - last.current[1]];
    if (!moved.current && Math.hypot(...by) < 4) return;
    moved.current = true;
    last.current = [e.clientX, e.clientY];
    draw({ do: "moveLabel", id: label.id, by });
  };
  if (label.kind === "hint") return <span className="tag hint-tag" style={{ left: label.x, top: label.y }}>{label.text}</span>;
  return (
    <button
      className={`tag ${label.kind}`}
      data-picked={label.picked}
      data-driven={label.driven}
      title={size ? `Click to change. Drag to move. ${ALT}-click to select.` : "Click to select, then press Delete to remove"}
      style={{ left: label.x, top: label.y }}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        last.current = [e.clientX, e.clientY];
        moved.current = false;
      }}
      onPointerMove={move}
      onPointerUp={() => (last.current = null)}
      onClick={(e) => {
        if (moved.current) return;
        draw(size && !e.altKey ? { do: "editSize", id: label.id } : { do: "pick", id: label.id });
      }}
    >
      {label.text}
    </button>
  );
}

function SizeInput({ id, formula, style }: { id: number; formula: string; style: CSSProperties }) {
  const [typed, setTyped] = useState(formula);
  const done = useRef(false);
  const apply = () => draw(typed.trim() === "" || typed === formula ? { do: "editSize", id: null } : { do: "setSize", id, formula: typed });
  return (
    <input
      type="text"
      className="size-input"
      aria-label="Size"
      autoFocus
      style={style}
      value={typed}
      onFocus={(e) => e.target.select()}
      onChange={(e) => {
        done.current = false;
        setTyped(e.target.value);
      }}
      onBlur={() => done.current || apply()}
      onKeyDown={(e) => {
        if (e.key === "Enter") {
          done.current = true;
          apply();
        } else if (e.key === "Escape") {
          done.current = true;
          draw({ do: "editSize", id: null });
        }
      }}
    />
  );
}

/** Takes a size while something is being drawn. Typing a digit goes here. */
function ValueInput({ label }: { label: string }) {
  const ref = useRef<HTMLInputElement>(null);
  const [typed, setTyped] = useState("");
  useEffect(() => {
    const listen = (e: KeyboardEvent) => {
      if (e.metaKey || e.ctrlKey || e.altKey || document.activeElement instanceof HTMLInputElement) return;
      if (/^[0-9.(]$/.test(e.key)) {
        e.preventDefault();
        setTyped(e.key);
        ref.current?.focus();
      }
    };
    window.addEventListener("keydown", listen);
    return () => window.removeEventListener("keydown", listen);
  }, []);
  return (
    <label className="value">
      {label}
      <input
        ref={ref}
        type="text"
        value={typed}
        placeholder="type a size"
        onChange={(e) => setTyped(e.target.value)}
        onKeyDown={(e) => {
          if (e.key !== "Enter" && e.key !== "Escape") return;
          if (e.key === "Enter" && typed.trim() !== "") draw({ do: "value", text: typed });
          setTyped("");
          e.currentTarget.blur();
        }}
      />
    </label>
  );
}
