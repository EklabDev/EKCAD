import { command, otherKey } from "./system";
import { type KeyboardEvent, type ReactNode, type Ref, useEffect, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState } from "react";

/** The height of a line. The same as in the style sheet. */
const LINE = 18;
/** Lines that are drawn above and below what can be seen. */
const MORE = 40;

const WORDS = new Set("module function if else for let each intersection_for assert echo use include true false undef".split(" "));
const MADE = new Set(
  "cube sphere cylinder polyhedron square circle polygon text import surface linear_extrude rotate_extrude translate rotate scale resize mirror multmatrix color offset hull minkowski union difference intersection render children projection abs sign sin cos tan asin acos atan atan2 floor round ceil ln log pow sqrt exp rands min max norm cross concat lookup str chr ord search version len is_undef is_bool is_num is_string is_list is_function parent_module".split(" "),
);
const PIECE = /\/\/.*|\/\*|"|[$A-Za-z_][$\w]*|\d+\.?\d*(?:[eE][-+]?\d+)?|\.\d+|[^\s\w"$/.]+|\s+|./g;

/** What a line begins inside of: nothing, a comment or a text. */
type Inside = "" | "comment" | "string";

/** Cuts a line into colored pieces. */
export function colored(line: string, inside: Inside): [pieces: [kind: string, text: string][], inside: Inside] {
  const out: [string, string][] = [];
  let at = 0;
  while (at < line.length) {
    if (inside) {
      const end = inside === "comment" ? /\*\//g : /(?:\\.|[^"\\])*"/y;
      end.lastIndex = at;
      const found = end.exec(line);
      const to = found ? end.lastIndex : line.length;
      out.push([inside, line.slice(at, to)]);
      at = to;
      if (found) inside = "";
      continue;
    }
    PIECE.lastIndex = at;
    const text = PIECE.exec(line)![0];
    at += text.length;
    if (text === "/*") {
      out.push(["comment", text]);
      inside = "comment";
    } else if (text === '"') {
      out.push(["string", text]);
      inside = "string";
    } else out.push([text.startsWith("//") ? "comment" : /^\.?\d/.test(text) ? "number" : WORDS.has(text) ? "word" : MADE.has(text) ? "made" : text.length > 1 && text.startsWith("$") ? "special" : "", text]);
  }
  return [out, inside];
}

/** How each line begins. Only signs that matter are looked at, so this is quick. */
function beginnings(lines: string[]): Inside[] {
  let inside: Inside = "";
  return lines.map((line) => {
    const was = inside;
    if (inside || line.includes("/*") || line.includes('"')) inside = colored(line, inside)[1];
    return was;
  });
}

/** Columns a text takes, with tabs, and signs that are twice as wide. */
function wide(text: string) {
  let n = 0;
  for (const c of text) n += c === "\t" ? 4 - (n % 4) : c > "\u2e7f" ? 2 : 1;
  return n;
}

export type Mark = { line: number; tone: string; text: string };
export type EditorRef = { go: (line: number) => void; focus: () => void };

/**
 * A text with colors and line numbers. The letters that are seen are drawn
 * behind a see-through text field, which does everything else.
 */
