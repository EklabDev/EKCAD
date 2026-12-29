// The link to the Rust engine. Only small commands and states cross it.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";

export type BodyId = [step: number, body: number];
export type Combine = "group" | "subtract" | "intersect";
export type Cut = { axis: number; offset: number; pegs: boolean; pegSize: number; clearance: number };
export type Mode = "select" | "face" | "plane" | "sketch" | "measure";
export type Join = "new" | "add" | "cut" | "intersect";
export type Tool =
  | "select" | "line" | "rectangle" | "rectangleAround" | "circle" | "arc" | "polygon" | "slot" | "spline" | "text" | "point"
  | "dimension" | "trim" | "extend" | "round" | "offset"
  | "freehand" | "control" | "addPoint" | "mirror" | "ring" | "rows" | "paste" | "project";
export type ToolSettings = { radius: string; distance: string; sides: number; text: string; font: string; size: number;
  smooth: number; count: number; angle: string; count2: number; gap: string; gap2: string; helper: boolean };
/** What counts as a flat face on a mesh, in millimeters. Without a reach it goes as far as it is flat. */
export type Rough = { uneven: number; reach: number | null };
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
  | { do: "enter" | "escape" | "delete" | "construction" | "look" | "copy" | "cut" | "paste" | "unlink" }
  | { do: "symmetry"; x: boolean; y: boolean; turns: number }
  | { do: "symmetryLine" | "symmetryCenter" | "symmetrize" }
  | { do: "import" | "picture"; path: string }
  | { do: "setPicture"; width?: number; opacity?: number; by?: [number, number] }
  | { do: "calibrate"; length: number }
  | { do: "removePicture" };
/** What can be done while a feature is open. Finish and cancel also end a sketch. */
export type Make =
  | { do: "begin"; kind: string; color: number }
  | { do: "set"; field: string; value: string }
  | { do: "toggle"; field: string; on: boolean }
  | { do: "join"; join: Join }
  | { do: "target"; id: BodyId }
  | { do: "choose"; field: string; value: string }
  | { do: "finish" | "cancel" };
export type What = { shape: string } | { pair: PairKind } | { object: string } | { part: string };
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
/** What a setting is set to. Numbers are formulas, choices are keys. */
export type Value = string | boolean | number | { name: string; stamp: number };
export type SettingKind =
  | { type: "number"; least: number; most: number; unit: string; whole: boolean }
  | { type: "choice"; options: [key: string, name: string][] }
  | { type: "switch" }
  | { type: "text"; longest: number; lines: boolean }
  | { type: "color"; pieces: string[] }
  | { type: "picture" }
  /** Something that a mode of its own puts there. */
  | { type: "data" }
  | { type: "font" };
export type Setting = { key: string; name: string; group: string; kind: SettingKind; value: Value | null; start: Value | null; result: string | null; problem: string | null };
/** Something made from settings. Only those that matter now are here. */
export type ObjectState = { step: number; maker: string; name: string; settings: Setting[]; presets: string[]; own: string[] };
export type ObjectEdit =
  | { do: "set"; key: string; value: Value }
  | { do: "picture"; key: string; path: string }
  | { do: "preset"; name: string; own: boolean }
  | { do: "savePreset" | "removePreset"; name: string };
export type KeyRow = "function" | "number" | "top" | "home" | "bottom" | "space";
export type KeyOutline = "plain" | "isoEnter" | "stepped";
/** A key of a set. Places and sizes are in units, with y to the back. */
export type KeyCap = {
  id: number;
  at: [x: number, y: number];
  size: [width: number, depth: number];
  turn: number;
  row: KeyRow;
  outline: KeyOutline;
  homing: "none" | "bar" | "dot";
  dish: "cylinder" | "sphere" | "flat" | "arched" | null;
  main: string;
  shift: string;
  alt: string;
  front: string;
  artName: string | null;
  artFront: boolean;
  second: boolean;
  color: number | null;
  ink: number | null;
};
export type KeyChange = Partial<Omit<KeyCap, "id" | "artName">> & { art?: null };
export type KeyState = { step: number | null; name: string; keys: KeyCap[]; picked: number[]; style: ObjectState; overlap: number[] };
export type KeyEdit =
  | { do: "open"; step: number | null }
  | { do: "close" }
  | { do: "ready"; plan: { size: string; iso: boolean; language: string; stepped: boolean } }
  | { do: "import"; path: string }
  | { do: "add"; size: [number, number]; outline: KeyOutline }
  | { do: "set"; keys: number[]; change: KeyChange }
  | { do: "art"; keys: number[]; path: string }
  | { do: "move"; keys: number[]; by: [number, number] }
  | { do: "duplicate" | "remove"; keys: number[] }
  | { do: "pick"; keys: number[]; extend: boolean }
  | { do: "style"; action: ObjectEdit };
