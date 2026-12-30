import { PC, asRight, command } from "./system";
import { type PointerEvent, type ReactNode, useEffect, useRef, useState } from "react";
import { type BodyId, type Catalog, type Cut, type Row, same, send, showParts, type State, type StepRow, type What } from "./engine";
import { clamp, Icon, NumberField, Swatches, TextField } from "./fields";
import { Amounts, ImportInfo, LineUp } from "./Finish";
import { ObjectPanel } from "./Object";
import { PairPanel } from "./Pair";
import { ColorDepth, SculptInfo } from "./Sculpt";
import { hintKey, sizes } from "./settings";
import { AddonButtons, canEdit, FeatureButtons } from "./Sketch";

type Props = { state: State; catalog: Catalog };

/** Where a pointer is inside the 3D view, or null outside it. */
function inView(e: PointerEvent): [number, number] | null {
  const r = document.querySelector("main")!.getBoundingClientRect();
  const inside = e.clientX >= r.left && e.clientX < r.right && e.clientY >= r.top && e.clientY < r.bottom;
  return inside ? [e.clientX - r.left, e.clientY - r.top] : null;
}

/** Shapes and saved parts. Drag one into the view, or click to add it. */
export function Library({ state, catalog, color }: Props & { color: number }) {
  return (
    <aside className="library" aria-label="Library">
      <section>
        <h2>Shapes</h2>
        <div className="tiles">
          {catalog.shapes.map(([kind, name]) => (
            <Tile key={kind} what={{ shape: kind }} icon={kind} name={name} color={color} />
          ))}
        </div>
        <p className="hint">Drag into the view, or click to add.</p>
      </section>
      <section>
        <h2>Made to size</h2>
        <div className="tiles two">
          {catalog.objects.filter((o) => o[3] === "build").map(([key, name]) => (
            <Tile key={key} what={{ object: key }} icon={`object-${key}`} name={name} color={color} />
          ))}
        </div>
      </section>
      <section>
        <h2>Gear pairs</h2>
        <div className="tiles">
          <Tile what={{ pair: "bevel" }} icon="bevel" name="Bevel" color={color} />
          <Tile what={{ pair: "worm" }} icon="worm" name="Worm" color={color} />
        </div>
        <p className="hint">For shafts at an angle. Other gears are in Mechanism.</p>
      </section>
      <section>
        <h2>From sketches</h2>
        <FeatureButtons kinds={["extrude", "revolve", "sweep", "loft"]} color={color} />
      </section>
      <AddonButtons color={color} />
      <section>
        <h2>Edges and faces</h2>
        <FeatureButtons kinds={["fillet", "chamfer", "shell"]} color={color} />
      </section>
      <section>
        <h2>Mirror and patterns</h2>
        <FeatureButtons kinds={["mirror", "circular", "row", "path"]} color={color} />
      </section>
      <section>
        <h2>Work planes</h2>
        <FeatureButtons kinds={["plane"]} color={color} />
        <p className="hint">Offset or tilted. Shapes drop on it, sketches start on it, and bodies snap to it.</p>
      </section>
      <section>
        <h2>My parts</h2>
        {state.library.length === 0 ? (
          <p className="hint">Select a body and choose Save as part to keep it here.</p>
        ) : (
          <>
            <div className="tiles">
              {state.library.map((name) => (
                <Tile key={name} what={{ part: name }} icon="part" name={name} color={color} />
              ))}
            </div>
            <button className="wide" onClick={showParts}>{PC ? "Show in Explorer" : "Show in Finder"}</button>
          </>
        )}
      </section>
    </aside>
  );
}

function Tile({ what, icon, name, color }: { what: What; icon: string; name: string; color: number }) {
  const [start, setStart] = useState<[number, number] | null>(null);
  // Stays set until the next press, because a click follows every drop.
  const dragged = useRef(false);
  return (
    <button
      className="tile"
      title={name}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        dragged.current = false;
        setStart([e.clientX, e.clientY]);
      }}
      onPointerMove={(e) => {
        if (!start) return;
        if (Math.hypot(e.clientX - start[0], e.clientY - start[1]) > 4) dragged.current = true;
        if (dragged.current) send({ type: "ghost", at: inView(e) });
      }}
      onPointerUp={(e) => {
        const at = inView(e);
        if (start && dragged.current && at) send({ type: "add", what, at, color });
        else if (dragged.current) send({ type: "ghost", at: null });
        setStart(null);
      }}
      onPointerCancel={() => {
        send({ type: "ghost", at: null });
        setStart(null);
      }}
      onClick={() => !dragged.current && send({ type: "add", what, at: null, color })}
    >
      <Icon name={icon} />
      <span>{name}</span>
    </button>
  );
}

