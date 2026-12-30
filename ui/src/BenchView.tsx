import { asRight } from "./system";
import { type PointerEvent, useEffect, useLayoutEffect, useRef, useState } from "react";
import { type Color, type End, type Gear, type Joint, type Link, mech, type MechState, newGesture, type Now, type PartRef, type Point, pose, type Track, tracks } from "./engine";
import { Icon } from "./fields";

export type MechTool = "edit" | "move" | "bar" | "pivot" | "gear";
type View = { x: number; y: number; mm: number };
type Drag =
  | { kind: "pan"; from: Point; view: View; part: boolean; moved: boolean; right?: { part?: PartRef } }
  /** Moves pivots, which changes the shape of parts. */
  | { kind: "place"; joints: [number, Point][]; from: Point; gesture: number; moved: boolean; weld: number | null }
  /** Pulls at a part, which keeps its shape. The engine remembers where it was grabbed. */
  | { kind: "pull"; hold: { joint: number } | { link: [number, Point] } }
  | { kind: "bar"; start: End; from: Point; to: Point; held: boolean };

export const partKey = (p: PartRef) => ("link" in p ? `link ${p.link}` : "gear" in p ? `gear ${p.gear}` : `pin ${p.pin}`);
const readPart = (key: string): PartRef => {
  const [kind, id] = key.split(" ");
  return { [kind]: Number(id) } as PartRef;
};
const near = (v: number, step: number) => Number((Math.round(v / step) * step).toFixed(3));
const add = (a: Point, b: Point): Point => [a[0] + b[0], a[1] + b[1]];
const sub = (a: Point, b: Point): Point => [a[0] - b[0], a[1] - b[1]];
const long = (a: Point) => Math.hypot(a[0], a[1]);
const turn = (p: Point, a: number): Point => [p[0] * Math.cos(a) - p[1] * Math.sin(a), p[0] * Math.sin(a) + p[1] * Math.cos(a)];
/** To the page, which measures down. */
const xy = (p: Point) => `${p[0]},${-p[1]}`;

export const gearRadius = (g: Gear, all: { module: number }) => ((g.own.module ?? all.module) * g.teeth * (g.kind === "rack" ? Math.PI : 1)) / 2;

function hull(points: Point[]): Point[] {
  const p = [...points].sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  const half = (list: Point[]) => {
    const out: Point[] = [];
    for (const q of list) {
      while (out.length > 1) {
        const [a, b] = out.slice(-2);
        if ((b[0] - a[0]) * (q[1] - b[1]) - (b[1] - a[1]) * (q[0] - b[0]) > 0) break;
        out.pop();
      }
      out.push(q);
    }
    return out.slice(0, -1);
  };
  return p.length < 3 ? p : [...half(p), ...half(p.reverse())];
}

/** Where everything is. While it runs, asked for anew with every picture. */
function useNow(m: MechState): Now | null {
  const [now, setNow] = useState<Now | null>(null);
  useEffect(() => {
    let on = true;
    const ask = async () => {
      const p = await pose();
      if (!on) return;
      setNow(p);
      if (m.playing) requestAnimationFrame(() => void ask());
    };
    void ask();
    return () => void (on = false);
  }, [m.playing, m.tick]);
  const fits = now && now.joints.length === m.mechanism.joints.length && now.angles.length === m.mechanism.links.length;
  return fits ? now : null;
}

