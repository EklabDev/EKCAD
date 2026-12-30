import { RETURN } from "./system";
import { type ReactNode, useEffect, useState } from "react";
import {
  type Catalog, type Connector, type Course, gestureFor, type Loops, type Len, type OwnTrack, type PathPoint, rail, type Section, type State, type TrackFields, type TrackForm, type TrackKind, type TrackPiece, type TrackPort, type TrackState,
} from "./engine";
import { Check, Icon, NumberField, Swatches, TextField } from "./fields";

const SYSTEMS: [string, string][] = [
  ["coaster", "Tube coaster"],
  ["boxCoaster", "Box rail coaster"],
  ["woodenCoaster", "Wooden coaster"],
  ["train", "Toy train"],
  ["road", "Toy road"],
  ["model", "Model train"],
  ["marble", "Marble run"],
];
const LENGTHS: [string, number][] = [["1/8", 0.125], ["1/4", 0.25], ["1/2", 0.5], ["Full", 1], ["×2", 2], ["×4", 4]];
const SECTIONS: [Section, string][] = [
  ["tube", "Tubes over a spine"],
  ["box", "Flat rails over a box"],
  ["wooden", "Wooden beams"],
  ["flat", "Rails on sleepers"],
  ["grooved", "Slab with grooves"],
  ["road", "Road with walls"],
  ["marble", "Marble channel"],
  ["own", "Drawn in a sketch"],
];
const CONNECTORS: [Connector, string][] = [["peg", "Peg"], ["puzzle", "Puzzle"], ["clip", "Snap clip"], ["pin", "Loose pin"], ["none", "None"], ["own", "Drawn in a sketch"]];
const GAUGES: [string, number][] = [["N", 9], ["HO", 16.5], ["O", 32]];

const round = (v: number, digits = 1) => Number(v.toFixed(digits));
/** The height that a track needs to pass over another one with its car. */
const over = (t: TrackState) => Math.ceil((t.track.vehicle.height + t.track.fields.height * 2 + t.track.fields.rail + 12) / 5) * 5;

function Choice<T extends string>({ label, value, options, onChange }: { label: string; value: T; options: [T, string][]; onChange: (v: T) => void }) {
  return (
    <label className="choice">
      {label}
      <select value={value} onChange={(e) => onChange(e.target.value as T)}>
        {options.map(([v, name]) => <option key={v} value={v}>{name}</option>)}
      </select>
    </label>
  );
}

function LengthField({ value, unit, onChange }: { value: Len; unit: number; onChange: (l: Len) => void }) {
  const mm = "mm" in value ? value.mm : value.units * unit;
  return (
    <>
      <p className="label">Length</p>
      <div className="chips lengths" role="group" aria-label="Length">
        {LENGTHS.map(([name, units]) => (
          <button key={name} aria-pressed={"units" in value && value.units === units} title={`${round(units * unit)} mm`} onClick={() => onChange({ units })}>{name}</button>
        ))}
      </div>
      <div className="make"><NumberField label="Exact length" value={mm} onChange={(mm) => onChange({ mm })} /></div>
    </>
  );
}

// ---- The left side ----

const TABS = ["Pieces", "Junctions", "Ride"] as const;
type Tool = [icon: string, name: string, kind: TrackKind, title?: string];
const FORMS: Record<TrackForm, [name: string, title: string]> = {
  threeWay: ["Three ways", "Straight on, left and right"],
  siding: ["Single to double", "From one track to two side by side"],
  fan: ["Fan", "From one track to several side by side"],
  crossover: ["Crossover", "Two tracks, and a way from one to the other"],
  scissors: ["Double crossover", "Two tracks, with ways across in both directions"],
  crossCurves: ["Cross + curves", "A crossing with curves to all sides"],
  triangle: ["Triangle", "Three ends, a third of a turn apart, all connected"],
  delta: ["T junction", "Straight on, with curves both ways to a branch at right angles"],
  turningLoop: ["Turning loop", "Turns a train around, back onto the same track"],
  shift: ["S-curve", "Moves over by one track"],
};

export function TrackTools({ t }: { t: TrackState }) {
  const coaster = ["tube", "box", "wooden"].includes(t.track.fields.section);
  const [chosen, setChosen] = useState<(typeof TABS)[number] | null>(null);
  const tab = chosen ?? (coaster ? "Ride" : "Pieces");
  const [lanes, setLanes] = useState<number | null>(null);
  const { fields, unit, vehicle } = t.track;
  const system = SYSTEMS.find(([, name]) => name === t.track.system);
  const own: OwnTrack = lanes !== null && lanes !== fields.lanes ? { lanes } : {};
  return (
    <aside className="library" aria-label="Track pieces">
      {t.step === null && t.others.length > 0 && (
        <section>
          <h2>Open a track</h2>
          <div className="stack">
            {t.others.map(([step, name]) => <button key={step} onClick={() => rail({ do: "open", step })}>{name}</button>)}
          </div>
        </section>
      )}
      <section>
        <h2>Track system</h2>
        <select
          aria-label="Track system"
          value={system ? system[0] : `own:${t.track.system}`}
          onChange={(e) => {
            const v = e.target.value;
            rail(v.startsWith("own:") ? { do: "system", system: null, name: v.slice(4) } : { do: "system", system: v, name: null });
          }}
        >
          {SYSTEMS.map(([id, name]) => <option key={id} value={id}>{name}</option>)}
          {[...new Set([...t.systems, ...(system ? [] : [t.track.system])])].map((name) => <option key={name} value={`own:${name}`}>{name}</option>)}
        </select>
        <p className="hint">{t.pieces.length > 0 ? "Changing it changes all pieces. What a piece has of its own stays." : `Curves of ${fields.radius} mm, full pieces of ${unit} mm. All of it can be changed on the right.`}</p>
      </section>
      <section>
        <div className="chips tabs first" role="group" aria-label="What to add">
          {TABS.map((name) => <button key={name} aria-pressed={tab === name} onClick={() => setChosen(name)}>{name}</button>)}
        </div>
        {tab !== "Junctions" && (
          <>
            <p className="label">Tracks side by side</p>
            <div className="chips lengths" role="group" aria-label="Tracks side by side">
              {[1, 2, 3, 4].map((n) => <button key={n} aria-pressed={(lanes ?? fields.lanes) === n} onClick={() => setLanes(n)}>{n}</button>)}
            </div>
          </>
        )}
        {tab === "Pieces" ? <Pieces t={t} own={own} /> : tab === "Junctions" ? <Junctions t={t} /> : <Ride t={t} own={own} />}
        <Along t={t} />
        <p className="hint">{t.end ? "The next piece goes on the orange arrow. Click a green one to go on there." : t.pieces.length > 0 ? "Click an arrow at an open end to go on there. Otherwise the next piece stands on its own." : "Pieces join one after the other."}</p>
      </section>
      {t.gap !== null && (
        <section>
          <h2>Close a gap</h2>
          <p className="hint first">Two open ends are {t.gap} mm apart.</p>
          <button className="wide" title="Looks for up to five straights and curves that fit" onClick={() => rail({ do: "closeGap", bent: false })}>Fill with ordinary pieces</button>
          <button className="wide" title="One piece that runs smoothly from end to end" onClick={() => rail({ do: "closeGap", bent: true })}>Fill with a piece that bends</button>
        </section>
      )}
      <OwnPieces t={t} />
      <p className="hint note">Car: {vehicle.length} × {vehicle.width} × {vehicle.height} mm. Bridges leave room for it.</p>
    </aside>
  );
}

