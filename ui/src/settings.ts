// What stays the same from one design to the next, kept on this computer.
import { command, signs } from "./system";
import { useSyncExternalStore } from "react";
import { type Filament, type Output, send } from "./engine";

/** A value that several parts of the page share, wherever they are. */
export function shared<T>(value: T) {
  const listeners = new Set<() => void>();
  const listen = (f: () => void) => (listeners.add(f), () => void listeners.delete(f));
  const get = () => value;
  const set = (v: T) => ((value = v), listeners.forEach((f) => f()));
  return { get, set, use: () => useSyncExternalStore(listen, get) };
}

/** The same, but still there after a restart. What cannot be right is left out. */
export function kept<T>(name: string, start: T, check: (v: any) => boolean) {
  let first = start;
  try {
    const v = JSON.parse(localStorage.getItem(name) ?? "null");
    if (v !== null && check(v)) first = v;
  } catch {
    // Unreadable: start over.
  }
  const s = shared<T>(first);
  return { ...s, set: (v: T) => (localStorage.setItem(name, JSON.stringify(v)), s.set(v)) };
}

// ---- Lengths ----

export const unit = kept<"mm" | "in">("ekcad.unit", "mm", (v) => v === "mm" || v === "in");
/** Millimetres in one of what lengths are shown in. */
export const perUnit = () => (unit.get() === "in" ? 25.4 : 1);
export const show = (v: number, digits = 3) => String(Number(v.toFixed(digits)));
/** A length to read, with its unit. */
export const length = (mm: number) => (unit.get() === "in" ? `${show(mm / 25.4)} in` : `${show(mm, 2)} mm`);

/** The same for an area. */
export const area = (mm2: number) => (unit.get() === "in" ? `${show(mm2 / 645.16)} in²` : `${show(mm2, 2)} mm²`);

/** Several lengths, with the unit once. */
export const sizes = (list: number[]) => {
  const [number, name] = [list.map((v) => length(v).split(" ")[0]).join(" × "), length(0).split(" ")[1]];
  return `${number} ${name}`;
};

// ---- Printing ----

const numbers = (v: any, n: number) => Array.isArray(v) && v.length === n && v.every((x) => Number.isFinite(x) && x > 0);
export const output = kept<Output>(
  "ekcad.output",
  { quality: "normal", triangles: null, bed: [256, 256, 256], thin: 0.8 },
  (v) => ["draft", "normal", "fine"].includes(v.quality) && (v.triangles === null || Number.isFinite(v.triangles)) && numbers(v.bed, 3) && Number.isFinite(v.thin),
);
export function putOutput(change: Partial<Output>) {
  output.set({ ...output.get(), ...change });
  send({ type: "output", output: output.get() });
}
/** What was in the printer last. A design keeps its own. */
export const spools = kept<Filament[] | null>(
  "ekcad.filaments",
  null,
  (v) => Array.isArray(v) && v.every((f) => typeof f.name === "string" && typeof f.loaded === "boolean" && (f.light === undefined || Number.isFinite(f.light)) && Array.isArray(f.color) && f.color.length === 3 && f.color.every((c: unknown) => Number.isInteger(c) && (c as number) >= 0 && (c as number) <= 255)),
);

/** Whether both are the same filament, so that a measured value counts for both. */
export const sameSpool = (a: Filament, b: Filament) => a.name === b.name && String(a.color) === String(b.color);

// ---- Shortcuts ----

/** Keys as they come. Escape, Return and Delete always do the same. */
export const KEYS: Record<string, string> = {
  search: "cmd+k", save: "cmd+s", saveAs: "cmd+shift+s", open: "cmd+o", new: "cmd+n", import: "cmd+i", export: "cmd+e", settings: "cmd+,", stop: "cmd+.",
  undo: "cmd+z", redo: "cmd+shift+z", copy: "cmd+c", cut: "cmd+x", paste: "cmd+v", selectAll: "cmd+a", duplicate: "cmd+d", group: "cmd+g", ungroup: "cmd+shift+g",
  fit: "f", drop: "d", plane: "w", sketch: "s", hide: "h", measure: "m", ruler: "r", section: "x",
  "draw.select": "v", "draw.line": "l", "draw.rectangle": "r", "draw.circle": "c", "draw.arc": "a", "draw.freehand": "b", "draw.control": "k", "draw.dimension": "d",
  "draw.trim": "t", "draw.offset": "o", "draw.mirror": "m", "draw.construction": "x", "draw.project": "p",
  "brush.draw": "1", "brush.smooth": "2", "brush.grab": "3", "brush.inflate": "4", "brush.flatten": "5", "brush.pinch": "6", "brush.crease": "7", "brush.paint": "8", "brush.clay": "9",
  "brush.mask": "m", "brush.pick": "i", smaller: "[", larger: "]",
};
export const ownKeys = kept<Record<string, string>>("ekcad.keys", {}, (v) => typeof v === "object" && !Array.isArray(v) && Object.values(v).every((k) => typeof k === "string"));
export const keyOf = (id: string) => ownKeys.get()[id] ?? KEYS[id] ?? "";

/** What was pressed, as it is written above. Empty for a modifier alone. */
export function pressed(e: { key: string; metaKey: boolean; ctrlKey: boolean; shiftKey: boolean }) {
  const key = e.key.toLowerCase();
  if (["shift", "meta", "control", "alt", "capslock", "dead"].includes(key)) return "";
  return (command(e) ? "cmd+" : "") + (e.shiftKey ? "shift+" : "") + (key === " " ? "space" : key);
}
export const pretty = (key: string) => {
  if (key === "") return "";
  const held = (key.includes("shift+") ? "⇧" : "") + (key.startsWith("cmd+") ? "⌘" : "");
  const last = key.replace(/^cmd\+/, "").replace(/^shift\+/, "");
  return signs(held + (last.length === 1 ? last.toUpperCase() : last[0].toUpperCase() + last.slice(1)));
};
/** For the end of a tooltip. */
export const hintKey = (id: string) => (keyOf(id) ? ` (${pretty(keyOf(id))})` : "");
