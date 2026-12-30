import { asRight } from "./system";
import { type PointerEvent, useEffect, useLayoutEffect, useRef, useState } from "react";
import { caseForBoard } from "./Case";
import { casing, type Catalog, type Color, gestureFor, type KeyCap, type KeyChange, type KeyOutline, type KeyRow, type KeyState, keys as edit, newGesture, type ObjectEdit, type Point, send, type State } from "./engine";
import { Check, Icon, NumberField, Swatches, TextField } from "./fields";
import { askDrawing, askLayout } from "./files";
import { ObjectPanel } from "./Object";
import { kept } from "./settings";

const UNITS = [1, 1.25, 1.5, 1.75, 2, 2.25, 2.75, 3, 6, 6.25, 6.5, 7];
const ROWS: [KeyRow, string][] = [
  ["function", "Function row"],
  ["number", "Number row"],
  ["top", "Top row (Q)"],
  ["home", "Home row (A)"],
  ["bottom", "Bottom row (Z)"],
  ["space", "Space row"],
];
const DISHES: [string, string][] = [["", "As in the set"], ["cylinder", "From side to side"], ["sphere", "Round"], ["flat", "Flat"], ["arched", "Outward, for a spacebar"]];
type Plan = { size: string; iso: boolean; language: string; stepped: boolean };
const plan = kept<Plan>("ekcad.keyboard", { size: "full", iso: true, language: "uk", stepped: false }, (v) => typeof v === "object" && typeof v.size === "string" && typeof v.language === "string");

const all = <T,>(list: KeyCap[], get: (k: KeyCap) => T): T | undefined => (list.every((k) => get(k) === get(list[0])) ? get(list[0]) : undefined);

// ---- The left side ----

export function KeyTools({ state, k, catalog }: { state: State; k: KeyState; catalog: Catalog }) {
  const p = plan.use();
  const [size, setSize] = useState(1);
  const [sizes, languages] = catalog.keyboards;
  const sets = state.steps.filter((s) => s.kind === "keys" && s.active && !s.suppressed && s.id !== k.step);
  const cases = state.steps.filter((s) => s.kind === "case" && s.active && !s.suppressed);
  const add = (size: Point, outline: KeyOutline = "plain") => edit({ do: "add", size, outline });
  const choice = (label: string, value: string, options: [string, string][], onChange: (v: string) => void) => (
    <label className="choice">
      {label}
      <select value={value} onChange={(e) => onChange(e.target.value)}>
        {options.map(([v, name]) => <option key={v} value={v}>{name}</option>)}
      </select>
    </label>
  );
  return (
    <aside className="library" aria-label="Keys">
      {k.step === null && sets.length > 0 && (
        <section>
          <h2>Open a set</h2>
          <div className="stack">{sets.map((s) => <button key={s.id} onClick={() => edit({ do: "open", step: s.id })}>{s.name}</button>)}</div>
        </section>
      )}
      <section>
        <h2>Whole keyboard</h2>
        {choice("Size", p.size, sizes, (size) => plan.set({ ...p, size }))}
        {choice("Enter", p.iso ? "iso" : "ansi", [["iso", "ISO, tall Enter"], ["ansi", "ANSI, flat Enter"]], (v) => plan.set({ ...p, iso: v === "iso" }))}
        {choice("Language", p.language, languages, (language) => plan.set({ ...p, language }))}
        <Check label="Stepped Caps Lock" on={p.stepped} onChange={(stepped) => plan.set({ ...p, stepped })} />
        <button className="wide" onClick={() => edit({ do: "ready", plan: p })}>{k.keys.length > 0 ? "Replace all keys" : "Make this set"}</button>
        <button className="wide" title="A KiCad board, or a layout from Keyboard Layout Editor" onClick={async () => { const path = await askLayout(); if (path) edit({ do: "import", path }); }}>
          Read a board or layout file
        </button>
        <p className="hint">The key sizes, rows and legends come with it. Each key can be changed afterwards.</p>
      </section>
      <section>
        <h2>Add a key</h2>
        <div className="chips first" role="group" aria-label="Width in units">
          {UNITS.map((u) => <button key={u} aria-pressed={size === u} onClick={() => (setSize(u), add([u, 1]))}>{u}U</button>)}
        </div>
        <div className="stack keyed">
          <button onClick={() => add([1, 2])}>Tall, 1 × 2U</button>
          <button onClick={() => add([1.25, 2], "isoEnter")}>ISO Enter</button>
          <button onClick={() => add([1.75, 1], "stepped")}>Stepped Caps Lock</button>
        </div>
        <p className="hint">1U is an ordinary key. It goes to the next free place to the right of the key you have picked, and takes its row.</p>
      </section>
      <section>
        <h2>Case</h2>
        <div className="stack">
          {cases.map((s) => <button key={s.id} onClick={() => casing({ do: "open", step: s.id })}>{s.name}</button>)}
          <button title="A KiCad board, or Gerber and drill files, also as a zip" onClick={() => void caseForBoard(true)}>Case for a board</button>
          {k.step !== null && <button title="For keys that are wired by hand, or whose board comes later" onClick={() => casing({ do: "around", step: k.step! })}>Case around these keys</button>}
        </div>
      </section>
      <section>
        <h2>Around it</h2>
        <div className="toolgrid">
          {catalog.objects.filter((o) => o[3] === "keyboard").map(([object, name, about]) => (
            <button key={object} className="tool" title={about} onClick={() => send({ type: "add", what: { object }, at: null, color: 0 })}>
              <Icon name={`object-${object}`} />
              <span>{name}</span>
            </button>
          ))}
        </div>
        <p className="hint">Print a fit strip first. It shows how much room your switches need in the stem. For stabilizers, print their fit test first.</p>
      </section>
    </aside>
  );
}

