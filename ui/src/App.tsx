import { getCurrentWindow } from "@tauri-apps/api/window";
import { open, save } from "@tauri-apps/plugin-dialog";
import { useEffect, useRef, useState } from "react";
import { type Command, draw, gestureFor, make, mech, send, sign as edit, type State, useCatalog, useEngine } from "./engine";
import { clamp, Dialog, Slider, Swatches } from "./fields";
import { Library, Objects, Properties, Timeline } from "./Panels";
import { ChoosePlane, FeaturePanel, Overlay, SketchPanel, SketchTools, TOOL_KEYS } from "./Sketch";
import { DRAWINGS, PICTURES, SignPanel, SignTools, wholeArt } from "./Sign";
import { FlatView } from "./FlatView";
import { BenchView, type MechTool } from "./BenchView";
import { MechPanel, MechTools } from "./Mechanism";
import { Viewport } from "./Viewport";

const TOOLS = ["draw", "smooth", "grab", "inflate", "flatten", "pinch", "crease", "paint"];
const DETAIL = [
  { label: "Low", triangles: 100_000 },
  { label: "Medium", triangles: 500_000 },
  { label: "High", triangles: 1_000_000 },
  { label: "Very high", triangles: 2_000_000 },
];
const GRIDS = [0, 0.1, 0.5, 1, 2, 5, 10];
const FILTERS = [{ name: "EKCAD design", extensions: ["ekcad"] }];
const title = (path: string | null) => path?.split("/").pop()?.replace(/\.ekcad$/, "") ?? "Untitled";

export function App() {
  const [state, failure] = useEngine();
  const catalog = useCatalog();
  if (failure) return <p className="failure" role="alert">{failure}</p>;
  return state && catalog ? <Main state={state} catalog={catalog} /> : null;
}

type Ask = { kind: "unsaved"; then: () => void } | { kind: "part" } | null;

