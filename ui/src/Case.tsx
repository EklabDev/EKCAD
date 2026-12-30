import { asRight } from "./system";
import { type PointerEvent, useEffect, useLayoutEffect, useRef, useState } from "react";
import { type BoardPart, type BoardSwitch, casing as edit, type CaseState, type Catalog, gestureFor, keys, newGesture, type Opening, type Point, send, type State, type SwitchKind, type Thing } from "./engine";
import { Check, NumberField, TextField } from "./fields";
import { askBoard } from "./files";
import { ObjectPanel } from "./Object";
import { length, shared, sizes } from "./settings";

type Tool = "pick" | "side" | "bottom" | "top" | "screw" | "support";
export type Picked = { kind: "opening" | "post"; id: number } | { kind: "switches"; list: number[] } | null;
/** What a click in the flat view does, and what was picked there. */
export const tool = shared<Tool>("pick");
export const picked = shared<Picked>(null);
/** The warning under the pointer, which is then marked in the flat view. */
const hot = shared<string | null>(null);

const KINDS: [SwitchKind, string][] = [["mx", "MX"], ["choc", "Choc"], ["alps", "Alps"]];
const TOOLS: [Tool, string, string][] = [
  ["side", "Side opening", "For a plug or a switch. It goes to the nearest edge of the board."],
  ["bottom", "Bottom hole", "For a reset button that you reach from below"],
  ["top", "Top hole", "For a button or a light on top"],
  ["screw", "Screw post", "Holds the board at a screw hole"],
  ["support", "Support", "Keeps the board from bending, without a screw"],
];
export const thing = (p: { kind: "opening" | "post"; id: number }): Thing => (p.kind === "opening" ? { opening: p.id } : { post: p.id });

/** Reads a board and makes a case for it. */
export async function caseForBoard(isNew: boolean) {
  const path = await askBoard();
  if (path) edit({ do: "import", path, new: isNew });
}

/** What the picked things are now. They may have gone with undo. */
export function current(c: CaseState, p: Picked): Picked {
  if (!p) return null;
  if (p.kind === "switches") return p.list.length > 0 && p.list.every((i) => i < c.switches.length) ? p : null;
  return (p.kind === "opening" ? c.openings : c.posts).some((o) => o.id === p.id) ? p : null;
}

// ---- The left side ----