// ---- The right side ----

export function keyPicked(k: KeyState, catalog: Catalog) {
  const list = k.keys.filter((c) => k.picked.includes(c.id));
  if (list.length === 0) return null;
  const one = list.length === 1 ? list[0] : null;
  return { title: one ? `Key ${one.main || one.artName || ""}`.trim() : `${list.length} keys`, panel: <KeyPanel key={k.picked.join(" ")} k={k} list={list} catalog={catalog} /> };
}

function KeyPanel({ k, list, catalog }: { k: KeyState; list: KeyCap[]; catalog: Catalog }) {
  const ids = list.map((c) => c.id);
  const set = (change: KeyChange, gesture = 0) => edit({ do: "set", keys: ids, change }, gesture);
  const one = list.length === 1 ? list[0] : null;
  const first = list[0];
  const outline = all(list, (c) => c.outline);
  const width = all(list, (c) => c.size[0]);
  const height = all(list, (c) => c.size[1]);
  const resize = (w: number, h: number) => set({ outline: "plain", size: [w, h] });
  const flat = ["dsa", "xda", "own"].includes(String(styleOf(k, "profile")));
  const text = (key: "main" | "shift" | "alt" | "front", label: string) => (
    <div className="text">
      <span className="label">{label}</span>
      <TextField label={label} value={one![key]} onChange={(v) => set({ [key]: v })} />
    </div>
  );
  return (
    <>
      <section>
        <h2>Size and row</h2>
        <div className="chips first" role="group" aria-label="Width in units">
          {UNITS.map((u) => <button key={u} aria-pressed={outline === "plain" && height === 1 && width === u} onClick={() => resize(u, 1)}>{u}U</button>)}
          <button aria-pressed={outline === "plain" && width === 1 && height === 2} onClick={() => resize(1, 2)}>Tall 2U</button>
        </div>
        {outline === "plain" && (
          <div className="numbers">
            <NumberField label="Width" unit="U" value={first.size[0]} onChange={(w) => resize(w, first.size[1])} />
            <NumberField label="Depth" unit="U" value={first.size[1]} onChange={(h) => resize(first.size[0], h)} />
          </div>
        )}
        <Pick label="Outline" value={outline} options={[["plain", "Plain"], ["isoEnter", "ISO Enter"], ["stepped", "Stepped Caps Lock"]]} onChange={(v) => set({ outline: v as KeyOutline })} />
        <Pick label="Row" value={all(list, (c) => c.row)} options={ROWS} onChange={(v) => set({ row: v as KeyRow })} />
        <p className="hint">{flat ? "This profile is the same in every row." : "The row sets the height and the tilt."}</p>
      </section>
      {one && (
        <section>
          <h2>Legends</h2>
          {one.artName !== null && !one.artFront ? null : text("main", "On top")}
          {(one.artName === null || one.artFront) && (
            <>
              {text("shift", "With Shift, above it")}
              {text("alt", "With AltGr, at the right")}
            </>
          )}
          {!(one.artName !== null && one.artFront) && text("front", "On the front")}
        </section>
      )}
      <section>
        <h2>Drawing</h2>
        <button className="wide first" title="An SVG or DXF in place of the letters" onClick={async () => { const path = await askDrawing(); if (path) edit({ do: "art", keys: ids, path }); }}>
          {one?.artName ? `${one.artName}: choose another` : "Choose a drawing"}
        </button>
        {list.some((c) => c.artName !== null) && (
          <>
            <Check label="On the front" on={list.every((c) => c.artFront)} onChange={(artFront) => set({ artFront })} />
            <button className="wide" onClick={() => set({ art: null })}>Remove the drawing</button>
          </>
        )}
      </section>
      <section>
        <h2>Surface</h2>
        <Pick label="Homing mark" value={all(list, (c) => c.homing)} options={[["none", "None"], ["bar", "Bar"], ["dot", "Dot"]]} onChange={(v) => set({ homing: v as KeyCap["homing"] })} />
        <Pick label="Dish" value={all(list, (c) => c.dish ?? "")} options={DISHES} onChange={(v) => set({ dish: (v || null) as KeyCap["dish"] })} />
      </section>
      <section>
        <h2>Colors</h2>
        <Check label="Colors of the other keys" on={list.every((c) => c.second)} onChange={(second) => set({ second, color: null, ink: null })} />
        {(["color", "ink"] as const).map((field) => {
          const name = field === "color" ? "Cap" : "Legend";
          const own = list.some((c) => c[field] !== null);
          return (
            <div className="text" key={field}>
              <span className="label">{name}</span>
              <Swatches label={name} colors={catalog.colors} value={all(list, (c) => colorOf(k, c, field)) ?? null} onChange={(v) => set({ [field]: v })} />
              {own && <button className="wide" onClick={() => set({ [field]: null })}>As in the set</button>}
            </div>
          );
        })}
      </section>
      {one && (
        <section>
          <h2>Place</h2>
          <div className="numbers">
            <NumberField label="X" unit="U" value={one.at[0]} onChange={(x) => set({ at: [x, one.at[1]] })} />
            <NumberField label="Y" unit="U" value={one.at[1]} onChange={(y) => set({ at: [one.at[0], y] })} />
            <NumberField label="Turn" unit="°" value={one.turn} onChange={(turn) => set({ turn })} />
          </div>
        </section>
      )}
      <section>
        <div className="numbers first">
          <button onClick={() => edit({ do: "duplicate", keys: ids })}>Duplicate</button>
          <button onClick={() => edit({ do: "remove", keys: ids })}>Delete</button>
        </div>
      </section>
    </>
  );
}

