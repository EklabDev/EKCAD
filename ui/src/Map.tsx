import { type PointerEvent, useEffect, useLayoutEffect, useRef, useState } from "react";
import { type Area, type Catalog, map as edit, type MapState, mapTile, type Place, type Point, type Servers, showPage, type State } from "./engine";
import { TextField } from "./fields";
import { askMap } from "./files";
import { ObjectPanel } from "./Object";
import { kept, shared } from "./settings";

/** Where the map is looked at: from 0 to 1 over the whole world, and how close. */
type View = { x: number; y: number; z: number };
const around = (area: Area, size: Point): View => {
  const [w, n] = onMap(area.north, area.west);
  const [e, s] = onMap(area.south, area.east);
  const z = Math.log2(Math.min((size[0] - 80) / Math.max(1e-9, e - w), (size[1] - 120) / Math.max(1e-9, s - n)) / 256);
  return { x: (w + e) / 2, y: (n + s) / 2, z: Math.min(17, Math.max(1, z)) };
};
const finite = (v: any) => [v?.x, v?.y, v?.z].every(Number.isFinite);
const seen = kept<View>("ekcad.map.view", { x: 0.5, y: 0.36, z: 2 }, finite);
/** Drawing a rectangle, and not moving the map. */
const drawing = shared(false);
/** Where the map should go next. */
const goal = shared<{ area: Area } | null>(null);

function onMap(lat: number, lon: number): Point {
  const l = (Math.min(85, Math.max(-85, lat)) * Math.PI) / 180;
  return [(lon + 180) / 360, (1 - Math.asinh(Math.tan(l)) / Math.PI) / 2];
}
const onEarth = ([x, y]: Point): [lat: number, lon: number] => [(Math.atan(Math.sinh(Math.PI * (1 - 2 * y))) * 180) / Math.PI, x * 360 - 180];
const between = (a: Point, b: Point): Area => {
  const [p, q] = [onEarth(a), onEarth(b)];
  return { south: Math.min(p[0], q[0]), north: Math.max(p[0], q[0]), west: Math.min(p[1], q[1]), east: Math.max(p[1], q[1]) };
};
/** A square with sides of this many metres. */
function square([x, y]: Point, metres: number): Area {
  const half = metres / 40_075_017 / Math.cos((onEarth([x, y])[0] * Math.PI) / 180) / 2;
  return between([x - half, y - half], [x + half, y + half]);
}
const distance = (m: number) => (m < 1000 ? `${Math.round(m)} m` : `${(m / 1000).toFixed(1)} km`);

// ---- The left side ----

