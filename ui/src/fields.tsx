import { type ReactNode, useEffect, useRef, useState } from "react";
import type { Color } from "./engine";
import { show as digits, unit } from "./settings";

export const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

/** Lengths are kept in millimetres, and shown in what was chosen. */
function useShown(own: string) {
  const inches = unit.use() === "in" && own === "mm";
  return { k: inches ? 25.4 : 1, name: inches ? "in" : own, places: inches ? 4 : 3 };
}
const MM: Record<string, number> = { mm: 1, cm: 10, m: 1000, in: 25.4, '"': 25.4 };

/** A number that is applied on Return, or on leaving the field. */
export function NumberField(p: { label: string; unit?: string; places?: number; value: number; onChange: (v: number) => void }) {
  const own = p.unit ?? "mm";
  const { k, name, places } = useShown(own);
  const show = (v: number) => digits(v / k, p.places ?? places);
  const [typed, setTyped] = useState(show(p.value));
  const dirty = useRef(false);
  const reset = useRef(false);
  useEffect(() => {
    if (!dirty.current) setTyped(show(p.value));
  }, [p.value, k]);
  function read() {
    // A length may come with a unit of its own, such as 1.5in.
    const parts = own === "mm" ? typed.trim().match(/^(.*?)\s*(mm|cm|m|in|")$/) : null;
    const text = (parts ? parts[1] : typed).trim();
    return text === "" || reset.current ? NaN : Number(text) * (parts ? MM[parts[2]] : k);
  }
  function apply() {
    const value = read();
    reset.current = false;
    if (dirty.current && Number.isFinite(value) && show(value) !== show(p.value)) {
      p.onChange(value);
      // A setting of a file has limits. What is made of it comes back as the value.
      if (p.places !== undefined) setTyped(show(p.value));
    } else setTyped(show(p.value));
    dirty.current = false;
  }
  return (
    <label className="number">
      <span>{p.label}</span>
      <input
        type="text"
        inputMode="decimal"
        value={typed}
        onMouseDown={(e) => {
          // The first click selects the whole number. Otherwise WebKit would undo
          // the selection on release, and typing would add to the old value.
          if (document.activeElement === e.currentTarget) return;
          e.preventDefault();
          e.currentTarget.focus();
        }}
        onFocus={(e) => e.target.select()}
        onChange={(e) => {
          dirty.current = true;
          setTyped(e.target.value);
        }}
        onBlur={apply}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            apply();
            e.currentTarget.select();
          } else if (e.key === "Escape") {
            reset.current = true;
            e.currentTarget.blur();
          }
        }}
      />
      <span className="unit">{name}</span>
    </label>
  );
}

export function TextField(p: { label: string; value: string; maxLength?: number; multiline?: boolean; placeholder?: string; onChange: (v: string) => void }) {
  const [typed, setTyped] = useState(p.value);
  useEffect(() => setTyped(p.value), [p.value]);
  const apply = () => {
    if (typed === p.value) return;
    p.onChange(typed);
    if (p.maxLength !== undefined) setTyped(p.value);
  };
  const shared = { "aria-label": p.label, placeholder: p.placeholder, maxLength: p.maxLength, value: typed, onBlur: apply };
  return p.multiline ? (
    <textarea {...shared} rows={2} onChange={(e) => setTyped(e.target.value)} />
  ) : (
    <input
      {...shared}
      type="text"
      onChange={(e) => setTyped(e.target.value)}
      onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
    />
  );
}

export function Slider(p: { label: string; unit: string; min: number; max: number; step: number; value: number; onChange: (v: number) => void }) {
  const { k, name } = useShown(p.unit);
  return (
    <label className="slider">
      <span>{p.label}</span>
      <output>
        {digits(p.value / k, k === 1 ? 1 : 3)} {name}
      </output>
      <input type="range" min={p.min} max={p.max} step={p.step} value={p.value} onChange={(e) => p.onChange(Number(e.target.value))} />
    </label>
  );
}

export function Swatches(p: { label: string; colors: Color[]; value: number | null; onChange: (i: number) => void }) {
  return (
    <div className="swatches" role="group" aria-label={p.label}>
      {p.colors.map(([name, css, loaded], i) => (loaded === false && i !== p.value) || (
        <button key={i} aria-label={name} title={name} aria-pressed={p.value === i} style={{ background: css }} onClick={() => p.onChange(i)} />
      ))}
    </div>
  );
}

export function Check(p: { label: string; on: boolean; onChange: (on: boolean) => void }) {
  return (
    <label className="check">
      <input type="checkbox" checked={p.on} onChange={(e) => p.onChange(e.target.checked)} />
      {p.label}
    </label>
  );
}