function Tools({ list, own }: { list: Tool[]; own?: OwnTrack }) {
  return (
    <div className="toolgrid pieces">
      {list.map(([icon, name, kind, title]) => (
        <button key={name} className="tool" title={title ?? name} onClick={() => rail({ do: "add", kind, own })}>
          <Icon name={`track-${icon}`} />
          <span>{name}</span>
        </button>
      ))}
    </div>
  );
}

/** What is made of whole elements, for rides and for the other kinds of track. */
function elements(t: TrackState): Record<"loop" | "corkscrew" | "helix" | "station" | "bridge", Tool> {
  const { fields } = t.track;
  const high = over(t);
  const big = Math.max(1, fields.gauge / 16);
  return {
    bridge: ["bridge", "Bridge", { type: "bridge", length: { units: 4 }, height: high }, `Up ${high} mm, across, and down again`],
    station: ["station", "Station", { type: "station", length: { units: 1 }, sides: "right", platform: Math.max(12, Math.round(fields.width * 0.7)) }],
    helix: ["helix", "Helix", { type: "helix", left: true, turns: 1, rise: high }],
    loop: ["loop", "Loop", { type: "loop", radius: Math.round(45 * big), shift: Math.round(fields.width * 1.9) }],
    corkscrew: ["corkscrew", "Corkscrew", { type: "corkscrew", length: { units: 2 }, radius: Math.round(25 * big), left: true }],
  };
}

function Pieces({ t, own }: { t: TrackState; own: OwnTrack }) {
  const [length, setLength] = useState<Len>({ units: 1 });
  const [rise, setRise] = useState(0);
  const { fields, unit } = t.track;
  const k = unit / 160;
  const point = (x: number, y: number, z: number): PathPoint => ({ at: [round(x * k), round(y * k), z], tilt: null });
  const high = over(t);
  const longer = (least: number): Len => ("units" in length ? { units: Math.max(least, length.units) } : length);
  const air = ["tube", "box", "wooden"].includes(fields.section);
  const whole = elements(t);
  const list: Tool[] = [
    ["straight", "Straight", { type: "straight", length, rise }],
    ["slope", "Slope", { type: "straight", length: longer(2), rise: rise || high }, `Rises ${rise || high} mm, with a soft start and end`],
    ["left", "Curve left", { type: "curve", left: true, rise }],
    ["right", "Curve right", { type: "curve", left: false, rise }],
    whole.bridge,
    whole.station,
    ["buffer", "Buffer stop", { type: "buffer", length: "units" in length ? { units: Math.min(0.5, length.units) } : length }],
    whole.helix,
    whole.loop,
    whole.corkscrew,
    ["path", "Free path", { type: "path", closed: false, points: [point(0, 0, 0), point(90, 0, 0), point(170, 60, 0)] }, "Drag its points, also up and down"],
    [
      "closedPath",
      "Closed path",
      { type: "path", closed: true, points: [[0, 0, 20], [150, 0, 90], [270, 110, 110], [150, 230, 60], [0, 230, 30], [-110, 115, 20]].map(([x, y, z]) => point(x, y, air ? Math.round(z * k) : 0)) },
      "A whole circuit to drag into shape",
    ],
  ];
  return (
    <>
      <LengthField value={length} unit={unit} onChange={setLength} />
      <div className="make"><NumberField label="Height change" value={rise} onChange={setRise} /></div>
      <Tools list={list} own={own} />
    </>
  );
}

function Junctions({ t }: { t: TrackState }) {
  const steers = ["grooved", "road", "marble"].includes(t.track.fields.section);
  const length: Len = { units: 1 };
  const fork = (icon: string, name: string, fork: "left" | "right" | "y"): Tool => [icon, name, { type: "junction", fork, length, switch: steers }];
  const ready = t.usual.flatMap((kind): Tool[] => {
    if (kind.type === "form") return [[kind.form, ...FORMS[kind.form]]].map(([icon, name, title]) => [icon, name, kind, title]);
    return kind.type === "turntable" ? [["turntable", "Turntable", kind, "A disc that turns the track to one of several ends"]] : [];
  });
  const line: Course = { stops: [{ at: [0, 0], yaw: 0 }, { at: [t.track.unit, 0], yaw: 0 }], buffer: false };
  return (
    <>
      <Tools
        list={[
          fork("forkLeft", "Turnout left", "left"),
          fork("forkRight", "Turnout right", "right"),
          fork("y", "Y turnout", "y"),
          ["crossing", "Crossing", { type: "crossing", length, angle: 90 }],
          ...ready,
          ["byHand", "By hand", { type: "ways", name: "", ways: [line], switch: false }, "Starts with one way. Add others in the view or on the right"],
        ]}
      />
      <button className="wide" title="A fan to three tracks, each with a buffer stop at its end" onClick={() => rail({ do: "yard", count: 3 })}>Switchyard with three tracks</button>
      <p className="hint">Any of these can be changed by hand after it is added.</p>
    </>
  );
}

// ---- Building a ride, one piece after the other ----

const SLOPES = [-60, -40, -20, 0, 20, 40, 60];
const LEANS = [-60, -30, 0, 30, 60];
const SIZES: [string, number][] = [["Tight", 0.65], ["Usual", 1], ["Wide", 1.6]];

