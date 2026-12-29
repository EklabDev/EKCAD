//! The engine thread owns the design and the graphics. Commands come in,
//! states go out. Slow work goes to the worker, so the view stays live.

use crate::camera::Camera;
use crate::gpu::{Area, Frame, Gpu, Model, Scene, Style};
use crate::handles::{self, Around, Handle, ORANGE, line, marks, side_point, snap};
use crate::worker::{self, Checked, Control, Done, Importing, Job, Loading, STOPPED, Saving, body_name};
use ekcad_core::pairs::{Pair, PairKind};
use ekcad_core::brush::{Brush, Falloff, Grab, Image, MaskEdit, Symmetry, Tool, dab_all};
use ekcad_core::color::{Filament, PALETTE, painted, rgba};
use ekcad_core::design::{BodyId, Design, Layer, On, Op, Out, Step, StepId};
use ekcad_core::eval::{Evaluated, plane_on, source_of, world_bounds};
use ekcad_core::geom::{Combine, Cut, FaceRef, Geom, Part, Placed, Placement};
use ekcad_core::mesh::{Aabb, GpuVertex, Hit, Rgba, SculptMesh, UndoStep};
use ekcad_core::shape::{Kind, Shape};
use glam::{DAffine3, DQuat, DVec3, EulerRot, UVec2, Vec2, Vec3, Vec4};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

mod casing;
mod doing;
mod features;
mod finishing;
mod heading;
mod inspecting;
mod liking;
mod blocking;
mod mapping;
mod helping;
mod keying;
mod lighting;
mod looking;
mod molecules;
mod moving;
mod objects;
mod ruling;
mod scripting;
mod planes;
mod projecting;
mod signing;
mod sketching;
mod surfaces;
mod tracking;
pub use casing::{CaseEdit, CaseState, Thing};
use casing::Casing;
pub use heading::{HeadEdit, HeadState};
pub use blocking::{BlockEdit, BlockState, Hand};
pub use mapping::{MapEdit, MapState};
pub(crate) use lighting::base64;
use heading::Heading;
use blocking::Blocking;
use mapping::Mapping;
pub use features::Make;
pub use looking::{Facing, Menu};
pub use keying::{KeyEdit, KeyRowState, KeyState};
use keying::Keying;
pub use helping::{AiEdit, AiState, Answer, Call, Question, RequestState, Working};
use helping::Helping;
pub use lighting::{Inks, LightEdit, LightState, Lit, Pictures};
pub use scripting::{Code, ScadEdit, ScadFile, ScadSetting, ScadState, Typed};
use scripting::{Scripting, Scripts};
use lighting::Lighting;
pub use molecules::{MoleculeEdit, MoleculeState};
use molecules::Molecules;
pub use moving::{Bench, Hold, MechEdit, MechState, Now, Track};
pub use crate::worker::Output;
pub use surfaces::{Rough, Surface};
use surfaces::Spread;
pub use objects::{ObjectEdit, ObjectState, SettingState};
pub use finishing::{Section, SectionState};
pub use inspecting::{Amount, Measured};
pub use ruling::{RulerBox, RulerEdit, RulerField, RulerState};
use finishing::{Backdrop, Touch};
use inspecting::Spot;
use ruling::{Held, Ruling, Way, factors, moved, stretched};
pub use signing::{Outlines, SignEdit};
pub use sketching::Draw;
use features::{Aim, FeatureState, Open, SketchRow, kind_of, level, sketch_name};
use moving::{Mover, Moving};
use planes::{Clip, PlaneRow};
use signing::{Flat, SignState, Signing};
use sketching::{SketchState, Sketching};
pub use tracking::{TrackEdit, TrackState};
use tracking::Tracking;

const UNDO_STEPS: usize = 100;
/// Sculpted versions are large, so undo keeps fewer of them.
const UNDO_SCULPTS: usize = 8;
/// The results of SCAD files and the molecules that undo keeps, in bytes.
const UNDO_BYTES: usize = 500_000_000;
const AUTOSAVE: Duration = Duration::from_secs(3);
/// While sculpting, a recovery copy is made at most this often.
const SCULPT_AUTOSAVE: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Hover,
    Down,
    Move,
    Up,
    Leave,
}