export type SwitchKind = "mx" | "choc" | "alps";
export type Opening = { id: number; name: string; face: "side" | "bottom" | "top"; at: Spot2; way: Spot2; up: number; size: Spot2; grip: Spot2; controller: boolean };
export type Thing = { opening: number } | { post: number };
type Spot2 = [x: number, y: number];
export type BoardSwitch = { name: string; at: Spot2; turn: number; rawTurn: number; size: Spot2; kind: SwitchKind; hotswap: boolean; on: boolean; stabilizer: number | null; bar: number | null };
export type BoardPart = { name: string; what: "controller" | "usb" | "button" | "switch" | "battery" | "other"; label: string; at: Spot2; size: Spot2; turn: number; back: boolean; high: number };
export type ScadValue = boolean | number | string | number[];
export type ScadSetting = {
  key: string;
  about: string;
  group: string;
  initial: ScadValue;
  value: ScadValue;
  min: number | null;
  max: number | null;
  step: number | null;
  most: number | null;
  options: [name: string, value: ScadValue][];
};
export type ScadMessage = { tone: "error" | "trace" | "warning" | "echo" | "old"; text: string; file: string | null; line: number | null };
/** The SCAD file that is open. */
export type ScadState = {
  step: number | null;
  name: string;
  folder: string | null;
  lost: string | null;
  /** There is a folder like that here, but with something else in it. */
  other: boolean;
  main: string;
  mains: string[];
  /** The folder is chosen, but not the file. */
  choosing: boolean;
  files: { name: string; stamp: string; library: boolean; text: boolean }[];
  settings: ScadSetting[];
  /** The settings are those of the text as it is now. */
  read: boolean;
  messages: ScadMessage[];
  running: boolean;
  stopped: boolean;
  stale: boolean;
  failed: string | null;
  seconds: number;
  ask: boolean;
  /** Only this file of the folder is asked for. */
  alone: boolean;
  brings: boolean;
  openscad: string | null;
  version: string | null;
  /** The last texts that were sent, and whether they are saved. */
  saved: [ticket: number, ok: boolean];
};
export type ScadEdit =
  | { do: "open"; step: number | null }
  | { do: "choose"; path: string; new: boolean }
  | { do: "main"; file: string }
  | { do: "set"; key: string; value: ScadValue }
  | { do: "reset"; key: string | null }
  | { do: "save"; files: { file: string; text: string; base: string }[]; ticket: number }
  | { do: "extract"; path: string }
  | { do: "close" | "starter" | "write" | "run" | "allow" | "link" | "find" | "get" };

/** The lithophane or the light card that is open. */
export type LightState = {
  step: number | null;
  card: boolean;
  style: ObjectState;
  glow: boolean;
  /** What of the colors is shown in 3D. Nothing while it is not in color. */
  inks: Inks | null;
  /** Both pictures have changed when this has. */
  revision: number;
  problem: string | null;
  size: Point;
  /** What is left out at the left, right, top and bottom, in percent. */
  crop: Crop;
  spools: [setting: string, spool: number, half: number][];
  reading: { spool: number; tint: [number, number, number]; half: number; steps: number } | null;
};
export type Crop = [left: number, right: number, top: number, bottom: number];
export type Inks = "print" | "all" | "cyan" | "magenta" | "yellow" | "black";
export type LightEdit =
  | { do: "open"; step: number | null }
  | { do: "close" }
  | { do: "style"; action: ObjectEdit }
  | { do: "crop"; left: number; right: number; top: number; bottom: number }
  | { do: "glow"; on: boolean }
  | { do: "inks"; show: Inks }
  | { do: "card"; spool: number }
  | { do: "measured"; spool: number; half: number | null };