export function CaseTools({ state, c }: { state: State; c: CaseState }) {
  const using = tool.use();
  const steps = (kind: string) => state.steps.filter((s) => s.kind === kind && s.active && !s.suppressed);
  const others = [...steps("case").filter((s) => s.id !== c.step), ...steps("keys")];
  const count = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;
  const [w, h] = box(c.board).size;
  const kinds = new Set(c.switches.map((s) => s.kind));
  const all = c.switches.map((_, i) => i);
  return (
    <aside className="library" aria-label="Case">
      <section>
        <h2>Board</h2>
        <p className="hint first">
          {c.boardName && <>{c.boardName}<br /></>}
          {sizes([w, h])}
          <br />
          {count(c.switches.filter((s) => s.on).length, "switch", "switches")}, {count(c.holes.filter((x) => x.kind === "mount").length, "screw hole")}
        </p>
        {!c.sure && (
          <div className="confirm">
            <p className="warning">These switches were recognized from the holes in the board. Click one that is wrong and turn it off. Then confirm them.</p>
            <button className="wide primary" onClick={() => edit({ do: "confirm" })}>The switches are right</button>
          </div>
        )}
        <label className="choice">
          Switches
          <select value={kinds.size === 1 ? [...kinds][0] : "mixed"} onChange={(e) => edit({ do: "switches", list: all, on: null, kind: e.target.value as SwitchKind, hotswap: null })}>
            {kinds.size !== 1 && <option value="mixed" disabled>Different</option>}
            {KINDS.map(([k, name]) => <option key={k} value={k}>{name}</option>)}
          </select>
        </label>
        <Check label="In sockets, so they come out" on={c.switches.length > 0 && c.switches.every((s) => s.hotswap)} onChange={(hotswap) => edit({ do: "switches", list: all, on: null, kind: null, hotswap })} />
        <NumberField label="Board thickness" value={c.thickness} onChange={(value) => edit({ do: "thickness", value })} />
        <button className="wide" title="A KiCad board, or Gerber and drill files, also as a zip" onClick={() => void caseForBoard(false)}>Use another board</button>
      </section>
      <section>
        <h2>Put in</h2>
        <div className="toolgrid">
          {TOOLS.map(([key, name, about]) => (
            <button key={key} aria-pressed={using === key} title={about} onClick={() => tool.set(using === key ? "pick" : key)}>{name}</button>
          ))}
        </div>
        <p className="hint">{using === "pick" ? "Choose one, then click on the board. Drag it to move it." : `${TOOLS.find((t) => t[0] === using)![2]}. Click where it goes.`}</p>
        {!c.openings.some((o) => o.face === "side" && o.name !== "Switch" && o.name !== "Audio") && <p className="hint">No plug for USB was found on this board. Put in a side opening for it.</p>}
        <div className="numbers">
          <button title="The openings the board asks for" onClick={() => edit({ do: "resetOpenings" })}>Reset openings</button>
          <button title="A post at every screw hole" onClick={() => edit({ do: "resetPosts" })}>Reset posts</button>
        </div>
      </section>
      <section>
        <h2>Outside</h2>
        <label className="choice">
          Outline
          <select value={c.outline ?? ""} onChange={(e) => edit({ do: "outline", sketch: e.target.value ? Number(e.target.value) : null })}>
            <option value="">Even around the board</option>
            {steps("sketch").map((s) => <option key={s.id} value={s.id}>{s.name}</option>)}
          </select>
        </label>
        <button className="wide" title="Opens a sketch in which you can move every corner" onClick={() => (c.outline === null ? edit({ do: "drawOutline" }) : send({ type: "editStep", step: c.outline }))}>
          {c.outline === null ? "Draw it yourself" : "Edit the sketch"}
        </button>
      </section>
      <section>
        <h2>Caps</h2>
        <label className="choice">
          Set
          <select value={c.caps ?? ""} onChange={(e) => edit({ do: "caps", step: e.target.value ? Number(e.target.value) : null })}>
            <option value="">None</option>
            {steps("keys").map((s) => <option key={s.id} value={s.id}>{s.name}</option>)}
          </select>
        </label>
        {c.caps === null ? (
          <button className="wide" onClick={() => edit({ do: "makeCaps" })}>Make caps for this board</button>
        ) : (
          <>
            <Check label="Show them" on={c.showCaps} onChange={(on) => edit({ do: "showCaps", on })} />
            <button className="wide" onClick={() => edit({ do: "placeCaps", flat: false })}>Put them on the case</button>
            <button className="wide" title="Flat in front of the case, as they are printed" onClick={() => edit({ do: "placeCaps", flat: true })}>Lay them flat for printing</button>
          </>
        )}
        <p className="hint">With a set, you are told if a cap touches the case, a screw or another cap.</p>
      </section>
      <section>
        <h2>Go to</h2>
        <div className="stack">
          {others.map((s) => <button key={s.id} onClick={() => send({ type: "editStep", step: s.id })}>{s.name}</button>)}
          <button onClick={() => keys({ do: "open", step: null })}>New keycaps</button>
        </div>
      </section>
    </aside>
  );
}

// ---- The right side ----

export function casePicked(c: CaseState, p: Picked) {
  const now = current(c, p);
  if (!now) return null;
  if (now.kind === "switches") {
    const list = now.list.map((i) => c.switches[i]);
    return { title: list.length === 1 ? `Switch ${list[0].name}` : `${list.length} switches`, panel: <SwitchPanel key={now.list.join(" ")} list={list} ids={now.list} /> };
  }
  if (now.kind === "post") return { title: "Post", panel: <PostPanel key={`post ${now.id}`} p={c.posts.find((o) => o.id === now.id)!} /> };
  const o = c.openings.find((o) => o.id === now.id)!;
  return { title: o.name || "Opening", panel: <OpeningPanel key={`opening ${o.id}`} o={o} /> };
}