function Ride({ t, own }: { t: TrackState; own: OwnTrack }) {
  const [go, setGo] = useState<"left" | "straight" | "right">("straight");
  const [slope, setSlope] = useState(0);
  const [lean, setLean] = useState<number | null>(null);
  const [size, setSize] = useState(1);
  const [length, setLength] = useState<Len>({ units: 0.5 });
  const { fields } = t.track;
  const kind: TrackKind = { type: "ride", go, length, slope: [t.end ? t.slope : 0, slope] };
  const all: OwnTrack = {
    ...own,
    ...(lean === null ? {} : { tilt: [null, lean] }),
    ...(go !== "straight" && size !== 1 ? { radius: Math.max(Math.round(fields.radius * size), Math.ceil(fields.width / 2 + 4)) } : {}),
  };
  const plan = JSON.stringify([kind, all]);
  // The view shows where it would go.
  useEffect(() => {
    rail({ do: "plan", kind, own: all });
  }, [plan]);
  useEffect(() => () => rail({ do: "plan", kind: null }), []);
  const build = () => t.blocked === null && rail({ do: "add", kind, own: all });
  const last = t.picked.length === 1 ? t.picked[0] : null;
  const next = (list: number[], now: number, by: number) => list[Math.min(list.length - 1, Math.max(0, list.indexOf(now) + by))];
  useEffect(() => {
    const listen = (e: KeyboardEvent) => {
      if (e.metaKey || e.ctrlKey || e.altKey || e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement || document.querySelector("dialog")) return;
      const turns = ["left", "straight", "right"] as const;
      if (e.key === "Enter" && !(e.target instanceof HTMLButtonElement)) build();
      else if (e.key === "ArrowUp" || e.key === "ArrowDown") setSlope(next(SLOPES, slope, e.key === "ArrowUp" ? 1 : -1));
      else if (e.key === "ArrowLeft" || e.key === "ArrowRight") setGo(turns[Math.min(2, Math.max(0, turns.indexOf(go) + (e.key === "ArrowRight" ? 1 : -1)))]);
      else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", listen);
    return () => window.removeEventListener("keydown", listen);
  });
  const { loop, corkscrew, helix, station } = elements(t);
  const chips = <T,>(label: string, list: [string, T][], now: T, put: (v: T) => void) => (
    <>
      <p className="label">{label}</p>
      <div className="chips lengths" role="group" aria-label={label}>
        {list.map(([name, v]) => <button key={name} aria-pressed={v === now} onClick={() => put(v)}>{name}</button>)}
      </div>
    </>
  );
  return (
    <>
      <p className="label">Direction</p>
      <div className="directions" role="group" aria-label="Direction">
        {(["left", "straight", "right"] as const).map((g) => (
          <button key={g} aria-pressed={go === g} title={{ left: "Curve left (←)", straight: "Straight on", right: "Curve right (→)" }[g]} onClick={() => setGo(g)}>
            <Icon name={`track-${g}`} />
          </button>
        ))}
      </div>
      {go === "straight"
        ? chips("Length", LENGTHS.slice(1, 5).map(([n, units]) => [n, units] as [string, number]), "units" in length ? length.units : 0, (units) => setLength({ units }))
        : chips("Curve", SIZES, size, setSize)}
      {chips("Slope at its end", SLOPES.map((v) => [v > 0 ? `+${v}°` : `${v}°`, v]), slope, setSlope)}
      {chips<number | null>("Lean at its end", [["Auto", null], ...LEANS.map((v): [string, number] => [v === 0 ? "0°" : v < 0 ? `R ${-v}°` : `L ${v}°`, v])], lean, setLean)}
      {t.blocked && <p className="warning below">{t.blocked}</p>}
      <div className="pair split">
        <button className="primary" disabled={t.blocked !== null} title={RETURN} onClick={build}>Build</button>
        <button disabled={last === null} title="Delete" onClick={() => rail({ do: "remove", pieces: [last!] })}>Take down</button>
      </div>
      <p className="hint">{t.end ? `Starts at ${t.slope}°, where the last piece ends.` : "The first piece starts level."} Arrow keys choose, {RETURN} builds.</p>
      <p className="label">Whole elements, from level track</p>
      <Tools list={[station, loop, corkscrew, helix]} own={own} />
    </>
  );
}

/** Steps from piece to piece. */
function Along({ t }: { t: TrackState }) {
  const [id] = t.picked;
  const piece = t.picked.length === 1 ? t.track.pieces.find((p) => p.id === id) : undefined;
  if (!piece) return null;
  const before = piece.on?.to[0];
  const after = t.track.pieces.find((p) => p.on?.to[0] === id)?.id;
  return (
    <div className="pair split">
      <button disabled={before === undefined} onClick={() => pick([before!])}>‹ Previous</button>
      <button disabled={after === undefined} onClick={() => pick([after!])}>Next ›</button>
    </div>
  );
}

/** Pieces made by the user, in this design and in the library. */
function OwnPieces({ t }: { t: TrackState }) {
  const [body, setBody] = useState("");
  const [name, setName] = useState("");
  const chosen = t.bodies.find(([id]) => id.join() === body) ?? t.bodies[0];
  const inDesign = t.track.shapes.map((s) => s.name);
  return (
    <section>
      <h2>My pieces</h2>
      <ul className="found">
        {inDesign.map((n) => (
          <li key={n}>
            <span>{n}</span>
            {t.library.includes(n) ? <span /> : <button title="Keep it for other designs" onClick={() => rail({ do: "saveShape", name: n })}>Save</button>}
            <button onClick={() => rail({ do: "add", kind: { type: "own", shape: n } })}>Add</button>
          </li>
        ))}
        {t.library.filter((n) => !inDesign.includes(n)).map((n) => (
          <li key={n}>
            <span>{n}</span>
            <DropButton what={n} onDrop={() => rail({ do: "dropShape", name: n })} />
            <button onClick={() => rail({ do: "loadShape", name: n })}>Add</button>
          </li>
        ))}
      </ul>
      {chosen ? (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            rail({ do: "makeShape", name, body: chosen[0] });
            setName("");
          }}
        >
          <label className="choice">
            Make one from
            <select value={chosen[0].join()} onChange={(e) => setBody(e.target.value)}>
              {t.bodies.map(([id, n]) => <option key={id.join()} value={id.join()}>{n}</option>)}
            </select>
          </label>
          <input type="text" className="below" aria-label="Name of the new piece" placeholder="Name of the piece" value={name} onChange={(e) => setName(e.target.value)} />
          <button className="wide" disabled={name.trim() === ""}>Make a piece</button>
        </form>
      ) : (
        <p className="hint first">Any body can become a piece. Make one in Build, Sketch, Sign or Sculpt, then come back here.</p>
      )}
    </section>
  );
}

/** Removing a file cannot be undone, so it takes a second click. */
function DropButton({ what, onDrop }: { what: string; onDrop: () => void }) {
  const [sure, setSure] = useState(false);
  return (
    <button data-keep title={`Remove ${what} from your library`} onBlur={() => setSure(false)} onClick={() => (sure ? onDrop() : setSure(true))}>
      {sure ? "Really remove?" : "Remove"}
    </button>
  );
}

// ---- The fields that both the track and its pieces have ----

type Field = { key: keyof TrackFields; label: (f: TrackFields) => string; unit?: string; whole?: boolean; check?: boolean; when?: (f: TrackFields) => boolean };
const walls = (f: TrackFields) => f.section === "road" || f.section === "marble";
const railed = (f: TrackFields) => ["tube", "box", "wooden", "flat"].includes(f.section);
const SHAPE: Field[] = [
  { key: "gauge", label: (f) => (walls(f) ? "Between the walls" : "Gauge"), when: (f) => f.section !== "own" },
  { key: "width", label: () => "Width" },
  { key: "height", label: (f) => (f.section === "tube" || f.section === "box" ? "Thickness of the spine" : "Thickness of the bed") },
  { key: "rail", label: (f) => (walls(f) ? "Wall height" : f.section === "grooved" ? "Groove width" : "Rail size"), when: (f) => f.section !== "own" },
  { key: "groove", label: () => "Groove depth", when: (f) => f.section === "grooved" },
  { key: "ties", label: () => "Between sleepers", when: railed },
  { key: "tieWidth", label: () => "Sleeper width", when: (f) => railed(f) && f.ties > 0 },
  { key: "ballast", label: () => "Ballast bed", check: true, when: (f) => f.section === "flat" },
  { key: "lanes", label: () => "Tracks side by side", unit: "", whole: true },
  { key: "spacing", label: () => "Between their middles", when: (f) => f.lanes > 1 },
];
const CURVE: Field[] = [
  { key: "radius", label: () => "Curve radius" },
  { key: "angle", label: () => "Curve angle", unit: "°" },
];
const LEAN: Field[] = [
  { key: "autoBank", label: () => "Lean into curves", check: true },
  { key: "bank", label: () => "Lean at that radius", unit: "°", when: (f) => f.autoBank },
];
const shaped = (f: TrackFields) => ["peg", "puzzle", "clip"].includes(f.connector);
const PLAY: Field[] = [
  { key: "play", label: () => "Connector clearance", when: (f) => f.connector !== "none" },
  { key: "tabLong", label: () => "How far it sticks out", when: shaped },
  { key: "tabWide", label: () => "Width of its head", when: shaped },
  { key: "tabNeck", label: () => "Width of its neck", when: shaped },
  { key: "tabThick", label: () => "How thick it is", when: (f) => shaped(f) || f.connector === "own" },
];

