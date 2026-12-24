// The link to the Rust engine. Only small commands and states cross it.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";

export type BodyId = [step: number, body: number];
export type Combine = "group" | "subtract" | "intersect";
export type Cut = { axis: number; offset: number; pegs: boolean; pegSize: number; clearance: number };
export type Mode = "select" | "face" | "plane" | "sketch";
export type Join = "new" | "add" | "cut" | "intersect";
export type Tool =
  | "select" | "line" | "rectangle" | "rectangleAround" | "circle" | "arc" | "polygon" | "slot" | "spline" | "text" | "point"
  | "dimension" | "trim" | "extend" | "round" | "offset"
  | "freehand" | "control" | "addPoint" | "mirror" | "ring" | "rows" | "paste";
export type ToolSettings = { radius: string; distance: string; sides: number; text: string; font: string; size: number;
  smooth: number; count: number; angle: string; count2: number; gap: string; gap2: string };
/** What can be done while a sketch is open. */
export type Draw =
  | { do: "tool"; tool: Tool }
  | { do: "settings"; settings: ToolSettings }
  | { do: "value"; text: string }
  | { do: "constrain"; key: string }
  | { do: "pick"; id: number }
  | { do: "editSize"; id: number | null }
  | { do: "setSize"; id: number; formula: string }
  | { do: "moveLabel"; id: number; by: [number, number] }
  | { do: "enter" | "escape" | "delete" | "construction" | "look" | "copy" | "cut" | "paste" }
  | { do: "symmetry"; x: boolean; y: boolean; turns: number }
  | { do: "symmetryLine" | "symmetryCenter" | "symmetrize" }
  | { do: "import"; path: string };
/** What can be done while a feature is open. Finish and cancel also end a sketch. */
export type Make =
  | { do: "begin"; kind: string; color: number }
  | { do: "set"; field: string; value: string }
  | { do: "toggle"; field: string; on: boolean }
  | { do: "join"; join: Join }
  | { do: "target"; id: BodyId }
  | { do: "choose"; field: string; value: string }
  | { do: "finish" | "cancel" };
export type What = { shape: string } | { pair: PairKind } | { part: string };
export type PairKind = "bevel" | "worm";
type Bore = { shape: BoreShape; size: number };
/** Two gears whose shafts are not parallel. */
export type Pair = {
  kind: PairKind;
  module: number;
  teeth: [number, number];
  pressure: number;
  backlash: number;
  angle: number;
  face: number;
  back: number;
  diameter: number;
  length: number;
  thickness: number;
  left: boolean;
  bores: [Bore | null, Bore | null];
  fit: number;
  turn: number;
  flat: boolean;
};
export type PairState = { step: number; pair: Pair; facts: [string, string][] };

/** Artwork (0 for the plate), one of its shapes, and a part of what is left of that. */
export type Spot = [art: number, shape: number, part: number];
export type Point = [x: number, y: number];
export type SignHeight = { mm: number } | { level: number } | "through";
export type Edge = "square" | { chamfer: number } | { round: number };
export type Look = { height: SignHeight | null; color: number | null; edge: Edge | null };
export type Lettering = { text: string; font: string; size: number; spacing: number; leading: number; align: number; bend: number; along: number | null };
export type BasicShape = { kind: BasicKind; width: number; height: number; corner: number; sides: number };
export type BasicKind = "rectangle" | "ellipse" | "polygon" | "star" | "heart";
export type Source =
  | ({ type: "text" } & Lettering)
  | ({ type: "basic" } & BasicShape)
  | { type: "sketch"; step: number }
  | { type: "import"; picture: { path: string; colors: number; backdrop: boolean } | null };
