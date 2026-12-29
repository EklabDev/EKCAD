import type { ReactNode } from "react";
import { known, off } from "./addons";
import { BenchView, type MechTool } from "./BenchView";
import { BoardView, CasePanel, casePicked, CaseTools, current, nudgeThing, picked, thing, tool } from "./Case";
import type { Column } from "./Columns";
import { BlockPanel, BlockTools } from "./Blocks";
import { blocks as brick, casing, type CaseState, type Catalog, gestureFor, head, keys, light, map, mech, molecule as chem, newGesture, type OwnTrack, rail, scad as script, send, sign as edit, type State, type TrackKind } from "./engine";
import { importInto } from "./files";
import { FlatView } from "./FlatView";
import { keyPicked, KeysView, KeyTools, nudge, SetPanel } from "./Keyboard";
import { HeadPanel, HeadTools } from "./Head";
import type { Item } from "./Menu";
import { LightPanel, LightTools, LightView } from "./Litho";
import { MapPanel, MapTools, MapView } from "./Map";
import { MechPanel, mechPicked, MechTools } from "./Mechanism";
import { MoleculePanel, MoleculeTools } from "./Molecule";
import { ScadCode, ScadPanel, ScadTools } from "./Scad";
import { kept, shared } from "./settings";
import { SignPanel, signPicked, SignTools, wholeArt } from "./Sign";
import { TrackOverlay, TrackPanel, trackPicked, trackPoint, TrackTools } from "./Track";

export type Ctx = { state: State; catalog: Catalog; onMenu: (x: number, y: number) => void };

/**
 * A mode that can be switched off. The app itself knows nothing about any of
 * them: a new one is an entry in the list below.
 */
export type Plugin = {
  key: string;
  name: string;
  about: string;
  /** The kinds of timeline steps that belong to it. */
  steps: string[];
  isOpen: (state: State) => boolean;
  /** Opens a step of its own, or starts a new one. */
  open: (step: number | null) => void;
  close: () => void;
  /** The column on the left. */
  tools: (c: Ctx) => ReactNode;
  /** The columns on the right, from the deepest selection to what counts for everything. */
  columns: (c: Ctx) => Column[];
  /** Beside the 3D view, which then takes the other half. */
  beside?: (c: Ctx) => ReactNode;
  /** That it is on the right of the 3D view, and not on the left. */
  after?: boolean;
  /** That nothing can be picked in it, so there is only one column. */
  single?: boolean;
  /** What stands in the place of the selection while there is none. */
  hint?: string | ((state: State) => string);
  /** Over the 3D view. */
  over?: (c: Ctx) => ReactNode;
  /** What a right-click offers, after it has picked what was there. */
  menu: (state: State) => { title?: string; items: Item[] };
  /** A key while it is open. Command and the letter come as "cmd+c". */
  keys: (key: string, e: KeyboardEvent, state: State) => void;
};

/** What is picked in a mode that keeps this to itself. A change draws the page again. */
export const usePicks = () => picked.use();

const some = (key: string, p: { title: string; panel: ReactNode } | null): Column[] => (p ? [{ key, ...p }] : []);
const count = (n: number, one: string, many: string) => (n === 1 ? one : `${n} ${many}`);

// ---- Keyboard ----

const arrows = { arrowleft: [-1, 0], arrowright: [1, 0], arrowup: [0, 1], arrowdown: [0, -1] } as Record<string, [number, number]>;

function caseMenu(c: CaseState): { title?: string; items: Item[] } {
  const now = current(c, picked.get());
  if (now?.kind === "switches") {
    const on = now.list.some((i) => !c.switches[i].on);
    const set = () => casing({ do: "switches", list: now.list, on, kind: null, hotswap: null });
    return { title: count(now.list.length, "Switch", "switches"), items: [{ label: on ? "Turn on" : "There is no switch here", run: set }] };
  }
  if (now) return { title: now.kind === "post" ? "Post" : "Opening", items: [{ label: "Delete", keys: "⌫", run: () => casing({ do: "remove", thing: thing(now) }) }] };
  return {
    items: [
      { label: "Select all switches", keys: "⌘A", off: c.switches.length === 0, run: () => picked.set({ kind: "switches", list: c.switches.map((_, i) => i) }) },
      null,
      { label: "Done", run: () => casing({ do: "close" }) },
    ],
  };
}