type Put = (key: keyof TrackFields, value: unknown) => void;
type Side = (key: keyof TrackFields) => ReactNode;

function FieldRows({ list, f, put, side }: { list: Field[]; f: TrackFields; put: Put; side?: Side }) {
  return list
    .filter((x) => x.when?.(f) ?? true)
    .map((x) => (
      <div key={x.key} className="make" data-own={!!side?.(x.key)}>
        {x.check ? (
          <Check label={x.label(f)} on={!!f[x.key]} onChange={(on) => put(x.key, on)} />
        ) : (
          <NumberField label={x.label(f)} unit={x.unit} value={Number(f[x.key])} onChange={(v) => put(x.key, x.whole ? Math.min(6, Math.max(1, Math.round(v))) : v)} />
        )}
        {side?.(x.key)}
      </div>
    ));
}

function Colors({ f, put, catalog, side }: { f: TrackFields; put: Put; catalog: Catalog; side?: Side }) {
  const names = railed(f) ? ["Bed", "Rails", "Sleepers"] : walls(f) || f.section === "own" ? ["Track"] : ["Track"];
  return (
    <>
      {names.map((name, i) => (
        <div key={name}>
          <div className="make" data-own={i === 0 && !!side?.("colors")}>
            <p className="label">{name} color</p>
            {i === 0 && side?.("colors")}
          </div>
          <Swatches label={`${name} color`} colors={catalog.colors} value={f.colors[i]} onChange={(c) => put("colors", f.colors.map((was, k) => (k === i ? c : was)))} />
        </div>
      ))}
    </>
  );
}

function SketchChoice({ label, value, sketches, onChange }: { label: string; value: number | null; sketches: State["sketches"]; onChange: (id: number | null) => void }) {
  const own = sketches.filter((s) => s.kind === "sketch");
  return (
    <>
      <label className="choice">
        {label}
        <select value={value ?? ""} onChange={(e) => onChange(e.target.value === "" ? null : Number(e.target.value))}>
          <option value="">Choose a sketch…</option>
          {own.map((s) => <option key={s.id} value={s.id}>{s.name}</option>)}
        </select>
      </label>
      {own.length === 0 && <p className="hint">Draw it in Sketch first. The origin is the middle of the underside.</p>}
    </>
  );
}

// ---- The right side ----

/** What counts for the whole track. */
export function TrackPanel({ t, sketches, catalog }: { t: TrackState; sketches: State["sketches"]; catalog: Catalog }) {
  return (
    <>
      <Findings t={t} />
      <Whole t={t} sketches={sketches} catalog={catalog} />
      <SupportFields t={t} catalog={catalog} />
      <CarFields t={t} catalog={catalog} />
      <TrackParts t={t} />
      <section>
        <button className="primary wide first" onClick={() => rail({ do: "close" })}>Done</button>
      </section>
    </>
  );
}

/** What is picked: a piece, several, or a support. Null if nothing is. */
export function trackPicked(t: TrackState, catalog: Catalog): { title: string; panel: ReactNode } | null {
  if (t.post) return { title: "Support", panel: <PostFields t={t} /> };
  if (t.picked.length > 1) {
    const panel = (
      <section>
        <OwnFields t={t} pieces={t.track.pieces.filter((p) => t.picked.includes(p.id))} catalog={catalog} />
        <button className="wide" onClick={() => rail({ do: "remove", pieces: t.picked })}>Remove all of them</button>
      </section>
    );
    return { title: `${t.picked.length} pieces`, panel };
  }
  const one = t.track.pieces.find((p) => p.id === t.picked[0]);
  return one ? { title: t.pieces.find((p) => p.id === one.id)!.name, panel: <PieceFields key={one.id} t={t} piece={one} catalog={catalog} /> } : null;
}

/** The value beside the handle that is in use. */
export function TrackOverlay({ t }: { t: TrackState }) {
  return <div className="overlay">{t.tag && <span className="tag hint-tag" style={{ left: t.tag.x, top: t.tag.y }}>{t.tag.text}</span>}</div>;
}

const pick = (pieces: number[]) => rail({ do: "pick", pieces, extend: false });

function Findings({ t }: { t: TrackState }) {
  if (t.pieces.length === 0) return null;
  const { notes } = t.facts;
  const name = (id: number | null) => t.pieces.find((p) => p.id === id)?.name;
  return (
    <section className="report">
      <h2>Check</h2>
      {t.problem && <p className="warning">{t.problem} The last working track is shown.</p>}
      {notes.slice(0, 6).map((n) => (
        <div key={`${n.piece} ${n.text}`} className="finding">
          <p>{name(n.piece) ? `${name(n.piece)}: ` : ""}{n.text}</p>
          {name(n.piece) && <button onClick={() => pick([n.piece!])}>Show</button>}
        </div>
      ))}
      {notes.length > 6 && <p className="warning">{notes.length - 6} more like these.</p>}
      {!t.problem && notes.length === 0 && !t.working && <p className="status done">Everything fits.</p>}
      <p className="hint">{t.length} mm of track. {t.open.length === 0 ? "No open ends." : t.open.length === 1 ? "1 open end." : `${t.open.length} open ends.`}</p>
    </section>
  );
}

function PostFields({ t }: { t: TrackState }) {
  const post = t.post!;
  const set = (change: Partial<typeof post>) => rail({ do: "movePost", ...post, ...change });
  return (
    <section>
      <div className="numbers first"><NumberField label="Moved along the track" value={post.shift} onChange={(shift) => set({ shift })} /></div>
      <button className="wide" onClick={() => set({ off: true })}>Take it away</button>
      <p className="hint">Drag it along the track to move it.</p>
    </section>
  );
}

