import { type BoreShape, gestureFor, type Pair, type PairState, send } from "./engine";
import { Check, NumberField, Slider } from "./fields";
import { SHAPES } from "./Making";

/** Settings of two gears whose shafts are not parallel. */
export function PairPanel({ step, pair, facts }: PairState) {
  const set = (change: Partial<Pair>, gesture = 0) => send({ type: "setPair", step, pair: { ...pair, ...change }, gesture });
  const number = (key: "module" | "pressure" | "backlash" | "angle" | "face" | "back" | "diameter" | "length" | "thickness" | "fit", label: string, unit = "mm") => (
    <NumberField label={label} unit={unit} value={pair[key]} onChange={(v) => set({ [key]: v })} />
  );
  const teeth = (i: 0 | 1, label: string) => (
    <NumberField
      label={label}
      unit=""
      value={pair.teeth[i]}
      onChange={(v) => {
        const count = Math.min(1000, Math.max(0, Math.round(v)));
        set({ teeth: i === 0 ? [count, pair.teeth[1]] : [pair.teeth[0], count] });
      }}
    />
  );
  const bevel = pair.kind === "bevel";
  const names = bevel ? ["gear 1", "gear 2"] : ["the wheel", "the worm"];
  return (
    <section>
      <h2>{bevel ? "Bevel gears" : "Worm and wheel"}</h2>
      <div className="numbers">
        {teeth(0, bevel ? "Teeth of gear 1" : "Teeth of the wheel")}
        {teeth(1, bevel ? "Teeth of gear 2" : "Threads of the worm")}
        {number("module", "Tooth size (module)")}
        {bevel ? (
          <>
            {number("angle", "Angle between shafts", "°")}
            {number("face", "Tooth length")}
            {number("back", "Back thickness")}
          </>
        ) : (
          <>
            {number("diameter", "Worm diameter")}
            {number("length", "Worm length")}
            {number("thickness", "Wheel thickness")}
          </>
        )}
        {number("backlash", "Backlash")}
        {number("pressure", "Pressure angle", "°")}
      </div>
      {!bevel && <Check label="Left-handed thread" on={pair.left} onChange={(left) => set({ left })} />}
      {[0, 1].map((i) => {
        const bore = pair.bores[i];
        const put = (b: typeof bore) => set({ bores: i === 0 ? [b, pair.bores[1]] : [pair.bores[0], b] });
        return (
          <div key={i}>
            <label className="choice">
              Shaft of {names[i]}
              <select value={bore?.shape ?? ""} onChange={(e) => put(e.target.value ? { shape: e.target.value as BoreShape, size: bore?.size ?? 5 } : null)}>
                <option value="">No hole</option>
                {SHAPES.map(([v, name]) => <option key={v} value={v}>{name}</option>)}
              </select>
            </label>
            {bore && <div className="make"><NumberField label={bore.shape === "hex" ? "Between flats" : "Shaft diameter"} value={bore.size} onChange={(size) => put({ ...bore, size })} /></div>}
          </div>
        );
      })}
      <div className="make">{number("fit", "Room around shafts")}</div>
      {!pair.flat && (
        <Slider label={`Turn ${names[1]}`} unit="°" min={0} max={bevel ? 360 : 3600} step={1} value={pair.turn} onChange={(turn) => set({ turn }, gestureFor(`turn ${step}`))} />
      )}
      <Check label="Lay out flat for printing" on={pair.flat} onChange={(flat) => set({ flat })} />
      <dl className="facts">
        {facts.map(([what, value]) => (
          <div key={what} style={{ display: "contents" }}>
            <dt>{what}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
    </section>
  );
}