function SwitchPanel({ list, ids }: { list: BoardSwitch[]; ids: number[] }) {
  const same = list.every((s) => s.kind === list[0].kind);
  const set = (change: { on?: boolean; kind?: SwitchKind; hotswap?: boolean }) => edit({ do: "switches", list: ids, on: null, kind: null, hotswap: null, ...change });
  return (
    <section>
      <Check label="There is a switch here" on={list.every((s) => s.on)} onChange={(on) => set({ on })} />
      <label className="choice">
        Kind
        <select value={same ? list[0].kind : "mixed"} onChange={(e) => set({ kind: e.target.value as SwitchKind })}>
          {!same && <option value="mixed" disabled>Different</option>}
          {KINDS.map(([k, name]) => <option key={k} value={k}>{name}</option>)}
        </select>
      </label>
      <Check label="In a socket" on={list.every((s) => s.hotswap)} onChange={(hotswap) => set({ hotswap })} />
      {list.length === 1 && <p className="hint">{`${list[0].size[0]} × ${list[0].size[1]}U at x ${length(list[0].at[0])}, y ${length(list[0].at[1])}`}</p>}
    </section>
  );
}

function PostPanel({ p }: { p: CaseState["posts"][number] }) {
  const set = (change: Partial<typeof p>) => edit({ do: "setPost", ...p, ...change });
  return (
    <section>
      <Check label="With a screw" on={p.hole > 0} onChange={(on) => set({ hole: on ? 4 : 0 })} />
      {p.hole > 0 && <NumberField label="Hole in the board" value={p.hole} onChange={(hole) => set({ hole })} />}
      <div className="numbers">
        <NumberField label="X" value={p.at[0]} onChange={(x) => set({ at: [x, p.at[1]] })} />
        <NumberField label="Y" value={p.at[1]} onChange={(y) => set({ at: [p.at[0], y] })} />
      </div>
      <button className="wide" onClick={() => edit({ do: "remove", thing: { post: p.id } })}>Delete</button>
    </section>
  );
}

function OpeningPanel({ o }: { o: Opening }) {
  const set = (change: Partial<Omit<Opening, "id">>) => edit({ do: "setOpening", id: o.id, change });
  const side = o.face === "side";
  return (
    <section>
      <div className="text">
        <span className="label">Name</span>
        <TextField label="Name" value={o.name} onChange={(name) => set({ name })} />
      </div>
      {side ? (
        <>
          <div className="numbers">
            <NumberField label="Width" value={o.size[0]} onChange={(w) => set({ size: [w, o.size[1]] })} />
            <NumberField label="Height" value={o.size[1]} onChange={(h) => set({ size: [o.size[0], h] })} />
          </div>
          <NumberField label={o.controller ? "Middle above the foot of the controller" : "Middle above the board"} value={o.up} onChange={(up) => set({ up })} />
          <Check label="Moves with the controller" on={o.controller} onChange={(controller) => set({ controller })} />
          <Check label="Room for the grip of the cable" on={o.grip[0] > 0} onChange={(on) => set({ grip: on ? [13.6, 7.8] : [0, 0] })} />
          {o.grip[0] > 0 && (
            <div className="numbers">
              <NumberField label="Its width" value={o.grip[0]} onChange={(w) => set({ grip: [w, o.grip[1]] })} />
              <NumberField label="Its height" value={o.grip[1]} onChange={(h) => set({ grip: [o.grip[0], h] })} />
            </div>
          )}
        </>
      ) : (
        <NumberField label="Diameter" value={o.size[0]} onChange={(d) => set({ size: [d, d] })} />
      )}
      <div className="numbers">
        <NumberField label="X" value={o.at[0]} onChange={(x) => set({ at: [x, o.at[1]] })} />
        <NumberField label="Y" value={o.at[1]} onChange={(y) => set({ at: [o.at[0], y] })} />
      </div>
      <button className="wide" onClick={() => edit({ do: "remove", thing: { opening: o.id } })}>Delete</button>
    </section>
  );
}