function PieceFields({ t, piece, catalog }: { t: TrackState; piece: TrackPiece; catalog: Catalog }) {
  const row = t.pieces.find((p) => p.id === piece.id)!;
  const { kind } = piece;
  const { unit } = t.track;
  const set = kindSetter(piece);
  const number = (key: string, label: string, u = "mm") => <NumberField key={key} label={label} unit={u} value={(kind as unknown as Record<string, number>)[key]} onChange={(v) => set({ [key]: v })} />;
  const side = (left: boolean) => (
    <Choice label="Direction" value={left ? "left" : "right"} options={[["left", "To the left"], ["right", "To the right"]]} onChange={(v) => set({ left: v === "left" })} />
  );
  return (
    <section>
      {"length" in kind && !(kind.type === "ride" && kind.go !== "straight") && <LengthField value={kind.length} unit={unit} onChange={(length) => set({ length })} />}
      {(kind.type === "curve" || kind.type === "helix" || kind.type === "corkscrew") && side(kind.left)}
      {kind.type === "form" && ["siding", "crossover", "delta", "shift", "turningLoop"].includes(kind.form) && side(kind.left)}
      {kind.type === "ride" && <Choice label="Direction" value={kind.go} options={[["straight", "Straight on"], ["left", "To the left"], ["right", "To the right"]]} onChange={(go) => set({ go })} />}
      {kind.type === "form" && kind.form === "fan" && <Check label="Buffer stops at their ends" on={kind.stops} onChange={(stops) => set({ stops })} />}
      {((kind.type === "form" && !["shift", "turningLoop"].includes(kind.form)) || kind.type === "ways") && <Check label="Switches that can be moved" on={kind.switch} onChange={(v) => set({ switch: v })} />}
      {kind.type === "junction" && (
        <>
          <Choice label="Branches off" value={kind.fork} options={[["left", "To the left"], ["right", "To the right"], ["y", "To both sides"]]} onChange={(fork) => set({ fork })} />
          <Check label="Switch that can be moved" on={kind.switch} onChange={(v) => set({ switch: v })} />
        </>
      )}
      {kind.type === "station" && <Choice label="Platform" value={kind.sides} options={[["left", "On the left"], ["right", "On the right"], ["both", "On both sides"]]} onChange={(sides) => set({ sides })} />}
      <div className="numbers">
        {(kind.type === "straight" || kind.type === "curve" || kind.type === "helix") && number("rise", "Height change")}
        {kind.type === "helix" && number("turns", "Turns", "")}
        {kind.type === "bridge" && number("height", "Height")}
        {kind.type === "crossing" && number("angle", "Angle", "°")}
        {kind.type === "station" && number("platform", "Platform width")}
        {(kind.type === "loop" || kind.type === "corkscrew") && number("radius", "Radius")}
        {kind.type === "loop" && number("shift", "Shift to the side")}
        {kind.type === "form" && ["siding", "fan", "crossover", "scissors", "shift"].includes(kind.form) && number("gap", "Between tracks")}
        {kind.type === "form" && kind.form === "fan" && <NumberField label="Number of tracks" unit="" value={kind.count} onChange={(v) => set({ count: Math.min(8, Math.max(2, Math.round(v))) })} />}
        {kind.type === "ride" && <NumberField label="Slope at its end" unit="°" value={kind.slope[1]} onChange={(v) => set({ slope: [kind.slope[0], v] })} />}
        {kind.type === "ride" && !piece.on && <NumberField label="Slope at its start" unit="°" value={kind.slope[0]} onChange={(v) => set({ slope: [v, kind.slope[1]] })} />}
      </div>
      {kind.type === "path" && <PathFields t={t} piece={piece} points={kind.points} closed={kind.closed} set={set} />}
      {kind.type === "ways" && <WaysFields t={t} piece={piece} name={kind.name} ways={kind.ways} set={set} />}
      {kind.type === "turntable" && <TurntableFields ways={kind.ways} facing={kind.facing} set={set} />}
      {(kind.type === "form" || kind.type === "junction" || kind.type === "crossing") && (
        <button className="wide" title="Move its ends, and add or remove ways" onClick={() => rail({ do: "byHand", piece: piece.id })}>Change it by hand</button>
      )}
      {kind.type === "own" && <Ports t={t} name={kind.shape} />}
      {kind.type === "link" && <p className="hint">It bends by itself, whatever the pieces around it do.</p>}
      {!piece.on && (
        <>
          <h3>Place</h3>
          <div className="numbers">
            {["X", "Y", "Height"].map((a, i) => (
              <NumberField key={a} label={a} value={piece.at[i]} onChange={(v) => rail({ do: "place", piece: piece.id, at: piece.at.map((w, k) => (k === i ? v : w)) as TrackPiece["at"], yaw: piece.yaw })} />
            ))}
            <NumberField label="Direction" unit="°" value={round(piece.yaw, 2)} onChange={(yaw) => rail({ do: "place", piece: piece.id, at: piece.at, yaw })} />
          </div>
        </>
      )}
      <OwnFields t={t} pieces={[piece]} catalog={catalog} />
      <div className="pair split">
        {piece.on && kind.type !== "link" && <button title="It can be dragged away, with all that is attached to it" onClick={() => rail({ do: "detach", piece: piece.id })}>Detach</button>}
        {piece.on && row.ends > 1 && kind.type !== "link" && <button title="Turn it around, so that its next end is attached" onClick={() => rail({ do: "turn", piece: piece.id })}>Turn</button>}
        <button onClick={() => rail({ do: "remove", pieces: [piece.id] })}>Remove</button>
      </div>
    </section>
  );
}

const kindSetter = (piece: TrackPiece) => (change: object) => rail({ do: "setKind", piece: piece.id, kind: { ...piece.kind, ...change } as TrackKind }, gestureFor(`kind ${piece.id}`));

/** The point of a path, or the place of a junction, that is picked. */
export function trackPoint(t: TrackState): { title: string; panel: ReactNode } | null {
  const piece = t.picked.length === 1 ? t.track.pieces.find((p) => p.id === t.picked[0]) : undefined;
  if (!piece || t.point === null) return null;
  const key = `${piece.id} ${t.point}`;
  const { kind } = piece;
  if (kind.type === "path") return { title: `Point ${t.point + 1}`, panel: <PointFields key={key} piece={piece} i={t.point} points={kind.points} closed={kind.closed} /> };
  return kind.type === "ways" ? { title: `Place ${t.point + 1}`, panel: <PlaceFields key={key} piece={piece} i={t.point} ways={kind.ways} /> } : null;
}

function PathFields({ t, piece, points, closed, set }: { t: TrackState; piece: TrackPiece; points: PathPoint[]; closed: boolean; set: (change: object) => void }) {
  return (
    <>
      {(closed || !piece.on) && <Check label="Closed circuit" on={closed} onChange={(v) => set({ closed: v })} />}
      <p className="label">Points</p>
      <div className="chips lengths" role="group" aria-label="Points">
        {points.map((_, k) => <button key={k} aria-pressed={k === t.point} onClick={() => rail({ do: "pick", pieces: [piece.id], point: k, extend: false })}>{k + 1}</button>)}
      </div>
      <p className="hint">Drag a point in the view. Its blue arrow moves it up and down, its yellow handle leans the track. Drag a small white dot to add a point there.</p>
    </>
  );
}

function PointFields({ piece, i, points, closed }: { piece: TrackPiece; i: number; points: PathPoint[]; closed: boolean }) {
  const p = points[i];
  if (!p) return null;
  const put = (change: Partial<PathPoint>) => rail({ do: "setPoint", piece: piece.id, index: i, ...p, ...change }, gestureFor(`point ${piece.id} ${i}`));
  return (
    <section>
      <div className="numbers first">
        {["X", "Y", "Height"].map((a, k) => (
          <NumberField key={a} label={a} value={round(p.at[k], 3)} onChange={(v) => put({ at: p.at.map((w, j) => (j === k ? v : w)) as PathPoint["at"] })} />
        ))}
      </div>
      <Check label="Lean by itself" on={p.tilt === null} onChange={(on) => put({ tilt: on ? null : 0 })} />
      {p.tilt !== null && <div className="make"><NumberField label="Lean to the left" unit="°" value={p.tilt} onChange={(tilt) => put({ tilt })} /></div>}
      <div className="pair split">
        <button onClick={() => rail({ do: "addPoint", piece: piece.id, index: i })}>Add after it</button>
        <button disabled={i === 0 || points.length <= (closed ? 3 : 2)} onClick={() => rail({ do: "removePoint", piece: piece.id, index: i })}>Remove point</button>
      </div>
    </section>
  );
}