type Shown = [address: string, size: [number, number]] | null;
export type Pictures = { revision: number; source: Shown; lit: Shown };

export type CaseState = {
  step: number;
  name: string;
  board: Spot2[][];
  boardName: string;
  thickness: number;
  /** False while switches were only recognized from their holes. */
  sure: boolean;
  holes: { at: Spot2; size: number; kind: "mount" | "other" }[];
  switches: BoardSwitch[];
  parts: BoardPart[];
  openings: Opening[];
  posts: { id: number; at: Spot2; hole: number }[];
  outline: number | null;
  caps: number | null;
  showCaps: boolean;
  style: ObjectState;
  facts: {
    outer: Spot2[][];
    inner: Spot2[][];
    plate: Spot2[][];
    spots: { at: Spot2; size: number; what: "post" | "support" | "plate" | "frame" | "tab" | "pad" | "foot" }[];
    seams: [what: "case" | "plate" | "top", line: Spot2[]][];
    rows: [name: string, value: string][];
    clashes: { at: Spot2; size: number; text: string }[];
  };
  removed: boolean;
};
export type CaseEdit =
  | { do: "open"; step: number }
  | { do: "close" | "confirm" | "resetOpenings" | "resetPosts" | "drawOutline" | "makeCaps" | "restore" }
  | { do: "placeCaps"; flat: boolean }
  | { do: "import"; path: string; new: boolean }
  | { do: "around"; step: number }
  | { do: "style"; action: ObjectEdit }
  | { do: "switches"; list: number[]; on: boolean | null; kind: SwitchKind | null; hotswap: boolean | null }
  | { do: "thickness"; value: number }
  | { do: "addOpening"; face: Opening["face"]; at: Spot2 }
  | { do: "addPost"; at: Spot2; hole: number }
  | { do: "setOpening"; id: number; change: Partial<Omit<Opening, "id">> }
  | { do: "setPost"; id: number; at: Spot2; hole: number }
  | { do: "move"; thing: Thing; to: Spot2 }
  | { do: "remove"; thing: Thing }
  | { do: "outline"; sketch: number | null }
  | { do: "caps"; step: number | null }
  | { do: "showCaps"; on: boolean };
/** Pictures to make a head like, their marks, and what an AI app suggests. */
export type LikeState = {
  sheets: { side: boolean; name: string; opacity: number; flipped: boolean; marks: [name: string, put: boolean][] }[];
  /** The side whose marks are being put. */
  side: boolean | null;
  hot: number | null;
  /** How far marks and head are apart, in mm: on average, the farthest, and which that is. */
  off: [mean: number, far: number, name: string] | null;
  suggestion: { who: string; note: string; rows: [name: string, from: string, to: string][] } | null;
};
/** The head that is open. */
export type HeadState = {
  /** The part of the face whose settings are shown. */
  part: string;
  step: number;
  name: string;
  style: ObjectState;
  facts: { rows: [name: string, value: string][]; needs: string };
  /** The pieces with a skin to sculpt, and whether that was done. */
  skins: [slot: number, name: string, done: boolean][];
  like: LikeState | null;
  /** What of the shelf it has now. */
  picked: [group: string, name: string][];
  removed: boolean;
};
/** Degrees. */
export type Area = { south: number; west: number; north: number; east: number };
export type Place = { name: string; at: [lat: number, lon: number]; area: Area };
export type Servers = { map: string; search: string; tiles: string; heights: string; otherHeights: string };
export type MapState = {
  step: number | null;
  name: string;
  style: ObjectState | null;
  facts: { rows: [name: string, value: string][]; credits: string[] };
  removed: boolean;
  area: Area | null;
  /** Its sides in metres. */
  size: Point;
  problem: string | null;
  /** The model is about another area. */
  differs: boolean;
  places: Place[];
  nothing: boolean;
  busy: string | null;
  agreed: boolean;
  servers: Servers;
};
export type MapEdit =
  | { do: "open"; step: number | null }
  | { do: "close" | "agree" | "get" | "cancel" | "restore" }
  | { do: "search"; text: string }
  | { do: "area"; area: Area }
  | { do: "file"; path: string }
  | { do: "style"; action: ObjectEdit }
  | { do: "rename"; name: string }
  | { do: "servers"; servers: Servers };
