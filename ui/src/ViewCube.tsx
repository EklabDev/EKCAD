import { type PointerEvent, useEffect, useRef, useState } from "react";
import { look, send } from "./engine";

type V3 = [number, number, number];
const dot = (a: V3, b: V3) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const sum = (a: V3, b: V3, k: number): V3 => [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k];

/** Each side: its name, the way it faces, and what is right and up on it. */
const SIDES: [string, V3, V3, V3][] = [
  ["Top", [0, 0, 1], [1, 0, 0], [0, 1, 0]],
  ["Bottom", [0, 0, -1], [1, 0, 0], [0, -1, 0]],
  ["Front", [0, -1, 0], [1, 0, 0], [0, 0, 1]],
  ["Back", [0, 1, 0], [-1, 0, 0], [0, 0, 1]],
  ["Right", [1, 0, 0], [0, 1, 0], [0, 0, 1]],
  ["Left", [-1, 0, 0], [0, -1, 0], [0, 0, 1]],
];
/** Where the middle of a side ends and its edges and corners begin. */
const CUTS = [-1, -0.56, 0.56, 1];
const SIZE = 27;

function nameOf(d: V3) {
  const words = [d[2] > 0 ? "top" : d[2] < 0 ? "bottom" : "", d[1] < 0 ? "front" : d[1] > 0 ? "back" : "", d[0] > 0 ? "right" : d[0] < 0 ? "left" : ""].filter(Boolean).join(" ");
  return words[0].toUpperCase() + words.slice(1);
}

function turnTo(d: V3) {
  const flat = Math.hypot(d[0], d[1]);
  // From above and below, the front is at the bottom of the view.
  send({ type: "turn", yaw: flat === 0 ? -Math.PI / 2 : Math.atan2(d[1], d[0]), pitch: Math.atan2(d[2], flat) });
}

/** Follows the view: at once while something happens, and seldom otherwise. */
function useLook(): [number, number] {
  const [now, setNow] = useState<[number, number]>([-1.05, 0.55]);
  useEffect(() => {
    let on = true;
    let busy = 0;
    let timer = 0;
    const ask = async () => {
      const [yaw, pitch] = await look().catch(() => [NaN, NaN] as [number, number]);
      if (!on) return;
      if (Number.isFinite(yaw)) setNow((old) => (old[0] === yaw && old[1] === pitch ? old : ((busy = Math.max(busy, Date.now() + 200)), [yaw, pitch])));
      if (Date.now() < busy) requestAnimationFrame(() => void ask());
      else timer = window.setTimeout(() => void ask(), 200);
    };
    const wake = (e: Event) => {
      if (e.type === "pointermove" && !(e as globalThis.PointerEvent).buttons) return;
      busy = Date.now() + 500;
    };
    const events = ["pointerdown", "pointermove", "pointerup", "keydown"];
    events.forEach((n) => window.addEventListener(n, wake, true));
    void ask();
    return () => {
      on = false;
      clearTimeout(timer);
      events.forEach((n) => window.removeEventListener(n, wake, true));
    };
  }, []);
  return now;
}

