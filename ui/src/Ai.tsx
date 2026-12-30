import { HERE, PC } from "./system";
import { useEffect, useRef, useState } from "react";
import { type AiQuestion, type AiRequest, type AiState, aiSetup, send } from "./engine";
import { Dialog, toClipboard } from "./fields";

const changes = (n: number) => (n === 1 ? "1 change" : `${n} changes`);

/** Takes back a whole request. If the person changed something since, it asks first. */
function UndoRequest({ request, name, busy }: { request: AiRequest; name: string; busy: boolean }) {
  const [sure, setSure] = useState(false);
  useEffect(() => setSure(false), [request.changes, request.others]);
  const undo = () => (setSure(false), send({ type: "ai", action: { do: "undo", request: request.id } }));
  if (request.changes === 0) return null;
  if (sure)
    return (
      <span className="sure">
        {request.others > 0 && <span>This also takes back {request.others === 1 ? "1 change" : `${request.others} changes`} that came after it.</span>}
        {request.cut && <span>Its oldest changes are too far back for undo. They stay.</span>}
        <button onClick={() => setSure(false)}>Cancel</button>
        <button onClick={undo}>Undo all</button>
      </span>
    );
  return <button disabled={busy} onClick={() => (request.others > 0 || request.cut ? setSure(true) : undo())}>{name}</button>;
}

/** What an AI app does right now, or did last. */
export function AiCard({ ai, onOpen }: { ai: AiState; onOpen: () => void }) {
  // The one that is worked on, or else the last one that changed something.
  const shown = ai.requests.find((r) => r.open) ?? ai.requests.find((r) => r.changes > 0);
  // One that was closed stays away until something new is asked for.
  const [closed, setClosed] = useState<number[]>([]);
  if (!shown || closed.includes(shown.id)) return null;
  const working = shown.open ? ai.working : null;
  return (
    <section className="card ai" aria-label="AI app">
      <h2 className="with">
        <span><i className="beacon" data-busy={!!working} />{shown.client}</span>
        <button aria-label="Close" onClick={() => setClosed([...closed, shown.id])}>×</button>
      </h2>
      <p>{shown.what}</p>
      <p className="quiet" role="status">{working ? `${working.title}…` : changes(shown.changes)}</p>
      <div className="doing">
        <UndoRequest request={shown} name="Undo what the AI did" busy={!!ai.working} />
        {ai.on && ai.working && <button title="Switches the AI connection off" onClick={() => send({ type: "ai", action: { do: "switch", on: false } })}>Stop</button>}
        {!ai.working && <button onClick={onOpen}>More</button>}
      </div>
    </section>
  );
}

const TYPING = "input:not([type=checkbox], [type=radio], [type=range], [type=button]), textarea:not([readonly]), select, [contenteditable=true]";

/** Whether a mouse button is down, as during a drag or a click. */
let held = false;
addEventListener("pointerdown", () => { held = true; }, true);
for (const end of ["pointerup", "pointercancel"]) addEventListener(end, () => { held = false; }, true);
addEventListener("blur", () => { held = false; });

/** Waits with a question while the person types or drags, since a dialog would take a half-typed number or a click. */
export function AiQuestionGate({ question }: { question: AiQuestion }) {
  const occupied = () => held || !!document.activeElement?.matches(TYPING);
  const [wait, setWait] = useState(occupied);
  useEffect(() => {
    if (!wait) return;
    // Moving to the next field is still typing, and a click that leaves a field has to land first.
    let calm = 0;
    const timer = setInterval(() => {
      calm = occupied() ? 0 : calm + 1;
      if (calm > 2) setWait(false);
    }, 150);
    return () => clearInterval(timer);
  }, [wait]);
  if (!wait) return <AiAsk question={question} />;
  return (
    <div className="asking" role="status">
      <span>{question.client} has a question.</span>
      <button onClick={() => setWait(false)}>Show it</button>
    </div>
  );
}

/** An AI app wants to do something that the person has to allow. */
function AiAsk({ question }: { question: AiQuestion }) {
  // It comes by surprise, so a click or key meant for something else must not answer it.
  const [ready, setReady] = useState(false);
  useEffect(() => {
    const timer = setTimeout(() => setReady(true), 700);
    return () => clearTimeout(timer);
  }, []);
  const answer = (yes: boolean) => send({ type: "ai", action: { do: "answer", id: question.id, yes } });
  return (
    <Dialog title={question.title} onClose={() => ready && answer(false)}>
      <p>{question.client} wants to do this.</p>
      {question.lines.length > 0 && <ul className="asked">{question.lines.map((l, i) => <li key={i}>{l}</li>)}</ul>}
      {question.warning && <p className="warning">{question.warning}</p>}
      <div className="answers">
        <span className="space" />
        <button disabled={!ready} onClick={() => answer(false)}>Do not allow</button>
        <button className="primary" disabled={!ready} onClick={() => answer(true)}>{question.yes}</button>
      </div>
    </Dialog>
  );
}