type OnMenu = (x: number, y: number) => void;

export function Objects({ state, catalog, onMenu }: Props & { onMenu: OnMenu }) {
  return (
    <section className="objects">
      <h2>
        Objects
        {state.bodies.length > 1 && <button title={`Select all${hintKey("selectAll")}`} onClick={() => send({ type: "selectAll" })}>Select all</button>}
      </h2>
      {state.bodies.length === 0 && state.sketches.length === 0 && state.planes.length === 0 && <p className="hint">Nothing here yet. Drag a shape into the view.</p>}
      <ul>
        {state.bodies.map((b) => (
          <Body key={b.id.join()} row={b} state={state} catalog={catalog} onMenu={onMenu} />
        ))}
        {state.sketches.map((s) => (
          <SketchItem key={s.id} sketch={s} />
        ))}
        {state.planes.map((p) => (
          <PlaneItem key={p.id} plane={p} used={state.plane === p.id} />
        ))}
      </ul>
    </section>
  );
}

function SketchItem({ sketch }: { sketch: State["sketches"][number] }) {
  const [naming, setNaming] = useState(false);
  return (
    <li>
      <div className="row" data-hidden={sketch.hidden}>
        <span className="fold" />
        <span className="mark"><Icon name={sketch.kind} /></span>
        {naming ? (
          <Rename name={sketch.name} onChange={(name) => send({ type: "setSketch", step: sketch.id, name, hidden: null })} onDone={() => setNaming(false)} />
        ) : (
          <button className="name" title="Double-click to rename" onDoubleClick={() => setNaming(true)}>{sketch.name}</button>
        )}
        <button className="edit" title={sketch.kind === "sketch" ? "Edit this sketch" : "Edit this pattern"} onClick={() => send({ type: "editStep", step: sketch.id })}>Edit</button>
        <Eye hidden={sketch.hidden} onClick={() => send({ type: "setSketch", step: sketch.id, name: null, hidden: !sketch.hidden })} />
      </div>
    </li>
  );
}

function PlaneItem({ plane, used }: { plane: State["planes"][number]; used: boolean }) {
  const [naming, setNaming] = useState(false);
  return (
    <li>
      <div className="row" data-hidden={plane.hidden} data-selected={used}>
        <span className="fold" />
        <span className="mark"><Icon name="plane" /></span>
        {naming ? (
          <Rename name={plane.name} onChange={(name) => send({ type: "setSketch", step: plane.id, name, hidden: null })} onDone={() => setNaming(false)} />
        ) : (
          <button
            className="name"
            aria-pressed={used}
            title="Click to work on it, double-click to rename"
            onClick={() => send(used ? { type: "resetPlane" } : { type: "usePlane", step: plane.id })}
            onDoubleClick={() => setNaming(true)}
          >
            {plane.name}
          </button>
        )}
        <button className="edit" title="Draw on this plane" onClick={() => send({ type: "startSketch", on: `plane:${plane.id}` })}>Draw</button>
        <button className="edit" title="Change the offset or the angle" onClick={() => send({ type: "editStep", step: plane.id })}>Edit</button>
        <Eye hidden={plane.hidden} onClick={() => send({ type: "setSketch", step: plane.id, name: null, hidden: !plane.hidden })} />
      </div>
    </li>
  );
}

function Eye({ hidden, onClick }: { hidden: boolean; onClick: () => void }) {
  return (
    <button className="flag" aria-pressed={hidden} title={hidden ? "Show" : "Hide"} onClick={onClick}>
      <svg viewBox="0 0 16 16" aria-hidden="true"><path d={"M1.500 8c3-5 10-5 13 0-3 5-10 5-13 0M8 6.200a1.800 1.800 0 100 3.600 1.800 1.800 0 000-3.600" + (hidden ? "M3 13L13 3" : "")} /></svg>
    </button>
  );
}