export function CasePanel({ state, c, catalog }: { state: State; c: CaseState; catalog: Catalog }) {
  const row = state.steps.find((s) => s.id === c.step);
  return (
    <>
      <section className="report">
        {row?.problem && <p className="warning first">{row.problem}</p>}
        <table className="gears facts">
          <tbody>{c.facts.rows.map(([name, value]) => <tr key={name}><td>{name}</td><td>{value}</td></tr>)}</tbody>
        </table>
        {row?.note && <p className="hint">{row.note}</p>}
        {c.facts.clashes.length > 0 && (
          <>
            <h2 className="next">Look at these</h2>
            <ul className="alerts">
              {[...new Set(c.facts.clashes.map((k) => k.text))].map((text) => {
                const n = c.facts.clashes.filter((k) => k.text === text).length;
                return <li key={text} onPointerEnter={() => hot.set(text)} onPointerLeave={() => hot.set(null)}>{text}{n > 1 && ` (${n} places)`}</li>;
              })}
            </ul>
          </>
        )}
        {c.removed && <button className="wide" onClick={() => edit({ do: "restore" })}>Bring back deleted pieces</button>}
      </section>
      <ObjectPanel object={c.style} catalog={catalog} onEdit={(action, gesture) => edit({ do: "style", action }, gesture)} />
    </>
  );
}

// ---- The flat view ----

type View = { x: number; y: number; zoom: number };
type Drag =
  | { kind: "pan"; from: Point; view: View; what: Picked; right: boolean; moved: boolean }
  | { kind: "box"; from: Point; to: Point }
  | { kind: "move"; what: Thing; start: Point; from: Point; gesture: number; moved: boolean };

function box(loops: Point[][]) {
  const p = loops.flat();
  const [xs, ys] = [p.map((q) => q[0]), p.map((q) => q[1])];
  const ends = p.length > 0 ? [Math.min(...xs), Math.min(...ys), Math.max(...xs), Math.max(...ys)] : [-50, -50, 50, 50];
  return { ends, size: [ends[2] - ends[0], ends[3] - ends[1]] as Point };
}
/** Up on the screen is to the back of the keyboard. */
const path = (loops: Point[][]) => loops.map((l) => `M${l.map(([x, y]) => `${x} ${-y}`).join("L")}Z`).join("");
const put = (at: Point, turn = 0) => `translate(${at[0]} ${-at[1]}) rotate(${-turn})`;

