import { asRight } from "./system";
import { type PointerEvent, useEffect, useLayoutEffect, useRef, useState } from "react";
import { type Color, type Art, type Mount, newGesture, type Outlines, outlines, type Point, type Pose, sign as edit, type SignState, type Spot } from "./engine";
import { wholeArt } from "./Sign";

type Place = Pick<Pose, "at" | "turn" | "scale">;
type Drag =
  | { kind: "pan"; from: Point; view: View; spot?: Spot; right: boolean; moved: boolean }
  | { kind: "box"; from: Point; to: Point; extend: boolean }
  | { kind: "art"; art: Art; from: Point; gesture: number; moved: boolean }
  | { kind: "scale" | "turn"; art: Art; from: Point; gesture: number }
  | { kind: "mount"; mount: Mount; from: Point; gesture: number };
type View = { x: number; y: number; mm: number };

const key = (s: Spot) => s.join(" ");
const near = (v: number, step: number) => Number((Math.round(v / step) * step).toFixed(3));
/** From artwork to the page. SVG measures down, so turns and heights are the other way round. */
const matrix = (p: Place) => new DOMMatrix().translate(p.at[0], -p.at[1]).rotate(-p.turn).scale(p.scale);

/** The sign seen from above. Clicking picks segments, dragging moves artwork. */
export function FlatView({ sign, colors, grid, onMenu }: { sign: SignState; colors: Color[]; grid: number; onMenu: (x: number, y: number) => void }) {
  const step = grid || 0.01;
  const svg = useRef<SVGSVGElement>(null);
  const [size, setSize] = useState<Point>([400, 400]);
  const [view, setView] = useState<View>({ x: 0, y: 0, mm: 0.25 });
  const [lines, setLines] = useState<Outlines | null>(null);
  const [drag, setDrag] = useState<Drag | null>(null);
  const [guides, setGuides] = useState<[number | null, number | null]>([null, null]);
  // Keeps all of the sign in view until the user moves the view.
  const follow = useRef(true);

  useEffect(() => {
    let stale = false;
    void outlines().then((o) => stale || setLines(o));
    return () => void (stale = true);
  }, [sign.revision]);
  useLayoutEffect(() => {
    const observer = new ResizeObserver(([e]) => setSize([Math.max(1, e.contentRect.width), Math.max(1, e.contentRect.height)]));
    observer.observe(svg.current!);
    return () => observer.disconnect();
  }, []);

  const fit = () => {
    const [[x0, y0], [x1, y1]] = sign.bounds;
    const mm = Math.max((x1 - x0) / (size[0] - 70), (y1 - y0) / (size[1] - 110), 0.01);
    setView({ x: (x0 + x1) / 2, y: -(y0 + y1) / 2, mm });
  };
  useEffect(() => void (follow.current = true), [sign.step]);
  useEffect(() => {
    if (sign.revision > 0 && follow.current && !drag) fit();
  }, [sign.revision, sign.step, size[0], size[1], !drag]);

  const at = (e: { clientX: number; clientY: number }): Point => {
    const r = svg.current!.getBoundingClientRect();
    return [view.x + (e.clientX - r.left - r.width / 2) * view.mm, view.y + (e.clientY - r.top - r.height / 2) * view.mm];
  };
  useEffect(() => {
    const el = svg.current!;
    const wheel = (e: WheelEvent) => {
      e.preventDefault();
      follow.current = false;
      const by = Math.exp(e.deltaY * (e.ctrlKey ? 0.01 : 0.002));
      const [x, y] = at(e);
      setView((v) => {
        const mm = Math.min(5, Math.max(0.005, v.mm * by));
        const k = mm / v.mm;
        return { mm, x: x + (v.x - x) * k, y: y + (v.y - y) * k };
      });
    };
    el.addEventListener("wheel", wheel, { passive: false });
    return () => el.removeEventListener("wheel", wheel);
  });

  const art = wholeArt(sign);
  const picked = new Set(sign.picked.map(key));
  const segments = new Map(sign.segments.map((s) => [key(s.spot), s]));

  function press(e: PointerEvent, what?: { spot?: Spot; mount?: Mount; grip?: "scale" | "turn" }) {
    e.stopPropagation();
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    svg.current!.setPointerCapture(e.pointerId);
    const from = at(e);
    if (e.button !== 0 || asRight(e)) return setDrag({ kind: "pan", from: [e.clientX, e.clientY], view, spot: what?.spot, right: e.button !== 1, moved: false });
    const gesture = newGesture();
    if (what?.mount) return setDrag({ kind: "mount", mount: what.mount, from, gesture });
    if (what?.grip && art) return setDrag({ kind: what.grip, art, from, gesture });
    const spot = what?.spot;
    if (spot && (e.shiftKey || !picked.has(key(spot)))) edit({ do: "pick", spots: [spot], extend: e.shiftKey });
    const own = spot && !e.shiftKey && sign.sign.art.find((a) => a.id === spot[0]);
    if (own) return setDrag({ kind: "art", art: own, from, gesture, moved: false });
    if (!spot && !e.shiftKey) edit({ do: "pick", spots: [], extend: false });
    setDrag({ kind: "box", from, to: from, extend: e.shiftKey });
  }

  function move(e: PointerEvent) {
    if (!drag) return;
    if (drag.kind === "pan") {
      const { from, view: v } = drag;
      if (!drag.moved && Math.hypot(e.clientX - from[0], e.clientY - from[1]) < 4) return;
      if (!drag.moved) setDrag({ ...drag, moved: true });
      follow.current = false;
      return setView({ mm: v.mm, x: v.x - (e.clientX - from[0]) * v.mm, y: v.y - (e.clientY - from[1]) * v.mm });
    }
    const p = at(e);
    if (drag.kind === "box") return setDrag({ ...drag, to: p });
    const by: Point = [p[0] - drag.from[0], drag.from[1] - p[1]];
    if (drag.kind === "mount") {
      const to: Point = [near(drag.mount.at[0] + by[0], step), near(drag.mount.at[1] + by[1], step)];
      return edit({ do: "setMount", mount: { ...drag.mount, at: to } }, drag.gesture);
    }
    const a = drag.art;
    if (drag.kind === "art") {
      if (!drag.moved && Math.hypot(...by) < 3 * view.mm) return;
      if (!drag.moved) setDrag({ ...drag, moved: true });
      // The middle lines up with other artwork and with the origin.
      const lined: [number | null, number | null] = [null, null];
      const to = [0, 1].map((k) => {
        const free = a.at[k] + by[k];
        const others = [0, ...sign.sign.art.filter((o) => o.id !== a.id).map((o) => o.at[k])];
        const close = others.find((o) => Math.abs(o - free) < 6 * view.mm);
        if (close !== undefined) lined[k] = close;
        return close ?? near(free, step);
      }) as Point;
      setGuides(lined);
      return edit({ do: "setArt", art: a.id, at: to }, drag.gesture);
    }
    const center = [a.at[0], -a.at[1]];
    const arm = (q: Point) => [q[0] - center[0], q[1] - center[1]];
    const [u, v] = [arm(drag.from), arm(p)];
    if (drag.kind === "scale") {
      const scale = near((a.scale * Math.hypot(...v)) / Math.max(1e-6, Math.hypot(...u)), 0.01);
      return edit({ do: "setArt", art: a.id, scale: Math.max(0.01, scale) }, drag.gesture);
    }
    const turned = ((Math.atan2(u[1], u[0]) - Math.atan2(v[1], v[0])) * 180) / Math.PI;
    edit({ do: "setArt", art: a.id, turn: near(a.turn + turned, e.shiftKey ? 1 : 5) }, drag.gesture);
  }

  function release(e: PointerEvent) {
    if (drag?.kind === "pan" && drag.right && !drag.moved && e.type === "pointerup") {
      const { spot } = drag;
      if (!spot || !picked.has(key(spot))) edit({ do: "pick", spots: spot ? [spot] : [], extend: false });
      onMenu(e.clientX, e.clientY);
    }
    if (drag?.kind === "box") {
      const [x0, x1] = [drag.from[0], drag.to[0]].sort((a, b) => a - b);
      const [y0, y1] = [drag.from[1], drag.to[1]].sort((a, b) => a - b);
      if (x1 - x0 > 3 * view.mm || y1 - y0 > 3 * view.mm) {
        const spots = [...svg.current!.querySelectorAll<SVGPathElement>("path[data-spot]")]
          .filter((el) => {
            const b = el.getBBox();
            return b.x >= x0 && b.x + b.width <= x1 && b.y >= y0 && b.y + b.height <= y1;
          })
          .map((el) => el.dataset.spot!.split(" ").map(Number) as Spot)
          .filter((s) => s[0] !== 0);
        const add = drag.extend ? spots.filter((s) => !picked.has(key(s))) : spots;
        if (add.length > 0 || !drag.extend) edit({ do: "pick", spots: add, extend: drag.extend });
      }
    }
    setDrag(null);
    setGuides([null, null]);
  }

  // Until a moved piece has been worked out again, its old outlines are shown in the new place.
  const shift = (id: number) => {
    const now = sign.sign.art.find((a) => a.id === id);
    const old = lines?.poses.find((p) => p.art === id);
    if (!now || !old || (now.at[0] === old.at[0] && now.at[1] === old.at[1] && now.turn === old.turn && now.scale === old.scale)) return undefined;
    return matrix(now).multiply(matrix(old).inverse()).toString();
  };
  const pose = art && lines?.poses.find((p) => p.art === art.id);
  const frame = art && pose && (() => {
    const [[x0, y0], [x1, y1]] = pose.corners;
    const m = matrix(art);
    const put = (x: number, y: number) => m.transformPoint(new DOMPoint(x, -y));
    const top = put((x0 + x1) / 2, y1);
    const up = ((art.turn + 90) * Math.PI) / 180;
    return {
      corners: [put(x0, y0), put(x1, y0), put(x1, y1), put(x0, y1)],
      top,
      knob: { x: top.x + Math.cos(up) * 24 * view.mm, y: top.y - Math.sin(up) * 24 * view.mm },
    };
  })();
  const [w, h] = [size[0] * view.mm, size[1] * view.mm];
  const grip = 4.5 * view.mm;

  return (
    <>
      <div className="flat">
        <svg
          ref={svg}
          role="application"
          aria-label="Flat view"
          viewBox={`${view.x - w / 2} ${view.y - h / 2} ${w} ${h}`}
          onPointerDown={(e) => press(e)}
          onPointerMove={move}
          onPointerUp={release}
          onPointerCancel={release}
          onContextMenu={(e) => e.preventDefault()}
        >
          <line className="origin" x1={view.x - w} x2={view.x + w} y1={0} y2={0} />
          <line className="origin" y1={view.y - h} y2={view.y + h} x1={0} x2={0} />
          {lines?.segments.map(([spot, d]) => {
            const s = segments.get(key(spot));
            const through = s?.look.height === "through";
            return (
              <path
                key={key(spot)}
                className="seg"
                d={d}
                fillRule="evenodd"
                fill={through ? "#14161a" : s ? colors[s.color]?.[1] : "#888"}
                data-spot={key(spot)}
                data-picked={picked.has(key(spot))}
                data-hot={!!sign.hot && key(sign.hot) === key(spot)}
                transform={spot[0] > 0 ? shift(spot[0]) : undefined}
                onPointerDown={(e) => press(e, { spot })}
                onDoubleClick={() => spot[0] > 0 && edit({ do: "pickArt", art: spot[0] })}
              />
            );
          })}
          {lines?.thin.map((d, i) => <path key={i} className="thin" d={d} fillRule="evenodd" />)}
          {sign.sign.mounts.map((m) => (
            <circle key={m.id} className="mount" cx={m.at[0]} cy={-m.at[1]} r={m.size / 2} onPointerDown={(e) => press(e, { mount: m })} />
          ))}
          {frame && (
            <>
              <polygon className="frame" points={frame.corners.map((p) => `${p.x},${p.y}`).join(" ")} />
              <line className="guide" x1={frame.top.x} y1={frame.top.y} x2={frame.knob.x} y2={frame.knob.y} />
              {frame.corners.map((p, i) => (
                <rect key={i} className="grip" x={p.x - grip} y={p.y - grip} width={grip * 2} height={grip * 2} onPointerDown={(e) => press(e, { grip: "scale" })} />
              ))}
              <circle className="grip" cx={frame.knob.x} cy={frame.knob.y} r={grip * 1.1} onPointerDown={(e) => press(e, { grip: "turn" })} />
            </>
          )}
          {guides[0] !== null && <line className="guide" x1={guides[0]} x2={guides[0]} y1={view.y - h} y2={view.y + h} />}
          {guides[1] !== null && <line className="guide" y1={-guides[1]} y2={-guides[1]} x1={view.x - w} x2={view.x + w} />}
          {drag?.kind === "box" && (
            <rect
              className="marquee"
              x={Math.min(drag.from[0], drag.to[0])}
              y={Math.min(drag.from[1], drag.to[1])}
              width={Math.abs(drag.to[0] - drag.from[0])}
              height={Math.abs(drag.to[1] - drag.from[1])}
            />
          )}
        </svg>
        <div className="bar">
          <button onClick={() => ((follow.current = true), fit())}>Fit flat view</button>
        </div>
      </div>
      {sign.step === null && <p className="start">Add text, a shape, a drawing or a picture on the left to start a sign.</p>}
    </>
  );
}
