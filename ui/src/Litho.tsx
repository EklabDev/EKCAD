import { type PointerEvent, useEffect, useLayoutEffect, useRef, useState } from "react";
import { type Catalog, type Crop, type Inks, light as edit, type LightState, newGesture, pictures, type Pictures, type Point, send, type State } from "./engine";
import { Check, NumberField } from "./fields";
import { askPicture } from "./files";
import { ObjectPanel } from "./Object";
import { shared, show, sameSpool, sizes, spools as saved, unit } from "./settings";

/** What the flat view shows: the picture to crop, or how it looks with light behind it. */
const view = shared<"crop" | "lit">("lit");

async function choosePicture() {
  const path = await askPicture();
  if (path) edit({ do: "style", action: { do: "picture", key: "picture", path } });
}

const INKS: [Inks, string][] = [["all", "All"], ["cyan", "Cyan"], ["magenta", "Magenta"], ["yellow", "Yellow"], ["black", "Black"]];
const tone = (c: number[]) => `rgb(${c.join(" ")})`;
/** These can be very thin, so more exact than other lengths. */
const half = (mm: number) => (unit.get() === "in" ? `${(mm / 25.4).toFixed(4)} in` : `${show(mm)} mm`);

// ---- The left side ----

export function LightTools({ state, l }: { state: State; l: LightState }) {
  const kept = state.steps.filter((s) => s.kind.startsWith("object-litho") && s.id !== l.step && s.active && !s.suppressed);
  return (
    <aside className="library" aria-label="Lithophane">
      {l.card ? (
        <section>
          <h2>How it works</h2>
          <ol className="howto">
            <li>Print the card, lying down.</li>
            <li>Make the room dark and the screen bright. Turn off Night Shift and True Tone.</li>
            <li>Hold the card flat on the screen, so that its steps begin at the line in the flat view and the numbers are on top. If it is wider than the light, slide it sideways.</li>
            <li>Look for the step that is as bright as the card below it, so that the line disappears. Choose its number.</li>
          </ol>
        </section>
      ) : (
        <section>
          <h2>Picture</h2>
          <button className={l.step === null ? "wide primary" : "wide"} title="A PNG or JPG" onClick={() => void choosePicture()}>{l.step === null ? "Choose a picture" : "Use another picture"}</button>
          <p className="hint">{l.step === null ? "A PNG or JPG. Faces and scenes with light and dark parts work best." : `${sizes(l.size)} with the frame`}</p>
          {l.step !== null && l.inks === null && <Check label="Light behind it in 3D" on={l.glow} onChange={(on) => edit({ do: "glow", on })} />}
        </section>
      )}
      {!l.card && l.step !== null && l.inks !== null && (
        <section>
          <h2>Show in 3D</h2>
          <div className="toolgrid three">
            <button aria-pressed={!l.glow && l.inks !== "print"} title="The layers of color inside, without the white" onClick={() => edit({ do: "inks", show: "all" })}>Colors</button>
            <button aria-pressed={!l.glow && l.inks === "print"} title="All that is printed. The white covers the colors" onClick={() => edit({ do: "inks", show: "print" })}>Outside</button>
            <button aria-pressed={l.glow} title="With light behind it" onClick={() => edit({ do: "glow", on: true })}>Lit</button>
          </div>
          {!l.glow && l.inks !== "print" && (
            <div className="inks" role="group" aria-label="Which color">
              {INKS.filter(([key]) => key === "all" || l.spools.some((s) => s[0] === key)).map(([key, name]) => {
                const spool = l.spools.find((s) => s[0] === key)?.[1];
                return (
                  <button key={key} aria-pressed={l.inks === key} onClick={() => edit({ do: "inks", show: key })}>
                    {spool !== undefined && <i style={{ background: tone(state.filaments[spool].color) }} />}
                    {name}
                  </button>
                );
              })}
            </div>
          )}
          <p className="hint">{l.glow ? "How the print looks in front of a light." : l.inks === "print" ? "From outside a print is white. Its colors are inside and show with light behind it." : l.inks === "all" ? "The layers of color, drawn apart. They are printed on each other, inside the white. Export 3MF keeps each as its own part with its filament." : "This layer is printed inside the white. Export 3MF keeps each one as its own part with its filament."}</p>
        </section>
      )}
      <section>
        <h2>Light through your filaments</h2>
        <ul className="lights">
          {l.spools.map(([key, spool, mm]) => {
            const f = state.filaments[spool];
            return (
              <li key={key}>
                <i style={{ background: tone(f.color) }} />
                <span>
                  {f.name}
                  <small>{f.light === undefined ? "Usual value" : "Measured"}: half after {half(mm)}</small>
                </span>
                {!l.card && l.step !== null && <button title={`Print a card to measure ${f.name}`} onClick={() => edit({ do: "card", spool })}>Measure</button>}
                {l.card && f.light !== undefined && <button title="Use the usual value again" onClick={() => measured(state, spool, null)}>Reset</button>}
              </li>
            );
          })}
        </ul>
        {!l.card && <p className="hint">Brands differ. A picture gets its best tones from measured filaments. This is done once for each.</p>}
      </section>
      {(kept.length > 0 || l.step !== null) && (
        <section>
          <h2>Go to</h2>
          <div className="stack">
            {kept.map((s) => <button key={s.id} onClick={() => send({ type: "editStep", step: s.id })}>{s.name}</button>)}
            {l.step !== null && <button onClick={() => edit({ do: "open", step: null })}>New lithophane</button>}
          </div>
        </section>
      )}
    </aside>
  );
}