/// What a click in the view does.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    #[default]
    Select,
    /// Colour the face that is clicked.
    Face,
    /// Put the work plane on the face that is clicked.
    Plane,
    /// Start a sketch on the face that is clicked.
    Sketch,
    /// Show sizes, and distances between what is clicked.
    Measure,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum What {
    Shape(Kind),
    /// Two gears that belong together.
    Pair(PairKind),
    /// Something made from settings, by the key of its maker.
    Object(String),
    Part(String),
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Command {
    /// Window size and the 3D area inside it, in screen points.
    Area { window: [f32; 2], origin: [f32; 2], size: [f32; 2], scale: f32 },
    /// Panels lie over this much of the right side of the view, in points.
    Cover { width: f32 },
    Pointer { phase: Phase, x: f32, y: f32, button: u8, shift: bool, alt: bool, pressure: f32 },
    Zoom { by: f32 },
    ResetView,
    Fit,
    /// Turns the view until it looks from there.
    Turn { yaw: f32, pitch: f32 },
    /// Turns the view by hand, as a drag over this many points would.
    Orbit { by: [f32; 2] },
    /// With perspective, or without.
    Perspective { on: bool },
    /// A right-click in the view.
    Menu { at: [f32; 2] },
    Undo,
    Redo,

    New,
    Open { path: PathBuf },
    Save { path: PathBuf },
    Export { path: PathBuf, open: bool, selected: bool },

    Mode { mode: Mode },
    Grid { step: f64 },
    ResetPlane,
    /// Works on a plane from the timeline.
    UsePlane { step: StepId },
    /// Shows where a shape dragged from a panel would land. Null hides it.
    Ghost { at: Option<[f32; 2]> },
    /// Adds a shape or a saved part, at a point of the view or on the work plane.
    Add { what: What, at: Option<[f32; 2]>, color: u8 },
    Select { ids: Vec<BodyId>, extend: bool },
    SelectAll,
    Delete,
    Duplicate,
    Copy,
    Cut,
    Paste,
    Combine { kind: Combine },
    Ungroup,
    Drop,
    SavePart { name: String },

    SetShape { id: BodyId, field: String, value: f64 },
    /// Changes a pair of gears. Changes with the same gesture are undone together.
    SetPair { step: StepId, pair: Pair, gesture: u64 },
    /// Changes the settings of an object. Changes with the same gesture,
    /// unless it is 0, are undone together.
    Object { step: StepId, action: ObjectEdit, gesture: u64 },
    SetText { id: BodyId, text: String, font: String },
    SetPosition { axis: usize, value: f64 },
    SetRotation { axis: usize, value: f64 },
    SetScale { value: f64 },
    /// The size of one side of a body that is not a plain shape.
    SetSize { axis: usize, value: f64, even: bool },
    SetColor { color: u8 },
    SetFlag { ids: Vec<BodyId>, flag: Flag, on: bool },
    Rename { id: BodyId, name: String },
    SetCombine { step: StepId, kind: Combine },
    /// Shows a cut through the selected body without making it. Null hides it.
    PreviewCut { cut: Option<Cut> },
    Split { cut: Cut },
    SetCut { step: StepId, cut: Cut },

    RemoveStep { step: StepId },
    MoveStep { step: StepId, to: usize },
    Suppress { step: StepId, on: bool },
    Rollback { at: Option<usize> },

    /// Starts a sketch on "bed", "front", "side", "work", or "plane:" and a step.
    StartSketch { on: String },
    /// Opens a sketch or a feature for changes.
    EditStep { step: StepId },
    Draw { action: Draw },
    Make { action: Make },
    /// Changes the sign that is open. Changes with the same gesture, unless it
    /// is 0, are undone together.
    Sign { action: SignEdit, gesture: u64 },
    /// The same for the mechanism that is open.
    Mechanism { action: MechEdit, gesture: u64 },
    /// The same for the track that is open.
    Track { action: TrackEdit, gesture: u64 },
    /// The same for the set of keycaps that is open.
    Keys { action: KeyEdit, gesture: u64 },
    /// The same for the keyboard case that is open.
    Case { action: CaseEdit, gesture: u64 },
    /// The same for the head that is open.
    Head { action: HeadEdit, gesture: u64 },
    /// Models of places.
    Map { action: MapEdit, gesture: u64 },
    /// Models of proteins, DNA and small molecules.
    Molecule { action: MoleculeEdit, gesture: u64 },
    /// Building with blocks.
    Blocks { action: BlockEdit, gesture: u64 },
    /// Lithophanes and the card for their filaments.
    Light { action: LightEdit, gesture: u64 },
    /// SCAD files, which OpenSCAD runs.
    Scad { action: ScadEdit, gesture: u64 },
    SetSketch { step: StepId, name: Option<String>, hidden: Option<bool> },
    SetParameter { old: Option<String>, name: String, formula: String },
    RemoveParameter { name: String },

    /// Makes the selected body sculptable if needed, then starts sculpting.
    Sculpt { triangles: usize },
    LeaveSculpt,
    Remesh { triangles: usize },
    Brush { tool: String, radius: f32, strength: f32, color: u8 },
    /// How the brush fades toward its rim, and whether strokes add triangles
    /// where there are too few of them.
    BrushShape { falloff: Falloff, detail: bool },
    /// Changes what is protected from the brush.
    Mask { edit: MaskEdit },
    /// Fewer triangles for the open sculpt, with the same shape.
    Reduce { triangles: usize },
    /// Whether a sculpt stays as it is when its original changes.
    PauseSculpt { step: StepId, on: bool },
    /// The sculpt from before its original changed, as a body of its own.
    BringBack { step: StepId },
    /// One body for every color of the selected one.
    ByColor { depth: f64 },
    /// A body for every piece of the selected one.
    Separate,
    SetDepth { step: StepId, depth: f64 },
    /// What the numbers of the palette stand for.
    Filaments { filaments: Vec<Filament> },
    /// Lines selected bodies up at their low side, middle or high side: 0, 1 or 2.
    Align { axis: usize, to: usize },
    /// Equal gaps between selected bodies.
    Distribute { axis: usize },
    /// Cuts the view open. Null closes it.
    Section { section: Option<Section> },
    ClearMeasure,
    /// Shows how far things are from where they were.
    Ruler { action: RulerEdit },
    /// What counts as a flat face on a mesh.
    Rough { rough: Rough },
    /// Shapes from an STL, OBJ, 3MF or STEP file.
    Bring { path: PathBuf },
    SetImport { step: StepId, scale: f64 },
    /// How files are written, and the printer they are for.
    Output { output: Output },
    CheckPrint { selected: bool },
    /// Stops what takes long.
    Stop,
    /// The connection for AI apps.
    Ai { action: AiEdit },
    /// Repeats the brush. The center is "middle", "origin" or a plane.
    SculptSymmetry { mirror: [bool; 3], turns: u32, axis: usize, center: String },
    SpeedTest,
    DismissWarning,
    /// Writes the recovery copy at once, because the app is about to quit.
    #[serde(skip)]
    Quit { reply: Sender<()> },

    /// An AI app wants something.
    #[serde(skip)]
    Ask(Call),
    #[serde(skip)]
    Screenshot { path: PathBuf, reply: Sender<Result<(), String>> },
    #[serde(skip)]
    Moved { id: u64, motion: Arc<ekcad_core::motion::Motion> },
    /// Its real pieces are ready too.
    #[serde(skip)]
    Pieces { id: u64, parts: Arc<ekcad_core::parts::Parts>, failed: Option<String> },
    #[serde(skip)]
    Done(Hidden),
    #[serde(skip)]
    Ran(scripting::Told),
    #[serde(skip)]
    Mapped(mapping::Mapped),
    #[serde(skip)]
    Molecular(molecules::Told),
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Flag {
    Hole,
    Hidden,
    Locked,
}

/// A worker result on its way to the engine.
#[derive(Clone)]
pub struct Hidden(Arc<std::sync::Mutex<Option<Done>>>);
impl std::fmt::Debug for Hidden {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Done")
    }
}

type BlockPicture = (&'static str, &'static str, &'static str, Vec<(Vec<[f32; 2]>, f32)>);
/// Fixed lists the interface needs once.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    shapes: Vec<(Kind, &'static str)>,
    fonts: Vec<String>,
    colors: Vec<(&'static str, String)>,
    /// Key, name and description of everything that is made from settings.
    /// The last one is the mode that offers it.
    objects: Vec<[&'static str; 4]>,
    /// Sizes and languages of ready-made keyboards.
    keyboards: [Vec<(&'static str, &'static str)>; 2],
    /// Shapes for heads.
    shelf: Vec<ekcad_core::heads::Ready>,
    /// Every block: key, name, group and its picture.
    blocks: Vec<BlockPicture>,
}

pub fn catalog() -> Catalog {
    Catalog {
        shapes: Kind::ALL.iter().map(|k| (*k, k.name())).collect(),
        fonts: ekcad_core::font::names(),
        colors: PALETTE.iter().map(|(n, c)| (*n, format!("rgb({} {} {})", c[0], c[1], c[2]))).collect(),
        objects: ekcad_core::object::MAKERS.iter().filter(|m| !m.place.is_empty()).map(|m| [m.key, m.name, m.about, m.place]).collect(),
        keyboards: [ekcad_core::layouts::SIZES.into(), ekcad_core::layouts::LANGUAGES.into()],
        shelf: ekcad_core::heads::SHELF.clone(),
        blocks: ekcad_core::blocks::pictures(),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: BodyIdOr0,
    pub name: String,
    pub hole: bool,
    pub hidden: bool,
    pub locked: bool,
    /// The one colour of the body, or null if it has several.
    pub color: Option<u8>,
    pub solid: bool,
    /// The bodies this one was made from.
    pub children: Vec<Row>,
}
type BodyIdOr0 = (StepId, u8);

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepRow {
    pub id: StepId,
    pub kind: String,
    pub name: String,
    pub suppressed: bool,
    /// False for steps after the point the timeline is rolled back to.
    pub active: bool,
    pub problem: Option<String>,
    pub note: Option<String>,
    pub bodies: Vec<BodyIdOr0>,
}

/// Everything about the selection that can be edited.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Details {
    pub position: [f64; 3],
    pub size: [f64; 3],
    pub rotation: [f64; 3],
    pub scale: f64,
    /// The size along the body's own axes, if it can be stretched.
    pub own: Option<[f64; 3]>,
    pub shape: Option<Shape>,
    /// Field name, label and value of each dimension.
    pub fields: Vec<(String, String, f64)>,
    pub combine: Option<Combine>,
    pub cut: Option<Cut>,
    pub triangles: usize,
    /// The kind of step that made the body, if it can be opened again.
    pub made_by: Option<String>,
    /// The pair of gears, if nothing else is selected.
    pub pair: Option<PairState>,
    /// The object with settings, if nothing else is selected.
    pub object: Option<ObjectState>,
    /// In mm³ and mm².
    pub volume: Option<f64>,
    pub area: Option<f64>,
    pub sculpt: Option<finishing::SculptInfo>,
    /// How deep the colors of a body taken apart go.
    pub depth: Option<f64>,
    /// File name and scale of an import.
    pub import: Option<(String, f64)>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairState {
    pub step: StepId,
    pub pair: Pair,
    /// What to know when building something around it.
    pub facts: Vec<(String, String)>,
}

#[derive(Clone, Debug, Serialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub sculpting: bool,
    /// Only its outer skin can be sculpted, because the rest has to fit.
    pub guarded: bool,
    pub triangles: usize,
    pub busy: Option<String>,
    /// Something went wrong; the last working result is still shown.
    pub warning: Option<String>,
    pub notice: Option<String>,
    pub can_undo: bool,
    pub can_redo: bool,
    /// Where the design is saved.
    pub path: Option<PathBuf>,
    pub unsaved: bool,
    /// How much of a rebuild is done, from 0 to 1.
    pub progress: Option<f32>,
    pub filaments: Vec<Filament>,
    /// The color last used, also when it was picked from a body.
    pub paint: u8,
    /// Whether anything is protected from the brush.
    pub masked: bool,
    pub section: Option<SectionState>,
    pub measured: Option<Measured>,
    pub ruler: RulerState,
    pub rough: Rough,
    /// The face under the pointer, on a body that has none of its own.
    pub surface: Option<Surface>,
    pub has_meshes: bool,
    pub check: Option<Vec<Checked>>,
    pub mode: Mode,
    pub grid: f64,
    pub perspective: bool,
    /// The last right-click.
    pub menu: Option<Menu>,
    /// Where the view looks from.
    #[serde(skip)]
    pub look: Facing,
    pub custom_plane: bool,
    /// The plane from the timeline that is being worked on.
    pub plane: Option<StepId>,
    pub planes: Vec<PlaneRow>,
    pub can_paste: bool,
    pub bodies: Vec<Row>,
    pub steps: Vec<StepRow>,
    pub rollback: Option<usize>,
    pub selection: Vec<BodyIdOr0>,
    pub details: Option<Details>,
    pub library: Vec<String>,
    pub sketch: Option<SketchState>,
    pub sign: Option<SignState>,
    /// The outlines of the sign, which the interface asks for separately.
    #[serde(skip)]
    pub flat: Flat,
    pub mechanism: Option<MechState>,
    pub track: Option<TrackState>,
    pub keys: Option<KeyState>,
    pub case: Option<CaseState>,
    pub head: Option<HeadState>,
    pub map: Option<MapState>,
    pub molecule: Option<MoleculeState>,
    pub blocks: Option<BlockState>,
    /// Pictures of the map, which the interface asks for separately.
    #[serde(skip)]
    pub atlas: crate::fetch::Atlas,
    pub light: Option<LightState>,
    /// What the lithophane looks like, which the interface asks for separately.
    #[serde(skip)]
    pub lit: Lit,
    pub scad: Option<ScadState>,
    /// OpenSCAD is at work.
    pub running: bool,
    /// Goes up when another design takes the place of this one.
    pub family: u64,
    /// The texts of its files, which the interface asks for separately.
    #[serde(skip)]
    pub code: Code,
    /// Where the mechanism is while it runs.
    #[serde(skip)]
    pub bench: Bench,
    pub ai: AiState,
    pub feature: Option<FeatureState>,
    pub sketches: Vec<SketchRow>,
    /// Name, formula and value.
    pub parameters: Vec<(String, String, String)>,
}

enum Entry {
    Stroke(UndoStep),
    /// The whole mesh, for changes that also add or remove triangles.
    Mesh(Box<SculptMesh>),
    Design(Box<Snapshot>),
}

impl Entry {
    /// The request of an AI app that this takes back a part of.
    fn request(&self) -> Option<u32> {
        if let Self::Design(s) = self { s.request } else { None }
    }
    /// Only means something while the sculpt is open.
    fn is_live(&self) -> bool {
        matches!(self, Self::Stroke(_) | Self::Mesh(_))
    }
}

#[derive(Clone)]
struct Snapshot {
    design: Design,
    selection: Vec<BodyId>,
    /// Identifies this version of the design.
    rev: u64,
    /// Which request of an AI app changed it.
    request: Option<u32>,
}

/// A body on screen.
struct Item {
    id: BodyId,
    part: Arc<Part>,
    /// Where it is drawn: its own placement, inside any groups it belongs to.
    place: Placement,
    bounds: Aabb,
    hole: bool,
    hidden: bool,
    used: bool,
    drawn: Rc<Drawn>,
}

struct Drawn {
    model: Model,
    edges: Option<Model>,
    /// Volume and area, once somebody asks.
    amounts: std::cell::OnceCell<(f64, f64)>,
}

/// The mesh being sculpted, separate from the design until the user is done.
struct Live {
    id: BodyId,
    mesh: SculptMesh,
    drawn: Model,
    place: Placement,
    changed: bool,
    saved: Instant,
    /// The middle of the body before it was sculpted, in its own coordinates.
    middle: Vec3,
    /// What it was made from, if some of that has to stay as it is.
    base: Option<Arc<ekcad_core::geom::Part>>,
}

/// How the brush is repeated.
#[derive(Clone, PartialEq)]
struct Repeat {
    mirror: [bool; 3],
    turns: u32,
    axis: usize,
    center: String,
}

enum Drag {
    /// Turning the view. A click without movement clears the selection.
    Orbit { click: bool },
    Pan,
    Stroke { last: Vec2 },
    Grab { grab: Grab, start: Vec2, depth: f32 },
    Shift { from: DVec3, start: Vec2, moved: bool },
    Pull { handle: Handle, held: Option<Held>, from: f64, start: Vec2 },
    /// The distance arrow of an extrude.
    Arrow { foot: DVec3, up: DVec3, shift: f64, start: Vec2 },
    /// The height arrow of a sign's segments.
    Raise { foot: DVec3, up: DVec3, shift: f64, start: Vec2, gesture: u64 },
    /// The thickness arrow of a mechanism's plane.
    Thick { plane: u32, foot: DVec3, up: DVec3, shift: f64, start: Vec2, gesture: u64 },
    /// Dragging such a plane above or below others.
    Order { plane: u32, foot: DVec3, up: DVec3, from: f64, start: Vec2, gesture: u64 },
    /// A piece of track, a point of a path or a support.
    Track { held: tracking::Held, start: Vec2, moved: bool, gesture: u64 },
    /// A mark on the picture of a head.
    Mark { mark: usize, start: Vec2, moved: bool },
    /// Placing or changing blocks, and the tool to go back to if the Option key was held.
    Blocks { back: Option<blocking::Hand> },
}

/// A change to the selection while it is being dragged, before it is applied.
#[derive(Clone, Copy)]
enum Pending {
    Move(Placement),
    /// Stretch factors, and the fixed point in the body's own coordinates.
    Stretch([f64; 3], DVec3),
}

pub struct Engine {
    gpu: Gpu,
    camera: Camera,
    turning: Option<looking::Turning>,
    cover: f32,
    scale: f32,
    inbox: Receiver<Command>,
    myself: Sender<Command>,
    help: Helping,
    worker: Sender<Job>,
    control: Arc<Control>,
    publish: Box<dyn Fn(&State) + Send>,
    state: State,
    /// What the interface was last told.
    published: Option<State>,
    folder: PathBuf,

    design: Design,
    selection: Vec<BodyId>,
    rev: u64,
    revs: u64,
    saved_rev: u64,
    recovery_rev: u64,
    recovering: bool,
    last_autosave: Instant,
    /// Keep showing the dragged shape until the rebuilt one is ready.
    holding: bool,
    shown: Evaluated,
    shown_rev: u64,
    items: Vec<Item>,
    cache: HashMap<usize, (Arc<Part>, Rc<Drawn>)>,

    plane: Placement,
    /// The step that `plane` comes from, if it follows one.
    plane_step: Option<StepId>,
    hot_plane: Option<StepId>,
    clip: Option<Clip>,
    sketch_clip: Option<ekcad_core::sketch::Sketch>,
    /// Goes up when another design is opened.
    family: u64,
    /// The version made by moving the timeline's marker. Moving it on from there
    /// is still the same edit.
    rolled: u64,
    ghost: Option<Vec2>,
    cut: Option<Cut>,
    hot: Option<Handle>,
    hot_face: Option<(BodyId, u32)>,
    /// The same on a body that has no faces of its own.
    spread: Option<Spread>,
    guides: Vec<GpuVertex>,
    pending: Option<Pending>,
    /// What the drag did so far, in numbers.
    way: Option<Way>,
    ruler: bool,
    ruling: Option<Ruling>,
    /// Boxes to snap to, measured in the work plane, taken when a drag starts.
    targets: Vec<handles::Marks>,

    /// The step being made or changed, and the drawing board if it is a sketch.
    open: Option<Open>,
    sketching: Option<Sketching>,
    aim: Option<Aim>,
    signing: Option<Signing>,
    moving: Option<Moving>,
    tracking: Option<Tracking>,
    keying: Option<Keying>,
    casing: Option<Casing>,
    heading: Option<Heading>,
    mapping: Option<Mapping>,
    molecules: Option<Molecules>,
    known: molecules::Shared,
    /// Asks the servers for molecules.
    shelves: Arc<crate::library::Library>,
    blocking: Option<Blocking>,
    atlas: Arc<crate::fetch::Fetcher>,
    lighting: Option<Lighting>,
    scripting: Option<Scripting>,
    scripts: Scripts,
    /// Counts the lit pictures.
    lights: u64,
    /// What to say once a change is made.
    told: Option<String>,
    /// The picture in front of a light is no longer up to date.
    unlit: bool,
    /// The user's own presets, by the key of the maker.
    presets: HashMap<String, Vec<String>>,
    /// The user's own track systems and pieces.
    track_files: (Vec<String>, Vec<String>),
    mover: Mover,
    /// Counts the motions that were asked for.
    asks: u64,
    bench: Bench,
    /// The last gesture that changed a sign, and the version it made.
    gesture: (u64, u64),
    /// A feature to start once its sketch has been worked out.
    begin_next: Option<(String, u8)>,

    live: Option<Live>,
    /// Start sculpting this body as soon as it has been built.
    sculpt_next: Option<BodyId>,
    /// The head that opens again after sculpting, and the view from before it was open.
    after_sculpt: Option<(StepId, Camera)>,
    /// The revision that only shows a suggestion, or takes one away again.
    tried_rev: u64,
    /// The revision whose sculpted heads were looked through.
    sculpts_rev: u64,
    /// The pieces that each head had then.
    pieces: HashMap<StepId, Vec<u8>>,
    triangles: usize,
    brush: Brush,
    repeat: Repeat,
    paint: u8,
    /// What a press with the brush does.
    touch: Touch,
    /// Strokes add triangles where needed.
    detail: bool,
    /// Where this stroke went, in the mesh's coordinates.
    stroked: Vec<Vec3>,
    section: Option<Section>,
    /// What is being inspected, what came out, and what the pointer is on.
    spots: Vec<Spot>,
    inspected: Measured,
    near: Option<ekcad_core::inspect::Near>,
    hot_spot: Option<(inspecting::What, DVec3)>,
    output: Output,
    backdrop: Option<Rc<Backdrop>>,
    drag: Option<Drag>,
    pointer: Vec2,
    cursor: Option<Hit>,
    undo: Vec<Entry>,
    redo: Vec<Entry>,
}

/// Starts the engine on its own thread and returns the way to talk to it.
/// `folder` holds the part library and the recovery copy.
pub fn start(
    instance: wgpu::Instance,
    surface: Option<wgpu::Surface<'static>>,
    window: UVec2,
    folder: PathBuf,
    publish: impl Fn(&State) + Send + 'static,
) -> Result<Sender<Command>, String> {
    let (tx, inbox) = channel();
    let area = Area { window, origin: UVec2::ZERO, size: window };
    let gpu = Gpu::new(&instance, surface, area)?;
    let myself = tx.clone();
    let (worker, control) = worker::start(move |done| {
        let _ = myself.send(Command::Done(Hidden(Arc::new(std::sync::Mutex::new(Some(done))))));
    });
    let myself = tx.clone();
    let mover = Mover::start(move |id, news| {
        _ = myself.send(match news {
            moving::News::Motion(motion) => Command::Moved { id, motion },
            moving::News::Pieces(parts, failed) => Command::Pieces { id, parts, failed },
        })
    });
    let me = tx.clone();
    let myself = tx.clone();
    let scripts = Scripts::start(&folder, move |news| _ = myself.send(Command::Ran(scripting::Told::new(news))));
    std::fs::create_dir_all(folder.join("Parts")).map_err(|e| format!("Could not create {}: {e}", folder.display()))?;
    std::thread::Builder::new()
        .name("engine".into())
        .spawn(move || Engine::new(gpu, (me, inbox), (worker, control), mover, scripts, folder, Box::new(publish)).run())
        .map_err(|e| e.to_string())?;
    Ok(tx)
}

impl Engine {
    fn new(gpu: Gpu, (myself, inbox): (Sender<Command>, Receiver<Command>), (worker, control): (Sender<Job>, Arc<Control>), mover: Mover, scripts: Scripts, folder: PathBuf, publish: Box<dyn Fn(&State) + Send>) -> Self {
        Self {
            gpu,
            camera: Camera::default(),
            turning: None,
            cover: 0.0,
            scale: 1.0,
            inbox,
            myself,
            help: Helping::default(),
            worker,
            control,
            publish,
            state: State { grid: 1.0, perspective: true, filaments: ekcad_core::color::filaments(), ..Default::default() },
            published: None,
            design: Design::default(),
            selection: vec![],
            rev: 0,
            revs: 0,
            saved_rev: 0,
            recovery_rev: 0,
            recovering: false,
            last_autosave: Instant::now(),
            holding: false,
            shown: Evaluated::default(),
            shown_rev: 0,
            items: vec![],
            cache: HashMap::new(),
            plane: Placement::default(),
            plane_step: None,
            hot_plane: None,
            clip: None,
            sketch_clip: None,
            family: 0,
            rolled: u64::MAX,
            ghost: None,
            cut: None,
            hot: None,
            hot_face: None,
            spread: None,
            guides: vec![],
            pending: None,
            way: None,
            ruler: false,
            ruling: None,
            targets: vec![],
            open: None,
            sketching: None,
            aim: None,
            signing: None,
            moving: None,
            tracking: None,
            keying: None,
            casing: None,
            heading: None,
            mapping: None,
            molecules: None,
            known: Default::default(),
            shelves: Arc::new(crate::library::Library::new(&folder)),
            blocking: None,
            atlas: Arc::new(crate::fetch::Fetcher::new(&folder)),
            folder,
            lighting: None,
            scripting: None,
            scripts,
            lights: 0,
            told: None,
            unlit: false,
            presets: HashMap::new(),
            track_files: Default::default(),
            mover,
            asks: 0,
            bench: Bench::default(),
            gesture: (0, 0),
            begin_next: None,
            live: None,
            sculpt_next: None,
            after_sculpt: None,
            tried_rev: 0,
            sculpts_rev: 0,
            pieces: HashMap::new(),
            triangles: 500_000,
            repeat: Repeat { mirror: [false; 3], turns: 1, axis: 2, center: "middle".into() },
            brush: Brush::default(),
            paint: 1,
            touch: Touch::Brush,
            detail: false,
            stroked: vec![],
            section: None,
            spots: vec![],
            inspected: Measured::default(),
            near: None,
            hot_spot: None,
            output: Output::default(),
            backdrop: None,
            drag: None,
            pointer: Vec2::ZERO,
            cursor: None,
            undo: vec![],
            redo: vec![],
        }
    }

    fn run(&mut self) {
        self.list_library();
        if self.recovery().exists() {
            // Nothing can be changed until it is there.
            self.state.busy = Some("Opening".into());
            self.job(Job::Load { path: self.recovery(), why: Loading::Recovery });
        }
        self.begin_help();
        self.publish_state();
        self.frame();
        loop {
            // Take everything waiting, so input never queues up behind drawing.
            let wait = if self.is_playing() || self.turning.is_some() { Duration::from_millis(7) } else if self.is_helping() { Duration::from_millis(30) } else if self.shown_rev != self.rev { Duration::from_millis(150) } else { Duration::from_secs(1) };
            match self.inbox.recv_timeout(wait) {
                Ok(first) => self.handle(first),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            while let Ok(next) = self.inbox.try_recv() {
                self.handle(next);
            }
            self.tick();
            self.tick_scad();
            self.tick_map();
            self.tick_molecule();
            self.tick_sculpts();
            self.tick_help();
            self.check_ruling();
            self.keep_turning();
            self.autosave();
            self.publish_state();
            if !self.frame() {
                std::thread::sleep(Duration::from_millis(8));
                self.frame();
            }
        }
    }

    fn job(&self, job: Job) {
        let _ = self.worker.send(job);
    }

    fn handle(&mut self, command: Command) {
        use Command as C;
        match command {
            C::Area { window, origin, size, scale } => {
                let px = |v: [f32; 2]| (Vec2::from(v) * scale).round().as_uvec2();
                let window = px(window);
                let origin = px(origin).min(window);
                self.scale = scale;
                self.gpu.set_area(Area { window, origin, size: px(size).min(window - origin) });
                self.mark_sign();
                if self.moving.as_ref().is_some_and(|m| m.follow) {
                    self.fit_mechanism();
                }
                self.fit_opened();
            }
            C::Cover { width } => {
                self.cover = width.max(0.0);
                self.keep_turning();
                self.fit_opened();
            }
            C::Moved { id, motion } => self.moved(id, motion),
            C::Pieces { id, parts, failed } => self.pieces_made(id, parts, failed),
            C::Pointer { phase, x, y, button, shift, alt, pressure } => {
                self.point(phase, Vec2::new(x, y), button, shift, alt, pressure)
            }
            C::Zoom { by } => {
                self.unfollow();
                self.camera.zoom(by);
            }
            C::ResetView => {
                self.unfollow();
                self.go_to(Camera::default());
            }
            C::Fit => {
                self.signing.iter_mut().for_each(|s| s.follow = true);
                self.moving.iter_mut().for_each(|s| s.follow = true);
                self.tracking.iter_mut().for_each(|s| s.follow = true);
                self.keying.iter_mut().for_each(|s| s.follow = true);
                self.casing.iter_mut().for_each(|s| s.follow = true);
                self.heading.iter_mut().for_each(|s| s.follow = true);
                self.mapping.iter_mut().for_each(|s| s.follow = true);
                self.molecules.iter_mut().for_each(|s| s.follow = true);
                self.blocking.iter_mut().for_each(|s| s.follow = true);
                self.lighting.iter_mut().for_each(|s| s.follow = true);
                self.scripting.iter_mut().for_each(|s| s.follow = true);
                if self.moving.is_some() { self.fit_mechanism() } else { self.fit() }
            }
            C::Turn { yaw, pitch } => self.turn_to(yaw, pitch),
            C::Orbit { by } => {
                self.unfollow();
                self.camera.orbit(by.into());
            }
            C::Perspective { on } => self.state.perspective = on,
            C::Menu { at } => self.open_menu(at.into()),
            C::Undo => self.step_back(false),
            C::Redo => self.step_back(true),
            C::Screenshot { path, reply } => {
                self.publish_state();
                self.frame();
                let _ = reply.send(self.gpu.save_png(&path));
            }
            C::Done(hidden) => {
                let done = hidden.0.lock().unwrap().take();
                if let Some(d) = done {
                    self.done(d);
                }
            }
            C::Ask(call) => self.called(call),
            C::Ai { action } => self.help_with(action),
            C::DismissWarning => self.state.warning = None,
            C::Quit { reply } => {
                self.scripts.quit();
                self.quit_help();
                self.save_before_quitting();
                let _ = reply.send(());
            }

            C::New => {
                self.replace_design(Design::default(), None);
                self.job(Job::Reset);
                self.camera = Camera::default();
            }
            C::Open { path } => {
                self.state.busy = Some("Opening".into());
                self.job(Job::Load { path, why: Loading::Design });
            }
            C::Save { path } => {
                self.state.busy = Some("Saving".into());
                self.job(Job::Save { path, design: self.current(), what: Saving::Design { rev: self.current_rev() } });
            }
            C::Export { path, open, selected } => {
                self.state.busy = Some("Exporting".into());
                let only = if selected { self.selection.clone() } else { vec![] };
                self.job(Job::Export { path, design: self.current(), only, open, output: self.output });
            }

            C::Brush { tool, radius, strength, color } => {
                self.touch = Touch::of(&tool);
                self.brush = Brush {
                    falloff: self.brush.falloff,
                    tool: match tool.as_str() {
                        "smooth" => Tool::Smooth,
                        "grab" => Tool::Grab,
                        "inflate" => Tool::Inflate,
                        "flatten" => Tool::Flatten,
                        "pinch" => Tool::Pinch,
                        "crease" => Tool::Crease,
                        "paint" => Tool::Paint,
                        "clay" => Tool::Clay,
                        "scrape" => Tool::Scrape,
                        "fill" => Tool::Fill,
                        "restore" => Tool::Restore,
                        "mask" => Tool::Mask,
                        _ => Tool::Draw,
                    },
                    radius: radius.clamp(0.2, 100.0),
                    strength: strength.clamp(0.0, 1.0),
                    invert: false,
                    color: rgba(color),
                };
                self.paint = color;
            }
            C::Remesh { triangles } => self.remesh(triangles, false),
            C::Reduce { triangles } => self.remesh(triangles, true),
            C::BrushShape { falloff, detail } => (self.brush.falloff, self.detail) = (falloff, detail),
            C::Mask { edit } => self.edit_mask(edit),
            C::Section { section } => self.section = section,
            C::ClearMeasure => self.spots.clear(),
            C::Ruler { action } => self.rule_with(action),
            C::Output { output } => {
                self.output = output;
                self.state.check = None;
            }
            C::CheckPrint { selected } => self.check_print(selected),
            C::Stop => {
                self.control.stop.store(true, std::sync::atomic::Ordering::Relaxed);
                self.scripts.stop();
            }
            C::SculptSymmetry { mirror, turns, axis, center } => {
                self.repeat = Repeat { mirror, turns: turns.clamp(1, 32), axis: axis.min(2), center };
            }
            C::SpeedTest => self.speed_test(),
            C::LeaveSculpt => {
                let back = self.after_sculpt.take();
                self.leave_sculpt();
                if let Some((step, camera)) = back {
                    self.open_head(Some(step));
                    self.heading.iter_mut().for_each(|h| h.camera = camera.clone());
                }
            }
            // The split form sends this as it closes, also when Sculpt opens.
            C::PreviewCut { cut } => self.cut = cut,
            C::Rough { rough } => self.set_rough(rough),
            C::Grid { step } => self.state.grid = if step.is_finite() { step.clamp(0.0, 100.0) } else { 1.0 },
            C::Draw { action } => self.draw_with(action),
            // A panel that closes may still send something for a mode that was left.
            C::Sign { action, .. } if self.signing.is_none() && !matches!(action, SignEdit::Open { .. }) => {}
            C::Mechanism { action, .. } if self.moving.is_none() && !matches!(action, MechEdit::Open { .. }) => {}
            C::Track { action, .. } if self.tracking.is_none() && !matches!(action, TrackEdit::Open { .. }) => {}
            C::Keys { action, .. } if self.keying.is_none() && !matches!(action, KeyEdit::Open { .. }) => {}
            C::Case { action, .. } if self.casing.is_none() && !matches!(action, CaseEdit::Open { .. } | CaseEdit::Import { .. } | CaseEdit::Around { .. }) => {}
            C::Head { action, .. } if self.heading.is_none() && !matches!(action, HeadEdit::Open { .. }) => {}
            C::Sign { action, gesture } => {
                self.only("sign");
                self.sign_with(action, gesture);
            }
            C::Mechanism { action, gesture } => {
                self.only("mechanism");
                self.mech_with(action, gesture);
            }
            C::Track { action, gesture } => {
                self.only("track");
                self.track_with(action, gesture);
            }
            C::Keys { action, gesture } => {
                self.only("keys");
                self.key_with(action, gesture);
            }
            C::Case { action, gesture } => {
                self.only("case");
                self.case_with(action, gesture);
            }
            C::Head { action, gesture } => {
                self.only("head");
                self.head_with(action, gesture);
            }
            C::Blocks { action, .. } if self.blocking.is_none() && !matches!(action, BlockEdit::Open { .. }) => {}
            C::Blocks { action, gesture } => {
                self.only("blocks");
                self.blocks_with(action, gesture);
            }
            C::Map { action, .. } if self.mapping.is_none() && !matches!(action, MapEdit::Open { .. }) => {}
            C::Map { action, gesture } => {
                self.only("map");
                self.map_with(action, gesture);
            }
            C::Molecule { action, .. } if self.molecules.is_none() && !matches!(action, MoleculeEdit::Open { .. }) => {}
            C::Molecule { action, gesture } => {
                self.only("molecule");
                self.molecule_with(action, gesture);
            }
            C::Light { action, .. } if self.lighting.is_none() && !matches!(action, LightEdit::Open { .. } | LightEdit::Card { .. }) => {}
            C::Light { action, gesture } => {
                self.only("light");
                self.light_with(action, gesture);
            }
            C::Scad { action, .. } if self.scripting.is_none() && !matches!(action, ScadEdit::Open { .. } | ScadEdit::Choose { .. } | ScadEdit::Starter) => {}
            C::Scad { action, gesture } => {
                self.only("scad");
                self.scad_with(action, gesture);
            }
            C::Ran(told) => self.told_scad(told),
            C::Mapped(found) => self.mapped(found),
            C::Molecular(told) => self.molecular(told),
            // The picture then shows what another filament does.
            C::Filaments { .. } if self.lighting.is_some() => self.edit(command),
            C::Make { action } => {
                self.leave_sculpt();
                self.close_modes("");
                self.make(action);
            }
            C::SetParameter { old, name, formula } => self.set_parameters(|d| d.set_parameter(old.as_deref(), &name, &formula)),
            C::RemoveParameter { name } => self.set_parameters(|d| d.remove_parameter(&name)),
            // Everything below works on the design, so finish what is open first.
            other => {
                self.only("");
                self.edit(other);
            }
        }
    }

    fn edit(&mut self, command: Command) {
        use Command as C;
        self.state.notice = None;
        match command {
            C::Mode { mode } => {
                self.state.mode = mode;
                self.spots.clear();
                (self.hot_face, self.spread, self.hot_spot) = (None, None, None);
                self.hot_plane = None;
            }
            C::ResetPlane => (self.plane, self.plane_step) = (Placement::default(), None),
            C::UsePlane { step } => self.use_plane(step),
            C::Copy => _ = self.copy(),
            C::Cut => {
                if self.copy() {
                    self.edit(C::Delete);
                }
            }
            C::Paste => self.paste(),
            C::Ghost { at } => self.ghost = at.map(Vec2::from),
            C::Add { what, at, color } => self.add(what, at.map(Vec2::from), color),
            C::Select { ids, extend } => {
                if !extend {
                    self.selection.clear();
                }
                for id in ids {
                    self.toggle(id);
                }
            }
            C::SelectAll => {
                self.selection = self.items.iter().filter(|i| !i.used && !i.hidden).map(|i| i.id).collect();
            }
            C::Delete => {
                let ids = self.movable();
                if !ids.is_empty() {
                    let (spots, filled) = (self.plane_spots(), self.all_filled());
                    // A case goes when all the pieces it really has are gone.
                    let left = |id: StepId| self.shown.bodies.iter().any(|b| b.id.0 == id && !ids.contains(&b.id));
                    let empty: Vec<StepId> = self.design.steps.iter().filter(|s| has_places(&s.op) && ids.iter().any(|i| i.0 == s.id) && !left(s.id)).map(|s| s.id).collect();
                    self.change(|d, s| {
                        d.note_planes(|id| spots.get(&id).copied());
                        d.note_patterns(|id| filled.get(&id).cloned());
                        empty.iter().for_each(|id| d.remove_step(*id));
                        ids.iter().for_each(|&id| d.remove_body(id));
                        s.clear();
                    });
                }
            }
            C::Duplicate => {
                let ids = self.selection.clone();
                if ids.is_empty() {
                    return;
                }
                let by = Placement::at(self.plane.rot * DVec3::new(10.0, 10.0, 0.0));
                let all = self.with_empty(&ids);
                self.change(|d, s| {
                    // A copy of a group's member leaves the group.
                    let outer: Vec<_> = all.iter().map(|&id| outer(d, id)).collect();
                    let new = d.duplicate(&all);
                    for (id, outer) in new.iter().zip(outer) {
                        if let Some(o) = d.out_mut(*id) {
                            o.place = by.then(&outer).then(&o.place);
                        }
                    }
                    *s = all.iter().zip(new).filter(|(old, _)| ids.contains(old)).map(|(_, new)| new).collect();
                });
            }
            C::Combine { kind } => {
                let ids: Vec<_> = self.selection.iter().copied().filter(|&id| self.design.user_of(id).is_none()).collect();
                if ids.len() < 2 {
                    self.state.warning = Some("Select two or more bodies first. Hold Shift to add to the selection.".into());
                    return;
                }
                self.change(|d, s| *s = vec![BodyId(d.add(Op::Combine { kind, inputs: ids }, vec![Out::default()]), 0)]);
            }
            C::Ungroup => {
                let groups: Vec<_> = self.selection.iter().filter(|id| self.combine_of(**id).is_some()).map(|id| id.0).collect();
                if !groups.is_empty() {
                    self.change(|d, s| {
                        s.retain(|id| !groups.contains(&id.0));
                        for g in groups {
                            s.extend(d.step(g).map(|g| g.inputs()).unwrap_or_default());
                            d.ungroup(g);
                        }
                    });
                }
            }
            C::Drop => {
                let Some(b) = self.selected_box(&self.plane) else { return };
                let by = DVec3::new(0.0, 0.0, -b[2][0]);
                if self.ruler && !self.is_acting() {
                    self.rule(Way::Shift(by));
                } else {
                    self.transform(Placement::at(self.plane.rot * by));
                }
            }
            C::SavePart { name } => self.save_part(name),

            C::SetShape { id, field, value } => self.change(|d, _| {
                if let Some(Op::Shape { shape }) = d.step_mut(id.0).map(|s| &mut s.op) {
                    shape.set(&field, value);
                }
            }),
            C::SetPair { step, pair, gesture } => self.set_pair(step, pair, gesture),
            C::Object { step, action, gesture } => self.set_object(step, action, gesture),
            C::SetText { id, text, font } => self.change(|d, _| {
                if let Some(Op::Shape { shape }) = d.step_mut(id.0).map(|s| &mut s.op) {
                    (shape.text, shape.font) = (text, font);
                }
            }),
            C::SetPosition { axis, value } => {
                let Some(b) = self.selected_box(&Placement::default()) else { return };
                // Position means the middle of the footprint and the lowest point.
                let now = if axis == 2 { b[2][0] } else { b[axis.min(1)][1] };
                let mut by = DVec3::ZERO;
                by[axis.min(2)] = value - now;
                self.transform(Placement::at(by));
            }
            C::SetRotation { axis, value } => {
                let [id] = self.selection[..] else { return };
                let Some(item) = self.item(id) else { return };
                let mut angles: [f64; 3] = item.place.rot.to_euler(EulerRot::ZYX).into();
                angles[2 - axis.min(2)] = value.to_radians();
                let turn = DQuat::from_euler(EulerRot::ZYX, angles[0], angles[1], angles[2]) * item.place.rot.inverse();
                let center = item.bounds.center().as_dvec3();
                self.transform(turn_about(center, turn));
            }
            C::SetScale { value } => {
                let [id] = self.selection[..] else { return };
                let Some(item) = self.item(id) else { return };
                if !(0.001..=1000.0).contains(&value) {
                    self.state.warning = Some("The scale must be between 0.1% and 100,000%.".into());
                    return;
                }
                let b = item.bounds;
                let base = Vec3::new(b.center().x, b.center().y, b.min.z).as_dvec3();
                let s = value / item.place.scale;
                self.transform(Placement { pos: base - base * s, rot: DQuat::IDENTITY, scale: s });
            }
            C::SetSize { axis, value, even } => {
                let [id] = self.selection[..] else { return };
                let Some((b, scale)) = self.item(id).map(|i| (i.part.bounds, i.place.scale)) else { return };
                let axis = axis.min(2);
                let factor = value / (b.size()[axis] as f64 * scale);
                if !(value > 0.0 && factor.is_finite() && (0.001..=1000.0).contains(&factor)) {
                    self.state.warning = Some("Enter a size above 0 mm.".into());
                    return;
                }
                let by = if even { [factor; 3] } else { std::array::from_fn(|k| if k == axis { factor } else { 1.0 }) };
                self.stretch(by, Vec3::new(b.center().x, b.center().y, b.min.z).as_dvec3());
            }
            C::SetColor { color } => self.set_color(color),
            C::SetFlag { ids, flag, on } => self.change(|d, _| {
                for id in ids {
                    if let Some(o) = d.out_mut(id) {
                        match flag {
                            Flag::Hole => o.hole = on,
                            Flag::Hidden => o.hidden = on,
                            Flag::Locked => o.locked = on,
                        }
                    }
                }
            }),
            C::Rename { id, name } => self.change(|d, _| {
                if let Some(o) = d.out_mut(id) {
                    o.name = name.trim().chars().take(80).collect();
                }
            }),
            C::SetCombine { step, kind } => self.change(|d, _| {
                if let Some(Op::Combine { kind: k, .. }) = d.step_mut(step).map(|s| &mut s.op) {
                    *k = kind;
                }
            }),
            C::Split { cut } => {
                self.cut = None;
                let [id] = self.selection[..] else { return };
                if self.design.user_of(id).is_some() {
                    self.state.warning = Some("Ungroup this body before splitting it.".into());
                    return;
                }
                let color = self.design.out(id).and_then(|o| o.color);
                let out = Out { color: color.filter(|_| self.design.out(id).is_some_and(|o| o.faces.is_empty())), ..Default::default() };
                self.change(|d, s| {
                    let step = d.add(Op::Split { input: id, cut }, vec![out; 2]);
                    *s = vec![BodyId(step, 0), BodyId(step, 1)];
                });
            }
            C::SetCut { step, cut } => self.change(|d, _| {
                if let Some(Op::Split { cut: c, .. }) = d.step_mut(step).map(|s| &mut s.op) {
                    *c = cut;
                }
            }),

            C::RemoveStep { step } => {
                let (spots, filled) = (self.plane_spots(), self.all_filled());
                self.change(|d, _| {
                    d.note_planes(|id| spots.get(&id).copied());
                    d.note_patterns(|id| filled.get(&id).cloned());
                    d.remove_step(step);
                })
            }
            C::MoveStep { step, to } => self.change(|d, _| d.move_step(step, to)),
            C::Suppress { step, on } => self.change(|d, _| {
                if let Some(s) = d.step_mut(step) {
                    s.suppressed = on;
                }
            }),
            C::Rollback { at } => {
                let at = at.filter(|&a| a < self.design.steps.len());
                if self.rolled != self.rev {
                    self.change(|d, _| d.rollback = at);
                } else if self.design.rollback != at {
                    self.design.rollback = at;
                    self.touch();
                }
                self.rolled = self.rev;
            }

            C::StartSketch { on } => {
                let on = match on.as_str() {
                    "work" => match self.plane_step {
                        Some(plane) => On::Work { plane, last: self.plane },
                        None => On::Plane(self.plane),
                    },
                    name => match self.named_plane(name) {
                        Some(on) => on,
                        None => return,
                    },
                };
                if let Some(plane) = self.plane_of(&on) {
                    self.start_sketch(on, plane);
                }
            }
            C::EditStep { step } => match self.design.step(step).map(|s| &s.op) {
                Some(Op::Sketch { .. }) => self.edit_sketch(step),
                Some(Op::Sign { .. }) => self.open_sign(Some(step)),
                Some(Op::Mechanism { .. }) => self.open_mechanism(Some(step)),
                Some(Op::Track { .. }) => self.open_track(Some(step)),
                Some(Op::Keys { .. }) => self.open_keys(Some(step)),
                Some(Op::Case { .. }) => self.open_case(step),
                Some(Op::Head { .. }) => self.open_head(Some(step)),
                Some(Op::Map { .. }) => self.open_map(Some(step)),
                Some(Op::Blocks { .. }) => self.open_blocks(Some(step)),
                Some(Op::Scad { .. }) => self.open_scad(Some(step)),
                Some(Op::Feature { .. } | Op::Edges { .. } | Op::Shell { .. } | Op::Plane { .. } | Op::Copies { .. } | Op::Voronoi { .. }) => {
                    self.open_step(step)
                }
                Some(op) if lighting::is_ours(op) => self.open_light(Some(step)),
                Some(op) if molecules::is_ours(op) => self.open_molecule(Some(step)),
                // It is changed in the panel for whatever is selected.
                Some(Op::Pair { .. } | Op::Object { .. }) => {
                    self.selection = (0..=u8::MAX).map(|i| BodyId(step, i)).filter(|b| self.design.out(*b).is_some_and(|o| !o.removed)).collect();
                }
                _ => {}
            },
            C::SetSketch { step, name, hidden } => self.change(|d, _| {
                if let Some(Op::Sketch { name: n, hidden: h, .. } | Op::Voronoi { name: n, hidden: h, .. } | Op::Plane { name: n, hidden: h, .. }) = d.step_mut(step).map(|s| &mut s.op) {
                    if let Some(new) = name.map(|n| n.trim().chars().take(80).collect::<String>()).filter(|n| !n.is_empty()) {
                        *n = new;
                    }
                    *h = hidden.unwrap_or(*h);
                }
            }),

            C::Sculpt { triangles } => self.start_sculpt(triangles),
            C::PauseSculpt { step, on } => self.change(|d, _| {
                if let Some(Op::Sculpt { paused, .. }) = d.step_mut(step).map(|s| &mut s.op) {
                    *paused = on;
                }
            }),
            C::BringBack { step } => self.bring_back(step),
            C::ByColor { depth } => self.by_color(depth),
            C::Separate => self.take_apart(),
            C::SetDepth { step, depth: new } => self.change(|d, _| {
                if let Some(Op::ByColor { depth, .. }) = d.step_mut(step).map(|s| &mut s.op) {
                    *depth = new;
                }
            }),
            C::Filaments { filaments } => {
                let new = ekcad_core::color::complete(&filaments);
                if self.design.steps.is_empty() && self.undo.is_empty() {
                    // Sent at the start, which is nothing to undo.
                    self.design.filaments = new;
                    return;
                }
                self.change(|d, _| d.filaments = new);
            }
            C::Align { axis, to } => self.align(axis.min(2), to.min(2)),
            C::Distribute { axis } => self.distribute(axis.min(2)),
            C::Bring { path } => {
                self.state.busy = Some("Importing".into());
                self.job(Job::Bring { path, call: None });
            }
            C::SetImport { step, scale } => self.set_import(step, scale),
            _ => {}
        }
    }

    // ---- The design and its history ----

    /// Every edit goes through here: it can be undone, and it triggers a rebuild.
    fn change(&mut self, edit: impl FnOnce(&mut Design, &mut Vec<BodyId>)) {
        let before = self.snapshot();
        let was = serde_json::to_string(&self.design).unwrap_or_default();
        edit(&mut self.design, &mut self.selection);
        // The bytes of a file are not in the text. Good ones may take the place of damaged ones.
        let same = |(a, b): (&Step, &Step)| match (&a.file, &b.file) {
            (Some(a), Some(b)) => Arc::ptr_eq(&a.0, &b.0) || a.0 == b.0,
            (a, b) => a.is_none() && b.is_none(),
        };
        if was == serde_json::to_string(&self.design).unwrap_or_default() && before.design.steps.iter().zip(&self.design.steps).all(same) {
            return;
        }
        self.bring_slots(&before.design);
        self.revs += 1;
        self.rev = self.revs;
        self.state.warning = None;
        self.push_undo(Entry::Design(Box::new(before)));
        self.changed();
    }

    /// What is copied when bodies are: also the places of a case that are empty
    /// now, or the copy would take them for pieces that were deleted.
    fn with_empty(&self, ids: &[BodyId]) -> Vec<BodyId> {
        let steps = self.design.steps.iter().filter(|s| ids.iter().any(|b| b.0 == s.id));
        let slots = steps.flat_map(|s| (0..s.outs.len()).map(move |i| (has_places(&s.op) && !s.outs[i].removed, BodyId(s.id, i as u8))));
        slots.filter(|(case, b)| ids.contains(b) || *case && self.shown.body(*b).is_none()).map(|s| s.1).collect()
    }

    /// Pieces a case does not have now go along with the ones it has, so that
    /// they fit when a setting makes them.
    fn bring_slots(&mut self, before: &Design) {
        for s in self.design.steps.iter_mut().filter(|s| has_places(&s.op)) {
            let id = s.id;
            let old = before.step(id);
            // A copy has no bodies yet, but what was copied is selected.
            let real = |i: usize| {
                let b = BodyId(id, i as u8);
                if old.is_some() { self.shown.body(b).is_some() } else { self.selection.contains(&b) }
            };
            let Some(first) = (0..s.outs.len()).find(|&i| real(i) && !s.outs[i].removed) else { continue };
            let (place, was) = (s.outs[first].place, old.and_then(|o| o.outs.get(first)).map(|o| o.place));
            if was == Some(place) {
                continue;
            }
            // One that was moved by itself keeps its place.
            for (i, o) in s.outs.iter_mut().enumerate().filter(|(i, _)| !real(*i)) {
                if was.is_none() || old.and_then(|s| s.outs.get(i)).map(|o| o.place) == was {
                    o.place = place;
                }
            }
        }
    }

    /// Named numbers can change while a sketch or a feature is open.
    fn set_parameters(&mut self, edit: impl FnOnce(&mut Design) -> Result<(), String>) {
        self.leave_sculpt();
        let mut new = self.design.clone();
        match edit(&mut new) {
            Err(e) => self.state.warning = Some(e),
            Ok(()) if self.open.is_some() => {
                self.design = new;
                self.state.warning = None;
                self.touch();
                self.reload_sketch();
            }
            Ok(()) => self.change(|d, _| *d = new),
        }
    }

    fn changed(&mut self) {
        self.design.fit_copies();
        let design = &self.design;
        self.selection.retain(|id| design.active().iter().any(|s| s.id == id.0) && design.out(*id).is_some_and(|o| !o.removed));
        (self.hot_face, self.spread, self.hot_spot) = (None, None, None);
        self.state.check = None;
        self.spots.clear();
        self.check_sign();
        self.check_mechanism();
        self.check_track();
        // The case that was open went with undo.
        if self.case_step().is_none() && let Some(c) = self.casing.take() {
            self.camera = c.camera;
        }
        if self.head_step().is_none() && let Some(h) = self.heading.take() {
            self.camera = h.camera;
        }
        self.forget_marks();
        self.check_blocks();
        self.unlit = true;
        self.job(Job::Evaluate { rev: self.rev, design: self.tried() });
        // Movements show at once, without waiting for the rebuild.
        if !self.holding {
            self.refresh();
        }
    }

    /// Finishes everything that is open, except for one mode.
    fn only(&mut self, mode: &str) {
        self.leave_sculpt();
        self.finish_open();
        self.close_modes(mode);
    }
    fn close_modes(&mut self, but: &str) {
        let all: [(&str, fn(&mut Self)); 11] = [
            ("sign", Self::close_sign), ("mechanism", Self::close_mechanism), ("track", Self::close_track), ("keys", Self::close_keys), ("case", Self::close_case),
            ("head", Self::close_head), ("map", Self::close_map), ("molecule", Self::close_molecule), ("blocks", Self::close_blocks), ("light", Self::close_light), ("scad", Self::close_scad),
        ];
        all.into_iter().filter(|m| m.0 != but).for_each(|m| m.1(self));
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot { design: self.design.clone(), selection: self.selection.clone(), rev: self.rev, request: None }
    }

    fn push_undo(&mut self, entry: Entry) {
        let Some(entry) = self.bundle(entry) else { return };
        self.redo.clear();
        self.undo.push(entry);
        let mut sculpts = HashSet::new();
        let (mut results, mut bytes) = (HashSet::new(), 0);
        let mut keep = 0;
        for e in self.undo.iter().rev().take(UNDO_STEPS) {
            if let Entry::Design(s) = e {
                sculpts.extend(s.design.steps.iter().filter_map(|s| s.layer.as_ref().map(|l| Arc::as_ptr(&l.0))));
            }
            if let Entry::Design(s) = e {
                let files = s.design.steps.iter().filter(|s| s.script().is_some() || molecules::is_ours(&s.op)).filter_map(|s| s.file.as_ref());
                bytes += files.filter(|f| results.insert(Arc::as_ptr(&f.0))).map(|f| f.0.len()).sum::<usize>();
            }
            if let Entry::Mesh(m) = e {
                sculpts.insert(&**m as *const SculptMesh);
            }
            if sculpts.len() > UNDO_SCULPTS || bytes > UNDO_BYTES {
                break;
            }
            keep += 1;
        }
        let drop = self.undo.len() - keep.max(1);
        let first = self.keep_first(drop).map(|i| self.undo.remove(i));
        self.undo.drain(..drop - first.iter().len());
        self.undo.splice(..0, first);
    }

    fn step_back(&mut self, forward: bool) {
        if self.sketching.is_some() {
            return self.sketch_undo(forward);
        }
        if self.open.is_some() {
            return if forward { () } else { self.cancel_open() };
        }
        self.finish_stroke();
        self.pending = None;
        self.end_ruling();
        if let Some(Drag::Blocks { back }) = self.drag {
            self.drag = None;
            self.hand_back(back);
        }
        self.casing.iter_mut().for_each(|c| (c.next, c.put) = (vec![], None));
        let top = if forward { self.redo.last() } else { self.undo.last() };
        match top {
            None => return,
            // Leaving with nothing changed; the design step is undone below.
            Some(Entry::Design(_)) if self.live.is_some() => {
                self.live = None;
                self.redo.retain(|e| !e.is_live());
                self.refresh();
            }
            _ => {}
        }
        let entry = if forward { self.redo.pop() } else { self.undo.pop() }.expect("checked above");
        let opposite = match entry {
            Entry::Stroke(mut s) => {
                if let Some(live) = &mut self.live {
                    live.mesh.swap(&mut s);
                    live.changed = true;
                }
                Entry::Stroke(s)
            }
            Entry::Mesh(m) => Entry::Mesh(Box::new(self.replace_live(*m))),
            Entry::Design(s) => {
                let old = Snapshot { request: s.request, ..self.snapshot() };
                self.put_design(*s);
                Entry::Design(Box::new(old))
            }
        };
        if forward { self.undo.push(opposite) } else { self.redo.push(opposite) }
        self.back_to_head();
        self.state.warning = None;
        self.state.notice = None;
    }

    /// After a sculpt that was started from an open head was undone.
    fn back_to_head(&mut self) {
        self.sculpt_next = self.sculpt_next.filter(|id| self.design.step(id.0).is_some());
        if self.live.is_some() || self.sculpt_next.is_some() {
            return;
        }
        let Some((step, camera)) = self.after_sculpt.take() else { return };
        self.state.busy = None;
        if self.design.active().iter().any(|s| s.id == step && s.alive()) {
            self.open_head(Some(step));
            self.heading.iter_mut().for_each(|h| h.camera = camera.clone());
        } else {
            self.camera = camera;
        }
    }

    fn put_design(&mut self, s: Snapshot) {
        // Never reuse a step's number, or old results could come back under it.
        let next = self.design.next.max(s.design.next);
        (self.design, self.selection, self.rev) = (s.design, s.selection, s.rev);
        self.design.next = next;
        self.scad_stepped();
        self.changed();
    }

    fn replace_design(&mut self, design: Design, path: Option<PathBuf>) {
        self.forget_requests();
        self.live = None;
        self.pieces.clear();
        self.sculpt_next = None;
        self.after_sculpt = None;
        self.open = None;
        self.sketching = None;
        self.aim = None;
        self.signing = None;
        self.moving = None;
        self.tracking = None;
        self.keying = None;
        self.casing = None;
        self.heading = None;
        self.mapping = None;
        self.molecules = None;
        self.blocking = None;
        self.lighting = None;
        self.scripting = None;
        self.scripts.forget();
        self.begin_next = None;
        self.drag = None;
        self.pending = None;
        self.cut = None;
        // New designs go on with the same printer.
        let filaments = std::mem::take(&mut self.design.filaments);
        self.design = design;
        if self.design.steps.is_empty() && self.design.filaments.is_empty() {
            self.design.filaments = filaments;
        }
        self.section = None;
        self.spots.clear();
        self.selection.clear();
        self.undo.clear();
        self.redo.clear();
        (self.plane, self.plane_step) = (Placement::default(), None);
        self.family += 1;
        self.shown = Evaluated::default();
        self.state.path = path;
        self.state.mode = Mode::Select;
        self.state.warning = None;
        self.state.notice = None;
        self.revs += 1;
        self.rev = self.revs;
        self.saved_rev = self.rev;
        self.remove_recovery();
        self.changed();
    }

    // ---- Files and recovery ----

    fn recovery(&self) -> PathBuf {
        self.folder.join("Recovery.ekcad")
    }
    /// Remembers which file the recovery copy belongs to.
    fn recovery_note(&self) -> PathBuf {
        self.folder.join("Recovery.json")
    }

    fn remove_recovery(&mut self) {
        self.recovery_rev = self.rev;
        let _ = std::fs::remove_file(self.recovery());
        let _ = std::fs::remove_file(self.recovery_note());
    }

    /// The design as it would be if the user stopped sculpting now.
    fn current(&self) -> Design {
        let mut d = self.design.clone();
        if let Some(live) = self.live.as_ref().filter(|l| l.changed) {
            self.commit(&mut d, live.id, Arc::new(live.mesh.clone()));
        }
        self.with_open(d)
    }

    /// Differs from every design version while there is unfinished sculpting.
    fn current_rev(&self) -> u64 {
        if self.live.as_ref().is_some_and(|l| l.changed) { u64::MAX } else { self.rev }
    }

    fn autosave(&mut self) {
        if self.recovering || self.drag.is_some() || self.last_autosave.elapsed() < AUTOSAVE {
            return;
        }
        let sculpting = self.live.as_ref().is_some_and(|l| l.changed);
        let due = self.live.as_ref().is_some_and(|l| l.changed && l.saved.elapsed() > SCULPT_AUTOSAVE);
        if !(due || !sculpting && self.rev != self.recovery_rev && self.rev != self.saved_rev) {
            return;
        }
        self.recovering = true;
        self.last_autosave = Instant::now();
        let design = self.current();
        if let Some(l) = &mut self.live {
            l.saved = Instant::now();
        }
        let _ = std::fs::write(self.recovery_note(), serde_json::to_string(&self.state.path).unwrap_or_default());
        self.job(Job::Save { path: self.recovery(), design, what: Saving::Recovery { rev: self.rev } });
    }

    fn save_before_quitting(&mut self) {
        // Let a copy that is being written finish first.
        let end = Instant::now() + Duration::from_secs(5);
        while self.recovering && Instant::now() < end {
            if let Ok(c @ Command::Done(_)) = self.inbox.recv_timeout(Duration::from_millis(100)) {
                self.handle(c);
            }
        }
        self.finish_stroke();
        let sculpting = self.live.as_ref().is_some_and(|l| l.changed);
        if sculpting || self.rev != self.saved_rev && self.rev != self.recovery_rev {
            let _ = std::fs::write(self.recovery_note(), serde_json::to_string(&self.state.path).unwrap_or_default());
            // Without finished shapes: they are rebuilt on the next start.
            let _ = ekcad_core::file::save(&self.recovery(), &self.current(), &HashMap::new());
        }
    }

    fn list_library(&mut self) {
        let mut names: Vec<String> = std::fs::read_dir(self.folder.join("Parts"))
            .into_iter()
            .flatten()
            .filter_map(|f| f.ok()?.path().file_name()?.to_str()?.strip_suffix(".ekcad").map(String::from))
            .collect();
        names.sort_by_key(|n| n.to_lowercase());
        self.state.library = names;
        self.list_presets();
    }

    fn part_path(&self, name: &str) -> Option<PathBuf> {
        let ok = !name.is_empty() && !name.starts_with('.') && !name.contains(['/', ':']) && name.len() < 100;
        ok.then(|| self.folder.join("Parts").join(format!("{name}.ekcad")))
    }

    fn save_part(&mut self, name: String) {
        let Some(path) = self.part_path(name.trim()) else {
            self.state.warning = Some("Choose another name. It cannot be empty, start with a dot, or contain / or :.".into());
            return;
        };
        if path.exists() {
            self.state.warning = Some(format!("Your library already has a part called {}. Choose another name.", name.trim()));
            return;
        }
        let Some(b) = self.selected_box(&self.plane) else { return };
        // Store it standing on the origin, so it lands neatly wherever it is dropped.
        let home = Placement::at(DVec3::new(-b[0][1], -b[1][1], -b[2][0])).then(&self.plane.inverse());
        let all = self.with_empty(&self.selection);
        let mut part = self.design.extract(&all);
        for id in &all {
            let place = home.then(&outer(&self.design, *id));
            if let Some(o) = part.out_mut(*id) {
                o.place = place.then(&o.place);
            }
        }
        self.state.busy = Some("Saving part".into());
        self.job(Job::Save { path, design: part, what: Saving::Part });
    }

    fn done(&mut self, done: Done) {
        let Some(done) = self.worked(done) else { return };
        match done {
            Done::Evaluated { rev, result } => {
                if rev != self.rev {
                    return;
                }
                self.shown = result;
                self.shown_rev = rev;
                // A part from the library comes with the empty places of its case.
                let empty = |b: &BodyId| self.shown.body(*b).is_none() && self.design.step(b.0).is_some_and(|s| has_places(&s.op));
                self.selection.retain(|b| !empty(b));
                if std::mem::take(&mut self.holding) && self.drag.is_none() {
                    self.pending = None;
                }
                self.refresh();
                if let Some(id) = self.sculpt_next.take() {
                    self.open_sculpt(id);
                }
                if let Some((kind, color)) = self.begin_next.take() {
                    self.begin(&kind, color);
                }
                self.follow_bodies();
                self.mark_sign();
                self.track_made();
                self.keys_made();
                self.case_made();
                self.head_made();
                self.map_made();
                self.molecule_made();
                self.blocks_made();
                self.light_made();
                self.scad_made();
            }
            Done::Stopped { rev } => {
                if self.shown_rev != rev && rev == self.rev && self.keep_old_scad(rev) {
                    self.state.busy = None;
                    self.state.notice = Some("Stopped. The shape from before stays.".into());
                } else if rev == self.rev && self.shown_rev != rev && self.tried_rev == rev {
                    // Nothing in the design has changed, so there is nothing to undo.
                    self.state.busy = None;
                    if self.drop_suggestion() {
                        self.state.notice = Some("Stopped. The suggestion was taken back.".into());
                    }
                } else if rev == self.rev && self.shown_rev != rev {
                    self.sculpt_next = None;
                    self.begin_next = None;
                    self.holding = false;
                    self.pending = None;
                    self.state.busy = None;
                    if self.open.is_some() && self.sketching.is_none() {
                        self.cancel_open();
                    } else if self.sketching.is_none() && matches!(self.undo.last(), Some(Entry::Design(_))) {
                        self.step_back(false);
                    }
                    self.back_to_head();
                    self.state.notice = Some("Stopped. The last change was taken back.".into());
                }
            }
            Done::Checked(result) => {
                self.state.busy = None;
                match result {
                    Ok(list) => self.state.check = Some(list),
                    Err(e) => self.failed(e),
                }
            }
            Done::Brought { path, result, .. } => {
                self.state.busy = None;
                match result {
                    Ok(b) => self.brought(&path, b),
                    Err(e) => self.failed(e),
                }
            }
            Done::Saved { path, what: Saving::Recovery { rev }, result } => {
                self.recovering = false;
                if self.saved_rev == self.rev && !self.live.as_ref().is_some_and(|l| l.changed) {
                    // Saved properly, or replaced, in the meantime.
                    self.remove_recovery();
                } else if let Err(e) = result {
                    self.state.warning = Some(format!("The recovery copy failed. Save your design. {e}"));
                } else {
                    self.recovery_rev = rev;
                }
                let _ = path;
            }
            Done::Saved { path, what: Saving::Design { rev }, result } => {
                self.state.busy = None;
                match result {
                    Ok(()) => {
                        self.state.notice = Some(format!("Saved {}", file_name(&path)));
                        self.state.path = Some(path);
                        if rev == self.current_rev() && rev == self.rev {
                            self.saved_rev = rev;
                            self.remove_recovery();
                        }
                    }
                    Err(e) => self.state.warning = Some(e),
                }
            }
            Done::Saved { path, what: Saving::Part, result } => {
                self.state.busy = None;
                self.list_library();
                match result {
                    Ok(()) => self.state.notice = Some(format!("Added {} to your parts", file_name(&path).trim_end_matches(".ekcad"))),
                    Err(e) => self.state.warning = Some(e),
                }
            }
            Done::Loaded { path, why, result } => {
                self.state.busy = None;
                match (result, why) {
                    (Ok(d), Loading::Design) => {
                        self.replace_design(d, Some(path));
                        self.camera = Camera::default();
                    }
                    (Ok(d), Loading::Recovery) => {
                        let note = std::fs::read_to_string(self.recovery_note()).unwrap_or_default();
                        // Keep the copy until the work has really been saved.
                        let (design, path) = (d, serde_json::from_str(&note).unwrap_or_default());
                        self.forget_requests();
                        (self.undo, self.redo) = (vec![], vec![]);
                        self.design = design;
                        self.state.path = path;
                        self.revs += 1;
                        self.rev = self.revs;
                        self.recovery_rev = self.rev;
                        self.state.notice = Some("Your unsaved work was brought back.".into());
                        self.changed();
                    }
                    (Ok(d), Loading::Part(place)) => {
                        self.finish_open();
                        let (used, mut told) = (self.colors_shown(), None);
                        self.change(|design, s| {
                        *s = design.insert(&d);
                        told = lighting::carry_inks(design, &d, s, used);
                        for id in s {
                            if let Some(o) = design.out_mut(*id) {
                                o.place = place.then(&o.place);
                            }
                        }
                        });
                        if told.is_some() {
                            self.state.notice = told;
                        }
                    }
                    (Err(e), Loading::Recovery) => {
                        // Set it aside rather than overwrite it with the next copy.
                        let _ = std::fs::rename(&path, self.folder.join("Recovery damaged.ekcad"));
                        self.state.warning = Some(format!("Your unsaved work could not be brought back. {e}"));
                    }
                    (Err(e), _) => self.state.warning = Some(e),
                }
            }
            Done::Imported { path, picture, why, result } => {
                self.state.busy = None;
                let added = result.and_then(|import| {
                    let notes = import.notes.join(" ");
                    match why {
                        Importing::Sketch => self.drawing_read(&import)?,
                        Importing::Sign { art } => self.artwork_read(&path, picture, import, art)?,
                    }
                    Ok(notes)
                });
                match added {
                    Ok(notes) => self.state.notice = Some(notes).filter(|n| !n.is_empty()),
                    Err(e) => self.state.warning = Some(e),
                }
            }
            Done::Exported(result) => {
                self.state.busy = None;
                match result {
                    Ok(m) => (self.state.notice, self.state.warning) = (Some(m), None),
                    Err(e) => self.failed(e),
                }
            }
            Done::Remeshed(result) => {
                self.state.busy = None;
                match (result, self.live.take()) {
                    (Ok(mesh), Some(live)) => {
                        let (id, triangles) = (live.id, self.triangles);
                        self.undo.retain(|e| !e.is_live());
                        let mut new = self.design.clone();
                        self.commit(&mut new, id, mesh.clone());
                        if let Some(Op::Sculpt { triangles: t, .. }) = new.step_mut(id.0).map(|s| &mut s.op) {
                            *t = triangles;
                        }
                        self.change(|d, _| *d = new);
                        self.sculpt_next = Some(id);
                    }
                    (Err(e), live) => {
                        self.live = live;
                        self.failed(e);
                    }
                    _ => {}
                }
            }
        }
    }

    // ---- Edits to the selection ----

    fn item(&self, id: BodyId) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    fn combine_of(&self, id: BodyId) -> Option<Combine> {
        match self.design.step(id.0)?.op {
            Op::Combine { kind, .. } => Some(kind),
            _ => None,
        }
    }

    fn toggle(&mut self, id: BodyId) {
        if let Some(at) = self.selection.iter().position(|s| *s == id) {
            self.selection.remove(at);
        } else if self.design.out(id).is_some_and(|o| !o.removed) {
            self.selection.push(id);
        }
    }

    /// Selected bodies that are not locked.
    fn movable(&mut self) -> Vec<BodyId> {
        let free: Vec<_> = self.selection.iter().copied().filter(|id| self.design.out(*id).is_some_and(|o| !o.locked)).collect();
        if free.len() < self.selection.len() {
            self.state.warning = Some("Locked bodies stay as they are. Unlock them first.".into());
        }
        free
    }

    fn transform(&mut self, by: Placement) {
        let ids = self.movable();
        if !ids.is_empty() && by != Placement::default() {
            self.change(|d, _| moved(d, &ids, &by));
        }
    }

    fn stretch(&mut self, by: [f64; 3], anchor: DVec3) {
        let [id] = self.selection[..] else { return };
        let Some(place) = self.item(id).map(|i| i.place) else { return };
        if !self.movable().is_empty() {
            self.change(|d, s| stretched(d, s, id, &place, by, anchor));
        }
    }

    fn set_color(&mut self, color: u8) {
        self.paint = color;
        let ids = self.movable();
        if ids.is_empty() {
            return;
        }
        // Sculpted bodies carry their colours in the mesh.
        let painted: Vec<_> = ids
            .iter()
            .filter_map(|&id| match &self.item(id)?.part.geom {
                Geom::Sculpt(m) => {
                    let mut m = (**m).clone();
                    m.colors.fill(painted(rgba(color)));
                    Some((id, Arc::new(m)))
                }
                _ => None,
            })
            .collect();
        let mut new = self.design.clone();
        for (id, mesh) in painted {
            self.commit(&mut new, id, mesh);
        }
        for id in ids {
            if let Some(o) = new.out_mut(id) {
                o.color = Some(color);
                o.faces.clear();
            }
        }
        self.change(|d, _| *d = new);
    }

    fn color_face(&mut self, id: BodyId, face: u32) {
        let Some(item) = self.item(id) else { return };
        if self.design.out(id).is_some_and(|o| o.locked) {
            self.state.warning = Some("Locked bodies stay as they are. Unlock them first.".into());
            return;
        }
        let (mark, color) = (FaceRef::new(&item.part.faces, face), self.paint);
        self.change(|d, _| {
            if let Some(o) = d.out_mut(id) {
                o.faces.retain(|(f, _)| f.index != face || f.count != mark.count);
                o.faces.push((mark, color));
            }
        });
    }

    /// Where something dropped at a point of the view lands on the work plane.
    fn landing(&self, at: Vec2) -> Placement {
        let up = self.plane.rot * DVec3::Z;
        let (eye, ray) = self.ray(at);
        let hit = meet(eye, ray, self.plane.pos, up).unwrap_or(self.plane.pos);
        let mut p = self.plane.inverse().point(hit);
        let step = if self.state.grid > 0.0 { self.state.grid } else { 0.001 };
        p = (p / step).round() * step;
        Placement { pos: self.plane.point(DVec3::new(p.x, p.y, 0.0)), ..self.plane }
    }

    fn add(&mut self, what: What, at: Option<Vec2>, color: u8) {
        self.ghost = None;
        let place = match at {
            Some(at) => self.landing(at),
            None => {
                // The first free spot in a row along the work plane.
                let taken: Vec<_> = self.items.iter().filter(|i| !i.used).map(|i| self.box_in(&self.plane, i)).collect();
                let mut x = 0.0;
                while x < 500.0 && taken.iter().any(|b| b[0][0] < x + 14.0 && b[0][2] > x - 14.0 && b[1][0] < 14.0 && b[1][2] > -14.0) {
                    x += 5.0;
                }
                Placement { pos: self.plane.point(DVec3::X * x), ..self.plane }
            }
        };
        match what {
            What::Shape(kind) => self.change(|d, s| {
                // It is there to cut something away.
                let out = Out { place, color: Some(color), hole: kind == Kind::ScrewHole, ..Default::default() };
                *s = vec![BodyId(d.add(Op::Shape { shape: Shape::new(kind) }, vec![out]), 0)];
            }),
            What::Pair(kind) => self.change(|d, s| {
                // Two colors tell them apart.
                let outs = [color, if color == 3 { 5 } else { 3 }].map(|c| Out { place, color: Some(c), ..Default::default() });
                let step = d.add(Op::Pair { pair: Pair::new(kind) }, outs.into());
                *s = vec![BodyId(step, 0), BodyId(step, 1)];
            }),
            What::Object(maker) => self.add_object(&maker, place, color),
            What::Part(name) => match self.part_path(&name) {
                Some(path) => self.job(Job::Load { path, why: Loading::Part(place) }),
                None => self.state.warning = Some(format!("There is no part called {name}.")),
            },
        }
    }

    fn set_pair(&mut self, step: StepId, new: Pair, gesture: u64) {
        let put = |d: &mut Design| {
            if let Some(Op::Pair { pair }) = d.step_mut(step).map(|s| &mut s.op) {
                *pair = new;
            }
        };
        if gesture != 0 && self.gesture == (gesture, self.rev) {
            put(&mut self.design);
            self.state.warning = None;
            self.touch();
        } else {
            self.change(|d, _| put(d));
        }
        self.gesture = (gesture, self.rev);
    }

    // ---- Sculpting ----

    fn start_sculpt(&mut self, triangles: usize) {
        self.after_sculpt = None;
        self.triangles = triangles.clamp(1_000, 5_000_000);
        let [id] = self.selection[..] else {
            self.state.warning = Some("Select one body to sculpt.".into());
            return;
        };
        if self.design.out(id).is_some_and(|o| o.locked) {
            self.state.warning = Some("This body is locked. Unlock it first.".into());
            return;
        }
        if matches!(self.design.step(id.0).map(|s| &s.op), Some(Op::Sculpt { .. })) {
            if self.shown_rev == self.rev { self.open_sculpt(id) } else { self.sculpt_next = Some(id) }
            return;
        }
        if self.design.user_of(id).is_some() {
            self.state.warning = Some("This body is part of another one. Sculpt that one, or ungroup it first.".into());
            return;
        }
        let triangles = self.triangles;
        let hole = self.design.out(id).is_some_and(|o| o.hole);
        self.change(|d, s| {
            let op = Op::Sculpt { input: id, triangles, revision: 0, source: 0, paused: false };
            *s = vec![BodyId(d.add(op, vec![Out { hole, ..Default::default() }]), 0)];
        });
        self.sculpt_next = self.selection.first().copied();
        self.state.busy = Some("Preparing to sculpt".into());
    }

    fn open_sculpt(&mut self, id: BodyId) {
        self.state.busy = None;
        let Some(item) = self.item(id) else { return };
        let Geom::Sculpt(mesh) = &item.part.geom else { return };
        let mut mesh = (**mesh).clone();
        let from = match self.design.step(id.0).map(|s| &s.op) {
            Some(Op::Sculpt { input, .. }) => self.shown.body(*input).map(|b| b.part.clone()).filter(|p| p.keep.is_some()),
            _ => None,
        };
        if let Some(keep) = from.as_ref().and_then(|p| p.keep.as_ref()) {
            mesh = mesh.guarded(keep);
        }
        mesh.take_dirty();
        let drawn = self.gpu.model(&mesh.gpu_vertices(0..mesh.positions.len()), mesh.tris.as_flattened());
        let place = item.place;
        let base = match self.design.step(id.0).map(|s| &s.op) {
            Some(Op::Sculpt { input, .. }) => self.shown.body(*input).and_then(|b| b.part.trimesh().ok()).map(|m| m.bounds()),
            _ => None,
        };
        let middle = base.unwrap_or_else(|| mesh.bounds()).center();
        self.live = Some(Live { id, mesh, drawn, place, changed: false, saved: Instant::now(), middle, base: from });
        self.selection = vec![id];
        self.state.mode = Mode::Select;
    }

    /// Stores a sculpted mesh in the design.
    fn commit(&self, design: &mut Design, id: BodyId, mesh: Arc<SculptMesh>) {
        let Some(step) = design.step_mut(id.0) else { return };
        let Op::Sculpt { input, revision, source, paused, .. } = &mut step.op else { return };
        let Some(input) = self.shown.body(*input) else { return };
        let now = source_of(input);
        if !*paused || *source == 0 {
            // The one from before the original changed can be brought back.
            if *source != 0 && *source != now {
                step.before = step.layer.take();
            }
            *source = now;
        }
        *revision += 1;
        // What is fixed follows from the original, and only counts while a brush is at work.
        let mesh = if mesh.guard.is_none() { mesh } else {
            let mut plain = (*mesh).clone();
            plain.guard = None;
            Arc::new(plain)
        };
        step.layer = Some(Layer(mesh));
    }

    fn leave_sculpt(&mut self) {
        self.sculpt_next = None;
        self.after_sculpt = None;
        self.finish_stroke();
        let Some(live) = self.live.take() else { return };
        // From here on, undo treats the whole session as one step.
        self.undo.retain(|e| !e.is_live());
        self.redo.retain(|e| !e.is_live());
        self.cursor = None;
        if live.changed {
            let mut new = self.design.clone();
            self.commit(&mut new, live.id, Arc::new(live.mesh));
            self.change(|d, _| *d = new);
        }
    }

    fn remesh(&mut self, triangles: usize, reduce: bool) {
        self.finish_stroke();
        let Some(live) = &self.live else { return };
        if self.state.busy.is_none() {
            self.triangles = triangles.clamp(1_000, 5_000_000);
            self.state.busy = Some(if reduce { "Reducing" } else { "Remeshing" }.into());
            self.job(Job::Remesh { mesh: live.mesh.clone(), triangles: self.triangles, reduce, base: live.base.clone() });
        }
    }

    /// Where the brush is repeated, in the coordinates of the mesh.
    fn symmetry(&self) -> Option<Symmetry> {
        let live = self.live.as_ref()?;
        let Repeat { mirror, turns, axis, ref center } = self.repeat;
        if mirror == [false; 3] && turns < 2 {
            return None;
        }
        let back = live.place.inverse();
        let own = |p: Placement| (back.point(p.pos).as_vec3(), (back.rot * p.rot).as_quat());
        let (center, rot) = match self.named_plane(center).and_then(|on| self.plane_of(&on)) {
            Some(p) => own(p),
            None if center == "origin" => own(Placement::default()),
            None => (live.middle, glam::Quat::IDENTITY),
        };
        Some(Symmetry { center, rot, mirror, turns, axis })
    }

    fn images(&self) -> Vec<Image> {
        self.symmetry().map_or(vec![Image::SAME], |s| s.images())
    }

    /// Shows where the brush is mirrored and turned.
    fn draw_symmetry(&self, f: &mut Frame) {
        let (Some(live), Some(s)) = (&self.live, self.symmetry()) else { return };
        let half = live.mesh.bounds().size().max_element() * 0.7;
        let at = |p: Vec3| live.place.point((s.center + s.rot * p).as_dvec3()).as_vec3();
        const EDGE: Rgba = [232, 120, 200, 255];
        for k in (0..3).filter(|k| s.mirror[*k]) {
            let corner = |u: f32, v: f32| {
                let mut p = Vec3::ZERO;
                (p[(k + 1) % 3], p[(k + 2) % 3]) = (u * half, v * half);
                at(p)
            };
            let c = [corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)];
            for i in [0, 1, 2, 0, 2, 3] {
                f.sheets.push(GpuVertex { position: c[i], normal: Vec3::Z, color: [232, 120, 200, 26] });
            }
            (0..4).for_each(|i| line(&mut f.lines, c[i], c[(i + 1) % 4], EDGE));
        }
        if s.turns > 1 {
            let mut d = Vec3::ZERO;
            d[s.axis] = half * 1.2;
            line(&mut f.top_lines, at(-d), at(d), EDGE);
        }
    }

    fn apply(&mut self, hit: Hit, smooth: bool, pressure: f32) {
        let mut brush = self.brush;
        if smooth {
            brush.tool = Tool::Smooth;
        }
        // A mouse reports 0.5 while pressed; a pen reports its real pressure.
        brush.strength = (brush.strength * pressure * 2.0).min(1.0);
        let images = self.images();
        if let Some(live) = &mut self.live {
            brush.radius /= live.place.scale as f32;
            dab_all(&mut live.mesh, &brush, hit.point, hit.normal, &images);
            if self.detail && !matches!(brush.tool, Tool::Paint | Tool::Mask) {
                self.stroked.extend(images.iter().map(|i| i.point(hit.point)));
            }
        }
    }

    fn finish_stroke(&mut self) {
        self.drag = None;
        if let Some(live) = &mut self.live
            && let Some(step) = live.mesh.end_stroke()
        {
            live.changed = true;
            let entry = self.add_detail(step);
            self.push_undo(entry);
        }
        self.stroked.clear();
    }

    // ---- Pointer ----

    fn view_size(&self) -> Vec2 {
        self.gpu.area().size.as_vec2() / self.scale
    }

    fn ray(&self, at: Vec2) -> (DVec3, DVec3) {
        (self.camera.eye().as_dvec3(), self.camera.ray(at, self.view_size()).as_dvec3())
    }

    /// The sculpted surface under the pointer, in the mesh's own coordinates.
    fn hit(&self, at: Vec2) -> Option<Hit> {
        let live = self.live.as_ref()?;
        let (eye, ray) = self.cut_ray(at)?;
        let back = live.place.inverse();
        live.mesh.raycast(back.point(eye).as_vec3(), (back.rot * ray).as_vec3())
    }

    /// The nearest visible body under the pointer: id, place in the scene, normal, face.
    fn pick(&self, at: Vec2) -> Option<(BodyId, DVec3, DVec3, Option<u32>)> {
        let (id, point, normal, tri) = self.pick_all(at)?;
        Some((id, point, normal, self.item(id)?.part.tri_face.get(tri as usize).copied()))
    }

    /// The same with the triangle: id, triangle, place in the scene.
    fn pick_tri(&self, at: Vec2) -> Option<(BodyId, u32, DVec3)> {
        self.pick_all(at).map(|h| (h.0, h.3, h.1))
    }

    fn pick_all(&self, at: Vec2) -> Option<(BodyId, DVec3, DVec3, u32)> {
        let (eye, ray) = self.cut_ray(at)?;
        self.items
            .iter()
            .filter(|i| self.is_drawn(i))
            .filter_map(|i| {
                let back = i.place.inverse();
                let (d, n, tri) = i.part.hit(back.point(eye).as_vec3(), (back.rot * ray).as_vec3())?;
                let far = d as f64 * i.place.scale;
                Some((far, (i.id, eye + ray * far, i.place.rot * n.as_dvec3(), tri)))
            })
            .filter(|h| !self.is_cut(h.1.1))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|h| h.1)
    }

    /// Members of a group are only drawn while they are selected.
    fn is_drawn(&self, i: &Item) -> bool {
        if let Some(step) = self.signing.as_ref().and_then(|s| s.step) {
            return i.id.0 == step;
        }
        if let Some(step) = self.tracking.as_ref().and_then(|t| t.step) {
            return i.id.0 == step;
        }
        if let Some(mine) = self.in_case(i.id.0) {
            return mine;
        }
        if let Some(step) = self.head_step().or(self.after_sculpt.as_ref().map(|a| a.0)) {
            return self.of_head(step, i.id);
        }
        if let Some(step) = self.keys_step().or(self.light_step()).or(self.scad_step()).or(self.map_step()).or(self.molecule_step()).or(self.blocks_step()) {
            return i.id.0 == step;
        }
        // Beside a map or blocks that are only begun, nothing else belongs.
        if self.mapping.is_some() || self.blocking.is_some() {
            return false;
        }
        // An open mechanism draws its parts itself.
        if let Some(m) = &self.moving {
            return m.step.is_none() && !i.hidden && !i.used;
        }
        !i.hidden && (!i.used || self.selection.contains(&i.id))
    }

    fn point(&mut self, phase: Phase, at: Vec2, button: u8, shift: bool, alt: bool, pressure: f32) {
        let moved = at - self.pointer;
        self.pointer = at;
        if self.live.is_none() && self.state.mode == Mode::Measure && phase == Phase::Down && button == 0 {
            if !self.measure(at, shift) {
                self.drag = Some(Drag::Orbit { click: !shift });
            }
            return;
        }
        if self.sketching.is_some() && self.drag.is_none() && self.sketch_point(phase, at, button) {
            return;
        }
        match phase {
            Phase::Leave => {
                (self.cursor, self.hot, self.hot_face, self.aim) = (None, None, None, None);
                self.hot_spot = None;
                self.spread = None;
                self.leave_blocks();
            }
            Phase::Hover => self.hover(at),
            Phase::Down => {
                self.finish_stroke();
                (self.pending, self.way) = (None, None);
                self.hover(at);
                self.drag = if button == 1 || button == 2 && shift {
                    Some(Drag::Pan)
                } else if button != 0 {
                    Some(Drag::Orbit { click: false })
                } else if self.live.is_some() {
                    self.press_sculpt(at, shift, alt, pressure)
                } else if self.signing.is_some() {
                    self.press_sign(at, shift)
                } else if self.moving.is_some() {
                    self.press_mechanism(at, shift)
                } else if self.tracking.is_some() {
                    self.press_track(at, shift)
                } else if self.keying.is_some() {
                    self.press_keys(at, shift)
                } else if self.heading.is_some() {
                    self.press_head(at)
                } else if self.blocking.is_some() {
                    self.press_blocks(at, alt)
                } else if self.casing.is_some() || self.mapping.is_some() || self.molecules.is_some() || self.lighting.is_some() || self.scripting.is_some() {
                    Some(Drag::Orbit { click: false })
                } else if self.shaping() {
                    self.press_feature(at)
                } else {
                    self.press(at, shift)
                };
            }
            Phase::Move => match self.drag.take() {
                Some(Drag::Orbit { click }) => {
                    if moved != Vec2::ZERO {
                        self.unfollow();
                    }
                    self.camera.orbit(moved);
                    self.drag = Some(Drag::Orbit { click: click && moved.length() < 1.0 });
                }
                Some(Drag::Pan) => {
                    self.unfollow();
                    self.camera.target -= self.camera.slide(moved, self.view_size().y, self.camera.reach());
                    self.drag = Some(Drag::Pan);
                }
                Some(Drag::Grab { grab, start, depth }) => {
                    let offset = self.camera.slide(at - start, self.view_size().y, depth);
                    if let Some(l) = &mut self.live {
                        let back = l.place.inverse();
                        grab.drag(&mut l.mesh, (back.rot * offset.as_dvec3() * back.scale).as_vec3());
                    }
                    self.cursor = self.hit(at);
                    self.drag = Some(Drag::Grab { grab, start, depth });
                }
                Some(Drag::Stroke { mut last }) => {
                    // Even spacing along the path, however fast the pointer moves.
                    let place = self.live.as_ref().map(|l| l.place).unwrap_or_default();
                    let point = self.cursor.map_or(self.camera.target, |h| place.point(h.point.as_dvec3()).as_vec3());
                    let spacing = (self.brush.radius * 0.15 / self.camera.mm_per_point(point, self.view_size())).max(1.0);
                    let count = ((at - last).length() / spacing) as usize;
                    let step = (at - last).normalize_or_zero() * spacing;
                    for _ in 0..count.min(200) {
                        last += step;
                        self.cursor = self.hit(last);
                        if let Some(hit) = self.cursor {
                            self.apply(hit, shift, pressure);
                        }
                    }
                    self.drag = Some(Drag::Stroke { last });
                }
                Some(Drag::Shift { from, start, moved }) => {
                    let moved = moved || (at - start).length() > 3.0;
                    if moved {
                        self.slide(from, at, shift);
                    }
                    self.drag = Some(Drag::Shift { from, start, moved });
                }
                Some(Drag::Pull { handle, held, from, start }) => {
                    if (at - start).length() > 1.0 {
                        self.pull(handle, held, from, at, shift);
                    }
                    self.drag = Some(Drag::Pull { handle, held, from, start });
                }
                Some(Drag::Arrow { foot, up, shift, start }) => {
                    if (at - start).length() > 1.0 {
                        self.pull_arrow(foot, up, shift, at);
                    }
                    self.drag = Some(Drag::Arrow { foot, up, shift, start });
                }
                Some(Drag::Raise { foot, up, shift, start, gesture }) => {
                    if (at - start).length() > 1.0 {
                        self.raise_sign(foot, up, shift, start, at, gesture);
                    }
                    self.drag = Some(Drag::Raise { foot, up, shift, start, gesture });
                }
                Some(Drag::Thick { plane, foot, up, shift, start, gesture }) => {
                    if (at - start).length() > 1.0 {
                        self.drag_thickness(plane, foot, up, shift, at, gesture);
                    }
                    self.drag = Some(Drag::Thick { plane, foot, up, shift, start, gesture });
                }
                Some(Drag::Order { plane, foot, up, from, start, gesture }) => {
                    if (at - start).length() > 3.0 {
                        self.drag_order(plane, foot, up, from, at, gesture);
                    }
                    self.drag = Some(Drag::Order { plane, foot, up, from, start, gesture });
                }
                Some(Drag::Track { held, start, moved, gesture }) => {
                    let moved = moved || (at - start).length() > 3.0;
                    if moved {
                        self.drag_track(&held, at, shift, gesture);
                    }
                    self.drag = Some(Drag::Track { held, start, moved, gesture });
                }
                Some(Drag::Blocks { back }) => {
                    self.drag_blocks(at, shift);
                    self.drag = Some(Drag::Blocks { back });
                }
                Some(Drag::Mark { mark, start, moved }) => {
                    let moved = moved || (at - start).length() > 2.0;
                    if moved {
                        self.drag_mark(mark, at);
                    }
                    self.drag = Some(Drag::Mark { mark, start, moved });
                }
                None => self.hover(at),
            },
            Phase::Up => {
                if let Some(Drag::Raise { start, .. }) = self.drag
                    && (at - start).length() <= 1.0
                {
                    // A click on the arrow is meant for what is under it.
                    self.pick_sign(at);
                }
                if let Some(Drag::Order { plane, start, .. }) = self.drag
                    && (at - start).length() <= 3.0
                {
                    self.pick_next_plane(at, plane);
                }
                if let Some(Drag::Track { held, moved: true, gesture, .. }) = &self.drag {
                    let (held, gesture) = (held.clone(), *gesture);
                    self.drop_piece(&held, gesture);
                }
                if let Some(Drag::Blocks { back }) = self.drag {
                    self.drag = None;
                    self.drop_blocks(at, back);
                }
                if matches!(self.drag, Some(Drag::Mark { .. })) {
                    self.drag = None;
                    self.drop_mark();
                }
                if matches!(self.drag, Some(Drag::Orbit { click: true })) {
                    if let Some(s) = &mut self.signing {
                        s.clear();
                    } else if self.moving.is_some() {
                        self.mech_with(MechEdit::Pick { parts: vec![], plane: None, extend: false }, 0);
                    } else if self.tracking.is_some() {
                        self.clear_track_pick();
                    } else if self.heading.is_some() {
                        self.click_head(at);
                    } else if self.state.mode == Mode::Measure {
                        self.spots.clear();
                    } else {
                        self.selection.clear();
                    }
                    self.mark_sign();
                }
                self.finish_stroke();
                self.guides.clear();
                let way = self.way.take();
                match self.pending.take() {
                    Some(_) if self.ruler && way.is_some() => way.into_iter().for_each(|w| self.rule(w)),
                    Some(Pending::Move(by)) => self.transform(by),
                    Some(p @ Pending::Stretch(by, anchor)) => {
                        let before = self.rev;
                        self.holding = true;
                        self.stretch(by, anchor);
                        self.holding = self.rev != before;
                        self.pending = Some(p).filter(|_| self.holding);
                    }
                    None => {}
                }
                self.hover(at);
            }
        }
    }

    fn press_sculpt(&mut self, at: Vec2, shift: bool, alt: bool, pressure: f32) -> Option<Drag> {
        let Some(hit) = self.cursor.filter(|_| self.state.busy.is_none()) else { return Some(Drag::Orbit { click: false }) };
        self.brush.invert = alt;
        if self.touch != Touch::Brush {
            self.touch_sculpt(hit, shift);
            return None;
        }
        let mut brush = self.brush;
        let images = self.images();
        let live = self.live.as_mut()?;
        brush.radius /= live.place.scale as f32;
        live.mesh.begin_stroke();
        if brush.tool == Tool::Grab && !shift {
            let depth = hit.distance * live.place.scale as f32;
            if self.detail {
                self.stroked.extend(images.iter().map(|i| i.point(hit.point)));
            }
            return Some(Drag::Grab { grab: Grab::all(&live.mesh, &brush, hit.point, &images), start: at, depth });
        }
        self.apply(hit, shift, pressure);
        Some(Drag::Stroke { last: at })
    }

    fn press(&mut self, at: Vec2, shift: bool) -> Option<Drag> {
        if let Some(handle) = self.hot {
            self.collect_targets();
            let held = if let Handle::Side(axis, dir) = handle { Some(self.hold(axis, dir)?) } else { None };
            let from = self.reading(handle, held, at)?;
            return Some(Drag::Pull { handle, held, from, start: at });
        }
        let Some((id, point, normal, face)) = self.pick(at).or(self.hot_plane.map(|_| (BodyId(0, 0), DVec3::ZERO, DVec3::Z, None))) else { return Some(Drag::Orbit { click: !shift }) };
        match (self.state.mode, face) {
            (Mode::Select, _) => {
                if shift {
                    self.toggle(id);
                    return None;
                }
                if !self.selection.contains(&id) {
                    self.selection = vec![id];
                }
                self.collect_targets();
                let locked = self.selection.iter().any(|id| self.design.out(*id).is_some_and(|o| o.locked));
                (!locked).then_some(Drag::Shift { from: point, start: at, moved: false })
            }
            (Mode::Face, Some(face)) => {
                self.color_face(id, face);
                None
            }
            (Mode::Plane | Mode::Sketch, _) if self.hot_plane.is_some() => {
                let step = self.hot_plane.take()?;
                if self.state.mode == Mode::Plane {
                    self.use_plane(step);
                    self.state.mode = Mode::Select;
                } else {
                    self.edit(Command::StartSketch { on: format!("plane:{step}") });
                }
                None
            }
            (Mode::Plane | Mode::Sketch, None) if self.item(id).is_some_and(|i| !i.part.is_solid() && !(i.used && self.state.mode == Mode::Sketch)) => {
                self.find_spread(at);
                let Some((normal, on)) = self.spread_on() else {
                    self.state.warning = Some("No face could be made here. Try a place beside it.".into());
                    return None;
                };
                let On::Face { last, .. } = &on else { return None };
                if self.state.mode == Mode::Plane {
                    self.plane_at_face(point, normal);
                } else {
                    let last = *last;
                    self.start_sketch(on, last);
                }
                None
            }
            (Mode::Plane, Some(face)) if self.item(id).is_some_and(|i| i.part.faces[face as usize].flat) => {
                self.plane_at_face(point, normal);
                None
            }
            (Mode::Sketch, Some(face)) if self.item(id).is_some_and(|i| i.part.faces[face as usize].flat && !i.used) => {
                let i = self.item(id)?;
                let mark = FaceRef::new(&i.part.faces, face);
                let right = i.place.rot.inverse() * level(normal);
                let plane = plane_on(&i.part, &mark, right, &i.place)?;
                self.start_sketch(On::Face { body: id, face: mark, right, last: plane }, plane);
                None
            }
            (Mode::Sketch, _) => {
                self.state.warning = Some("Pick a flat face, or one of the planes on the left.".into());
                None
            }
            (Mode::Face, None) => {
                self.state.warning = Some("Only solid bodies have faces. Use Paint in Sculpt mode for meshes.".into());
                None
            }
            (Mode::Measure, _) => None,
            (Mode::Plane, _) => {
                self.state.warning = Some("Pick a flat face for the work plane.".into());
                None
            }
        }
    }

    /// Works on a face from now on.
    fn plane_at_face(&mut self, point: DVec3, normal: DVec3) {
        // Keep the plane's sides parallel to the bed where possible.
        let x = level(normal);
        let rot = DQuat::from_mat3(&glam::DMat3::from_cols(x, normal.cross(x), normal)).normalize();
        // Line the grid up with the bed's, near the clicked point.
        let on = normal * point.dot(normal);
        let near = rot.inverse() * (point - on);
        let near = DVec3::new((near.x / 5.0).round() * 5.0, (near.y / 5.0).round() * 5.0, 0.0);
        (self.plane, self.plane_step) = (Placement { pos: on + rot * near, rot, scale: 1.0 }, None);
        self.state.mode = Mode::Select;
        (self.hot_face, self.spread) = (None, None);
    }

    fn hover(&mut self, at: Vec2) {
        let layout = matches!(self.open_op(), Some(Op::Plane { .. } | Op::Copies { .. } | Op::Voronoi { .. }));
        let projecting = self.sketching.as_ref().is_some_and(|s| s.projects());
        if self.live.is_some() || !projecting && (self.sketching.is_some() || !layout && !matches!(self.state.mode, Mode::Plane | Mode::Sketch | Mode::Measure)) {
            self.spread = None;
        }
        self.cursor = self.hit(at);
        self.hot = None;
        self.hot_face = None;
        self.hot_plane = None;
        self.hot_spot = None;
        if self.live.is_some() || self.sketching.is_some() {
            return;
        }
        if self.signing.is_some() {
            return self.hover_sign(at);
        }
        if self.moving.is_some() {
            return self.hover_mechanism(at);
        }
        if self.tracking.is_some() {
            return self.hover_track(at);
        }
        if self.blocking.is_some() {
            return self.hover_blocks(at);
        }
        if self.heading.is_some() {
            return self.hover_mark(at);
        }
        if self.keying.is_some() || self.casing.is_some() || self.mapping.is_some() || self.molecules.is_some() || self.lighting.is_some() || self.scripting.is_some() {
            return;
        }
        if self.open.is_some() {
            return self.hover_feature(at);
        }
        match self.state.mode {
            Mode::Select => {
                if let Some(a) = self.around() {
                    self.hot = handles::pick(&a, &self.plane, &self.camera, at, self.view_size());
                }
            }
            Mode::Measure => self.hot_spot = self.find_at(at),
            mode => {
                let body = self.pick(at);
                let eye = self.camera.eye().as_dvec3();
                let far = body.map_or(f64::MAX, |b| b.1.distance(eye));
                self.hot_plane = self.plane_at(at, 0).filter(|p| mode != Mode::Face && p.0 < far).map(|p| p.1);
                if self.hot_plane.is_none() {
                    self.hot_face = body.and_then(|(id, .., f)| Some((id, f?)));
                }
                if matches!(mode, Mode::Plane | Mode::Sketch) {
                    // What a later step has used cannot be drawn on.
                    let used = mode == Mode::Sketch && body.is_some_and(|b| self.item(b.0).is_none_or(|i| i.used));
                    if self.hot_plane.is_some() || self.hot_face.is_some() || used {
                        self.spread = None;
                    } else {
                        self.find_spread(at);
                    }
                }
            }
        }
    }

    /// The low, middle and high marks of a body, measured in a frame.
    fn box_in(&self, frame: &Placement, i: &Item) -> handles::Marks {
        marks(&if *frame == Placement::default() {
            i.bounds
        } else {
            world_bounds(&Placed { part: i.part.clone(), place: frame.inverse().then(&i.place) })
        })
    }

    fn selected_box(&self, frame: &Placement) -> Option<handles::Marks> {
        self.selection
            .iter()
            .filter_map(|id| Some(self.box_in(frame, self.item(*id)?)))
            .reduce(|a, b| {
                std::array::from_fn(|k| {
                    let (lo, hi) = (a[k][0].min(b[k][0]), a[k][2].max(b[k][2]));
                    [lo, (lo + hi) / 2.0, hi]
                })
            })
    }

    fn collect_targets(&mut self) {
        self.targets = self
            .items
            .iter()
            .filter(|i| !i.used && !i.hidden && !self.selection.contains(&i.id))
            .map(|i| self.box_in(&self.plane, i))
            .collect();
        self.targets.extend(self.plane_marks());
        self.targets.extend(self.shape_marks());
    }

    fn around(&self) -> Option<Around> {
        if self.selection.iter().any(|id| self.design.out(*id).is_some_and(|o| o.locked || o.hidden)) {
            return None;
        }
        let b = self.selected_box(&self.plane)?;
        let (low, high) = (DVec3::from(b.map(|k| k[0])), DVec3::from(b.map(|k| k[2])));
        let middle = self.ruled_middle().map_or((low + high) / 2.0, |p| self.plane.inverse().point(p));
        let half = (high - middle).max(middle - low);
        let own = match self.selection[..] {
            [id] => self.item(id).map(|i| (i.part.bounds, i.place)),
            _ => None,
        };
        let upright = match self.selection[..] {
            [id] => matches!(self.design.step(id.0).map(|s| &s.op), Some(Op::Shape { shape }) if matches!(shape.kind, Kind::Thread | Kind::ScrewHole)),
            _ => false,
        };
        Some(Around { own, upright, center: self.plane.point(middle).as_vec3(), top: (high.z - middle.z) as f32, radius: half.length() as f32 })
    }

    /// How close, in millimetres, counts as "nearly touching" on screen.
    fn reach(&self, near: DVec3) -> f64 {
        self.camera.mm_per_point(near.as_vec3(), self.view_size()) as f64 * 6.0
    }

    fn guide(&mut self, axis: usize, at: f64, moved: &handles::Marks) {
        let other = 1 - axis.min(1);
        let point = |v: f64| {
            let mut p = DVec3::new(moved[0][1], moved[1][1], moved[2][0]);
            p[axis] = at;
            p[other] = v;
            self.plane.point(p).as_vec3()
        };
        let (a, b) = (point(moved[other][0] - 60.0), point(moved[other][2] + 60.0));
        line(&mut self.guides, a, b, ORANGE);
    }

    /// Dragging the selection over the work plane.
    fn slide(&mut self, from: DVec3, at: Vec2, straight: bool) {
        let (eye, ray) = self.ray(at);
        let Some(to) = meet(eye, ray, from, self.plane.rot * DVec3::Z) else { return };
        let Some(b) = self.selected_box(&self.plane) else { return };
        let mut by = self.plane.rot.inverse() * (to - from);
        if straight {
            let minor = if by.x.abs() > by.y.abs() { 1 } else { 0 };
            by[minor] = 0.0;
        }
        let reach = self.reach(from);
        self.guides.clear();
        // With the ruler it is the distance that comes in whole steps.
        let so_far = self.moved_so_far();
        let mut lines = [None; 2];
        for k in 0..2 {
            if !straight || by[k] != 0.0 {
                let others: Vec<_> = self.targets.iter().map(|t| t[k]).collect();
                (by[k], lines[k]) = snap(&b[k], by[k], &others, reach, so_far.map_or(b[k][1], |s| s[k]), self.state.grid);
                by[k] = home(by[k], so_far.map(|s| s[k]).filter(|_| lines[k].is_none()), reach);
            }
        }
        by.z = 0.0;
        let moved = std::array::from_fn(|k| b[k].map(|v| v + by[k]));
        for (k, at) in lines.iter().enumerate() {
            if let Some(at) = at {
                self.guide(k, *at, &moved);
            }
        }
        self.way = Some(Way::Shift(by));
        self.pending = Some(Pending::Move(Placement::at(self.plane.rot * by)));
    }

    /// Turns the pointer position into a distance or an angle for a handle.
    fn reading(&self, handle: Handle, held: Option<Held>, at: Vec2) -> Option<f64> {
        let a = self.around()?;
        let (eye, ray) = self.ray(at);
        let along = |p: DVec3, dir: DVec3| {
            // The point of the handle's line that is closest to the pointer's ray.
            let n = ray.cross(dir).cross(ray);
            (n.dot(dir).abs() > 1e-6).then(|| n.dot(eye - p) / n.dot(dir))
        };
        match handle {
            Handle::Lift => along(a.center.as_dvec3(), self.plane.rot * DVec3::Z),
            Handle::Side(..) => held.and_then(|h| along(h.point, h.dir)),
            Handle::Turn(axis) => {
                let axes = DVec3::AXES.map(|d| self.plane.rot * d);
                let k = axis as usize;
                let p = meet(eye, ray, a.center.as_dvec3(), axes[k])? - a.center.as_dvec3();
                Some(p.dot(axes[(k + 2) % 3]).atan2(p.dot(axes[(k + 1) % 3])))
            }
        }
    }

    fn pull(&mut self, handle: Handle, held: Option<Held>, from: f64, at: Vec2, fine: bool) {
        // `around` still describes the start of the drag; only `pending` changes.
        let (Some(now), Some(a), Some(b)) = (self.reading(handle, held, at), self.around(), self.selected_box(&self.plane)) else {
            return;
        };
        let by = now - from;
        let reach = self.reach(a.center.as_dvec3());
        self.guides.clear();
        let way;
        self.pending = Some(match handle {
            Handle::Lift => {
                let mut others: Vec<_> = self.targets.iter().map(|t| t[2]).collect();
                others.push([0.0; 3]);
                let so_far = self.moved_so_far().map(|s| s.z);
                let (by, line) = snap(&b[2], by, &others, reach, so_far.unwrap_or(b[2][0]), self.state.grid);
                let by = home(by, so_far.filter(|_| line.is_none()), reach);
                way = Way::Shift(DVec3::Z * by);
                Pending::Move(Placement::at(self.plane.rot * (DVec3::Z * by)))
            }
            Handle::Turn(axis) => {
                let step = if fine { 1f64 } else { 15.0 }.to_radians();
                let so_far = if self.ruler { self.turned_so_far(axis) } else { 0.0 };
                let angle = ((so_far + by) / step).round() * step - so_far;
                way = Way::Turn(axis, angle);
                let turn = DQuat::from_axis_angle(self.plane.rot * DVec3::AXES[axis as usize], angle);
                Pending::Move(turn_about(a.center.as_dvec3(), turn))
            }
            Handle::Side(axis, dir) => {
                let (Some((own, place)), &[id], Some(held)) = (a.own, &self.selection[..], held) else { return };
                let k = axis as usize;
                let size = own.size()[k] as f64 * place.scale;
                let tidy = |v: f64| if self.state.grid > 0.0 { (v / self.state.grid).round() * self.state.grid } else { v };
                let mut new = tidy(held.size + by);
                // The side can line up with other bodies and with planes.
                let out = self.plane.rot.inverse() * held.dir;
                if let Some(j) = (0..3).find(|j| out[*j].abs() > 0.99999) {
                    let side = self.plane.inverse().point(held.point)[j];
                    let mut others: Vec<_> = self.targets.iter().map(|t| t[j]).collect();
                    if j == 2 {
                        others.push([0.0; 3]);
                    }
                    let (moved, line) = snap(&[side; 3], by * out[j], &others, reach, side, 0.0);
                    if let Some(at) = line {
                        new = held.size + moved * out[j];
                        if j < 2 {
                            self.guide(j, at, &b);
                        }
                    }
                }
                let new = new.max(self.state.grid.max(0.1));
                way = Way::Side { axis, dir, size: new, even: fine };
                let anchor = side_point(&own, axis, -dir).as_dvec3();
                // Shift keeps the proportions.
                let by = factors(&self.design, id, k, new / size, fine);
                Pending::Stretch(by, anchor)
            }
        });
        self.way = Some(way);
    }

    /// The user moved the view, so it no longer adjusts itself.
    fn unfollow(&mut self) {
        self.signing.iter_mut().for_each(|s| s.follow = false);
        self.moving.iter_mut().for_each(|s| s.follow = false);
        self.tracking.iter_mut().for_each(|s| s.follow = false);
        self.keying.iter_mut().for_each(|s| s.follow = false);
        self.casing.iter_mut().for_each(|s| s.follow = false);
        self.heading.iter_mut().for_each(|s| s.follow = false);
        self.mapping.iter_mut().for_each(|s| s.follow = false);
        self.molecules.iter_mut().for_each(|s| s.follow = false);
        self.blocking.iter_mut().for_each(|s| s.follow = false);
        self.lighting.iter_mut().for_each(|s| s.follow = false);
        self.scripting.iter_mut().for_each(|s| s.follow = false);
    }

    fn fit(&mut self) {
        let chosen = |i: &&Item| self.is_drawn(i) && (self.selection.is_empty() || self.selection.contains(&i.id));
        if let Some(b) = self.items.iter().filter(chosen).map(|i| i.bounds).reduce(Aabb::union) {
            self.fit_box(b);
        }
    }

    /// Only after a mode was opened is it known how much room its panels leave.
    fn fit_opened(&mut self) {
        self.head_made();
        self.map_made();
        self.molecule_made();
        if self.blocking.as_ref().is_some_and(|b| b.follow) && self.blocks_step().is_some() {
            self.fit_again();
        }
    }

    fn fit_box(&mut self, b: Aabb) {
        self.camera.fit(b.center(), b.size().length() / 2.0);
        // A narrow view shows less from side to side.
        let size = self.view_size();
        let free = size.x * (1.0 - self.camera.shift.abs());
        self.camera.distance = (self.camera.distance * (size.y / free.max(1.0)).max(1.0)).min(2000.0);
    }

    // ---- State for the interface ----

    fn publish_state(&mut self) {
        // Once for all the changes that came in together.
        if std::mem::take(&mut self.unlit) {
            self.light_up();
        }
        let settled = self.shown_rev == self.rev;
        let new = State {
            sculpting: self.live.is_some(),
            guarded: self.live.as_ref().is_some_and(|l| l.base.is_some()),
            progress: self.progress(),
            filaments: ekcad_core::color::complete(&self.design.filaments),
            paint: self.paint,
            masked: self.live.as_ref().is_some_and(|l| l.mesh.has_mask()),
            section: self.section_state(),
            measured: self.measured(),
            ruler: self.ruler_state(),
            surface: self.surface(),
            has_meshes: self.has_meshes(),
            triangles: self.live.as_ref().map_or(0, |l| l.mesh.tris.len()),
            busy: self.state.busy.clone().or_else(|| (!settled).then(|| "Rebuilding".into())).or_else(|| self.scripts.busy()),
            can_undo: self.sketching.as_ref().map_or(self.open.is_some() || !self.undo.is_empty(), |s| s.can_undo().0),
            can_redo: self.sketching.as_ref().map_or(self.open.is_none() && !self.redo.is_empty(), |s| s.can_undo().1),
            sketch: self.sketch_state(),
            sign: self.sign_state(),
            flat: self.flat(),
            mechanism: self.mech_state(),
            track: self.track_state(),
            keys: self.key_state(),
            case: self.case_state(),
            head: self.head_state(),
            map: self.map_state(),
            molecule: self.molecule_state(),
            blocks: self.block_state(),
            atlas: crate::fetch::Atlas(Some(self.atlas.clone())),
            light: self.light_state(),
            lit: self.lit(),
            scad: self.scad_state(),
            running: self.scripts.is_running(),
            family: self.family,
            code: self.code(),
            bench: self.bench.clone(),
            ai: self.ai_state(),
            feature: self.feature_state(),
            sketches: self.sketch_rows(),
            parameters: self.parameter_rows(),
            unsaved: self.rev != self.saved_rev || self.live.as_ref().is_some_and(|l| l.changed),
            custom_plane: self.plane != Placement::default(),
            plane: self.plane_step,
            planes: self.plane_rows(),
            can_paste: self.clip.is_some(),
            bodies: self
                .design
                .active()
                .iter()
                .filter(|s| s.alive())
                .flat_map(|s| (0..s.outs.len()).map(|i| BodyId(s.id, i as u8)))
                .filter(|id| self.design.user_of(*id).is_none())
                .filter_map(|id| self.row(id))
                .collect(),
            steps: self.step_rows(),
            rollback: self.design.rollback,
            selection: self.selection.iter().map(|b| (b.0, b.1)).collect(),
            details: self.details(),
            ..self.state.clone()
        };
        if self.published.as_ref() != Some(&new) {
            (self.publish)(&new);
            self.published = Some(new);
        }
    }

    fn row(&self, id: BodyId) -> Option<Row> {
        let (step, out) = (self.design.step(id.0)?, self.design.out(id)?);
        if out.removed || !step.alive() {
            return None;
        }
        let part = self.shown.body(id).map(|b| &b.part);
        let built = matches!(step.op, Op::Case { .. } | Op::Head { .. } | Op::Map { .. }) || self.shown.bodies.iter().any(|b| b.id.0 == step.id);
        if part.is_none() && has_places(&step.op) && built {
            return None;
        }
        Some(Row {
            id: (id.0, id.1),
            name: body_name(&self.design, id),
            hole: out.hole,
            hidden: out.hidden,
            locked: out.locked,
            color: out.color.filter(|_| out.faces.is_empty()),
            solid: part.map_or(!matches!(step.op, Op::Sculpt { .. }), |p| p.is_solid()),
            // A changed body is still the same body, not a group.
            children: step.inputs().into_iter().filter(|_| step.op.passes().is_none()).filter_map(|i| self.row(i)).collect(),
        })
    }

    fn step_rows(&self) -> Vec<StepRow> {
        let active = self.design.active().len();
        let rows = self.design.steps.iter().enumerate().map(|(i, s)| StepRow {
            id: s.id,
            kind: match &s.op {
                Op::Shape { shape } if shape.kind == Kind::ScrewHole => "screwHole".into(),
                Op::Shape { shape } => shape.kind.name().to_lowercase(),
                Op::Combine { kind: Combine::Group, .. } => "group".into(),
                Op::Combine { kind: Combine::Subtract, .. } => "subtract".into(),
                Op::Combine { kind: Combine::Intersect, .. } => "intersect".into(),
                Op::Split { .. } => "split".into(),
                Op::Sculpt { .. } => "sculpt".into(),
                Op::Object { object } => format!("object-{}", object.maker),
                op => kind_of(op).into(),
            },
            name: match &s.op {
                Op::Split { input, .. } | Op::Pieces { input } => format!("Split {}", body_name(&self.design, *input)),
                Op::Sketch { .. } | Op::Voronoi { .. } => sketch_name(&self.design, s.id),
                Op::Plane { name, .. } => name.clone(),
                Op::Copies { input, .. } => format!("{} of {}", planes::copies_name(&s.op), body_name(&self.design, *input)),
                op @ (Op::Feature { .. } | Op::Edges { .. } | Op::Shell { .. } | Op::Stretch { .. }) => {
                    use ekcad_core::feature::Join;
                    let kind = kind_of(op);
                    let more = match op {
                        Op::Feature { join: Join::Add, .. } => ", add",
                        Op::Feature { join: Join::Cut, .. } => ", cut",
                        Op::Feature { join: Join::Intersect, .. } => ", overlap",
                        _ => "",
                    };
                    format!("{}{}{more}", kind[..1].to_uppercase(), &kind[1..])
                }
                // Its bodies have names of their own.
                Op::Mechanism { .. } => "Mechanism".into(),
                Op::Track { .. } => "Track".into(),
                Op::Object { object } if object.maker != ekcad_core::molecule::MAKER => object.name().into(),
                Op::Keys { keys } => keys.name.clone(),
                Op::Case { case } => case.name.clone(),
                Op::Head { head } => head.name.clone(),
                Op::Map { map } => map.name.clone(),
                Op::Blocks { blocks } => blocks.name.clone(),
                Op::Pair { pair } => match pair.kind {
                    PairKind::Bevel => "Bevel gears",
                    PairKind::Worm => "Worm and wheel",
                }
                .into(),
                _ => body_name(&self.design, BodyId(s.id, 0)),
            },
            suppressed: s.suppressed,
            active: i < active,
            // A step that is still being filled in is unfinished, not broken.
            problem: self.scripts.problem(s).or_else(|| self.shown.problems.get(&s.id).filter(|_| !self.unfinished(s.id)).cloned()),
            note: self.shown.notes.get(&s.id).cloned(),
            bodies: match s.op {
                // It has a place for every piece it could have.
                ref op if has_places(op) => self.shown.bodies.iter().filter(|b| b.id.0 == s.id).map(|b| (s.id, b.id.1)).collect(),
                _ => (0..s.outs.len()).filter(|&k| !s.outs[k].removed).map(|k| (s.id, k as u8)).collect(),
            },
        });
        rows.collect()
    }

    fn details(&self) -> Option<Details> {
        let b = self.selected_box(&Placement::default());
        let tidy = |v: f64| (v * 1000.0).round() / 1000.0 + 0.0;
        if b.is_none() && self.shown_rev != self.rev {
            return None;
        }
        let mut d = Details { scale: 1.0, ..Default::default() };
        if let Some(b) = b {
            d.position = [b[0][1], b[1][1], b[2][0]].map(tidy);
            d.size = [0, 1, 2].map(|k| tidy(b[k][2] - b[k][0]));
        }
        if let Some(BodyId(step, _)) = self.selection.first().copied().filter(|f| self.selection.iter().all(|s| s.0 == f.0)) {
            match self.design.step(step).map(|s| &s.op) {
                Some(Op::Pair { pair }) => {
                    let facts = if pair.check().is_ok() { pair.facts() } else { vec![] };
                    d.pair = Some(PairState { step, pair: *pair, facts });
                }
                Some(Op::Scad { .. }) => d.made_by = Some("code".into()),
                Some(op) if lighting::is_ours(op) || molecules::is_ours(op) => d.made_by = Some(op.object().map_or("", |o| o.name()).to_lowercase()),
                Some(Op::Object { object }) => d.object = Some(self.object_state(step, object)),
                _ => {}
            }
        }
        let [id] = self.selection[..] else { return b.map(|_| d) };
        if let Some(i) = self.item(id) {
            let r = i.place.rot.to_euler(EulerRot::ZYX);
            d.rotation = [r.2, r.1, r.0].map(|a| tidy(a.to_degrees()));
            d.scale = tidy(i.place.scale);
        }
        match &self.design.step(id.0)?.op {
            Op::Shape { shape } => {
                d.fields =
                    shape.fields().iter().map(|(f, l)| (f.to_string(), l.to_string(), shape.get(f).unwrap_or(0.0))).collect();
                d.shape = Some(shape.clone());
            }
            Op::Combine { kind, .. } => d.combine = Some(*kind),
            Op::Split { cut, .. } => d.cut = Some(cut.clone()),
            Op::Sculpt { triangles, .. } => {
                d.triangles = *triangles;
                d.sculpt = self.sculpt_info(id);
            }
            Op::ByColor { depth, .. } => d.depth = Some(*depth),
            Op::Import { name, scale, .. } => d.import = Some((name.clone(), *scale)),
            Op::Kept { .. } => {}
            Op::Stretch { .. } | Op::Pair { .. } | Op::Object { .. } | Op::Scad { .. } => {}
            op => d.made_by = Some(kind_of(op).into()),
        }
        if let Some(i) = self.item(id) {
            let (v, a) = *i.drawn.amounts.get_or_init(|| (i.part.volume(), i.part.area()));
            (d.volume, d.area) = (Some(v * i.place.scale.powi(3)), Some(a * i.place.scale.powi(2)));
        }
        if d.shape.is_none()
            && let Some(i) = self.item(id)
        {
            d.own = Some(i.part.bounds.size().to_array().map(|v| tidy(v as f64 * i.place.scale)));
        }
        Some(d)
    }

    // ---- Drawing ----

    /// Rebuilds the list of things on screen from the last finished shapes and
    /// the newest placements.
    fn refresh(&mut self) {
        let mut items = Vec::new();
        let mut cache = HashMap::new();
        for b in &self.shown.bodies {
            let Some(out) = self.design.out(b.id).filter(|o| !o.removed) else { continue };
            let Some(step) = self.design.active().iter().find(|s| s.id == b.id.0 && s.alive()) else { continue };
            // A sculpt sits wherever the body it was made from sits.
            let base = match step.op {
                Op::Sculpt { input, .. } | Op::ByColor { input, .. } | Op::Pieces { input } => self.placement(input),
                Op::Copies { join: false, .. } => b.base,
                _ => step.op.passes().map_or(b.base, |input| self.placement(input)),
            };
            let place = outer(&self.design, b.id).then(&out.place).then(&base);
            let key = Arc::as_ptr(&b.part) as usize;
            let drawn = match self.cache.get(&key) {
                Some((_, d)) => d.clone(),
                None => Rc::new(self.upload(&b.part)),
            };
            cache.insert(key, (b.part.clone(), drawn.clone()));
            let bounds = match self.items.iter().find(|i| i.id == b.id && i.place == place && Arc::ptr_eq(&i.part, &b.part)) {
                Some(i) => i.bounds,
                None => world_bounds(&Placed { part: b.part.clone(), place }),
            };
            // Until the body that uses this one has been built, keep showing this one.
            let used = self.design.user_of(b.id).is_some_and(|s| self.shown.bodies.iter().any(|b| b.id.0 == s));
            items.push(Item { id: b.id, part: b.part.clone(), place, bounds, hole: out.hole, hidden: out.hidden, used, drawn });
        }
        self.items = items;
        self.cache = cache;
        self.check_spots();
        if let Some(step) = self.plane_step {
            match self.shown.planes.get(&step).filter(|_| self.design.active().iter().any(|s| s.id == step)) {
                Some(p) => self.plane = *p,
                // Still being worked out, or gone.
                None if self.shown_rev != self.rev && self.design.step(step).is_some() => {}
                None => (self.plane, self.plane_step) = (Placement::default(), None),
            }
        }
    }

    /// Where a body sits before any later step moved it.
    fn placement(&self, id: BodyId) -> Placement {
        let own = self.design.out(id).map(|o| o.place).unwrap_or_default();
        match self.design.step(id.0).map(|s| &s.op) {
            Some(Op::Sculpt { input, .. } | Op::ByColor { input, .. } | Op::Pieces { input }) => own.then(&self.placement(*input)),
            Some(Op::Copies { join: false, .. }) => own.then(&self.shown.body(id).map(|b| b.base).unwrap_or_default()),
            Some(op) => match op.passes() {
                Some(input) => own.then(&self.placement(input)),
                None => own.then(&self.shown.body(id).map(|b| b.base).unwrap_or_default()),
            },
            None => own,
        }
    }

    fn upload(&self, part: &Part) -> Drawn {
        if let Geom::Sculpt(m) = &part.geom {
            return Drawn { model: self.gpu.model(&m.gpu_vertices(0..m.positions.len()), m.tris.as_flattened()), edges: None, amounts: Default::default() };
        }
        let (lines, index) = handles::edges(part);
        Drawn {
            model: self.gpu.model(&part.vertices, part.tris.as_flattened()),
            edges: (!index.is_empty()).then(|| self.gpu.model(&lines, &index)),
            amounts: Default::default(),
        }
    }

    /// The change being dragged, as a movement of the scene.
    fn preview(&self, i: &Item) -> DAffine3 {
        match self.pending {
            Some(Pending::Move(by)) if self.selection.contains(&i.id) => by.matrix() * i.place.matrix(),
            Some(Pending::Stretch(by, anchor)) if self.selection.contains(&i.id) || self.holding && self.design.user_of(i.id).is_some_and(|s| self.selection.contains(&BodyId(s, 0))) => {
                let by = DVec3::from(by);
                i.place.matrix() * DAffine3::from_translation(anchor - anchor * by) * DAffine3::from_scale(by)
            }
            _ => i.place.matrix(),
        }
    }

    /// How everything is seen by a camera. What lies past the cut is left out.
    fn scene(&self, camera: &Camera, size: Vec2, cut: Vec4) -> Scene {
        let (right, up) = (camera.slide(Vec2::X, 1.0, 1.0), camera.slide(Vec2::NEG_Y, 1.0, 1.0));
        Scene {
            view_proj: camera.matrix(size.x / size.y),
            eye: camera.eye().extend(1.0),
            right: right.normalize().extend(0.0),
            up: up.normalize().extend(0.0),
            cut,
            keys: std::array::from_fn(|i| tone(rgba(i as u8))),
            filaments: std::array::from_fn(|i| {
                let [r, g, b] = self.design.filaments.get(i).map_or([rgba(i as u8)[0], rgba(i as u8)[1], rgba(i as u8)[2]], |f| f.color);
                tone([r, g, b, 255])
            }),
        }
    }

    /// Nothing is open and nothing special is being done, so bodies can be moved.
    fn is_plain(&self) -> bool {
        self.live.is_none()
            && self.signing.is_none()
            && self.moving.is_none()
            && self.tracking.is_none()
            && self.keying.is_none()
            && self.casing.is_none()
            && self.heading.is_none()
            && self.mapping.is_none()
            && self.molecules.is_none()
            && self.blocking.is_none()
            && self.lighting.is_none()
            && self.scripting.is_none()
            && self.open.is_none()
            && self.state.mode == Mode::Select
    }

    fn frame(&mut self) -> bool {
        if let Some(live) = &mut self.live {
            for p in live.mesh.take_dirty() {
                let verts = live.mesh.patches[p].verts.clone();
                self.gpu.write(&live.drawn, verts.start, &live.mesh.gpu_vertices(verts));
            }
        }
        let size = self.view_size();
        let cut = self.section_plane().map_or(Vec4::ZERO, |(n, w)| n.as_vec3().extend(w as f32));
        let scene = self.scene(&self.camera, size, cut);
        self.load_backdrop();
        let backdrop = self.backdrop.clone();
        let sheet = self.load_sheet();
        let models = self.moving.as_ref().map(|m| m.models.clone()).unwrap_or_default();
        let pieces = self.moving.as_ref().map(|m| m.pieces.clone()).unwrap_or_default();
        let glow = self.glow_model();
        let ruled = self.ruled();
        let mut f = Frame::default();
        if self.sketching.is_none() {
            handles::bed(&mut f.lines, self.output.bed);
        }
        if self.plane != Placement::default() && self.sketching.is_none() {
            // Lift it a hair, so it does not flicker against the face it sits on.
            let plane = Placement { pos: self.plane.point(DVec3::Z * 0.05), ..self.plane };
            handles::grid(&mut f.lines, &plane, 10, 5.0, [255, 170, 90, 230], [255, 150, 60, 110]);
        }
        for i in self.items.iter().filter(|i| self.is_drawn(i)) {
            let model = self.preview(i).as_affine3();
            let mut style = Style { model: glam::Mat4::from(model), ..Default::default() };
            if self.is_opened(i.id) {
                // Only a breath of the white, so that one sees where the colors are.
                if i.id.1 == 0 {
                    style.look.x = 0.10;
                    f.clear.push((&i.drawn.model, style));
                }
                continue;
            }
            style.model = glam::Mat4::from_translation(self.spread(i.id)) * style.model;
            if let Some(live) = self.live.as_ref().filter(|l| l.id == i.id) {
                style.look.w = 1.0;
                f.solids.push((&live.drawn, style));
                continue;
            }
            if self.selection.contains(&i.id) && self.live.is_none() && self.signing.is_none() && self.moving.is_none() && self.tracking.is_none() {
                handles::box_lines(&mut f.top_lines, &i.part.bounds, &self.preview(i), [255, 170, 90, 150]);
            }
            if matches!(i.part.geom, Geom::Sculpt(_)) {
                style.look.w = 1.0;
            }
            if let Some(e) = &i.drawn.edges {
                f.edges.push((e, style));
            }
            if i.hole || i.used || self.sketching.is_some() {
                style.look = Vec4::new(0.45, if i.hole { 1.0 } else { 0.0 }, 1.0, style.look.w);
                if i.hole {
                    style.tint = Vec4::new(0.62, 0.65, 0.72, 0.85);
                }
                f.clear.push((&i.drawn.model, style));
            } else {
                if let Some(t) = self.track_tint(i.id) {
                    style.tint = t;
                }
                if self.is_glowing(i.id) {
                    style.tint = Vec4::new(0.05, 0.05, 0.06, 0.85);
                }
                f.solids.push((&i.drawn.model, style));
            }
        }
        f.solids.extend(glow.as_ref().map(|(m, s)| (&**m, *s)));
        if let Some((id, face)) = self.hot_face {
            self.shade_face(id, face, &mut f);
        }
        if self.hot_spot.is_none() {
            self.draw_spread(&mut f);
        }
        self.draw_aim(&mut f);
        self.draw_planes(&mut f);
        self.draw_features(&mut f);
        self.draw_backdrop(backdrop.as_deref(), &mut f);
        self.draw_sheet(sheet.as_deref(), &mut f);
        self.draw_sketch(&mut f);
        self.draw_sign(&mut f);
        self.draw_mechanism(&models, &pieces, &mut f);
        self.draw_track(&mut f);
        self.draw_blocks(&mut f);
        if let Some(cut) = &self.cut {
            self.draw_cut(cut, &mut f);
        }
        if let Some(at) = self.ghost {
            let b = Aabb { min: Vec3::new(-10.0, -10.0, 0.0), max: Vec3::new(10.0, 10.0, 20.0) };
            handles::box_lines(&mut f.top_lines, &b, &self.landing(at).matrix(), ORANGE);
        }
        f.top_lines.extend(&self.guides);
        if let (Some(h), Some(live)) = (self.cursor, &self.live) {
            for i in self.images() {
                let p = live.place.point(i.point(h.point).as_dvec3()).as_vec3();
                let normal = (live.place.rot * i.direction(h.normal).as_dvec3()).as_vec3();
                handles::ring(&mut f.lines, p, normal, self.brush.radius);
            }
        }
        self.draw_symmetry(&mut f);
        ruled.iter().for_each(|r| self.draw_ruler(r, &mut f));
        self.draw_inspected(&mut f);
        self.draw_finishing(&mut f);
        // While dragging, handles would only be in the way.
        if self.is_plain()
            && self.pending.is_none()
            && let Some(a) = self.around()
        {
            handles::draw(&a, &self.plane, &self.camera, size, self.hot, &mut f.top, &mut f.top_lines);
        }
        self.gpu.draw(&scene, &f)
    }

    fn draw_cut(&self, cut: &Cut, f: &mut Frame) {
        let Some(b) = self.selected_box(&Placement::default()) else { return };
        let k = cut.axis.min(2) as usize;
        let (u, v) = ((k + 1) % 3, (k + 2) % 3);
        let corner = |s: f64, t: f64| {
            let mut p = DVec3::ZERO;
            p[k] = cut.offset;
            p[u] = b[u][1] + (b[u][2] - b[u][1] + 5.0) * s;
            p[v] = b[v][1] + (b[v][2] - b[v][1] + 5.0) * t;
            p.as_vec3()
        };
        let c = [corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)];
        for i in [0, 1, 2, 0, 2, 3] {
            f.sheets.push(GpuVertex { position: c[i], normal: Vec3::Z, color: [255, 150, 60, 80] });
        }
        (0..4).for_each(|i| line(&mut f.top_lines, c[i], c[(i + 1) % 4], ORANGE));
    }

    /// Sculpts and draws on a scratch copy, and reports how long frames take.
    fn speed_test(&mut self) {
        self.finish_stroke();
        let Some(live) = &mut self.live else {
            self.state.warning = Some("Start sculpting first.".into());
            return;
        };
        let kept = live.mesh.clone();
        // Always the same brush, so results can be compared.
        let chosen =
            std::mem::replace(&mut self.brush, Brush::default());
        let repeat = std::mem::replace(&mut self.repeat, Repeat { mirror: [false; 3], turns: 1, axis: 2, center: "middle".into() });
        let size = self.view_size();
        let center = self.item(self.selection[0]).map_or(Vec3::ZERO, |i| i.bounds.center());
        let middle = self.camera.project(center, size).unwrap_or(size / 2.0);
        let mut work = Vec::new();
        let start = Instant::now();
        const FRAMES: usize = 240;
        for i in 0..FRAMES {
            let t = Instant::now();
            let a = i as f32 * 0.05;
            if let Some(hit) = self.hit(middle + size * 0.04 * Vec2::new(a.cos(), a.sin())) {
                self.cursor = Some(hit);
                self.apply(hit, false, 0.5);
            }
            self.gpu.wait();
            self.frame();
            self.gpu.wait();
            work.push(t.elapsed().as_secs_f64() * 1e3);
        }
        let fps = FRAMES as f64 / start.elapsed().as_secs_f64();
        work.sort_by(f64::total_cmp);
        self.brush = chosen;
        self.repeat = repeat;
        if let Some(live) = &mut self.live {
            // Every patch of the kept copy counts as new, so all of it is sent again.
            live.mesh = kept;
        }
        self.state.warning = None;
        self.state.notice = Some(format!(
            "{fps:.0} frames per second while sculpting {:.2} million triangles. Typical frame {:.1} ms, slowest 1% {:.1} ms.",
            self.live.as_ref().map_or(0, |l| l.mesh.tris.len()) as f64 / 1e6,
            work[FRAMES / 2],
            work[FRAMES * 99 / 100],
        ));
    }
}

/// These have a place for every piece they could have. A picture may do without
/// one of its colors.
fn has_places(op: &Op) -> bool {
    matches!(op, Op::Case { .. } | Op::Head { .. } | Op::Map { .. }) || matches!(op, Op::Object { object } if object.is_lit())
}

fn tone(c: Rgba) -> Vec4 {
    Vec4::new(c[0] as f32, c[1] as f32, c[2] as f32, 255.0) / 255.0
}

/// How the bodies a later step made are placed, seen from a body it used.
fn outer(design: &Design, id: BodyId) -> Placement {
    match design.user_of(id) {
        Some(step) => {
            let user = BodyId(step, 0);
            outer(design, user).then(&design.out(user).map(|o| o.place).unwrap_or_default())
        }
        None => Placement::default(),
    }
}

/// Where a ray meets a plane.
fn meet(eye: DVec3, ray: DVec3, on: DVec3, normal: DVec3) -> Option<DVec3> {
    let slope = ray.dot(normal);
    let t = (on - eye).dot(normal) / slope;
    (slope.abs() > 1e-4 && t > 0.0).then(|| eye + ray * t)
}

/// Back to where it was, if it is nearly there again.
fn home(by: f64, so_far: Option<f64>, reach: f64) -> f64 {
    so_far.filter(|s| *s != 0.0 && (s + by).abs() < reach).map_or(by, |s| -s)
}

fn turn_about(center: DVec3, turn: DQuat) -> Placement {
    Placement { pos: center - turn * center, rot: turn, scale: 1.0 }
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}
