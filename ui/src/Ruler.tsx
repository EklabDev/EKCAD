import { RETURN } from "./system";
import { type RefObject, useEffect, useLayoutEffect, useRef, useState } from "react";
import { type RulerEdit, send, type State } from "./engine";
import { kept, show, unit } from "./settings";

export const ruler = kept<boolean>("ekcad.ruler", false, (v) => typeof v === "boolean");
const edit = (action: RulerEdit) => send({ type: "ruler", action });
export function switchRuler(on: boolean) {
  ruler.set(on);
  edit({ do: "switch", on });
}

type Box = NonNullable<State["ruler"]["box"]>;
type Field = Box["fields"][number];
/** What was typed and has not become the value yet. */
type Pending = RefObject<{ field: Field; text: string } | null>;

/** What is typed is in the chosen unit, unless it names one or uses a name. */
function formula(text: string, f: Field) {
  if (f.unit !== "mm") return text;
  // 1/2" is half an inch, not one divided by two inches.
  const part = /^\s*(-?)\s*([\d.]+)\s*\/\s*([\d.]+)\s*("|in)\s*$/i.exec(text);
  if (part) return `${part[1]}(${part[2]} / ${part[3]}) * 1in`;
  return unit.get() === "in" && !/[a-z"]/i.test(text) ? `(${text}) * 1in` : text.replaceAll('"', "in");
}

/** Sends what was typed. It stays pending until the value has changed, so that
 *  a number that was refused is not taken for the one that is kept. */
function apply(pending: Pending, done: boolean) {
  const now = pending.current;
  if (now?.text.trim()) edit({ do: "type", key: now.field.key, text: formula(now.text, now.field), done });
  else if (done) edit({ do: "done" });
}

/** How far something is from where it was, beside it. The numbers can be changed. */
export function RulerCard({ box }: { box: Box }) {
  const ref = useRef<HTMLDivElement>(null);
  const pending: Pending = useRef(null);
  const moving = useRef(box.moving);
  moving.current = box.moving;
  const [size, setSize] = useState<[number, number, number]>([190, 150, 600]);
  useLayoutEffect(() => {
    const el = ref.current!;
    const now: [number, number, number] = [el.offsetWidth, el.offsetHeight, el.parentElement!.clientHeight];
    if (now.some((v, i) => v !== size[i])) setSize(now);
  });
  // A number that is just typed goes to the field of what was dragged, before
  // any shortcut gets to see it.
  useEffect(() => {
    const listen = (e: KeyboardEvent) => {
      const at = document.activeElement;
      if (moving.current || e.metaKey || e.ctrlKey || e.altKey || at instanceof HTMLInputElement || at instanceof HTMLTextAreaElement || at instanceof HTMLSelectElement || document.querySelector("dialog[open]")) return;
      const number = /^[0-9.(-]$/.test(e.key);
      if (!number && !(e.key === "Tab" && !e.shiftKey && (!at || at === document.body))) return;
      const field = ref.current?.querySelector<HTMLInputElement>(number ? "input[data-main=true]" : "input");
      if (!field) return;
      e.preventDefault();
      e.stopPropagation();
      field.focus();
      // The way that React notices a change from outside.
      if (number) document.execCommand("insertText", false, e.key);
    };
    window.addEventListener("keydown", listen, true);
    return () => window.removeEventListener("keydown", listen, true);
  }, []);
  const [w, h, tall] = size;
  // Beside it, on the side where there is room, and never outside the view.
  const right = box.at[0] + box.reach;
  const left = right + w <= box.room - 10 ? right : box.at[0] - box.reach - w;
  const inside = (v: number, low: number, high: number) => Math.max(low, Math.min(high, v));
  // The field stays focused: applying what is in it would move this box away
  // before the button is let go.
  const stay = (e: React.MouseEvent) => e.preventDefault();
  return (
    <div ref={ref} className="ruler" role="group" aria-label="Ruler" data-moving={box.moving} style={{ left: inside(left, 10, box.room - w - 10), top: inside(box.at[1] - h / 2, 48, tall - h - 48) }}>
      <h2>{box.title}</h2>
      {box.note && <p className="hint">{box.note}</p>}
      {box.fields.map((f) => <RulerInput key={f.key} field={f} main={f.key === box.main} problem={box.problem} pending={pending} />)}
      {box.problem && <p className="warning" role="alert">{box.problem}</p>}
      {!box.moving && (
        <div className="answers">
          <button
            title="Back to where it was (Escape)"
            onMouseDown={stay}
            onClick={() => {
              pending.current = null;
              edit({ do: "cancel" });
            }}
          >
            Put back
          </button>
          <span className="space" />
          <button className="primary" title={`Keep it here (${RETURN})`} onMouseDown={stay} onClick={() => apply(pending, true)}>Set</button>
        </div>
      )}
    </div>
  );
}

function RulerInput({ field: f, main, problem, pending }: { field: Field; main: boolean; problem: string | null; pending: Pending }) {
  const inches = unit.use() === "in" && f.unit === "mm";
  const text = f.unit === "deg" ? show(f.value, 2) : show(inches ? f.value / 25.4 : f.value, inches ? 4 : 3);
  const [typed, setTyped] = useState<string | null>(null);
  const own = () => pending.current?.field.key === f.key;
  // What was typed is gone as soon as there is another value.
  useEffect(() => {
    if (own()) pending.current = null;
    setTyped(null);
  }, [text]);
  // So is what was refused here, once another field was right.
  useEffect(() => {
    if (!problem && !own()) setTyped(null);
  }, [problem]);
  return (
    <label className="number">
      <span>{f.label}</span>
      <input
        type="text"
        inputMode="decimal"
        spellCheck={false}
        data-main={main}
        value={typed ?? text}
        onMouseDown={(e) => {
          if (document.activeElement === e.currentTarget) return;
          e.preventDefault();
          e.currentTarget.focus();
        }}
        onFocus={(e) => e.target.select()}
        onChange={(e) => {
          const now = e.target.value;
          pending.current = now === text ? null : { field: f, text: now };
          setTyped(now);
        }}
        onBlur={() => {
          if (own() && typed?.trim()) apply(pending, false);
          else {
            if (own()) pending.current = null;
            setTyped(null);
          }
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter") apply(pending, true);
          else if (e.key === "Escape") {
            pending.current = null;
            setTyped(null);
            edit({ do: "cancel" });
          } else return;
          e.preventDefault();
          e.stopPropagation();
        }}
      />
      <span className="unit">{f.unit === "deg" ? "°" : inches ? "in" : "mm"}</span>
    </label>
  );
}
