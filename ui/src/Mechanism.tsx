import { type ReactNode, useEffect, useState } from "react";
import {
  type Catalog, type Drive, type Gear, gestureFor, type Joint, type Layer, type Link, mech, type MechState, type PartRef, type Ratio, ratios, type Template,
} from "./engine";
import { gearRadius, type MechTool, partKey } from "./BenchView";
import { Check, Icon, NumberField, TextField } from "./fields";
import { BoreFields, Making, OwnFields, Parts } from "./Making";

const TOOLS: [MechTool, string, string][] = [
  ["edit", "Edit", "Pick parts, and drag pivots and gears to change the shape (V)"],
  ["move", "By hand", "Drag a part and see everything follow (M)"],
  ["bar", "Bar", "Connect pivots with a bar (B)"],
  ["pivot", "Pivot", "A fixed pivot, or one more pivot on a part (P)"],
  ["gear", "Gear", "A gear on a pivot, on a part, or on a new fixed pivot (G)"],
];
const READY: [Exclude<Template["kind"], "planetary">, string][] = [
  ["fourBar", "Four-bar"],
  ["sliderCrank", "Slider-crank"],
  ["scissor", "Scissor lift"],
  ["parallel", "Parallel arm"],
  ["jansen", "Jansen leg"],
  ["klann", "Klann leg"],
  ["gearedLeg", "Geared leg"],
  ["rackPinion", "Rack and gear"],
];

const round = (v: number, digits = 2) => Number(v.toFixed(digits)).toString();

export function MechTools({ m, tool, setTool, teeth, setTeeth }: { m: MechState; tool: MechTool; setTool: (t: MechTool) => void; teeth: number; setTeeth: (n: number) => void }) {
  return (
    <aside className="library" aria-label="Mechanism tools">
      <section>
        <h2>Draw</h2>
        <div className="toolgrid">
          {TOOLS.map(([t, name, title]) => (
            <button key={t} className="tool" aria-pressed={tool === t} title={title} onClick={() => setTool(t)}>
              <Icon name={`mech-${t}`} />
              <span>{name}</span>
            </button>
          ))}
        </div>
        {tool === "gear" && (
          <div className="numbers">
            <NumberField label="Teeth of a new gear" unit="" value={teeth} onChange={(v) => setTeeth(Math.min(400, Math.max(4, Math.round(v))))} />
          </div>
        )}
      </section>
      {m.step === null && m.others.length > 0 && (
        <section>
          <h2>Open a mechanism</h2>
          <div className="stack">
            {m.others.map(([step, name]) => <button key={step} onClick={() => mech({ do: "open", step })}>{name}</button>)}
          </div>
        </section>
      )}
      <section>
        <h2>Ready-made</h2>
        <div className="toolgrid">
          {READY.map(([kind, name]) => (
            <button key={kind} className="tool" onClick={() => (setTool("edit"), mech({ do: "insert", template: { kind } }))}>
              <Icon name={kind} />
              <span>{name}</span>
            </button>
          ))}
        </div>
      </section>
      <Planetary />
      <RatioFinder />
    </aside>
  );
}

function Planetary() {
  const [set, setSet] = useState({ sun: 12, planet: 18, count: 3 });
  const ring = set.sun + 2 * set.planet;
  const change = (key: keyof typeof set) => (v: number) => setSet({ ...set, [key]: Math.max(1, Math.round(v)) });
  return (
    <section>
      <h2>Planetary gears</h2>
      <div className="numbers">
        <NumberField label="Sun teeth" unit="" value={set.sun} onChange={change("sun")} />
        <NumberField label="Planet teeth" unit="" value={set.planet} onChange={change("planet")} />
        <NumberField label="Planets" unit="" value={set.count} onChange={change("count")} />
      </div>
      <p className="hint">Ring with {ring} teeth. With the ring held, the carrier turns {round(1 + ring / set.sun)} times slower than the sun.</p>
      <button className="wide" onClick={() => mech({ do: "insert", template: { kind: "planetary", ...set } })}>Add planetary gears</button>
    </section>
  );
}