/** Proteins, DNA and RNA are entries. Small molecules are compounds. */
export type Shelf = "entries" | "compounds";
export type Hit = { shelf: Shelf; id: string; title: string; note: string; atoms: number | null };
/** A chain or a ligand. It is shown or left out as a whole. */
export type MoleculeUnit = { key: string; shown: string; kind: "protein" | "nucleic" | "ligand" | "ion" | "sugar" | "small"; atoms: number; on: boolean };
/** The molecule that is open. */
export type MoleculeState = {
  step: number | null;
  name: string;
  style: ObjectState | null;
  facts: { rows: [name: string, value: string][]; credits: string[]; units: MoleculeUnit[] };
  found: Hit[];
  nothing: boolean;
  busy: string | null;
  agreed: boolean;
  /** The names of the servers that are asked. */
  servers: [files: string, search: string, about: string, compounds: string];
  /** Where the open one is from, if that is known. */
  source: Shelf | null;
};
export type MoleculeEdit =
  | { do: "open"; step: number | null }
  | { do: "close" | "agree" | "cancel" | "all" }
  | { do: "search"; shelf: Shelf; text: string }
  | { do: "get"; shelf: Shelf; id: string }
  | { do: "file"; path: string }
  | { do: "unit"; key: string; on: boolean }
  | { do: "only"; key: string }
  | { do: "style"; action: ObjectEdit }
  | { do: "rename"; name: string };
export type Hand = "place" | "remove" | "paint" | "swap" | "pick";
export type BlockState = {
  step: number | null;
  name: string;
  size: number;
  hand: Hand;
  /** The key of the block to place next. */
  form: string;
  color: number;
  stick: boolean;
  mirrors: [number | null, number | null, number | null];
  facts: { count: number; pieces: number; size: [number, number, number] };
  /** The block that a menu is about. */
  aimed: string | null;
};
export type BlockEdit =
  | { do: "open"; step: number | null }
  | { do: "close" }
  | { do: "hand" | "aimed"; hand: Hand }
  | { do: "form"; form: string }
  | { do: "color"; color: number }
  | { do: "spin" | "tip"; by: number }
  | { do: "stick"; on: boolean }
  | { do: "mirror"; axis: number; on: boolean }
  | { do: "moveMirror" | "shift"; axis: number; by: number }
  | { do: "size"; size: number }
  | { do: "rename"; name: string };
/** Key, name, group, and flat pieces with their light. */
export type BlockPicture = [key: string, name: string, group: string, drawn: [points: Point[], light: number][]];
export type HeadEdit =
  | { do: "open"; step: number | null }
  | { do: "close" | "restore" }
  | { do: "style"; action: ObjectEdit }
  | { do: "pick"; group: string; name: string }
  | { do: "focus" | "reset"; part: string }
  | { do: "look"; yaw: number }
  | { do: "sculpt"; slot: number; triangles: number }
  | { do: "picture"; side: boolean; path: string }
  | { do: "noPicture"; side: boolean }
  | { do: "pictureLook"; side: boolean; opacity: number | null; flipped: boolean | null }
  | { do: "match"; side: boolean | null }
  | { do: "unmark"; side: boolean; mark: number | null }
  | { do: "suggested"; accept: boolean }
  | { do: "rename"; name: string };
/** A shape for a head, to pick by its picture. */
export type Ready = { group: string; name: string; values: Record<string, Value> };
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
  | { do: "remove" | "duplicate"; parts: PartRef[] }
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

// ---- Track ----