function Body({ row, state, catalog, onMenu }: { row: Row; onMenu: OnMenu } & Props) {
  const [open, setOpen] = useState(false);
  const [naming, setNaming] = useState(false);
  const selected = state.selection.some((s) => same(s, row.id));
  const flag = (name: "hidden" | "locked", on: boolean) => send({ type: "setFlag", ids: [row.id], flag: name, on });
  return (
    <li>
      <div
        className="row"
        data-selected={selected}
        data-hidden={row.hidden}
        onContextMenu={(e) => {
          e.preventDefault();
          if (state.feature) return;
          if (!selected) send({ type: "select", ids: [row.id], extend: false });
          onMenu(e.clientX, e.clientY);
        }}
      >
        <button
          className="fold"
          aria-label={open ? "Hide members" : "Show members"}
          aria-expanded={open}
          disabled={row.children.length === 0}
          onClick={() => setOpen(!open)}
        >
          {row.children.length === 0 ? "" : open ? "▾" : "▸"}
        </button>
        <i
          className={row.hole ? "dot striped" : "dot"}
          style={{ background: row.hole ? undefined : row.color === null ? "linear-gradient(135deg, #d63e34, #f0b428, #3a78d6)" : catalog.colors[row.color][1] }}
        />
        {naming ? (
          <Rename name={row.name} onChange={(name) => send({ type: "rename", id: row.id, name })} onDone={() => setNaming(false)} />
        ) : (
          <button
            className="name"
            aria-pressed={selected}
            title="Double-click to rename"
            onClick={(e) => send({ type: "select", ids: [row.id], extend: e.shiftKey || command(e) })}
            onDoubleClick={() => setNaming(true)}
          >
            {row.name}
            {!row.solid && <small> mesh</small>}
          </button>
        )}
        <button className="flag" aria-pressed={row.locked} title={row.locked ? "Unlock" : "Lock"} onClick={() => flag("locked", !row.locked)}>
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d={row.locked ? "M4 7h8v6H4zM5.500 7V5a2.500 2.500 0 015 0v2" : "M4 7h8v6H4zM5.500 7V4.500a2.500 2.500 0 014.800-1"} /></svg>
        </button>
        <Eye hidden={row.hidden} onClick={() => flag("hidden", !row.hidden)} />
      </div>
      {open && (
        <ul>
          {row.children.map((c) => (
            <Body key={c.id.join()} row={c} state={state} catalog={catalog} onMenu={onMenu} />
          ))}
        </ul>
      )}
    </li>
  );
}

function Rename({ name, onChange, onDone }: { name: string; onChange: (name: string) => void; onDone: () => void }) {
  return (
    <input
      type="text"
      autoFocus
      aria-label="Name"
      defaultValue={name}
      onFocus={(e) => e.target.select()}
      onBlur={(e) => {
        if (e.target.value !== name && e.target.dataset.cancel !== "yes") onChange(e.target.value);
        onDone();
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") e.currentTarget.dataset.cancel = "yes";
        if (e.key === "Enter" || e.key === "Escape") e.currentTarget.blur();
      }}
    />
  );
}

export const findRow = (rows: Row[], id: BodyId): Row | undefined => {
  for (const r of rows) {
    const found = same(r.id, id) ? r : findRow(r.children, id);
    if (found) return found;
  }
};

