import { HERE, PC, signs } from "./system";
import { open } from "@tauri-apps/plugin-dialog";
import { type PointerEvent, useEffect, useRef, useState } from "react";
import { draftOf, draftsOf, dropDraft, expectNewScript, knownText, putDraft, saveDrafts, strayDrafts, useDrafts } from "./drafts";
import { Editor, type EditorRef } from "./Editor";
import { code, gestureFor, scad as edit, type ScadMessage, type ScadSetting, type ScadState, type ScadValue, send, type State } from "./engine";
import { Check, clamp, NumberField, TextField } from "./fields";
import { kept, shared } from "./settings";

/** The file that is shown, if it is not the main one, and a line to go to. */
const at = shared<{ step: number; file: string; line: number | null; count: number } | null>(null);
/** How much of the view the code takes. */
export const share = kept<number>("ekcad.code.share", 0.5, (v) => typeof v === "number" && v >= 0.2 && v <= 0.8);

const show = (s: ScadState, file: string, line: number | null = null) => at.set({ step: s.step!, file, line, count: (at.get()?.count ?? 0) + 1 });

async function choose(state: State, what: "folder" | "file", isNew: boolean) {
  const path = what === "folder" ? await open({ directory: true }) : await open({ filters: [{ name: "SCAD files", extensions: ["scad"] }] });
  if (path) {
    if (isNew) expectNewScript(state);
    edit({ do: "choose", path, new: isNew });
  }
}
const LIBRARY = "@library/";
const nameOf = (file: string) => (file.startsWith(LIBRARY) ? file.slice(LIBRARY.length) : file);

// ---- The left side ----