export type Section = "tube" | "box" | "wooden" | "flat" | "grooved" | "road" | "marble" | "own";
export type Connector = "none" | "peg" | "puzzle" | "clip" | "pin" | "own";
/** Everything that can be set for the whole track, or for one piece. */
export type TrackFields = {
  section: Section;
  gauge: number;
  width: number;
  height: number;
  rail: number;
  lanes: number;
  spacing: number;
  connector: Connector;
  play: number;
  /** Sizes of the connector and the grooves. 0 leaves them to the size of the track. */
  tabLong: number;
  tabWide: number;
  tabNeck: number;
  tabThick: number;
  groove: number;
  radius: number;
  angle: number;
  autoBank: boolean;
  bank: number;
  ties: number;
  tieWidth: number;
  ballast: boolean;
  colors: [bed: number, rails: number, ties: number];
};
export type EndKind = "tab" | "socket" | "none";
/** A piece can also set the lean and the kind of each of its ends. */
export type OwnTrack = Partial<TrackFields & { tilt: (number | null)[]; ends: (EndKind | null)[] }>;
export type Len = { units: number } | { mm: number };
/** One end of one piece. */
export type TrackEnd = [piece: number, end: number];
export type PathPoint = { at: Point3; tilt: number | null };
export type TrackForm = "threeWay" | "siding" | "fan" | "crossover" | "scissors" | "crossCurves" | "triangle" | "delta" | "turningLoop" | "shift";
/** A way through a junction. */
export type Course = { stops: { at: [number, number]; yaw: number }[]; buffer: boolean };
export type TrackKind =
  | { type: "straight"; length: Len; rise: number }
  | { type: "curve"; left: boolean; rise: number }
  | { type: "ride"; go: "straight" | "left" | "right"; length: Len; slope: [number, number] }
  | { type: "form"; form: TrackForm; left: boolean; length: Len; gap: number; count: number; stops: boolean; switch: boolean }
  | { type: "ways"; name: string; ways: Course[]; switch: boolean }
  | { type: "turntable"; length: Len; ways: number[]; facing: number }
  | { type: "helix"; left: boolean; turns: number; rise: number }
  | { type: "junction"; fork: "left" | "right" | "y"; length: Len; switch: boolean }
  | { type: "crossing"; length: Len; angle: number }
  | { type: "bridge"; length: Len; height: number }
  | { type: "station"; length: Len; sides: "left" | "right" | "both"; platform: number }
  | { type: "buffer"; length: Len }
  | { type: "loop"; radius: number; shift: number }
  | { type: "corkscrew"; length: Len; radius: number; left: boolean }
  | { type: "path"; points: PathPoint[]; closed: boolean }
  | { type: "link"; to: TrackEnd }
  | { type: "own"; shape: string };