export type Art = { id: number; name: string; source: Source; at: Point; turn: number; scale: number; look: Look };
export type Plate = {
  kind: "none" | "rectangle" | "rounded" | "circle" | "outline";
  fit: boolean; margin: number; width: number; height: number; corner: number; thickness: number; color: number; edge: Edge;
  border: number; borderHeight: number; borderColor: number; borderEdge: Edge;
};
export type Level = { id: number; name: string; height: number };
export type MountKind = "screw" | "keyhole" | "magnet" | "ring";
export type Mount = { id: number; kind: MountKind; at: Point; size: number; more: number };
export type SignSettings = { layer: number; snap: boolean; line: number; bands: boolean; inlay: { clearance: number; depth: number } | null };
export type Sign = SignSettings & { art: Art[]; plate: Plate; levels: Level[]; mounts: Mount[] };
export type Segment = { spot: Spot; color: number; raise: number; area: number; look: Look };
export type SignState = {
  step: number | null;
  sign: Sign;
  segments: Segment[];
  picked: Spot[];
  hot: Spot | null;
  warnings: string[];
  problem: string | null;
  thin: number;
  bounds: [Point, Point];
  revision: number;
  others: [step: number, name: string][];
};
export type Pose = { art: number; corners: [Point, Point]; at: Point; turn: number; scale: number };
export type Outlines = { revision: number; segments: [Spot, string][]; thin: string[]; poses: Pose[] };
export type SignEdit =
  | { do: "open"; step: number | null }
  | { do: "close" | "addText" | "pickAll" | "pickHeight" }
  | { do: "addShape"; kind: BasicKind }
  | { do: "addSketch"; step: number }
  | { do: "import"; path: string }
  | { do: "trace"; art: number; colors: number; backdrop: boolean }
  | { do: "setArt"; art: number; name?: string; at?: Point; turn?: number; scale?: number }
  | { do: "setText"; art: number; text: Lettering }
  | { do: "setShape"; art: number; shape: BasicShape }
  | { do: "removeArt" | "copyArt" | "pickArt"; art: number }
  | { do: "moveArt"; art: number; to: number }
  | { do: "pick"; spots: Spot[]; extend: boolean }
  | { do: "pickColor"; color: number }
  | { do: "height"; height: SignHeight | null }
  | { do: "color"; color: number | null }
  | { do: "edge"; edge: Edge | null }
  | { do: "colorHeight"; color: number; height: SignHeight }
  | { do: "plate"; plate: Plate }
  | ({ do: "settings" } & SignSettings)
  | { do: "addLevel"; height: number }
  | { do: "setLevel"; level: Level }
  | { do: "removeLevel" | "removeMount"; id: number }
  | { do: "addMount"; kind: MountKind }
  | { do: "setMount"; mount: Mount };