/** A question that must be answered before going on. */
export function Dialog(p: { title: string; wide?: boolean; children: ReactNode; onClose: () => void }) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    ref.current!.showModal();
    // The browser would focus the first button, which can be the one that discards work.
    const first = (what: string) => ref.current!.querySelector<HTMLElement>(what);
    (first("form input") ?? first(".primary"))?.focus();
  }, []);
  return (
    <dialog ref={ref} className={p.wide ? "wide" : undefined} aria-label={p.title} onCancel={(e) => (e.preventDefault(), p.onClose())} onClose={(e) => e.currentTarget.isConnected && e.currentTarget.showModal()}>
      <h2>{p.title}</h2>
      {p.children}
    </dialog>
  );
}

const ICONS: Record<string, string> = {
  blocks: "M12 3l8 4v10l-8 4-8-4V7zM4 7l8 4 8-4M12 11v10",
  map: "M3 6l6-2 6 2 6-2v14l-6 2-6-2-6 2zM9 4v14M15 6v14",
  head: "M12 3c-5 0-8 4-8 8 0 5 4 10 8 10s8-5 8-10c0-4-3-8-8-8M8.500 11v2M15.500 11v2M10 17h4",
  thread: "M8 3h8v18H8zM6.500 7.500l11-3M6.500 11.500l11-3M6.500 15.500l11-3M6.500 19.500l11-3",
  screwHole: "M3 5h4l3 4v11M21 5h-4l-3 4v11M10 20h4M7 5h10",
  path: "M3 19C6 8 14 18 20 5M2 14h4v4H2zM10 10h4v4h-4zM18 3h4v4h-4z",
  colors: "M4 5h7v14H4zM13 5h7v14h-7zM4 12h7M13 9h7",
  kept: "M5 5h14v14H5zM9 12h6M12 9v6",
  box: "M4 8l8-4 8 4v8l-8 4-8-4zM4 8l8 4 8-4M12 12v8",
  cylinder: "M5 6c0-3 14-3 14 0v12c0 3-14 3-14 0zM5 6c0 3 14 3 14 0",
  sphere: "M12 4a8 8 0 100 16 8 8 0 000-16M4 12c0 4 16 4 16 0",
  cone: "M12 3l7 15c0 3-14 3-14 0z",
  torus: "M12 6c-12 0-12 12 0 12s12-12 0-12M12 10c-5 0-5 3 0 3s5-3 0-3",
  wedge: "M4 6v12h16zM4 18",
  pyramid: "M12 4l9 12-8 4-10-4zM12 4l1 16",
  prism: "M7 5h10l4 4-4 3H7L3 9zM3 9v7l4 4h10l4-4V9M7 12v8M17 12v8",
  tube: "M5 6c0-3 14-3 14 0v12c0 3-14 3-14 0zM5 6c0 3 14 3 14 0M9 6c0-1 6-1 6 0s-6 1-6 0",
  text: "M5 6h14M12 6v13M9 19h6M5 6v3M19 6v3",
  group: "M4 4h9v9H4zM11 11h9v9h-9z",
  subtract: "M4 4h9v5H9v4H4zM11 11h9v9h-9z",
  intersect: "M4 4h9v9H4zM9 9h11v11H9zM9 13l4-4",
  split: "M4 5h7v14H4zM15 5h5v14h-5zM13 3v18",
  pieces: "M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z",
  sculpt: "M4 18c4 0 3-6 7-6s2 6 9 6M14 9l6-6 1 1-6 6z",
  sketch: "M4 20l1-4L16 5l3 3L8 19zM14 7l3 3",
  extrude: "M4 17l8-3 8 3-8 4zM12 14V3M8.500 6.500L12 3l3.500 3.500",
  voronoi: "M4 4h16v16H4zM4 10l6 2 3-8M10 12l-2 8M10 12l6 3 4-4M16 15l1 5",
  revolve: "M12 3v18M14 7h5v8h-5zM9 6c-7 2-7 10 0 12M9 18l-3-1M9 18l-2 2",
  sweep: "M4 14a3 3 0 106 0 3 3 0 00-6 0M7 11c0-6 4-7 13-7M10 14c0-4 3-5 10-5",
  loft: "M4 20h16L15 5H9zM9 5h6",
  fillet: "M4 20V12a8 8 0 018-8h8v16z",
  chamfer: "M4 20V11l7-7h9v16z",
  shell: "M4 5v15h16V5h-3v12H7V5z",
  "draw-select": "M7 3l11 10h-6l-3 6z",
  "draw-line": "M5 19L19 5",
  "draw-rectangle": "M4 7h16v11H4z",
  "draw-rectangleAround": "M4 6h16v12H4zM11 12h2M12 11v2",
  "draw-circle": "M12 4a8 8 0 100 16 8 8 0 000-16",
  "draw-arc": "M4 17A9 9 0 0120 17",
  "draw-polygon": "M8 5h8l4 7-4 7H8l-4-7z",
  "draw-slot": "M8 8h8a4 4 0 010 8H8a4 4 0 010-8",
  "draw-spline": "M3 16c4-12 7-8 9-4s6 7 9-5",
  "draw-text": "M6 6h12M12 6v13",
  "draw-point": "M11 11h2v2h-2z",
  "draw-dimension": "M4 6v12M20 6v12M4 12h16M7 9l-3 3 3 3M17 9l3 3-3 3",
  "draw-trim": "M4 12h5M15 12h5M12 4v16",
  "draw-extend": "M4 12h9M10 9l3 3-3 3M18 4v16",
  "draw-round": "M5 20V13a8 8 0 018-8h7",
  "draw-offset": "M4 20V8h12M8 20v-8h8",
  "draw-mirror": "M12 3v18M9 7L4 17h5zM15 7l5 10h-5z",
  "draw-construction": "M4 20l3-3M10 14l3-3M16 8l3-3",
  "draw-project": "M3 19l5-5h13l-5 5zM8 3h9M8 6v5M17 6v5",
  plane: "M3 16l6-9h12l-6 9z",
  stretch: "M4 8v8h8V8zM14 12h7M18 9l3 3-3 3",
  mirror: "M12 3v18M9 7L4 17h5zM15 7l5 10h-5z",
  circular: "M12 3a2 2 0 100 4 2 2 0 000-4M19 10a2 2 0 100 4 2 2 0 000-4M12 17a2 2 0 100 4 2 2 0 000-4M5 10a2 2 0 100 4 2 2 0 000-4M12 12h.01",
  row: "M4 5h5v5H4zM14 5h5v5h-5zM4 14h5v5H4zM14 14h5v5h-5z",
  copy: "M8 8h11v12H8zM5 16V4h10",
  paste: "M6 5h12v15H6zM9 3h6v4H9zM12 10v6M9.500 13.500L12 16l2.500-2.500",
  "to-start": "M7 6v12M18 6l-8 6 8 6z",
  "step-back": "M16 6l-8 6 8 6z",
  "step-on": "M8 6l8 6-8 6z",
  "to-end": "M17 6v12M6 6l8 6-8 6z",
  "draw-freehand": "M3 17c3-9 6-9 6-4s4 5 5-1 4-7 7-4",
  "draw-control": "M4 18C6 6 18 18 20 6M4 18L8 6M20 6l-4 12",
  "draw-addPoint": "M3 17c5 0 5-9 10-9M17 5v8M13 9h8",
  "draw-ring": "M12 3a2 2 0 100 4 2 2 0 000-4M19 10a2 2 0 100 4 2 2 0 000-4M12 17a2 2 0 100 4 2 2 0 000-4M5 10a2 2 0 100 4 2 2 0 000-4M12 12h.01",
  "draw-rows": "M4 5h5v5H4zM14 5h5v5h-5zM4 14h5v5H4zM14 14h5v5h-5z",
  sign: "M3 5h18v13H3zM8 15l4-7 4 7M9.500 12.500h5",
  bevel: "M4 20h16l-4-6H8zM8 14l3-3h2l3 3M7 20l2-6M12 20v-6M17 20l-2-6M14 9l5-5M19 4l2 5-4 3",
  worm: "M8 4a5 5 0 100 10 5 5 0 000-10M8 9v.01M4 16h16v4H4zM7 16l2 4M11 16l2 4M15 16l2 4",
  mechanism: "M5 15a3 3 0 106 0 3 3 0 00-6 0M8 12L15 5M15 5l5 9M15 3.500a1.500 1.500 0 100 3 1.500 1.500 0 000-3M20 12.500a1.500 1.500 0 100 3 1.500 1.500 0 000-3",
  "mech-edit": "M7 3l11 10h-6l-3 6z",
  "mech-move": "M8 12V6a1.500 1.500 0 013 0v5V4.500a1.500 1.500 0 013 0V11V6a1.500 1.500 0 013 0v8c0 4-2 6-5 6s-4-1-6-5l-2-4c1-1 2-1 4 1",
  "mech-bar": "M6 15a3 3 0 100 6 3 3 0 000-6M18 3a3 3 0 100 6 3 3 0 000-6M8 16l8-8",
  "mech-pivot": "M12 5a3 3 0 100 6 3 3 0 000-6M12 11l-6 8h12z",
  "mech-gear": "M12 7a5 5 0 100 10 5 5 0 000-10M12 3v4M12 17v4M3 12h4M17 12h4M5.600 5.600l2.900 2.900M15.500 15.500l2.900 2.900M5.600 18.400l2.900-2.900M15.500 8.500l2.900-2.900",
  fourBar: "M4 19L8 9l11-4 1 14M4 19h16",
  sliderCrank: "M5 13l4-6 9 8M14 12h8v6h-8zM3 19h19",
  scissor: "M5 20L19 12M19 20L5 12M5 12l14-8M19 12L5 4",
  parallel: "M4 19L8 6h12l-4 13",
  jansen: "M4 9l7-6 6 7-8 4zM9 14l-3 3 5 5M17 10l-8 4 2 8",
  klann: "M19 10l-5-1-8 4M6 13L12 4M6 13L3 21M12 4l5 1M14 9l2 5",
  gearedLeg: "M15 4a4 4 0 100 8 4 4 0 000-8M20 11.500a2 2 0 100 4 2 2 0 000-4M14 9L5 6 4 13l5 2 6-5M9 15l-3 7",
  rackPinion: "M12 4a6 6 0 100 12 6 6 0 000-12M12 10v.01M3 18h18v3H3z",
  planetary: "M12 3a9 9 0 100 18 9 9 0 000-18M12 9.500a2.500 2.500 0 100 5 2.500 2.500 0 000-5M12 3.500a3 3 0 100 6M6 13a3 3 0 103 5M18 13a3 3 0 11-3 5",
  train: "M7 6a5 5 0 100 10 5 5 0 000-10M17 9a5 5 0 100 10 5 5 0 000-10M7 11v.01M17 14v.01",
  track: "M7 21L10 3M17 21L14 3M6 17h12M7.500 12h9M8.500 7h7",
  "track-straight": "M9 3v18M15 3v18",
  "track-left": "M16 21C16 11 12 7 4 7M10 21c0-5-2-8-6-8",
  "track-right": "M8 21C8 11 12 7 20 7M14 21c0-5 2-8 6-8",
  "track-forkLeft": "M10 21V3M16 21V3M10 17c0-5-2-7-7-7",
  "track-forkRight": "M8 21V3M14 21V3M14 17c0-5 2-7 7-7",
  "track-y": "M12 21v-6C12 9 9 6 4 4M12 15c0-6 3-9 8-11",
  "track-threeWay": "M12 21V3M12 17c0-6-3-9-8-11M12 17c0-6 3-9 8-11",
  "track-siding": "M8 21V3M8 18c0-6 8-6 8-12V3",
  "track-fan": "M12 21V3M12 19c0-7-7-6-7-13V3M12 19c0-7 7-6 7-13V3",
  "track-crossover": "M6 21V3M18 21V3M6 19C6 11 18 13 18 5",
  "track-scissors": "M6 21V3M18 21V3M6 19C6 11 18 13 18 5M18 19C18 11 6 13 6 5",
  "track-crossCurves": "M12 21V3M3 12h18M12 20c0-5-3-8-8-8M12 4c0 5 3 8 8 8",
  "track-triangle": "M12 3c0 8-3 12-9 15M12 3c0 8 3 12 9 15M3 18c6-3 12-3 18 0",
  "track-delta": "M3 6h18M12 21V13M3 6c6 0 9 4 9 10M21 6c-6 0-9 4-9 10",
  "track-turningLoop": "M12 21v-4c0-4-7-4-7-9a7 5 0 0114 0c0 5-7 5-7 9",
  "track-shift": "M7 21v-3C7 11 17 13 17 6V3",
  "track-turntable": "M12 5a7 7 0 100 14 7 7 0 000-14M12 2v20M4 4l3 3M20 4l-3 3",
  "track-byHand": "M6 20C6 12 9 8 17 5M4 18h4v4H4zM15 3h4v4h-4zM13 15h7M16.500 11.500v7",
  "track-crossing": "M9 3v18M15 3v18M3 9h18M3 15h18",
  "track-bridge": "M2 17c5 0 5-8 10-8s5 8 10 8M9 21v-7M15 21v-7",
  "track-slope": "M3 18C10 18 13 7 21 7M9 21v-4M16 21V10",
  "track-station": "M3 18h18M5 18v-5h14v5M8 13V6h8v7M6 6h12",
  "track-buffer": "M3 16h13M17 7v11M20 7v11M17 10h3",
  "track-loop": "M2 19h8c10-2 9-15 2-15s-8 13 2 15h8",
  "track-corkscrew": "M2 16c4 0 3-8 6-8s2 8 5 8 2-8 5-8 2 4 4 4",
  "track-helix": "M5 7c0-4 14-4 14 0S5 11 5 13s14 0 14 2-14 5-14 2M5 7c0 3 14 3 14 0",
  "track-path": "M3 18C5 8 10 6 12 12s6 4 9-6M2 17h2v2H2zM11 11h2v2h-2zM20 5h2v2h-2z",
  "track-closedPath": "M6 7c5-5 14-2 14 5s-8 9-13 6S2 11 6 7M5 6h2v2H5zM19 11h2v2h-2zM8 17h2v2H8z",
  play: "M8 5l11 7-11 7z",
  pause: "M8 5v14M16 5v14",
  import: "M12 3v11M8 10l4 4 4-4M4 15v5h16v-5",
  "art-text": "M6 6h12M12 6v13",
  "art-basic": "M12 4l2.500 5.500 6 .6-4.500 4 1.300 5.900L12 17l-5.300 3 1.300-5.900-4.500-4 6-.6z",
  "art-sketch": "M4 20l1-4L16 5l3 3L8 19zM14 7l3 3",
  "art-import": "M4 5h16v14H4zM4 16l5-5 4 4 3-3 4 4",
  rectangle: "M4 7h16v11H4z",
  ellipse: "M12 5c-11 0-11 14 0 14s11-14 0-14",
  polygon: "M8 5h8l4 7-4 7H8l-4-7z",
  star: "M12 4l2.500 5.500 6 .6-4.500 4 1.300 5.900L12 17l-5.300 3 1.300-5.900-4.500-4 6-.6z",
  heart: "M12 20C2 13 3 5 8 5c3 0 4 3 4 3s1-3 4-3c5 0 6 8-4 15z",
  screw: "M12 5a7 7 0 100 14 7 7 0 000-14M12 9a3 3 0 100 6 3 3 0 000-6",
  keyhole: "M12 11a4.500 4.500 0 100 9 4.500 4.500 0 000-9M10 11.500V5a2 2 0 014 0v6.500",
  magnet: "M6 4v8a6 6 0 0012 0V4h-4v8a2 2 0 01-4 0V4zM6 8h4M14 8h4",
  ring: "M9 7a5 5 0 100 10 5 5 0 000-10M9 10.500a1.500 1.500 0 100 3 1.500 1.500 0 000-3M14 12h7",
  "object-lithophane": "M3 4h18v16H3zM6 17l4-6 3 4 2-2.500 3 4.500zM16 8v.01",
  "object-molecule": "M7 11a4 4 0 100 8 4 4 0 000-8M16.500 4a3 3 0 100 6 3 3 0 000-6M18 15a2 2 0 100 4 2 2 0 000-4M9.900 12.200l4.300-3.300M11 15.500l5 1.100",
  scad: "M8 5C5 5 7 11 4 12c3 1 1 7 4 7M16 5c3 0 1 6 4 7-3 1-1 7-4 7M10.500 15l3-6",
  "object-lithoCard": "M3 8h18v8H3zM7.500 8v4M12 8v4M16.500 8v4M12 2v3M6 3l1 2M18 3l-1 2",
  "object-storageBox": "M4 9h16v11H4zM12 9v11M4 14.500h16M3 5h18v4H3z",
  keys: "M3 6h18v12H3zM6 9h2v2H6zM11 9h2v2h-2zM16 9h2v2h-2zM7 14.500h10",
  "object-clicker": "M4 11h16v9H4zM8 11l1.500-6h5L16 11M8 14v.01",
  "object-fitStrip": "M2 9h20v9H2zM6 11.500v4M4 13.500h4M12 11.500v4M10 13.500h4M18 11.500v4M16 13.500h4",
  "object-stabilizer": "M3 10h6v7H3zM15 10h6v7h-6zM6 10V4M4 6h4M18 10V4M16 6h4M6 14v6.500h12V14",
  part: "M4 7h16v13H4zM8 7V4h8v3M4 12h16",
};
export function Icon({ name }: { name: string }) {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d={ICONS[name] ?? ICONS.part} />
    </svg>
  );
}

/** Puts text on the clipboard. False if that did not work. */
export async function toClipboard(text: string) {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    // An older way, for when the page may not write there by itself.
    const field = document.createElement("textarea");
    field.value = text;
    document.body.append(field);
    field.select();
    const done = document.execCommand("copy");
    field.remove();
    return done;
  }
}