/** Finds tooth counts for a wanted ratio, and adds them as a train. */
function RatioFinder() {
  const [want, setWant] = useState({ ratio: 5, least: 10, most: 60, stages: 1 });
  const [found, setFound] = useState<Ratio[]>([]);
  useEffect(() => {
    let stale = false;
    void ratios(want.ratio, want.least, want.most, want.stages).then((r) => stale || setFound(r));
    return () => void (stale = true);
  }, [want]);
  const count = (v: number) => Math.min(200, Math.max(4, Math.round(v)));
  return (
    <section>
      <h2>Ratio finder</h2>
      <div className="numbers">
        <NumberField label="Times slower" unit="×" value={want.ratio} onChange={(ratio) => ratio > 0 && setWant({ ...want, ratio })} />
        <NumberField label="Fewest teeth" unit="" value={want.least} onChange={(v) => setWant({ ...want, least: count(v) })} />
        <NumberField label="Most teeth" unit="" value={want.most} onChange={(v) => setWant({ ...want, most: count(v) })} />
      </div>
      <div className="pair split" role="group" aria-label="Gear pairs">
        {[1, 2].map((n) => <button key={n} aria-pressed={want.stages === n} onClick={() => setWant({ ...want, stages: n })}>{n === 1 ? "One pair" : "Two pairs"}</button>)}
      </div>
      <ul className="found">
        {found.slice(0, 5).map((r) => (
          <li key={r.stages.join(" ")}>
            <span>{r.stages.map(([a, b]) => `${a}:${b}`).join(", ")}</span>
            <span className="quiet">{round(r.ratio, 4)}×</span>
            <button onClick={() => mech({ do: "addTrain", stages: r.stages })}>Add</button>
          </li>
        ))}
      </ul>
      {found.length === 0 && <p className="hint">Nothing fits between these tooth counts.</p>}
    </section>
  );
}

// ---- The right side ----

export function MechPanel({ m, catalog }: { m: MechState; catalog: Catalog }) {
  return (
    <>
      <Report m={m} />
      <Motors m={m} />
      {m.mechanism.gears.length > 0 && <Gears m={m} />}
      <Planes m={m} />
      <Making m={m} catalog={catalog} />
      <Parts m={m} />
      <section>
        <button className="primary wide first" onClick={() => mech({ do: "close" })}>Done</button>
      </section>
    </>
  );
}

/** What is picked: a pivot, a bar, a gear, or several. Null if nothing is. */
export function mechPicked(m: MechState, catalog: Catalog): { title: string; panel: ReactNode } | null {
  const { joints, links, gears } = m.mechanism;
  const only = m.picked.length === 1 ? m.picked[0] : null;
  const joint = only && "pin" in only ? joints.find((j) => j.id === only.pin) : undefined;
  const link = only && "link" in only ? links.find((l) => l.id === only.link) : undefined;
  const gear = only && "gear" in only ? gears.find((g) => g.id === only.gear) : undefined;
  if (joint) return { title: "Selected pivot", panel: <JointFields key={joint.id} m={m} joint={joint} catalog={catalog} /> };
  if (link) return { title: "Selected bar", panel: <LinkFields key={link.id} m={m} link={link} catalog={catalog} /> };
  if (gear) return { title: "Selected gear", panel: <GearFields key={gear.id} m={m} gear={gear} catalog={catalog} /> };
  return m.picked.length > 1 ? { title: `${m.picked.length} parts`, panel: <Several m={m} catalog={catalog} /> } : null;
}

const pick = (parts: PartRef[]) => mech({ do: "pick", parts, plane: null, extend: false });