function Pick({ label, value, options, onChange }: { label: string; value: string | undefined; options: [string, string][]; onChange: (v: string) => void }) {
  return (
    <label className="choice">
      {label}
      <select value={value ?? "mixed"} onChange={(e) => onChange(e.target.value)}>
        {value === undefined && <option value="mixed" disabled>Different</option>}
        {options.map(([v, name]) => <option key={v} value={v}>{name}</option>)}
      </select>
    </label>
  );
}

export function SetPanel({ k, catalog }: { k: KeyState; catalog: Catalog }) {
  const problem = k.overlap.length > 0 ? `${k.overlap.length} keys lie on each other. They have a red edge in the flat view.` : null;
  return (
    <>
      <section>
        <p className="hint first">{k.keys.length === 1 ? "1 key" : `${k.keys.length} keys`}</p>
        {problem && <p className="warning">{problem}</p>}
      </section>
      <ObjectPanel object={k.style} catalog={catalog} onEdit={(action: ObjectEdit, gesture) => edit({ do: "style", action }, gesture)} />
    </>
  );
}

const styleOf = (k: KeyState, key: string) => k.style.settings.find((s) => s.key === key)?.value;
function colorOf(k: KeyState, c: KeyCap, field: "color" | "ink") {
  const v = c[field] ?? styleOf(k, c.second ? `${field}2` : field);
  return typeof v === "number" ? v : 0;
}