/** Shows how the view is turned, and turns it: by a click on a side, an edge or a corner, or by dragging. */
export function ViewCube({ perspective }: { perspective: boolean }) {
  const [yaw, pitch] = useLook();
  const drag = useRef<{ x: number; y: number; moved: boolean } | null>(null);
  const right: V3 = [-Math.sin(yaw), Math.cos(yaw), 0];
  const back: V3 = [Math.cos(yaw) * Math.cos(pitch), Math.sin(yaw) * Math.cos(pitch), Math.sin(pitch)];
  const up: V3 = [-Math.cos(yaw) * Math.sin(pitch), -Math.sin(yaw) * Math.sin(pitch), Math.cos(pitch)];
  const put = (p: V3) => [dot(p, right) * SIZE, -dot(p, up) * SIZE];

  const press = (e: PointerEvent) => {
    if (e.button !== 0) return;
    drag.current = { x: e.clientX, y: e.clientY, moved: false };
  };
  const move = (e: PointerEvent<SVGSVGElement>) => {
    const d = drag.current;
    if (!d || !e.buttons) return;
    const by: [number, number] = [e.clientX - d.x, e.clientY - d.y];
    if (!d.moved && Math.hypot(...by) < 4) return;
    if (!d.moved) e.currentTarget.setPointerCapture(e.pointerId);
    drag.current = { x: e.clientX, y: e.clientY, moved: true };
    send({ type: "orbit", by: [by[0] * 1.5, by[1] * 1.5] });
  };
  const pick = (d: V3) => !drag.current?.moved && turnTo(d);

  return (
    <div className="cube" role="group" aria-label="View">
      <svg viewBox="-48 -48 96 96" onPointerDown={press} onPointerMove={move} onContextMenu={(e) => e.preventDefault()}>
        {SIDES.filter(([, n]) => dot(n, back) > 0.01).map(([name, n, u, v]) => {
          const [ux, uy] = put(u);
          const [vx, vy] = put(v);
          const [cx, cy] = put(n);
          return (
            <g key={name} className="side-of-cube">
              {[0, 1, 2].flatMap((i) =>
                [0, 1, 2].map((j) => {
                  const d = sum(sum(n, u, i - 1), v, j - 1);
                  const corners = [[i, j], [i + 1, j], [i + 1, j + 1], [i, j + 1]].map(([a, b]) => put(sum(sum(n, u, CUTS[a]), v, CUTS[b])).join());
                  const middle = i === 1 && j === 1;
                  return (
                    <polygon
                      key={`${i}${j}`}
                      points={corners.join(" ")}
                      role="button"
                      aria-label={`View from ${nameOf(d).toLowerCase()}`}
                      tabIndex={middle ? 0 : -1}
                      onClick={() => pick(d)}
                      onKeyDown={(e) => (e.key === "Enter" || e.key === " ") && (e.preventDefault(), e.stopPropagation(), turnTo(d))}
                    >
                      <title>{nameOf(d)}</title>
                    </polygon>
                  );
                }),
              )}
              <text transform={`matrix(${ux / SIZE} ${uy / SIZE} ${-vx / SIZE} ${-vy / SIZE} ${cx} ${cy})`} aria-hidden="true">{name}</text>
              <polygon className="rim" points={[[-1, -1], [1, -1], [1, 1], [-1, 1]].map(([a, b]) => put(sum(sum(n, u, a), v, b)).join()).join(" ")} />
            </g>
          );
        })}
      </svg>
      <div className="cube-tools">
        <button aria-label="Home view" title="Home view" onClick={() => send({ type: "resetView" })}>
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2 8l6-5 6 5M4 7v6h8V7" /></svg>
        </button>
        <button aria-label="Fit everything in view" title="Fit (F)" onClick={() => send({ type: "fit" })}>
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2 5V2h3M11 2h3v3M14 11v3h-3M5 14H2v-3M6 6h4v4H6z" /></svg>
        </button>
        <button aria-label="Zoom in" title="Zoom in" onClick={() => send({ type: "zoom", by: -110 })}>
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3v10M3 8h10" /></svg>
        </button>
        <button aria-label="Zoom out" title="Zoom out" onClick={() => send({ type: "zoom", by: 110 })}>
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 8h10" /></svg>
        </button>
        <button aria-label="Perspective" aria-pressed={perspective} title={perspective ? "With perspective. Click for a flat view." : "Flat view. Click for perspective."} onClick={() => send({ type: "perspective", on: !perspective })}>
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d={perspective ? "M5 3h6l3 10H2zM3.500 8h9M8 3v10" : "M3 3h10v10H3zM3 8h10M8 3v10"} /></svg>
        </button>
      </div>
    </div>
  );
}
