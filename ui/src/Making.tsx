import { type ReactNode, useState } from "react";
import { type BoreShape, type Catalog, gestureFor, type Link, mech, type MechSettings, type MechState, type Own, type PartRef } from "./engine";
import { Check, NumberField, Swatches } from "./fields";

type Kind = "joint" | "bar" | "wheel" | "ring" | "rack";
type Field = {
  key: keyof Own;
  /** Its name among the settings for everything, where that differs. */
  all?: keyof MechSettings;
  label: string;
  on: Kind[];
  unit?: string;
  choices?: [string, string][];
  /** Only matters for some values of the other settings. */
  when?: (s: Own) => boolean;
  /** All gears that mesh have it in common. */
  shared?: boolean;
};
const GEARS: Kind[] = ["wheel", "ring", "rack"];

const FIELDS: Field[] = [
  { key: "joint", label: "Held together by", on: ["joint"], choices: [["pin", "Printed pin with a cap"], ["snap", "Snap-fit pin"], ["screw", "Screw"], ["inPlace", "Printed in place"]] },
  { key: "pin", label: "Pin diameter", on: ["joint"] },
  { key: "play", label: "Joint clearance", on: ["joint"] },
  { key: "tooth", label: "Teeth", on: GEARS, shared: true, choices: [["spur", "Straight"], ["helical", "Helical"], ["herringbone", "Herringbone"]] },
  { key: "module", label: "Tooth size (module)", on: GEARS, shared: true },
  { key: "backlash", label: "Backlash", on: GEARS },
  { key: "helix", label: "Tooth slant", unit: "°", on: GEARS, shared: true, when: (s) => s.tooth !== "spur" },
  { key: "pressure", label: "Pressure angle", unit: "°", on: GEARS, shared: true },
  { key: "wheel", label: "Wheel shape", on: ["wheel"], choices: [["solid", "Solid"], ["holes", "Round holes"], ["spokes", "Spokes"]] },
  { key: "barStyle", label: "Bar shape", on: ["bar"], choices: [["solid", "Solid"], ["narrow", "Narrow between pivots"], ["open", "Cut out in the middle"]] },
  { key: "width", all: "bar", label: "Bar width", on: ["bar"] },
  { key: "edge", label: "Edges", on: ["bar", "wheel", "ring"], choices: [["sharp", "Sharp"], ["chamfer", "Beveled"], ["round", "Rounded"]] },
  { key: "edgeSize", label: "Edge size", on: ["bar", "wheel", "ring"], when: (s) => s.edge !== "sharp" },
  { key: "texture", label: "Surface", on: ["bar", "wheel"], choices: [["smooth", "Smooth"], ["lines", "Diagonal lines"], ["grid", "Diamond grid"]] },
];

/** The settings under the names that parts use for them. */
const asOwn = (s: MechSettings): Own => ({ ...s, width: s.bar, color: s.color ?? undefined });

function One({ f, value, onChange, side }: { f: Field; value: unknown; onChange: (v: unknown) => void; side?: ReactNode }) {
  return (
    <div className="make" data-own={!!side}>
      {f.choices ? (
        <label className="choice">
          {f.label}
          <select value={String(value)} onChange={(e) => onChange(e.target.value)}>
            {f.choices.map(([v, name]) => <option key={v} value={v}>{name}</option>)}
          </select>
        </label>
      ) : (
        <NumberField label={f.label} unit={f.unit} value={Number(value)} onChange={onChange} />
      )}
      {side}
    </div>
  );
}