function Main({ state, catalog }: { state: State; catalog: NonNullable<ReturnType<typeof useCatalog>> }) {
  const [brush, setBrush] = useState({ tool: "draw", radius: 6, strength: 0.5, color: 1 });
  const [symmetry, setSymmetry] = useState<Symmetry>({ mirror: [false, false, false], turns: 1, axis: 2, center: "middle" });
  const [detail, setDetail] = useState(500_000);
  const [color, setColor] = useState(0);
  const [ask, setAsk] = useState<Ask>(null);
  // Runs once the design has been saved.
  const afterSave = useRef<(() => void) | null>(null);
  const [tool, setTool] = useState<MechTool>("edit");
  const [teeth, setTeeth] = useState(20);
  const { sculpting, busy, sketch, feature, sign, mechanism } = state;
  const building = !sculpting && !sketch && !sign && !mechanism && state.mode !== "sketch";
  const name = title(state.path);

  useEffect(() => {
    if (sculpting) send({ type: "brush", ...brush });
  }, [brush, sculpting]);
  useEffect(() => {
    if (sculpting) send({ type: "sculptSymmetry", ...symmetry });
  }, [symmetry, sculpting]);
  useEffect(() => void getCurrentWindow().setTitle(`${name}${state.unsaved ? " (edited)" : ""}`), [name, state.unsaved]);
  useEffect(() => {
    if (state.warning) afterSave.current = null;
    else if (!state.unsaved && !busy && afterSave.current) {
      const next = afterSave.current;
      afterSave.current = null;
      next();
    }
  }, [state]);

  async function saveDesign(as = false) {
    const path = (!as && state.path) || (await save({ defaultPath: `${name}.ekcad`, filters: FILTERS }));
    if (path) send({ type: "save", path });
    return !!path;
  }
  const guarded = (then: () => void) => (state.unsaved && (state.steps.length > 0 || state.path) ? setAsk({ kind: "unsaved", then }) : then());
  const newDesign = () => guarded(() => send({ type: "new" }));
  const openDesign = () =>
    guarded(async () => {
      const path = await open({ filters: FILTERS });
      if (path) send({ type: "open", path });
    });
  async function exportAs(kind: "stl" | "3mf", inBambu: boolean) {
    const path = await save({ defaultPath: `${name}.${kind}`, filters: [{ name: kind.toUpperCase(), extensions: [kind] }] });
    if (path) send({ type: "export", path, open: inBambu, selected: false });
  }

  async function importInto(what: "sketch" | "sign") {
    const extensions = what === "sign" ? [...DRAWINGS, ...PICTURES] : DRAWINGS;
    const path = await open({ filters: [{ name: "Drawings", extensions }] });
    if (path) what === "sign" ? edit({ do: "import", path }) : draw({ do: "import", path });
  }

  // The listener is set up once, so it reads the newest values from here.
  const keys = useRef<(e: KeyboardEvent) => void>(() => {});
  keys.current = (e) => {
    const typing = e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLSelectElement;
    const key = e.key.toLowerCase();
    if (ask) return;
    if (e.metaKey) {
      const run = (f: () => void) => (e.preventDefault(), f());
      if (key === "s") run(() => {
        // Finish the field being edited, so its value is saved too.
        (document.activeElement as HTMLElement | null)?.blur();
        void saveDesign(e.shiftKey);
      });
      else if (key === "o") run(openDesign);
      else if (key === "n") run(newDesign);
      else if (typing) return;
      else if (key === "z") run(() => send({ type: e.shiftKey ? "redo" : "undo" }));
      else if (sketch && (key === "c" || key === "x" || key === "v")) run(() => draw({ do: key === "c" ? "copy" : key === "x" ? "cut" : "paste" }));
      else if (sign) {
        const art = wholeArt(sign);
        if (key === "a") run(() => edit({ do: "pickAll" }));
        else if (key === "d" && art) run(() => edit({ do: "copyArt", art: art.id }));
      } else if (sculpting || sketch || feature || mechanism) return;
      else if (key === "c" || key === "x" || key === "v") run(() => send({ type: key === "c" ? "copy" : key === "x" ? "cut" : "paste" }));
      else if (key === "a") run(() => send({ type: "selectAll" }));
      else if (key === "d") run(() => send({ type: "duplicate" }));
      else if (key === "g") run(() => send(e.shiftKey ? { type: "ungroup" } : { type: "combine", kind: "group" }));
      return;
    }
    if (typing || e.ctrlKey || e.altKey) return;
    if (key === "f") return send({ type: "fit" });
    if (sculpting) {
      if (key === "[" || key === "]") setBrush((b) => ({ ...b, radius: clamp(b.radius * (key === "]" ? 1.15 : 1 / 1.15), 0.5, 30) }));
      else if (key === "escape") send({ type: "leaveSculpt" });
      else if (TOOLS[Number(key) - 1]) setBrush((b) => ({ ...b, tool: TOOLS[Number(key) - 1] }));
      return;
    }
    if (sketch) {
      if (key === "escape") draw({ do: "escape" });
      else if (key === "enter") draw({ do: "enter" });
      else if (key === "backspace" || key === "delete") draw({ do: "delete" });
      else if (key === "x") draw({ do: "construction" });
      else if (TOOL_KEYS[key]) draw({ do: "tool", tool: TOOL_KEYS[key] });
      return;
    }
    if (sign) {
      const art = wholeArt(sign);
      const by = { arrowleft: [-1, 0], arrowright: [1, 0], arrowup: [0, 1], arrowdown: [0, -1] }[key];
      if (key === "escape") sign.picked.length > 0 ? edit({ do: "pick", spots: [], extend: false }) : edit({ do: "close" });
      else if ((key === "backspace" || key === "delete") && art) edit({ do: "removeArt", art: art.id });
      else if (by && art) {
        e.preventDefault();
        const step = e.shiftKey ? 5 : 0.5;
        edit({ do: "setArt", art: art.id, at: [art.at[0] + by[0] * step, art.at[1] + by[1] * step] }, gestureFor(`nudge ${art.id}`));
      }
      return;
    }
    if (mechanism) {
      const tools: Record<string, MechTool> = { v: "edit", m: "move", b: "bar", p: "pivot", g: "gear" };
      if (key === " ") {
        // On a button, Space presses that button.
        if (e.target instanceof HTMLButtonElement) return;
        e.preventDefault();
        mech({ do: "play", on: !mechanism.playing });
      } else if (tools[key]) setTool(tools[key]);
      else if (key === "escape") {
        if (tool !== "edit") setTool("edit");
        else if (mechanism.picked.length > 0 || mechanism.plane !== null) mech({ do: "pick", parts: [], plane: null, extend: false });
        else mech({ do: "close" });
      } else if ((key === "backspace" || key === "delete") && mechanism.picked.length > 0) mech({ do: "remove", parts: mechanism.picked });
      else if ((key === "arrowleft" || key === "arrowright") && !(e.target instanceof HTMLInputElement) && !mechanism.playing) {
        e.preventDefault();
        mech({ do: "seek", time: mechanism.time + (key === "arrowleft" ? -1 : 1) * (mechanism.end / (e.shiftKey ? 24 : 120)) });
      }
      return;
    }
    if (feature) {
      if (key === "escape") make({ do: "cancel" });
      else if (key === "enter" && feature.ready && !feature.problem) make({ do: "finish" });
      return;
    }
    const simple: Record<string, Command> = {
      backspace: { type: "delete" },
      delete: { type: "delete" },
      d: { type: "drop" },
      w: { type: "mode", mode: "plane" },
      s: { type: "mode", mode: "sketch" },
      escape: state.mode === "select" ? { type: "select", ids: [], extend: false } : { type: "mode", mode: "select" },
    };
    if (simple[key]) send(simple[key]);
    else if (key === "h" && state.selection.length > 0) send({ type: "setFlag", ids: state.selection, flag: "hidden", on: true });
  };
  useEffect(() => {
    const listen = (e: KeyboardEvent) => keys.current(e);
    window.addEventListener("keydown", listen);
    return () => window.removeEventListener("keydown", listen);
  }, []);

  const problems = state.steps.filter((s) => s.problem).length;
  return (
    <div className="app">
      <header>
        <button onClick={newDesign}>New</button>
        <button onClick={openDesign}>Open</button>
        <button onClick={() => void saveDesign()}>Save</button>
        <span className="gap" />
        <button disabled={!state.canUndo} onClick={() => send({ type: "undo" })}>Undo</button>
        <button disabled={!state.canRedo} onClick={() => send({ type: "redo" })}>Redo</button>
        <span className="gap" />
        <div className="modes" role="group" aria-label="Mode">
          <button
            aria-pressed={building}
            onClick={() => {
              if (sculpting) send({ type: "leaveSculpt" });
              else if (sketch) make({ do: "finish" });
              else if (sign) edit({ do: "close" });
              else if (mechanism) mech({ do: "close" });
              else if (!building) send({ type: "mode", mode: "select" });
            }}
          >
            Build
          </button>
          <button
            aria-pressed={!!sketch || state.mode === "sketch"}
            title="Draw a new sketch (S)"
            onClick={() => !sketch && send({ type: "mode", mode: state.mode === "sketch" ? "select" : "sketch" })}
          >
            Sketch
          </button>
          <button
            aria-pressed={!!mechanism}
            title="Linkages and gears that move"
            onClick={() => {
              if (mechanism) return;
              setTool("edit");
              mech({ do: "open", step: state.selection.length === 1 && state.details?.madeBy === "mechanism" ? state.selection[0][0] : null });
            }}
          >
            Mechanism
          </button>
          <button
            aria-pressed={!!sign}
            title="Signs, name plates and badges with a height and color for each segment"
            onClick={() => !sign && edit({ do: "open", step: state.selection.length === 1 && state.details?.madeBy === "sign" ? state.selection[0][0] : null })}
          >
            Sign
          </button>
          <button
            aria-pressed={sculpting}
            disabled={!sculpting && (state.selection.length !== 1 || !!sketch || !!feature)}
            title={sculpting ? "" : "Select one body to sculpt it"}
            onClick={() => !sculpting && send({ type: "sculpt", triangles: detail })}
          >
            Sculpt
          </button>
        </div>
        <button title="Fit (F)" onClick={() => send({ type: "fit" })}>Fit</button>
        <button onClick={() => send({ type: "resetView" })}>Reset view</button>
        <span className="space" />
        <button onClick={() => exportAs("stl", false)}>Export STL</button>
        <button onClick={() => exportAs("3mf", false)}>Export 3MF</button>
        <button className="primary" onClick={() => exportAs("3mf", true)}>Open in Bambu Studio</button>
      </header>

      {sculpting ? (
        <aside className="library" aria-label="Brushes">
          <section>
            <h2>Brush</h2>
            <div className="actions">
              {TOOLS.map((t, i) => (
                <button key={t} aria-pressed={brush.tool === t} title={`Key ${i + 1}`} onClick={() => setBrush({ ...brush, tool: t })}>
                  {t[0].toUpperCase() + t.slice(1)}
                </button>
              ))}
            </div>
            <Slider label="Size" unit="mm" min={0.5} max={30} step={0.5} value={brush.radius} onChange={(radius) => setBrush({ ...brush, radius })} />
            {brush.tool === "paint" ? (
              <Swatches label="Paint color" colors={catalog.colors} value={brush.color} onChange={(c) => setBrush({ ...brush, color: c })} />
            ) : (
              <Slider label="Strength" unit="%" min={0} max={100} step={1} value={Math.round(brush.strength * 100)} onChange={(s) => setBrush({ ...brush, strength: s / 100 })} />
            )}
            <p className="hint">Hold Shift to smooth, Option to push in. Drag empty space or right-drag to turn the view.</p>
          </section>
          <SculptSymmetry value={symmetry} planes={state.planes} onChange={setSymmetry} />
        </aside>
      ) : sketch ? (
        <SketchTools sketch={sketch} catalog={catalog} onImport={() => void importInto("sketch")} />
      ) : sign ? (
        <SignTools state={state} sign={sign} catalog={catalog} onImport={() => void importInto("sign")} />
      ) : mechanism ? (
        <MechTools m={mechanism} tool={tool} setTool={setTool} teeth={teeth} setTeeth={setTeeth} />
      ) : state.mode === "sketch" ? (
        <ChoosePlane state={state} />
      ) : (
        <Library state={state} catalog={catalog} color={color} />
      )}

      <div className="view" data-split={!!sign || !!mechanism}>
        {sign && <FlatView sign={sign} colors={catalog.colors} />}
        {mechanism && <BenchView m={mechanism} tool={tool} setTool={setTool} teeth={teeth} colors={catalog.colors} />}
        <Viewport />
        {sketch && <Overlay sketch={sketch} />}
        {!sculpting && !sign && !mechanism && (
          <div className="bar">
            {building && !feature && <button aria-pressed={state.mode === "plane"} title="Work on a face (W)" onClick={() => send({ type: "mode", mode: state.mode === "plane" ? "select" : "plane" })}>
              {state.mode === "plane" ? "Click a flat face" : "Work plane"}
            </button>}
            {building && !feature && state.customPlane && <button onClick={() => send({ type: "resetPlane" })}>Back to bed</button>}
            <label>
              Grid{" "}
              <select value={state.grid} onChange={(e) => send({ type: "grid", step: Number(e.target.value) })}>
                {GRIDS.map((g) => (
                  <option key={g} value={g}>{g === 0 ? "Off" : `${g} mm`}</option>
                ))}
              </select>
            </label>
          </div>
        )}
      </div>

      <aside className="side" aria-label="Properties">
        {sculpting ? (
          <section>
            <h2>Detail</h2>
            <Detail value={detail} onChange={setDetail} />
            <button className="wide" disabled={!!busy} onClick={() => send({ type: "remesh", triangles: detail })}>Remesh</button>
            <p className="hint">Remeshing evens out the triangles and joins parts that overlap.</p>
            <button className="wide" disabled={!!busy} onClick={() => send({ type: "speedTest" })}>Run speed test</button>
            <button className="primary wide" onClick={() => send({ type: "leaveSculpt" })}>Done sculpting</button>
          </section>
        ) : sketch ? (
          <SketchPanel state={state} sketch={sketch} color={color} />
        ) : sign ? (
          <SignPanel sign={sign} catalog={catalog} />
        ) : mechanism ? (
          <MechPanel m={mechanism} catalog={catalog} />
        ) : feature ? (
          <FeaturePanel state={state} />
        ) : (
          <>
            <Objects state={state} catalog={catalog} />
            <Properties
              state={state}
              catalog={catalog}
              color={color}
              setColor={setColor}
              onSculpt={() => send({ type: "sculpt", triangles: detail })}
              onSavePart={() => setAsk({ kind: "part" })}
            />
          </>
        )}
      </aside>

      <Timeline state={state} />

      <footer role="status">
        {state.warning ? (
          <>
            <span className="warning">{state.warning}</span>
            <button onClick={() => send({ type: "dismissWarning" })}>Dismiss</button>
          </>
        ) : busy ? (
          <span className="busy">{busy}…</span>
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
            <button onClick={() => (setAsk(null), ask.then())}>Do not save</button>
            <span className="space" />
            <button onClick={() => setAsk(null)}>Cancel</button>
            <button
              className="primary"
              onClick={() => {
                setAsk(null);
                afterSave.current = ask.then;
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
    </div>
  );
}

type Symmetry = { mirror: [boolean, boolean, boolean]; turns: number; axis: number; center: string };
const AXES = ["X", "Y", "Z"];
const SIDES = ["left and right", "front and back", "top and bottom"];

/** Repeats every brush touch on the other side, around an axis, or both. */
function SculptSymmetry({ value, planes, onChange }: { value: Symmetry; planes: State["planes"]; onChange: (s: Symmetry) => void }) {
  const gone = value.center.startsWith("plane:") && !planes.some((p) => `plane:${p.id}` === value.center);
  useEffect(() => {
    if (gone) onChange({ ...value, center: "middle" });
  }, [gone]);
  return (
    <section>
      <h2>Symmetry</h2>
      <p className="label">Mirror along</p>
      <div className="triple" role="group" aria-label="Mirror along">
        {AXES.map((a, i) => (
          <button
            key={a}
            aria-pressed={value.mirror[i]}
            title={`Sculpt ${SIDES[i]} at the same time`}
            onClick={() => onChange({ ...value, mirror: value.mirror.map((m, k) => (k === i ? !m : m)) as Symmetry["mirror"] })}
          >
            {a}
          </button>
        ))}
      </div>
      <Slider label="Repeat around" unit={value.turns === 1 ? "(off)" : "times"} min={1} max={32} step={1} value={value.turns} onChange={(turns) => onChange({ ...value, turns })} />
      {value.turns > 1 && (
        <div className="triple" role="group" aria-label="Turn around">
          {AXES.map((a, i) => (
            <button key={a} aria-pressed={value.axis === i} title={`Turn around ${a}`} onClick={() => onChange({ ...value, axis: i })}>{a}</button>
          ))}
        </div>
      )}
      <p className="label">Center</p>
      <select
        aria-label="Center of the symmetry"
        value={value.center}
        onChange={(e) => {
          const center = e.target.value;
          // A plane is usually chosen to mirror across it.
          const none = value.turns === 1 && !value.mirror.some((m) => m);
          onChange({ ...value, center, mirror: none && center.startsWith("plane:") ? [false, false, true] : value.mirror });
        }}
      >
        <option value="middle">Middle of the body</option>
        <option value="origin">Origin</option>
        {planes.map((p) => (
          <option key={p.id} value={`plane:${p.id}`}>{p.name}</option>
        ))}
      </select>
      <p className="hint">
        {value.center.startsWith("plane:") ? "Z mirrors across the plane itself, X and Y at right angles to it." : "Combine several at once. For a mirror at an angle, make a work plane first and choose it here."}
      </p>
    </section>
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

function Detail({ value, onChange }: { value: number; onChange: (v: number) => void }) {
  return (
    <div className="actions">
      {DETAIL.map((d) => (
        <button key={d.label} aria-pressed={value === d.triangles} onClick={() => onChange(d.triangles)}>
          {d.label}
          <small>{d.triangles >= 1e6 ? `${d.triangles / 1e6} million` : `${d.triangles / 1e3} thousand`}</small>
        </button>
      ))}
    </div>
  );
}