function caseKeys(c: CaseState, key: string, e: KeyboardEvent) {
  const now = current(c, picked.get());
  const by = arrows[key];
  if (key === "cmd+a") {
    e.preventDefault();
    picked.set({ kind: "switches", list: c.switches.map((_, i) => i) });
  } else if (key === "escape") tool.get() !== "pick" ? tool.set("pick") : now ? picked.set(null) : casing({ do: "close" });
  else if (!now) return;
  else if (key === "backspace" || key === "delete") now.kind === "switches" ? casing({ do: "switches", list: now.list, on: false, kind: null, hotswap: null }) : casing({ do: "remove", thing: thing(now) });
  else if (by && now.kind !== "switches") {
    e.preventDefault();
    const far = e.shiftKey ? 5 : 0.5;
    nudgeThing(c, now, [by[0] * far, by[1] * far]);
  }
}

const keyboard: Plugin = {
  key: "keyboard",
  name: "Keyboard",
  about: "Keycaps, and a tilted case for a keyboard's board",
  steps: ["keys", "case"],
  isOpen: (s) => s.keys !== null || s.case !== null,
  open: (step) => (step === null ? keys({ do: "open", step }) : send({ type: "editStep", step })),
  close: () => (keys({ do: "close" }), casing({ do: "close" })),
  tools: ({ state, catalog }) => (state.case ? <CaseTools state={state} c={state.case} /> : <KeyTools state={state} k={state.keys!} catalog={catalog} />),
  columns: ({ state, catalog }) => state.case ? [
    ...some("picked", casePicked(state.case, picked.get())),
    { key: "whole", title: "Case", panel: <CasePanel state={state} c={state.case} catalog={catalog} /> },
  ] : [
    ...some("picked", keyPicked(state.keys!, catalog)),
    { key: "whole", title: "Whole set", panel: <SetPanel k={state.keys!} catalog={catalog} /> },
  ],
  beside: ({ state, catalog, onMenu }) => state.case ? <BoardView c={state.case} onMenu={onMenu} /> : <KeysView k={state.keys!} colors={catalog.colors} onMenu={onMenu} />,
  hint: (s) => (s.case ? "Click an opening, a post or a switch in the flat view." : "Click a key. Hold Shift for more, or drag a box around several."),
  menu: (state) => {
    if (state.case) return caseMenu(state.case);
    const { keys: all, picked } = state.keys!;
    const same = (field: "row" | "size") => {
      const first = all.find((k) => k.id === picked[0])!;
      keys({ do: "pick", keys: all.filter((k) => String(k[field]) === String(first[field])).map((k) => k.id), extend: false });
    };
    if (picked.length === 0)
      return {
        items: [
          { label: "Select all keys", keys: "⌘A", off: all.length === 0, run: () => keys({ do: "pick", keys: all.map((k) => k.id), extend: false }) },
          null,
          { label: "Done", run: () => keys({ do: "close" }) },
        ],
      };
    return {
      title: count(picked.length, "Key", "keys"),
      items: [
        { label: "Duplicate", keys: "⌘D", run: () => keys({ do: "duplicate", keys: picked }) },
        { label: "Delete", keys: "⌫", run: () => keys({ do: "remove", keys: picked }) },
        null,
        { label: "Select the same row", run: () => same("row") },
        { label: "Select the same size", run: () => same("size") },
      ],
    };
  },
  keys: (key, e, state) => {
    if (state.case) return caseKeys(state.case, key, e);
    const k = state.keys!;
    const by = ({ arrowleft: [-0.25, 0], arrowright: [0.25, 0], arrowup: [0, 0.25], arrowdown: [0, -0.25] } as Record<string, [number, number]>)[key];
    if (key === "cmd+a") {
      e.preventDefault();
      keys({ do: "pick", keys: k.keys.map((c) => c.id), extend: false });
    } else if (key === "escape") k.picked.length > 0 ? keys({ do: "pick", keys: [], extend: false }) : keys({ do: "close" });
    else if (k.picked.length === 0) return;
    else if (key === "cmd+d") {
      e.preventDefault();
      keys({ do: "duplicate", keys: k.picked });
    } else if (key === "backspace" || key === "delete") keys({ do: "remove", keys: k.picked });
    else if (by) {
      e.preventDefault();
      nudge(k, e.shiftKey ? [by[0] * 4, by[1] * 4] : by);
    }
  },
};

