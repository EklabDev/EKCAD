import { type ReactNode, useEffect, useLayoutEffect, useState } from "react";
import { send } from "./engine";

export type Column = { key: string; title: string; panel: ReactNode };

const WIDE = 264;
const STRIP = 28;
const TOOLS = 244;
/** The view keeps at least this much. */
const VIEW = 430;
const KEPT = "ekcad.columns.closed";

function useClosed(): [string[], (key: string, closed: boolean) => void] {
  const [closed, setClosed] = useState<string[]>(() => {
    try {
      const kept = JSON.parse(localStorage.getItem(KEPT) ?? "[]");
      return Array.isArray(kept) ? kept.filter((k) => typeof k === "string") : [];
    } catch {
      return [];
    }
  });
  const put = (key: string, on: boolean) => {
    const next = on ? [...new Set([...closed, key])] : closed.filter((k) => k !== key);
    setClosed(next);
    localStorage.setItem(KEPT, JSON.stringify(next));
  };
  return [closed, put];
}

function useWidth() {
  const [width, setWidth] = useState(window.innerWidth);
  useEffect(() => {
    const listen = () => setWidth(window.innerWidth);
    window.addEventListener("resize", listen);
    return () => window.removeEventListener("resize", listen);
  }, []);
  return width;
}

/**
 * Properties side by side: what counts for everything at the edge of the
 * window, then what is selected, then what is selected in that. Each one can
 * be closed. Columns of a selection lie over the view: if they pushed it
 * aside, everything would move under the pointer at each click. With `fixed`
 * they all have a place of their own, which must then always be in the list.
 * The picture stays in the middle of what the column `reserve` leaves free,
 * whether there is a selection or not.
 */
export function Columns({ list, fixed, reserve }: { list: Column[]; fixed: boolean; reserve?: string }) {
  const [closed, close] = useClosed();
  const [last, setLast] = useState<string | null>(null);
  const keys = list.map((c) => c.key).join();
  useEffect(() => setLast(null), [keys]);
  const room = Math.max(1, Math.floor((useWidth() - TOOLS - VIEW) / WIDE));
  const whole = list[list.length - 1];
  const above = fixed ? [] : list.slice(0, -1);
  // Where there is no room for all, the one opened last wins, then the deepest.
  const fit = (some: Column[], n: number) => {
    const wanted = some.filter((c) => !closed.includes(c.key)).map((c) => c.key);
    return [...wanted.filter((k) => k === last), ...wanted.filter((k) => k !== last)].slice(0, n);
  };
  const open = new Set(fixed ? fit(list, room) : [...fit(above, Math.max(1, room - 1)), ...fit([whole], 1)]);
  const cover = above.reduce((sum, c) => sum + (open.has(c.key) ? WIDE : STRIP), 0);
  // What floats at the right side of the view moves out of the way.
  useLayoutEffect(() => document.documentElement.style.setProperty("--cover", `${cover}px`), [cover]);
  const width = reserve ? (closed.includes(reserve) ? STRIP : WIDE) : 0;
  useEffect(() => send({ type: "cover", width }), [width]);

  const show = (c: Column) =>
    open.has(c.key) ? (
      <div key={c.key} className="column" role="group" aria-label={c.title}>
        <button className="fold-column" aria-expanded title={`Close ${c.title}`} onClick={() => close(c.key, true)}>
          <span>{c.title}</span>
          <span aria-hidden="true">›</span>
        </button>
        <div className="fields">{c.panel}</div>
      </div>
    ) : (
      <button
        key={c.key}
        className="column closed"
        aria-expanded={false}
        title={`Open ${c.title}`}
        onClick={() => {
          setLast(c.key);
          close(c.key, false);
        }}
      >
        <span aria-hidden="true">‹</span>
        <span className="upright">{c.title}</span>
      </button>
    );
  return (
    <aside className="side columns" aria-label="Properties">
      {above.length > 0 && <div className="above">{above.map(show)}</div>}
      {(fixed ? list : [whole]).map(show)}
    </aside>
  );
}