// ---- The flat view ----

/** One unit in the drawing. Letters under a few pixels would not be drawn well. */
const U = 100;
type View = { x: number; y: number; zoom: number };
type Drag =
  | { kind: "pan"; from: Point; view: View; key: number | null; right: boolean; moved: boolean }
  | { kind: "box"; from: Point; to: Point; extend: boolean }
  | { kind: "keys"; key: number; keys: number[]; from: Point; done: Point; gesture: number; single: boolean };

const near = (v: number) => Math.round(v * 4) / 4;

function shape(c: KeyCap, inset: number) {
  const [w, h] = c.size;
  const i = inset / U;
  const p: Point[] =
    c.outline === "isoEnter"
      ? [[-0.875 + i, -1 + i], [0.625 - i, -1 + i], [0.625 - i, 1 - i], [-0.625 + i, 1 - i], [-0.625 + i, -i], [-0.875 + i, -i]]
      : [[-w / 2 + i, -h / 2 + i], [w / 2 - i, -h / 2 + i], [w / 2 - i, h / 2 - i], [-w / 2 + i, h / 2 - i]];
  return p.map(([x, y]) => `${x * U},${y * U}`).join(" ");
}

/** The set seen from above. Clicking picks keys, dragging moves them. */
export function KeysView({ k, colors, onMenu }: { k: KeyState; colors: Color[]; onMenu: (x: number, y: number) => void }) {
  const svg = useRef<SVGSVGElement>(null);
  const [size, setSize] = useState<Point>([400, 400]);
  const [view, setView] = useState<View>({ x: 0, y: 0, zoom: 2 });
  const [drag, setDrag] = useState<Drag | null>(null);
  const follow = useRef(true);

  useLayoutEffect(() => {
    const observer = new ResizeObserver(([e]) => setSize([Math.max(1, e.contentRect.width), Math.max(1, e.contentRect.height)]));
    observer.observe(svg.current!);
    return () => observer.disconnect();
  }, []);
  // How far the keys reach, with y toward the front as on the screen.
  const ends = k.keys.map((c) => { const r = c.turn === 0 ? [c.size[0] / 2 + (c.outline === "isoEnter" ? 0.25 : 0), c.size[1] / 2] : [Math.hypot(...c.size) / 2, Math.hypot(...c.size) / 2]; return [c.at[0] - r[0], -c.at[1] - r[1], c.at[0] + r[0], -c.at[1] + r[1]]; });
  const [x0, y0, x1, y1] = ends.length > 0 ? [0, 1, 2, 3].map((i) => (i < 2 ? Math.min : Math.max)(...ends.map((e) => e[i])) * U) : [-3 * U, -2 * U, 3 * U, 2 * U];
  const fit = () => setView({ x: (x0 + x1) / 2, y: (y0 + y1) / 2, zoom: Math.max((x1 - x0) / (size[0] - 40), (y1 - y0) / (size[1] - 110), 0.8) });
  useEffect(() => void (follow.current = true), [k.step]);
  useEffect(() => {
    if (follow.current && !drag) fit();
  }, [x0, y0, x1, y1, size[0], size[1], !drag]);

  const at = (e: { clientX: number; clientY: number }): Point => {
    const r = svg.current!.getBoundingClientRect();
    return [view.x + (e.clientX - r.left - r.width / 2) * view.zoom, view.y + (e.clientY - r.top - r.height / 2) * view.zoom];
  };
  useEffect(() => {
    const el = svg.current!;
    const wheel = (e: WheelEvent) => {
      e.preventDefault();
      follow.current = false;
      const [x, y] = at(e);
      const by = Math.exp(e.deltaY * (e.ctrlKey ? 0.01 : 0.002));
      setView((v) => {
        const zoom = Math.min(20, Math.max(0.15, v.zoom * by));
        const f = zoom / v.zoom;
        return { zoom, x: x + (v.x - x) * f, y: y + (v.y - y) * f };
      });
    };
    el.addEventListener("wheel", wheel, { passive: false });
    return () => el.removeEventListener("wheel", wheel);
  });
  const picked = new Set(k.picked);
  const pick = (keys: number[], extend = false) => edit({ do: "pick", keys, extend });

  function press(e: PointerEvent, key: number | null) {
    e.stopPropagation();
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    svg.current!.setPointerCapture(e.pointerId);
    const from = at(e);
    if (e.button !== 0 || asRight(e)) return setDrag({ kind: "pan", from: [e.clientX, e.clientY], view, key, right: e.button !== 1, moved: false });
    if (key !== null) {
      if (e.shiftKey) return pick([key], true);
      const had = picked.has(key);
      if (!had) pick([key]);
      return setDrag({ kind: "keys", key, keys: had ? k.picked : [key], from, done: [0, 0], gesture: newGesture(), single: had && k.picked.length > 1 });
    }
    if (!e.shiftKey) pick([]);
    setDrag({ kind: "box", from, to: from, extend: e.shiftKey });
  }

  function move(e: PointerEvent) {
    if (!drag) return;
    if (drag.kind === "pan") {
      const { from, view: v } = drag;
      if (!drag.moved && Math.hypot(e.clientX - from[0], e.clientY - from[1]) < 4) return;
      if (!drag.moved) setDrag({ ...drag, moved: true });
      follow.current = false;
      return setView({ zoom: v.zoom, x: v.x - (e.clientX - from[0]) * v.zoom, y: v.y - (e.clientY - from[1]) * v.zoom });
    }
    const p = at(e);
    if (drag.kind === "box") return setDrag({ ...drag, to: p });
    const now: Point = [near((p[0] - drag.from[0]) / U), near((drag.from[1] - p[1]) / U)];
    const by: Point = [now[0] - drag.done[0], now[1] - drag.done[1]];
    if (by[0] === 0 && by[1] === 0) return;
    edit({ do: "move", keys: drag.keys, by }, drag.gesture);
    setDrag({ ...drag, done: now, single: false });
  }

  function release(e: PointerEvent) {
    if (drag?.kind === "pan" && drag.right && !drag.moved && e.type === "pointerup") {
      if (drag.key === null || !picked.has(drag.key)) pick(drag.key === null ? [] : [drag.key]);
      onMenu(e.clientX, e.clientY);
    }
    // A click on one of several keys picks only that one.
    if (drag?.kind === "keys" && drag.single) pick([drag.key]);
    if (drag?.kind === "box") {
      const [bx0, bx1] = [drag.from[0], drag.to[0]].sort((a, b) => a - b).map((v) => v / U);
      const [by0, by1] = [drag.from[1], drag.to[1]].sort((a, b) => a - b).map((v) => v / U);
      if ((bx1 - bx0) * U > 3 * view.zoom || (by1 - by0) * U > 3 * view.zoom) {
        const inside = k.keys.filter((c) => c.at[0] >= bx0 && c.at[0] <= bx1 && -c.at[1] >= by0 && -c.at[1] <= by1).map((c) => c.id);
        const add = drag.extend ? inside.filter((id) => !picked.has(id)) : inside;
        if (add.length > 0) pick(add, drag.extend);
      }
    }
    setDrag(null);
  }

  const [w, h] = [size[0] * view.zoom, size[1] * view.zoom];
  const overlap = new Set(k.overlap);
  const marked = styleOf(k, "mark") !== "none";
  return (
    <>
      <div className="flat keys">
        <svg
          ref={svg}
          role="application"
          aria-label="Keys from above"
          viewBox={`${view.x - w / 2} ${view.y - h / 2} ${w} ${h}`}
          onPointerDown={(e) => press(e, null)}
          onPointerMove={move}
          onPointerUp={release}
          onPointerCancel={release}
          onContextMenu={(e) => e.preventDefault()}
        >
          {k.keys.map((c) => (
            <g key={c.id} transform={`translate(${c.at[0] * U} ${-c.at[1] * U}) rotate(${-c.turn})`} data-picked={picked.has(c.id)} data-overlap={overlap.has(c.id)} onPointerDown={(e) => press(e, c.id)}>
              <title>{`${c.main || c.artName || "Blank"}, ${ROWS.find((r) => r[0] === c.row)![1].toLowerCase()}, ${c.size[0]}U${c.size[1] !== 1 ? ` × ${c.size[1]}U` : ""}`}</title>
              <polygon className="cap" points={shape(c, 3)} fill={colors[colorOf(k, c, "color")]?.[1]} />
              <polygon className="top" points={shape(c, 14)} />
              {marked && <Legend c={c} color={colors[colorOf(k, c, "ink")]?.[1] ?? "#000"} />}
              {c.homing !== "none" && <rect className="homing" x={c.homing === "bar" ? -14 : -4} y={26} width={c.homing === "bar" ? 28 : 8} height={5} />}
            </g>
          ))}
          {drag?.kind === "box" && <rect className="marquee" x={Math.min(drag.from[0], drag.to[0])} y={Math.min(drag.from[1], drag.to[1])} width={Math.abs(drag.to[0] - drag.from[0])} height={Math.abs(drag.to[1] - drag.from[1])} />}
        </svg>
        <div className="bar">
          <button onClick={() => ((follow.current = true), fit())}>Fit flat view</button>
        </div>
      </div>
      {k.keys.length === 0 && <p className="start">Make a whole keyboard, read a layout file, or add keys one by one on the left.</p>}
    </>
  );
}