export function Properties(p: Props & { color: number; setColor: (c: number) => void; onSculpt: () => void; onSavePart: () => void; onFilaments: () => void }) {
  const { state, catalog } = p;
  const ids = state.selection;
  const d = state.details;
  const rows = ids.map((id) => findRow(state.bodies, id)).filter((r) => r !== undefined);
  const single = ids.length === 1 ? ids[0] : null;
  const allHoles = rows.length > 0 && rows.every((r) => r.hole);
  const [splitting, setSplitting] = useState(false);
  const [even, setEven] = useState(false);
  useEffect(() => setSplitting(false), [ids.join("|")]);

  const colors = (
    <section>
      <h2 className="with">
        Color
        <button title="Names, colors, and which ones are in the printer" onClick={p.onFilaments}>Filaments</button>
      </h2>
      <Swatches
        label="Color"
        colors={catalog.colors}
        value={state.mode === "face" || ids.length === 0 ? p.color : (rows[0]?.color ?? null)}
        onChange={(color) => {
          p.setColor(color);
          if (state.mode !== "face" && ids.length > 0) send({ type: "setColor", color });
          else if (state.mode === "face") send({ type: "brush", tool: "draw", radius: 6, strength: 0.5, color });
        }}
      />
      <button
        className="wide"
        aria-pressed={state.mode === "face"}
        onClick={() => {
          send({ type: "brush", tool: "draw", radius: 6, strength: 0.5, color: p.color });
          send({ type: "mode", mode: state.mode === "face" ? "select" : "face" });
        }}
      >
        {state.mode === "face" ? "Done coloring faces" : "Color single faces"}
      </button>
      {state.mode === "face" && <p className="hint">Pick a color, then click faces in the view.</p>}
      {ids.length === 0 && state.mode !== "face" && <p className="hint">New shapes use this color.</p>}
    </section>
  );
  if (ids.length === 0)
    return (
      <>
        {state.canPaste && (
          <section>
            <button className="wide first" title={`Paste${hintKey("paste")}`} onClick={() => send({ type: "paste" })}>Paste</button>
          </section>
        )}
        {colors}
      </>
    );

  return (
    <>
      <section>
        <h2>{single ? (rows[0]?.name ?? "Body") : `${ids.length} bodies`}</h2>
        <div className="pair">
          <button aria-pressed={!allHoles} onClick={() => send({ type: "setFlag", ids, flag: "hole", on: false })}>Solid</button>
          <button
            aria-pressed={allHoles}
            title="A hole cuts away from everything it is grouped with"
            onClick={() => send({ type: "setFlag", ids, flag: "hole", on: true })}
          >
            Hole
          </button>
        </div>
        {single && d?.shape?.kind === "text" && (
          <div className="text">
            <TextField label="Text" multiline value={d.shape.text} onChange={(text) => send({ type: "setText", id: single, text, font: d.shape!.font })} />
            <select aria-label="Font" value={d.shape.font} onChange={(e) => send({ type: "setText", id: single, text: d.shape!.text, font: e.target.value })}>
              {catalog.fonts.map((f) => (
                <option key={f}>{f}</option>
              ))}
            </select>
          </div>
        )}
        {single && d?.shape?.kind === "screwHole" && (
          <label className="choice">
            Head
            <select value={d.shape.text} onChange={(e) => send({ type: "setText", id: single, text: e.target.value, font: d.shape!.font })}>
              <option value="countersunk">Countersunk, for a flat head</option>
              <option value="counterbore">Counterbored, for a cylinder head</option>
              <option value="plain">Plain, the screw slides through</option>
              <option value="tight">Tight, the screw bites into it</option>
            </select>
          </label>
        )}
        {single && d && d.fields.length > 0 && (
          <div className="numbers" key={single.join()}>
            {d.fields.map(([field, label, value]) => (
              <NumberField key={field} label={label} unit={label === "Sides" || label.endsWith(" M") ? "" : "mm"} value={value} onChange={(v) => send({ type: "setShape", id: single, field, value: v })} />
            ))}
          </div>
        )}
        {single && d?.combine && (
          <select
            className="wide"
            aria-label="How the members combine"
            value={d.combine}
            onChange={(e) => send({ type: "setCombine", step: single[0], kind: e.target.value as typeof d.combine & string })}
          >
            <option value="group">Join together, cut out holes</option>
            <option value="subtract">First member minus the others</option>
            <option value="intersect">Only where all overlap</option>
          </select>
        )}
        {d?.madeBy && (
          <button className="wide" onClick={() => send({ type: "editStep", step: ids[0][0] })}>Edit {d.madeBy}</button>
        )}
        {single && d?.shape?.kind === "screwHole" && <p className="hint">Put its top on a surface, then group it with the body to cut it in.</p>}
        {single && d?.depth != null && <ColorDepth step={single[0]} depth={d.depth} />}
        {single && d?.cut && <CutFields cut={d.cut} onChange={(cut) => send({ type: "setCut", step: single[0], cut })} />}
      </section>

      {d?.object && <ObjectPanel key={`object ${d.object.step}`} object={d.object} catalog={catalog} note={state.steps.find((s) => s.id === d.object?.step)?.note} />}
      {single && d?.sculpt && <SculptInfo info={d.sculpt} />}
      {single && d?.import && <ImportInfo step={single[0]} name={d.import[0]} scale={d.import[1]} />}
      {ids.length > 1 && <LineUp count={ids.length} />}

      {d?.pair && <PairPanel key={d.pair.step} {...d.pair} />}

      {d && (
        <section>
          <h2>Place</h2>
          <div className="numbers" key={ids.join("|")}>
            {["X", "Y", "Z"].map((axis, i) => (
              <NumberField key={axis} label={axis} value={d.position[i]} onChange={(value) => send({ type: "setPosition", axis: i, value })} />
            ))}
            {single &&
              ["Turn X", "Turn Y", "Turn Z"].map((axis, i) => (
                <NumberField key={axis} label={axis} unit="°" value={d.rotation[i]} onChange={(value) => send({ type: "setRotation", axis: i, value })} />
              ))}
            {single && (!d.shape || d.scale !== 1) && (
              <NumberField label="Scale" unit="%" value={d.scale * 100} onChange={(v) => send({ type: "setScale", value: v / 100 })} />
            )}
          </div>
          {single && d.own && (
            <>
              <h3>Size</h3>
              <div className="numbers" key={`size${single.join()}`}>
                {["Width X", "Depth Y", "Height Z"].map((axis, i) => (
                  <NumberField key={axis} label={axis} value={d.own![i]} onChange={(value) => send({ type: "setSize", axis: i, value, even })} />
                ))}
                <label className="check">
                  <input type="checkbox" checked={even} onChange={(e) => setEven(e.target.checked)} /> Keep proportions
                </label>
              </div>
              <p className="hint">Or drag a handle in the view. A side handle moves only that side.</p>
            </>
          )}
          <p className="hint">Size {sizes(d.size)}</p>
          {d.volume != null && d.area != null && <Amounts volume={d.volume} area={d.area} />}
          <button className="wide" title={`Drop${hintKey("drop")}`} onClick={() => send({ type: "drop" })}>Drop onto work plane</button>
        </section>
      )}

      {colors}

      <section>
        <h2>Change</h2>
        <div className="actions">
          {ids.length > 1 && (
            <>
              <button title={`Group${hintKey("group")}`} onClick={() => send({ type: "combine", kind: "group" })}>Group</button>
              <button title="Keeps the first body you selected, minus the others" onClick={() => send({ type: "combine", kind: "subtract" })}>Subtract</button>
              <button onClick={() => send({ type: "combine", kind: "intersect" })}>Intersect</button>
            </>
          )}
          {d?.combine && <button title={`Ungroup${hintKey("ungroup")}`} onClick={() => send({ type: "ungroup" })}>Ungroup</button>}
          <button title={`Copy${hintKey("copy")}`} onClick={() => send({ type: "copy" })}>Copy</button>
          <button title={`Paste${hintKey("paste")}`} disabled={!state.canPaste} onClick={() => send({ type: "paste" })}>Paste</button>
          <button title={`Duplicate${hintKey("duplicate")}`} onClick={() => send({ type: "duplicate" })}>Duplicate</button>
          {single && <button aria-pressed={splitting} onClick={() => setSplitting(!splitting)}>Split</button>}
          {single && <button onClick={p.onSculpt}>Sculpt</button>}
          {single && <button title="A body of its own for every color, for printing in parts" onClick={() => send({ type: "byColor", depth: 1.5 })}>Split colors</button>}
          {single && <button title="A body of its own for every piece that is not joined to the others, such as copies in one STL" onClick={() => send({ type: "separate" })}>Split objects</button>}
          <button onClick={p.onSavePart}>Save as part</button>
          <button onClick={() => send({ type: "delete" })}>Delete</button>
        </div>
        {splitting && d && <SplitForm key={ids.join()} position={d.position} size={d.size} onDone={() => setSplitting(false)} />}
      </section>
    </>
  );
}

