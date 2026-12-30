import { asRight } from "./system";
import { type PointerEvent, useEffect, useRef } from "react";
import { type Command, send } from "./engine";

/** A see-through hole in the page. The native 3D view is behind it. */
export function Viewport() {
  const ref = useRef<HTMLDivElement>(null);
  const pressed = useRef(false);
  // Where the right button went down. A click opens a menu, a drag turns the view.
  const right = useRef<[number, number] | null>(null);
  const button = useRef(0);

  useEffect(() => {
    const el = ref.current!;
    const report = () => {
      const r = el.getBoundingClientRect();
      send({
        type: "area",
        window: [window.innerWidth, window.innerHeight],
        origin: [r.left, r.top],
        size: [r.width, r.height],
        scale: window.devicePixelRatio,
      });
    };
    const wheel = (e: WheelEvent) => {
      e.preventDefault();
      // A trackpad pinch arrives as a wheel event with Control held.
      send({ type: "zoom", by: e.deltaY * (e.ctrlKey ? 5 : 1) });
    };
    const observer = new ResizeObserver(report);
    observer.observe(el);
    window.addEventListener("resize", report);
    el.addEventListener("wheel", wheel, { passive: false });
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", report);
      el.removeEventListener("wheel", wheel);
    };
  }, []);

  const report = (phase: Extract<Command, { type: "pointer" }>["phase"]) => (e: PointerEvent) => {
    const r = ref.current!.getBoundingClientRect();
    if (phase === "down") {
      pressed.current = true;
      // Control-click is the right button of a Mac with only one.
      button.current = e.button === 0 && asRight(e) ? 2 : e.button;
      right.current = button.current === 2 && !e.shiftKey ? [e.clientX, e.clientY] : null;
      // Finish editing a size before touching the model.
      if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
      ref.current!.setPointerCapture(e.pointerId);
    }
    if (phase === "up") pressed.current = false;
    const from = right.current;
    if (from && Math.hypot(e.clientX - from[0], e.clientY - from[1]) > 4) right.current = null;
    // Nothing turns until it is clear that this is a drag.
    if (right.current && phase === "move") return;
    send({
      type: "pointer",
      phase: phase === "move" && !pressed.current ? "hover" : phase,
      x: e.clientX - r.left,
      y: e.clientY - r.top,
      button: phase === "down" || phase === "up" ? button.current : 0,
      shift: e.shiftKey,
      alt: e.altKey,
      pressure: e.pointerType === "pen" ? e.pressure : 0.5,
    });
    if (phase === "up" && right.current && e.type === "pointerup") send({ type: "menu", at: [e.clientX - r.left, e.clientY - r.top] });
    if (phase === "up") right.current = null;
  };

  return (
    <main
      ref={ref}
      aria-label="3D view"
      onPointerDown={report("down")}
      onPointerMove={report("move")}
      onPointerUp={report("up")}
      onPointerCancel={report("up")}
      onPointerLeave={report("leave")}
      onContextMenu={(e) => e.preventDefault()}
    />
  );
}
