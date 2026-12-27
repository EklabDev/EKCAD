import { type Catalog, head as edit, type HeadState, type LikeState, type Ready, type State } from "./engine";
import { TextField } from "./fields";
import { askPicture } from "./files";
import { Dials, ObjectPanel } from "./Object";

const STYLES: [string, string][] = [["anime", "Anime"], ["doll", "Doll"], ["furry", "Furry"]];
const SHOWN: [string, string, string][] = [
  ["closed", "Closed", "As it is worn"],
  ["open", "Open", "The back swung up on its hinge, or taken off"],
  ["apart", "Apart", "The pieces side by side as they lie on the bed, with the eyes flat on their faces"],
];
/** From where one looks. From the side the face looks to the right. */
const VIEWS: [string, number][] = [["Front", -Math.PI / 2], ["Turned", -Math.PI * 0.72], ["Side", -Math.PI]];

/** The parts of a face. Their settings are in groups of the same names. */
const PARTS = ["Face", "Brows", "Eyes", "Iris", "Lashes", "Nose", "Mouth", "Ears"];
/** What does not matter without ears. */
const EARLESS = ["earUp", "earOut", "earBack", "earApart", "earLean", "earTurn"];

const valueOf = (h: HeadState, key: string) => h.style.settings.find((s) => s.key === key)?.value;
const set = (key: string, value: string) => edit({ do: "style", action: { do: "set", key, value } });

// ---- The left side ----

export function HeadTools({ state, h, catalog }: { state: State; h: HeadState; catalog: Catalog }) {
  const style = String(valueOf(h, "style") ?? "anime");
  const show = valueOf(h, "show");
  const others = state.steps.filter((s) => s.kind === "head" && s.id !== h.step && s.active && !s.suppressed);
  const parts = PARTS.filter((p) => h.style.settings.some((s) => s.group === p));
  const part = parts.includes(h.part) ? h.part : parts[0];
  return (
    <aside className="library" aria-label="Head">
      <section>
        <h2>Style</h2>
        <div className="tiles">
          {STYLES.map(([key, name]) => (
            <button key={key} className="tile face" aria-pressed={style === key} onClick={() => set("style", key)}>
              <Picture style={key} />
              <span>{name}</span>
            </button>
          ))}
        </div>
      </section>
      <section>
        <h2>Change a part</h2>
        <div className="toolgrid parts">
          {parts.map((p) => <button key={p} aria-pressed={p === part} title="Or click it on the head" onClick={() => edit({ do: "focus", part: p })}>{p}</button>)}
        </div>
      </section>
      <section aria-label={part}>
        <h2>{part}</h2>
        <div className="tiles">
          {catalog.shelf.filter((r) => r.group === part && (part !== "Nose" || style !== "furry")).map((r) => (
            <button key={r.name} className="tile face" title={r.name} aria-pressed={h.picked.some((p) => p[0] === part && p[1] === r.name)} onClick={() => edit({ do: "pick", group: part, name: r.name })}>
              <Picture style={style} ready={r} />
              <span>{r.name}</span>
            </button>
          ))}
        </div>
        <Dials key={part} object={h.style} group={part} except={part === "Ears" && valueOf(h, "ears") === false ? EARLESS : ["style"]} catalog={catalog} edit={(action, gesture) => edit({ do: "style", action }, gesture)} />
        <button className="wide reset" title="Sets the numbers of this part back. Its colors stay." onClick={() => edit({ do: "reset", part })}>Reset {part.toLowerCase()}</button>
      </section>
      <section>
        <h2>Look at it</h2>
        <div className="toolgrid three">
          {VIEWS.map(([name, yaw]) => <button key={name} onClick={() => edit({ do: "look", yaw })}>{name}</button>)}
        </div>
        <div className="toolgrid three">
          {SHOWN.map(([key, name, about]) => <button key={key} title={about} aria-pressed={show === key} onClick={() => set("show", key)}>{name}</button>)}
        </div>
      </section>
      {h.like && <Pictures like={h.like} />}
      {h.skins.length > 0 && (
        <section>
          <h2>Sculpt the outside</h2>
          <div className="stack names">
            {h.skins.map(([slot, name, done]) => (
              <button key={slot} title="Opens the brushes. Only the outside can change, and your work stays when you change a setting." onClick={() => edit({ do: "sculpt", slot, triangles: 200_000 })}>
                {name}{done && <small> sculpted</small>}
              </button>
            ))}
          </div>
        </section>
      )}
      <section>
        <h2>Heads</h2>
        <div className="stack names">
          {others.map((s) => <button key={s.id} onClick={() => edit({ do: "open", step: s.id })}>{s.name}</button>)}
          <button onClick={() => edit({ do: "open", step: null })}>Another head</button>
        </div>
      </section>
      <section>
        <button className="wide primary" onClick={() => edit({ do: "close" })}>Done</button>
      </section>
    </aside>
  );
}