function SplitForm({ position, size, onDone }: { position: number[]; size: number[]; onDone: () => void }) {
  const middle = (axis: number) => Number((axis === 2 ? position[2] + size[2] / 2 : position[axis]).toFixed(2));
  const [cut, setCut] = useState<Cut>({ axis: 2, offset: middle(2), pegs: true, pegSize: 4, clearance: 0.15 });
  const form = useRef<HTMLDivElement>(null);
  useEffect(() => form.current?.scrollIntoView({ block: "end" }), []);
  useEffect(() => {
    send({ type: "previewCut", cut });
    return () => send({ type: "previewCut", cut: null });
  }, [cut]);
  return (
    <div className="split" ref={form}>
      <CutFields cut={cut} onChange={(c) => setCut(c.axis === cut.axis ? c : { ...c, offset: middle(c.axis) })} />
      <button
        className="primary wide"
        onClick={() => {
          onDone();
          send({ type: "split", cut });
        }}
      >
        Split here
      </button>
    </div>
  );
}

function CutFields({ cut, onChange }: { cut: Cut; onChange: (c: Cut) => void }) {
  return (
    <div className="numbers">
      <div className="triple" role="group" aria-label="Cut across">
        {["X", "Y", "Z"].map((a, i) => (
          <button key={a} aria-pressed={cut.axis === i} title={`Cut across ${a}`} onClick={() => onChange({ ...cut, axis: i })}>{a}</button>
        ))}
      </div>
      <NumberField label="Cut at" value={cut.offset} onChange={(offset) => onChange({ ...cut, offset })} />
      <label className="check">
        <input type="checkbox" checked={cut.pegs} onChange={(e) => onChange({ ...cut, pegs: e.target.checked })} /> Alignment pegs
      </label>
      {cut.pegs && (
        <>
          <NumberField label="Peg diameter" value={cut.pegSize} onChange={(pegSize) => onChange({ ...cut, pegSize })} />
          <NumberField label="Gap around peg" value={cut.clearance} onChange={(clearance) => onChange({ ...cut, clearance })} />
        </>
      )}
    </div>
  );
}