/** The board and the case from above. */
export function BoardView({ c, onMenu }: { c: CaseState; onMenu: (x: number, y: number) => void }) {
  const svg = useRef<SVGSVGElement>(null);
  const [size, setSize] = useState<Point>([400, 400]);
  const [view, setView] = useState<View>({ x: 0, y: 0, zoom: 0.3 });
  const [drag, setDrag] = useState<Drag | null>(null);
  const marked = hot.use();
  const using = tool.use();
  const now = current(c, picked.use());
  const follow = useRef(true);

  useLayoutEffect(() => {
    const observer = new ResizeObserver(([e]) => setSize([Math.max(1, e.contentRect.width), Math.max(1, e.contentRect.height)]));
    observer.observe(svg.current!);
    return () => observer.disconnect();
  }, []);
  const [x0, y0, x1, y1] = box(c.facts.outer.length > 0 ? c.facts.outer : c.board).ends;
  const fit = () => setView({ x: (x0 + x1) / 2, y: -(y0 + y1) / 2, zoom: Math.max((x1 - x0) / Math.max(40, size[0] - 60), (y1 - y0) / Math.max(40, size[1] - 130), 0.02) });
  useEffect(() => {
    follow.current = true;
    tool.set("pick");
    picked.set(null);
    hot.set(null);
  }, [c.step]);
  // What was just put in is picked.
  const had = useRef<Set<number> | null>(null);
  useEffect(() => {
    const all = [...c.openings.map((o) => ["opening", o.id] as const), ...c.posts.map((o) => ["post", o.id] as const)];
    const news = had.current && all.filter(([, id]) => !had.current!.has(id));
    if (news?.length === 1) picked.set({ kind: news[0][0], id: news[0][1] });
    if (news?.length) had.current = null;
  }, [c]);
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
        const zoom = Math.min(3, Math.max(0.01, v.zoom * by));
        const f = zoom / v.zoom;
        return { zoom, x: x + (v.x - x) * f, y: y + (v.y - y) * f };
      });
    };
    el.addEventListener("wheel", wheel, { passive: false });
    return () => el.removeEventListener("wheel", wheel);
  });

  const round = (v: number) => Math.round(v * 100) / 100;
  /** On a hole of the board if one is close. */
  const settle = ([x, y]: Point): Point => {
    const near = c.holes.filter((o) => Math.hypot(o.at[0] - x, o.at[1] - y) < Math.max(1.5, 8 * view.zoom));
    return near.length > 0 ? near[0].at : [round(x), round(y)];
  };
  const startOf = (p: { kind: "opening" | "post"; id: number }) => (p.kind === "opening" ? c.openings : c.posts).find((o) => o.id === p.id)!.at;

  function press(e: PointerEvent, what: Picked) {
    e.stopPropagation();
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    svg.current!.setPointerCapture(e.pointerId);
    if (e.button !== 0 || asRight(e)) return setDrag({ kind: "pan", from: [e.clientX, e.clientY], view, what, right: e.button !== 1, moved: false });
    const p = at(e);
    const spot: Point = [p[0], -p[1]];
    if (using !== "pick") {
      if (using === "screw" || using === "support") {
        const to = using === "screw" ? settle(spot) : ([round(spot[0]), round(spot[1])] as Point);
        const hole = c.holes.find((o) => o.at[0] === to[0] && o.at[1] === to[1]);
        edit({ do: "addPost", at: to, hole: using === "screw" ? (hole?.size ?? 4) : 0 });
      } else edit({ do: "addOpening", face: using, at: [round(spot[0]), round(spot[1])] });
      had.current = new Set([...c.openings, ...c.posts].map((o) => o.id));
      return tool.set("pick");
    }
    had.current = null;
    if (what && what.kind !== "switches") {
      picked.set(what);
      return setDrag({ kind: "move", what: thing(what), start: startOf(what), from: spot, gesture: newGesture(), moved: false });
    }
    if (what?.kind === "switches") {
      const old = now?.kind === "switches" ? now.list : [];
      const id = what.list[0];
      return picked.set({ kind: "switches", list: !e.shiftKey ? [id] : old.includes(id) ? old.filter((i) => i !== id) : [...old, id] });
    }
    picked.set(null);
    setDrag({ kind: "box", from: p, to: p });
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
    const by: Point = [p[0] - drag.from[0], -p[1] - drag.from[1]];
    if (!drag.moved && Math.hypot(...by) < 4 * view.zoom) return;
    if (!drag.moved) setDrag({ ...drag, moved: true });
    const to: Point = [drag.start[0] + by[0], drag.start[1] + by[1]];
    edit({ do: "move", thing: drag.what, to: "post" in drag.what ? settle(to) : [round(to[0]), round(to[1])] }, drag.gesture);
  }
  function release(e: PointerEvent) {
    if (drag?.kind === "pan" && drag.right && !drag.moved && e.type === "pointerup") {
      const had = drag.what?.kind === "switches" && now?.kind === "switches" && now.list.includes(drag.what.list[0]);
      if (!had) picked.set(drag.what);
      onMenu(e.clientX, e.clientY);
    }
    if (drag?.kind === "box") {
      const [a, b] = [drag.from, drag.to];
      const within = (v: number, i: 0 | 1) => v >= Math.min(a[i], b[i]) && v <= Math.max(a[i], b[i]);
      const list = c.switches.flatMap((s, i) => (within(s.at[0], 0) && within(-s.at[1], 1) ? [i] : []));
      if (list.length > 0) picked.set({ kind: "switches", list });
    }
    setDrag(null);
  }

  const [w, h] = [size[0] * view.zoom, size[1] * view.zoom];
  const isOn = (kind: "opening" | "post", id: number) => now?.kind === kind && now.id === id;
  return (
    <div className="flat board">
      <svg
        ref={svg}
        role="application"
        aria-label="Board from above"
        viewBox={`${view.x - w / 2} ${view.y - h / 2} ${w} ${h}`}
        data-tool={using}
        onPointerDown={(e) => press(e, null)}
        onPointerMove={move}
        onPointerUp={release}
        onPointerCancel={release}
        onContextMenu={(e) => e.preventDefault()}
      >
        <path className="outer" d={path(c.facts.outer)} />
        <path className="inner" d={path(c.facts.inner)} />
        <path className="pcb" d={path(c.board)} fillRule="evenodd" />
        {c.facts.plate.length > 0 && <path className="plate" d={path(c.facts.plate)} fillRule="evenodd" />}
        {c.holes.map((o, i) => <circle key={i} className="hole" cx={o.at[0]} cy={-o.at[1]} r={o.size / 2} />)}
        {c.parts.map((p, i) => <Part key={i} p={p} />)}
        {c.switches.map((s, i) => (
          <g key={i} className="switch" transform={put(s.at, s.turn)} data-off={!s.on} data-sure={c.sure} data-picked={now?.kind === "switches" && now.list.includes(i)} onPointerDown={(e) => press(e, { kind: "switches", list: [i] })}>
            <title>{`${s.name}, ${s.size[0]}U${s.size[1] !== 1 ? ` × ${s.size[1]}U` : ""}${s.on ? "" : ", turned off"}`}</title>
            <rect className="cell" x={-s.size[0] * 9} y={-s.size[1] * 9} width={s.size[0] * 18} height={s.size[1] * 18} rx={1.5} />
            <rect className="body" x={-7} y={-7} width={14} height={14} rx={0.8} />
          </g>
        ))}
        {c.facts.seams.map(([what, line], i) => <polyline key={i} className="seam" data-what={what} points={line.map(([x, y]) => `${x},${-y}`).join(" ")} />)}
        {c.facts.spots.filter((s) => s.what !== "post" && s.what !== "support").map((s, i) => <circle key={i} className="spot" data-what={s.what} cx={s.at[0]} cy={-s.at[1]} r={s.size / 2} />)}
        {c.posts.map((p) => {
          const r = (c.facts.spots.find((s) => s.at[0] === p.at[0] && s.at[1] === p.at[1])?.size ?? 6) / 2;
          return (
            <g key={p.id} className="post" data-picked={isOn("post", p.id)} onPointerDown={(e) => press(e, { kind: "post", id: p.id })}>
              <title>{p.hole > 0 ? "Post with a screw" : "Support"}</title>
              <circle cx={p.at[0]} cy={-p.at[1]} r={r} />
              {p.hole > 0 && <path d={`M${p.at[0] - r / 2} ${-p.at[1]}h${r}M${p.at[0]} ${-p.at[1] - r / 2}v${r}`} />}
            </g>
          );
        })}
        {c.openings.map((o) => (
          <g key={o.id} className="opening" data-picked={isOn("opening", o.id)} onPointerDown={(e) => press(e, { kind: "opening", id: o.id })}>
            <title>{o.name}</title>
            {o.face === "side" ? (
              <g transform={put(o.at, (Math.atan2(o.way[1], o.way[0]) * 180) / Math.PI - 90)}>
                <rect x={-o.size[0] / 2} y={-9} width={o.size[0]} height={10} />
                <path d="M0 -13l-3 3h6z" />
              </g>
            ) : (
              <circle cx={o.at[0]} cy={-o.at[1]} r={Math.max(o.size[0] / 2, 1.5)} />
            )}
          </g>
        ))}
        {c.facts.clashes.map((k, i) => <circle key={i} className="clash" cx={k.at[0]} cy={-k.at[1]} r={Math.max(k.size / 2 + 1, 4)} data-hot={marked === k.text} />)}
        {drag?.kind === "box" && <rect className="marquee" x={Math.min(drag.from[0], drag.to[0])} y={Math.min(drag.from[1], drag.to[1])} width={Math.abs(drag.to[0] - drag.from[0])} height={Math.abs(drag.to[1] - drag.from[1])} />}
      </svg>
      <div className="bar">
        <button onClick={() => ((follow.current = true), fit())}>Fit flat view</button>
      </div>
    </div>
  );
}

function Part({ p }: { p: BoardPart }) {
  const [w, h] = p.size;
  return (
    <g className="part" data-back={p.back} data-what={p.what} transform={put(p.at, p.turn)}>
      <title>{`${p.name}, ${p.label}${p.back ? ", on the underside" : ""}`}</title>
      <rect x={-w / 2} y={-h / 2} width={w} height={h} rx={0.5} />
    </g>
  );
}

/** Moves what is picked with the arrow keys. */
export function nudgeThing(c: CaseState, p: Exclude<Picked, null | { kind: "switches" }>, by: Point) {
  const at = (p.kind === "opening" ? c.openings : c.posts).find((o) => o.id === p.id)!.at;
  edit({ do: "move", thing: thing(p), to: [at[0] + by[0], at[1] + by[1]] }, gestureFor(`case ${p.kind} ${p.id}`));
}