// ---- Making it like a picture ----

function Pictures({ like }: { like: LikeState }) {
  const choose = async (side: boolean) => {
    const path = await askPicture();
    if (path) edit({ do: "picture", side, path });
  };
  return (
    <section>
      <h2>Make it like a picture</h2>
      {[false, true].map((side) => {
        const name = side ? "Side" : "Front";
        const sheet = like.sheets.find((s) => s.side === side);
        if (!sheet) return <button key={name} className="wide" onClick={() => void choose(side)}>{side ? "Add a picture from the side" : "Add a picture from the front"}</button>;
        const open = like.side === side;
        const put = sheet.marks.filter((m) => m[1]).length;
        return (
          <div key={name} className="stack names">
            <button aria-pressed={open} title={sheet.name} onClick={() => edit({ do: "match", side: open ? null : side })}>
              {name} <small>{put} of {sheet.marks.length} marks</small>
            </button>
            {open && (
              <>
                <p className="hint">{like.hot !== null ? sheet.marks[like.hot]?.[0] : "Drag the blue marks to the same places on the picture. The head follows once there are three."}</p>
                <label className="field">
                  <span>See through</span>
                  <input type="range" min={5} max={100} value={Math.round(sheet.opacity * 100)} onChange={(e) => edit({ do: "pictureLook", side, opacity: Number(e.target.value) / 100, flipped: null }, 7001 + Number(side))} />
                </label>
                {side && <button onClick={() => edit({ do: "pictureLook", side, opacity: null, flipped: !sheet.flipped })}>{sheet.flipped ? "Show it as it is" : "The face looks left: mirror it"}</button>}
                {put > 0 && <button onClick={() => edit({ do: "unmark", side, mark: null })}>Take the marks off</button>}
                <button onClick={() => void choose(side)}>Another picture</button>
                <button onClick={() => edit({ do: "noPicture", side })}>Remove the picture</button>
              </>
            )}
          </div>
        );
      })}
      {like.off && <p className="hint">Marks and head are {like.off[0].toFixed(1)} mm apart on average. Farthest: {like.off[2].toLowerCase()}, {like.off[1].toFixed(1)} mm.</p>}
      {like.sheets.length > 0 && <p className="hint">An AI app that is connected can also look at the pictures and suggest settings.</p>}
    </section>
  );
}

function Suggestion({ s }: { s: NonNullable<LikeState["suggestion"]> }) {
  return (
    <section className="report" aria-live="polite">
      <h2>Suggested by {s.who}</h2>
      <p className="hint first">{s.note}</p>
      <table className="gears facts">
        <tbody>{s.rows.map(([name, from, to]) => <tr key={name}><td>{name}</td><td>{from} → {to}</td></tr>)}</tbody>
      </table>
      <p className="hint">You see it on the head now. Nothing is changed until you use it.</p>
      <div className="actions">
        <button className="primary" onClick={() => edit({ do: "suggested", accept: true })}>Use it</button>
        <button onClick={() => edit({ do: "suggested", accept: false })}>Decline</button>
      </div>
    </section>
  );
}

// ---- The pictures of the shelf ----

/** What a setting is in a picture: a share of what is usual, or how much more. */
const share = (r: Ready | undefined, key: string) => Number(r?.values[key] ?? 100) / 100;
const more = (r: Ready | undefined, key: string) => Number(r?.values[key] ?? 0);