export function MapTools({ state, m }: { state: State; m: MapState }) {
  const [text, setText] = useState("");
  const isDrawing = drawing.use();
  const others = state.steps.filter((s) => s.kind === "map" && s.id !== m.step && s.active && !s.suppressed);
  const go = (p: Place) => {
    // A town is far too large, but its middle is a good place to begin.
    const area = square(onMap(...p.at), 1000);
    // Of a single house all of the square comes into view.
    goal.set({ area: p.area.north - p.area.south > area.north - area.south ? p.area : area });
    edit({ do: "area", area });
  };
  return (
    <aside className="library" aria-label="Map">
      <section>
        <h2>1. Find the place</h2>
        <form className="stack" onSubmit={(e) => { e.preventDefault(); edit({ do: "search", text }); }}>
          <input type="text" aria-label="Place or address" placeholder="Place or address" value={text} disabled={!m.agreed} onChange={(e) => setText(e.target.value)} />
          <button disabled={!m.agreed || !text.trim() || !!m.busy}>Search</button>
        </form>
        {m.nothing && <p className="hint">Nothing was found. Try fewer words.</p>}
        <div className="stack places">
          {m.places.map((p, i) => <button key={i} title={p.name} onClick={() => go(p)}>{p.name}</button>)}
        </div>
      </section>
      <section>
        <h2>2. Choose the area</h2>
        <div className="stack">
          <button aria-pressed={isDrawing} disabled={!m.agreed} title="Drag a rectangle on the map" onClick={() => drawing.set(!isDrawing)}>Draw a rectangle</button>
          <button disabled={!m.agreed} title="A square with sides of 1 km in the middle of what you see" onClick={() => edit({ do: "area", area: square([seen.get().x, seen.get().y], 1000) })}>Put a square here</button>
        </div>
        {m.area && <p className="hint">{distance(m.size[0])} × {distance(m.size[1])}</p>}
        {m.problem && <p className="hint warn" role="alert">{m.problem}</p>}
      </section>
      <section>
        <h2>3. Make the model</h2>
        {m.busy ? (
          <div className="stack" aria-live="polite">
            <p className="hint">{m.busy}…</p>
            <button onClick={() => edit({ do: "cancel" })}>Stop</button>
          </div>
        ) : (
          <button className="wide primary" disabled={!m.agreed || !m.area || !!m.problem} onClick={() => { drawing.set(false); edit({ do: "get" }); }}>
            {m.step === null ? "Make a model of it" : m.differs ? "Change to this area" : "Get the map again"}
          </button>
        )}
        <button className="wide" disabled={!!m.busy} title="A file with the ending .osm, from the Export page of openstreetmap.org. Only the heights are asked for then, if you have agreed to it." onClick={async () => { const path = await askMap(); if (path) edit({ do: "file", path }); }}>
          Use a file instead
        </button>
      </section>
      <section>
        <h2>Maps</h2>
        <div className="stack names">
          {others.map((s) => <button key={s.id} onClick={() => edit({ do: "open", step: s.id })}>{s.name}</button>)}
          {m.step !== null && <button onClick={() => edit({ do: "open", step: null })}>Another map</button>}
        </div>
        <button className="wide" onClick={() => edit({ do: "close" })}>Done</button>
      </section>
    </aside>
  );
}

// ---- The right side ----

export function MapPanel({ m, catalog }: { m: MapState; catalog: Catalog }) {
  return (
    <>
      {m.style ? (
        <>
          <section>
            <div className="text">
              <span className="label">Name</span>
              <TextField label="Name" value={m.name} onChange={(name) => edit({ do: "rename", name })} />
            </div>
            <table className="gears facts">
              <tbody>{m.facts.rows.map(([name, value]) => <tr key={name}><td>{name}</td><td>{value}</td></tr>)}</tbody>
            </table>
            {m.removed && <button className="wide" onClick={() => edit({ do: "restore" })}>Bring deleted layers back</button>}
          </section>
          <ObjectPanel object={m.style} catalog={catalog} onEdit={(action, gesture) => edit({ do: "style", action }, gesture)} />
          <section>
            <h2>Whose data it is</h2>
            {m.facts.credits.map((c) => <p key={c} className="hint">{c}</p>)}
            <p className="hint">If you share or sell the model, say so next to it.</p>
            <div className="stack">
              <button onClick={() => void showPage("copyright")}>About the map data</button>
              <button onClick={() => void showPage("fix")}>Report a mistake in the map</button>
            </div>
          </section>
        </>
      ) : (
        <section>
          <p className="hint first">Find a place, choose an area on the map, and make a model of it. Then you choose here what is in it: ground with hills, buildings, roads, paths, railways, water and green areas.</p>
        </section>
      )}
      <Addresses servers={m.servers} />
    </>
  );
}