/** Something with a size of its own. A pin stands for the pivot it goes through. */
export type PartRef = { link: number } | { gear: number } | { pin: number };
export type Rail = { ground: number } | { between: [number, number] };
export type Joint = { id: number; name: string; at: Point; fixed: boolean; trace: boolean; rail: Rail | null; own: Own };
export type Link = { id: number; name: string; joints: number[]; plane: number; color: number; locked: boolean; bore: { shape: BoreShape; size: number } | null; own: Own };
export type GearKind = "wheel" | "ring" | "rack";
export type Gear = { id: number; name: string; link: number; kind: GearKind; teeth: number; plane: number; color: number; angle: number; own: Own };
export type DriveOn = { turn: number } | { slide: number };
export type Drive = { id: number; name: string; on: DriveOn; rpm: number; swing: number; phase: number };
export type Layer = { id: number; name: string; thickness: number; gap: number };
export type BoreShape = "round" | "d" | "hex" | "key";
/** How parts are made. */
type PartStyle = {
  tooth: "spur" | "helical" | "herringbone";
  helix: number;
  pressure: number;
  backlash: number;
  barStyle: "solid" | "narrow" | "open";
  wheel: "solid" | "holes" | "spokes";
  joint: "pin" | "screw" | "snap" | "inPlace";
  play: number;
  edge: "sharp" | "chamfer" | "round";
  edgeSize: number;
  texture: "smooth" | "lines" | "grid";
};
/** What one part does differently. */
export type Own = Partial<PartStyle & { module: number; width: number; pin: number; thickness: number; color: number }>;
export type MechSettings = PartStyle & { module: number; bar: number; pin: number; base: number; clearance: number; fit: number; color: number | null };
export type Piece = "base" | { link: number } | { pin: number } | { cap: number } | { spacer: [number, number] };
export type PieceRow = { pieces: Piece[]; members: PartRef[]; names: string[]; size: Point3; support: boolean };
type Point3 = [number, number, number];
export type Mechanism = { joints: Joint[]; links: Link[]; gears: Gear[]; meshes: [number, number][]; drives: Drive[]; planes: Layer[]; settings: MechSettings; flat: boolean };
export type Touch = { a: PartRef; b: PartRef; times: [number, number][]; names: [string, string] };
export type MechState = {
  step: number | null;
  mechanism: Mechanism;
  picked: PartRef[];
  plane: number | null;
  hot: PartRef | null;
  playing: boolean;
  showPlanes: boolean;
  speed: number;
  time: number;
  end: number;
  repeats: boolean;
  blocked: { at: number; message: string; joints: number[]; links: number[] } | null;
  loose: number[];
  apart: [number, number][];
  rpm: number[];
  pace: number[];
  hits: Touch[];
  area: [Point, Point] | null;
  bars: number[];
  working: boolean;
  problem: string | null;
  revision: number;
  tick: number;
  /** Goes up when the views should show everything again. */
  fits: number;
  rows: PieceRow[];
  notes: { part: PartRef | null; text: string }[];
  screws: { size: number; length: number; count: number }[];
  building: boolean;
  failed: string | null;
  others: [step: number, name: string][];
};
/** Where everything is right now, in the order of the joints and links. */
export type Now = { time: number; joints: Point[]; angles: number[]; touching: PartRef[] };
export type Track = { joint: number; points: Point[] };
export type Ratio = { stages: [number, number][]; ratio: number };
/** A pivot that is there, a place for a new one, or a place on a link. */
export type End = { joint: number } | { at: Point } | { on: [number, Point] };
export type Template =
  | { kind: "fourBar" | "sliderCrank" | "scissor" | "parallel" | "jansen" | "klann" | "gearedLeg" | "rackPinion" }
  | { kind: "planetary"; sun: number; planet: number; count: number };
export type MechEdit =
  | { do: "open"; step: number | null }
  | { do: "close" | "grab" | "release" | "addPlane" | "arrange" }
  | { do: "insert"; template: Template }
  | { do: "own"; parts: PartRef[]; field: keyof Own | null; value: unknown }
  | { do: "bore"; link: number; bore: Link["bore"] }
  | { do: "flat"; on: boolean }
  | { do: "addTrain"; stages: [number, number][] }
  | { do: "addBar"; ends: End[] }
  | { do: "addGear"; at: End; teeth: number; kind: GearKind; snap: number }
  | { do: "addRack"; gear: number; teeth: number }
  | { do: "addJoint"; at: End; fixed: boolean }
  | { do: "place"; joints: [number, Point][]; snap: number }
  | { do: "pull"; hold: { joint: number } | { link: [number, Point] }; to: Point }
  | { do: "setJoint"; joint: Joint }
  | { do: "setLink"; link: Link }
  | { do: "setGear"; gear: Gear }
  | { do: "setLength"; link: number; length: number }
  | { do: "mesh"; a: number; b: number; on: boolean }
  | { do: "fasten"; a: number; b: number }
  | { do: "weld"; from: number; to: number }
  | { do: "remove"; parts: PartRef[] }
  | { do: "addDrive"; on: DriveOn }
  | { do: "setDrive"; drive: Drive }
  | { do: "removeDrive"; drive: number }
  | { do: "setPlane"; plane: Layer }
  | { do: "movePlane"; plane: number; to: number }
  | { do: "removePlane"; plane: number }
  | { do: "assign"; parts: PartRef[]; plane: number }
  | { do: "settings"; settings: MechSettings }
  | { do: "scale"; by: number }
  | { do: "pick"; parts: PartRef[]; plane: number | null; extend: boolean }
  | { do: "showPlanes" | "play"; on: boolean }
  | { do: "speed"; speed: number }
  | { do: "seek"; time: number };