/** What all parts have in common, unless one says otherwise. */
export function Making({ m, catalog }: { m: MechState; catalog: Catalog }) {
  const { settings: s, joints, links, gears } = m.mechanism;
  const [scale, setScale] = useState(100);
  const set = (change: Partial<MechSettings>) => mech({ do: "settings", settings: { ...s, ...change } });
  const count = (key: keyof Own) => [...joints, ...links, ...gears].filter((p) => p.own[key] != null).length;
  const group = (title: string, on: Kind[]) => (
    <>
      <h3>{title}</h3>
      {FIELDS.filter((f) => on.includes(f.on[0]) && (f.when?.(asOwn(s)) ?? true)).map((f) => {
        const key = f.all ?? (f.key as keyof MechSettings);
        const n = count(f.key);
        return (
          <div key={f.key}>
            <One f={f} value={s[key]} onChange={(v) => set({ [key]: v })} />
            {n > 0 && <p className="differs">{n === 1 ? "1 part differs." : `${n} parts differ.`}</p>}
          </div>
        );
      })}
    </>
  );
  const different = [...joints.map((j) => [{ pin: j.id }, j.own]), ...links.map((l) => [{ link: l.id }, l.own]), ...gears.map((g) => [{ gear: g.id }, g.own])] as [PartRef, Own][];
  const changed = different.filter(([, own]) => Object.values(own).some((v) => v != null)).map(([p]) => p);
  return (
    <section>
      <h2>Settings for all parts</h2>
      {group("Joints", ["joint"])}
      {s.joint === "pin" && <div className="make"><NumberField label="Cap clearance" value={s.fit} onChange={(fit) => set({ fit })} /></div>}
      {gears.length > 0 && group("Gears", ["wheel"])}
      {group("Bars and finish", ["bar"])}
      <div className="make"><NumberField label="Base thickness" value={s.base} onChange={(base) => set({ base })} /></div>
      <div className="make"><NumberField label="Least distance" value={s.clearance} onChange={(clearance) => set({ clearance })} /></div>
      <Check label="One color for everything" on={s.color !== null} onChange={(on) => set({ color: on ? 0 : null })} />
      {s.color !== null && <Swatches label="Color of all parts" colors={catalog.colors} value={s.color} onChange={(color) => set({ color })} />}
      {changed.length > 0 && (
        <button className="wide" onClick={() => mech({ do: "own", parts: changed, field: null, value: null })}>
          Reset {changed.length === 1 ? "the part that differs" : `all ${changed.length} parts that differ`}
        </button>
      )}
      <div className="stepper">
        <NumberField label="Scale all by" unit="%" value={scale} onChange={setScale} />
        <button disabled={scale === 100 || scale <= 0} onClick={() => (mech({ do: "scale", by: scale / 100 }), setScale(100))}>Scale</button>
      </div>
      <p className="hint">Scaling keeps pins, bars and clearances as they are, so that they can still be printed. Parts closer together than the least distance count as touching.</p>
    </section>
  );
}

/** What one part, or several of a kind, do differently. */
export function OwnFields({ m, parts, kind, catalog }: { m: MechState; parts: PartRef[]; kind: Kind; catalog: Catalog }) {
  const { settings, joints, links, gears } = m.mechanism;
  const p = parts[0];
  const found = "pin" in p ? joints.find((j) => j.id === p.pin) : "link" in p ? links.find((l) => l.id === p.link) : gears.find((g) => g.id === p.gear);
  if (!found) return null;
  const own = found.own;
  const all = asOwn(settings);
  const now = { ...all, ...Object.fromEntries(Object.entries(own).filter(([, v]) => v != null)) } as Own;
  const set = (field: keyof Own | null, value: unknown) => mech({ do: "own", parts, field, value }, field ? gestureFor(`own ${field}`) : 0);
  const back = (key: keyof Own) => own[key] != null && (
    <button className="reset" title="Use the setting for all parts again" onClick={() => set(key, null)}>Reset</button>
  );
  const plane = "plane" in found ? m.mechanism.planes.find((l) => l.id === found.plane) : undefined;
  const usual = "color" in found ? found.color : 7;
  const differs = Object.values(own).some((v) => v != null);
  return (
    <details className="own" open={differs}>
      <summary>How {parts.length > 1 ? "they are" : "it is"} made{differs && <span className="mark"> · differs</span>}</summary>
      {FIELDS.filter((f) => f.on.includes(kind) && (f.when?.(now) ?? true)).map((f) => (
        <One key={f.key} f={f.shared ? { ...f, label: `${f.label}, with meshed gears` } : f} value={now[f.key]} onChange={(v) => set(f.key, v)} side={back(f.key)} />
      ))}
      {plane && <One f={{ key: "thickness", label: "Thickness", on: [] }} value={own.thickness ?? plane.thickness} onChange={(v) => set("thickness", v)} side={back("thickness")} />}
      <div className="make" data-own={own.color != null}>
        <p className="label">Color</p>
        {back("color")}
      </div>
      <Swatches label="Color" colors={catalog.colors} value={own.color ?? settings.color ?? usual} onChange={(color) => set("color", color)} />
      {differs && <button className="wide" onClick={() => set(null, null)}>Reset everything</button>}
    </details>
  );
}

