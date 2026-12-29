import { useEffect, useState } from "react";
import { type Catalog, gestureFor, type ObjectEdit, type ObjectState, send, type Setting, type Value } from "./engine";
import { Check, Swatches, TextField } from "./fields";
import { askPicture } from "./files";
import { Formula } from "./Sketch";

/** All settings of an object, as its maker describes them. Those without a group belong to a mode of their own. */
export function ObjectPanel({ object, catalog, without = [], note, onEdit }: { object: ObjectState; catalog: Catalog; without?: string[]; note?: string | null; onEdit?: (action: ObjectEdit, gesture: number) => void }) {
  const { step, settings } = object;
  const edit = (action: ObjectEdit, gesture = 0) => onEdit ? onEdit(action, gesture) : send({ type: "object", step, action, gesture });
  const groups = [...new Set(settings.map((s) => s.group))].filter((g) => g !== "" && !without.includes(g));
  return (
    <section className="object">
      <h2>{object.name}</h2>
      <Presets object={object} edit={edit} />
      {groups.map((group) => (
        <div key={group} role="group" aria-label={group}>
          <h3>{group}</h3>
          {settings.filter((s) => s.group === group).map((s) => (
            <Field
              key={s.key}
              setting={s}
              catalog={catalog}
              onChange={(value, typing) => edit({ do: "set", key: s.key, value }, typing ? gestureFor(`object ${step} ${s.key}`) : 0)}
              onPicture={(path) => edit({ do: "picture", key: s.key, path })}
            />
          ))}
        </div>
      ))}
      {note && <><h3>Notes</h3><p className="hint">{note}</p></>}
    </section>
  );
}

/** The settings of one group, with a slider for each number. */
export function Dials({ object: { step, settings }, group, except, catalog, edit }: { object: ObjectState; group: string; except: string[]; catalog: Catalog; edit: (action: ObjectEdit, gesture: number) => void }) {
  return (
    <div className="object dials" role="group" aria-label={`Settings of ${group.toLowerCase()}`}>
      {settings.filter((s) => s.group === group && !except.includes(s.key)).map((s) => {
        const set = (value: Value, typing?: boolean) => edit({ do: "set", key: s.key, value }, typing ? gestureFor(`object ${step} ${s.key}`) : 0);
        return s.kind.type === "number" ? <Dial key={s.key} setting={s} onChange={set} /> : <Field key={s.key} setting={s} catalog={catalog} onChange={set} onPicture={() => {}} />;
      })}
    </div>
  );
}

/** A number to drag, or to type. */
function Dial({ setting: s, onChange }: { setting: Setting; onChange: (v: Value, typing?: boolean) => void }) {
  const [held, setHeld] = useState<string | null>(null);
  // Not every way to move a slider ends with a pointer or a key.
  useEffect(() => {
    if (held !== null && held === String(s.value)) setHeld(null);
  }, [held, s.value]);
  if (s.kind.type !== "number") return null;
  const { least, most, unit, whole } = s.kind;
  // It follows the hand, not what comes back a moment later.
  const now = Number(held ?? s.result ?? s.value);
  const release = () => setHeld(null);
  return (
    <div className="dial">
      <Formula label={s.name} unit={unit} value={held ?? String(s.value ?? "")} result={held === null ? s.result : null} problem={s.problem} onChange={(v) => onChange(v, true)} />
      <input
        type="range"
        aria-label={s.name}
        title="Drag to change it. Double-click to set it back."
        min={least}
        max={most}
        step={whole || unit !== "mm" ? 1 : 0.1}
        value={Number.isFinite(now) ? now : least}
        onChange={(e) => (setHeld(e.target.value), onChange(e.target.value, true))}
        onPointerUp={release}
        onPointerCancel={release}
        onBlur={release}
        onKeyUp={release}
        onDoubleClick={() => s.start !== null && (release(), onChange(s.start))}
      />
    </div>
  );
}

function Field({ setting: s, catalog, onChange, onPicture }: { setting: Setting; catalog: Catalog; onChange: (v: Value, typing?: boolean) => void; onPicture: (path: string) => void }) {
  const { kind, value } = s;
  switch (kind.type) {
    case "number":
      return <Formula label={s.name} unit={kind.unit} value={String(value ?? "")} result={s.result} problem={s.problem} onChange={(v) => onChange(v, true)} />;
    case "choice":
      return (
        <label className="choice">
          {s.name}
          <select value={String(value)} onChange={(e) => onChange(e.target.value)}>
            {kind.options.map(([key, name]) => <option key={key} value={key}>{name}</option>)}
          </select>
        </label>
      );
    case "font":
      return (
        <label className="choice">
          {s.name}
          <select value={String(value)} onChange={(e) => onChange(e.target.value)}>
            {[...new Set([String(value), ...catalog.fonts])].map((f) => <option key={f}>{f}</option>)}
          </select>
        </label>
      );
    case "switch":
      return <Check label={s.name} on={value === true} onChange={onChange} />;
    case "text":
      return (
        <div className="text">
          <span className="label">{s.name}</span>
          <TextField label={s.name} value={String(value ?? "")} multiline={kind.lines} onChange={onChange} />
        </div>
      );
    case "color":
      return (
        <div className="text">
          <span className="label">{s.name}</span>
          <Swatches label={s.name} colors={catalog.colors} value={typeof value === "number" ? value : null} onChange={onChange} />
        </div>
      );
    case "picture":
      return (
        <div className="text">
          <span className="label">{s.name}</span>
          <button title="A PNG or JPG" onClick={async () => { const path = await askPicture(); if (path) onPicture(path); }}>
            {value && typeof value === "object" ? value.name : "Choose a picture"}
          </button>
        </div>
      );
    case "data":
      return null;
  }
}

/** Ready-made settings, and the user's own. */
function Presets({ object: { name, presets, own }, edit }: { object: ObjectState; edit: (action: ObjectEdit) => void }) {
  const [saving, setSaving] = useState(false);
  const [used, setUsed] = useState("");
  const mine = used.startsWith("own ") && own.includes(used.slice(4)) ? used.slice(4) : null;
  return (
    <div className="presets">
      <select
        aria-label={`Presets for ${name.toLowerCase()}`}
        value={mine ? used : ""}
        onChange={(e) => {
          const [kind, ...rest] = e.target.value.split(" ");
          setUsed(e.target.value);
          edit({ do: "preset", name: rest.join(" "), own: kind === "own" });
        }}
      >
        <option value="" disabled>Use a preset</option>
        {presets.length > 0 && <optgroup label="Ready-made">{presets.map((p) => <option key={p} value={`made ${p}`}>{p}</option>)}</optgroup>}
        {own.length > 0 && <optgroup label="Your own">{own.map((p) => <option key={p} value={`own ${p}`}>{p}</option>)}</optgroup>}
      </select>
      {mine ? (
        <button title={`Remove the preset ${mine}`} onClick={() => (edit({ do: "removePreset", name: mine }), setUsed(""))}>Remove</button>
      ) : (
        <button aria-expanded={saving} title="Keep these settings as a preset" onClick={() => setSaving(!saving)}>Save</button>
      )}
      {saving && !mine && (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            const typed = String(new FormData(e.currentTarget).get("name")).trim();
            if (typed) edit({ do: "savePreset", name: typed });
            setSaving(false);
          }}
        >
          <input type="text" name="name" aria-label="Name of the preset" placeholder="Name of the preset" maxLength={80} autoFocus onKeyDown={(e) => e.key === "Escape" && setSaving(false)} />
          <button className="primary">Save</button>
        </form>
      )}
    </div>
  );
}