/** What stops it, what touches, and what nothing drives. */
function Report({ m }: { m: MechState }) {
  const { joints, links, gears, drives } = m.mechanism;
  if (joints.length === 0) return null;
  const name = (id: number) => {
    const j = joints.find((j) => j.id === id);
    return j ? `pivot ${j.name}` : links.find((l) => l.id === id)?.name;
  };
  const loose = m.loose.filter((id) => joints.some((j) => j.id === id));
  const free = (loose.length > 0 ? loose : m.loose).map(name).filter(Boolean);
  const gearName = (id: number) => gears.find((g) => g.id === id)?.name;
  const fine = !m.blocked && m.hits.length === 0 && m.apart.length === 0 && (free.length === 0 || drives.length === 0);
  return (
    <section className="report">
      <h2>Check</h2>
      {m.problem && <p className="warning">{m.problem}</p>}
      {m.blocked && (
        <div className="finding">
          <p>{m.blocked.at < 0.01 ? "It cannot move." : `It gets stuck after ${round(m.blocked.at, 1)} s.`} {m.blocked.message}</p>
          <button onClick={() => mech({ do: "seek", time: m.end })}>Show</button>
        </div>
      )}
      {m.apart.map(([a, b]) => (
        <p key={`${a} ${b}`} className="warning">{gearName(a)} and {gearName(b)} do not stay at the right distance. Connect their pivots with a bar.</p>
      ))}
      {!m.blocked && drives.length > 0 && free.length > 0 && (
        <p className="warning">Nothing holds {free.slice(0, 3).join(", ")}{free.length > 3 ? ` and ${free.length - 3} more` : ""}. It can move on its own.</p>
      )}
      {m.hits.slice(0, 5).map((h) => (
        <div key={partKey(h.a) + partKey(h.b)} className="finding">
          <p>{h.names[0][0].toUpperCase() + h.names[0].slice(1)} touches {h.names[1]}{h.times.length === 1 && h.times[0][1] - h.times[0][0] >= m.end * 0.999 ? " all the time." : ` after ${round(h.times[0][0], 1)} s.`}</p>
          <button onClick={() => (mech({ do: "seek", time: h.times[0][0] }), pick([h.a, h.b]))}>Show</button>
        </div>
      ))}
      {m.hits.length > 5 && <p className="warning">{m.hits.length - 5} more pairs touch.</p>}
      {m.hits.length > 0 && <button className="wide" title="Tries other planes for all parts" onClick={() => mech({ do: "arrange" })}>Find planes where nothing touches</button>}
      {drives.length === 0 ? <p className="hint">Pick a bar or gear on a fixed pivot and give it a motor to run this.</p> : fine && !m.working && <p className="status done">{m.repeats ? `Runs freely. One round takes ${round(m.end, 1)} s.` : "Runs freely, but does not repeat within the time that was checked."}</p>}
    </section>
  );
}

function Name({ part, name, onChange }: { part: string; name: string; onChange: (name: string) => void }) {
  return <TextField label={`Name of this ${part}`} value={name} onChange={(v) => v.trim() && onChange(v.trim().slice(0, 40))} />;
}