export function Editor(p: { label: string; value: string; locked: boolean; marks: Mark[]; onChange: (text: string) => void; onSave: () => void; ref?: Ref<EditorRef>; children?: ReactNode }) {
  const area = useRef<HTMLTextAreaElement>(null);
  const box = useRef<HTMLDivElement>(null);
  const [view, setView] = useState({ top: 0, height: 600 });
  const [find, setFind] = useState<string | null>(null);
  const [at, setAt] = useState(0);
  const lines = useMemo(() => p.value.split("\n"), [p.value]);
  const inside = useMemo(() => beginnings(lines), [lines]);
  const width = useMemo(() => Math.max(...lines.map((l) => (l.length > 20 ? wide(l) : 20))), [lines]);
  const digits = String(lines.length).length;

  // Only a text from elsewhere is put in, or typing could not be undone.
  useLayoutEffect(() => {
    const el = area.current!;
    if (el.value === p.value) return;
    const [from, to] = [el.selectionStart, el.selectionEnd];
    el.value = p.value;
    el.setSelectionRange(from, to);
  }, [p.value]);
  useEffect(() => {
    const el = box.current!;
    const look = () => setView({ top: el.scrollTop, height: el.clientHeight });
    const observer = new ResizeObserver(look);
    observer.observe(el);
    el.addEventListener("scroll", look, { passive: true });
    return () => (observer.disconnect(), el.removeEventListener("scroll", look));
  }, []);

  const show = (line: number) => {
    const el = box.current!;
    const y = line * LINE;
    if (y < el.scrollTop + LINE * 2 || y > el.scrollTop + el.clientHeight - LINE * 3) el.scrollTop = y - el.clientHeight / 3;
  };
  useImperativeHandle(p.ref, () => ({
    go: (line) => {
      const n = Math.min(line, lines.length) - 1;
      const from = lines.slice(0, n).reduce((sum, l) => sum + l.length + 1, 0);
      area.current!.focus({ preventScroll: true });
      area.current!.setSelectionRange(from, from + lines[n].length);
      box.current!.scrollLeft = 0;
      show(n);
    },
    focus: () => area.current!.focus({ preventScroll: true }),
  }));

  const found = useMemo(() => {
    if (!find) return [];
    const [text, word, out] = [p.value.toLowerCase(), find.toLowerCase(), [] as number[]];
    // Some letters become longer as small ones. Then only exact matches count.
    const [t, w] = text.length === p.value.length ? [text, word] : [p.value, find];
    for (let i = t.indexOf(w); i >= 0 && out.length < 5000; i = t.indexOf(w, i + w.length)) out.push(i);
    return out;
  }, [find, p.value]);
  const spots = useMemo(() => {
    const starts: number[] = [];
    let sum = 0;
    for (const l of lines) starts.push(sum), (sum += l.length + 1);
    let n = 0;
    return found.map((i) => {
      while (n + 1 < starts.length && starts[n + 1] <= i) n++;
      return { line: n, from: i - starts[n] };
    });
  }, [found, lines]);
  const now = found.length > 0 ? ((at % found.length) + found.length) % found.length : 0;
  useEffect(() => {
    if (find && spots[now]) show(spots[now].line);
  }, [find, now, found.length]);
  const openFind = () => {
    const el = area.current!;
    const chosen = p.value.slice(el.selectionStart, el.selectionEnd);
    const word = chosen && !chosen.includes("\n") ? chosen : (find ?? "");
    setFind(word);
    if (word) setAt(p.value.slice(0, el.selectionStart).toLowerCase().split(word.toLowerCase()).length - 1);
  };
  const closeFind = () => {
    if (found.length > 0) {
      const from = found[now];
      area.current!.setSelectionRange(from, from + find!.length);
    }
    setFind(null);
    area.current!.focus({ preventScroll: true });
  };

  /** Puts a text in the place of a part of it, as if it was typed. */
  const put = (from: number, to: number, text: string, select?: [number, number]) => {
    const el = area.current!;
    el.setSelectionRange(from, to);
    document.execCommand(text ? "insertText" : "delete", false, text);
    if (select) el.setSelectionRange(...select);
  };
  /** Changes all lines that are selected. */
  const eachLine = (change: (lines: string[]) => string[]) => {
    const { value, selectionStart: a, selectionEnd: b } = area.current!;
    const from = value.lastIndexOf("\n", a - 1) + 1;
    // A selection that ends before the first letter of a line leaves that line out.
    const last = b > a && value[b - 1] === "\n" ? b - 1 : b;
    const end = value.indexOf("\n", last);
    const to = end < 0 ? value.length : end;
    const old = value.slice(from, to);
    const text = change(old.split("\n")).join("\n");
    if (text === old) return;
    const one = !old.includes("\n");
    const caret = Math.max(from, b + text.length - old.length);
    put(from, to, text, one ? [caret, caret] : [from, from + text.length]);
  };

  const press = (e: KeyboardEvent) => {
    // The keys that choose a word of an input method belong to it. The last one
    // comes when it is over already, and only its number tells.
    if (e.nativeEvent.isComposing || e.keyCode === 229) return;
    const el = area.current!;
    const key = e.key.toLowerCase();
    const own = (run: () => void) => (e.preventDefault(), e.stopPropagation(), run());
    const held = command(e) && !otherKey(e) && !e.altKey;
    if (held && !e.shiftKey && key === "s") return own(() => e.repeat || p.onSave());
    if (held && !e.shiftKey && key === "f") return own(openFind);
    if (held && key === "g") return own(() => setAt(now + (e.shiftKey ? -1 : 1)));
    if (e.key === "Escape") return own(() => (find !== null ? closeFind() : el.blur()));
    if (p.locked || e.target !== el) return;
    if (held && key === "/")
      return own(() =>
        eachLine((l) => {
          const off = l.every((x) => x.trim() === "" || x.trimStart().startsWith("//"));
          return l.map((x) => (off ? x.replace(/^(\s*)\/\/ ?/, "$1") : x.trim() === "" ? x : x.replace(/^(\s*)/, "$1// ")));
        }),
      );
    if (e.key === "Tab" && !e.metaKey && !e.ctrlKey && !e.altKey)
      return own(() => {
        const { selectionStart: a, selectionEnd: b } = el;
        if (e.shiftKey) eachLine((l) => l.map((x) => x.replace(/^(\t| {1,2})/, "")));
        else if (p.value.slice(a, b).includes("\n")) eachLine((l) => l.map((x) => (x ? `  ${x}` : x)));
        else document.execCommand("insertText", false, "  ");
      });
    if (e.key === "Enter" && !e.metaKey && !e.ctrlKey && !e.altKey)
      return own(() => {
        const before = p.value.slice(p.value.lastIndexOf("\n", el.selectionStart - 1) + 1, el.selectionStart);
        document.execCommand("insertText", false, `\n${before.match(/^\s*/)![0]}${/[{([]\s*$/.test(before) ? "  " : ""}`);
      });
  };

  const first = Math.max(0, Math.floor(view.top / LINE) - MORE);
  const last = Math.min(lines.length, Math.ceil((view.top + view.height) / LINE) + MORE);
  const shown = lines.slice(first, last);
  const marks = new Map<number, Mark>();
  // The first one counts: errors come before warnings.
  p.marks.forEach((m) => marks.has(m.line) || marks.set(m.line, m));
  const gutter = `${digits + 3}ch`;
  return (
    <div className="editor" onKeyDown={press}>
      {find !== null && (
        <div className="finder" role="search">
          <input
            type="text"
            aria-label="Find in this file"
            placeholder="Find"
            autoFocus
            value={find}
            onChange={(e) => (setFind(e.target.value), setAt(0))}
            onKeyDown={(e) => e.key === "Enter" && e.keyCode !== 229 && (e.preventDefault(), setAt(now + (e.shiftKey ? -1 : 1)))}
          />
          <span role="status">{find ? (found.length > 0 ? `${now + 1} of ${found.length}` : "Not found") : ""}</span>
          <button aria-label="Previous" disabled={found.length < 2} onClick={() => setAt(now - 1)}>↑</button>
          <button aria-label="Next" disabled={found.length < 2} onClick={() => setAt(now + 1)}>↓</button>
          <button onClick={closeFind}>Done</button>
        </div>
      )}
      <div className="paper" ref={box}>
        <div className="sheet-of-code" style={{ height: lines.length * LINE + 16, width: `max(100%, calc(${width + 3}ch + ${gutter}))` }}>
          <div className="gutter" style={{ width: gutter, height: lines.length * LINE + 16 }} aria-hidden="true">
            <div style={{ transform: `translateY(${first * LINE}px)` }}>
              {shown.map((_, i) => {
                const mark = marks.get(first + i + 1);
                return <div key={first + i} data-tone={mark?.tone} title={mark?.text}>{first + i + 1}</div>;
              })}
            </div>
          </div>
          <div className="letters" style={{ left: gutter, transform: `translateY(${first * LINE}px)` }} aria-hidden="true">
            {shown.map((line, i) => (
              <div key={first + i} data-tone={marks.get(first + i + 1)?.tone}>
                {colored(line, inside[first + i])[0].map(([kind, text], k) => (kind ? <span key={k} className={`is-${kind}`}>{text}</span> : text))}
              </div>
            ))}
            {find &&
              spots.map((s, i) => s.line >= first && s.line < last && (
                <i key={i} data-now={i === now} style={{ top: (s.line - first) * LINE, left: `${wide(lines[s.line].slice(0, s.from))}ch`, width: `${wide(lines[s.line].slice(s.from, s.from + find.length))}ch` }} />
              ))}
          </div>
          <textarea
            ref={area}
            aria-label={p.label}
            defaultValue={p.value}
            readOnly={p.locked}
            spellCheck={false}
            autoCapitalize="off"
            autoCorrect="off"
            autoComplete="off"
            wrap="off"
            style={{ left: gutter, width: `calc(100% - ${gutter})` }}
            onChange={(e) => p.onChange(e.target.value)}
          />
        </div>
      </div>
    </div>
  );
}