export function ScadTools({ state, s }: { state: State; s: ScadState }) {
  useDrafts();
  const shown = at.use();
  const others = state.steps.filter((x) => x.kind === "scad" && x.id !== s.step && x.active && !x.suppressed);
  const now = shown?.step === s.step ? shown.file : s.main;
  const troubles = (file: string) => (s.messages.some((m) => m.tone === "error" && m.file === file) ? "error" : s.messages.some((m) => m.tone === "warning" && m.file === file) ? "warning" : undefined);
  const list = (library: boolean) =>
    s.files
      .filter((f) => f.library === library)
      .sort((a, b) => Number(b.name === s.main) - Number(a.name === s.main) || a.name.localeCompare(b.name))
      .map((f) => (
        <li key={f.name}>
          <button aria-current={f.name === now} data-tone={troubles(f.name)} disabled={!f.text} title={f.text ? nameOf(f.name) : `${nameOf(f.name)} is not a text`} onClick={() => show(s, f.name)}>
            <span>{nameOf(f.name)}</span>
            {draftOf(state, f.name) && <b title="Not saved">•</b>}
          </button>
        </li>
      ));
  const libraries = list(true);
  return (
    <aside className="library" aria-label="SCAD">
      {s.openscad && (
        <section>
          <h2>OpenSCAD is needed</h2>
          <p className="warning">{s.openscad}</p>
          <p className="hint">It is free. {PC ? "On its page, take the newest installer for Windows under Development Snapshots, and install it." : "On its page, take the newest one for the Mac under Development Snapshots, and put it into your Applications folder."}</p>
          <div className="numbers">
            <button className="primary" onClick={() => edit({ do: "get" })}>Go to its page</button>
            <button onClick={() => edit({ do: "find" })}>Look again</button>
          </div>
        </section>
      )}
      <section>
        <h2>Folder</h2>
        {s.folder && <p className="hint first path" title={s.folder}>{s.folder}</p>}
        {s.step !== null && !s.folder && (
          <>
            <p className="hint first path">{s.lost ? (s.other ? `These files were kept with the design. ${s.lost} on ${HERE} may be something else.` : `${s.lost} is not on ${HERE}. These are the files that were kept with the design.`) : "These files are only in the design."}</p>
            {s.other && <button className="wide" title="From then on, the files in it are used" onClick={() => edit({ do: "link" })}>Use the folder on {HERE}</button>}
            <button className="wide" title="Puts them into a new folder, so that you can use them in other programs too" onClick={async () => { const path = await open({ directory: true }); if (path) edit({ do: "extract", path }); }}>Save them in a folder</button>
          </>
        )}
        {(s.mains.length > 1 || s.choosing) && (
          <label className="choice">
            Main file
            <select value={s.choosing ? "" : s.main} onChange={(e) => edit({ do: "main", file: e.target.value })}>
              {s.choosing && <option value="" disabled>Choose the file to run</option>}
              {(s.choosing || s.mains.includes(s.main) ? s.mains : [s.main, ...s.mains]).map((m) => <option key={m}>{m}</option>)}
            </select>
          </label>
        )}
        <div className="numbers">
          <button className={s.step === null && !s.choosing ? "primary" : ""} onClick={() => void choose(state, "folder", s.step === null)}>{s.step === null ? "Open a folder" : "Use another folder"}</button>
          {s.step === null && <button onClick={() => void choose(state, "file", true)}>Open a file</button>}
          {s.step === null && <button title="With a small example to begin with" onClick={() => (expectNewScript(state), edit({ do: "starter" }))}>Start a new file</button>}
        </div>
      </section>
      {s.step !== null && (
        <section>
          <h2>Files</h2>
          <ul className="files">{list(false)}</ul>
          {libraries.length > 0 && (
            <details open={now.startsWith(LIBRARY) || undefined}>
              <summary>{libraries.length === 1 ? "1 file" : `${libraries.length} files`} from libraries</summary>
              <ul className="files">{libraries}</ul>
            </details>
          )}
          {strayDrafts(state).map((d) => (
            <p key={d.file} className="hint">
              What you typed in {d.file} is not saved, and the file is not used now.{" "}
              <button onClick={() => dropDraft(state, d.file)}>Discard it</button>
            </p>
          ))}
          <p className="hint">Files that are used are found by themselves, and kept with the design.</p>
        </section>
      )}
      {(others.length > 0 || s.step !== null) && (
        <section>
          <h2>Go to</h2>
          <div className="stack">
            {others.map((x) => <button key={x.id} onClick={() => send({ type: "editStep", step: x.id })}>{x.name}</button>)}
            {s.step !== null && <button onClick={() => edit({ do: "open", step: null })}>Another SCAD file</button>}
          </div>
        </section>
      )}
    </aside>
  );
}

// ---- The settings ----

/** "$stem_inner_slop" is read more easily as "Stem inner slop". */
const plain = (key: string) => {
  const words = key.replace(/^\$/, "").replace(/_+/g, " ").trim();
  return words ? words[0].toUpperCase() + words.slice(1) : key;
};
const same = (a: ScadValue, b: ScadValue) => JSON.stringify(a) === JSON.stringify(b);

export function ScadPanel({ state, s }: { state: State; s: ScadState }) {
  useDrafts();
  const groups = [...new Set(s.settings.map((f) => f.group))];
  const changed = s.settings.filter((f) => !same(f.value, f.initial)).length;
  const typed = !!draftOf(state, s.main);
  if (s.settings.length === 0)
    return (
      <section>
        <p className="hint first">
          {s.step === null ? "The settings of the file will be here." : s.ask ? "The settings appear once the file may run." : !s.read ? (s.running ? "Reading the settings…" : s.openscad ? "The settings appear when OpenSCAD is there to read them." : s.failed ? "The settings appear once the file runs without an error." : "The settings appear when the file is run.") : "This file has no settings. Every plain value at its top becomes one, such as width = 20; and a comment above it explains it."}
        </p>
      </section>
    );
  return (
    <section className="object scad">
      {groups.map((g) => (
        <details key={`${s.step} ${s.main} ${g}`} open={groups.length < 4 || g === groups[0] || undefined}>
          <summary>{g}</summary>
          {s.settings.filter((f) => f.group === g).map((f) => <Setting key={f.key} step={s.step!} f={f} />)}
        </details>
      ))}
      <div className="numbers">
        <button disabled={changed === 0 || typed} title={typed ? "Save the changes to the code first" : "Makes these the values in the code"} onClick={() => edit({ do: "write" })}>Write into the file</button>
        <button disabled={changed === 0} onClick={() => edit({ do: "reset", key: null })}>Back to the file</button>
      </div>
      <p className="hint">{changed === 0 ? "All settings are as in the file. Changing them here does not change the code." : `${changed} ${changed === 1 ? "setting differs" : "settings differ"} from the file.`}</p>
    </section>
  );
}