// ---- Lithophane ----

const lithophane: Plugin = {
  key: "lithophane",
  name: "Lithophane",
  about: "Pictures that show when light comes through them, in white or in color",
  steps: ["object-lithophane", "object-lithoCard"],
  isOpen: (s) => s.light !== null,
  open: (step) => (step === null ? light({ do: "open", step }) : send({ type: "editStep", step })),
  close: () => light({ do: "close" }),
  tools: ({ state }) => <LightTools state={state} l={state.light!} />,
  columns: ({ state, catalog }) => [{ key: "whole", title: state.light!.card ? "Light card" : "Lithophane", panel: <LightPanel state={state} l={state.light!} catalog={catalog} /> }],
  beside: ({ state }) => <LightView state={state} l={state.light!} />,
  menu: () => ({ items: [{ label: "Done", run: () => light({ do: "close" }) }] }),
  keys: (key) => key === "escape" && light({ do: "close" }),
};

// ---- Mechanism ----

const bench = { tool: shared<MechTool>("edit"), teeth: shared(20) };

function Bench({ state, catalog, onMenu }: Ctx) {
  return <BenchView m={state.mechanism!} tool={bench.tool.use()} setTool={bench.tool.set} teeth={bench.teeth.use()} colors={catalog.colors} grid={state.grid} onMenu={onMenu} />;
}
function BenchTools({ state }: Ctx) {
  return <MechTools m={state.mechanism!} tool={bench.tool.use()} setTool={bench.tool.set} teeth={bench.teeth.use()} setTeeth={bench.teeth.set} />;
}

const mechanism: Plugin = {
  key: "mechanism",
  name: "Mechanism",
  about: "Linkages and gears that move",
  steps: ["mechanism"],
  isOpen: (s) => s.mechanism !== null,
  open: (step) => {
    bench.tool.set("edit");
    mech({ do: "open", step });
  },
  close: () => mech({ do: "close" }),
  tools: (c) => <BenchTools {...c} />,
  columns: ({ state, catalog }) => [
    ...some("picked", mechPicked(state.mechanism!, catalog)),
    { key: "whole", title: "Whole mechanism", panel: <MechPanel m={state.mechanism!} catalog={catalog} /> },
  ],
  beside: (c) => <Bench {...c} />,
  hint: "Click a pivot, a bar or a gear. Hold Shift for more.",
  menu: (state) => {
    const m = state.mechanism!;
    const { picked: parts } = m;
    if (parts.length === 0)
      return {
        items: [
          { label: m.playing ? "Stop" : "Play", keys: "Space", run: () => mech({ do: "play", on: !m.playing }) },
          null,
          { label: "Done", run: () => mech({ do: "close" }) },
        ],
      };
    const pivot = parts.length === 1 && "pin" in parts[0] ? m.mechanism.joints.find((j) => "pin" in parts[0] && j.id === parts[0].pin) : undefined;
    return {
      title: count(parts.length, pivot ? `Pivot ${pivot.name}` : "Part", "parts"),
      items: [
        { label: "Duplicate", keys: "⌘D", run: () => mech({ do: "duplicate", parts }) },
        { label: "Delete", keys: "⌫", run: () => mech({ do: "remove", parts }) },
        null,
        ...(pivot
          ? [
              { label: pivot.fixed ? "Let it move" : "Fix it to the base", run: () => mech({ do: "setJoint", joint: { ...pivot, fixed: !pivot.fixed } }) },
              { label: pivot.trace ? "Hide its path" : "Show its path", run: () => mech({ do: "setJoint", joint: { ...pivot, trace: !pivot.trace } }) },
            ]
          : []),
      ],
    };
  },
  keys: (key, e, state) => {
    const m = state.mechanism!;
    const tools: Record<string, MechTool> = { v: "edit", m: "move", b: "bar", p: "pivot", g: "gear" };
    if (key === "cmd+d" && m.picked.length > 0) {
      e.preventDefault();
      mech({ do: "duplicate", parts: m.picked });
    } else if (key === " ") {
      // On a button, Space presses that button.
      if (e.target instanceof HTMLButtonElement) return;
      e.preventDefault();
      mech({ do: "play", on: !m.playing });
    } else if (tools[key]) bench.tool.set(tools[key]);
    else if (key === "escape") {
      if (bench.tool.get() !== "edit") bench.tool.set("edit");
      else if (m.picked.length > 0 || m.plane !== null) mech({ do: "pick", parts: [], plane: null, extend: false });
      else mech({ do: "close" });
    } else if ((key === "backspace" || key === "delete") && m.picked.length > 0) mech({ do: "remove", parts: m.picked });
    else if ((key === "arrowleft" || key === "arrowright") && !(e.target instanceof HTMLInputElement) && !m.playing) {
      e.preventDefault();
      mech({ do: "seek", time: m.time + (key === "arrowleft" ? -1 : 1) * (m.end / (e.shiftKey ? 24 : 120)) });
    }
  },
};

