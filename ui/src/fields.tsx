import { type ReactNode, useEffect, useRef, useState } from "react";

export const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));
const show = (v: number) => String(Number(v.toFixed(3)));

/** A number that is applied on Return, or on leaving the field. */
export function NumberField(p: { label: string; unit?: string; value: number; onChange: (v: number) => void }) {
  const [typed, setTyped] = useState(show(p.value));
  const dirty = useRef(false);
  const reset = useRef(false);
  useEffect(() => {
    if (!dirty.current) setTyped(show(p.value));
  }, [p.value]);
  function apply() {
    const value = typed.trim() === "" || reset.current ? NaN : Number(typed);
    reset.current = false;
    if (dirty.current && Number.isFinite(value) && show(value) !== show(p.value)) p.onChange(value);
    else setTyped(show(p.value));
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
      <span className="unit">{p.unit ?? "mm"}</span>
    </label>
  );
}

export function TextField(p: { label: string; value: string; multiline?: boolean; placeholder?: string; onChange: (v: string) => void }) {
  const [typed, setTyped] = useState(p.value);
  useEffect(() => setTyped(p.value), [p.value]);
  const apply = () => typed !== p.value && p.onChange(typed);
  const shared = { "aria-label": p.label, placeholder: p.placeholder, value: typed, onBlur: apply };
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
  return (
    <label className="slider">
      <span>{p.label}</span>
      <output>
        {Number(p.value.toFixed(1))} {p.unit}
      </output>
      <input type="range" min={p.min} max={p.max} step={p.step} value={p.value} onChange={(e) => p.onChange(Number(e.target.value))} />
    </label>
  );
}

export function Swatches(p: { label: string; colors: [string, string][]; value: number | null; onChange: (i: number) => void }) {
  return (
    <div className="swatches" role="group" aria-label={p.label}>
      {p.colors.map(([name, css], i) => (
        <button key={name} aria-label={name} title={name} aria-pressed={p.value === i} style={{ background: css }} onClick={() => p.onChange(i)} />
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
export function Dialog(p: { title: string; children: ReactNode; onClose: () => void }) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    ref.current!.showModal();
    // The browser would focus the first button, which can be the one that discards work.
    ref.current!.querySelector<HTMLElement>("input, .primary")?.focus();
  }, []);
  return (
    <dialog ref={ref} aria-label={p.title} onCancel={p.onClose}>
      <h2>{p.title}</h2>
      {p.children}
    </dialog>
  );
}

const ICONS: Record<string, string> = {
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
  sculpt: "M4 18c4 0 3-6 7-6s2 6 9 6M14 9l6-6 1 1-6 6z",
  sketch: "M4 20l1-4L16 5l3 3L8 19zM14 7l3 3",
  extrude: "M4 17l8-3 8 3-8 4zM12 14V3M8.500 6.500L12 3l3.500 3.500",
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
  part: "M4 7h16v13H4zM8 7V4h8v3M4 12h16",
};
export function Icon({ name }: { name: string }) {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d={ICONS[name] ?? ICONS.part} />
    </svg>
  );
}
