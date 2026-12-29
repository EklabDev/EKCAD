import { useEffect, useRef } from "react";
import { type Catalog, molecule as edit, type MoleculeState, type MoleculeUnit, type Shelf, showPage, type State } from "./engine";
import { TextField } from "./fields";
import { askMolecule } from "./files";
import { ObjectPanel } from "./Object";
import { shared } from "./settings";

/** What is in the search box, and where it will be looked for. */
const shelf = shared<Shelf>("entries");
const typed = shared("");
/** Where the last search went. Only that one can have found nothing. */
const asked = shared<Shelf | null>(null);

function search(where: Shelf, text: string) {
  shelf.set(where);
  typed.set(text);
  asked.set(where);
  edit({ do: "search", shelf: where, text: text.trim() });
}

async function chooseFile() {
  const path = await askMolecule();
  if (path) edit({ do: "file", path });
}

const SHELVES: [key: Shelf, name: string, label: string, examples: string, nothing: string][] = [
  ["entries", "Proteins and DNA", "Name, topic or entry", "Hemoglobin, insulin, 1BNA", "Nothing was found. Try fewer words, or the code of an entry, such as 1BNA."],
  ["compounds", "Small molecules", "Name of the molecule", "Caffeine, serotonin, aspirin", "Nothing was found. Try another name for it, in English. Some molecules have no known 3D shape."],
];
/** To begin with, for someone who only wants to see what this is. */
const EXAMPLES: [where: Shelf, text: string, name: string][] = [
  ["entries", "1BNA", "A piece of DNA"],
  ["entries", "Hemoglobin", "Hemoglobin"],
  ["compounds", "Caffeine", "Caffeine"],
];
const KINDS: [name: string, kinds: MoleculeUnit["kind"][]][] = [
  ["Proteins", ["protein"]], ["DNA and RNA", ["nucleic"]], ["Ligands", ["ligand", "small"]], ["Sugars", ["sugar"]], ["Ions", ["ion"]],
];
const atoms = (n: number) => (n === 1 ? "1 atom" : `${n.toLocaleString("en")} atoms`);

// ---- The left side ----

export function MoleculeTools({ state, m }: { state: State; m: MoleculeState }) {
  const others = state.steps.filter((s) => s.kind === "object-molecule" && s.id !== m.step && s.active && !s.suppressed);
  return (
    <aside className="library" aria-label="Molecule">
      <section>
        <h2>1. Find a molecule</h2>
        <Find m={m} />
        <div role="status">{m.busy && <p className="hint">{m.busy}…</p>}</div>
        {m.busy && <button className="wide" onClick={() => edit({ do: "cancel" })}>Cancel</button>}
        <button className="wide" disabled={!!m.busy} title="A file with the ending .cif, .mmcif, .pdb, .ent, .sdf or .mol. This needs no internet." onClick={() => void chooseFile()}>Use a file instead</button>
        {m.step !== null && <p className="hint">Another one takes the place of the molecule that is open. To keep both, press New molecule first.</p>}
      </section>
      <section>
        <h2>2. What is in it</h2>
        {m.step === null ? <p className="hint">Its chains and ligands appear here. You can leave some of them out.</p> : <Units units={m.facts.units} />}
      </section>
      <section>
        <h2>Molecules</h2>
        <div className="stack names">
          {others.map((s) => <button key={s.id} onClick={() => edit({ do: "open", step: s.id })}>{s.name}</button>)}
          {m.step !== null && <button onClick={() => edit({ do: "open", step: null })}>New molecule</button>}
        </div>
        <button className="wide" onClick={() => edit({ do: "close" })}>Done</button>
      </section>
    </aside>
  );
}

function Find({ m }: { m: MoleculeState }) {
  const where = shelf.use();
  const text = typed.use();
  const last = asked.use();
  const box = useRef<HTMLInputElement>(null);
  // The button that was pressed to agree is gone, so the keyboard goes on in the search box.
  const before = useRef(m.agreed);
  useEffect(() => {
    if (m.agreed && !before.current) box.current?.focus();
    before.current = m.agreed;
  }, [m.agreed]);
  if (!m.agreed) return <Agree servers={m.servers} />;
  const [, , label, examples, nothing] = SHELVES.find((s) => s[0] === where)!;
  const found = m.found.filter((h) => h.shelf === where);
  return (
    <>
      <div className="pair shelves" role="group" aria-label="What to look for">
        {SHELVES.map(([key, name]) => <button key={key} aria-pressed={key === where} onClick={() => shelf.set(key)}>{name}</button>)}
      </div>
      <form className="stack below" onSubmit={(e) => { e.preventDefault(); if (text.trim() && !m.busy) search(where, text); }}>
        <input ref={box} type="text" aria-label={label} placeholder={examples} value={text} maxLength={200} spellCheck={false} onChange={(e) => typed.set(e.target.value)} />
        <button disabled={!text.trim() || !!m.busy}>Search</button>
      </form>
      <div role="status">
        {m.nothing && (last ?? where) === where && <p className="hint">{nothing}</p>}
        {found.length > 0 && <p className="hint">{found.length} found. Choose one to make a model of it.</p>}
      </div>
      {found.length > 0 && (
        <ul className="hits" aria-label="Found">
          {found.map((h) => (
            <li key={h.id}>
              <button disabled={!!m.busy} title={h.title} onClick={() => edit({ do: "get", shelf: h.shelf, id: h.id })}>
                {h.title || h.id}
                <small>{[h.id, h.note, h.atoms !== null && atoms(h.atoms)].filter(Boolean).join(" · ")}</small>
              </button>
            </li>
          ))}
        </ul>
      )}
    </>
  );
}