// ---- Track ----

const trackClip = shared<{ kind: TrackKind; own: OwnTrack }[]>([]);
function copyTrack(state: State) {
  const { track, picked } = state.track!;
  // A piece that fills a gap only fits there.
  const kept = track.pieces.filter((p) => picked.includes(p.id) && p.kind.type !== "link").map(({ kind, own }) => ({ kind, own }));
  if (kept.length > 0) trackClip.set(kept);
}
function pasteTrack() {
  const gesture = newGesture();
  trackClip.get().forEach((p) => rail({ do: "add", ...p }, gesture));
}
function removeTrack(state: State) {
  const t = state.track!;
  if (t.post) rail({ do: "movePost", ...t.post, off: true });
  else if (t.point !== null) rail({ do: "removePoint", piece: t.picked[0], index: t.point });
  else if (t.picked.length > 0) rail({ do: "remove", pieces: t.picked });
}

const track: Plugin = {
  key: "track",
  name: "Track",
  about: "Coasters, toy trains, roads, model trains and marble runs",
  steps: ["track"],
  isOpen: (s) => s.track !== null,
  open: (step) => rail({ do: "open", step }),
  close: () => rail({ do: "close" }),
  tools: ({ state }) => <TrackTools t={state.track!} />,
  columns: ({ state, catalog }) => [
    ...some("point", trackPoint(state.track!)),
    ...some("picked", trackPicked(state.track!, catalog)),
    { key: "whole", title: "Whole track", panel: <TrackPanel t={state.track!} sketches={state.sketches} catalog={catalog} /> },
  ],
  over: ({ state }) => <TrackOverlay t={state.track!} />,
  menu: (state) => {
    const t = state.track!;
    const piece = t.picked.length === 1 ? t.track.pieces.find((p) => p.id === t.picked[0]) : undefined;
    const paste = { label: trackClip.get().length > 1 ? `Paste ${trackClip.get().length} pieces` : "Paste", keys: "⌘V", off: trackClip.get().length === 0, run: pasteTrack };
    if (t.post) return { title: "Support", items: [{ label: "Remove support", keys: "⌫", run: () => removeTrack(state) }] };
    if (t.picked.length === 0)
      return {
        items: [
          paste,
          { label: "Select all pieces", keys: "⌘A", off: t.track.pieces.length === 0, run: () => rail({ do: "pick", pieces: t.track.pieces.map((p) => p.id), extend: false }) },
          null,
          { label: "Fill the gap", off: t.gap === null, run: () => rail({ do: "closeGap", bent: true }) },
          { label: t.track.flat ? "Put together" : "Lay out for printing", off: t.track.pieces.length === 0, run: () => rail({ do: "flat", on: !t.track.flat }) },
          null,
          { label: "Done", run: () => rail({ do: "close" }) },
        ],
      };
    const { point } = t;
    return {
      title: point !== null ? `Point ${point + 1}` : count(t.picked.length, "Piece", "pieces"),
      items: [
        { label: "Copy", keys: "⌘C", run: () => copyTrack(state) },
        paste,
        { label: point !== null ? "Delete point" : "Delete", keys: "⌫", run: () => removeTrack(state) },
        null,
        ...(piece
          ? [
              ...(point !== null && piece.kind.type === "path" ? [{ label: "Add a point after it", run: () => rail({ do: "addPoint", piece: piece.id, index: point }) }] : []),
              ...(point !== null && piece.kind.type === "ways" ? [{ label: "Way to a new end", run: () => rail({ do: "branch", piece: piece.id, from: point }) }] : []),
              { label: "Turn it round", run: () => rail({ do: "turn", piece: piece.id }) },
              { label: "Detach", off: piece.on === null, run: () => rail({ do: "detach", piece: piece.id }) },
              ...(["form", "junction", "crossing"].includes(piece.kind.type) ? [{ label: "Change it by hand", run: () => rail({ do: "byHand", piece: piece.id }) }] : []),
            ]
          : []),
      ],
    };
  },
  keys: (key, e, state) => {
    const t = state.track!;
    const run = (f: () => void) => (e.preventDefault(), f());
    if (key === "cmd+c") run(() => copyTrack(state));
    else if (key === "cmd+x") run(() => (copyTrack(state), t.picked.length > 0 && rail({ do: "remove", pieces: t.picked })));
    else if (key === "cmd+v") run(pasteTrack);
    else if (key === "cmd+a") run(() => rail({ do: "pick", pieces: t.track.pieces.map((p) => p.id), extend: false }));
    else if (key === "escape") t.picked.length > 0 || t.post || t.point !== null ? rail({ do: "pick", pieces: [], extend: false }) : rail({ do: "close" });
    else if (key === "backspace" || key === "delete") removeTrack(state);
  },
};