/** Shows the design as it was after this many steps. */
const roll = (to: number, count: number) => send({ type: "rollback", at: to >= count ? null : Math.max(0, to) });

/** The bar that marks how far the timeline is played. Steps after it are left out. */
function Marker({ count, at, disabled }: { count: number; at: number; disabled: boolean }) {
  const [drag, setDrag] = useState<number | null>(null);
  const shown = drag ?? at;
  const place = (e: PointerEvent) => {
    const steps = [...document.querySelectorAll(".timeline li[data-index]")].map((l) => l.getBoundingClientRect());
    return steps.filter((r) => r.left + r.width / 2 < e.clientX).length;
  };
  const go = (to: number) => {
    if (to !== shown) roll(to, count);
  };
  return (
    <li
      className="marker"
      role="slider"
      tabIndex={disabled ? -1 : 0}
      aria-label="Rollback bar"
      aria-valuemin={0}
      aria-valuemax={count}
      aria-valuenow={shown}
      aria-valuetext={`After ${shown} of ${count} steps`}
      aria-disabled={disabled}
      title="Drag to go back to an earlier step"
      style={{ left: 1 + shown * 42 }}
      onPointerDown={(e) => {
        if (e.button !== 0 || disabled) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        setDrag(at);
      }}
      onPointerMove={(e) => {
        if (drag === null) return;
        const to = place(e);
        go(to);
        setDrag(to);
      }}
      onPointerUp={() => setDrag(null)}
      onPointerCancel={() => setDrag(null)}
      onKeyDown={(e) => {
        const to = { ArrowLeft: at - 1, ArrowRight: at + 1, Home: 0, End: count }[e.key];
        if (to === undefined || disabled) return;
        e.preventDefault();
        go(clamp(to, 0, count));
      }}
    />
  );
}