/** The mechanism as lines and circles, which can be drawn, reshaped and moved here. */
export function BenchView({ m, tool, setTool, teeth, colors, grid, onMenu }: { grid: number; onMenu: (x: number, y: number) => void; m: MechState; tool: MechTool; setTool: (t: MechTool) => void; teeth: number; colors: Color[] }) {
  const step = grid || 0.01;
  const svg = useRef<SVGSVGElement>(null);
  const [size, setSize] = useState<Point>([400, 400]);
  const [view, setView] = useState<View>({ x: 0, y: 0, mm: 0.3 });
  const [drag, setDrag] = useState<Drag | null>(null);
  const [paths, setPaths] = useState<Track[]>([]);
  const follow = useRef(true);
  const now = useNow(m);
  const { joints, links, gears, settings, planes, meshes } = m.mechanism;

  useEffect(() => {
    let stale = false;
    if (!m.working) void tracks().then((t) => stale || setPaths(t));
    return () => void (stale = true);
  }, [m.revision, m.working]);
  useLayoutEffect(() => {
    const observer = new ResizeObserver(([e]) => setSize([Math.max(1, e.contentRect.width), Math.max(1, e.contentRect.height)]));
    observer.observe(svg.current!);
    return () => observer.disconnect();
  }, []);
  const fit = () => {
    if (!m.area) return;
    const [[x0, y0], [x1, y1]] = m.area;
    const mm = Math.max((x1 - x0) / (size[0] - 90), (y1 - y0) / (size[1] - 170), 0.1);
    setView({ x: (x0 + x1) / 2, y: -(y0 + y1) / 2, mm });
  };
  const opened = useRef(m.step);
  useEffect(() => {
    // A new one gets its step while it is drawn, and must not jump then.
    if (opened.current !== null || m.fits > 0) follow.current = true;
    opened.current = m.step;
  }, [m.step, m.fits]);
  const area = JSON.stringify(m.area);
  useEffect(() => {
    if (follow.current && !drag) fit();
  }, [area, size[0], size[1], !drag]);
  useEffect(() => setDrag(null), [tool]);

  const at = (e: { clientX: number; clientY: number }): Point => {
    const r = svg.current!.getBoundingClientRect();
    return [view.x + (e.clientX - r.left - r.width / 2) * view.mm, -(view.y + (e.clientY - r.top - r.height / 2) * view.mm)];
  };
  useEffect(() => {
    const el = svg.current!;
    const wheel = (e: WheelEvent) => {
      e.preventDefault();
      follow.current = false;
      const by = Math.exp(e.deltaY * (e.ctrlKey ? 0.01 : 0.002));
      const [x, up] = at(e);
      const y = -up;
      setView((v) => {
        const mm = Math.min(10, Math.max(0.01, v.mm * by));
        const k = mm / v.mm;
        return { mm, x: x + (v.x - x) * k, y: y + (v.y - y) * k };
      });
    };
    el.addEventListener("wheel", wheel, { passive: false });
    return () => el.removeEventListener("wheel", wheel);
  });

  const order = new Map(joints.map((j, i) => [j.id, i]));
  const spot = (id: number): Point => {
    const i = order.get(id);
    return i === undefined ? [0, 0] : (now?.joints[i] ?? joints[i].at);
  };
  const angle = (link: number) => now?.angles[links.findIndex((l) => l.id === link)] ?? 0;
  const level = (id: number) => Math.max(0, planes.findIndex((p) => p.id === id));
  const linkOf = (p: PartRef) => ("link" in p ? p.link : "gear" in p ? gears.find((g) => g.id === p.gear)?.link : undefined);
  const picked = new Set(m.picked.map(partKey));
  const touching = new Set(now?.touching.map(partKey));
  const hot = m.hot && partKey(m.hot);
  const px = view.mm;

  /** What a new bar, pivot or gear is attached to at a place on the screen. */
  function endAt(e: { clientX: number; clientY: number }): End {
    const key = document.elementFromPoint(e.clientX, e.clientY)?.closest<SVGElement>("[data-part]")?.dataset.part;
    const p = at(e);
    const free: Point = [near(p[0], step), near(p[1], step)];
    if (!key) return { at: free };
    const part = readPart(key);
    if ("pin" in part) return { joint: part.pin };
    const link = linkOf(part);
    return link === undefined ? { at: free } : { on: [link, free] };
  }
  const addBar = (a: End, b: End) => {
    const same = "joint" in a && "joint" in b && a.joint === b.joint;
    if (!same) mech({ do: "addBar", ends: [a, b] });
  };

  function press(e: PointerEvent, part?: PartRef) {
    e.stopPropagation();
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    svg.current!.setPointerCapture(e.pointerId);
    const from = at(e);
    // What is drawn by hand stays where the pointer put it.
    if (e.button === 0 && (part || tool !== "edit")) follow.current = false;
    const other = e.button !== 0 || asRight(e);
    const pan: Drag = { kind: "pan", from: [e.clientX, e.clientY], view, part: !!part || other, moved: false, right: other && e.button !== 1 ? { part } : undefined };
    if (other) return setDrag(pan);
    if (tool === "bar") {
      if (drag?.kind === "bar") {
        addBar(drag.start, endAt(e));
        return setDrag(null);
      }
      return setDrag({ kind: "bar", start: endAt(e), from, to: from, held: true });
    }
    if (tool === "pivot") {
      const end = endAt(e);
      if ("joint" in end) return mech({ do: "pick", parts: [{ pin: end.joint }], plane: null, extend: false });
      return mech({ do: "addJoint", at: end, fixed: "at" in end });
    }
    if (tool === "gear") return mech({ do: "addGear", at: endAt(e), teeth, kind: "wheel", snap: 12 * px });
    if (!part) return setDrag(pan);
    if (tool === "move") {
      const link = linkOf(part);
      if (!("pin" in part) && link === undefined) return;
      mech({ do: "grab" });
      return setDrag({ kind: "pull", hold: "pin" in part ? { joint: part.pin } : { link: [link!, from] } });
    }
    if (e.shiftKey || !picked.has(partKey(part))) mech({ do: "pick", parts: [part], plane: null, extend: e.shiftKey });
    if (e.shiftKey) return;
    const own = "pin" in part ? [part.pin] : (links.find((l) => l.id === linkOf(part))?.joints ?? []);
    setDrag({ kind: "place", joints: own.map((id) => [id, spot(id)]), from, gesture: newGesture(), moved: false, weld: null });
  }

  function move(e: PointerEvent) {
    if (!drag) return;
    if (drag.kind === "pan") {
      const by = sub([e.clientX, e.clientY], drag.from);
      if (!drag.moved && long(by) < 3) return;
      follow.current = false;
      if (!drag.moved) setDrag({ ...drag, moved: true });
      return setView({ mm: drag.view.mm, x: drag.view.x - by[0] * drag.view.mm, y: drag.view.y - by[1] * drag.view.mm });
    }
    const p = at(e);
    if (drag.kind === "bar") return setDrag({ ...drag, to: p });
    if (drag.kind === "pull") return mech({ do: "pull", hold: drag.hold, to: p });
    const by = sub(p, drag.from);
    if (!drag.moved && long(by) < 3 * px) return;
    if (!drag.moved) mech({ do: "grab" });
    const first = drag.joints[0][1];
    const to: Point = [near(first[0] + by[0], step), near(first[1] + by[1], step)];
    const shift = sub(to, first);
    // A single pivot can be dropped on another one to join them.
    const own = drag.joints.map((j) => j[0]);
    const close = own.length === 1 && !gears.some((g) => links.find((l) => l.id === g.link)?.joints[0] === own[0])
      ? joints.find((j) => !own.includes(j.id) && long(sub(spot(j.id), p)) < 9 * px && !links.some((l) => l.joints.includes(j.id) && l.joints.includes(own[0])))
      : undefined;
    setDrag({ ...drag, moved: true, weld: close?.id ?? null });
    mech({ do: "place", joints: drag.joints.map(([id, q]) => [id, close ? spot(close.id) : add(q, shift)]), snap: close ? 0 : 12 * px }, drag.gesture);
  }

  function release(e: PointerEvent) {
    if (!drag) return;
    if (drag.kind === "bar") {
      // Held down it ends here, clicked it ends with the next click.
      if (long(sub(at(e), drag.from)) < 4 * px) return drag.held ? setDrag({ ...drag, held: false }) : undefined;
      if (!drag.held) return;
      addBar(drag.start, endAt(e));
    }
    if (drag.kind === "pan" && !drag.moved && !drag.part) mech({ do: "pick", parts: [], plane: null, extend: false });
    if (drag.kind === "pan" && !drag.moved && drag.right) {
      const { part } = drag.right;
      if (!part || !picked.has(partKey(part))) mech({ do: "pick", parts: part ? [part] : [], plane: null, extend: false });
      onMenu(e.clientX, e.clientY);
    }
    if (drag.kind === "pull") mech({ do: "release" });
    if (drag.kind === "place" && drag.moved) {
      if (drag.weld !== null) mech({ do: "weld", from: drag.joints[0][0], to: drag.weld });
      mech({ do: "release" });
    }
    setDrag(null);
  }

  const props = (p: PartRef) => ({
    "data-part": partKey(p),
    "data-picked": picked.has(partKey(p)),
    "data-hot": hot === partKey(p),
    "data-touching": touching.has(partKey(p)),
    onPointerDown: (e: PointerEvent) => press(e, p),
  });
  const css = (c: number) => colors[c]?.[1];

  function drawLink(l: Link) {
    const pts = hull(l.joints.map(spot));
    const stuck = m.blocked?.links.includes(l.id);
    return (
      <g key={`l${l.id}`} className="part" style={{ color: css(l.own.color ?? settings.color ?? l.color) }} data-stuck={stuck} {...props({ link: l.id })}>
        <polygon className="halo" points={pts.map(xy).join(" ")} strokeWidth={(l.own.width ?? settings.bar) + 5 * px} />
        <polygon className="bar-shape" points={pts.map(xy).join(" ")} strokeWidth={l.own.width ?? settings.bar} />
      </g>
    );
  }

  function drawGear(g: Gear) {
    const link = links.find((l) => l.id === g.link);
    if (!link) return null;
    const r = gearRadius(g, settings);
    const module = g.own.module ?? settings.module;
    const bar = link.own.width ?? settings.bar;
    const a = angle(g.link);
    const stuck = m.blocked?.links.includes(g.link);
    const shared = { className: "part gear", style: { color: css(g.own.color ?? settings.color ?? g.color) }, "data-stuck": stuck, ...props({ gear: g.id }) };
    if (g.kind === "rack") {
      const [p, q] = [spot(link.joints[0]), spot(link.joints[1])];
      const d = sub(q, p);
      const u: Point = [d[0] / long(d), d[1] / long(d)];
      const other = meshes.find((t) => t.includes(g.id))?.find((id) => id !== g.id);
      const wheel = gears.find((x) => x.id === other);
      const c = wheel && spot(links.find((l) => l.id === wheel.link)!.joints[0]);
      const above = !c || u[0] * (c[1] - p[1]) - u[1] * (c[0] - p[0]) > 0;
      const up: Point = above ? [-u[1], u[0]] : [u[1], -u[0]];
      const rise = bar / 2 + module;
      const on = (along: number, high: number): Point => [
        (p[0] + q[0]) / 2 + u[0] * along + up[0] * high,
        (p[1] + q[1]) / 2 + u[1] * along + up[1] * high,
      ];
      const pitch = Math.PI * module;
      // The first tooth from the left end, seen from the first pivot.
      const start = -r + long(d) / 2 - (g.angle / (2 * Math.PI)) * pitch;
      return (
        <g key={`g${g.id}`} {...shared}>
          <polygon className="disc" points={[on(-r, rise), on(r, rise), on(r, -bar / 2), on(-r, -bar / 2)].map(xy).join(" ")} />
          <line className="teeth" x1={on(-r, rise)[0]} y1={-on(-r, rise)[1]} x2={on(r, rise)[0]} y2={-on(r, rise)[1]}
            strokeWidth={module * 1.6} strokeDasharray={`${pitch / 2} ${pitch / 2}`} strokeDashoffset={start + pitch / 4} />
        </g>
      );
    }
    const c = spot(link.joints[0]);
    const tooth = (2 * Math.PI * r) / g.teeth;
    const outer = r + module * 1.25 + bar / 2;
    return (
      <g key={`g${g.id}`} {...shared} transform={`translate(${c[0]} ${-c[1]}) rotate(${(-(a + g.angle) * 180) / Math.PI})`}>
        {g.kind === "ring" ? (
          <circle className="rim" r={(r + outer) / 2} strokeWidth={outer - r} />
        ) : (
          <circle className="disc" r={r} />
        )}
        <circle className="teeth" r={r} strokeWidth={module * 1.6} strokeDasharray={`${tooth / 2} ${tooth / 2}`} strokeDashoffset={tooth / 4} />
        {g.kind === "wheel" && <line className="spoke" x1={0} y1={0} x2={r - module} y2={0} />}
      </g>
    );
  }

  function drawRail(j: Joint) {
    if (!j.rail || !("ground" in j.rail)) return null;
    const a = (j.rail.ground * Math.PI) / 180;
    // The slot is where it slides, also while the pivot is somewhere else.
    const [p, q] = [turn([-40 * px, 0], a), turn([40 * px, 0], a)].map((d) => add(spot(j.id), d));
    return <line key={`r${j.id}`} className="slot" x1={p[0]} y1={-p[1]} x2={q[0]} y2={-q[1]} />;
  }

  function drawJoint(j: Joint) {
    const p = spot(j.id);
    const r = Math.max((j.own.pin ?? settings.pin) / 2, 5 * px);
    const stuck = m.blocked?.joints.includes(j.id);
    return (
      <g key={`j${j.id}`} className="pivot" transform={`translate(${p[0]} ${-p[1]})`} data-fixed={j.fixed} data-stuck={stuck} data-target={drag?.kind === "place" && drag.weld === j.id} {...props({ pin: j.id })}>
        {j.fixed && <path className="ground" d={`M0 0L${1.7 * r} ${2.6 * r}H${-1.7 * r}Z`} />}
        <circle className="reach" r={r * 1.7} />
        <circle className="dot" r={r} />
        <text x={r * 1.5} y={-r * 1.3} fontSize={11 * px}>{j.name}</text>
      </g>
    );
  }

  const shapes = [
    ...links.filter((l) => m.bars.includes(l.id)).map((l) => ({ z: level(l.plane) * 2 + 1, draw: () => drawLink(l) })),
    ...gears.map((g) => ({ z: level(g.plane) * 2, draw: () => drawGear(g) })),
  ].sort((a, b) => a.z - b.z);
  const [w, h] = [size[0] * view.mm, size[1] * view.mm];
  const barFrom = drag?.kind === "bar" ? ("joint" in drag.start ? spot(drag.start.joint) : drag.from) : null;
  const time = m.playing ? (now?.time ?? 0) : m.time;
  const still = m.end === 0;

  return (
    <>
      <div className="flat bench" data-tool={tool}>
        <svg
          ref={svg}
          role="application"
          aria-label="Flat view"
          viewBox={`${view.x - w / 2} ${view.y - h / 2} ${w} ${h}`}
          onPointerDown={(e) => press(e)}
          onPointerMove={move}
          onPointerUp={release}
          onPointerCancel={() => setDrag(null)}
          onContextMenu={(e) => e.preventDefault()}
        >
          <line className="origin" x1={view.x - w} x2={view.x + w} y1={0} y2={0} />
          <line className="origin" y1={view.y - h} y2={view.y + h} x1={0} x2={0} />
          {joints.map(drawRail)}
          {shapes.map((s) => s.draw())}
          {paths.map((t) => <polyline key={t.joint} className="track" points={t.points.map(xy).join(" ")} />)}
          {joints.map(drawJoint)}
          {drag?.kind === "bar" && barFrom && <line className="new-bar" x1={barFrom[0]} y1={-barFrom[1]} x2={drag.to[0]} y2={-drag.to[1]} />}
        </svg>
        <div className="bar">
          <button onClick={() => ((follow.current = true), fit())}>Fit flat view</button>
          {tool !== "edit" && <button onClick={() => setTool("edit")}>{TIPS[tool]} (Esc)</button>}
        </div>
        <div className="player" role="group" aria-label="Motion">
          <button disabled={still} title="Run or pause (Space)" aria-label={m.playing ? "Pause" : "Run"} onClick={() => mech({ do: "play", on: !m.playing })}>
            <Icon name={m.playing ? "pause" : "play"} />
          </button>
          <button disabled={still} title="A little back (Left arrow)" aria-label="Step back" onClick={() => mech({ do: "seek", time: time - m.end / 120 })}><Icon name="step-back" /></button>
          <button disabled={still} title="A little on (Right arrow)" aria-label="Step forward" onClick={() => mech({ do: "seek", time: time + m.end / 120 })}><Icon name="step-on" /></button>
          <div className="scrub">
            <input type="range" aria-label="Moment in the motion" disabled={still} min={0} max={m.end || 1} step={(m.end || 1) / 1000} value={time} onChange={(e) => mech({ do: "seek", time: Number(e.target.value) })} />
            {!still && m.hits.flatMap((x) => x.times.map(([a, b], i) => (
              <i key={`${partKey(x.a)}${partKey(x.b)}${i}`} style={{ left: `${(a / m.end) * 100}%`, width: `${Math.max(0.6, ((b - a) / m.end) * 100)}%` }} />
            )))}
          </div>
          <output>{time.toFixed(1)} s</output>
          <select aria-label="Speed" value={m.speed} onChange={(e) => mech({ do: "speed", speed: Number(e.target.value) })}>
            {[0.1, 0.25, 0.5, 1, 2, 4, 8].map((s) => <option key={s} value={s}>{s}×</option>)}
          </select>
        </div>
      </div>
      {joints.length === 0 && <p className="start">Choose a ready-made mechanism on the left, or draw one: put down fixed pivots, then connect pivots with bars.</p>}
    </>
  );
}

const TIPS: Record<MechTool, string> = {
  edit: "",
  move: "Drag any part to move it by hand",
  bar: "Click or drag from pivot to pivot",
  pivot: "Click for a fixed pivot, or on a part",
  gear: "Click where the gear goes",
};