function Setting({ step, f }: { step: number; f: ScadSetting }) {
  const { key, value } = f;
  const name = plain(key);
  const set = (v: ScadValue, moving = false) => edit({ do: "set", key, value: v }, moving ? gestureFor(`scad ${step} ${key}`) : 0);
  const about = f.about ?? "";
  let field;
  if (f.options.length > 0) {
    const chosen = f.options.findIndex((o) => same(o[1], value));
    field = (
      <label className="choice">
        {name}
        <select value={chosen} onChange={(e) => set(f.options[Number(e.target.value)][1])}>
          {chosen < 0 && <option value={-1} disabled>{String(value)}</option>}
          {f.options.map(([label], i) => <option key={i} value={i}>{label}</option>)}
        </select>
      </label>
    );
  } else if (typeof value === "boolean") field = <Check label={name} on={value} onChange={set} />;
  else if (typeof value === "string")
    field = (
      <div className="text">
        <span className="label">{name}</span>
        <TextField label={name} value={value} maxLength={f.most ?? 10_000} onChange={set} />
      </div>
    );
  else if (Array.isArray(value))
    field = (
      <div role="group" aria-label={name}>
        <span className="label">{name}</span>
        {value.map((v, i) => <NumberField key={i} unit="" places={8} label={"XYZW"[i] ?? `${i + 1}`} value={v} onChange={(n) => set(value.map((o, k) => (k === i ? n : o)))} />)}
      </div>
    );
  else {
    const { min, max } = f;
    field = (
      <>
        <NumberField unit="" places={8} label={name} value={value} onChange={set} />
        {min != null && max != null && max > min && <input type="range" aria-label={name} min={min} max={max} step={f.step ?? "any"} value={value} onChange={(e) => set(Number(e.target.value), true)} />}
      </>
    );
  }
  const differs = !same(value, f.initial);
  return (
    <div className="setting" data-changed={differs}>
      {field}
      {(about || differs) && (
        <p>
          {about}
          {differs && <button title={`The file has ${Array.isArray(f.initial) ? `[${f.initial.join(", ")}]` : f.initial === "" ? "no text" : String(f.initial)}`} onClick={() => edit({ do: "reset", key })}>Reset</button>}
        </p>
      )}
    </div>
  );
}

// ---- The code, beside the 3D view ----