/** Also for the next designs. */
function measured(state: State, spool: number, value: number | null) {
  edit({ do: "measured", spool, half: value });
  if (value !== null && (value < 0.005 || value > 20)) return;
  // Only this one changes. Others may have been measured in another design.
  const own = { ...state.filaments[spool], light: value ?? undefined };
  const all = saved.get() ?? state.filaments;
  const at = all.findIndex((f) => sameSpool(f, own));
  if (at < 0 && (value === null || all[spool].light !== undefined)) return;
  saved.set(all.map((f, i) => (i === (at < 0 ? spool : at) ? { ...own, loaded: f.loaded } : f)));
}

// ---- The right side ----

export function LightPanel({ state, l, catalog }: { state: State; l: LightState; catalog: Catalog }) {
  const row = state.steps.find((s) => s.id === l.step);
  const problem = l.problem ?? row?.problem;
  return (
    <>
      {(problem || row?.note) && (
        <section className="report">
          {problem && <p className="warning first">{problem}</p>}
          {row?.note && <p className="hint">{row.note}</p>}
        </section>
      )}
      <ObjectPanel object={l.style} catalog={catalog} onEdit={(action, gesture) => edit({ do: "style", action }, gesture)} />
    </>
  );
}

// ---- The flat view ----

export function LightView({ state, l }: { state: State; l: LightState }) {
  const [shown, setShown] = useState<Pictures | null>(null);
  const now = view.use();
  useEffect(() => {
    if (l.card) return;
    let old = false;
    void pictures().then((p) => !old && setShown(p));
    return () => void (old = true);
  }, [l.revision, l.card]);
  if (l.card) return <CardView key={l.step} state={state} l={l} />;
  const picture = l.step === null ? null : now === "crop" ? shown?.source : shown?.lit;
  return (
    <div className="flat light">
      {l.step === null ? (
        <div className="empty">
          <button className="primary" onClick={() => void choosePicture()}>Choose a picture</button>
        </div>
      ) : picture && now === "crop" ? (
        <Cropper key={picture[1].join()} address={picture[0]} size={picture[1]} crop={l.crop} />
      ) : (
        picture && <img src={picture[0]} alt="The lithophane in front of a light" draggable={false} />
      )}
      {l.step !== null && (
        <div className="bar">
          <div className="pair" role="group" aria-label="Flat view">
            <button aria-pressed={now === "lit"} title="As it looks in front of a light" onClick={() => view.set("lit")}>Lit</button>
            <button aria-pressed={now === "crop"} title="Drag the edges to leave something out" onClick={() => view.set("crop")}>Crop</button>
          </div>
        </div>
      )}
    </div>
  );
}

type Grab = { x: -1 | 0 | 1; y: -1 | 0 | 1 };
const GRABS: Grab[] = ([-1, 0, 1] as const).flatMap((y) => ([-1, 0, 1] as const).map((x) => ({ x, y }))).filter((g) => g.x !== 0 || g.y !== 0);
const LEAST = 8;