const turned = (yaw: number) => ((((yaw + 180) % 360) + 360) % 360) - 180;
/** The places of a junction, in the order the view numbers them. */
function knots(ways: Course[]) {
  const all: { at: [number, number]; yaw: number; list: [number, number][] }[] = [];
  const same = (a: number, b: number) => Math.abs(turned(a - b)) < 0.05;
  ways.forEach((w, i) =>
    w.stops.forEach((s, j) => {
      const there = all.find((k) => Math.hypot(k.at[0] - s.at[0], k.at[1] - s.at[1]) < 0.05 && (same(k.yaw, s.yaw) || same(k.yaw, s.yaw + 180)));
      if (there) there.list.push([i, j]);
      else all.push({ ...s, list: [[i, j]] });
    }),
  );
  return all;
}

const placeOf = (all: ReturnType<typeof knots>, way: number, stop: number) => all.findIndex((q) => q.list.some(([a, b]) => a === way && b === stop)) + 1;

/** A junction put together by hand. */
function WaysFields({ t, piece, name, ways, set }: { t: TrackState; piece: TrackPiece; name: string; ways: Course[]; set: (change: object) => void }) {
  const all = knots(ways);
  return (
    <>
      <p className="label">Name</p>
      <TextField label="Name of the junction" value={name} placeholder="Own junction" onChange={(name) => set({ name })} />
      <p className="label">Places</p>
      <div className="chips lengths" role="group" aria-label="Places">
        {all.map((_, n) => <button key={n} aria-pressed={n === t.point} onClick={() => rail({ do: "pick", pieces: [piece.id], point: n, extend: false })}>{n + 1}</button>)}
      </div>
      <p className="hint">Click a blue point in the view, then drag it. Shift-click another one to add a way between them, or to take it away.</p>
      <p className="label">Ways</p>
      <ul className="found first">
        {ways.map((w, n) => (
          <li key={n}>
            <span>{placeOf(all, n, 0)} – {placeOf(all, n, w.stops.length - 1)}</span>
            <button aria-pressed={w.buffer} title="Ends at a buffer stop instead of a connector" onClick={() => set({ ways: ways.map((v, m) => (m === n ? { ...v, buffer: !v.buffer } : v)) })}>Buffer</button>
            <button disabled={ways.length < 2} onClick={() => set({ ways: ways.filter((_, m) => m !== n) })}>Remove</button>
          </li>
        ))}
      </ul>
    </>
  );
}

function PlaceFields({ piece, i, ways }: { piece: TrackPiece; i: number; ways: Course[] }) {
  const all = knots(ways);
  const k = all[i];
  if (!k) return null;
  const move = (at: [number, number], yaw: number) =>
    kindSetter(piece)({
      ways: ways.map((w, a) => ({
        ...w,
        stops: w.stops.map((s, b) => (k.list.some(([x, y]) => x === a && y === b) ? { at, yaw: Math.abs(turned(s.yaw - k.yaw)) < 0.05 ? turned(yaw) : turned(yaw + 180) } : s)),
      })),
    });
  const linked = (a: number, b: number) => ways.some((w, n) => [[a, b], [b, a]].some(([p, q]) => placeOf(all, n, 0) === p + 1 && placeOf(all, n, w.stops.length - 1) === q + 1));
  return (
    <section>
      <div className="numbers first">
        <NumberField label="X" value={round(k.at[0], 2)} onChange={(v) => move([v, k.at[1]], k.yaw)} />
        <NumberField label="Y" value={round(k.at[1], 2)} onChange={(v) => move([k.at[0], v], k.yaw)} />
        <NumberField label="Direction" unit="°" value={round(k.yaw, 2)} onChange={(yaw) => move(k.at, yaw)} />
      </div>
      <p className="label">Ways from here to</p>
      <div className="chips lengths" role="group" aria-label="Ways from here to">
        {all.map((_, n) => n !== i && <button key={n} aria-pressed={linked(i, n)} onClick={() => rail({ do: "link", piece: piece.id, from: i, to: n })}>{n + 1}</button>)}
        <button title="A way from here to a new end" onClick={() => rail({ do: "branch", piece: piece.id, from: i })}>New end</button>
      </div>
      <button className="wide" title="With the ways that begin or end there" onClick={() => rail({ do: "removePoint", piece: piece.id, index: i })}>Remove this place</button>
    </section>
  );
}

function TurntableFields({ ways, facing, set }: { ways: number[]; facing: number; set: (change: object) => void }) {
  const free = () => {
    // In the middle of the widest gap.
    const all = [...ways.map((w) => ((w % 360) + 360) % 360), 180].sort((a, b) => a - b);
    const gaps = all.map((a, i) => [(all[i + 1] ?? all[0] + 360) - a, a]);
    const [wide, from] = gaps.reduce((a, b) => (b[0] > a[0] ? b : a));
    return turned(Math.round(from + wide / 2));
  };
  return (
    <>
      <p className="label">Ends besides the first</p>
      <ul className="found first ends">
        {ways.map((w, i) => (
          <li key={i}>
            <NumberField label={`End ${i + 2}`} unit="°" value={round(w, 2)} onChange={(v) => set({ ways: ways.map((q, k) => (k === i ? turned(v) : q)) })} />
            <button aria-pressed={facing === i + 1} title="Shows the disc turned this way" onClick={() => set({ facing: facing === i + 1 ? 0 : i + 1 })}>Turn to</button>
            <button aria-label={`Remove end ${i + 2}`} onClick={() => set({ ways: ways.filter((_, k) => k !== i), facing: 0 })}>✕</button>
          </li>
        ))}
      </ul>
      <button className="wide" disabled={ways.length >= 23} onClick={() => set({ ways: [...ways, free()] })}>Add an end</button>
      <p className="hint">The disc lies loose in its base. Turn it by the knob.</p>
    </>
  );
}

/** The ends of a piece that the user made. */
function Ports({ t, name }: { t: TrackState; name: string }) {
  const shape = t.track.shapes.find((s) => s.name === name);
  if (!shape) return null;
  const set = (ports: TrackPort[]) => rail({ do: "setShape", name, ports }, gestureFor(`ports ${name}`));
  const put = (i: number, port: TrackPort) => set(shape.ports.map((p, k) => (k === i ? port : p)));
  return (
    <>
      {shape.ports.map((p, i) => (
        <details key={i} className="own">
          <summary>End {i + 1}</summary>
          <div className="numbers">
            {["X", "Y", "Height"].map((a, k) => (
              <NumberField key={a} label={a} value={p.pos[k]} onChange={(v) => put(i, { ...p, pos: p.pos.map((w, j) => (j === k ? v : w)) as TrackPort["pos"] })} />
            ))}
            <NumberField label="Direction" unit="°" value={p.yaw} onChange={(yaw) => put(i, { ...p, yaw })} />
          </div>
        </details>
      ))}
      <div className="pair split">
        <button disabled={shape.ports.length >= 8} onClick={() => set([...shape.ports, { pos: [0, 0, 0], yaw: 90 }])}>Add an end</button>
        <button disabled={shape.ports.length <= 1} onClick={() => set(shape.ports.slice(0, -1))}>Remove the last</button>
      </div>
      <p className="hint">Ends sit at the middle of the underside of the track. Connectors are cut into the body there.</p>
    </>
  );
}