export type Command =
  | { type: "mechanism"; action: MechEdit; gesture: number }
  | { type: "sign"; action: SignEdit; gesture: number }
  | { type: "area"; window: number[]; origin: number[]; size: number[]; scale: number }
  | {
      type: "pointer";
      phase: "hover" | "down" | "move" | "up" | "leave";
      x: number;
      y: number;
      button: number;
      shift: boolean;
      alt: boolean;
      pressure: number;
    }
  | { type: "zoom"; by: number }
  | { type: "open" | "save"; path: string }
  | { type: "export"; path: string; open: boolean; selected: boolean }
  | { type: "mode"; mode: Mode }
  | { type: "grid"; step: number }
  | { type: "ghost"; at: [number, number] | null }
  | { type: "add"; what: What; at: [number, number] | null; color: number }
  | { type: "select"; ids: BodyId[]; extend: boolean }
  | { type: "combine"; kind: Combine }
  | { type: "savePart"; name: string }
  | { type: "setShape"; id: BodyId; field: string; value: number }
  | { type: "setPair"; step: number; pair: Pair; gesture: number }
  | { type: "setText"; id: BodyId; text: string; font: string }
  | { type: "setPosition" | "setRotation"; axis: number; value: number }
  | { type: "setScale"; value: number }
  | { type: "setSize"; axis: number; value: number; even: boolean }
  | { type: "usePlane"; step: number }
  | { type: "setColor"; color: number }
  | { type: "setFlag"; ids: BodyId[]; flag: "hole" | "hidden" | "locked"; on: boolean }
  | { type: "rename"; id: BodyId; name: string }
  | { type: "setCombine"; step: number; kind: Combine }
  | { type: "previewCut"; cut: Cut | null }
  | { type: "split"; cut: Cut }
  | { type: "setCut"; step: number; cut: Cut }
  | { type: "removeStep"; step: number }
  | { type: "moveStep"; step: number; to: number }
  | { type: "suppress"; step: number; on: boolean }
  | { type: "rollback"; at: number | null }
  | { type: "startSketch"; on: "bed" | "front" | "side" | "work" | `plane:${number}` }
  | { type: "editStep"; step: number }
  | { type: "draw"; action: Draw }
  | { type: "make"; action: Make }
  | { type: "setSketch"; step: number; name: string | null; hidden: boolean | null }
  | { type: "setParameter"; old: string | null; name: string; formula: string }
  | { type: "removeParameter"; name: string }
  | { type: "sculpt" | "remesh"; triangles: number }
  | { type: "brush"; tool: string; radius: number; strength: number; color: number }
  | { type: "sculptSymmetry"; mirror: [boolean, boolean, boolean]; turns: number; axis: number; center: string }
  | {
      type:
        | "copy" | "cut" | "paste"
        | "undo" | "redo" | "resetView" | "fit" | "new" | "resetPlane" | "selectAll" | "delete" | "duplicate"
        | "ungroup" | "drop" | "leaveSculpt" | "speedTest" | "dismissWarning";
    };

