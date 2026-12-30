import { ALT } from "./system";
import { blocks as edit, type BlockState, type Catalog, gestureFor, type Hand, type State } from "./engine";
import { Check, NumberField, Swatches, TextField } from "./fields";

const HANDS: [Hand, string, string, string][] = [
  ["place", "Place", "B", "Click to place a block. Drag for a line, with Shift for an area."],
  ["remove", "Remove", "X", `Click or drag over blocks. Holding ${ALT} does the same for one moment.`],
  ["paint", "Paint", "P", "Gives blocks the chosen color"],
  ["swap", "Swap", "S", "Puts the chosen shape in the place of another block"],
  ["pick", "Pick up", "I", "Takes shape, turn and color from a block"],
];

export function BlockTools({ state, b, catalog }: { state: State; b: BlockState; catalog: Catalog }) {
  const groups = [...new Set(catalog.blocks.map((s) => s[2]))];
  const others = state.steps.filter((s) => s.kind === "blocks" && s.id !== b.step && s.active && !s.suppressed);
  return (
    <aside className="library" aria-label="Blocks">
      <section>
        <h2>Tool</h2>
        <div className="toolgrid">
          {HANDS.map(([hand, name, key, about]) => <button key={hand} title={`${about} (${key})`} aria-pressed={b.hand === hand} onClick={() => edit({ do: "hand", hand })}>{name}</button>)}
        </div>
      </section>
      {groups.map((group) => (
        <section key={group} aria-label={group}>
          <h2>{group}</h2>
          <div className="tiles">
            {catalog.blocks.filter((s) => s[2] === group).map(([key, name, , drawn]) => (
              <button key={key} className="tile brick" title={name} aria-pressed={b.form === key} onClick={() => edit({ do: "form", form: key })}>
                <svg viewBox="0 0 1 1" aria-hidden="true">
                  {drawn.map(([points, light], i) => {
                    const tone = `rgb(${[255, 150, 60].map((c) => Math.round(c * light)).join(" ")})`;
                    return <polygon key={i} points={points.map((p) => p.join(",")).join(" ")} fill={tone} stroke={tone} strokeWidth={0.008} strokeLinejoin="round" />;
                  })}
                </svg>
                <span>{name}</span>
              </button>
            ))}
          </div>
        </section>
      ))}
      <section>
        <h2>Models of blocks</h2>
        <div className="stack names">
          {others.map((s) => <button key={s.id} onClick={() => edit({ do: "open", step: s.id })}>{s.name}</button>)}
          {b.step !== null && <button onClick={() => edit({ do: "open", step: null })}>Another model</button>}
        </div>
      </section>
      <section>
        <button className="wide primary" onClick={() => edit({ do: "close" })}>Done</button>
      </section>
    </aside>
  );
}

const AXES: [string, string][] = [["Left and right", "X"], ["Front and back", "Y"], ["Top and bottom", "Z"]];

export function BlockPanel({ b, catalog }: { b: BlockState; catalog: Catalog }) {
  const { facts } = b;
  return (
    <>
      <section>
        <h2>Next block</h2>
        <Swatches label="Color of the next block" colors={catalog.colors} value={b.color} onChange={(color) => edit({ do: "color", color })} />
        <div className="toolgrid">
          <button title="Turns it to the side (R, with Shift the other way)" onClick={() => edit({ do: "spin", by: 1 })}>Turn</button>
          <button title="Tips it over (T, with Shift the other way)" onClick={() => edit({ do: "tip", by: 1 })}>Tip over</button>
        </div>
        <Check label="Stand on the side it is put on" on={b.stick} onChange={(on) => edit({ do: "stick", on })} />
        <p className="hint">Click a side to put a block there. A second slope on a slope fills up its cube. Turn the view with the right button.</p>
      </section>
      <section>
        <h2>Mirror</h2>
        {AXES.map(([name, axis], k) => (
          <div key={axis} className="mirror">
            <Check label={name} on={b.mirrors[k] !== null} onChange={(on) => edit({ do: "mirror", axis: k, on })} />
            {b.mirrors[k] !== null && (
              <span>
                <button aria-label={`Move the mirror back along ${axis}`} title="Half a block back" onClick={() => edit({ do: "moveMirror", axis: k, by: -1 })}>−</button>
                <button aria-label={`Move the mirror on along ${axis}`} title="Half a block on" onClick={() => edit({ do: "moveMirror", axis: k, by: 1 })}>+</button>
              </span>
            )}
          </div>
        ))}
      </section>
      <section>
        <h2>Model</h2>
        <div className="text">
          <span className="label">Name</span>
          <TextField label="Name" value={b.name} onChange={(name) => edit({ do: "rename", name })} />
        </div>
        <NumberField label="Size of a block" value={b.size} onChange={(size) => edit({ do: "size", size }, gestureFor("blocks size"))} />
        <table className="gears facts">
          <tbody>
            <tr><td>Blocks</td><td>{facts.count}</td></tr>
            <tr><td>Wide, deep, high</td><td>{facts.size.join(" × ")}</td></tr>
            <tr><td>Separate pieces</td><td>{facts.pieces}</td></tr>
          </tbody>
        </table>
        {facts.pieces > 1 && <p className="hint warn">Blocks only hold together where their sides touch. An edge is not enough.</p>}
        {b.step !== null && (
          <>
            <h3>Move all blocks</h3>
            {AXES.map(([, axis], k) => (
              <div key={axis} className="mirror">
                <span className="label">{axis}</span>
                <span>
                  <button aria-label={`Move all blocks back along ${axis}`} onClick={() => edit({ do: "shift", axis: k, by: -1 })}>−</button>
                  <button aria-label={`Move all blocks on along ${axis}`} onClick={() => edit({ do: "shift", axis: k, by: 1 })}>+</button>
                </span>
              </div>
            ))}
          </>
        )}
      </section>
    </>
  );
}