/** What one piece, or several, do differently. */
function OwnFields({ t, pieces, catalog }: { t: TrackState; pieces: TrackPiece[]; catalog: Catalog }) {
  const first = pieces[0];
  const row = t.pieces.find((p) => p.id === first?.id);
  if (!first || !row) return null;
  const f = row.fields;
  const ids = pieces.map((p) => p.id);
  const put = (field: keyof OwnTrack | null, value: unknown) => rail({ do: "own", pieces: ids, field, value }, field ? gestureFor(`own ${field} ${ids}`) : 0);
  const side = (key: keyof OwnTrack) =>
    pieces.some((p) => p.own[key] !== undefined) && (
      <button className="reset" title="Use the setting for the whole track again" onClick={() => put(key, null)}>Reset</button>
    );
  const differs = pieces.some((p) => Object.keys(p.own).length > 0);
  const bends = pieces.some((p) => ["curve", "junction", "helix"].includes(p.kind.type) || (p.kind.type === "ride" && p.kind.go !== "straight") || (p.kind.type === "form" && p.kind.form === "threeWay"));
  const made = !pieces.every((p) => p.kind.type === "own");
  const { ends = [], tilt = [] } = first.own;
  const swap = <T,>(list: T[], i: number, v: T, n: number) => Array.from({ length: n }, (_, k) => (k === i ? v : (list[k] ?? null)));
  return (
    <>
      {bends && <FieldRows list={CURVE.filter((x) => x.key !== "angle" || !pieces.every((p) => p.kind.type === "helix"))} f={f} put={put} side={side} />}
      <details className="own" open={differs}>
        <summary>Only for {pieces.length > 1 ? "these pieces" : "this piece"}{differs && <span className="mark"> · differs</span>}</summary>
        {made && (
          <>
            <div className="make" data-own={!!side("section")}><Choice label="Cross section" value={f.section} options={SECTIONS} onChange={(v) => put("section", v)} />{side("section")}</div>
            <FieldRows list={SHAPE} f={f} put={put} side={side} />
          </>
        )}
        <div className="make" data-own={!!side("connector")}><Choice label="Connector" value={f.connector} options={CONNECTORS} onChange={(v) => put("connector", v)} />{side("connector")}</div>
        <FieldRows list={PLAY} f={f} put={put} side={side} />
        {made && <FieldRows list={LEAN} f={f} put={put} side={side} />}
        {pieces.length === 1 && row.ports > 0 && (
          <>
            {f.connector !== "none" &&
              Array.from({ length: row.ports }, (_, i) => (
                <Choice
                  key={i}
                  label={`Connector at end ${(i % row.ends) + 1}${row.ports > row.ends ? `, track ${Math.floor(i / row.ends) + 1}` : ""}`}
                  value={ends[i] ?? "auto"}
                  options={[["auto", "Fits its neighbour"], ["tab", "Sticks out"], ["socket", "Hole"], ["none", "None, smooth"]]}
                  onChange={(v) => {
                    const next = swap(ends, i, v === "auto" ? null : v, row.ports);
                    put("ends", next.some((x) => x) ? next : null);
                  }}
                />
              ))}
            {made && row.ends === 2 &&
              [0, 1].map((i) => (
                <div key={i}>
                  <Check
                    label={`Set the lean at end ${i + 1}`}
                    on={tilt[i] != null}
                    onChange={(on) => {
                      const next = swap(tilt, i, on ? 0 : null, 2);
                      put("tilt", next.some((x) => x != null) ? next : null);
                    }}
                  />
                  {tilt[i] != null && <div className="make"><NumberField label="Lean to the left" unit="°" value={tilt[i]!} onChange={(v) => put("tilt", swap(tilt, i, v, 2))} /></div>}
                </div>
              ))}
          </>
        )}
        {made && <Colors f={f} put={put} catalog={catalog} side={side} />}
        {differs && <button className="wide" onClick={() => put(null, null)}>Reset everything</button>}
      </details>
    </>
  );
}

function Whole({ t, sketches, catalog }: { t: TrackState; sketches: State["sketches"]; catalog: Catalog }) {
  const { fields: f, unit, profile, tab, pieces } = t.track;
  const put: Put = (key, value) => rail({ do: "fields", fields: { ...f, [key]: value } }, gestureFor(`track ${key}`));
  const differ = pieces.filter((p) => Object.keys(p.own).length > 0).map((p) => p.id);
  const uses = (key: "section" | "connector") => f[key] === "own" || t.pieces.some((p) => p.fields[key] === "own");
  return (
    <section>
      <h2>Track system: {t.track.system}</h2>
      <Drawing t={t} catalog={catalog} />
      <Choice label="Cross section" value={f.section} options={SECTIONS} onChange={(v) => put("section", v)} />
      {uses("section") && <SketchChoice label="Sketch of the cross section" value={profile} sketches={sketches} onChange={(id) => rail({ do: "sketches", profile: id, tab })} />}
      {f.section === "flat" && (
        <div className="chips" role="group" aria-label="Model gauges">
          {GAUGES.map(([n, g]) => (
            <button
              key={n}
              aria-pressed={f.gauge === g}
              title={`${g} mm, with bed, sleepers and curves to match`}
              onClick={() => {
                const k = g / f.gauge;
                const by = (v: number) => round(v * k);
                rail({ do: "fields", fields: { ...f, gauge: g, width: by(f.width), height: Math.max(3, by(f.height)), rail: Math.max(1.4, by(f.rail)), spacing: by(f.spacing), radius: Math.round(f.radius * k), ties: by(f.ties), tieWidth: Math.max(1.2, by(f.tieWidth)) } });
              }}
            >
              {n} {g} mm
            </button>
          ))}
        </div>
      )}
      <FieldRows list={SHAPE} f={f} put={put} />
      <h3>Lengths and curves</h3>
      <div className="make"><NumberField label="Length of a full piece" value={unit} onChange={(unit) => rail({ do: "unit", unit })} /></div>
      <FieldRows list={[...CURVE, ...LEAN]} f={f} put={put} />
      {f.autoBank && <p className="hint">Short curves lean less, so that a stiff car can follow.</p>}
      <h3>Connectors</h3>
      <Choice label="Kind" value={f.connector} options={CONNECTORS} onChange={(v) => put("connector", v)} />
      {uses("connector") && <SketchChoice label="Sketch of the connector" value={tab} sketches={sketches} onChange={(id) => rail({ do: "sketches", profile, tab: id })} />}
      <FieldRows list={PLAY} f={f} put={put} />
      {f.connector !== "none" && f.connector !== "pin" && <p className="hint">To fit track that you have, measure its connector and type in the sizes. A size of 0 is worked out from the track.</p>}
      <button className="wide" title="Two short pieces in a track of their own" onClick={() => rail({ do: "testPair" })}>Make a pair to test the fit</button>
      <Colors f={f} put={put} catalog={catalog} />
      {differ.length > 0 && (
        <button className="wide" onClick={() => rail({ do: "own", pieces: differ, field: null, value: null })}>
          Reset {differ.length === 1 ? "the piece that differs" : `all ${differ.length} pieces that differ`}
        </button>
      )}
      <Systems t={t} />
    </section>
  );
}