/** A drawing that shows what is special about one thing on the shelf, or a whole face. */
function Picture({ style, ready: r }: { style: string; ready?: Ready }) {
  const cat = style === "furry";
  if (r?.group === "Eyes") {
    const [w, h] = [13 * share(r, "eyeWide"), (cat ? 11 : style === "doll" ? 8.5 : 10) * share(r, "eyeTall")];
    return (
      <svg viewBox="0 0 40 30" aria-hidden="true">
        <g transform={`translate(20 16) rotate(${-more(r, "eyeTilt") * 1.6})`}>
          <path d={`M${-w} ${h * 0.25}C${-w * 0.7} ${-h * 1.15} ${w * 0.55} ${-h * 1.2} ${w} ${-h * 0.15}C${w * 0.75} ${h * 1.1} ${-w * 0.6} ${h * 1.2} ${-w} ${h * 0.25}`} />
          <path className="heavy" d={`M${-w} ${h * 0.1}C${-w * 0.7} ${-h * 1.15} ${w * 0.55} ${-h * 1.2} ${w + 2} ${-h * 0.35}`} />
          <ellipse className="filled" rx={cat ? w * 0.16 : w * 0.38} ry={h * 0.68} />
        </g>
      </svg>
    );
  }
  if (r?.group === "Brows") {
    const [w, t, turn] = [13 * share(r, "browWide"), 3 * share(r, "browThick"), more(r, "browTilt")];
    return (
      <svg viewBox="0 0 40 30" aria-hidden="true">
        <g transform={`translate(20 ${11 - more(r, "browUp")}) rotate(${-turn * 1.3})`}>
          <path className="filled" d={`M${-w} ${t / 2 + 2}Q${-w * 0.1} ${t / 2 - 2} ${w} 3Q${-w * 0.1} ${-t / 2 - 3} ${-w} ${-t / 2 + 2}z`} />
        </g>
        <path d="M9 25Q20 13 31 23" />
      </svg>
    );
  }
  if (r?.group === "Iris") {
    const [w, h, p] = [8 * share(r, "irisWide"), 9.5 * share(r, "irisTall"), share(r, "pupil")];
    return (
      <svg viewBox="0 0 40 30" aria-hidden="true">
        <ellipse cx={20} cy={15} rx={w} ry={h} />
        <ellipse className="filled" cx={20} cy={15} rx={w * (cat ? 0.22 : 0.42) * p} ry={h * (cat ? Math.min(0.9, 0.75 * p) : 0.46 * p)} />
      </svg>
    );
  }
  if (r?.group === "Lashes") {
    const [t, out] = [3.4 * share(r, "lash"), 5 * share(r, "wing")];
    return (
      <svg viewBox="0 0 40 30" aria-hidden="true">
        <path className="filled" d={`M6 20C9 10 24 7 30 16L${30 + out} ${16 - out * 0.6}C${28 + out * 0.3} ${13 - t} 12 ${10 - t * 1.6} 6 20z`} />
        <path d="M7 20C12 26 26 26 30 17" />
      </svg>
    );
  }
  if (r?.group === "Nose") {
    const [out, up] = [9 * share(r, "nose"), more(r, "noseUp") * 0.9];
    return (
      <svg viewBox="0 0 40 30" aria-hidden="true">
        <path d={`M17 2C14 8 15 11 16 13C17 16 ${15 + out} ${17 - up} ${16 + out} ${20 - up}C${15 + out} ${22 - up * 0.6} 18 22 17 23C19 25 18 27 16 29`} />
      </svg>
    );
  }
  if (r?.group === "Mouth") {
    const [w, up] = [10 * share(r, "mouthWide"), 1.5 + more(r, "smile")];
    return (
      <svg viewBox="0 0 40 30" aria-hidden="true">
        {cat ? <path d={`M${20 - w} ${15 - up}C${20 - w * 0.7} 21 21 20 20 14C19 20 ${20 + w * 0.7} 21 ${20 + w} ${15 - up}M17 9h6l-3 4z`} /> : <path d={`M${20 - w} ${15 - up}Q20 ${15 + up} ${20 + w} ${15 - up}`} />}
      </svg>
    );
  }
  if (r?.group === "Ears") {
    const k = r.values.ears === false ? 0 : share(r, "earSize");
    return (
      <svg viewBox="0 0 40 30" aria-hidden="true">
        {k === 0 ? <path d="M12 23L28 7M20 5a10 10 0 100 20 10 10 0 000-20" /> : (
          <g transform={`translate(20 ${cat ? 27 : 15}) scale(${k * 0.78})`}>
            {cat ? <path d="M-13 0C-13 -14 -5 -27 1 -30C8 -24 13 -10 13 0M-7 -1C-6 -11 -3 -18 1 -22C5 -17 8 -9 8 -1" /> : <path d="M-5 13C-10 5 -11 -9 -2 -14C8 -17 11 -6 6 2C4 6 2 8 1 12C0 16 -3 16 -5 13M-4 -1C-5 -8 2 -11 4 -6C5 -2 0 0 1 5" />}
          </g>
        )}
      </svg>
    );
  }
  const [half, cheeks, jaw, point, chin, top] = ["half", "cheeks", "jaw", "point", "chin", "forehead"].map((k) => share(r, k));
  // Small differences would not show at this size.
  const strong = (v: number) => 1 + (v - 1) * 2;
  const w = (cat ? 13.5 : style === "doll" ? 11 : 11.5) * strong(half);
  const low = 20 + 16 * strong(chin);
  const [side, corner, tip] = [w * strong(cheeks), w * 0.66 * strong(jaw), Math.max(0.6, 3.4 - (point - 1) * 11)];
  const eye = cat ? 6.4 : 5.6;
  return (
    <svg viewBox="0 0 40 40" aria-hidden="true">
      <path d={`M20 4C${20 + w * 0.9 * strong(top)} 4 ${20 + w * 1.04} 11 ${20 + side} 20C${20 + side} 25 ${20 + corner * 1.2} ${low - 6} ${20 + tip + 1.5} ${low - 0.6}Q20 ${low + 1} ${20 - tip - 1.5} ${low - 0.6}C${20 - corner * 1.2} ${low - 6} ${20 - side} 25 ${20 - side} 20C${20 - w * 1.04} 11 ${20 - w * 0.9 * strong(top)} 4 20 4`} />
      {cat && <path d="M8.500 11L8 1L17 4.500M31.500 11L32 1L23 4.500" />}
      {[-1, 1].map((s) => <ellipse key={s} className="filled" cx={20 + s * eye} cy={cat ? 21 : 23} rx={cat ? 1.5 : 2} ry={style === "doll" ? 1.9 : 2.9} />)}
      <path d={cat ? "M18.700 27h2.600l-1.300 1.500zM16 29.500q2 2 4 0q2 2 4 0" : "M18 31q2 0.900 4 0"} />
    </svg>
  );
}

