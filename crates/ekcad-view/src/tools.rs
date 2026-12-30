//! What an AI app can ask EKCAD to do. The comments here are what it reads, so
//! they say everything that is needed to use a tool well.

use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde::Deserialize;
use serde_json::{Map, Value};

/// Told to an AI app once, when it connects.
pub const ABOUT: &str = "\
EKCAD is a CAD app for 3D-printable toys and models that runs on this computer. These tools work on the design that is open in its window, and the person sees every change happen.

How to work:
1. Call start_request once for each thing the person asks for, with a few words that say what it is. Everything after it belongs to that request, and the person can take all of it back with one click. Taking back an older request also takes back everything that came after it.
2. Look before you change something: get_design lists what is there, get_details tells more about some of it.
3. Build, then check your work with take_picture from a few sides, and with check_print before you say that something can be printed.

Units are millimetres and degrees. x goes to the right, y to the back, z up, and the print bed is the plane z = 0. The position of a body is the middle of its footprint in x and y and its lowest point in z. Bodies have ids such as b12, or b12.3 if a step makes several. s12 stands for the whole step and all its bodies. The number of a step never changes and is never used again. In a set of keycaps or a case, something new can get the number of something that was removed.

Every size can also be a formula in quotes, such as \"wall * 2\", with the named numbers of the design. It stays linked in the sizes of sketches, in make_solid, finish_body, copy_bodies (mirror, row, circle) and the settings of objects. The sizes of add_shapes, and places, angles, scales and cuts, are worked out once and do not follow. A sketch with make_solid is the way to something that follows. Ready-made objects (list_objects) are better than building the same thing from shapes, because they stay adjustable. For keyboards there are keycaps and keyboard_case.

A change that would break something is taken back as a whole, and the answer says why. Saving, exporting and deleting ask the person in EKCAD first, so those calls can take a while.";

/// A number, or a formula in quotes such as "wall * 2" or "1 in / 8". A unit belongs to the number right before it.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Amount {
    Number(f64),
    Formula(String),
}

/// One id such as "b12", or a list of them. "s12" stands for all bodies of step 12.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Ids {
    One(String),
    Many(Vec<String>),
}

/// The name of a filament such as "Red", or its number. get_design lists them.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Paint {
    Number(u8),
    Name(String),
}