/** The whole picture. What is left out is dark. */
function Cropper({ address, size: [w, h], crop }: { address: string; size: Point; crop: Crop }) {
  const box = useRef<HTMLDivElement>(null);
  const [room, setRoom] = useState<Point>([400, 400]);
  const [drag, setDrag] = useState<{ grab: Grab; from: Point; start: Crop; gesture: number; now: Crop } | null>(null);
  useLayoutEffect(() => {
    const observer = new ResizeObserver(([e]) => setRoom([e.contentRect.width, e.contentRect.height]));
    observer.observe(box.current!);
    return () => observer.disconnect();
  }, []);
  const scale = Math.max(0.01, Math.min((room[0] - 48) / w, (room[1] - 60) / h));
  // It follows the hand, not what comes back a moment later.
  const [left, right, top, bottom] = drag?.now ?? crop;

  function press(e: PointerEvent, grab: Grab) {
    if (e.button !== 0) return;
    e.stopPropagation();
    e.currentTarget.setPointerCapture(e.pointerId);
    setDrag({ grab, from: [e.clientX, e.clientY], start: crop, gesture: newGesture(), now: crop });
  }
  function move(e: PointerEvent) {
    if (!drag) return;
    const by = [((e.clientX - drag.from[0]) / (w * scale)) * 100, ((e.clientY - drag.from[1]) / (h * scale)) * 100];
    const along = (side: -1 | 0 | 1, both: boolean, a: number, b: number, d: number): [number, number] => {
      if (both) {
        const to = Math.min(b, Math.max(-a, d));
        return [a + to, b - to];
      }
      if (side === -1) return [Math.min(Math.max(0, a + d), 100 - LEAST - b, 90), b];
      if (side === 1) return [a, Math.min(Math.max(0, b - d), 100 - LEAST - a, 90)];
      return [a, b];
    };
    const { grab, start } = drag;
    const whole = grab.x === 0 && grab.y === 0;
    const [l, r] = along(grab.x, whole, start[0], start[1], by[0]);
    const [t, b] = along(grab.y, whole, start[2], start[3], by[1]);
    setDrag({ ...drag, now: [l, r, t, b] });
    edit({ do: "crop", left: l, right: r, top: t, bottom: b }, drag.gesture);
  }
  const release = () => setDrag(null);
  return (
    <div ref={box} className="cropper">
      <div className="sheet" style={{ width: w * scale, height: h * scale }}>
        <img src={address} alt="The whole picture" draggable={false} />
        <div
          className="keep"
          title="Drag to move it"
          style={{ left: `${left}%`, right: `${right}%`, top: `${top}%`, bottom: `${bottom}%` }}
          onPointerDown={(e) => press(e, { x: 0, y: 0 })}
          onPointerMove={move}
          onPointerUp={release}
          onPointerCancel={release}
        >
          {GRABS.map((g) => (
            <i
              key={`${g.x} ${g.y}`}
              style={{ left: `${(g.x + 1) * 50}%`, top: `${(g.y + 1) * 50}%`, cursor: g.x === 0 ? "ns-resize" : g.y === 0 ? "ew-resize" : g.x === g.y ? "nwse-resize" : "nesw-resize" }}
              onPointerDown={(e) => press(e, g)}
            />
          ))}
        </div>
      </div>
    </div>
  );
}

/** Light for the card: white over the line, and below it the tint that one step should match. */
function CardView({ state, l }: { state: State; l: LightState }) {
  const r = l.reading;
  if (!r) return <div className="flat light" />;
  const { name, light } = state.filaments[r.spool];
  const step = light === undefined ? 0 : light / r.half;
  const choose = (n: number) => measured(state, r.spool, n * r.half);
  return (
    <div className="flat light reader">
      <div className="bright" />
      <div className="tint" style={{ background: tone(r.tint) }} />
      <div className="bar answer" role="group" aria-label="The step that disappears">
        <span>Which step of {name} disappears?</span>
        <div className="steps">
          {Array.from({ length: r.steps }, (_, i) => i + 1).map((n) => <button key={n} aria-pressed={Math.abs(step - n) < 0.01} onClick={() => choose(n)}>{n}</button>)}
        </div>
        <NumberField label="Or in between" unit="" value={step} onChange={(n) => n > 0 && n <= r.steps + 2 && choose(n)} />
      </div>
    </div>
  );
}
