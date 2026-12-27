import { type Catalog, head as edit, type HeadState, type Ready, type State } from "./engine";
import { TextField } from "./fields";
import { ObjectPanel } from "./Object";

const STYLES: [string, string][] = [["anime", "Anime"], ["doll", "Doll"], ["furry", "Furry"]];
const SHOWN: [string, string, string][] = [
  ["closed", "Closed", "As it is worn"],
  ["open", "Open", "The back swung up on its hinge"],
  ["apart", "Apart", "The pieces side by side, with the eyes flat on their faces"],
];
/** From where one looks. From the side the face looks to the right. */
const VIEWS: [string, number][] = [["Front", -Math.PI / 2], ["Turned", -Math.PI * 0.72], ["Side", -Math.PI]];

const valueOf = (h: HeadState, key: string) => h.style.settings.find((s) => s.key === key)?.value;
const set = (key: string, value: string) => edit({ do: "style", action: { do: "set", key, value } });

// ---- The left side ----

export function HeadTools({ state, h, catalog }: { state: State; h: HeadState; catalog: Catalog }) {
  const style = String(valueOf(h, "style") ?? "anime");
  const show = valueOf(h, "show");
  const others = state.steps.filter((s) => s.kind === "head" && s.id !== h.step && s.active && !s.suppressed);
  const groups = [...new Set(catalog.shelf.map((r) => r.group))].filter((g) => g !== "Nose" || style !== "furry");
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
      {groups.map((group) => (
        <section key={group} aria-label={group}>
          <h2>{group}</h2>
          <div className="tiles">
            {catalog.shelf.filter((r) => r.group === group).map((r) => (
              <button key={r.name} className="tile face" title={r.name} aria-pressed={h.picked.some((p) => p[0] === group && p[1] === r.name)} onClick={() => edit({ do: "pick", group, name: r.name })}>
                <Picture style={style} ready={r} />
                <span>{r.name}</span>
              </button>
            ))}
          </div>
        </section>
      ))}
      <section>
        <h2>Look at it</h2>
        <div className="toolgrid three">
          {VIEWS.map(([name, yaw]) => <button key={name} onClick={() => edit({ do: "look", yaw })}>{name}</button>)}
        </div>
        <div className="toolgrid three">
          {SHOWN.map(([key, name, about]) => <button key={key} title={about} aria-pressed={show === key} onClick={() => set("show", key)}>{name}</button>)}
        </div>
      </section>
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
      <section className="report">
        {row?.problem && <p className="warning first">{row.problem}</p>}
        <table className="gears facts">
          <tbody>{h.facts.rows.map(([name, value]) => <tr key={name}><td>{name}</td><td>{value}</td></tr>)}</tbody>
        </table>
        {row?.note && <p className="hint">{row.note}</p>}
        {h.removed && <button className="wide" onClick={() => edit({ do: "restore" })}>Bring back deleted pieces</button>}
      </section>
      <section className="text">
        <span className="label">Name</span>
        <TextField label="Name" value={h.name} maxLength={40} multiline={false} onChange={(name) => edit({ do: "rename", name })} />
      </section>
      <ObjectPanel object={h.style} catalog={catalog} onEdit={(action, gesture) => edit({ do: "style", action }, gesture)} />
      <section>
        <p className="hint first">
          The halves need a rod of 4 mm for the hinge, 50 mm long. The seam takes 2 pairs of magnets of 8 × 3 mm below and 2 pairs of 5 × 2 mm above. Each eye takes 3 pairs of 5 × 2 mm. Put the magnets in so that they pull.
        </p>
      </section>
    </>
  );
}