const NAMES: [keyof Servers, string][] = [
  ["map", "Streets and buildings"], ["search", "Finding places"], ["tiles", "Pictures of the map"], ["heights", "Heights"], ["otherHeights", "Heights, if those fail"],
];
function Addresses({ servers }: { servers: Servers }) {
  const [open, setOpen] = useState(false);
  return (
    <section>
      <button className="wide" aria-expanded={open} onClick={() => setOpen(!open)}>Servers…</button>
      {open && NAMES.map(([key, name]) => (
        <div key={key} className="text">
          <span className="label">{name}</span>
          <TextField label={name} value={servers[key]} onChange={(v) => v.trim() !== servers[key] && edit({ do: "servers", servers: { ...servers, [key]: v.trim() } })} />
        </div>
      ))}
      {open && <p className="hint">After a change you are asked again whether these servers may be used.</p>}
    </section>
  );
}

// ---- The map itself ----

const host = (url: string) => url.split("/")[2] ?? url;

function Agree({ servers }: { servers: Servers }) {
  return (
    <div className="flat asks">
      <div className="agree">
        <h2>Maps come from the internet</h2>
        <p>Only Maps and Molecule use the internet, and each of them asks you first. For maps, EKCAD has to ask these servers. They see your internet address, what you search for and which area you look at.</p>
        <ul>
          <li>{host(servers.tiles)}: pictures of the map</li>
          <li>{host(servers.search)}: finding places by name</li>
          <li>{host(servers.map)}: streets, buildings and water</li>
          <li>{host(servers.heights)}, or {host(servers.otherHeights)}: heights</li>
        </ul>
        <p>Volunteers and small teams run most of them for everybody. Please use them lightly: one area at a time, and no mass downloads. Read their rules before you go on:</p>
        <div className="toolgrid">
          <button onClick={() => void showPage("tiles")}>Rules for map pictures</button>
          <button onClick={() => void showPage("search")}>Rules for searching</button>
          <button onClick={() => void showPage("map")}>About the map server</button>
          <button onClick={() => void showPage("heights")}>About the heights</button>
        </div>
        <button className="wide primary" onClick={() => edit({ do: "agree" })}>I agree, use these servers</button>
        <p className="hint">Without them you can still use a file from openstreetmap.org, on the left.</p>
      </div>
    </div>
  );
}

export function MapView({ m }: { m: MapState }) {
  return m.agreed ? <Atlas m={m} /> : <Agree servers={m.servers} />;
}

// Tiles that were seen, as long as the app runs. Nothing is asked for ahead of time.
const tiles = new Map<string, string | null>();
// How often in a row a picture did not come. Each time it is left alone for longer, and in the end for good.
const tries = new Map<string, number>();
const RESTS = [20, 60, 300];
let wanted: string[] = [];
let busy = 0;
const came = shared(0);
function next() {
  while (busy < 4 && wanted.length) {
    const key = wanted.shift()!;
    if (tiles.has(key)) continue;
    const [, z, x, y] = key.split(" ");
    tiles.set(key, null);
    busy += 1;
    void mapTile(Number(z), Number(x), Number(y))
      .then((t) => {
        if (t) {
          tiles.set(key, t);
          tries.delete(key);
          return;
        }
        // Not there now. It is tried again after a while, if it is still looked at.
        const n = tries.get(key) ?? 0;
        tries.set(key, n + 1);
        if (n < RESTS.length) setTimeout(() => { tiles.delete(key); came.set(came.get() + 1); }, RESTS[n] * 1000);
      })
      .catch(() => {})
      .finally(() => { busy -= 1; came.set(came.get() + 1); next(); });
  }
  if (tiles.size > 800) for (const k of [...tiles.keys()].slice(0, 300)) tiles.delete(k);
}

type Drag = { kind: "pan"; from: Point; view: View } | { kind: "box"; from: Point; to: Point } | { kind: "move"; from: Point; by: Point };

