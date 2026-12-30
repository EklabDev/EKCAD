import { signs } from "./system";
import { useEffect, useLayoutEffect, useRef, useState } from "react";

/** A line of a menu. Null is a gap between groups. */
export type Item = { label: string; keys?: string; off?: boolean; run: () => void } | null;
export type OpenMenu = { x: number; y: number; title?: string; items: Item[] };

/** What a right-click offers. */
export function Menu({ x, y, title, items, onClose }: OpenMenu & { onClose: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const [at, setAt] = useState({ left: x, top: y });
  useLayoutEffect(() => {
    const r = ref.current!.getBoundingClientRect();
    setAt({ left: Math.max(4, Math.min(x, window.innerWidth - r.width - 4)), top: Math.max(4, Math.min(y, window.innerHeight - r.height - 4)) });
  }, [x, y, items.length]);
  useEffect(() => {
    const before = document.activeElement;
    ref.current!.focus();
    window.addEventListener("blur", onClose);
    window.addEventListener("resize", onClose);
    return () => {
      window.removeEventListener("blur", onClose);
      window.removeEventListener("resize", onClose);
      if (before instanceof HTMLElement) before.focus();
    };
  }, []);
  // Groups that ended up empty leave no line behind.
  const lines = items.filter((it, i) => it !== null || (items.slice(0, i).some(Boolean) && items[i + 1]));
  return (
    <div className="veil" onPointerDown={(e) => e.target === e.currentTarget && onClose()} onContextMenu={(e) => e.preventDefault()}>
      <div
        ref={ref}
        className="menu"
        role="menu"
        aria-label={title ?? "Menu"}
        tabIndex={-1}
        style={at}
        onKeyDown={(e) => {
          e.stopPropagation();
          const all = [...ref.current!.querySelectorAll<HTMLButtonElement>("button:not(:disabled)")];
          const i = all.indexOf(document.activeElement as HTMLButtonElement);
          const to = { ArrowDown: (i + 1) % all.length, ArrowUp: (i <= 0 ? all.length : i) - 1, Home: 0, End: all.length - 1 }[e.key];
          if (to !== undefined) (e.preventDefault(), all[to]?.focus());
          else if (e.key === "Escape" || e.key === "Tab") (e.preventDefault(), onClose());
        }}
      >
        {title && <p>{title}</p>}
        {lines.map((it, i) =>
          it ? (
            <button key={i} role="menuitem" disabled={it.off} onClick={() => (onClose(), it.run())}>
              <span>{it.label}</span>
              {it.keys && <kbd aria-hidden="true">{signs(it.keys)}</kbd>}
            </button>
          ) : (
            <hr key={i} />
          ),
        )}
      </div>
    </div>
  );
}