function JointFields({ m, joint, catalog }: { m: MechState; joint: Joint; catalog: Catalog }) {
  const { links, joints } = m.mechanism;
  const set = (change: Partial<Joint>, key = "") => mech({ do: "setJoint", joint: { ...joint, ...change } }, key ? gestureFor(key) : 0);
  const others = links.filter((l) => !l.joints.includes(joint.id) && l.joints.length > 1);
  const rail = joint.rail;
  const on = rail && "between" in rail ? links.find((l) => rail.between.every((j) => l.joints.includes(j))) : undefined;
  const value = joint.fixed ? "fixed" : !rail ? "free" : "ground" in rail ? "ground" : `on ${on?.id}`;
  const drive = m.mechanism.drives.find((d) => "slide" in d.on && d.on.slide === joint.id);
  const pace = m.pace[joints.indexOf(joint)] ?? 0;
  return (
    <section>
      <h2>Pivot</h2>
      <Name part="pivot" name={joint.name} onChange={(name) => set({ name })} />
      <div className="numbers">
        <NumberField label="X" value={joint.at[0]} onChange={(x) => set({ at: [x, joint.at[1]] })} />
        <NumberField label="Y" value={joint.at[1]} onChange={(y) => set({ at: [joint.at[0], y] })} />
      </div>
      <label className="choice">
        Can move
        <select
          value={value}
          onChange={(e) => {
            const v = e.target.value;
            const line = links.find((l) => v === `on ${l.id}`);
            set({ fixed: v === "fixed", rail: v === "ground" ? { ground: 0 } : line ? { between: [line.joints[0], line.joints[1]] } : null });
          }}
        >
          <option value="free">With its parts</option>
          <option value="fixed">Not at all, fixed to the base</option>
          <option value="ground">Along a slot in the base</option>
          {others.map((l) => <option key={l.id} value={`on ${l.id}`}>Along {l.name}</option>)}
        </select>
      </label>
      {rail && "ground" in rail && (
        <div className="numbers">
          <NumberField label="Slot direction" unit="°" value={rail.ground} onChange={(ground) => set({ rail: { ground } })} />
        </div>
      )}
      <Check label="Draw its path" on={joint.trace} onChange={(trace) => set({ trace })} />
      <OwnFields m={m} parts={[{ pin: joint.id }]} kind="joint" catalog={catalog} />
      {pace > 0.01 && <p className="hint">Moves at {round(pace, 1)} mm per second there.</p>}
      {rail && "ground" in rail && !drive && <button className="wide" onClick={() => mech({ do: "addDrive", on: { slide: joint.id } })}>Add a motor that pushes it</button>}
      <button className="wide" onClick={() => mech({ do: "remove", parts: [{ pin: joint.id }] })}>Remove pivot</button>
    </section>
  );
}