/** Every step in order. Drag to reorder, click to select what a step made. */
export function Timeline({ state, busy, onMenu }: { state: State; busy: boolean; onMenu: (x: number, y: number, step: number) => void }) {
  const [drag, setDrag] = useState<{ id: number; x: number; to: number | null } | null>(null);
  const moved = useRef(false);
  const picked = state.selection.length > 0 ? state.selection[0][0] : null;
  const [failed, setFailed] = useState<number | null>(null);
  // The mark follows the script that is open, also when it has no body yet.
  const open = state.scad?.step ?? null;
  useEffect(() => {
    if (open !== null) setFailed(open);
  }, [open]);
  const current = state.steps.find((s) => s.id === (picked ?? failed));
  const at = state.rollback ?? state.steps.length;
  const select = (s: StepRow) => {
    setFailed(s.id);
    send({ type: "select", ids: s.active && !s.suppressed ? s.bodies : [], extend: false });
  };
  let text: ReactNode = state.rollback === null ? null : `Showing the design after ${at} of ${state.steps.length} steps. New steps go in here.`;
  if (current?.problem) text = <span className="warning">{current.name}: {current.problem}{(current.kind !== "scad" || state.bodies.some((b) => b.id[0] === current.id)) && " The last working result is shown."}</span>;
  else if (current?.note) text = <span>{current.name}: {current.note}</span>;

  return (
    <nav className="timeline" aria-label="Timeline">
      {state.steps.length > 0 && (
        <div className="travel" role="group" aria-label="Roll the timeline">
          <button disabled={busy || at === 0} title="To the start" onClick={() => roll(0, state.steps.length)}><Icon name="to-start" /></button>
          <button disabled={busy || at === 0} title="One step back" onClick={() => roll(at - 1, state.steps.length)}><Icon name="step-back" /></button>
          <button disabled={busy || at === state.steps.length} title="One step forward" onClick={() => roll(at + 1, state.steps.length)}><Icon name="step-on" /></button>
          <button disabled={busy || at === state.steps.length} title="To the end" onClick={() => roll(state.steps.length, state.steps.length)}><Icon name="to-end" /></button>
        </div>
      )}
      <ol>
        {state.steps.map((s, i) => (
          <li key={s.id} data-index={i} data-target={drag !== null && drag.to === i}>
            <button
              aria-label={`${s.name}${s.problem ? ", has a problem" : ""}${s.suppressed ? ", turned off" : ""}`}
              aria-pressed={s === current}
              title={s.problem ?? s.note ?? s.name}
              data-problem={s.problem !== null}
              data-note={s.note !== null}
              data-off={s.suppressed || !s.active}
              onContextMenu={(e) => (e.preventDefault(), onMenu(e.clientX, e.clientY, s.id))}
              onPointerDown={(e) => {
                if (e.button !== 0 || asRight(e)) return;
                e.currentTarget.setPointerCapture(e.pointerId);
                moved.current = false;
                setDrag({ id: s.id, x: e.clientX, to: null });
              }}
              onPointerMove={(e) => {
                if (!drag || (drag.to === null && Math.abs(e.clientX - drag.x) < 6)) return;
                moved.current = true;
                const li = document.elementFromPoint(e.clientX, e.clientY)?.closest<HTMLElement>(".timeline li[data-index]");
                setDrag({ ...drag, to: li ? Number(li.dataset.index) : (drag.to ?? i) });
              }}
              onPointerUp={() => {
                if (drag && drag.to !== null && drag.to !== i) send({ type: "moveStep", step: s.id, to: drag.to });
                setDrag(null);
              }}
              onPointerCancel={() => setDrag(null)}
              onClick={() => !moved.current && select(s)}
              onDoubleClick={() => canEdit(s.kind) && send({ type: "editStep", step: s.id })}
            >
              <Icon name={s.kind} />
            </button>
          </li>
        ))}
        {state.steps.length > 0 && <Marker count={state.steps.length} at={at} disabled={busy} />}
        {state.steps.length === 0 && <li className="hint">Each thing you make appears here as a step.</li>}
      </ol>
      <div className="about">{text}</div>
      {current && !busy && (
        <div className="tools">
          {canEdit(current.kind) && <button onClick={() => send({ type: "editStep", step: current.id })}>Edit</button>}
          <button onClick={() => send({ type: "suppress", step: current.id, on: !current.suppressed })}>{current.suppressed ? "Turn on" : "Turn off"}</button>
          <button title="Remove this step. What it was made from comes back." onClick={() => send({ type: "removeStep", step: current.id })}>Remove step</button>
        </div>
      )}
    </nav>
  );
}