// ---- Sign ----

const sign: Plugin = {
  key: "sign",
  name: "Sign",
  about: "Signs, name plates and badges with a height and color for each segment",
  steps: ["sign"],
  isOpen: (s) => s.sign !== null,
  open: (step) => edit({ do: "open", step }),
  close: () => edit({ do: "close" }),
  tools: ({ state, catalog }) => <SignTools state={state} sign={state.sign!} catalog={catalog} onImport={() => void importInto("sign")} />,
  columns: ({ state, catalog }) => [
    ...some("picked", signPicked(state.sign!, catalog)),
    { key: "whole", title: "Whole sign", panel: <SignPanel sign={state.sign!} catalog={catalog} /> },
  ],
  beside: ({ state, catalog, onMenu }) => <FlatView sign={state.sign!} colors={catalog.colors} grid={state.grid} onMenu={onMenu} />,
  hint: "Click a segment. Hold Shift for more, drag a box around several, or double-click for the whole artwork.",
  menu: (state) => {
    const s = state.sign!;
    const last = s.picked[s.picked.length - 1];
    if (!last)
      return {
        items: [
          { label: "Select all", keys: "⌘A", off: s.segments.length === 0, run: () => edit({ do: "pickAll" }) },
          { label: "Add text", run: () => edit({ do: "addText" }) },
          null,
          { label: "Done", run: () => edit({ do: "close" }) },
        ],
      };
    const art = last[0];
    const color = s.segments.find((x) => x.spot.every((v, i) => v === last[i]))?.color;
    return {
      title: count(s.picked.length, art > 0 ? "Segment" : "Plate", "segments"),
      items: [
        { label: "Duplicate artwork", keys: "⌘D", off: art === 0, run: () => edit({ do: "copyArt", art }) },
        { label: "Delete artwork", keys: "⌫", off: art === 0, run: () => edit({ do: "removeArt", art }) },
        null,
        { label: "Select whole artwork", off: art === 0, run: () => edit({ do: "pickArt", art }) },
        { label: "Select same color", off: color === undefined, run: () => edit({ do: "pickColor", color: color! }) },
        { label: "Select same height", run: () => edit({ do: "pickHeight" }) },
        null,
        { label: "Cut through", off: art === 0, run: () => edit({ do: "height", height: "through" }) },
      ],
    };
  },
  keys: (key, e, state) => {
    const s = state.sign!;
    const art = wholeArt(s);
    const by = { arrowleft: [-1, 0], arrowright: [1, 0], arrowup: [0, 1], arrowdown: [0, -1] }[key];
    if (key === "cmd+a") {
      e.preventDefault();
      edit({ do: "pickAll" });
    } else if (key === "cmd+d" && art) {
      e.preventDefault();
      edit({ do: "copyArt", art: art.id });
    } else if (key === "escape") s.picked.length > 0 ? edit({ do: "pick", spots: [], extend: false }) : edit({ do: "close" });
    else if ((key === "backspace" || key === "delete") && art) edit({ do: "removeArt", art: art.id });
    else if (by && art) {
      e.preventDefault();
      const step = e.shiftKey ? 5 : 0.5;
      edit({ do: "setArt", art: art.id, at: [art.at[0] + by[0] * step, art.at[1] + by[1] * step] }, gestureFor(`nudge ${art.id}`));
    }
  },
};