function Atlas({ m }: { m: MapState }) {
  const box = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState<Point | null>(null);
  const [view, setView] = useState<View>(seen.get());
  const [drag, setDrag] = useState<Drag | null>(null);
  const isDrawing = drawing.use();
  const to = goal.use();
  came.use();

  useLayoutEffect(() => {
    const observer = new ResizeObserver(([e]) => setSize([Math.max(1, e.contentRect.width), Math.max(1, e.contentRect.height)]));
    observer.observe(box.current!);
    return () => observer.disconnect();
  }, []);
  // The area of a map that is opened comes into view.
  const step = m.step;
  const first = m.area;
  useEffect(() => { if (size && step !== null && first) setView(around(first, size)); }, [step, !size]);
  useEffect(() => { if (size && to) { setView(around(to.area, size)); goal.set(null); } }, [to, !size]);
  useEffect(() => { const t = setTimeout(() => seen.set(view), 200); return () => clearTimeout(t); }, [view]);
  useEffect(() => {
    // Opening the map again gives what did not come another chance.
    for (const [k, t] of [...tiles]) if (!t && (tries.get(k) ?? 0) > RESTS.length) tiles.delete(k);
    tries.clear();
    return () => { drawing.set(false); wanted = []; };
  }, []);

  const [w, h] = size ?? [1, 1];
  const world = 256 * 2 ** view.z;
  const at = (e: { clientX: number; clientY: number }): Point => {
    const r = box.current!.getBoundingClientRect();
    return [view.x + (e.clientX - r.left - r.width / 2) / world, view.y + (e.clientY - r.top - r.height / 2) / world];
  };
  const here = ([x, y]: Point): Point => [(x - view.x) * world + w / 2, (y - view.y) * world + h / 2];
  const zoom = (by: number, about: Point) => setView((v) => {
    const z = Math.min(19, Math.max(1, v.z + by));
    const k = 2 ** (v.z - z);
    return { z, x: Math.min(1, Math.max(0, about[0] + (v.x - about[0]) * k)), y: Math.min(1, Math.max(0, about[1] + (v.y - about[1]) * k)) };
  });
  useEffect(() => {
    const el = box.current!;
    const wheel = (e: WheelEvent) => { e.preventDefault(); zoom(-e.deltaY * (e.ctrlKey ? 0.015 : 0.004), at(e)); };
    el.addEventListener("wheel", wheel, { passive: false });
    return () => el.removeEventListener("wheel", wheel);
  });

  // What is in view, and a coarser picture below it until it comes.
  const z = Math.min(19, Math.max(0, Math.round(view.z)));
  const list: { key: string; at: Point; side: number }[] = [];
  for (const deep of z >= 3 ? [z - 3, z] : [z]) {
    const [n, side] = [2 ** deep, world / 2 ** deep];
    const [x0, y0] = [Math.floor((view.x - w / 2 / world) * n), Math.floor((view.y - h / 2 / world) * n)];
    for (let y = Math.max(0, y0); y < n && (y / n - view.y) * world < h / 2; y++)
      for (let x = Math.max(0, x0); x < n && (x / n - view.x) * world < w / 2; x++) list.push({ key: `${m.servers.tiles} ${deep} ${x} ${y}`, at: here([x / n, y / n]), side });
  }
  const needs = size ? list.filter((t) => t.key.split(" ")[1] === String(z) && !tiles.has(t.key)).map((t) => t.key) : [];
  // Only once the map stands still, so that nothing is asked for that nobody looks at.
  useEffect(() => { const t = setTimeout(() => { wanted = needs; next(); }, 120); return () => clearTimeout(t); }, [needs.join("|")]);

  const corners = (a: Area): [Point, Point] => [onMap(a.north, a.west), onMap(a.south, a.east)];
  let shape: [Point, Point] | null = m.area ? corners(m.area) : null;
  if (drag?.kind === "box") shape = [[Math.min(drag.from[0], drag.to[0]), Math.min(drag.from[1], drag.to[1])], [Math.max(drag.from[0], drag.to[0]), Math.max(drag.from[1], drag.to[1])]];
  if (drag?.kind === "move" && shape) shape = shape.map(([x, y]) => [x + drag.by[0], y + drag.by[1]]) as [Point, Point];

  function press(e: PointerEvent, what?: Drag) {
    e.stopPropagation();
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    box.current!.setPointerCapture(e.pointerId);
    if (what) return setDrag(what);
    if (isDrawing && e.button === 0) return setDrag({ kind: "box", from: at(e), to: at(e) });
    setDrag({ kind: "pan", from: [e.clientX, e.clientY], view });
  }
  function move(e: PointerEvent) {
    if (!drag) return;
    if (drag.kind === "pan") {
      const { from, view: v } = drag;
      const keep = (n: number) => Math.min(1, Math.max(0, n));
      return setView({ z: v.z, x: keep(v.x - (e.clientX - from[0]) / world), y: keep(v.y - (e.clientY - from[1]) / world) });
    }
    const p = at(e);
    setDrag(drag.kind === "box" ? { ...drag, to: p } : { ...drag, by: [p[0] - drag.from[0], p[1] - drag.from[1]] });
  }
  function release(e: PointerEvent) {
    if (drag && drag.kind !== "pan" && shape && e.type === "pointerup") {
      const [a, b] = shape.map(here);
      if (Math.min(b[0] - a[0], b[1] - a[1]) > 4) {
        edit({ do: "area", area: between(...shape) });
        drawing.set(false);
      }
    }
    setDrag(null);
  }

  const [p, q]: Point[] = shape ? shape.map(here) : [[0, 0], [0, 0]];
  const grips: [Point, Point, string][] = shape
    ? [[p, shape[1], "nwse"], [[q[0], p[1]], [shape[0][0], shape[1][1]], "nesw"], [q, shape[0], "nwse"], [[p[0], q[1]], [shape[1][0], shape[0][1]], "nesw"]]
    : [];
  return (
    <div className="flat">
      <div ref={box} className="atlas" data-drawing={isDrawing} role="application" aria-label="Map. Drag to move it, scroll to zoom." onPointerDown={press} onPointerMove={move} onPointerUp={release} onPointerCancel={release} onContextMenu={(e) => e.preventDefault()}>
        {list.map((t) => {
          const src = tiles.get(t.key);
          const [x, y] = t.at.map(Math.round);
          return src && <img key={t.key} src={src} alt="" draggable={false} style={{ left: x, top: y, width: Math.round(t.at[0] + t.side) - x, height: Math.round(t.at[1] + t.side) - y }} />;
        })}
        {shape && (
          <svg>
            <path className="shade" fillRule="evenodd" d={`M0 0H${w}V${h}H0zM${p}H${q[0]}V${q[1]}H${p[0]}z`} />
            <rect className="area" data-wrong={!!m.problem && !drag} x={p[0]} y={p[1]} width={Math.max(0, q[0] - p[0])} height={Math.max(0, q[1] - p[1])} />
            {!isDrawing && <circle className="grip" style={{ cursor: "move" }} cx={(p[0] + q[0]) / 2} cy={(p[1] + q[1]) / 2} r={7} onPointerDown={(e) => press(e, { kind: "move", from: at(e), by: [0, 0] })} />}
            {!isDrawing && grips.map(([g, fixed, way], i) => <circle key={i} className="grip" style={{ cursor: `${way}-resize` }} cx={g[0]} cy={g[1]} r={6} onPointerDown={(e) => press(e, { kind: "box", from: fixed, to: at(e) })} />)}
          </svg>
        )}
      </div>
      <div className="zooms">
        <button aria-label="Closer" onClick={() => zoom(1, [view.x, view.y])}>+</button>
        <button aria-label="Farther" onClick={() => zoom(-1, [view.x, view.y])}>−</button>
        {m.area && <button title="Show the whole area" aria-label="Show the whole area" onClick={() => size && setView(around(m.area!, size))}>▣</button>}
      </div>
      <button className="credit" onClick={() => void showPage("copyright")}>© OpenStreetMap contributors</button>
    </div>
  );
}