function Agree({ servers: [files, search, about, compounds] }: { servers: MoleculeState["servers"] }) {
  return (
    <div className="consent">
      <p>Proteins and DNA come from the Protein Data Bank, and small molecules from PubChem. When you search or choose one, EKCAD asks these servers on the internet:</p>
      <ul>
        <li>{search}: finding proteins and DNA</li>
        <li>{about}: their titles and sizes</li>
        <li>{files}: their files</li>
        <li>{compounds}: small molecules</li>
      </ul>
      <p>They see your internet address, that EKCAD is asking, and what you search for or choose. Nothing else is sent, and nothing of your design. Read about them before you go on:</p>
      <div className="stack">
        <button onClick={() => void showPage("proteins")}>Rules of the Protein Data Bank</button>
        <button onClick={() => void showPage("compounds")}>About PubChem</button>
      </div>
      <button className="wide primary" onClick={() => edit({ do: "agree" })}>I agree, use these servers</button>
      <p className="hint">Without them you can still use a file.</p>
    </div>
  );
}

function Units({ units }: { units: MoleculeUnit[] }) {
  const on = units.filter((u) => u.on).length;
  if (units.length === 0) return <p className="hint">Nothing can be left out here.</p>;
  if (units.length === 1) return <p className="hint">Only {units[0].shown}. There is nothing to leave out.</p>;
  return (
    <>
      <div className="tally">
        <span>{on} of {units.length} shown</span>
        <button disabled={on === units.length} onClick={() => edit({ do: "all" })}>Show all</button>
      </div>
      <div className="units">
        {KINDS.map(([name, kinds]) => [name, units.filter((u) => kinds.includes(u.kind))] as const).filter(([, list]) => list.length > 0).map(([name, list]) => (
          <div key={name} role="group" aria-label={name}>
            <h3>{name}</h3>
            <ul>
              {list.map((u) => {
                const alone = u.on && on === 1;
                return (
                  <li key={u.key}>
                    <label title={alone ? "At least one has to stay" : undefined}>
                      <input type="checkbox" checked={u.on} disabled={alone} onChange={(e) => edit({ do: "unit", key: u.key, on: e.target.checked })} />
                      <span>{u.shown}</span>
                    </label>
                    <small>{atoms(u.atoms)}</small>
                    <button disabled={alone} aria-label={`Only this: ${u.shown}`} title="Leave out everything else" onClick={() => edit({ do: "only", key: u.key })}>Only this</button>
                  </li>
                );
              })}
            </ul>
          </div>
        ))}
      </div>
    </>
  );
}

// ---- The right side ----

export function MoleculePanel({ state, m, catalog }: { state: State; m: MoleculeState; catalog: Catalog }) {
  const row = state.steps.find((s) => s.id === m.step);
  if (m.step === null || !m.style) return <Start m={m} />;
  return (
    <>
      <section className="report">
        <div className="text">
          <span className="label">Name</span>
          <TextField label="Name" value={m.name} maxLength={80} onChange={(name) => edit({ do: "rename", name })} />
        </div>
        {row?.problem && <p className="warning" role="alert">{row.problem}</p>}
        {row?.note && <p className="hint">{row.note}</p>}
        <table className="gears facts">
          <tbody>{m.facts.rows.map(([name, value]) => <tr key={name}><td>{name}</td><td>{value}</td></tr>)}</tbody>
        </table>
      </section>
      <ObjectPanel object={m.style} catalog={catalog} onEdit={(action, gesture) => edit({ do: "style", action }, gesture)} />
      {m.facts.credits.length > 0 && (
        <section>
          <h2>Whose data it is</h2>
          {m.facts.credits.map((c) => <p key={c} className="hint">{c}</p>)}
          <div className="stack below">
            {m.source === "entries" && <button onClick={() => void showPage("proteins")}>Rules of the Protein Data Bank</button>}
            {m.source === "compounds" && <button onClick={() => void showPage("compounds")}>About PubChem</button>}
          </div>
        </section>
      )}
    </>
  );
}

/** Before there is a molecule: what to do first. */
function Start({ m }: { m: MoleculeState }) {
  return (
    <section>
      <p className="hint first">
        {m.agreed ? "Search for a molecule on the left and choose one, or use a file." : "Read on the left which servers are asked, and agree to them. Or use a file, which works without them."} Then you choose here how it looks and how large it is, and whether it gets a loop for a chain.
      </p>
      {m.agreed && (
        <>
          <p className="hint">For a first try, search for one of these:</p>
          <div className="stack below">
            {EXAMPLES.map(([where, text, name]) => <button key={text} disabled={!!m.busy} onClick={() => search(where, text)}>{name}</button>)}
          </div>
        </>
      )}
    </section>
  );
}