function Legend({ c, color }: { c: KeyCap; color: string }) {
  const wide = c.size[0] * U - 32;
  const line = (text: string, x: number, y: number, high: number, anchor: "start" | "middle" | "end" = "middle") => {
    if (!text) return null;
    // Long words get smaller until they fit.
    const size = Math.min(high, wide / Math.max(1, [...text].length * 0.6));
    return <text x={x} y={y + size * 0.36} fontSize={size} textAnchor={anchor} fill={color}>{text}</text>;
  };
  if (c.artName !== null && !c.artFront) return line("◆", 0, 0, 40);
  const left = -c.size[0] * U / 2 + 20;
  const several = c.main && (c.shift || c.alt);
  return (
    <>
      {several ? (
        <>
          {line(c.shift, left, -16, 28, "start")}
          {line(c.main, left, c.shift ? 16 : -8, 28, "start")}
          {line(c.alt, -left, 16, 24, "end")}
        </>
      ) : line(c.main || c.shift, 0, 0, (c.main || c.shift).length > 1 ? 26 : 38)}
      {line(c.front, 0, (c.size[1] * U) / 2 - 9, 13)}
    </>
  );
}

export const nudge = (k: KeyState, by: Point) => edit({ do: "move", keys: k.picked, by }, gestureFor(`keys ${k.picked.join(" ")}`));