function PlaneChoice({ m, value, onChange }: { m: MechState; value: number; onChange: (plane: number) => void }) {
  return (
    <label className="choice">
      Plane
      <select value={value} onChange={(e) => onChange(Number(e.target.value))}>
        {[...m.mechanism.planes].reverse().map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
      </select>
    </label>
  );
}

/** The motor of a part, or a way to add one. */
function MotorButton({ m, link }: { m: MechState; link: Link }) {
  const { joints, drives } = m.mechanism;
  if (drives.some((d) => "turn" in d.on && d.on.turn === link.id)) return null;
  const fixed = link.joints.some((id) => joints.find((j) => j.id === id)?.fixed);
  return (
    <button className="wide" disabled={!fixed} title={fixed ? "" : "A motor needs a part on a fixed pivot"} onClick={() => mech({ do: "addDrive", on: { turn: link.id } })}>
      Add a motor that turns it
    </button>
  );
}

/** Parts on the same pivot can be made to turn together, as a gear and its crank. */
function FastenButtons({ m, link }: { m: MechState; link: Link }) {
  const { joints, links, gears } = m.mechanism;
  const shared = links.filter((l) => l !== link && l.joints.some((id) => link.joints.includes(id) && joints.find((j) => j.id === id)?.fixed));
  return shared.map((l) => (
    <button key={l.id} className="wide" title="They turn together from then on" onClick={() => mech({ do: "fasten", a: link.id, b: l.id })}>
      Fasten to {gears.find((g) => g.link === l.id)?.name ?? l.name}
    </button>
  ));
}

function LinkFields({ m, link, catalog }: { m: MechState; link: Link; catalog: Catalog }) {
  const { joints } = m.mechanism;
  const set = (change: Partial<Link>) => mech({ do: "setLink", link: { ...link, ...change } });
  const [a, b] = link.joints.map((id) => joints.find((j) => j.id === id));
  return (
    <section>
      <h2>Bar</h2>
      <Name part="bar" name={link.name} onChange={(name) => set({ name })} />
      {a && b && (
        <div className="numbers">
          <NumberField label={`Length ${a.name} to ${b.name}`} value={Math.hypot(a.at[0] - b.at[0], a.at[1] - b.at[1])} onChange={(length) => mech({ do: "setLength", link: link.id, length })} />
        </div>
      )}
      {m.bars.includes(link.id) && <PlaneChoice m={m} value={link.plane} onChange={(plane) => set({ plane })} />}
      <Check label="Hold it still" on={link.locked} onChange={(locked) => set({ locked })} />
      <BoreFields m={m} link={link} />
      <OwnFields m={m} parts={[{ link: link.id }]} kind="bar" catalog={catalog} />
      <MotorButton m={m} link={link} />
      <FastenButtons m={m} link={link} />
      <button className="wide" onClick={() => mech({ do: "remove", parts: [{ link: link.id }] })}>Remove bar</button>
      <p className="hint">Shift-click a second part on the same pivot to fasten the two together.</p>
    </section>
  );
}

function GearFields({ m, gear, catalog }: { m: MechState; gear: Gear; catalog: Catalog }) {
  const { links, gears, meshes, settings } = m.mechanism;
  const link = links.find((l) => l.id === gear.link)!;
  const set = (change: Partial<Gear>, gesture = 0) => mech({ do: "setGear", gear: { ...gear, ...change } }, gesture);
  const mates = meshes.filter((t) => t.includes(gear.id)).map((t) => gears.find((g) => g.id === (t[0] === gear.id ? t[1] : t[0]))!);
  return (
    <section>
      <h2>{gear.kind === "rack" ? "Rack" : "Gear"}</h2>
      <Name part="gear" name={gear.name} onChange={(name) => set({ name })} />
      <div className="stepper">
        <NumberField label="Teeth" unit="" value={gear.teeth} onChange={(v) => set({ teeth: Math.min(400, Math.max(4, Math.round(v))) })} />
        <button aria-label="One tooth less" disabled={gear.teeth <= 4} onClick={() => set({ teeth: gear.teeth - 1 }, gestureFor(`teeth ${gear.id}`))}>−</button>
        <button aria-label="One tooth more" disabled={gear.teeth >= 400} onClick={() => set({ teeth: gear.teeth + 1 }, gestureFor(`teeth ${gear.id}`))}>+</button>
      </div>
      <p className="hint">
        {gear.kind === "rack" ? `${round(gearRadius(gear, settings) * 2)} mm long.` : `${round(gearRadius(gear, settings) * 2)} mm across, from pitch line to pitch line.`}
        {mates.length > 0 && ` Meshes with ${mates.map((g) => g.name).join(", ")}.`}
      </p>
      {gear.kind !== "rack" && (
        <label className="choice">
          Teeth are
          <select value={gear.kind} onChange={(e) => set({ kind: e.target.value as Gear["kind"] })}>
            <option value="wheel">On the outside</option>
            <option value="ring">On the inside, a ring</option>
          </select>
        </label>
      )}
      <PlaneChoice m={m} value={gear.plane} onChange={(plane) => set({ plane })} />
      <Check label="Hold it still" on={link.locked} onChange={(locked) => mech({ do: "setLink", link: { ...link, locked } })} />
      {gear.kind === "wheel" && <BoreFields m={m} link={link} />}
      <OwnFields m={m} parts={[{ gear: gear.id }]} kind={gear.kind} catalog={catalog} />
      <MotorButton m={m} link={link} />
      <FastenButtons m={m} link={link} />
      {gear.kind === "wheel" && <button className="wide" onClick={() => mech({ do: "addRack", gear: gear.id, teeth: 16 })}>Add a rack to it</button>}
      <button className="wide" onClick={() => mech({ do: "remove", parts: [{ gear: gear.id }] })}>Remove gear</button>
      <p className="hint">Drag it close to another gear and the two mesh. Drag it away and they let go.</p>
    </section>
  );
}

function Several({ m, catalog }: { m: MechState; catalog: Catalog }) {
  const { links, gears, meshes } = m.mechanism;
  const [p, q] = m.picked;
  const two = m.picked.length === 2;
  const linkOf = (p: PartRef) => ("link" in p ? links.find((l) => l.id === p.link) : "gear" in p ? links.find((l) => l.id === gears.find((g) => g.id === p.gear)?.link) : undefined);
  const [a, b] = [linkOf(p), linkOf(q)];
  const shared = two && a && b && a !== b && a.joints.some((j) => b.joints.includes(j));
  const pair = two && "gear" in p && "gear" in q ? ([p.gear, q.gear] as const) : null;
  const meshed = pair && meshes.some((t) => t.includes(pair[0]) && t.includes(pair[1]));
  const movable = m.picked.filter((x) => !("pin" in x));
  return (
    <section>
      <h2>{m.picked.length} parts</h2>
      {shared && <button className="wide first" title="They turn together from then on" onClick={() => mech({ do: "fasten", a: a.id, b: b.id })}>Fasten into one part</button>}
      {pair && <button className="wide" onClick={() => mech({ do: "mesh", a: pair[0], b: pair[1], on: !meshed })}>{meshed ? "Let the gears go" : "Mesh the gears"}</button>}
      {movable.length > 0 && (
        <label className="choice">
          Put on plane
          <select value="" onChange={(e) => mech({ do: "assign", parts: movable, plane: Number(e.target.value) })}>
            <option value="" disabled>Choose…</option>
            {[...m.mechanism.planes].reverse().map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
          </select>
        </label>
      )}
      {(["pin", "link", "gear"] as const).map((k) => {
        const parts = m.picked.filter((x) => k in x);
        return parts.length === m.picked.length && <OwnFields key={k} m={m} parts={parts} kind={k === "pin" ? "joint" : k === "link" ? "bar" : "wheel"} catalog={catalog} />;
      })}
      <button className="wide" onClick={() => mech({ do: "remove", parts: m.picked })}>Remove all of them</button>
    </section>
  );
}

function Motors({ m }: { m: MechState }) {
  const { drives, links, joints } = m.mechanism;
  if (drives.length === 0) return null;
  const set = (d: Drive, change: Partial<Drive>) => mech({ do: "setDrive", drive: { ...d, ...change } }, gestureFor(`drive ${d.id}`));
  return (
    <section>
      <h2>Motors</h2>
      {drives.map((d) => {
        const slide = "slide" in d.on;
        const what = "slide" in d.on ? `pivot ${joints.find((j) => j.id === (d.on as { slide: number }).slide)?.name}` : links.find((l) => l.id === (d.on as { turn: number }).turn)?.name;
        const swings = d.swing !== 0;
        return (
          <div key={d.id} className="motor">
            <h3>{d.name}, {slide ? "pushes" : "turns"} {what}</h3>
            <div className="numbers">
              <NumberField label={swings ? "Speed" : "Speed"} unit="rpm" value={Math.abs(d.rpm)} onChange={(v) => set(d, { rpm: (d.rpm < 0 ? -1 : 1) * Math.abs(v) })} />
              {swings && <NumberField label={slide ? "Travel" : "Swing"} unit={slide ? "mm" : "°"} value={d.swing} onChange={(swing) => swing !== 0 && set(d, { swing })} />}
            </div>
            <div className="pair split">
              <button aria-pressed={d.rpm < 0} title="Turn the other way round" onClick={() => set(d, { rpm: -d.rpm })}>Reverse</button>
              {!slide && <button aria-pressed={swings} title="Turn back and forth" onClick={() => set(d, { swing: swings ? 0 : 60 })}>Swing</button>}
              <button onClick={() => mech({ do: "removeDrive", drive: d.id })}>Remove</button>
            </div>
          </div>
        );
      })}
    </section>
  );
}

/** Ratio, speed and direction of every gear. */
function Gears({ m }: { m: MechState }) {
  const { gears, links, drives } = m.mechanism;
  const rpm = (link: number) => m.rpm[links.findIndex((l) => l.id === link)] ?? 0;
  const motor = drives.find((d) => "turn" in d.on);
  return (
    <section>
      <h2>Gears</h2>
      <table className="gears">
        <thead><tr><th>Name</th><th>Teeth</th><th>rpm</th><th>{motor ? "Ratio" : ""}</th></tr></thead>
        <tbody>
          {gears.map((g) => {
            const v = rpm(g.link);
            const still = Math.abs(v) < 1e-6;
            const rack = g.kind === "rack";
            const pace = rack ? (m.pace[m.mechanism.joints.findIndex((j) => j.id === links.find((l) => l.id === g.link)?.joints[0])] ?? 0) : 0;
            return (
              <tr key={g.id} data-picked={m.picked.some((p) => "gear" in p && p.gear === g.id)} onClick={() => pick([{ gear: g.id }])}>
                <td>{g.name}</td>
                <td>{g.teeth}</td>
                <td>{rack ? `${round(pace, 1)} mm/s` : still ? "0" : <>{round(Math.abs(v))} <span aria-label={v > 0 ? "counterclockwise" : "clockwise"}>{v > 0 ? "↺" : "↻"}</span></>}</td>
                <td>{motor && !still && !rack ? `${round(Math.abs(motor.rpm / v))}×` : ""}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
      {motor && <p className="hint">The ratio says how many times slower than {motor.name} a gear turns.</p>}
    </section>
  );
}

function Planes({ m }: { m: MechState }) {
  const { planes, links, gears } = m.mechanism;
  const current = planes.find((p) => p.id === m.plane);
  const set = (p: Layer, change: Partial<Layer>) => mech({ do: "setPlane", plane: { ...p, ...change } });
  const on = (p: Layer) => [...links.filter((l) => m.bars.includes(l.id) && l.plane === p.id), ...gears.filter((g) => g.plane === p.id)].map((x) => x.name);
  return (
    <section>
      <h2>Planes, top to bottom</h2>
      <ul className="arts">
        {[...planes].reverse().map((p) => {
          const i = planes.indexOf(p);
          const names = on(p);
          return (
            <li key={p.id} className="row" data-selected={p.id === m.plane}>
              <button className="name" title={names.join(", ") || "Empty"} onClick={() => mech({ do: "pick", parts: [], plane: p.id === m.plane ? null : p.id, extend: false })}>
                {p.name} <small>{names.length === 0 ? "empty" : names.join(", ")}</small>
              </button>
              <button title="Move up" aria-label={`Move ${p.name} up`} disabled={i === planes.length - 1} onClick={() => mech({ do: "movePlane", plane: p.id, to: i + 1 })}>↑</button>
              <button title="Move down" aria-label={`Move ${p.name} down`} disabled={i === 0} onClick={() => mech({ do: "movePlane", plane: p.id, to: i - 1 })}>↓</button>
            </li>
          );
        })}
      </ul>
      {current && (
        <>
          <div className="text"><Name key={current.id} part="plane" name={current.name} onChange={(name) => set(current, { name })} /></div>
          <div className="numbers">
            <NumberField label="Thickness" value={current.thickness} onChange={(thickness) => set(current, { thickness })} />
            <NumberField label="Gap below" value={current.gap} onChange={(gap) => set(current, { gap })} />
          </div>
          <button className="wide" disabled={planes.length < 2} onClick={() => mech({ do: "removePlane", plane: current.id })}>Remove plane</button>
          <p className="hint">In the 3D view, pull the arrow to change the thickness, or drag the plane above or below another one.</p>
        </>
      )}
      <div className="pair split">
        <button onClick={() => mech({ do: "addPlane" })}>Add plane</button>
        <button title="Look for an order in which nothing touches" onClick={() => mech({ do: "arrange" })}>Arrange</button>
      </div>
      <Check label="Show planes in 3D" on={m.showPlanes} onChange={(on) => mech({ do: "showPlanes", on })} />
    </section>
  );
}