// ---- SCAD ----

const scad: Plugin = {
  key: "scad",
  name: "SCAD",
  about: "Shapes from OpenSCAD files, with their settings and their code",
  steps: ["scad"],
  isOpen: (s) => s.scad !== null,
  open: (step) => (step === null ? script({ do: "open", step }) : send({ type: "editStep", step })),
  close: () => script({ do: "close" }),
  tools: ({ state }) => <ScadTools state={state} s={state.scad!} />,
  columns: ({ state }) => [{ key: "whole", title: "Settings of the file", panel: <ScadPanel state={state} s={state.scad!} /> }],
  beside: ({ state }) => <ScadCode state={state} s={state.scad!} />,
  after: true,
  menu: () => ({
    items: [
      { label: "Run again", run: () => script({ do: "run" }) },
      null,
      { label: "Done", run: () => script({ do: "close" }) },
    ],
  }),
  keys: (key) => key === "escape" && script({ do: "close" }),
};

// ---- Heads ----

const heads: Plugin = {
  key: "heads",
  name: "Heads",
  about: "Heads to wear, made to fit your measurements: anime, doll and furry",
  steps: ["head"],
  single: true,
  isOpen: (s) => s.head !== null,
  open: (step) => (step === null ? head({ do: "open", step }) : send({ type: "editStep", step })),
  close: () => head({ do: "close" }),
  tools: ({ state, catalog }) => <HeadTools state={state} h={state.head!} catalog={catalog} />,
  columns: ({ state, catalog }) => [{ key: "whole", title: "Head", panel: <HeadPanel state={state} h={state.head!} catalog={catalog} /> }],
  menu: () => ({ items: [{ label: "Done", run: () => head({ do: "close" }) }] }),
  keys: (key) => key === "escape" && head({ do: "close" }),
};

// ---- Blocks ----

const bricks: Plugin = {
  key: "blocks",
  name: "Blocks",
  about: "Building with blocks: whole, three quarters, half and quarter, slanted and round",
  steps: ["blocks"],
  single: true,
  isOpen: (s) => s.blocks !== null,
  open: (step) => (step === null ? brick({ do: "open", step }) : send({ type: "editStep", step })),
  close: () => brick({ do: "close" }),
  tools: ({ state, catalog }) => <BlockTools state={state} b={state.blocks!} catalog={catalog} />,
  columns: ({ state, catalog }) => [{ key: "whole", title: "Blocks", panel: <BlockPanel b={state.blocks!} catalog={catalog} /> }],
  menu: (state) => {
    const name = state.blocks!.aimed;
    if (!name) return { items: [{ label: "Done", run: () => brick({ do: "close" }) }] };
    return {
      title: name,
      items: [
        { label: "Place more like this", run: () => brick({ do: "aimed", hand: "pick" }) },
        { label: "Paint it", run: () => brick({ do: "aimed", hand: "paint" }) },
        { label: "Swap it for the chosen block", run: () => brick({ do: "aimed", hand: "swap" }) },
        null,
        { label: "Remove", run: () => brick({ do: "aimed", hand: "remove" }) },
      ],
    };
  },
  keys: (key, e, state) => {
    const by = e.shiftKey ? -1 : 1;
    const hand = ({ b: "place", x: "remove", delete: "remove", backspace: "remove", p: "paint", s: "swap", i: "pick" } as const)[key];
    if (key === "r") brick({ do: "spin", by });
    else if (key === "t") brick({ do: "tip", by });
    else if (hand) brick({ do: "hand", hand });
    else if (key === "escape") brick(state.blocks!.hand === "place" ? { do: "close" } : { do: "hand", hand: "place" });
  },
};