export type TrackPiece = { id: number; kind: TrackKind; on: { to: TrackEnd; mine: number } | null; at: Point3; yaw: number; own: OwnTrack };
export type TrackPort = { pos: Point3; yaw: number; pitch?: number };
export type Supports = { on: boolean; every: number; size: number; plate: number; color: number };
export type Post = { piece: number; index: number; shift: number; off: boolean };
export type Vehicle = { on: boolean; length: number; width: number; height: number; base: number; color: number };
export type TrackSlot = { piece: [number, number] } | { switch: number } | { blade: [number, number] } | { disc: number } | { support: [number, number] } | { plate: number } | "pins" | "vehicle";
export type TrackDesign = {
  system: string;
  fields: TrackFields;
  unit: number;
  pieces: TrackPiece[];
  supports: Supports;
  moved: Post[];
  vehicle: Vehicle;
  bed: number;
  numbers: boolean;
  flat: boolean;
  profile: number | null;
  tab: number | null;
  shapes: { name: string; ports: TrackPort[] }[];
};
export type TrackState = {
  step: number | null;
  track: TrackDesign;
  pieces: { id: number; name: string; length: number; ports: number; ends: number; attached: boolean; fields: TrackFields }[];
  picked: number[];
  /** Where the next piece goes. */
  end: TrackEnd | null;
  point: number | null;
  post: Post | null;
  open: TrackEnd[];
  length: number;
  gap: number | null;
  facts: { notes: { piece: number | null; text: string }[]; rows: { name: string; count: number; size: Point3; slots: TrackSlot[] }[] };
  problem: string | null;
  working: boolean;
  systems: string[];
  library: string[];
  bodies: [id: BodyId, name: string][];
  others: [step: number, name: string][];
  /** How the track goes up and leans where the next piece starts. */
  slope: number;
  lean: number;
  /** What keeps the planned piece from being built. */
  blocked: string | null;
  /** Junctions of a size that suits the track. */
  usual: TrackKind[];
  drawing: { section: [loops: Loops, color: number][]; tab: Loops; hole: Loops };
  /** The value beside the handle in use. */
  tag: { text: string; x: number; y: number } | null;
};
export type Loops = [number, number][][];
export type TrackEdit =
  | { do: "open"; step: number | null }
  | { do: "close" | "fitVehicle" | "resetPosts" }
  | { do: "testPair" }
  | { do: "add"; kind: TrackKind; own?: OwnTrack }
  | { do: "plan"; kind: TrackKind | null; own?: OwnTrack }
  | { do: "yard"; count: number }
  | { do: "byHand"; piece: number }
  | { do: "link"; piece: number; from: number; to: number }
  | { do: "branch"; piece: number; from: number }
  | { do: "remove"; pieces: number[] }
  | { do: "setKind"; piece: number; kind: TrackKind }
  | { do: "own"; pieces: number[]; field: keyof OwnTrack | null; value: unknown }
  | { do: "fields"; fields: TrackFields }
  | { do: "system"; system: string | null; name: string | null }
  | { do: "saveSystem"; name: string; replace?: boolean }
  | { do: "renameSystem"; name: string; to: string }
  | { do: "dropSystem" | "saveShape" | "loadShape" | "dropShape"; name: string }
  | { do: "unit"; unit: number }
  | { do: "supports"; supports: Supports }
  | { do: "vehicle"; vehicle: Vehicle }
  | { do: "options"; bed: number; numbers: boolean }
  | { do: "flat"; on: boolean }
  | { do: "sketches"; profile: number | null; tab: number | null }
  | { do: "place"; piece: number; at: Point3; yaw: number }
  | { do: "detach" | "turn"; piece: number }
  | { do: "closeGap"; bent: boolean }
  | { do: "setPoint"; piece: number; index: number; at: Point3; tilt: number | null }
  | { do: "addPoint" | "removePoint"; piece: number; index: number }
  | ({ do: "movePost" } & Post)
  | { do: "makeShape"; name: string; body: BodyId }
  | { do: "setShape"; name: string; ports: TrackPort[] }
  | { do: "pick"; pieces: number[]; end?: TrackEnd | null; point?: number | null; extend: boolean };

export type Command =
  | { type: "track"; action: TrackEdit; gesture: number }
  | { type: "keys"; action: KeyEdit; gesture: number }
  | { type: "case"; action: CaseEdit; gesture: number }
  | { type: "head"; action: HeadEdit; gesture: number }
  | { type: "map"; action: MapEdit; gesture: number }
  | { type: "molecule"; action: MoleculeEdit; gesture: number }
  | { type: "blocks"; action: BlockEdit; gesture: number }
  | { type: "light"; action: LightEdit; gesture: number }
  | { type: "scad"; action: ScadEdit; gesture: number }
  | { type: "ai"; action: AiEdit }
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
  | { type: "rough"; rough: Rough }
  | { type: "ruler"; action: RulerEdit }
  | { type: "grid"; step: number }
  | { type: "turn"; yaw: number; pitch: number }
  | { type: "cover"; width: number }
  | { type: "orbit"; by: [number, number] }
  | { type: "perspective"; on: boolean }
  | { type: "menu"; at: [number, number] }
  | { type: "ghost"; at: [number, number] | null }
  | { type: "add"; what: What; at: [number, number] | null; color: number }
  | { type: "select"; ids: BodyId[]; extend: boolean }
  | { type: "combine"; kind: Combine }
  | { type: "savePart"; name: string }
  | { type: "setShape"; id: BodyId; field: string; value: number }
  | { type: "setPair"; step: number; pair: Pair; gesture: number }
  | { type: "object"; step: number; action: ObjectEdit; gesture: number }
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
  | { type: "sculpt" | "remesh" | "reduce"; triangles: number }
  | { type: "brushShape"; falloff: Falloff; detail: boolean }
  | { type: "mask"; edit: MaskEdit }
  | { type: "pauseSculpt"; step: number; on: boolean }
  | { type: "bringBack"; step: number }
  | { type: "byColor"; depth: number }
  | { type: "separate" }
  | { type: "setDepth"; step: number; depth: number }
  | { type: "filaments"; filaments: Filament[] }
  | { type: "align"; axis: number; to: number }
  | { type: "distribute"; axis: number }
  | { type: "section"; section: { axis: number; at: number | null; flip: boolean } | null }
  | { type: "bring"; path: string }
  | { type: "setImport"; step: number; scale: number }
  | { type: "output"; output: Output }
  | { type: "checkPrint"; selected: boolean }
  | { type: "brush"; tool: string; radius: number; strength: number; color: number }
  | { type: "sculptSymmetry"; mirror: [boolean, boolean, boolean]; turns: number; axis: number; center: string }
  | {
      type:
        | "copy" | "cut" | "paste"
        | "undo" | "redo" | "resetView" | "fit" | "new" | "resetPlane" | "selectAll" | "delete" | "duplicate"
        | "ungroup" | "drop" | "leaveSculpt" | "speedTest" | "dismissWarning" | "clearMeasure" | "stop";
    };