/// What is left out stays as it is, or is 0 for something new.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Xyz {
    pub x: Option<Amount>,
    pub y: Option<Amount>,
    pub z: Option<Amount>,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    X,
    Y,
    Z,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Nothing {}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StartRequest {
    /// What the person asked for, in a few words, such as "Keycap set with a case".
    pub what: String,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetDetails {
    /// Bodies or steps.
    pub ids: Ids,
    /// Also list the faces and edges of solids with their numbers, for draw_sketch, finish_body and measure.
    #[serde(default)]
    pub faces_and_edges: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum From {
    Front,
    Back,
    Left,
    Right,
    Top,
    Bottom,
    FrontLeft,
    FrontRight,
    BackLeft,
    BackRight,
    /// From below, at an angle.
    Below,
}

/// Cuts the picture open to look inside. Nothing in the design changes.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CutOpen {
    /// The cut is across this axis.
    pub axis: Axis,
    /// Where on that axis. The middle if left out.
    pub at: Option<f64>,
    /// Keep the other half.
    #[serde(default)]
    pub other_side: bool,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TakePicture {
    /// The side to look from. front, back, left, right, top and bottom have no perspective. front_right if left out.
    pub from: Option<From>,
    /// Instead of a side: degrees around the design. 0 looks from the right, -90 from the front.
    pub around: Option<f64>,
    /// Goes with around: degrees above the bed, from -90 to 90.
    pub above: Option<f64>,
    /// Show only these bodies.
    pub only: Option<Ids>,
    /// Get close to these bodies, with everything else still there.
    pub close_to: Option<Ids>,
    pub cut_open: Option<CutOpen>,
    /// In pixels, up to 1600. 1000 if left out.
    pub width: Option<u32>,
    /// In pixels, up to 1600. 750 if left out.
    pub height: Option<u32>,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum HeadSide {
    Front,
    Side,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CompareHead {
    /// The step of the head, such as "s3". Needed only if there are several.
    pub head: Option<String>,
    /// Both if left out.
    pub side: Option<HeadSide>,
}

/// Places on the reference pictures by the name of the mark, each as [share of the width from the left, share of the height from the top], from 0 to 1. compare_head lists the names.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HeadMarks {
    pub front: Option<std::collections::BTreeMap<String, [f64; 2]>>,
    pub side: Option<std::collections::BTreeMap<String, [f64; 2]>>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SuggestHead {
    /// The step of the head, such as "s3". Needed only if there are several.
    pub head: Option<String>,
    /// Where you see the marks on the pictures. Proportions follow from them more exactly than from guessed settings.
    pub marks: Option<HeadMarks>,
    /// Settings by their key, on top of what follows from the marks. get_details of the head lists them.
    #[serde(default)]
    pub settings: Map<String, Value>,
    /// One or two plain sentences for the person: what you saw in the picture and changed.
    pub why: String,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListObjects {
    /// The key of one object, "keycaps" or "keyboardCase", to see all its settings and presets. Leave it out for the list.
    pub kind: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ShapeKind {
    Box,
    Cylinder,
    Sphere,
    Cone,
    Torus,
    Wedge,
    Pyramid,
    Prism,
    Tube,
    Text,
    /// A rod with a standard metric thread.
    Thread,
    /// Room for a metric screw. It is a hole already: combine it with a body to cut it out. Without a z it goes down from the bed. To go down from the top of a body, z is the height of that top minus the height of the screw hole.
    ScrewHole,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewShape {
    pub kind: ShapeKind,
    /// Its dimensions by name. box, wedge, pyramid: width, depth, height. cylinder, sphere: width is the diameter. For the others, list_objects with this kind tells the names. What is left out is 20 mm or so.
    #[serde(default)]
    pub size: Map<String, Value>,
    /// For text: the letters. For a screw_hole: "countersunk", "counterbore", "tight" or nothing.
    pub text: Option<String>,
    /// For text. "Arial Bold" and "Impact" print well.
    pub font: Option<String>,
    /// The middle of its footprint, and its lowest point. The middle of the bed if left out.
    pub position: Option<Xyz>,
    /// Turned around its own middle, in degrees.
    pub rotation: Option<Xyz>,
    pub color: Option<Paint>,
    pub name: Option<String>,
    /// It cuts out of other bodies when it is combined with them.
    pub hole: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddShapes {
    /// Up to 60 at once.
    pub shapes: Vec<NewShape>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddObject {
    /// The key of the object, from list_objects.
    pub kind: String,
    /// The name of a ready-made preset to start from.
    pub preset: Option<String>,
    /// Settings by key, as list_objects gives them. A picture is the full path of a PNG or JPG.
    #[serde(default)]
    pub settings: Map<String, Value>,
    pub position: Option<Xyz>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangeSettings {
    /// A body or a step. get_details lists what can be set, for shapes, objects, keycaps, cases, and steps such as extrude, round or row.
    pub id: String,
    pub preset: Option<String>,
    #[serde(default)]
    pub settings: Map<String, Value>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangeBodies {
    pub ids: Ids,
    /// For one body.
    pub name: Option<String>,
    pub color: Option<Paint>,
    /// Color only this face of one body, by its number from get_details.
    pub face: Option<u32>,
    /// A hole cuts out of other bodies when it is combined with them.
    pub hole: Option<bool>,
    pub hidden: Option<bool>,
    pub locked: Option<bool>,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    /// The low side: left, front or bottom.
    Low,
    Middle,
    /// The high side: right, back or top.
    High,
}

/// Lines several bodies up with each other.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Align {
    pub axis: Axis,
    pub to: Edge,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlaceBodies {
    /// Several bodies are moved together, as one.
    pub ids: Ids,
    /// For one body: its size, before it is turned. What is left out stays. Round shapes and text keep their proportions.
    pub size: Option<Xyz>,
    /// For one body: its scale, where 1 is as it was made.
    pub scale: Option<Amount>,
    /// For one body: its angles from now on, in degrees.
    pub rotation: Option<Xyz>,
    /// Turn it by this much, in degrees, around the middle of all these bodies.
    pub turn_by: Option<Xyz>,
    /// Line these bodies up with each other, before they are moved.
    pub align: Option<Align>,
    /// The new middle of the footprint, and the new lowest point.
    pub position: Option<Xyz>,
    pub move_by: Option<Xyz>,
    /// Let it stand on the bed.
    #[serde(default)]
    pub on_bed: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum CopyHow {
    /// Separate copies that can be changed on their own.
    Copy,
    /// One mirrored copy that follows the original.
    Mirror,
    /// Rows and columns that follow the original.
    Row,
    /// Around an upright axis, following the original.
    Circle,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Flat {
    /// Seen from above. x goes right, y to the back, and out is up.
    Bed,
    /// Upright, seen from the front. x goes right, y up, and out is to the front (-y).
    Front,
    /// Upright, seen from the right. x goes to the back, y up, and out is to the right (+x).
    Side,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CopyBodies {
    /// mirror, row and circle take one body. Combine several first.
    pub ids: Ids,
    pub how: CopyHow,
    /// For copy: how far each copy is from the one before.
    pub by: Option<Xyz>,
    /// For copy: how many copies. For row and circle: how many there are in the end, with the original.
    pub count: Option<Amount>,
    /// For row: from one to the next along x.
    pub gap: Option<Amount>,
    /// For row: how many rows along y.
    pub count_y: Option<Amount>,
    /// For row: from one row to the next.
    pub gap_y: Option<Amount>,
    /// For mirror: the plane to mirror across. side if left out, which swaps left and right.
    pub across: Option<Flat>,
    /// For mirror: how far that plane is from 0. For side that is an x.
    pub offset: Option<Amount>,
    /// For circle: the x of the axis.
    pub x: Option<Amount>,
    /// For circle: the y of the axis.
    pub y: Option<Amount>,
    /// For circle: the angle they are spread over. 360 if left out.
    pub angle: Option<Amount>,
    /// For mirror, row and circle: make everything one body.
    #[serde(default)]
    pub join: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum CombineHow {
    /// One body from all of them, minus those that are holes. Only holes together stay a hole.
    Group,
    /// The first body minus all the others.
    Subtract,
    /// Only what they have in common.
    Intersect,
    /// Takes a combined body apart again.
    Ungroup,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CombineBodies {
    pub how: CombineHow,
    /// The order matters for subtract.
    pub ids: Ids,
    pub name: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SplitBody {
    pub id: String,
    /// The cut is across this axis. Leave it out to make a body of every piece that is not joined to the others, such as copies in one STL.
    pub axis: Option<Axis>,
    /// Where on that axis. The middle of the body if left out.
    pub at: Option<Amount>,
    /// Add pegs and holes, so that the halves fit together.
    #[serde(default)]
    pub pegs: bool,
    /// How thick the pegs are. 4 if left out.
    pub peg_size: Option<Amount>,
    /// Room around the pegs. 0.15 if left out.
    pub clearance: Option<Amount>,
}

/// Something in a sketch. Places are in the sketch's own x and y.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Drawn {
    /// Around its middle.
    Rectangle {
        #[serde(default)]
        x: Option<Amount>,
        #[serde(default)]
        y: Option<Amount>,
        width: Amount,
        height: Amount,
        /// Rounds all four corners.
        #[serde(default)]
        corner_radius: Option<Amount>,
    },
    Circle {
        #[serde(default)]
        x: Option<Amount>,
        #[serde(default)]
        y: Option<Amount>,
        diameter: Amount,
    },
    /// With equal sides.
    Polygon {
        #[serde(default)]
        x: Option<Amount>,
        #[serde(default)]
        y: Option<Amount>,
        sides: u32,
        /// From corner to corner through the middle.
        diameter: Amount,
        /// Where its first corner is, in degrees from the x axis.
        #[serde(default)]
        angle: Option<Amount>,
    },
    /// Round at both ends, between the middles of its two ends.
    Slot { from: [f64; 2], to: [f64; 2], width: Amount },
    /// A closed outline through these points.
    Outline {
        points: Vec<[f64; 2]>,
        /// A smooth curve through the points, in place of straight lines.
        #[serde(default)]
        smooth: bool,
        /// Rounds every corner.
        #[serde(default)]
        corner_radius: Option<Amount>,
    },
    /// An open line, as a path for sweep. It bounds no area.
    Path {
        points: Vec<[f64; 2]>,
        #[serde(default)]
        smooth: bool,
    },
    Text {
        #[serde(default)]
        x: Option<Amount>,
        #[serde(default)]
        y: Option<Amount>,
        text: String,
        /// The height of a capital letter.
        height: Amount,
        #[serde(default)]
        font: Option<String>,
    },
    /// Edges of a body brought straight onto this plane. They follow the body. Give face or edges.
    Projected {
        body: String,
        #[serde(default)]
        face: Option<FaceName>,
        /// at and uneven are as in on_face.
        #[serde(default)]
        at: Option<[f64; 3]>,
        #[serde(default)]
        uneven: Option<f64>,
        #[serde(default)]
        edges: Option<EdgeNames>,
        /// Bounds no area.
        #[serde(default)]
        helper: bool,
    },
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum FaceName {
    /// Its number from get_details.
    Number(u32),
    /// "top", "bottom", "front", "back", "left" or "right": the flat face that is furthest out on that side.
    Side(String),
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OnFace {
    pub body: String,
    pub face: FaceName,
    /// For a mesh, whose faces only have sides: [x, y, z] on the flat spot.
    #[serde(default)]
    pub at: Option<[f64; 3]>,
    /// For a mesh: how far from flat it may be. 0.01 if left out.
    #[serde(default)]
    pub uneven: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawSketch {
    pub name: Option<String>,
    /// The plane to draw on. bed if left out.
    pub on: Option<Flat>,
    /// Moves that plane: up for bed, toward the front for front, to the right for side.
    pub offset: Option<Amount>,
    /// Instead of a plane: a flat face of a body. 0, 0 is then the middle of the box around the face, so holes in the face do not move it, and the sketch follows that body. The answer says which way x and y go.
    pub on_face: Option<OnFace>,
    pub shapes: Vec<Drawn>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawPattern {
    pub name: Option<String>,
    /// The flat face to fill. Its holes are left out.
    pub on_face: Option<OnFace>,
    /// Instead of a face: a sketch whose areas are filled.
    pub sketch: Option<String>,
    pub areas: Option<Areas>,
    /// From one cell to the next. 8 if left out.
    pub cell_size: Option<Amount>,
    /// 1.2 if left out.
    pub bar_width: Option<Amount>,
    /// The solid border. 2 if left out.
    pub border: Option<Amount>,
    /// 0 to 100 percent. 30 if left out.
    pub rounding: Option<Amount>,
    /// 0 to 20, how alike the cells are. 2 if left out.
    pub evenness: Option<Amount>,
    /// Another number places the cells differently.
    pub variation: Option<Amount>,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum SolidHow {
    /// Straight out of the sketch.
    Extrude,
    /// Around an axis of the sketch, such as a vase or a wheel.
    Revolve,
    /// Along the lines of another sketch, such as a pipe.
    Sweep,
    /// From the area of one sketch to that of the next.
    Loft,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum JoinHow {
    New,
    Add,
    Cut,
    Intersect,
}

/// "filled", "all", or numbers of areas from draw_sketch.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Areas {
    Named(String),
    Numbers(Vec<usize>),
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MakeSolid {
    pub how: SolidHow,
    /// The sketch, such as "s5". For loft two or more, in order.
    pub sketch: Ids,
    /// "filled" takes the outlines and leaves the shapes inside them open, as holes. "all" takes every area. filled if left out. Of a pattern, "bars" or "cells", and bars if left out.
    pub areas: Option<Areas>,
    /// For extrude: how far. 10 if left out. A negative number goes the other way.
    pub distance: Option<Amount>,
    /// For extrude: how far it also goes the other way.
    pub back: Option<Amount>,
    /// For extrude: leans the walls, in degrees. Below 0 gets narrower toward the end, above 0 wider.
    pub taper: Option<Amount>,
    /// For extrude with cut: all the way through the body, on both sides if the sketch is inside it.
    #[serde(default)]
    pub through: bool,
    /// For revolve: the axis of the sketch to turn around. y if left out. The area must not cross it.
    pub axis: Option<Axis>,
    /// For revolve: 360 if left out.
    pub angle: Option<Amount>,
    /// For sweep: the sketch with the path.
    pub path: Option<String>,
    /// For loft: smooth in place of straight.
    #[serde(default)]
    pub smooth: bool,
    /// A new body, or a change to an existing one. new if left out.
    pub join: Option<JoinHow>,
    /// The body to add to or cut from.
    pub body: Option<String>,
    pub color: Option<Paint>,
    pub name: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum FinishHow {
    /// Rounds edges.
    Round,
    /// Cuts edges off at 45 degrees.
    Bevel,
    /// Leaves only a wall, open at the given faces.
    Hollow,
}

/// "all", "top", "bottom", "upright", or numbers of edges from get_details.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum EdgeNames {
    Named(String),
    Numbers(Vec<u32>),
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FinishBody {
    /// A solid. Meshes and sculpted bodies have no edges.
    pub id: String,
    pub how: FinishHow,
    /// The radius, the width of the bevel, or the thickness of the wall.
    pub size: Amount,
    /// For round and bevel. all if left out.
    pub edges: Option<EdgeNames>,
    /// For hollow: the faces to leave open, such as ["top"]. None closes it all around.
    #[serde(default)]
    pub faces: Vec<FaceName>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Spot {
    pub id: String,
    pub face: Option<FaceName>,
    /// The number of an edge from get_details.
    pub edge: Option<u32>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Measure {
    pub from: Spot,
    /// Leave it out to measure one thing. With two bodies, the answer has the gap between them, or how much they overlap.
    pub to: Option<Spot>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckPrint {
    /// Everything that is not hidden if left out.
    pub ids: Option<Ids>,
}

/// A ready-made keyboard.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    /// "full", "tkl" (without number pad), "75", "65" or "60".
    pub size: String,
    /// ISO with the tall Enter key, or ANSI. ISO if left out.
    pub iso: Option<bool>,
    /// "uk", "us", "de", "fr", "es", "se", "no" or "dk". uk if left out.
    pub language: Option<String>,
    #[serde(default)]
    pub stepped_caps_lock: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum KeyRow {
    Function,
    Number,
    Top,
    Home,
    Bottom,
    Space,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum KeyOutline {
    Plain,
    IsoEnter,
    Stepped,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum KeyHoming {
    None,
    Bar,
    Dot,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum KeyDish {
    Cylinder,
    Sphere,
    Flat,
    /// Outward, as on a spacebar.
    Arched,
}

/// What one key is like. What is left out stays, or is usual for a new key.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeyLook {
    /// What is on it.
    pub label: Option<String>,
    /// Above the label, typed with Shift.
    pub shift: Option<String>,
    /// Beside the label, typed with AltGr.
    pub alt: Option<String>,
    /// On the side that faces the person.
    pub front: Option<String>,
    /// In units, where 1 is an ordinary key.
    pub width: Option<f64>,
    /// In units.
    pub depth: Option<f64>,
    /// The middle of the key in units, to the right.
    pub x: Option<f64>,
    /// The middle of the key in units, to the back.
    pub y: Option<f64>,
    /// In degrees.
    pub turn: Option<f64>,
    /// Decides its height and tilt.
    pub row: Option<KeyRow>,
    pub outline: Option<KeyOutline>,
    pub homing: Option<KeyHoming>,
    pub dish: Option<KeyDish>,
    pub color: Option<Paint>,
    /// The color of what is on it.
    pub ink: Option<Paint>,
    /// It has the second pair of colors of the set.
    pub second_color: Option<bool>,
}

/// Keys by what is on them, such as ["W", "A", "Esc"], or by their numbers. "all", "letters", "numbers", "functions", "modifiers", "function row", "number row", "top row", "home row", "bottom row" and "space row" also work.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum KeyNames {
    One(String),
    Many(Vec<Value>),
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeyChange {
    pub keys: KeyNames,
    pub to: KeyLook,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Keycaps {
    /// The set to change, such as "s5". Leave it out to make a new set.
    pub id: Option<String>,
    pub name: Option<String>,
    /// Makes all keys of a ready-made keyboard, in place of those that are there.
    pub layout: Option<Layout>,
    /// The full path of a KiCad board (.kicad_pcb) or a Keyboard Layout Editor file (.json) to take the keys from.
    pub file: Option<String>,
    /// The name of a preset for the whole set. list_objects with "keycaps" has them.
    pub preset: Option<String>,
    /// Settings of the whole set, such as profile, stem, mark and colors.
    #[serde(default)]
    pub settings: Map<String, Value>,
    /// New keys. Without x and y each goes to the right of the one before.
    #[serde(default)]
    pub add: Vec<KeyLook>,
    /// Changes to single keys.
    #[serde(default)]
    pub change: Vec<KeyChange>,
    /// Keys to take out.
    pub remove: Option<KeyNames>,
    pub position: Option<Xyz>,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum CaseFace {
    /// In the side that is nearest.
    Side,
    Top,
    Bottom,
}

/// A hole in the case for a plug or a button. Places are on the board, in mm from its middle, seen from above.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CaseOpening {
    /// The number of an opening to change. Leave it out for a new one.
    pub id: Option<u32>,
    pub name: Option<String>,
    pub face: Option<CaseFace>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub width: Option<f64>,
    pub height: Option<f64>,
    /// How far its middle is above the top of the board.
    pub up: Option<f64>,
}

/// Holds the board from below. What is left out stays as it is.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CasePost {
    /// The number of a post to change. Leave it out for a new one.
    pub id: Option<u32>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    /// The diameter of the hole in the board above it. 0 only supports the board, as a new one does.
    pub hole: Option<f64>,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum CapsHow {
    /// Make keycaps for the switches of the board.
    Make,
    /// Put the keycaps on the switches.
    OnSwitches,
    /// Put the keycaps flat in front of the case, to print them.
    Flat,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeyboardCase {
    /// The case to change, such as "s8". Leave it out to make a new one.
    pub id: Option<String>,
    pub name: Option<String>,
    /// The full path of a KiCad board (.kicad_pcb), or of a folder or zip with Gerber and drill files.
    pub board: Option<String>,
    /// Without a board: the set of keycaps to make a case around, such as "s5".
    pub around: Option<String>,
    /// The name of a preset. list_objects with "keyboardCase" has them.
    pub preset: Option<String>,
    /// Settings of the case, such as hold, tilt, wall and plate.
    #[serde(default)]
    pub settings: Map<String, Value>,
    /// The switches that were recognized by their holes are right. Ask the person first.
    #[serde(default)]
    pub switches_are_right: bool,
    /// How thick the board is.
    pub board_thickness: Option<f64>,
    /// New openings, and changes to openings.
    #[serde(default)]
    pub openings: Vec<CaseOpening>,
    /// New posts, and changes to posts.
    #[serde(default)]
    pub posts: Vec<CasePost>,
    /// Numbers of openings and posts to take out.
    #[serde(default)]
    pub remove: Vec<u32>,
    pub caps: Option<CapsHow>,
    pub position: Option<Xyz>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetNumber {
    /// Letters, digits and _, such as wall.
    pub name: String,
    /// A number or a formula. Leave it out to remove the named number.
    pub value: Option<Amount>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportFile {
    /// The full path of an STL, 3MF, OBJ or STEP file.
    pub path: String,
    pub position: Option<Xyz>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Delete {
    /// Bodies, or steps such as a sketch.
    pub ids: Ids,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Save {
    /// The full path of an .ekcad file. Leave it out to save where the design was saved before.
    pub path: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Export {
    /// The full path of the file. Its ending decides what it is: .3mf (with colors, best for printing), .stl, .step or .glb.
    pub path: String,
    /// Everything that is not hidden if left out.
    pub ids: Option<Ids>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Undo {
    /// Takes the whole request back, in place of only the last change.
    #[serde(default)]
    pub whole_request: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sort {
    /// Only looks.
    Looks,
    /// Changes the design. Undo takes it back.
    Changes,
    /// Asks the person first.
    Asks,
}

/// One tool, as an AI app gets to know it.
pub struct Info {
    pub name: &'static str,
    pub title: &'static str,
    pub about: &'static str,
    pub sort: Sort,
    pub schema: Value,
}

macro_rules! tools {
    ($($kind:ident($args:ty), $name:literal, $title:literal, $sort:ident, $about:literal;)*) => {
        #[derive(Clone, Debug)]
        pub enum Tool {
            $($kind($args),)*
        }
        impl Tool {
            pub fn read(name: &str, args: Value) -> Result<Self, String> {
                let args = if args.is_null() { Value::Object(Map::new()) } else { args };
                match name {
                    $($name => serde_json::from_value(args).map(Self::$kind).map_err(|e| format!("These arguments do not fit {name}: {e}.")),)*
                    _ => Err(format!("There is no tool called {name}.")),
                }
            }
        }
        /// Title and sort of a tool.
        pub fn known(name: &str) -> Option<(&'static str, Sort)> {
            match name {
                $($name => Some(($title, Sort::$sort)),)*
                _ => None,
            }
        }
        pub fn list() -> Vec<Info> {
            vec![$(Info { name: $name, title: $title, about: $about, sort: Sort::$sort, schema: schema::<$args>() },)*]
        }
    };
}

fn schema<T: JsonSchema>() -> Value {
    let make = SchemaSettings::draft2020_12().with(|s| {
        s.inline_subschemas = true;
        s.meta_schema = None;
    });
    let mut all = make.into_generator().into_root_schema_for::<T>().to_value();
    if let Some(top) = all.as_object_mut() {
        top.remove("title");
        top.entry("properties").or_insert_with(|| Value::Object(Map::new()));
    }
    shorten(&mut all);
    once(&mut all, &mut Default::default());
    // An unknown name is refused anyway, and the answer says which.
    all["additionalProperties"] = false.into();
    all
}

/// Explains what a formula is only where one can be given first.
fn once(v: &mut Value, told: &mut bool) {
    match v {
        Value::Array(l) => l.iter_mut().for_each(|v| once(v, told)),
        Value::Object(m) => {
            if m.get("description").and_then(Value::as_str).is_some_and(|d| d.starts_with("A number, or a formula in quotes")) && std::mem::replace(told, true) {
                m.remove("description");
            }
            m.values_mut().for_each(|v| once(v, told));
        }
        _ => {}
    }
}

/// Says the same with fewer words. Every request to an AI carries all of this.
fn shorten(v: &mut Value) {
    match v {
        Value::Array(l) => l.iter_mut().for_each(shorten),
        Value::Object(m) => {
            m.values_mut().for_each(shorten);
            if m.get("format").is_some_and(Value::is_string) {
                m.remove("format");
            }
            // Counts and numbers of things are never negative.
            if m.get("minimum").is_some_and(|v| v == 0) {
                m.remove("minimum");
            }
            if m.get("additionalProperties") == Some(&Value::Bool(false)) {
                m.remove("additionalProperties");
            }
            // Something that is not required can just be left out.
            let says_nothing = |v: &Value| v.is_null() || v == false || v.as_array().is_some_and(Vec::is_empty) || v.as_object().is_some_and(Map::is_empty);
            if m.get("default").is_some_and(says_nothing) {
                m.remove("default");
            }
            if let Some(Value::Array(l)) = m.get_mut("type") {
                l.retain(|t| t != "null");
                if let [one] = &l[..] {
                    let one = one.clone();
                    m.insert("type".into(), one);
                }
            }
            if let Some(Value::Array(l)) = m.get_mut("anyOf") {
                l.retain(|t| t["type"] != "null");
                let simple = |t: &Value| t.as_object().filter(|o| o.len() == 1).and_then(|o| o.get("type")).filter(|t| t.is_string()).cloned();
                let types: Option<Vec<Value>> = l.iter().map(simple).collect();
                if let [Value::Object(one)] = &mut l[..] {
                    let one = std::mem::take(one);
                    m.remove("anyOf");
                    one.into_iter().for_each(|(k, v)| _ = m.entry(k).or_insert(v));
                } else if let Some(types) = types {
                    m.remove("anyOf");
                    m.insert("type".into(), types.into());
                }
            }
        }
        _ => {}
    }
}

tools! {
    StartRequest(StartRequest), "start_request", "Start a request", Looks, "Call this first for each new thing the person asks for. Everything you change afterwards belongs to it, and the person can take it back as a whole.";
    GetDesign(Nothing), "get_design", "Look at the design", Looks, "Lists all bodies with their sizes and places, sketches, named numbers, filaments, what the person has selected, and steps that do not work.";
    GetDetails(GetDetails), "get_details", "Look at details", Looks, "Everything about some bodies or steps: size, place, angles, volume, settings that can be changed, and on request the numbers of faces and edges.";
    TakePicture(TakePicture), "take_picture", "Take a picture", Looks, "A picture of the design from any side, to check your work. It does not move the person's view.";
    CompareHead(CompareHead), "compare_head", "Compare a head with its pictures", Looks, "The person's pictures of a head to wear, the head from the same sides, and the marks. Call it before suggest_head.";
    SuggestHead(SuggestHead), "suggest_head", "Suggest settings for a head", Looks, "Shows settings on a head to wear, and the person accepts or declines them. To make a head like a picture, use this instead of change_settings. The answer has pictures to compare.";
    ListObjects(ListObjects), "list_objects", "List objects", Looks, "The objects, shapes, keycaps and cases that EKCAD can make, and the settings and presets of each.";
    AddShapes(AddShapes), "add_shapes", "Add shapes", Changes, "Adds simple shapes such as boxes, cylinders, text and screw holes. Combine them to make a body.";
    AddObject(AddObject), "add_object", "Add an object", Changes, "Adds a ready-made object with settings, such as a box with a lid or a lithophane. list_objects has them.";
    ChangeSettings(ChangeSettings), "change_settings", "Change settings", Changes, "Changes the dimensions of a shape, the settings of an object, a set of keycaps or a case, or the numbers of a step. get_details lists what can be set.";
    ChangeBodies(ChangeBodies), "change_bodies", "Change bodies", Changes, "Names, colors, hides or locks bodies, or makes them holes.";
    PlaceBodies(PlaceBodies), "place_bodies", "Move, turn and size bodies", Changes, "Done in this order: size, scale, rotation, turn_by, align, position, move_by, on_bed.";
    CopyBodies(CopyBodies), "copy_bodies", "Copy bodies", Changes, "Copies bodies, mirrors one, or repeats one in rows or around an axis.";
    CombineBodies(CombineBodies), "combine_bodies", "Combine bodies", Changes, "Joins bodies, cuts holes, keeps what overlaps, or takes a group apart. The bodies stay adjustable inside the result.";
    SplitBody(SplitBody), "split_body", "Split a body", Changes, "Cuts a body in two, for example to print it in halves, or takes apart one that holds several separate objects.";
    DrawSketch(DrawSketch), "draw_sketch", "Draw a sketch", Changes, "Draws closed shapes on a plane or on a face of a solid, for make_solid. The answer lists the areas they make. Shapes inside others make holes.";
    DrawPattern(DrawPattern), "draw_pattern", "Draw a Voronoi pattern", Changes, "Fills a flat face or areas of a sketch with irregular cells and bars between them. make_solid then raises the bars, or cuts the cells out to make a grille.";
    MakeSolid(MakeSolid), "make_solid", "Make a solid from a sketch", Changes, "Extrudes, revolves, sweeps or lofts areas of sketches, as a new body or as a change to one.";
    FinishBody(FinishBody), "finish_body", "Round, bevel or hollow", Changes, "Rounds or bevels edges of a solid, or hollows it out.";
    Measure(Measure), "measure", "Measure", Looks, "Sizes of a body, a face or an edge, or the distance between two of them. Use it to check that parts fit.";
    CheckPrint(CheckPrint), "check_print", "Check the print", Looks, "Checks that bodies are closed, fit the printer and have no walls that are too thin.";
    Keycaps(Keycaps), "keycaps", "Make or change keycaps", Changes, "Makes a set of keycaps for a whole keyboard, for a board, or key by key, or changes a set. Done in this order: layout or file, preset, settings, remove, change, add, position.";
    KeyboardCase(KeyboardCase), "keyboard_case", "Make or change a keyboard case", Changes, "Makes a case with a plate for a keyboard from its board, or around a set of keycaps, or changes a case. get_details of the case lists its switches, openings, posts and anything in the way.";
    SetNumber(SetNumber), "set_number", "Set a named number", Changes, "Makes, changes or removes a number with a name, which formulas can use.";
    ImportFile(ImportFile), "import_file", "Import a file", Changes, "Adds the shapes of an STL, 3MF, OBJ or STEP file to the design.";
    Delete(Delete), "delete", "Delete", Asks, "Deletes bodies or steps. The person is asked first, unless you made them in this request.";
    Save(Save), "save", "Save the design", Asks, "Saves the design. The person is asked first.";
    Export(Export), "export", "Export", Asks, "Writes bodies to a file for printing or for another program. The person is asked first.";
    Undo(Undo), "undo", "Undo", Changes, "Takes back your last change, or your whole request. It never takes back what the person did.";
    Wait(Nothing), "wait", "Wait", Looks, "Goes on waiting for something that an earlier answer said is not finished, and gives its result.";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_has_a_plain_schema() {
        for t in list() {
            let text = t.schema.to_string();
            assert_eq!(t.schema["type"], "object", "{}", t.name);
            assert!(!text.contains("$ref") && !text.contains("$defs"), "{} refers to something: {text}", t.name);
            assert!(t.about.len() > 20 && known(t.name).is_some());
        }
        let sketch = list().into_iter().find(|t| t.name == "draw_sketch").unwrap().schema.to_string();
        assert_eq!(sketch.matches("a formula in quotes").count(), 1);
        let size: usize = list().iter().map(|t| t.schema.to_string().len() + t.about.len()).sum();
        // Every request to an AI carries this.
        assert!(size < 40_000, "{size}");
    }

    #[test]
    fn wrong_arguments_are_explained() {
        let e = Tool::read("split_body", serde_json::json!({"id": "b1", "axis": "x", "att": 3})).unwrap_err();
        assert!(e.contains("att") && e.contains("clearance"), "{e}");
        assert!(Tool::read("fly", Value::Null).unwrap_err().contains("fly"));
        assert!(matches!(Tool::read("get_design", Value::Null), Ok(Tool::GetDesign(_))));
    }
}