// ---- Maps ----

const maps: Plugin = {
  key: "maps",
  name: "Maps",
  about: "Models of real places with hills, buildings, roads and water, from OpenStreetMap",
  steps: ["map"],
  single: true,
  isOpen: (s) => s.map !== null,
  open: (step) => (step === null ? map({ do: "open", step }) : send({ type: "editStep", step })),
  close: () => map({ do: "close" }),
  tools: ({ state }) => <MapTools state={state} m={state.map!} />,
  columns: ({ state, catalog }) => [{ key: "whole", title: "Map", panel: <MapPanel m={state.map!} catalog={catalog} /> }],
  beside: ({ state }) => <MapView m={state.map!} />,
  menu: () => ({ items: [{ label: "Done", run: () => map({ do: "close" }) }] }),
  keys: (key) => key === "escape" && map({ do: "close" }),
};

// ---- Molecule ----

const molecule: Plugin = {
  key: "molecule",
  name: "Molecule",
  about: "Jewelry and models from proteins, DNA and small molecules",
  steps: ["object-molecule"],
  single: true,
  isOpen: (s) => s.molecule !== null,
  open: (step) => (step === null ? chem({ do: "open", step }) : send({ type: "editStep", step })),
  close: () => chem({ do: "close" }),
  tools: ({ state }) => <MoleculeTools state={state} m={state.molecule!} />,
  columns: ({ state, catalog }) => [{ key: "whole", title: "Molecule", panel: <MoleculePanel state={state} m={state.molecule!} catalog={catalog} /> }],
  menu: () => ({ items: [{ label: "Done", run: () => chem({ do: "close" }) }] }),
  keys: (key) => key === "escape" && chem({ do: "close" }),
};

export const PLUGINS: Plugin[] = [keyboard, mechanism, track, sign, lithophane, scad, heads, maps, molecule, bricks];

export const openPlugin = (state: State) => PLUGINS.find((p) => p.isOpen(state));

// ---- Which of them there are, and where ----

export const usePluginsOff = off.use;

/** Build, Sketch and Sculpt always have their place in the bar. These are left. */
export const PLACES = 2;
const bar = kept<{ order: string[]; pins: string[] }>("ekcad.modes", { order: [], pins: ["keyboard", "mechanism"] }, (v) => known(v.order) && known(v.pins));

/** All plugins in the chosen order. New ones come last. */
const ordered = () => {
  const { order } = bar.get();
  const at = (p: Plugin) => (order.includes(p.key) ? order.indexOf(p.key) : order.length + PLUGINS.indexOf(p));
  return [...PLUGINS].sort((a, b) => at(a) - at(b));
};
const isOn = (p: Plugin) => !off.get().includes(p.key);

/** The plugins in the bar and those behind More. One that is open without a place takes the last. */
export function useModes(open?: Plugin) {
  bar.use();
  off.use();
  const all = ordered();
  let shown = all.filter((p) => bar.get().pins.includes(p.key) && isOn(p)).slice(0, PLACES);
  if (open && !shown.includes(open)) shown = [...shown.slice(0, PLACES - 1), open];
  return { all, shown, more: all.filter((p) => isOn(p) && !shown.includes(p)) };
}

export function usePins() {
  const { pins } = bar.use();
  const taken = PLUGINS.filter((p) => pins.includes(p.key) && isOn(p)).length;
  return { pinned: (p: Plugin) => pins.includes(p.key) && isOn(p), free: taken < PLACES };
}
export function pin(key: string, on: boolean) {
  const { order, pins } = bar.get();
  bar.set({ order, pins: pins.filter((k) => k !== key).concat(on ? [key] : []) });
}
/** Moves a plugin one place up or down. */
export function shift(key: string, by: 1 | -1) {
  const order = ordered().map((p) => p.key);
  const from = order.indexOf(key);
  const to = from + by;
  if (to < 0 || to >= order.length) return;
  [order[from], order[to]] = [order[to], order[from]];
  bar.set({ ...bar.get(), order });
}
export function switchPlugin(key: string, on: boolean) {
  // Its place is free for another one.
  if (!on) pin(key, false);
  off.set(off.get().filter((k) => k !== key).concat(on ? [] : [key]));
}
