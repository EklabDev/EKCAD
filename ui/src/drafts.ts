// Texts of SCAD files that were changed here but not saved. They are kept on
// this computer, so that quitting EKCAD does not lose them.
import { send, scad, type State } from "./engine";
import { shared } from "./settings";

/** `base` is the stamp of the text it began with. */
export type Draft = { design: string; step: number; file: string; text: string; base: string };

const NAME = "ekcad.scad.drafts";
function read(): Draft[] {
  try {
    const v = JSON.parse(localStorage.getItem(NAME) ?? "[]");
    const ok = (d: any) => d && Number.isInteger(d.step) && [d.design, d.file, d.text, d.base].every((x) => typeof x === "string");
    return Array.isArray(v) ? v.filter(ok) : [];
  } catch {
    return [];
  }
}
const all = shared<Draft[]>(read());
let timer = 0;
const keep = () => {
  try {
    localStorage.setItem(NAME, JSON.stringify(all.get().slice(-50)));
  } catch {
    // There is no room for them. They are still there until EKCAD quits.
  }
};
function set(list: Draft[]) {
  all.set(list);
  clearTimeout(timer);
  timer = window.setTimeout(keep, 400);
}
window.addEventListener("pagehide", keep);

const design = (s: State) => s.path ?? "";
const is = (d: Draft, s: State, step: number | null, file?: string) => d.design === design(s) && d.step === step && (file === undefined || d.file === file);

export const useDrafts = all.use;
const ofStep = (s: State) => all.get().filter((d) => is(d, s, s.scad?.step ?? null));
const inUse = (d: Draft, s: State) => !!s.scad?.files.some((f) => f.name === d.file && f.text && !f.library);
/** The drafts of the open script that can be saved. */
export const draftsOf = (s: State) => ofStep(s).filter((d) => inUse(d, s));
/** Those of files that the script does not use any more. */
export const strayDrafts = (s: State) => ofStep(s).filter((d) => !inUse(d, s));
export const draftOf = (s: State, file: string) => all.get().find((d) => is(d, s, s.scad?.step ?? null, file));
/** Drafts of the design, whichever step they belong to. */
export const hasDrafts = (s: State) => all.get().some((d) => d.design === design(s) && s.steps.some((x) => x.id === d.step && x.kind === "scad"));

export function putDraft(s: State, file: string, text: string, base: string) {
  const step = s.scad?.step;
  if (step == null) return;
  set([...all.get().filter((d) => !is(d, s, step, file)), { design: design(s), step, file, text, base }]);
}
export function dropDraft(s: State, file: string) {
  if (draftOf(s, file)) set(all.get().filter((d) => !is(d, s, s.scad?.step ?? null, file)));
}
/** Another design takes the place of this one. */
export const dropDrafts = (path: string | null) => set(all.get().filter((d) => d.design !== (path ?? "")));
/** The design got another name. */
export function moveDrafts(from: string | null, to: string) {
  const old = from ?? "";
  if (old !== to) set(all.get().filter((d) => d.design !== to).map((d) => (d.design === old ? { ...d, design: to } : d)));
}

/** Texts by their stamps, so that a saved one need not be asked for again. */
const known = new Map<string, string>();
export const knownText = (stamp: string) => known.get(stamp);

/** What was sent to be saved, until the answer is there. */
let sent: { ticket: number; drafts: Draft[]; more: boolean } | null = null;
let tickets = Date.now();
/** A new step was asked for. Old drafts with its number are not about it. */
let fresh: { design: string; steps: number[] } | null = null;
export const expectNewScript = (s: State) => void (fresh = { design: design(s), steps: s.steps.map((x) => x.id) });

/** Saves the texts of the open script. Tells the number of the answer, or null if there was nothing to save. */
export function saveDrafts(s: State): number | null {
  if (sent) {
    // What was typed since then goes after it.
    sent.more = true;
    return sent.ticket;
  }
  const mine = draftsOf(s);
  if (mine.length === 0) return null;
  sent = { ticket: ++tickets, drafts: mine, more: false };
  scad({ do: "save", files: mine.map(({ file, text, base }) => ({ file, text, base })), ticket: sent.ticket });
  return sent.ticket;
}

/** Looks at each new state for the answer. What was saved is no draft any more. */
export function settleDrafts(s: State) {
  // It may also not come, for example if the folder has no SCAD files.
  if (fresh && (!s.scad || fresh.design !== design(s))) fresh = null;
  const step = s.scad?.step ?? null;
  if (fresh && step !== null) {
    const isNew = !fresh.steps.includes(step);
    fresh = null;
    if (isNew && all.get().some((d) => is(d, s, step))) set(all.get().filter((d) => !is(d, s, step)));
  }
  if (!sent) return;
  if (!s.scad) return void (sent = null);
  const [ticket, ok] = s.scad.saved;
  if (ticket !== sent.ticket) return;
  const { drafts, more } = sent;
  sent = null;
  if (!ok) return;
  if (known.size > 60) known.clear();
  const stamps = new Map(s.scad.files.map((f) => [f.name, f.stamp]));
  const next = all.get().flatMap((d) => {
    const was = drafts.find((x) => x.design === d.design && x.step === d.step && x.file === d.file);
    const stamp = stamps.get(d.file);
    if (!was || !stamp) return [d];
    known.set(stamp, was.text);
    return d.text === was.text ? [] : [{ ...d, base: stamp }];
  });
  set(next);
  if (more) saveDrafts(s);
}
/** Opens the first script with a text that is not saved, for the question what to do with it. */
export function openDrafts(s: State) {
  if (ofStep(s).length > 0) return;
  const d = all.get().find((x) => x.design === design(s) && s.steps.some((y) => y.id === x.step && y.kind === "scad"));
  if (d) send({ type: "editStep", step: d.step });
}