export function ScadCode({ state, s }: { state: State; s: ScadState }) {
  const wanted = at.use();
  const part = share.use();
  const grip = (e: PointerEvent<HTMLDivElement>) => {
    if (e.type === "pointerdown") e.currentTarget.setPointerCapture(e.pointerId);
    else if (e.currentTarget.hasPointerCapture(e.pointerId)) {
      const r = e.currentTarget.closest(".view")!.getBoundingClientRect();
      share.set(clamp((r.right - e.clientX) / r.width, 0.2, 0.8));
    }
  };
  useEffect(() => {
    document.documentElement.style.setProperty("--code", `${part * 100}%`);
    document.documentElement.style.setProperty("--code-part", String(part));
  }, [part]);
  const file = s.files.find((f) => wanted?.step === s.step && f.name === wanted?.file && f.text) ?? s.files.find((f) => f.name === s.main);
  return (
    <div className="code" role="group" aria-label="Code">
      <div className="divider" title="Drag to make the code wider or narrower" onPointerDown={grip} onPointerMove={grip} onDoubleClick={() => share.set(0.5)} />
      {s.step === null ? (
        <div className="blank">
          <p>{s.choosing ? "Which file makes the shape?" : "Shapes from code, made by OpenSCAD"}</p>
          {s.choosing ? (
            <ul className="files">{s.mains.slice(0, 200).map((m) => <li key={m}><button onClick={() => edit({ do: "main", file: m })}><span>{m}</span></button></li>)}</ul>
          ) : (
            <small>Open a folder with SCAD files, or start a new file.</small>
          )}
        </div>
      ) : (
        <>
          {s.ask && (
            <div className="notice" role="alert">
              <p>
                <b>{s.brings ? `Run the libraries that came with this design? They are not on ${HERE}.` : s.folder ? (s.alone ? `Run ${s.main} in ${s.folder.split("/").pop()}?` : `Run the SCAD files in ${s.folder.split("/").pop()}?`) : "Run the SCAD files of this design?"}</b>
                {" "}They cannot start other programs, but they can read any file that you can read. Say yes if you trust where they are from.
              </p>
              <button className="primary" onClick={() => edit({ do: "allow" })}>Run them</button>
            </div>
          )}
          {file ? <Text key={`${s.step} ${file.name}`} state={state} s={s} file={file} line={wanted?.step === s.step && wanted.file === file.name ? wanted : null} /> : <div className="blank" />}
          <Below key={s.step} state={state} s={s} />
        </>
      )}
    </div>
  );
}

function Text({ state, s, file, line }: { state: State; s: ScadState; file: ScadState["files"][number]; line: { line: number | null; count: number } | null }) {
  useDrafts();
  const [read, setRead] = useState<{ text: string; stamp: string } | null>(null);
  // What was just saved here is known already.
  const now = knownText(file.stamp);
  const saved = now === undefined ? read : { text: now, stamp: file.stamp };
  const editor = useRef<EditorRef>(null);
  const draft = draftOf(state, file.name);
  useEffect(() => {
    let over = false;
    void code(file.name).then((c) => {
      if (over || !c) return;
      setRead({ text: c[0], stamp: c[1] });
    });
    return () => void (over = true);
  }, [file.name, file.stamp]);
  // It is the same as in the file, if somebody else wrote it there.
  useEffect(() => {
    if (saved && draft && draft.text === saved.text) dropDraft(state, file.name);
  }, [saved?.stamp, draft?.text]);
  const gone = useRef(0);
  useEffect(() => {
    if (!saved || !line?.line || gone.current === line.count) return;
    gone.current = line.count;
    editor.current?.go(line.line);
  }, [saved !== null, line?.count]);
  if (!saved) return <div className="blank" />;
  const locked = file.library || !file.text;
  const other = draft && draft.base !== saved.stamp;
  const marks = s.messages.filter((m) => m.file === file.name && m.line !== null && ["error", "trace", "warning"].includes(m.tone)).map((m) => ({ line: m.line!, tone: m.tone, text: m.text }));
  const save = () => {
    if (locked) return;
    // Without a change it still runs again.
    if (saveDrafts(state) === null) edit({ do: "run" });
  };
  return (
    <>
      <div className="title">
        <span title={nameOf(file.name)}>{nameOf(file.name)}{draft && <b title="Not saved"> •</b>}</span>
        {locked ? (
          <small>{file.library ? "Part of a library, so it cannot be changed here" : "Not saved as UTF-8 text, so it cannot be changed here"}</small>
        ) : (
          <>
            {draft && <button title="Takes back everything since it was saved" onClick={() => dropDraft(state, file.name)}>Discard</button>}
            <button className={draft ? "primary" : ""} disabled={!draft && (s.ask || !!s.openscad)} title={signs("⌘S")} onClick={save}>{draftsOf(state).length > 0 ? "Save and run" : "Run"}</button>
          </>
        )}
      </div>
      {other && (
        <div className="notice" role="alert">
          <p>Another program changed this file since you began to type.</p>
          <button onClick={() => dropDraft(state, file.name)}>Take its text</button>
          <button onClick={() => putDraft(state, file.name, draft.text, saved.stamp)}>Keep mine</button>
        </div>
      )}
      <Editor
        ref={editor}
        label={`Code of ${file.name}`}
        value={draft?.text ?? saved.text}
        locked={locked}
        marks={marks}
        onSave={save}
        onChange={(text) => (text === saved.text ? dropDraft(state, file.name) : putDraft(state, file.name, text, draft?.base ?? saved.stamp))}
      />
    </>
  );
}