export type Row = {
  id: BodyId;
  name: string;
  hole: boolean;
  hidden: boolean;
  locked: boolean;
  color: number | null;
  solid: boolean;
  children: Row[];
};
export type StepRow = {
  id: number;
  kind: string;
  name: string;
  suppressed: boolean;
  active: boolean;
  problem: string | null;
  note: string | null;
  bodies: BodyId[];
};
export type Details = {
  position: number[];
  size: number[];
  rotation: number[];
  scale: number;
  /** Size along its own directions, for bodies that can be stretched. */
  own: [number, number, number] | null;
  shape: { kind: string; text: string; font: string } | null;
  fields: [field: string, label: string, value: number][];
  combine: Combine | null;
  cut: Cut | null;
  triangles: number;
  madeBy: string | null;
  pair: PairState | null;
};
export type Label = { id: number; kind: "size" | "rule" | "hint"; text: string; x: number; y: number; picked: boolean; driven: boolean };
export type SketchState = {
  step: number;
  name: string;
  tool: Tool;
  settings: ToolSettings;
  left: number;
  areas: number;
  picked: number;
  options: string[];
  chosen: boolean;
  canPaste: boolean;
  symmetry: { x: boolean; y: boolean; others: number; turns: number; ownCenter: boolean; canLine: boolean; canCenter: boolean };
  construction: boolean | null;
  editing: [id: number, formula: string] | null;
  labels: Label[];
  hint: string;
  value: string | null;
};
export type FeatureState = {
  step: number;
  kind: string;
  new: boolean;
  fields: [key: string, label: string, unit: string, formula: string, value: string | null][];
  toggles: [key: string, label: string, on: boolean][];
  choices: [key: string, label: string, value: string, options: [value: string, name: string][]][];
  join: Join | null;
  target: BodyId | null;
  targets: [id: BodyId, name: string][];
  picked: string;
  hint: string;
  problem: string | null;
  note: string | null;
  ready: boolean;
};
export type State = {
  sculpting: boolean;
  triangles: number;
  busy: string | null;
  warning: string | null;
  notice: string | null;
  canUndo: boolean;
  canRedo: boolean;
  path: string | null;
  unsaved: boolean;
  mode: Mode;
  grid: number;
  customPlane: boolean;
  plane: number | null;
  planes: { id: number; name: string; hidden: boolean }[];
  canPaste: boolean;
  bodies: Row[];
  steps: StepRow[];
  rollback: number | null;
  selection: BodyId[];
  details: Details | null;
  library: string[];
  sketch: SketchState | null;
  feature: FeatureState | null;
  sign: SignState | null;
  mechanism: MechState | null;
  sketches: { id: number; name: string; hidden: boolean }[];
  parameters: [name: string, formula: string, value: string][];
};
export type Catalog = { shapes: [kind: string, name: string][]; fonts: string[]; colors: [name: string, css: string][] };

export const draw = (action: Draw) => send({ type: "draw", action });
export const make = (action: Make) => send({ type: "make", action });

/** Changes to a sign. Those with the same gesture are undone together. */
export const sign = (action: SignEdit, gesture = 0) => send({ type: "sign", action, gesture });
export const outlines = () => invoke<Outlines>("outlines");
/** The same for the mechanism that is open. */
export const mech = (action: MechEdit, gesture = 0) => send({ type: "mechanism", action, gesture });
export const pose = () => invoke<Now>("pose");
export const tracks = () => invoke<Track[]>("tracks");
export const ratios = (target: number, least: number, most: number, stages: number) => invoke<Ratio[]>("ratios", { target, least, most, stages });
let gestures = 0;
export const newGesture = () => ++gestures;
let last = { key: "", at: 0, id: 0 };
/** The same number while the same thing keeps changing, such as a slider or typed text. */
export function gestureFor(key: string) {
  const now = Date.now();
  last = { key, at: now, id: last.key === key && now - last.at < 1200 ? last.id : newGesture() };
  return last.id;
}

export const same = (a: BodyId, b: BodyId) => a[0] === b[0] && a[1] === b[1];

let waiting: Command[] = [];
let sending = false;
let onFailure: (message: string) => void = () => {};

/** Queues a command. One batch travels at a time, so order is always kept. */
export function send(command: Command) {
  waiting.push(command);
  if (!sending) void flush();
}

async function flush() {
  sending = true;
  while (waiting.length > 0) {
    const commands = waiting;
    waiting = [];
    try {
      await invoke("send", { commands });
    } catch (error) {
      if (error === "starting") {
        waiting = [...commands, ...waiting];
        await new Promise((r) => setTimeout(r, 50));
      } else {
        onFailure(String(error));
      }
    }
  }
  sending = false;
}

export function useEngine(): [State | null, string | null] {
  const [state, setState] = useState<State | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  useEffect(() => {
    onFailure = setFailure;
    const stop = listen<State>("state", (e) => setState(e.payload));
    // The first state may have been sent before this page was listening.
    void stop.then(() => invoke<State>("state")).then((s) => setState((now) => now ?? s));
    return () => void stop.then((f) => f());
  }, []);
  return [state, failure];
}

export function useCatalog(): Catalog | null {
  const [catalog, setCatalog] = useState<Catalog | null>(null);
  useEffect(() => void invoke<Catalog>("catalog").then(setCatalog), []);
  return catalog;
}

export const showParts = () => void invoke("show_parts");