export type Falloff = "smooth" | "sharp" | "round" | "linear" | "flat";
export type MaskEdit = "clear" | "invert" | "soften" | "grow" | "shrink" | "otherColors" | "bottom";
/** A spool. Its place in the list is what designs remember. */
export type Filament = { name: string; color: [number, number, number]; loaded: boolean; /** Half of the light is left after this many mm, if it was measured. */ light?: number };
export type Output = { quality: "draft" | "normal" | "fine"; triangles: number | null; bed: [number, number, number]; thin: number };
export type Checked = { id: BodyId; name: string; triangles: number; size: [number, number, number]; closed: boolean; fits: boolean; thin: number };
export type RulerEdit = { do: "switch"; on: boolean } | { do: "type"; key: string; text: string; done: boolean } | { do: "done" } | { do: "cancel" };
export type Amount = { mm: number } | { mm2: number } | { degrees: number };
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
  object: ObjectState | null;
  volume: number | null;
  area: number | null;
  sculpt: { step: number; paused: boolean; behind: boolean; earlier: boolean; lost: number } | null;
  depth: number | null;
  import: [name: string, scale: number] | null;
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
  /** How many picked things follow a body. */
  linked: number;
  options: string[];
  chosen: boolean;
  canPaste: boolean;
  symmetry: { x: boolean; y: boolean; others: number; turns: number; ownCenter: boolean; canLine: boolean; canCenter: boolean };
  construction: boolean | null;
  editing: [id: number, formula: string] | null;
  labels: Label[];
  hint: string;
  value: string | null;
  picture: [width: number, opacity: number] | null;
  pickedLength: number | null;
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
/** The connection for AI apps. */
export type AiEdit = { do: "switch"; on: boolean } | { do: "answer"; id: number; yes: boolean } | { do: "undo"; request: number };
export type AiQuestion = { id: number; client: string; title: string; lines: string[]; yes: string; warning: string | null };
export type AiRequest = {
  id: number;
  client: string;
  what: string;
  changes: number;
  /** Changes by the person since then. */
  others: number;
  /** The call that runs now belongs to it. */
  open: boolean;
  /** Its oldest changes are too far back for undo. */
  cut: boolean;
};
export type AiState = {
  on: boolean;
  trouble: string | null;
  working: { client: string; title: string } | null;
  question: AiQuestion | null;
  /** The newest first. */
  requests: AiRequest[];
  apps: string[];
};
export type State = {
  sculpting: boolean;
  /** Only its outer skin can be sculpted, because the rest has to fit. */
  guarded: boolean;
  triangles: number;
  busy: string | null;
  warning: string | null;
  notice: string | null;
  canUndo: boolean;
  canRedo: boolean;
  path: string | null;
  unsaved: boolean;
  progress: number | null;
  filaments: Filament[];
  paint: number;
  masked: boolean;
  section: { axis: number; at: number; flip: boolean; range: [number, number] } | null;
  ruler: {
    on: boolean;
    box: {
      /** The middle of what was moved, in points of the view, and how far it reaches. */
      at: [number, number];
      reach: number;
      /** The width of the view that panels do not cover. */
      room: number;
      moving: boolean;
      title: string;
      note: string | null;
      fields: { key: string; label: string; unit: "mm" | "deg"; value: number }[];
      main: string;
      problem: string | null;
    } | null;
  };
  measured: { rows: [label: string, amount: Amount][]; spots: number; /** What was clicked, in words. */ items: string[]; note: string | null } | null;
  check: Checked[] | null;
  mode: Mode;
  grid: number;
  perspective: boolean;
  /** The last right-click in the 3D view. */
  menu: { at: [number, number]; count: number } | null;
  customPlane: boolean;
  rough: Rough;
  /** The face under the pointer on a mesh. */
  surface: { area: number; triangles: number; uneven: number } | null;
  hasMeshes: boolean;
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
  ai: AiState;
  feature: FeatureState | null;
  sign: SignState | null;
  mechanism: MechState | null;
  track: TrackState | null;
  keys: KeyState | null;
  case: CaseState | null;
  head: HeadState | null;
  map: MapState | null;
  molecule: MoleculeState | null;
  blocks: BlockState | null;
  light: LightState | null;
  scad: ScadState | null;
  /** OpenSCAD is at work. */
  running: boolean;
  /** Goes up when another design takes the place of this one. */
  family: number;
  sketches: { id: number; kind: "sketch" | "voronoi"; name: string; hidden: boolean }[];
  parameters: [name: string, formula: string, value: string][];
};
export type Catalog = { shapes: [kind: string, name: string][]; fonts: string[]; colors: Color[]; objects: [key: string, name: string, about: string, place: string][]; keyboards: [sizes: [string, string][], languages: [string, string][]]; shelf: Ready[]; blocks: BlockPicture[] };
/** A color that is not in the printer is only offered where it is used already. */
export type Color = [name: string, css: string, loaded?: boolean];

