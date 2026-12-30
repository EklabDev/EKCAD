import { HERE, PC, command, otherKey } from "./system";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open, save } from "@tauri-apps/plugin-dialog";
import { type ReactNode, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { ADDONS } from "./addons";
import { listen } from "@tauri-apps/api/event";
import { draw, licenses, make, type Row, send, type State, type Tool, useCatalog, useEngine } from "./engine";
import { dropDrafts, hasDrafts, moveDrafts, openDrafts, saveDrafts, settleDrafts, useDrafts } from "./drafts";
import { clamp, Dialog } from "./fields";
import { importInto, importShapes } from "./files";
import { ExportDialog, FilamentDialog, InspectCard, Printer, PrintCheck, SectionCard, Units } from "./Finish";
import { AiCard, AiDialog, AiQuestionGate } from "./Ai";
import { type Column, Columns } from "./Columns";
import { type Item, Menu, type OpenMenu } from "./Menu";
import { findRow, Library, Objects, Properties, Timeline } from "./Panels";
import { openPlugin, pin, PLACES, PLUGINS, shift, switchPlugin, useModes, usePicks, usePins, usePluginsOff } from "./plugins";
import { type Action, Search, Shortcuts, type Where } from "./Search";
import { BRUSHES, type BrushState, COLORING, MASKING, MASKS, SculptPanel, SculptTools, type Symmetry } from "./Sculpt";
import { ruler, RulerCard, switchRuler } from "./Ruler";
import { KEYS, hintKey, keyOf, length, output, ownKeys, pressed, pretty, spools, unit } from "./settings";
import { ChoosePlane, canEdit, DRAWING, FeaturePanel, FEATURES, MeshFace, Overlay, Parameters, SketchPanel, SketchTools } from "./Sketch";
import { ViewCube } from "./ViewCube";
import { Viewport } from "./Viewport";

const GRIDS = [0, 0.1, 0.5, 1, 2, 5, 10];
/** Parts of an inch. */
const INCHES = [0, 32, 16, 8, 4, 2];
const FILTERS = [{ name: "EKCAD design", extensions: ["ekcad"] }];
const title = (path: string | null) => path?.split(/[\\/]/).pop()?.replace(/\.ekcad$/, "") ?? "Untitled";

export function App() {
  const [state, failure] = useEngine();
  const catalog = useCatalog();
  if (failure) return <p className="failure" role="alert">{failure}</p>;
  return state && catalog ? <Main state={state} catalog={catalog} /> : null;
}

type Ask = { kind: "unsaved"; then: (forget: boolean) => void } | { kind: "part" | "plugins" | "settings" | "shortcuts" | "licenses" | "search" | "export" | "filaments" | "ai" } | null;

function Main({ state, catalog: fixed }: { state: State; catalog: NonNullable<ReturnType<typeof useCatalog>> }) {
  // The names and colors of the design's own filaments.
  const spoolKey = JSON.stringify(state.filaments);
  const catalog = useMemo(() => ({ ...fixed, colors: state.filaments.map((f): [string, string, boolean] => [f.name, `rgb(${f.color.join(" ")})`, f.loaded]) }), [fixed, spoolKey]);
  const inches = unit.use() === "in";
  ownKeys.use();
  const [brush, setBrush] = useState<BrushState>({ tool: "draw", radius: 6, strength: 0.5, color: 1, falloff: "smooth", detail: false });
  const [symmetry, setSymmetry] = useState<Symmetry>({ mirror: [false, false, false], turns: 1, axis: 2, center: "middle" });
  const [detail, setDetail] = useState(500_000);
  const [color, setColor] = useState(0);
  const [ask, setAsk] = useState<Ask>(null);
  // Runs once the design has been saved.
  const afterSave = useRef<(() => void) | null>(null);
  /** Where to save the design once its SCAD file has run, and from where it came. */
  const waiting = useRef<{ path: string; from: string | null; ticket: number | null } | null>(null);
  /** Where the design was saved last. */
  const saving = useRef<string | null>(null);
  /** The design whose typed code is dropped once another one is there. */
  const forgotten = useRef<{ path: string | null } | null>(null);
  const family = useRef(state.family);
  const [waits, setWaits] = useState(false);
  const wait = (w: typeof waiting.current) => ((waiting.current = w), setWaits(w !== null));
  const [menu, setMenu] = useState<OpenMenu | null>(null);
  const { sculpting, busy, sketch, feature } = state;
  const plugin = openPlugin(state);
  usePicks();
  const pluginsOff = usePluginsOff();
  const modes = useModes(plugin);
  const building = !sculpting && !sketch && !plugin && state.mode !== "sketch";
  const name = title(state.path);

  useEffect(() => {
    if (!sculpting) return;
    const { falloff, detail, ...rest } = brush;
    send({ type: "brush", ...rest });
    send({ type: "brushShape", falloff, detail });
  }, [brush, sculpting]);
  // A color taken from the surface is the one to paint with.
  useEffect(() => {
    if (sculpting && brush.tool === "pick") setBrush((b) => ({ ...b, color: state.paint }));
  }, [state.paint]);
  useEffect(() => {
    send({ type: "output", output: output.get() });
    if (ruler.get()) switchRuler(true);
    const own = spools.get();
    if (own && state.steps.length === 0 && !state.path) send({ type: "filaments", filaments: own });
  }, []);
  // The cut belongs to what is being built, not to drawings.
  const closing = !!state.section && (!!plugin || !!sketch);
  useEffect(() => {
    if (closing) send({ type: "section", section: null });
  }, [closing]);
  useEffect(() => {
    if (sculpting) send({ type: "sculptSymmetry", ...symmetry });
  }, [symmetry, sculpting]);
  // A step of a plugin can always be opened, which switches its plugin on again.
  useEffect(() => {
    if (plugin && pluginsOff.includes(plugin.key)) switchPlugin(plugin.key, true);
  }, [plugin?.key]);
  const addon = ADDONS.find((a) => feature && a.steps.includes(feature.kind));
  useEffect(() => {
    if (addon && pluginsOff.includes(addon.key)) switchPlugin(addon.key, true);
  }, [addon?.key]);
  useEffect(() => void getCurrentWindow().setTitle(`${name}${state.unsaved ? " (edited)" : ""}`), [name, state.unsaved]);
  useEffect(() => {
    if (state.warning) afterSave.current = null;
    else if (!state.unsaved && !busy && !waiting.current && afterSave.current) {
      const next = afterSave.current;
      afterSave.current = null;
      next();
    }
  }, [state]);

  async function saveDesign(as = false) {
    const path = (!as && state.path) || (await save({ defaultPath: `${name}.ekcad`, filters: FILTERS }));
    if (!path) return false;
    // Code that was typed is saved first. If OpenSCAD has to run, the design is
    // saved now, and once more with the new shape.
    saving.current = path;
    const ticket = saveDrafts(state);
    wait(ticket !== null || state.running ? { path, from: state.path, ticket } : null);
    send({ type: "save", path });
    return true;
  }
  const before = useRef(state.path);
  useDrafts();
  // Before anything is drawn, so that no text is seen that is not true any more.
  useLayoutEffect(() => {
    const w = waiting.current;
    if (family.current !== state.family) {
      family.current = state.family;
      if (forgotten.current) dropDrafts(forgotten.current.path);
      forgotten.current = null;
    }
    if (before.current !== state.path) {
      if (state.path && saving.current === state.path) moveDrafts(before.current, state.path), (saving.current = null);
      before.current = state.path;
    }
    settleDrafts(state);
    if (!w) return;
    const s = state.scad;
    const answer = w.ticket === null || !s || s.saved[0] >= w.ticket;
    if ((state.path !== w.path && state.path !== w.from) || (answer && w.ticket !== null && s && !s.saved[1])) {
      wait(null);
      afterSave.current = null;
    } else if (answer && !busy && !state.running && (!s || !s.stale || s.failed || s.stopped || s.ask || s.openscad)) {
      wait(null);
      send({ type: "save", path: w.path });
    }
  }, [state]);
  /** `then` is told whether what was typed is to be forgotten. */
  const guarded = (then: (forget: boolean) => void) => {
    const typed = hasDrafts(state);
    // The question is easier to answer with the code in view.
    if (typed) openDrafts(state);
    if (typed || (state.unsaved && (state.steps.length > 0 || state.path))) setAsk({ kind: "unsaved", then });
    else then(false);
  };
  /** Another design comes: nothing of this one may be saved any more. */
  const leave = (forget: boolean) => {
    wait(null);
    afterSave.current = null;
    // Without a name, the next design would take them for its own.
    // If it cannot be opened, this one stays, and so does its code.
    saving.current = null;
    forgotten.current = forget || !state.path ? { path: state.path } : null;
  };
  const newDesign = () => guarded((forget) => (leave(forget), send({ type: "new" })));
  const openDesign = () =>
    guarded(async (forget) => {
      const path = await open({ filters: FILTERS });
      if (path) leave(forget), send({ type: "open", path });
    });
  async function toBambu() {
    const path = await save({ defaultPath: `${name}.3mf`, filters: [{ name: "3MF", extensions: ["3mf"] }] });
    if (path) send({ type: "export", path, open: true, selected: false });
  }

  /** Leaves whatever mode is open. */
  const toBuild = () => {
    if (sculpting) send({ type: "leaveSculpt" });
    else if (sketch) make({ do: "finish" });
    else if (plugin) plugin.close();
    else if (!building) send({ type: "mode", mode: "select" });
  };

  /** What a right-click offers, here and now. */
  const key = (id: string) => pretty(keyOf(id));
  function menuItems(): { title?: string; items: Item[] } {
    const done = (run: () => void): Item => ({ label: "Done", run });
    if (sculpting)
      return {
        items: [
          { label: "Undo", keys: key("undo"), off: !state.canUndo, run: () => send({ type: "undo" }) },
          { label: "Redo", keys: key("redo"), off: !state.canRedo, run: () => send({ type: "redo" }) },
          null,
          done(() => send({ type: "leaveSculpt" })),
        ],
      };
    if (sketch) {
      const none = sketch.picked === 0;
      return {
        title: none ? undefined : sketch.picked === 1 ? "1 line or point" : `${sketch.picked} lines and points`,
        items: [
          { label: "Copy", keys: key("copy"), off: none, run: () => draw({ do: "copy" }) },
          { label: "Cut", keys: key("cut"), off: none, run: () => draw({ do: "cut" }) },
          { label: "Paste", keys: key("paste"), off: !sketch.canPaste, run: () => draw({ do: "paste" }) },
          { label: "Delete", keys: "⌫", off: none, run: () => draw({ do: "delete" }) },
          null,
          { label: "Construction line", keys: key("draw.construction"), off: none, run: () => draw({ do: "construction" }) },
          { label: "Project edges", keys: key("draw.project"), run: () => draw({ do: "tool", tool: "project" }) },
          ...(sketch.linked > 0 ? [{ label: "Unlink from body", run: () => draw({ do: "unlink" }) }] : []),
          { label: "Look straight at it", run: () => draw({ do: "look" }) },
          null,
          { label: "Finish sketch", run: () => make({ do: "finish" }) },
        ],
      };
    }
    if (plugin) return plugin.menu(state);
    if (feature)
      return {
        items: [
          { label: "Finish", keys: "↩", off: !feature.ready || !!feature.problem, run: () => make({ do: "finish" }) },
          { label: "Cancel", keys: "esc", run: () => make({ do: "cancel" }) },
        ],
      };
    const ids = state.selection;
    const paste: Item = { label: "Paste", keys: key("paste"), off: !state.canPaste, run: () => send({ type: "paste" }) };
    const rows = ids.map((id) => findRow(state.bodies, id)).filter((r): r is Row => r !== undefined);
    if (rows.length === 0) {
      const hidden = state.bodies.filter((b) => b.hidden).map((b) => b.id);
      return {
        items: [
          paste,
          { label: "Select all", keys: key("selectAll"), off: state.bodies.length === 0, run: () => send({ type: "selectAll" }) },
          { label: "Show hidden bodies", off: hidden.length === 0, run: () => send({ type: "setFlag", ids: hidden, flag: "hidden", on: false }) },
          null,
          { label: "New sketch", keys: key("sketch"), run: () => send({ type: "mode", mode: "sketch" }) },
          state.customPlane
            ? { label: "Work on the bed again", run: () => send({ type: "resetPlane" }) }
            : { label: "Work on a face", keys: key("plane"), off: state.bodies.length === 0, run: () => send({ type: "mode", mode: "plane" }) },
          null,
          { label: "Fit", keys: key("fit"), run: () => send({ type: "fit" }) },
          { label: "Home view", run: () => send({ type: "resetView" }) },
        ],
      };
    }
    const holes = rows.every((r) => r.hole);
    const locked = rows.every((r) => r.locked);
    const made = state.details?.madeBy;
    return {
      title: rows.length === 1 ? rows[0].name : `${rows.length} bodies`,
      items: [
        { label: "Copy", keys: key("copy"), run: () => send({ type: "copy" }) },
        { label: "Cut", keys: key("cut"), off: locked, run: () => send({ type: "cut" }) },
        paste,
        { label: "Duplicate", keys: key("duplicate"), run: () => send({ type: "duplicate" }) },
        { label: "Delete", keys: "⌫", off: locked, run: () => send({ type: "delete" }) },
        null,
        ...(made ? [{ label: `Edit ${made}`, run: () => send({ type: "editStep", step: ids[0][0] }) }] : []),
        ...(rows.length > 1 ? [{ label: "Group", keys: key("group"), run: () => send({ type: "combine", kind: "group" }) }] : []),
        ...(state.details?.combine ? [{ label: "Ungroup", keys: key("ungroup"), run: () => send({ type: "ungroup" }) }] : []),
        ...(rows.length === 1 ? [{ label: "Split into separate objects", off: locked, run: () => send({ type: "separate" }) }] : []),
        { label: holes ? "Make solid" : "Make a hole", run: () => send({ type: "setFlag", ids, flag: "hole", on: !holes }) },
        { label: "Drop onto work plane", keys: key("drop"), off: locked, run: () => send({ type: "drop" }) },
        null,
        { label: "Hide", keys: key("hide"), run: () => send({ type: "setFlag", ids, flag: "hidden", on: true }) },
        { label: locked ? "Unlock" : "Lock", run: () => send({ type: "setFlag", ids, flag: "locked", on: !locked }) },
      ],
    };
  }
  const stepMenu = (x: number, y: number, id: number) => {
    const at = state.steps.findIndex((s) => s.id === id);
    const s = state.steps[at];
    if (!s || sketch || feature || plugin || sculpting) return;
    setMenu({
      x,
      y,
      title: s.name,
      items: [
        ...(canEdit(s.kind) ? [{ label: "Edit", run: () => send({ type: "editStep", step: id }) }] : []),
        { label: s.suppressed ? "Turn on" : "Turn off", run: () => send({ type: "suppress", step: id, on: !s.suppressed }) },
        { label: "Show the design up to here", run: () => send({ type: "rollback", at: at + 1 === state.steps.length ? null : at + 1 }) },
        null,
        { label: "Remove step", run: () => send({ type: "removeStep", step: id }) },
      ],
    });
  };
  // The view and the lists pick something first, so the menu opens with the state that has it.
  const [wanted, setWanted] = useState<{ x: number; y: number } | null>(null);
  const onMenu = (x: number, y: number) => setWanted({ x, y });
  const clicks = useRef(state.menu?.count ?? 0);
  useEffect(() => {
    if (!state.menu || state.menu.count === clicks.current) return;
    clicks.current = state.menu.count;
    const r = document.querySelector("main")!.getBoundingClientRect();
    setMenu({ x: r.left + state.menu.at[0], y: r.top + state.menu.at[1], items: [] });
  }, [state.menu?.count]);
  useEffect(() => {
    if (!wanted) return;
    // If it was picked already, no new state comes.
    const timer = setTimeout(() => (setMenu({ ...wanted, items: [] }), setWanted(null)), 60);
    return () => clearTimeout(timer);
  }, [wanted]);

  // With one of its own bodies selected, a mode opens that.
  const ownStep = (kinds: string[]) => {
    const own = new Set(state.selection.map(([step]) => step));
    return (own.size === 1 && state.steps.find((s) => own.has(s.id) && kinds.includes(s.kind))?.id) || null;
  };
  const where: Where = sculpting ? "sculpt" : sketch ? "sketch" : plugin ? "plugin" : feature ? "feature" : "build";
  const any: Where[] = ["build", "feature", "sketch", "sculpt", "plugin"];
  const none = state.selection.length === 0;
  const make1 = (kind: string) => make({ do: "begin", kind, color });
  const actions: Action[] = [
    { id: "search", name: "Find a command", group: "App", in: any, run: () => setAsk({ kind: "search" }) },
    { id: "new", name: "New design", group: "File", in: any, typing: true, run: newDesign },
    { id: "open", name: "Open a design", group: "File", in: any, typing: true, run: openDesign },
    {
      id: "save", name: "Save", group: "File", in: any, typing: true,
      run: () => {
        // Finish the field being edited, so its value is saved too.
        (document.activeElement as HTMLElement | null)?.blur();
        void saveDesign();
      },
    },
    { id: "saveAs", name: "Save as", group: "File", in: any, typing: true, run: () => ((document.activeElement as HTMLElement | null)?.blur(), void saveDesign(true)) },
    { id: "import", name: "Import a 3D shape", group: "File", words: "stl obj 3mf step mesh", in: any, run: () => void importShapes() },
    { id: "export", name: "Export", group: "File", words: "stl 3mf glb step print check", in: any, run: () => setAsk({ kind: "export" }) },
    { id: "bambu", name: "Open in Bambu Studio", group: "File", words: "print slice", in: any, run: () => void toBambu() },
    { id: "undo", name: "Undo", group: "Edit", in: any, off: !state.canUndo, run: () => send({ type: "undo" }) },
    { id: "redo", name: "Redo", group: "Edit", in: any, off: !state.canRedo, run: () => send({ type: "redo" }) },
    { id: "stop", name: "Stop what is running", group: "App", in: any, off: !busy, run: () => send({ type: "stop" }) },
    { id: "fit", name: "Fit everything in view", group: "View", words: "zoom", in: any, run: () => send({ type: "fit" }) },
    { id: "home", name: "Home view", group: "View", words: "reset", in: any, run: () => send({ type: "resetView" }) },
    { id: "perspective", name: state.perspective ? "View without perspective" : "View with perspective", group: "View", words: "orthographic", in: any, run: () => send({ type: "perspective", on: !state.perspective }) },
    { id: "section", name: "Look inside", group: "View", words: "section cut", in: ["build", "feature", "sculpt"], run: () => send({ type: "section", section: state.section ? null : { axis: 1, at: null, flip: true } }) },
    { id: "measure", name: "Inspect", group: "View", words: "measure distance angle radius size length area", in: ["build"], run: () => send({ type: "mode", mode: state.mode === "measure" ? "select" : "measure" }) },
    { id: "ruler", name: state.ruler.on ? "Switch the ruler off" : "Switch the ruler on", group: "View", words: "ruler move distance how far drag exact measure", in: ["build"], run: () => switchRuler(!state.ruler.on) },
    { id: "filaments", name: "Your filaments", group: "App", words: "colors palette spools", in: any, run: () => setAsk({ kind: "filaments" }) },
    { id: "settings", name: "Settings", group: "App", words: "units inches printer bed", in: any, run: () => setAsk({ kind: "settings" }) },
    { id: "shortcuts", name: "Shortcuts", group: "App", words: "keys keyboard", in: any, run: () => setAsk({ kind: "shortcuts" }) },
    { id: "licenses", name: "License and included parts", group: "App", words: "about owner copyright version open source", in: any, run: () => setAsk({ kind: "licenses" }) },
    { id: "ai", name: "AI connection", group: "App", words: "claude mcp assistant agent", in: any, run: () => setAsk({ kind: "ai" }) },
    { id: "plugins", name: "Plugins", group: "App", words: "modes", in: any, run: () => setAsk({ kind: "plugins" }) },

    { id: "copy", name: "Copy", group: "Edit", in: ["build", "sketch"], off: sketch ? sketch.picked === 0 : none, run: () => (sketch ? draw({ do: "copy" }) : send({ type: "copy" })) },
    { id: "cut", name: "Cut", group: "Edit", in: ["build", "sketch"], off: sketch ? sketch.picked === 0 : none, run: () => (sketch ? draw({ do: "cut" }) : send({ type: "cut" })) },
    { id: "paste", name: "Paste", group: "Edit", in: ["build", "sketch"], off: sketch ? !sketch.canPaste : !state.canPaste, run: () => (sketch ? draw({ do: "paste" }) : send({ type: "paste" })) },
    { id: "selectAll", name: "Select all", group: "Edit", in: ["build"], run: () => send({ type: "selectAll" }) },
    { id: "duplicate", name: "Duplicate", group: "Edit", in: ["build"], off: none, run: () => send({ type: "duplicate" }) },
    { id: "group", name: "Group", group: "Combine", words: "union join", in: ["build"], off: state.selection.length < 2, run: () => send({ type: "combine", kind: "group" }) },
    { id: "ungroup", name: "Ungroup", group: "Combine", in: ["build"], off: !state.details?.combine, run: () => send({ type: "ungroup" }) },
    { id: "subtract", name: "Subtract", group: "Combine", words: "cut difference", in: ["build"], off: state.selection.length < 2, run: () => send({ type: "combine", kind: "subtract" }) },
    { id: "intersect", name: "Intersect", group: "Combine", words: "overlap", in: ["build"], off: state.selection.length < 2, run: () => send({ type: "combine", kind: "intersect" }) },
    { id: "drop", name: "Drop onto work plane", group: "Edit", in: ["build"], off: none, run: () => send({ type: "drop" }) },
    { id: "hide", name: "Hide", group: "Edit", in: ["build"], off: none, run: () => send({ type: "setFlag", ids: state.selection, flag: "hidden", on: true }) },
    { id: "pieces", name: "Split into separate objects", group: "Combine", words: "apart pieces parts copies stl", in: ["build"], off: state.selection.length !== 1, run: () => send({ type: "separate" }) },
    { id: "byColor", name: "One body per color", group: "Color", words: "split", in: ["build"], off: state.selection.length !== 1, run: () => send({ type: "byColor", depth: 1.5 }) },
    { id: "part", name: "Save as part", group: "Edit", words: "library", in: ["build"], off: none, run: () => setAsk({ kind: "part" }) },
    { id: "plane", name: "Work on a face", group: "Work planes", in: ["build"], run: () => send({ type: "mode", mode: state.mode === "plane" ? "select" : "plane" }) },
    { id: "bed", name: "Work on the bed again", group: "Work planes", in: ["build"], off: !state.customPlane, run: () => send({ type: "resetPlane" }) },
    { id: "build", name: "Build", group: "Modes", words: "shapes finish", in: [], everywhere: true, off: building && !feature, run: toBuild },
    { id: "sketch", name: "New sketch", group: "Modes", words: "draw", in: ["build"], everywhere: true, off: !!sketch, run: () => send({ type: "mode", mode: "sketch" }) },
    { id: "sculpt", name: "Sculpt", group: "Modes", words: "brush clay paint", in: ["build"], everywhere: true, off: sculpting || state.selection.length !== 1 || !!sketch || !!feature, run: () => send({ type: "sculpt", triangles: detail }) },
    // Opening one that is off switches it on.
    ...PLUGINS.map((p): Action => ({ id: `mode.${p.key}`, name: p.name, group: "Modes", words: p.about.toLowerCase(), in: ["build"], everywhere: true, off: p === plugin, run: () => p.open(ownStep(p.steps)) })),
    ...catalog.shapes.map(([kind, name]): Action => ({ id: `shape.${kind}`, name: `Add ${name.toLowerCase()}`, group: "Shapes", in: ["build"], run: () => send({ type: "add", what: { shape: kind }, at: null, color }) })),
    ...(["bevel", "worm"] as const).map((pair): Action => ({ id: `shape.${pair}`, name: `Add ${pair} gears`, group: "Shapes", in: ["build"], run: () => send({ type: "add", what: { pair }, at: null, color }) })),
    ...catalog.objects.filter((o) => o[3] !== "lithophane").map(([object, name, about]): Action => ({ id: `object.${object}`, name: `Add ${name.toLowerCase()}`, group: "Shapes", words: about.toLowerCase(), in: ["build"], run: () => send({ type: "add", what: { object }, at: null, color }) })),
    ...Object.entries(FEATURES).map(([kind, [name, about]]): Action => ({ id: `feature.${kind}`, name, group: "Features", words: about.toLowerCase(), in: ["build"], run: () => make1(kind) })),

    ...DRAWING.map(([tool, name]): Action => ({ id: `draw.${tool}`, name, group: "Drawing", in: ["sketch"], run: () => draw({ do: "tool", tool: tool as Tool }) })),
    { id: "draw.construction", name: "Helper line", group: "Drawing", words: "construction", in: ["sketch"], off: !sketch || sketch.construction === null, run: () => draw({ do: "construction" }) },
    { id: "draw.look", name: "Look straight at it", group: "View", in: ["sketch"], run: () => draw({ do: "look" }) },
    { id: "draw.finish", name: "Finish sketch", group: "Modes", words: "done", in: ["sketch"], run: () => make({ do: "finish" }) },

    ...[...BRUSHES, ...COLORING, ...MASKING].map(([tool, name, about]): Action => {
      const group = BRUSHES.some((b) => b[0] === tool) ? "Shape brushes" : COLORING.some((b) => b[0] === tool) ? "Painting" : "Protecting";
      const full = { paint: "Paint", paintFace: "Paint a whole face", paintColor: "Paint over a color", mask: "Protect", maskFace: "Protect a whole face" }[tool] ?? name;
      return { id: `brush.${tool}`, name: full, group, words: about.toLowerCase(), in: ["sculpt"], run: () => setBrush((b) => ({ ...b, tool })) };
    }),
    ...MASKS.map(([edit, name, about]): Action => ({ id: `mask.${edit}`, name: `Protection: ${name.toLowerCase()}`, group: "Protecting", words: `mask ${about.toLowerCase()}`, in: ["sculpt"], run: () => send({ type: "mask", edit }) })),
    { id: "smaller", name: "Smaller brush", group: "Shape brushes", in: ["sculpt"], run: () => setBrush((b) => ({ ...b, radius: clamp(b.radius / 1.15, 0.5, 60) })) },
    { id: "larger", name: "Larger brush", group: "Shape brushes", in: ["sculpt"], run: () => setBrush((b) => ({ ...b, radius: clamp(b.radius * 1.15, 0.5, 60) })) },
    { id: "remesh", name: "Remesh", group: "Triangles", words: "even detail", in: ["sculpt"], off: !!busy, run: () => send({ type: "remesh", triangles: detail }) },
    { id: "leaveSculpt", name: "Done sculpting", group: "Modes", words: "finish", in: ["sculpt"], run: () => send({ type: "leaveSculpt" }) },
  ];

  // The listener is set up once, so it reads the newest values from here.
  const keys = useRef<(e: KeyboardEvent) => void>(() => {});
  keys.current = (e) => {
    const at = e.target;
    // On a PC these keep the keyboard after they were used, but nothing is typed there.
    const noText = PC && ((at instanceof HTMLInputElement && ["range", "checkbox", "radio", "color"].includes(at.type)) || (at instanceof HTMLSelectElement && command(e)));
    // Their own keys still move them.
    const forIt = !command(e) && at instanceof HTMLInputElement && (at.type === "range" || at.type === "radio" ? /^(arrow|home|end|page)/i.test(e.key) || (at.type === "radio" && e.key === " ") : at.type === "checkbox" && e.key === " ");
    const typing = (!noText || forIt) && (at instanceof HTMLInputElement || at instanceof HTMLTextAreaElement || at instanceof HTMLSelectElement);
    if (ask || menu || document.querySelector("dialog[open]") || otherKey(e) || e.altKey) return;
    // The usual way to redo on a PC.
    const combo = PC && pressed(e) === "cmd+y" ? KEYS.redo : pressed(e);
    const action = combo && actions.find((a) => a.in.includes(where) && keyOf(a.id) === combo && (!typing || a.typing));
    if (action) {
      e.preventDefault();
      if (!action.off) action.run();
      return;
    }
    if (typing) return;
    if (plugin) return plugin.keys((command(e) ? "cmd+" : "") + e.key.toLowerCase(), e, state);
    if (command(e)) return;
    // These always do the same.
    const key = e.key.toLowerCase();
    const remove = key === "backspace" || key === "delete";
    if (sculpting) key === "escape" && send({ type: "leaveSculpt" });
    else if (sketch) {
      if (key === "escape" || key === "enter") draw({ do: key });
      else if (remove) draw({ do: "delete" });
    } else if (feature) {
      if (key === "escape") make({ do: "cancel" });
      else if (key === "enter" && feature.ready && !feature.problem) make({ do: "finish" });
    } else if (state.ruler.box && key === "enter" && e.target instanceof HTMLButtonElement) return;
    else if (state.ruler.box && (key === "escape" || key === "enter")) send({ type: "ruler", action: { do: key === "enter" ? "done" : "cancel" } });
    else if (remove) send({ type: "delete" });
    else if (key === "escape") send(state.mode === "select" ? { type: "select", ids: [], extend: false } : { type: "mode", mode: "select" });
  };
  useEffect(() => {
    const press = (e: KeyboardEvent) => keys.current(e);
    window.addEventListener("keydown", press);
    // From the Edit menu of the Mac. In a field it means the typed text.
    const stop = listen<"undo" | "redo">("edit", ({ payload }) => {
      const at = document.activeElement;
      if ((at instanceof HTMLInputElement && at.type !== "range") || at instanceof HTMLTextAreaElement) document.execCommand(payload);
      else send({ type: payload });
    });
    return () => {
      window.removeEventListener("keydown", press);
      void stop.then((f) => f());
    };
  }, []);

  const problems = state.steps.filter((s) => s.problem).length;
  // From the deepest selection to what counts for everything.
  const whole = (title: string, panel: ReactNode): Column => ({ key: `whole ${title}`, title, panel });
  const nothing: Column = { key: "picked", title: "Nothing selected", panel: <section><p className="hint first">{typeof plugin?.hint === "function" ? plugin.hint(state) : plugin?.hint}</p></section> };
  const pluginColumns = () => {
    const list = plugin!.columns({ state, catalog, onMenu });
    return (plugin!.hint && plugin!.beside && list.length === 1 ? [nothing, ...list] : list).map((c) => ({ ...c, key: `${plugin!.key} ${c.key}` }));
  };
  const columns: Column[] = sculpting
    ? [
        whole(
          "Sculpting",
          <SculptPanel state={state} detail={detail} setDetail={setDetail} />,
        ),
      ]
    : sketch
      ? [whole("Sketch", <SketchPanel state={state} sketch={sketch} color={color} />)]
      : plugin
        ? pluginColumns()
            : feature
              ? [whole("Feature", <FeaturePanel state={state} color={color} />)]
              : [
                ...(state.selection.length > 0
                    ? [
                        {
                          key: "picked",
                          title: state.selection.length === 1 ? "Selected body" : `${state.selection.length} bodies`,
                          panel: <Properties state={state} catalog={catalog} color={color} setColor={setColor} onSculpt={() => send({ type: "sculpt", triangles: detail })} onSavePart={() => setAsk({ kind: "part" })} onFilaments={() => setAsk({ kind: "filaments" })} />,
                        },
                      ]
                    : []),
                whole(
                  "Design",
                  <>
                    {state.mode === "plane" && state.hasMeshes && <MeshFace state={state} />}
                    {state.check && <PrintCheck check={state.check} />}
                    <Objects state={state} catalog={catalog} onMenu={onMenu} />
                    {state.selection.length === 0 && (
                      <Properties state={state} catalog={catalog} color={color} setColor={setColor} onSculpt={() => {}} onSavePart={() => {}} onFilaments={() => setAsk({ kind: "filaments" })} />
                    )}
                    <Parameters state={state} />
                  </>,
                ),
              ];
  return (
    <div className="app">
      <header>
        <button onClick={newDesign}>New</button>
        <button onClick={openDesign}>Open</button>
        <button onClick={() => void saveDesign()}>Save</button>
        <button title={`Add an STL, OBJ, 3MF or STEP file${hintKey("import")}`} onClick={() => void importShapes()}>Import</button>
        <span className="gap" />
        <button disabled={!state.canUndo} onClick={() => send({ type: "undo" })}>Undo</button>
        <button disabled={!state.canRedo} onClick={() => send({ type: "redo" })}>Redo</button>
        <span className="gap" />
        <div className="modes" role="group" aria-label="Mode">
          <button
            aria-pressed={building}
            onClick={toBuild}
          >
            Build
          </button>
          <button
            aria-pressed={!!sketch || state.mode === "sketch"}
            title={`Draw a new sketch${hintKey("sketch")}`}
            onClick={() => !sketch && send({ type: "mode", mode: state.mode === "sketch" ? "select" : "sketch" })}
          >
            Sketch
          </button>
          {modes.shown.map((p) => (
            <button key={p.key} aria-pressed={p === plugin} title={p.about} onClick={() => p !== plugin && p.open(ownStep(p.steps))}>
              {p.name}
            </button>
          ))}
          <button
            aria-pressed={sculpting}
            disabled={!sculpting && (state.selection.length !== 1 || !!sketch || !!feature)}
            title={sculpting ? "" : "Select one body to sculpt it"}
            onClick={() => !sculpting && send({ type: "sculpt", triangles: detail })}
          >
            Sculpt
          </button>
          {modes.more.length > 0 && (
            <button
              className="more"
              aria-haspopup="menu"
              title="More modes"
              onClick={(e) => {
                const r = e.currentTarget.getBoundingClientRect();
                setMenu({
                  x: r.left,
                  y: r.bottom + 4,
                  title: "More modes",
                  items: [...modes.more.map((p) => ({ label: p.name, run: () => p.open(ownStep(p.steps)) })), null, { label: "Choose what is in the bar", run: () => setAsk({ kind: "plugins" }) }],
                });
              }}
            >
              More
            </button>
          )}
        </div>
        <button className="icon" aria-label="Plugins" title="Plugins: choose the modes in the bar" onClick={() => setAsk({ kind: "plugins" })}>
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 5h3.200a1.800 1.800 0 113.600 0H13v3.200a1.800 1.800 0 100 3.600V14H3z" /></svg>
        </button>
        <button className="icon" aria-label="Find a command" title={`Find a command${hintKey("search")}`} onClick={() => setAsk({ kind: "search" })}>
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M7 2.500a4.500 4.500 0 100 9 4.500 4.500 0 000-9M10.500 10.500l3.500 3.500" /></svg>
        </button>
        <button className="icon" aria-label="Settings" title={`Settings${hintKey("settings")}`} onClick={() => setAsk({ kind: "settings" })}>
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2 4.500h6M12 4.500h2M10 2.500a2 2 0 100 4 2 2 0 000-4M2 11.500h2M8 11.500h6M6 9.500a2 2 0 100 4 2 2 0 000-4" /></svg>
        </button>
        <button className="spare" title={`Fit${hintKey("fit")}`} onClick={() => send({ type: "fit" })}>Fit</button>
        <button className="spare" onClick={() => send({ type: "resetView" })}>Reset view</button>
        <span className="space" />
        <button title={state.ai.on ? `AI apps on ${HERE} can use EKCAD` : "Let an AI app such as Claude work here"} onClick={() => setAsk({ kind: "ai" })}>{state.ai.on && <i className="beacon" data-busy={!!state.ai.working} />}AI</button>
        <button title={`STL, 3MF, GLB or STEP, with a check for printing${hintKey("export")}`} onClick={() => setAsk({ kind: "export" })}>Export</button>
        <button className="primary" onClick={() => void toBambu()}>Open in Bambu Studio</button>
      </header>

      {sculpting ? (
        <SculptTools state={state} catalog={catalog} brush={brush} set={(change) => setBrush((b) => ({ ...b, ...change }))} symmetry={symmetry} setSymmetry={setSymmetry} />
      ) : sketch ? (
        <SketchTools state={state} sketch={sketch} catalog={catalog} onImport={() => void importInto("sketch")} />
      ) : plugin ? (
        plugin.tools({ state, catalog, onMenu })
      ) : state.mode === "sketch" ? (
        <ChoosePlane state={state} />
      ) : (
        <Library state={state} catalog={catalog} color={color} />
      )}

      <div className="view" data-split={!!plugin?.beside && (plugin.after ? "after" : true)}>
        {plugin?.beside?.({ state, catalog, onMenu })}
        <Viewport />
        {sketch && <Overlay sketch={sketch} />}
        {plugin?.over?.({ state, catalog, onMenu })}
        {state.ruler.box && building && !feature && <RulerCard box={state.ruler.box} />}
        {!sketch && !plugin && state.mode !== "sketch" && (
          <div className="bar">
            {building && !feature && (
              <>
                <button aria-pressed={state.mode === "plane"} title={`Work on a face${hintKey("plane")}`} onClick={() => send({ type: "mode", mode: state.mode === "plane" ? "select" : "plane" })}>
                  {state.mode === "plane" ? "Click a flat face" : "Work plane"}
                </button>
                {state.customPlane && <button onClick={() => send({ type: "resetPlane" })}>Back to bed</button>}
                <button aria-pressed={state.mode === "measure"} title={`Lengths, areas, distances and angles${hintKey("measure")}`} onClick={() => send({ type: "mode", mode: state.mode === "measure" ? "select" : "measure" })}>Inspect</button>
                <button aria-pressed={state.ruler.on} title={`Shows how far something is from where it was, and lets you type the distance${hintKey("ruler")}`} onClick={() => switchRuler(!state.ruler.on)}>Ruler</button>
              </>
            )}
            <button aria-pressed={!!state.section} title={`Cut the view open${hintKey("section")}`} onClick={() => send({ type: "section", section: state.section ? null : { axis: 1, at: null, flip: true } })}>Look inside</button>
          </div>
        )}
        <div className="cards">
          <AiCard ai={state.ai} onOpen={() => setAsk({ kind: "ai" })} />
          {state.measured && <InspectCard measured={state.measured} />}
          {state.section && !sketch && !plugin && <SectionCard key={state.section.axis} section={state.section} />}
        </div>
        <ViewCube perspective={state.perspective} />
        {!sculpting && (
          <label className="snap" title="Whatever is moved or drawn snaps to steps of this size">
            Snap grid
            <select value={state.grid} onChange={(e) => send({ type: "grid", step: Number(e.target.value) })}>
              {(inches ? INCHES.map((n): [number, string] => [n && 25.4 / n, n ? `1/${n} in` : "Off"]) : GRIDS.map((g): [number, string] => [g, g ? `${g} mm` : "Off"])).map(([g, label]) => (
                <option key={g} value={g}>{label}</option>
              ))}
              {!(inches ? INCHES.map((n) => n && 25.4 / n) : GRIDS).includes(state.grid) && <option value={state.grid}>{length(state.grid)}</option>}
            </select>
          </label>
        )}
      </div>

      <Columns list={columns} fixed={!!plugin?.beside} reserve={plugin ? (plugin.beside || plugin.single ? undefined : `${plugin.key} picked`) : sculpting || sketch ? undefined : "picked"} />

      <Timeline state={state} busy={!!sketch || !!feature || !!plugin} onMenu={stepMenu} />

      <footer role="status">
        {state.warning ? (
          <>
            <span className="warning">{state.warning}</span>
            <button onClick={() => send({ type: "dismissWarning" })}>Dismiss</button>
          </>
        ) : busy ? (
          <span className="busy">
            {busy}… {state.progress !== null && `${Math.round(state.progress * 100)}% `}
            {waits && "The design is saved again after this. "}
            <button title={key("stop")} onClick={() => send({ type: "stop" })}>Stop</button>
          </span>
        ) : (
          <span>{state.notice ?? "Ready"}</span>
        )}
        <span className="space" />
        {problems > 0 && <span className="warning">{problems === 1 ? "1 step has a problem" : `${problems} steps have problems`}</span>}
        {sculpting && <span>{state.triangles.toLocaleString("en")} triangles</span>}
      </footer>

      {ask?.kind === "unsaved" && (
        <Dialog title={`Save changes to ${name}?`} onClose={() => setAsk(null)}>
          <p>Changes you do not save will be lost.</p>
          <div className="answers">
            <button onClick={() => (setAsk(null), ask.then(true))}>Do not save</button>
            <span className="space" />
            <button onClick={() => setAsk(null)}>Cancel</button>
            <button
              className="primary"
              onClick={() => {
                setAsk(null);
                const next = ask.then;
                afterSave.current = () => next(false);
                // It says nothing about what is done now.
                if (state.warning) send({ type: "dismissWarning" });
                // Finish sculpting first: a design saved halfway still counts as edited.
                if (sculpting) send({ type: "leaveSculpt" });
                if (sketch || feature) make({ do: "finish" });
                void saveDesign().then((ok) => ok || (afterSave.current = null));
              }}
            >
              Save
            </button>
          </div>
        </Dialog>
      )}
      {ask?.kind === "part" && <PartDialog onClose={() => setAsk(null)} />}
      {ask?.kind === "export" && <ExportDialog state={state} name={name} onClose={() => setAsk(null)} />}
      {ask?.kind === "filaments" && <FilamentDialog filaments={state.filaments} onClose={() => setAsk(null)} />}
      {ask?.kind === "search" && <Search actions={actions.filter((a) => a.everywhere || a.in.includes(where))} onClose={() => setAsk(null)} />}
      {ask?.kind === "shortcuts" && <Shortcuts actions={actions} onClose={() => setAsk(null)} />}
      {ask?.kind === "settings" && (
        <Dialog title="Settings" onClose={() => setAsk(null)}>
          <h3>Units</h3>
          <Units />
          <h3>Printer</h3>
          <Printer />
          <div className="actions">
            <button onClick={() => setAsk({ kind: "shortcuts" })}>Shortcuts</button>
            <button onClick={() => setAsk({ kind: "filaments" })}>Filaments</button>
            <button onClick={() => setAsk({ kind: "plugins" })}>Plugins</button>
            <button onClick={() => setAsk({ kind: "licenses" })}>License</button>
          </div>
          <div className="answers">
            <span className="space" />
            <button className="primary" onClick={() => setAsk(null)}>Done</button>
          </div>
        </Dialog>
      )}
      {ask?.kind === "ai" && <AiDialog ai={state.ai} onClose={() => setAsk(null)} />}
      {state.ai.question && <AiQuestionGate key={state.ai.question.id} question={state.ai.question} />}
      {ask?.kind === "licenses" && <LicenseDialog onClose={() => setAsk(null)} />}
      {ask?.kind === "plugins" && <PluginDialog state={state} onClose={() => setAsk(null)} />}
      {menu && <Menu {...menu} {...(menu.items.length > 0 ? {} : menuItems())} onClose={() => setMenu(null)} />}
    </div>
  );
}

const CORE = [
  ["Build", "Shapes, features, patterns and groups"],
  ["Sketch", "Drawings that become solids"],
  ["Sculpt", "Shaping a body with brushes"],
];

/** Which modes there are. The three core ones always stay. */
function PluginDialog({ state, onClose }: { state: State; onClose: () => void }) {
  const off = usePluginsOff();
  const { all } = useModes();
  const { pinned, free } = usePins();
  const stepsOf = (kinds: string[]) => {
    const own = state.steps.filter((s) => kinds.includes(s.kind)).length;
    return own > 0 && `. ${own === 1 ? "1 step" : `${own} steps`} in this design`;
  };
  return (
    <Dialog title="Plugins" onClose={onClose}>
      <ul className="plugins">
        {CORE.map(([name, about]) => (
          <li key={name}>
            <span>{name}<small>{about}</small></span>
            <em>Always in the bar</em>
          </li>
        ))}
        {all.map((p, i) => {
          const on = !off.includes(p.key);
          return (
            <li key={p.key}>
              <label>
                <input
                  type="checkbox"
                  checked={on}
                  onChange={(e) => {
                    if (!e.target.checked && p.isOpen(state)) p.close();
                    switchPlugin(p.key, e.target.checked);
                  }}
                />
                <span>{p.name}<small>{p.about}{stepsOf(p.steps)}</small></span>
              </label>
              <button
                aria-pressed={pinned(p)}
                disabled={!on || (!pinned(p) && !free)}
                title={!on ? "Switch it on first" : pinned(p) ? "Move it behind More" : free ? "Give it a place in the bar" : "Both places are taken. Unpin another one first."}
                onClick={() => pin(p.key, !pinned(p))}
              >
                {pinned(p) ? "Pinned" : "Pin"}
              </button>
              <span className="order">
                <button aria-label={`Move ${p.name} up`} disabled={i === 0} onClick={() => shift(p.key, -1)}>↑</button>
                <button aria-label={`Move ${p.name} down`} disabled={i === all.length - 1} onClick={() => shift(p.key, 1)}>↓</button>
              </span>
            </li>
          );
        })}
        {ADDONS.map((a) => (
          <li key={a.key}>
            <label>
              <input type="checkbox" checked={!off.includes(a.key)} onChange={(e) => switchPlugin(a.key, e.target.checked)} />
              <span>{a.name}<small>{a.about}{stepsOf(a.steps)}</small></span>
            </label>
            <em>In Build and Sketch</em>
          </li>
        ))}
      </ul>
      <p>The bar has {PLACES} places for pinned plugins, in this order. The others are behind More.</p>
      <p>A design keeps everything in it when a plugin is off. Editing a step of a plugin switches that plugin on again.</p>
      <div className="answers">
        <span className="space" />
        <button className="primary" onClick={onClose}>Done</button>
      </div>
    </Dialog>
  );
}

/** Whose EKCAD is, and the licenses of everything in it. */
function LicenseDialog({ onClose }: { onClose: () => void }) {
  const [all, setAll] = useState<[string, string][]>([]);
  const [at, setAt] = useState(0);
  useEffect(() => void licenses().then(setAll), []);
  return (
    <Dialog title="License" wide onClose={onClose}>
      <p>
        EKCAD is copyright 2026 Edward Wong and EKLAB, who own it. It is free for personal and other noncommercial use. Business use needs written approval from EKLAB or Edward Wong.
      </p>
      <p>It makes solids with Open CASCADE Technology, which is under the LGPL 2.1. You may use EKCAD with a changed version of it.</p>
      <label className="choice">
        Full text
        <select value={at} onChange={(e) => setAt(Number(e.target.value))}>
          {all.map(([name], i) => <option key={name} value={i}>{name}</option>)}
        </select>
      </label>
      <pre className="license" key={at} tabIndex={0} aria-label={all[at]?.[0]}>{all[at]?.[1]}</pre>
      <div className="answers">
        <span className="space" />
        <button className="primary" onClick={onClose}>Done</button>
      </div>
    </Dialog>
  );
}

function PartDialog({ onClose }: { onClose: () => void }) {
  const [name, setName] = useState("");
  return (
    <Dialog title="Save as part" onClose={onClose}>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          send({ type: "savePart", name });
          onClose();
        }}
      >
        <input type="text" aria-label="Part name" placeholder="Part name" value={name} onChange={(e) => setName(e.target.value)} />
        <div className="answers">
          <span className="space" />
          <button type="button" onClick={onClose}>Cancel</button>
          <button className="primary" disabled={name.trim() === ""}>Save</button>
        </div>
      </form>
    </Dialog>
  );
}