/** Text to take along, with a button that copies it. */
function Copy({ label, text }: { label: string; text: string }) {
  const ref = useRef<HTMLTextAreaElement>(null);
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    if (!(await toClipboard(text))) return;
    ref.current?.select();
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  };
  return (
    <div className="copy">
      <textarea ref={ref} readOnly rows={text.split("\n").reduce((n, l) => n + Math.max(1, Math.ceil(l.length / 58)), 0)} aria-label={label} value={text} spellCheck={false} />
      <button onClick={() => void copy()}>{copied ? "Copied" : "Copy"}</button>
    </div>
  );
}

const quoted = (s: string) => PC ? `"${s}"` : `'${s.replaceAll("'", "'\\''")}'`;

/** The switch, how to connect an AI app, and what such apps did. */
export function AiDialog({ ai, onClose }: { ai: AiState; onClose: () => void }) {
  const [setup, setSetup] = useState<{ program: string; moves: boolean } | null>(null);
  const [app, setApp] = useState<"code" | "desktop" | "other">("code");
  useEffect(() => void aiSetup().then(setSetup), []);
  const program = setup?.program ?? "";
  const did = ai.requests.filter((r) => r.changes > 0);
  return (
    <Dialog title="AI" wide onClose={onClose}>
      <p>An AI app such as Claude can work on the design that is open here. You see every change, and you can take it back.</p>
      <label className="switch">
        <input type="checkbox" checked={ai.on} onChange={(e) => send({ type: "ai", action: { do: "switch", on: e.target.checked } })} />
        <span>
          Let AI apps on {HERE} use EKCAD
          <small>What the AI app sees of your design, pictures included, goes to the company that makes it. EKCAD itself has no AI inside and sends nothing.</small>
        </span>
      </label>
      {ai.trouble && <p className="warning" role="alert">{ai.trouble}</p>}
      {ai.on && (
        <>
          <h3>Connect an AI app</h3>
          <p>This has to be done once for each app.</p>
          {setup?.moves && <p className="warning">EKCAD does not run from its own place now. Move it to Applications and open it there first, or the connection will not last.</p>}
          <div className="tabs" role="group" aria-label="AI app">
            <button aria-pressed={app === "code"} onClick={() => setApp("code")}>Claude Code</button>
            <button aria-pressed={app === "desktop"} onClick={() => setApp("desktop")}>Claude Desktop</button>
            <button aria-pressed={app === "other"} onClick={() => setApp("other")}>Another app</button>
          </div>
          {app === "code" && (
            <>
              <p>Run this in Terminal, then start Claude Code again:</p>
              <Copy label="Command for Claude Code" text={`claude mcp add --scope user ekcad -- ${quoted(program)} --mcp`} />
            </>
          )}
          {app === "desktop" && (
            <>
              <p>In Claude, open Settings, then Developer, then Edit Config. Put this in the file that it shows. If the file has a part called mcpServers already, add only the ekcad part to it. Then quit Claude and open it again.</p>
              <Copy label="Settings for Claude Desktop" text={JSON.stringify({ mcpServers: { ekcad: { command: program, args: ["--mcp"] } } }, null, 2)} />
            </>
          )}
          {app === "other" && (
            <>
              <p>Any app that can use local MCP servers over stdio works. This is the command to start:</p>
              <Copy label="Command for another app" text={`${quoted(program)} --mcp`} />
            </>
          )}
          <p>Then just ask it, for example: “Look at my design in EKCAD and make a box with a lid that fits it.”</p>
          <p className="quiet">{ai.apps.length > 0 ? `Used EKCAD since it was opened: ${ai.apps.join(", ")}.` : "No AI app has used EKCAD since it was opened."}</p>
          <p className="quiet">EKCAD asks you before an AI app saves, exports, or deletes something it did not make for the same request.</p>
        </>
      )}
      {did.length > 0 && (
        <>
          <h3>What AI apps did</h3>
          <ul className="requests">
            {did.map((r) => (
              <li key={r.id}>
                <span>{r.what}<small>{r.client}, {changes(r.changes)}</small></span>
                <UndoRequest request={r} name="Undo" busy={!!ai.working} />
              </li>
            ))}
          </ul>
        </>
      )}
      <div className="answers">
        <span className="space" />
        <button className="primary" onClick={onClose}>Done</button>
      </div>
    </Dialog>
  );
}