export const SHAPES: [BoreShape, string][] = [["round", "Round"], ["d", "D-shaped, as on small motors"], ["hex", "Hexagon"], ["key", "Round with a key"]];

/** A hole for a shaft from elsewhere, instead of a printed pin. */
export function BoreFields({ m, link }: { m: MechState; link: Link }) {
  const { bore } = link;
  const joint = m.mechanism.joints.find((j) => j.id === link.joints[0]);
  // A shaft from a motor only makes sense where the pivot stays in place.
  if (!joint?.fixed && !bore) return null;
  const set = (change: Link["bore"]) => mech({ do: "bore", link: link.id, bore: change }, change ? gestureFor(`bore ${link.id}`) : 0);
  return (
    <>
      <label className="choice">
        Shaft at pivot {joint?.name}
        <select value={bore?.shape ?? ""} onChange={(e) => set(e.target.value ? { shape: e.target.value as BoreShape, size: bore?.size ?? 5 } : null)}>
          <option value="">The pin of the joint</option>
          {SHAPES.map(([v, name]) => <option key={v} value={v}>{name}</option>)}
        </select>
      </label>
      {bore && <div className="make"><NumberField label={bore.shape === "hex" ? "Between flats" : "Shaft diameter"} value={bore.size} onChange={(size) => set({ ...bore, size })} /></div>}
      {bore && <p className="hint">This part grips the shaft. Everything else on it turns freely.</p>}
    </>
  );
}

/** Everything there is to print and to buy. */
export function Parts({ m }: { m: MechState }) {
  if (m.mechanism.links.length === 0) return null;
  const same = (a: PartRef, b: PartRef) => JSON.stringify(a) === JSON.stringify(b);
  const total = m.rows.reduce((n, r) => n + r.pieces.length, 0);
  const support = m.rows.some((r) => r.support);
  const named = (names: string[]) => (names.length > 4 ? `${names.slice(0, 3).join(", ")} and ${names.length - 3} more` : names.join(", "));
  return (
    <section className="report">
      <h2>Parts to print{total > 0 && ` (${total})`}</h2>
      {m.failed && <p className="warning">{m.failed}</p>}
      <table className="gears parts" data-old={m.building}>
        <thead><tr><th>Name</th><th>Pcs</th><th>Size in mm</th></tr></thead>
        <tbody>
          {m.rows.map((r) => (
            <tr key={r.names[0]} title={r.names.join(", ")} data-picked={r.members.some((a) => m.picked.some((b) => same(a, b)))} onClick={() => mech({ do: "pick", parts: r.members, plane: null, extend: false })}>
              <td>{named(r.names)}{r.support && " *"}</td>
              <td>{r.pieces.length}</td>
              <td>{r.size.join("×")}</td>
            </tr>
          ))}
          {m.screws.map((s) => (
            <tr key={`${s.size} ${s.length}`} className="bought">
              <td>Countersunk screw, {s.size} mm</td>
              <td>{s.count}</td>
              <td>{s.length} long</td>
            </tr>
          ))}
        </tbody>
      </table>
      {support && <p className="hint">* Needs support from the slicer.</p>}
      {m.notes.map((n) => (
        <div key={n.text} className="finding">
          <p>{n.text}</p>
          {n.part && <button onClick={() => mech({ do: "pick", parts: [n.part!], plane: null, extend: false })}>Show</button>}
        </div>
      ))}
      <Check label="Lay out flat for printing" on={m.mechanism.flat} onChange={(on) => mech({ do: "flat", on })} />
      <p className="hint">{m.mechanism.flat ? "After Done, the parts lie next to each other, ready to export." : "After Done, the parts are put together. Lay them out flat before you export them for printing."}</p>
    </section>
  );
}