/** Keeps these settings under a name, for other designs. */
function Systems({ t }: { t: TrackState }) {
  const now = t.track.system;
  const mine = t.systems.includes(now);
  const [name, setName] = useState("");
  return (
    <>
      <h3>Keep these settings</h3>
      {mine && <button className="wide first" onClick={() => rail({ do: "saveSystem", name: now, replace: true })}>Save changes to {now}</button>}
      <form
        className="below"
        onSubmit={(e) => {
          e.preventDefault();
          rail({ do: "saveSystem", name });
          setName("");
        }}
      >
        <input type="text" aria-label="Name of the new track system" placeholder={`${now} 2`} value={name} onChange={(e) => setName(e.target.value)} />
        <button className="wide" disabled={name.trim() === ""}>Save as a new system</button>
      </form>
      {t.systems.length > 0 && (
        <details className="own">
          <summary>My track systems</summary>
          <ul className="found">
            {t.systems.map((n) => (
              <li key={n}>
                <TextField label={`Name of ${n}`} value={n} onChange={(to) => to.trim() !== "" && rail({ do: "renameSystem", name: n, to })} />
                <DropButton what={n} onDrop={() => rail({ do: "dropSystem", name: n })} />
                <button disabled={n === now} onClick={() => rail({ do: "system", system: null, name: n })}>Use</button>
              </li>
            ))}
          </ul>
        </details>
      )}
    </>
  );
}

/** The cross section, and the connector with the hole for it. */
function Drawing({ t, catalog }: { t: TrackState; catalog: Catalog }) {
  const { section, tab, hole } = t.drawing;
  const path = (l: Loops) => l.map((p) => `M${p.map(([x, y]) => `${x.toFixed(2)} ${(-y).toFixed(2)}`).join("L")}Z`).join("");
  const box = (l: Loops) => {
    const [xs, ys] = [0, 1].map((k) => l.flat().map((p) => p[k]));
    return [Math.min(...xs), Math.min(...ys), Math.max(...xs), Math.max(...ys)];
  };
  const view = ([x, y, X, Y]: number[]) => `${x - 1} ${-Y - 1} ${X - x + 2} ${Y - y + 2}`;
  const all = section.flatMap(([l]) => l);
  if (all.length === 0) return null;
  const a = box(all);
  const h = hole.length > 0 ? box(hole) : null;
  const w = tab.length > 0 ? box(tab) : null;
  return (
    <div className="drawing">
      <figure>
        <svg viewBox={view(a)} aria-label="Cross section">
          {section.map(([l, c], i) => <path key={i} d={path(l)} fill={catalog.colors[c]?.[1]} fillRule="evenodd" />)}
        </svg>
        <figcaption>{round(a[2] - a[0])} × {round(a[3] - a[1])} mm</figcaption>
      </figure>
      {h && w && (
        <figure>
          <svg viewBox={view(h)} aria-label="Connector, and the hole for it">
            <path className="hole" d={path(hole)} fillRule="evenodd" />
            <path d={path(tab)} fill={catalog.colors[t.track.fields.colors[0]]?.[1]} fillRule="evenodd" />
          </svg>
          <figcaption>{round(w[2])} × {round(w[3] - w[1])} mm</figcaption>
        </figure>
      )}
    </div>
  );
}

function SupportFields({ t, catalog }: { t: TrackState; catalog: Catalog }) {
  const { supports: s, moved } = t.track;
  const set = (change: Partial<typeof s>) => rail({ do: "supports", supports: { ...s, ...change } }, gestureFor(`supports ${Object.keys(change)}`));
  return (
    <section>
      <h2>Supports</h2>
      <Check label="Hold up raised track" on={s.on} onChange={(on) => set({ on })} />
      {s.on && (
        <>
          <div className="numbers">
            <NumberField label="Distance between them" value={s.every} onChange={(every) => set({ every })} />
            <NumberField label="Thickness" value={s.size} onChange={(size) => set({ size })} />
          </div>
          <Swatches label="Color of the supports" colors={catalog.colors} value={s.color} onChange={(color) => set({ color })} />
          {moved.length > 0 && <button className="wide" onClick={() => rail({ do: "resetPosts" })}>Put all back in place</button>}
        </>
      )}
      <Check label="Ground plate" on={s.plate > 0} onChange={(on) => set({ plate: on ? 3 : 0 })} />
      {s.plate > 0 && <div className="make"><NumberField label="Plate thickness" value={s.plate} onChange={(plate) => set({ plate })} /></div>}
    </section>
  );
}

function CarFields({ t, catalog }: { t: TrackState; catalog: Catalog }) {
  const { vehicle: v, fields } = t.track;
  const set = (change: Partial<typeof v>) => rail({ do: "vehicle", vehicle: { ...v, ...change } }, gestureFor(`car ${Object.keys(change)}`));
  const marble = fields.section === "marble";
  return (
    <section>
      <h2>{marble ? "Marble" : "Car"}</h2>
      <Check label={marble ? "Make a marble" : "Make a car"} on={v.on} onChange={(on) => set({ on })} />
      <div className="numbers">
        {marble ? (
          <NumberField label="Diameter" value={v.width} onChange={(d) => set({ length: d, width: d, height: d, base: Math.min(v.base, d) })} />
        ) : (
          <>
            <NumberField label="Length" value={v.length} onChange={(length) => set({ length, base: Math.min(v.base, length) })} />
            <NumberField label="Width" value={v.width} onChange={(width) => set({ width })} />
            <NumberField label="Height" value={v.height} onChange={(height) => set({ height })} />
            <NumberField label="Between axles" value={v.base} onChange={(base) => set({ base })} />
          </>
        )}
      </div>
      {v.on && <Swatches label="Color of the car" colors={catalog.colors} value={v.color} onChange={(color) => set({ color })} />}
      <button className="wide" onClick={() => rail({ do: "fitVehicle" })}>Make it fit the track</button>
      <p className="hint">Its size is used for all checks, also when it is not made.</p>
    </section>
  );
}

/** Everything there is to print. */
function TrackParts({ t }: { t: TrackState }) {
  if (t.pieces.length === 0) return null;
  const { flat, bed, numbers } = t.track;
  const total = t.facts.rows.reduce((n, r) => n + r.count, 0);
  const members = (r: TrackState["facts"]["rows"][number]) => [...new Set(r.slots.flatMap((s) => (typeof s === "string" ? [] : "piece" in s ? [s.piece[0]] : "switch" in s ? [s.switch] : "blade" in s ? [s.blade[0]] : "disc" in s ? [s.disc] : [])))];
  return (
    <section className="report">
      <h2>Parts to print{total > 0 && ` (${total})`}</h2>
      <table className="gears parts" data-old={t.working}>
        <thead><tr><th>Name</th><th>Pcs</th><th>Size in mm</th></tr></thead>
        <tbody>
          {t.facts.rows.map((r, i) => {
            const own = members(r);
            return (
              <tr key={i} data-picked={own.some((id) => t.picked.includes(id))} onClick={() => own.length > 0 && pick(own)}>
                <td>{r.name}</td>
                <td>{r.count}</td>
                <td>{r.size.map((v) => Math.round(v)).join("×")}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
      <div className="make"><NumberField label="Split pieces longer than" value={bed} onChange={(bed) => rail({ do: "options", bed, numbers })} /></div>
      <Check label="Number the parts of split pieces" on={numbers} onChange={(numbers) => rail({ do: "options", bed, numbers })} />
      <Check label="Lay out flat for printing" on={flat} onChange={(on) => rail({ do: "flat", on })} />
      <p className="hint">{flat ? "The parts lie next to each other, ready to export." : "Lay them out flat before you export them for printing."}</p>
    </section>
  );
}