// ---- The right side ----

export function HeadPanel({ state, h, catalog }: { state: State; h: HeadState; catalog: Catalog }) {
  const row = state.steps.find((s) => s.id === h.step);
  return (
    <>
      {h.like?.suggestion && <Suggestion s={h.like.suggestion} />}
      {(h.facts.rows.length > 0 || row?.problem || h.removed) && (
        <section className="report">
          {row?.problem && <p className="warning first">{row.problem}</p>}
          <table className="gears facts">
            <tbody>{h.facts.rows.map(([name, value]) => <tr key={name}><td>{name}</td><td>{value}</td></tr>)}</tbody>
          </table>
          {row?.note && <p className="hint">{row.note}</p>}
          {h.removed && <button className="wide" onClick={() => edit({ do: "restore" })}>Bring back deleted pieces</button>}
        </section>
      )}
      <section className="text">
        <span className="label">Name</span>
        <TextField label="Name" value={h.name} maxLength={40} multiline={false} onChange={(name) => edit({ do: "rename", name })} />
      </section>
      <ObjectPanel object={h.style} catalog={catalog} without={PARTS} onEdit={(action, gesture) => edit({ do: "style", action }, gesture)} />
      {h.facts.needs && (
        <section>
          <p className="hint first">{h.facts.needs}</p>
        </section>
      )}
    </>
  );
}