/** What came of the last run. Warnings alone are only counted, as some files have a hundred. */
function Below({ state, s }: { state: State; s: ScadState }) {
  const [chosen, setChosen] = useState<boolean | null>(null);
  const failed = s.messages.some((m) => m.tone === "error");
  // An error is shown again, even if the list was closed before.
  useEffect(() => setChosen(null), [failed]);
  const open = chosen ?? s.messages.some((m) => m.tone === "error" || m.tone === "echo");
  return (
    <>
      <Status state={state} s={s} open={open} onOpen={setChosen} />
      {open && <Messages s={s} />}
    </>
  );
}

function Status({ state, s, open, onOpen }: { state: State; s: ScadState; open: boolean; onOpen: (open: boolean) => void }) {
  const warnings = s.messages.filter((m) => m.tone === "warning").length;
  const count = s.messages.length;
  const text = s.failed ?? (s.openscad ? "OpenSCAD is needed to run this" : s.ask ? "It has not been run" : s.stopped ? "Stopped" : s.stale ? "Waiting to run" : s.seconds > 0 ? `Made in ${s.seconds < 10 ? s.seconds.toFixed(1) : Math.round(s.seconds)} s` : "Up to date");
  return (
    <div className="status" role="status" data-failed={!s.running && !!s.failed}>
      {s.running ? (
        <>
          <span className="busy">Running {s.main}…</span>
          <button onClick={() => send({ type: "stop" })}>Stop</button>
        </>
      ) : (
        <span>
          {text}
          {s.stale && state.bodies.length > 0 && (s.failed || s.stopped || s.ask || s.openscad) && <small> The shape is from before.</small>}
        </span>
      )}
      {count > 0 && (
        <button aria-expanded={open} onClick={() => onOpen(!open)}>
          {open ? "Hide messages" : warnings === count ? `${count} ${count === 1 ? "warning" : "warnings"}` : `${count} ${count === 1 ? "message" : "messages"}`}
        </button>
      )}
    </div>
  );
}

const TONES: Record<ScadMessage["tone"], string> = { error: "Error", trace: "From", warning: "Warning", echo: "Echo", old: "Outdated" };

function Messages({ s }: { s: ScadState }) {
  const [old, setOld] = useState(false);
  const quiet = s.messages.filter((m) => m.tone === "old");
  const list = s.messages.filter((m) => old || m.tone !== "old");
  if (s.messages.length === 0) return null;
  return (
    <ul className="messages" aria-label="What OpenSCAD says">
      {list.map((m, i) => {
        const file = m.file !== null && s.files.some((f) => f.name === m.file && f.text) ? m.file : null;
        const place = m.file && `${nameOf(m.file)}${m.line === null ? "" : `, line ${m.line}`}`;
        const inner = (
          <>
            <b>{TONES[m.tone]}</b>
            <span>{m.text}</span>
            {place && <small>{place}</small>}
          </>
        );
        return <li key={i} data-tone={m.tone}>{file ? <button title="Go there" onClick={() => show(s, file, m.line)}>{inner}</button> : <div>{inner}</div>}</li>;
      })}
      {quiet.length > 0 && <li><button onClick={() => setOld(!old)}><span>{old ? "Hide what is outdated" : `${quiet.length} outdated ${quiet.length === 1 ? "way" : "ways"} of writing, which still work`}</span></button></li>}
    </ul>
  );
}
