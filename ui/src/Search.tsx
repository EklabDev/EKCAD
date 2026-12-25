import { useEffect, useMemo, useRef, useState } from "react";
import { Dialog } from "./fields";
import { KEYS, keyOf, ownKeys, pressed, pretty } from "./settings";

/** Where a command makes sense. */
export type Where = "build" | "feature" | "sketch" | "sculpt" | "plugin";
export type Action = {
  id: string;
  name: string;
  group: string;
  /** Other words someone may look for. */
  words?: string;
  in: Where[];
  /** Search finds it everywhere, though its key only works in those. */
  everywhere?: boolean;
  off?: boolean;
  /** Also while a field is being typed in. */
  typing?: boolean;
  run: () => void;
};

/** Words may be typed in any order, and only partly. Better matches come first. */
function find(actions: Action[], text: string) {
  const wanted = text.toLowerCase().split(/\s+/).filter(Boolean);
  const score = (a: Action) => {
    const name = a.name.toLowerCase();
    const all = `${name} ${a.group.toLowerCase()} ${a.words ?? ""}`;
    if (!wanted.every((w) => all.includes(w))) return -1;
    return wanted.reduce((n, w) => n + (name.startsWith(w) ? 4 : name.includes(` ${w}`) ? 3 : name.includes(w) ? 2 : 1), 0) - name.length / 100;
  };
  if (wanted.length === 0) return actions;
  return actions.map((a) => [score(a), a] as const).filter((x) => x[0] >= 0).sort((x, y) => y[0] - x[0]).map((x) => x[1]);
}

export function Search({ actions, onClose }: { actions: Action[]; onClose: () => void }) {
  const [text, setText] = useState("");
  const [at, setAt] = useState(0);
  const found = useMemo(() => find(actions.filter((a) => !a.off && a.id !== "search"), text), [text]);
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => ref.current!.showModal(), []);
  useEffect(() => ref.current!.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" }), [at, found]);
  const run = (a?: Action) => {
    if (!a) return;
    onClose();
    a.run();
  };
  return (
    <dialog ref={ref} className="search" aria-label="Find a command" onCancel={onClose} onPointerDown={(e) => e.target === e.currentTarget && onClose()}>
      <input
        type="text"
        role="combobox"
        aria-expanded
        aria-controls="found"
        aria-activedescendant={found[at] && `found-${at}`}
        aria-label="Find a command"
        placeholder="What do you want to do?"
        autoFocus
        value={text}
        onChange={(e) => (setText(e.target.value), setAt(0))}
        onKeyDown={(e) => {
          const by = { ArrowDown: 1, ArrowUp: -1 }[e.key];
          if (by && found.length > 0) (e.preventDefault(), setAt((at + by + found.length) % found.length));
          else if (e.key === "Enter") (e.preventDefault(), run(found[at]));
        }}
      />
      <ul id="found" role="listbox" aria-label="Commands">
        {found.map((a, i) => (
          <li key={a.id} id={`found-${i}`} role="option" aria-selected={i === at} onPointerMove={() => i !== at && setAt(i)} onClick={() => run(a)}>
            <span>{a.name}</span>
            <small>{a.group}</small>
            <kbd>{pretty(keyOf(a.id))}</kbd>
          </li>
        ))}
        {found.length === 0 && <li className="none">Nothing here is called that. Other modes have more commands.</li>}
      </ul>
    </dialog>
  );
}

const FIXED = ["escape", "enter", "backspace", "delete", "tab", "space", "arrowup", "arrowdown", "arrowleft", "arrowright"];

export function Shortcuts({ actions, onClose }: { actions: Action[]; onClose: () => void }) {
  const own = ownKeys.use();
  const [text, setText] = useState("");
  const [waiting, setWaiting] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const put = (id: string, key: string) => {
    const next = { ...own, [id]: key };
    if (key === (KEYS[id] ?? "")) delete next[id];
    return next;
  };
  function take(a: Action, key: string) {
    setWaiting(null);
    if (FIXED.includes(key.replace(/^(cmd\+)?(shift\+)?/, ""))) return setNote(`${pretty(key)} always does the same and cannot be changed.`);
    // Two commands can share a key only if they are never there together.
    const other = actions.find((b) => b.id !== a.id && keyOf(b.id) === key && b.in.some((w) => a.in.includes(w)));
    const next = put(a.id, key);
    if (other) next[other.id] = "";
    ownKeys.set(next);
    setNote(other ? `${pretty(key)} was taken from ${other.name}.` : null);
  }
  // A click does not give a button the keyboard on the Mac, so the whole page listens.
  useEffect(() => {
    const a = actions.find((x) => x.id === waiting);
    if (!a) return;
    const press = (e: KeyboardEvent) => {
      const key = pressed(e);
      e.preventDefault();
      e.stopPropagation();
      if (key === "escape") setWaiting(null);
      else if (key === "backspace") (setWaiting(null), ownKeys.set(put(a.id, "")));
      else if (key !== "") take(a, key);
    };
    window.addEventListener("keydown", press, true);
    return () => window.removeEventListener("keydown", press, true);
  });
  return (
    <Dialog title="Shortcuts" wide onClose={onClose}>
      <input type="text" aria-label="Find a command" placeholder="Find a command" value={text} onChange={(e) => setText(e.target.value)} />
      <ul className="shortcuts">
        {find(actions, text).map((a) => (
          <li key={a.id}>
            <span>{a.name}<small>{a.group}</small></span>
            {(own[a.id] ?? KEYS[a.id] ?? "") !== (KEYS[a.id] ?? "") && <button title="Back to how it was" aria-label={`Reset the shortcut of ${a.name}`} onClick={() => ownKeys.set(put(a.id, KEYS[a.id] ?? ""))}>↺</button>}
            <button
              className="key"
              aria-label={`Shortcut of ${a.name}: ${pretty(keyOf(a.id)) || "none"}`}
              aria-pressed={waiting === a.id}
              onClick={() => (setNote(null), setWaiting(waiting === a.id ? null : a.id))}
            >
              {waiting === a.id ? "Press keys" : pretty(keyOf(a.id)) || "None"}
            </button>
          </li>
        ))}
      </ul>
      <p className="hint" role="status">{note ?? "Click a shortcut, then press the new keys. Delete removes it."}</p>
      <div className="answers">
        <button disabled={Object.keys(own).length === 0} onClick={() => (ownKeys.set({}), setNote(null))}>Reset all</button>
        <span className="space" />
        <button className="primary" onClick={onClose}>Done</button>
      </div>
    </Dialog>
  );
}