export const draw = (action: Draw) => send({ type: "draw", action });
export const make = (action: Make) => send({ type: "make", action });

/** Changes to a sign. Those with the same gesture are undone together. */
export const sign = (action: SignEdit, gesture = 0) => send({ type: "sign", action, gesture });
export const outlines = () => invoke<Outlines>("outlines");
/** The same for the mechanism that is open. */
export const mech = (action: MechEdit, gesture = 0) => send({ type: "mechanism", action, gesture });
/** The same for the track that is open. */
export const rail = (action: TrackEdit, gesture = 0) => send({ type: "track", action, gesture });
/** The same for the set of keycaps that is open. */
export const keys = (action: KeyEdit, gesture = 0) => send({ type: "keys", action, gesture });
export const casing = (action: CaseEdit, gesture = 0) => send({ type: "case", action, gesture });
/** The same for the head that is open. */
export const head = (action: HeadEdit, gesture = 0) => send({ type: "head", action, gesture });
/** The same for the map that is open. */
export const map = (action: MapEdit, gesture = 0) => send({ type: "map", action, gesture });
/** The same for the molecule that is open. */
export const molecule = (action: MoleculeEdit, gesture = 0) => send({ type: "molecule", action, gesture });
/** The same for the blocks that are open. */
export const blocks = (action: BlockEdit, gesture = 0) => send({ type: "blocks", action, gesture });
/** A picture of a piece of the map. */
export const mapTile = (z: number, x: number, y: number) => invoke<string | null>("map_tile", { z, x, y });
/** Opens one of the pages about the maps or the molecules in the browser. */
export const showPage = (page: "copyright" | "fix" | "tiles" | "search" | "map" | "heights" | "proteins" | "compounds") => invoke("show_page", { page });
/** The same for the lithophane or card that is open. */
export const light = (action: LightEdit, gesture = 0) => send({ type: "light", action, gesture });
/** The same for the SCAD file that is open. */
export const scad = (action: ScadEdit, gesture = 0) => send({ type: "scad", action, gesture });
/** The text of one of its files, and the stamp that tells it from others. */
export const code = (file: string) => invoke<[text: string, stamp: string] | null>("code", { file });
export const pictures = () => invoke<Pictures>("pictures");
export const look = () => invoke<[yaw: number, pitch: number]>("look");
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

/** The program that an AI app starts, and whether it may not stay where it is. */
export const aiSetup = () => invoke<{ program: string; moves: boolean }>("ai_setup");
export const licenses = () => invoke<[name: string, text: string][]>("licenses");
export const showParts = () => void invoke("show_parts");
