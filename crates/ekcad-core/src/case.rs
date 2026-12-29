//! A case for a keyboard, made from its board: a plate for the switches, a case
//! that can be tilted, a top frame, feet, and openings for plugs and buttons.
//!
//! Everything is built level, with the top of the plate at z = 0. Where each
//! piece stands afterwards is worked out at the end.

use crate::board::{Board, BoardPart, BoardSwitch, HoleKind, PartKind, SwitchKind, to_edge};
use crate::design::StepId;
use crate::keycap::{PITCH, stabilizer};
use crate::keyset::Key;
use crate::geom::{Part, Placement, from_manifold};
use crate::object::{Given, Maker, Object, Preset, Setting, Value};
use crate::parts::{loft, slab};
use crate::planar::{Loops, area, bounds, grow, inside, loops_of, section};
use crate::sign::{circle, rounded};
use crate::stabilizer::{self, Fit, Mount};
use glam::{DAffine3, DMat3, DQuat, DVec2, DVec3};
use manifold3d::{CrossSection, Manifold};
use serde::{Deserialize, Serialize};
use std::cell::OnceCell;
use std::sync::Arc;

/// Where something shows through the case.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Face {
    #[default]
    Side,
    Bottom,
    Top,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Opening {
    pub id: u32,
    pub name: String,
    pub face: Face,
    /// The mouth of the plug, or the middle of a button.
    pub at: DVec2,
    /// Which way out it is, for one in a side.
    pub way: DVec2,
    /// How far its middle is above the top of the board.
    pub up: f64,
    pub size: DVec2,
    /// Room for the grip of a cable, cut in from outside. Zero for none.
    pub grip: DVec2,
    /// It is higher or lower with the controller.
    pub controller: bool,
}

impl Default for Opening {
    fn default() -> Self {
        Self { id: 0, name: "Opening".into(), face: Face::Side, at: DVec2::ZERO, way: DVec2::Y, up: 0.0, size: DVec2::new(10.0, 5.0), grip: DVec2::ZERO, controller: false }
    }
}

/// Something that stands on the floor and holds the board.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Post {
    pub id: u32,
    pub at: DVec2,
    /// The hole in the board above it. Without one it only supports the board.
    pub hole: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Case {
    pub name: String,
    /// Around x = y = 0.
    pub board: Board,
    pub style: Object,
    /// A sketch that is the outside, in place of an even margin.
    pub outline: Option<StepId>,
    pub openings: Vec<Opening>,
    pub posts: Vec<Post>,
    /// The caps that belong on it.
    #[serde(default)]
    pub caps: Option<StepId>,
}

/// Every piece has its own place among the bodies of the step, so that it
/// keeps its name and color when others come and go.
pub const SLOTS: usize = 64;
const HALF: usize = 32;
const MOST_PIECES: usize = 8;
const KINDS: [(&str, usize); 8] = [("Case", 0), ("Plate", 8), ("Top", 16), ("Foot", 24), ("Housings", HOUSINGS), ("Sliders", SLIDERS), ("Wires", WIRES), ("Bending guide", GUIDE)];
/// There are never more than four feet. All stabilizers of one half share these.
const HOUSINGS: usize = 28;
const SLIDERS: usize = 29;
const WIRES: usize = 30;
const GUIDE: usize = 31;
/// Of the wires and the guide.
const WIRE_COLOR: u8 = 1;

pub fn piece_kind(slot: usize) -> &'static str {
    KINDS.into_iter().rev().find(|k| slot % HALF >= k.1).unwrap().0
}

pub fn piece_name(slot: usize) -> String {
    let (name, first) = KINDS.into_iter().rev().find(|k| slot % HALF >= k.1).unwrap();
    let n = slot % HALF - first;
    let name = if name == "Foot" || n > 0 { format!("{name} {}", n + 1) } else { name.into() };
    if slot >= HALF { format!("{name}, second half") } else { name }
}

/// Sizes that come with a kind of switch.
struct Kind {
    /// The opening in the plate, and how thick it may be there for the clips.
    hole: DVec2,
    clip: f64,
    /// From the top of the plate to the top of the board.
    stack: f64,
    /// How far it reaches out under a board of 1.6 mm, soldered and in a socket.
    under: [f64; 2],
    /// What one key takes up.
    cell: DVec2,
    /// How high above the plate the stem of a cap comes to rest.
    seat: f64,
    travel: f64,
}

fn kind_of(k: SwitchKind) -> Kind {
    let two = DVec2::splat;
    match k {
        SwitchKind::Choc => Kind { hole: two(14.0), clip: 1.2, stack: 2.2, under: [1.7, 1.9], cell: DVec2::new(18.0, 17.0), seat: 2.8, travel: 3.0 },
        SwitchKind::Alps => Kind { hole: DVec2::new(15.5, 12.8), clip: 1.2, stack: 4.5, under: [2.7, 2.7], cell: two(19.05), seat: 7.1, travel: 4.0 },
        _ => Kind { hole: two(14.0), clip: 1.5, stack: 5.0, under: [2.2, 1.9], cell: two(19.05), seat: 6.4, travel: 4.0 },
    }
}

/// Diameters and lengths for one size of screw.
#[derive(Clone, Copy)]
struct Screw {
    name: &'static str,
    clear: f64,
    /// The holes for its thread and for an insert, and what goes around them.
    plastic: [f64; 2],
    insert: [f64; 2],
    insert_deep: f64,
    head: f64,
    head_high: f64,
}
const SCREWS: [(&str, Screw); 3] = [
    ("m2", Screw { name: "M2", clear: 2.4, plastic: [1.8, 5.0], insert: [3.2, 6.0], insert_deep: 4.0, head: 4.0, head_high: 2.0 }),
    ("m25", Screw { name: "M2.5", clear: 2.9, plastic: [2.25, 6.0], insert: [3.7, 7.0], insert_deep: 5.0, head: 5.0, head_high: 2.5 }),
    ("m3", Screw { name: "M3", clear: 3.4, plastic: [2.7, 7.0], insert: [4.0, 8.0], insert_deep: 5.7, head: 5.8, head_high: 3.0 }),
];

/// Between a piece and what it goes into.
const ROOM: f64 = 0.3;
/// How far everything goes on that is cut off later.
const FAR: f64 = 400.0;
/// How far one part of a case reaches into the next.
const LAP: f64 = 6.0;
/// The least from one seam to the next, before they move.
const LEAST: f64 = 30.0;

pub fn maker() -> Maker {
    let (hold, plate, case, angle, inside, print, color) = ("How it is held", "Plate", "Case", "Angle", "Controller", "Printing", "Colors");
    let ring = ["lip", "top", "gasket"];
    Maker {
        key: "keyboardCase",
        name: "Keyboard case",
        about: "A plate and a tilted case for a keyboard's board",
        place: "",
        settings: vec![
            Setting::choice(hold, "hold", "Held by", &[("posts", "Screws through the board"), ("lip", "The plate on a lip"), ("top", "The plate under a top frame"), ("gasket", "The plate between gaskets")]),
            Setting::choice(hold, "fasten", "Fixed with", &[("insert", "Heat-set inserts"), ("plastic", "Screws into the plastic"), ("snap", "Snaps, without screws")]).when("hold", &["posts", "lip"]),
            Setting::choice(hold, "into", "Fixed with", &[("insert", "Heat-set inserts"), ("plastic", "Screws into the plastic")]).when("hold", &["top", "gasket"]),
            Setting::choice(hold, "screw", "Screws", &[("m2", "M2"), ("m25", "M2.5"), ("m3", "M3")]),
            Setting::length(hold, "lip", "Width of the lip", "5", [2.0, 25.0]).when("hold", &ring),
            Setting::length(hold, "gasket", "Gasket, pressed together", "1.5", [0.5, 6.0]).when("hold", &["gasket"]),
            Setting::switch(plate, "plate", "With a plate", true).when("hold", &["posts"]),
            Setting::length(plate, "thick", "Thickness", "2.5", [1.2, 4.0]),
            Setting::length(plate, "hole", "Room around a switch", "0", [-0.2, 0.5]),
            Setting::choice(plate, "stabs", "Stabilizers", &[("board", "On the board"), ("plate", "Clipped into the plate"), ("none", "None")]),
            Setting::switch(plate, "stabParts", "Make the stabilizers too", false).when("stabs", &["board", "plate"]),
            Setting::length(plate, "stabRoom", "Room around their sliders", "0.2", [0.05, 0.5]).when_on("stabParts"),
            Setting::length(plate, "stabCross", "Thickness of their cross", "1.1", [0.9, 1.3]).when_on("stabParts"),
            Setting::length(plate, "stabWire", "Thickness of their wire", "1.6", [1.4, 1.8]).when_on("stabParts"),
            Setting::switch(plate, "open", "Open above high parts", true),
            Setting::length(case, "around", "Room around the board", "0.4", [0.1, 15.0]),
            Setting::length(case, "wall", "Wall", "3", [1.2, 20.0]),
            Setting::length(case, "floor", "Floor", "2.5", [1.2, 20.0]),
            Setting::length(case, "under", "Space under the board", "5", [1.0, 40.0]),
            Setting::length(case, "rim", "Edge above the plate", "3", [0.0, 25.0]),
            Setting::length(case, "capRoom", "Room around the caps", "0.8", [0.2, 5.0]),
            Setting::length(case, "corner", "Corner radius", "4", [0.0, 60.0]),
            Setting::choice(case, "edge", "Upper edge", &[("chamfer", "Beveled"), ("round", "Rounded"), ("square", "Sharp")]),
            Setting::length(case, "edgeSize", "Size of the edge", "1", [0.2, 10.0]).when("edge", &["chamfer", "round"]),
            Setting::angle(angle, "tilt", "Typing angle", "6", [0.0, 20.0]),
            Setting::choice(angle, "by", "Tilted by", &[("case", "A case like a wedge"), ("feet", "Separate feet")]),
            Setting::length(angle, "lift", "Higher by", "0", [0.0, 40.0]),
            Setting::switch(angle, "hollow", "Hollow, with an even floor", true).when("by", &["case"]),
            Setting::length(angle, "pad", "Rubber feet, width", "9", [0.0, 30.0]),
            Setting::length(angle, "padDeep", "Sunk in by", "1", [0.2, 3.0]),
            Setting::choice(angle, "half", "Keyboard", &[("one", "In one piece"), ("left", "This is the left half"), ("right", "This is the right half")]),
            Setting::switch(angle, "both", "Make the other half too, mirrored", true).when("half", &["left", "right"]),
            Setting::angle(angle, "tent", "Higher in the middle by", "0", [0.0, 45.0]).when("half", &["left", "right"]),
            Setting::choice(inside, "side", "The controller is", &[("board", "Where the board says"), ("top", "On top"), ("under", "Underneath")]),
            Setting::length(inside, "raised", "Its distance from the board", "2.5", [0.0, 15.0]),
            Setting::choice(print, "show", "Show it", &[("together", "Put together"), ("apart", "Side by side, for printing")]),
            Setting::choice(print, "split", "Split it", &[("auto", "If it does not fit turned either"), ("never", "Never"), ("always", "Always")]),
            Setting::length(print, "bedX", "Printer, width", "256", [80.0, 1000.0]),
            Setting::length(print, "bedY", "Printer, depth", "256", [80.0, 1000.0]),
            Setting::length(print, "joint", "Room in the joint", "0.15", [0.0, 0.6]),
            Setting::color(color, "color", "Case", 0, &["Case"]),
            Setting::color(color, "top", "Top frame", 0, &["Top"]).when("hold", &["top", "gasket"]),
            Setting::color(color, "plateColor", "Plate", 5, &["Plate"]),
            Setting::color(color, "feet", "Feet", 5, &["Foot"]).when("by", &["feet"]),
            Setting::color(color, "stabColor", "Stabilizers", 5, &["Housings", "Sliders"]).when_on("stabParts"),
        ],
        presets: vec![
            Preset::new("Screws through the board", &[("hold", "posts".into()), ("fasten", "insert".into())]),
            Preset::new("Tray, no screws", &[("hold", "lip".into()), ("fasten", "snap".into()), ("lip", "3".into())]),
            Preset::new("Top frame", &[("hold", "top".into()), ("lip", "7".into())]),
            Preset::new("Gasket", &[("hold", "gasket".into()), ("lip", "8".into())]),
        ],
        pieces: |_| vec![],
        build: |_| Err("This needs a board.".into()),
    }
}

// ---- What to know about a case ----

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Spot {
    pub at: DVec2,
    pub size: f64,
    /// "post", "support", "plate", "frame", "tab" or "pad".
    pub what: &'static str,
}

/// Something that touches what it should not, and where.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Clash {
    pub at: DVec2,
    pub size: f64,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Facts {
    /// The outside before its corners are rounded, to go on from in a sketch.
    pub square: Loops,
    pub outer: Loops,
    pub inner: Loops,
    pub plate: Loops,
    pub spots: Vec<Spot>,
    /// Lines from front to back where the case, the plate and the top are split.
    pub seams: Vec<(String, Vec<DVec2>)>,
    pub rows: Vec<(String, String)>,
    pub clashes: Vec<Clash>,
    /// How the level case stands on the table, for the caps.
    pub stand: Placement,
    /// Where the stem of a cap ends, above the plate.
    pub cap: f64,
}

pub struct Built {
    /// One for every slot, with nothing in those that are not needed.
    pub parts: Vec<Option<Arc<Part>>>,
    pub spots: Vec<Placement>,
    pub facts: Facts,
    pub notes: Vec<String>,
}

// ---- The board in a case ----

impl Case {
    /// A case with what the board asks for: posts under its screw holes, and
    /// openings at its plugs and buttons.
    pub fn new(name: String, mut board: Board) -> Self {
        if board.outline.is_empty() {
            board.outline = beside_keys(&board.switches);
        }
        let middle = bounds(board.outline.iter().flatten()).map_or(DVec2::ZERO, |[a, b]| (a + b) / 2.0);
        board.outline.iter_mut().flatten().for_each(|p| *p -= middle);
        board.holes.iter_mut().for_each(|h| h.at -= middle);
        board.switches.iter_mut().for_each(|s| s.at -= middle);
        for p in board.parts.iter_mut().chain(board.low.iter_mut().flatten()) {
            p.at -= middle;
            p.plug.iter_mut().for_each(|g| g.at -= middle);
        }
        let mut case = Self { name, board, style: Object::new("keyboardCase").expect("it is one of the makers"), outline: None, openings: vec![], posts: vec![], caps: None };
        case.reset_posts();
        case.reset_openings();
        if case.posts.len() < 3 {
            let _ = case.style.set("hold", "lip".into());
        } else {
            case.fit_screws();
        }
        let low = case.board.switches.iter().filter(|s| s.kind == SwitchKind::Choc).count() * 2 > case.board.switches.len();
        if low {
            let _ = case.style.set("thick", "1.8".into());
        }
        if case.without_bars().next().is_some() && case.board.switches.iter().all(|s| s.bar.is_none()) {
            let _ = case.style.set("stabs", "plate".into());
        }
        if outsides(&case.board).len() > 1 {
            let _ = case.style.set("half", "left".into());
        }
        case
    }

    /// Long keys for whose stabilizers the board has no holes. Only those of MX
    /// switches are known.
    fn without_bars(&self) -> impl Iterator<Item = &BoardSwitch> {
        self.board.switches.iter().filter(|s| s.on && s.kind == SwitchKind::Mx && s.stabilizer.is_some() && s.bar.is_none())
    }

    /// The largest screws that go through the holes and leave enough room for
    /// the posts.
    fn fit_screws(&mut self) {
        let holes = || self.posts.iter().map(|p| p.hole);
        let (small, large) = (holes().fold(f64::MAX, f64::min), holes().fold(0.0, f64::max));
        let fits = SCREWS.iter().rev().filter(|s| s.1.clear <= small + 0.25 && s.1.head > large + 0.5);
        let ways: Vec<_> = ["insert", "plastic"].iter().flat_map(|f| fits.clone().map(move |s| (s.0, *f))).collect();
        let set = |(screw, fasten): (&str, &str)| {
            let mut c = self.clone();
            let _ = c.style.set("screw", screw.into()).and_then(|()| c.style.set("fasten", fasten.into()));
            c
        };
        let free_of = |c: &Case, words: &[&str]| {
            let values: Vec<f64> = c.style.formulas().into_iter().filter_map(|f| f.parse().ok()).collect();
            let Ok(g) = c.style.given(&values, None) else { return false };
            outsides(&c.board).iter().all(|o| Plan::new(&only(c, o), &g, None, 1.0).is_ok_and(|p| !p.clashes(&[]).iter().any(|c| words.iter().any(|w| c.text.contains(w)))))
        };
        if let Some(c) = ways.iter().map(|w| set(*w)).find(|c| free_of(c, &["post", "screw"])) {
            *self = c;
        } else if let Some(c) = ways.first().map(|w| set(*w)) {
            // Low switches leave no room for heads of screws between them.
            if free_of(&c, &["plate touches"]) {
                *self = c;
            } else {
                let _ = self.style.set("hold", "lip".into());
            }
        }
    }

    /// A case for keys that are wired by hand, or whose board comes later.
    pub fn around(name: String, keys: &[Key]) -> Self {
        let switches: Vec<BoardSwitch> = keys
            .iter()
            .map(|k| BoardSwitch { name: k.name(), at: k.at * PITCH, turn: k.turn, raw_turn: k.turn, size: k.size, kind: SwitchKind::Mx, hotswap: false, on: true, stabilizer: stabilizer(k.size.max_element()), bar: None })
            .collect();
        Self::new(name, Board { thickness: 1.6, switches, sure: true, ..Default::default() })
    }

    pub fn number(&self) -> u32 {
        self.openings.iter().map(|o| o.id).chain(self.posts.iter().map(|p| p.id)).max().map_or(1, |n| n + 1)
    }

    pub fn reset_posts(&mut self) {
        self.posts.clear();
        for h in self.board.holes.clone().into_iter().filter(|h| h.kind == HoleKind::Mount) {
            let id = self.number();
            self.posts.push(Post { id, at: h.at, hole: h.size });
        }
    }

    pub fn reset_openings(&mut self) {
        self.openings.clear();
        for p in self.board.parts.clone() {
            let id = self.number();
            self.openings.extend(self.opening_for(&p, id));
        }
    }

    fn under(&self, p: &BoardPart) -> bool {
        match self.style.values.get("side") {
            Some(Value::Text(t)) if p.what == PartKind::Controller && t == "top" => false,
            Some(Value::Text(t)) if p.what == PartKind::Controller && t == "under" => true,
            _ => p.back,
        }
    }

    /// How far the middle of an opening is above the top of the board, with
    /// the controller where the settings put it.
    pub fn up_of(&self, o: &Opening, raised: f64) -> f64 {
        match self.board.parts.iter().find(|p| p.what == PartKind::Controller).filter(|_| o.controller) {
            Some(p) if self.under(p) => -self.board.thickness - raised - o.up,
            Some(_) => raised + o.up,
            None => o.up,
        }
    }

    fn opening_for(&self, p: &BoardPart, id: u32) -> Option<Opening> {
        let under = self.under(p);
        let controller = p.what == PartKind::Controller;
        // From the board to the middle of the part, on whichever side it is.
        let place = |high: f64| if under && !controller { -self.board.thickness - high } else { high };
        if let Some(plug) = &p.plug {
            // The grip of a micro USB plug is narrower and higher than that of USB-C.
            let label = p.label.to_lowercase();
            let micro = ["pro_micro", "promicro", "pico", "micro_b", "micro-b"].iter().any(|m| label.contains(m));
            let grip = if micro { DVec2::new(12.0, 9.0) } else { DVec2::new(13.6, 7.8) };
            let module = if controller { 1.0 } else { 0.0 };
            return Some(Opening { id, name: "USB".into(), at: plug.at, way: plug.way, up: place(module + 1.6), size: DVec2::new(10.0, 4.2), grip, controller, ..Default::default() });
        }
        match p.what {
            PartKind::Button => {
                let face = if under { Face::Bottom } else { Face::Top };
                Some(Opening { id, name: "Button".into(), face, at: p.at, size: DVec2::splat(4.0), ..Default::default() })
            }
            PartKind::Other if ["audio", "trrs", "pj320", "pj-320", "mj-4pp"].iter().any(|n| p.label.to_lowercase().contains(n)) => {
                // Its plug goes in along its longer side.
                let way = DVec2::from_angle((p.turn + if p.size.y > p.size.x { 90.0 } else { 0.0 }).to_radians());
                let way = (way * 1e9).round() / 1e9;
                let ends = [way, -way].into_iter().filter_map(|w| crossings(p.at, w, &self.board.outline).into_iter().find(|t| *t > 0.0).map(|t| (t, w)));
                let (far, way) = ends.min_by(|a, b| a.0.total_cmp(&b.0)).filter(|e| e.0 < 30.0)?;
                Some(Opening { id, name: "Audio".into(), at: p.at + way * far, way, up: place(p.high / 2.0), size: DVec2::splat(7.0), grip: DVec2::splat(10.0), ..Default::default() })
            }
            PartKind::Switch => {
                let (at, way) = nearest(p.at, &self.board.outline)?;
                Some(Opening { id, name: "Switch".into(), at, way, up: place(p.high / 2.0), size: DVec2::new(8.0, 4.0), ..Default::default() })
            }
            _ => None,
        }
    }
}

/// The nearest point of an outline, and the way out there.
pub fn nearest(p: DVec2, loops: &Loops) -> Option<(DVec2, DVec2)> {
    let sides = loops.iter().flat_map(|l| (0..l.len()).map(move |i| (l[i], l[(i + 1) % l.len()]))).filter(|(a, b)| a.distance(*b) > 1e-6);
    let foot = |(a, b): (DVec2, DVec2)| {
        let d = b - a;
        (a + d * ((p - a).dot(d) / d.length_squared()).clamp(0.0, 1.0), -d.normalize().perp())
    };
    sides.map(foot).min_by(|a, b| a.0.distance(p).total_cmp(&b.0.distance(p)))
}

/// The outer outlines of a board, from left to right.
fn outsides(b: &Board) -> Loops {
    let mut all: Loops = b.outline.iter().filter(|l| area(l) > 0.0).cloned().collect();
    all.sort_by(|a, b| bounds(a).unwrap()[0].x.total_cmp(&bounds(b).unwrap()[0].x));
    all
}

/// An outline for a board that has none.
fn beside_keys(switches: &[BoardSwitch]) -> Loops {
    let cells: Vec<_> = switches.iter().map(|s| boxed(s.at, s.size * kind_of(s.kind).cell, s.turn)).collect();
    // Small gaps between blocks of keys are filled.
    if cells.is_empty() { vec![] } else { loops_of(&grow(&grow(&union(&cells), 12.0, true), -12.0, true)) }
}

fn mirrored(c: &Case) -> Case {
    let flip = |p: DVec2| DVec2::new(-p.x, p.y);
    let mut c = c.clone();
    c.board.mirror();
    c.openings.iter_mut().for_each(|o| (o.at, o.way) = (flip(o.at), flip(o.way)));
    c.posts.iter_mut().for_each(|p| p.at = flip(p.at));
    c
}

/// Only what belongs to one of two boards in the same file. Plugs and posts
/// can be outside of their board, so each goes with the nearest one.
fn only(c: &Case, outside: &[DVec2]) -> Case {
    let (own, all): (Loops, Vec<Loops>) = (vec![outside.to_vec()], outsides(&c.board).into_iter().map(|l| vec![l]).collect());
    let mut c = c.clone();
    let far = |p: DVec2, l: &Loops| if inside(p, l) { 0.0 } else { to_edge(p, &l[0]) };
    let here = |p: DVec2| inside(p, &own) || all.iter().all(|l| far(p, &own) <= far(p, l));
    c.board.outline.retain(|l| here(l[0]));
    c.board.holes.retain(|h| here(h.at));
    c.board.switches.retain(|s| here(s.at));
    c.board.parts.retain(|p| here(p.at));
    c.board.low.iter_mut().for_each(|l| l.retain(|p| here(p.at)));
    c.openings.retain(|o| here(o.at));
    c.posts.retain(|p| here(p.at));
    c
}

// ---- Shapes ----

type Made<T> = Result<T, String>;

fn ok(m: Manifold) -> Made<Manifold> {
    m.status().map_err(|e| format!("These shapes could not be combined: {e}"))?;
    Ok(m)
}
fn column(area: &CrossSection, [low, high]: [f64; 2], color: u8) -> Made<Manifold> {
    if area.is_empty() || high - low < 1e-6 { Ok(Manifold::empty()) } else { slab(loops_of(area), low, high, color) }
}
fn round(at: DVec2, across: f64, z: [f64; 2], color: u8) -> Made<Manifold> {
    slab(circle(at, across / 2.0), z[0], z[1], color)
}
/// Keeps what is on the far side of a plane.
fn above(m: &Manifold, n: DVec3, at: f64) -> Manifold {
    m.trim_by_plane(n.to_array(), at)
}
fn moved(m: &Manifold, a: &DAffine3) -> Manifold {
    let (x, t) = (a.matrix3, a.translation);
    m.transform(&[x.x_axis.x, x.x_axis.y, x.x_axis.z, x.y_axis.x, x.y_axis.y, x.y_axis.z, x.z_axis.x, x.z_axis.y, x.z_axis.z, t.x, t.y, t.z])
}
fn union(list: &[CrossSection]) -> CrossSection {
    CrossSection::batch_union(list)
}
fn rect(at: DVec2, size: DVec2, turn: f64) -> Loops {
    let (h, way) = (size / 2.0, DVec2::from_angle(turn.to_radians()));
    vec![[-h, DVec2::new(h.x, -h.y), h, DVec2::new(-h.x, h.y)].map(|p| at + way.rotate(p)).into()]
}
fn boxed(at: DVec2, size: DVec2, turn: f64) -> CrossSection {
    section(&rect(at, size, turn))
}
fn disc(at: DVec2, across: f64) -> CrossSection {
    section(&circle(at, across / 2.0))
}

/// Gives the outward corners this radius, and the inward ones a smaller one.
fn soften(s: &CrossSection, r: f64) -> CrossSection {
    if r < 0.05 {
        return s.clone();
    }
    let out = grow(&grow(s, -r, true), r, false);
    let inward = (r / 2.0).min(4.0);
    grow(&grow(&out, inward, true), -inward, false).simplify(0.002)
}

/// Every corner moved inward by this much. The number of corners stays.
fn inset(l: &[DVec2], by: f64) -> Vec<DVec2> {
    let n = l.len();
    (0..n)
        .map(|i| {
            let (a, p, b) = (l[(i + n - 1) % n], l[i], l[(i + 1) % n]);
            let (u, v) = ((p - a).normalize_or_zero().perp(), (b - p).normalize_or_zero().perp());
            let sum = u + v;
            p + sum * (2.0 * by / sum.length_squared().max(0.5))
        })
        .collect()
}

/// A block with its upper edge beveled or rounded.
fn edged(area: &CrossSection, [low, high]: [f64; 2], style: &str, size: f64, color: u8) -> Made<(Manifold, bool)> {
    let loops = loops_of(area);
    let plain = |loops: Loops| slab(loops, low, high, color);
    let steps: Vec<(f64, f64)> = match style {
        "chamfer" => vec![(0.0, size), (size, 0.0)],
        "round" => (0..=6).map(|i| (i as f64 / 6.0 * std::f64::consts::FRAC_PI_2).sin_cos()).map(|(s, c)| (size * (1.0 - c), size * (1.0 - s))).collect(),
        _ => return Ok((plain(loops)?, true)),
    };
    // Tight corners have no room for a wide edge.
    let wanted = grow(area, -size, true).area();
    let top: Loops = loops.iter().map(|l| inset(l, size)).collect();
    let got: f64 = top.iter().map(|l| crate::planar::area(l)).sum();
    if (got - wanted).abs() > wanted.abs() * 0.005 + 1.0 || (section(&top).area() - got).abs() > 0.5 {
        return Ok((plain(loops)?, false));
    }
    let slices = std::iter::once((low, loops.clone())).chain(steps.iter().map(|(in_by, down)| (high - down, loops.iter().map(|l| inset(l, *in_by)).collect())));
    let made = loft(&slices.collect::<Vec<_>>(), color).ok().filter(|m| m.status().is_ok() && !m.is_empty());
    match made {
        Some(m) => Ok((m, true)),
        None => Ok((plain(loops)?, false)),
    }
}

/// How far from a point an outline is in some direction, for every crossing.
fn crossings(from: DVec2, way: DVec2, loops: &Loops) -> Vec<f64> {
    let mut all: Vec<f64> = loops
        .iter()
        .flat_map(|l| (0..l.len()).map(move |i| (l[i], l[(i + 1) % l.len()])))
        .filter_map(|(a, b)| {
            let d = b - a;
            let k = way.perp_dot(d);
            let along = (a - from).perp_dot(way) / k;
            (k.abs() > 1e-9 && (-1e-9..=1.0 + 1e-9).contains(&along)).then(|| (a - from).perp_dot(d) / k)
        })
        .collect();
    all.sort_by(f64::total_cmp);
    all
}

/// Spots along a line around the board: first near the corners, then wherever
/// the gap is largest.
fn around(line: &Loops, apart: f64, most: usize, free: &dyn Fn(DVec2) -> bool) -> Vec<DVec2> {
    let mut candidates = vec![];
    for l in line.iter().filter(|l| area(l) > 0.0) {
        for i in 0..l.len() {
            let (a, b) = (l[i], l[(i + 1) % l.len()]);
            let n = (a.distance(b) / 1.0).ceil().max(1.0) as usize;
            candidates.extend((0..n).map(|k| a.lerp(b, k as f64 / n as f64)).filter(|p| free(*p)));
        }
    }
    let Some([low, high]) = bounds(&candidates) else { return vec![] };
    let mut out: Vec<DVec2> = vec![];
    for corner in [low, DVec2::new(high.x, low.y), high, DVec2::new(low.x, high.y)] {
        let p = candidates.iter().min_by(|a, b| a.distance(corner).total_cmp(&b.distance(corner))).unwrap();
        if out.iter().all(|o| o.distance(*p) > 15.0) {
            out.push(*p);
        }
    }
    while out.len() < most {
        let gap = |p: &DVec2| out.iter().map(|o| o.distance(*p)).fold(f64::MAX, f64::min);
        let Some(p) = candidates.iter().max_by(|a, b| gap(a).total_cmp(&gap(b))).filter(|p| gap(p) > apart / 2.0) else { break };
        out.push(*p);
    }
    out
}

/// The corners of a line, each moved along it to where nothing is in the way.
fn beside(line: &Loops, free: &dyn Fn(DVec2) -> bool) -> Vec<DVec2> {
    let all: Vec<DVec2> = line.iter().filter(|l| area(l) > 0.0).flat_map(|l| (0..l.len()).flat_map(|i| {
        let (a, b) = (l[i], l[(i + 1) % l.len()]);
        let n = a.distance(b).ceil().max(1.0) as usize;
        (0..n).map(move |k| a.lerp(b, k as f64 / n as f64))
    })).filter(|p| free(*p)).collect();
    around(line, 1e9, 4, &|_| true).into_iter().filter_map(|c| all.iter().copied().min_by(|a, b| a.distance(c).total_cmp(&b.distance(c)))).collect()
}

// ---- One case ----

/// A long key that gets a stabilizer.
struct Long {
    at: DVec2,
    /// At 0 its wire is at the front.
    turn: f64,
    /// From its middle to each stem.
    half: f64,
    units: f64,
}

impl Long {
    /// What is this far along the key and across it.
    fn area(&self, [x0, x1]: [f64; 2], [y0, y1]: [f64; 2]) -> CrossSection {
        let way = DVec2::from_angle(self.turn.to_radians());
        boxed(self.at + way.rotate(DVec2::new(x0 + x1, y0 + y1) / 2.0), DVec2::new(x1 - x0, y1 - y0), self.turn)
    }
    /// The same around each of its stems.
    fn sides(&self, out: f64, across: [f64; 2]) -> CrossSection {
        self.area([-self.half - out, -self.half + out], across).union(&self.area([self.half - out, self.half + out], across))
    }
    /// Puts something that is made around x = y = 0 on the board.
    fn place(&self, m: &Manifold, along: f64, board: f64) -> Manifold {
        let way = DVec2::from_angle(self.turn.to_radians());
        let at = (self.at + way * along).extend(board);
        moved(m, &DAffine3::from_rotation_translation(DQuat::from_rotation_z(self.turn.to_radians()), at))
    }
    /// The room for the wire between the housings.
    fn wire(&self) -> CrossSection {
        self.area([3.4 - self.half, self.half - 3.4], [-8.8, -7.1])
    }
}

/// All sizes of one half, worked out before anything is built.
struct Plan<'a> {
    case: &'a Case,
    g: &'a Given<'a>,
    kind: Kind,
    hold: &'a str,
    fasten: &'a str,
    screw: Screw,
    /// How thick the plate is, or 0 if there is none.
    plate: f64,
    lip: f64,
    /// Around the board, as far as the lip reaches, and around the caps.
    inner: CrossSection,
    within: CrossSection,
    ledge: CrossSection,
    caps: CrossSection,
    /// Before and after its corners are rounded.
    square: CrossSection,
    outer: CrossSection,
    /// The board from top to bottom, and the lowest the inside goes level.
    board: [f64; 2],
    space: f64,
    /// Where the case ends below a top frame, and where everything ends.
    deck: f64,
    rim: f64,
    /// How it is turned to stand on the table, and the table as a plane.
    stand: DQuat,
    table: (DVec3, f64),
    /// The plane at the bottom of the case, which is the table for a wedge.
    base: (DVec3, f64),
    notes: Vec<String>,
    /// Where the screws go. Asked for often, so it is only worked out once.
    spots: OnceCell<Vec<Spot>>,
}

impl<'a> Plan<'a> {
    fn new(case: &'a Case, g: &'a Given<'a>, sketch: Option<&Loops>, middle: f64) -> Made<Self> {
        let n = |k: &str| g.number(k);
        let mut notes = vec![];
        let b = &case.board;
        let outline: Loops = outsides(b);
        if outline.is_empty() {
            return Err("This board has no outline.".into());
        }
        let on: Vec<&BoardSwitch> = b.switches.iter().filter(|s| s.on).collect();
        let count = |k: SwitchKind| on.iter().filter(|s| s.kind == k).count();
        let main = [SwitchKind::Mx, SwitchKind::Choc, SwitchKind::Alps].into_iter().max_by_key(|k| (count(*k), *k == SwitchKind::Mx)).unwrap();
        let kind = kind_of(main);
        let hold = g.text("hold");
        let ring = hold != "posts";
        let fasten = if matches!(hold, "top" | "gasket") { g.text("into") } else { g.text("fasten") };
        let screw = SCREWS.iter().find(|s| s.0 == g.text("screw")).unwrap().1;
        let mut plate = if ring || g.on("plate") { n("thick") } else { 0.0 };
        if plate > kind.stack - 0.3 {
            plate = kind.stack - 0.3;
            notes.push(format!("The plate is {plate:.1} mm thick. More does not fit, because its top is only {} mm above the board with these switches.", kind.stack));
        }

        let inner = grow(&section(&outline), n("around"), true);
        let mut lip = if ring { n("lip") } else { 0.0 };
        if ring && fasten != "snap" && lip < screw.head + 0.4 {
            lip = screw.head + 0.4;
            notes.push(format!("The lip is {lip:.1} mm wide, because {} screws need that much. Smaller screws need less.", screw.name));
        }
        // Caps are smaller than what they take up, so half of the gap is there already.
        let room = n("capRoom") - 0.4;
        let cells: Vec<CrossSection> = on.iter().map(|s| boxed(s.at, s.size * kind_of(s.kind).cell + DVec2::splat(2.0 * room), s.turn)).collect();
        let caps = if cells.is_empty() { CrossSection::empty() } else { grow(&grow(&union(&cells), 2.5, true), -2.5, true) };
        // A place without a key between others stays open. A block there would be loose.
        let caps = section(&loops_of(&caps).into_iter().filter(|l| area(l) > 0.0).collect());
        // Under a top frame the screws have to stay clear of the opening for the caps.
        let boss = if fasten == "insert" { screw.insert[1] } else { screw.plastic[1] };
        let within = if matches!(hold, "top" | "gasket") && !caps.is_empty() { inner.union(&grow(&caps, boss / 2.0 - lip / 2.0, true)) } else { inner.clone() };
        let ledge = if ring { grow(&within, lip, true) } else { inner.clone() };
        let need = ledge.union(&caps);
        let wall = n("wall");
        let square = match sketch {
            Some(own) => section(own),
            None => grow(&need, wall, true),
        };
        let keep = grow(&need, if sketch.is_some() { 1.0 } else { (wall * 0.6).max(1.0) }, true);
        let short = keep.difference(&square);
        if short.area() > 0.5 {
            let c = bounds(loops_of(&short).iter().flatten()).map_or(DVec2::ZERO, |[a, b]| (a + b) / 2.0);
            return Err(format!("Your outline is too small near x {:.0}, y {:.0} mm. It has to go around the board and the lip with at least 1 mm to spare.", c.x, c.y));
        }
        let wanted = n("corner");
        let mut r = wanted;
        let mut outer = soften(&square, r);
        while r > 0.1 && keep.difference(&outer).area() > 0.01 {
            r *= 0.85;
            outer = soften(&square, r);
        }
        if r < wanted - 0.01 {
            notes.push(format!("The corners have a radius of {r:.1} mm. More would cut into the space for the board."));
        }
        if loops_of(&outer).iter().filter(|l| area(l) > 0.0).count() != 1 {
            return Err("The outside of the case has to be one closed line.".into());
        }

        let board = [-kind.stack, -kind.stack - b.thickness];
        let space = board[1] - n("under");
        let gasket = if hold == "gasket" { n("gasket") } else { 0.0 };
        let deep = if fasten == "insert" { screw.insert_deep } else { 4.0 };
        let deck = match hold {
            "top" => 0.0,
            "gasket" => gasket,
            // The bumps that hold the plate need a wall behind them.
            "lip" if fasten == "snap" => n("rim").max(2.5),
            _ => n("rim"),
        };
        if hold == "lip" && deck > n("rim") + 0.01 {
            notes.push(format!("The edge is {deck:.1} mm above the plate, because the snaps need that much."));
        }
        let rim = if matches!(hold, "top" | "gasket") { n("rim").max(deck + deep + 1.0) } else { deck };
        if matches!(hold, "top" | "gasket") && rim > n("rim") + 0.01 {
            notes.push(format!("The top frame ends {rim:.1} mm above the plate, because the screws need that much."));
        }

        let tent = if g.text("half") == "one" { 0.0 } else { n("tent") };
        let stand = DQuat::from_rotation_x(n("tilt").to_radians()) * DQuat::from_rotation_y((-middle * tent).to_radians());
        let up = stand.inverse() * DVec3::Z;
        let low = space - n("floor") - n("lift");
        let lowest = |up: DVec3| loops_of(&outer).iter().flatten().map(|p| up.dot(p.extend(low))).fold(f64::MAX, f64::min);
        let table = (up, lowest(up));
        let base = if g.text("by") == "feet" { (DVec3::Z, low) } else { table };
        Ok(Self { case, g, kind, hold, fasten, screw, plate, lip, inner, within, ledge, caps, square, outer, board, space, deck, rim, stand, table, base, notes, spots: OnceCell::new() })
    }

    fn n(&self, k: &str) -> f64 {
        self.g.number(k)
    }
    fn ring(&self) -> bool {
        self.hold != "posts"
    }
    fn framed(&self) -> bool {
        matches!(self.hold, "top" | "gasket")
    }
    /// The hole that a screw or its insert goes into, and how deep it is.
    fn thread(&self) -> (f64, f64) {
        match self.fasten {
            "insert" => (self.screw.insert[0], self.screw.insert_deep + 1.0),
            _ => (self.screw.plastic[0], 7.0),
        }
    }
    /// Around a hole for a screw.
    fn boss(&self) -> f64 {
        if self.fasten == "insert" { self.screw.insert[1] } else { self.screw.plastic[1] }
    }
    /// How high a plane is at a place.
    fn at(plane: (DVec3, f64), p: DVec2) -> f64 {
        (plane.1 - plane.0.truncate().dot(p)) / plane.0.z
    }
    /// The floor inside.
    fn floor(&self) -> (DVec3, f64) {
        if self.g.text("by") == "case" && self.g.on("hollow") { (self.base.0, self.base.1 + self.n("floor") * self.base.0.z) } else { (DVec3::Z, self.space) }
    }
    /// The height of the middle of an opening.
    fn up(&self, o: &Opening) -> f64 {
        self.board[0] + self.case.up_of(o, self.n("raised"))
    }
    /// Openings in a side that this place is in the way of.
    fn in_opening(&self, p: DVec2, room: f64) -> bool {
        self.case.openings.iter().filter(|o| o.face == Face::Side).any(|o| {
            let d = p - o.at;
            d.dot(o.way) > -4.0 && d.dot(o.way) < 60.0 && d.perp_dot(o.way).abs() < o.size.x.max(o.grip.x) / 2.0 + room
        })
    }

    /// The parts as they really are, with their bodies above the board, or
    /// below it if the height is negative.
    fn parts(&self) -> Vec<(&BoardPart, CrossSection, f64)> {
        let raised = |p: &BoardPart| if p.what == PartKind::Controller { self.n("raised") } else { 0.0 };
        self.case.board.parts.iter().map(|p| (p, boxed(p.at, p.size, p.turn), (p.high + raised(p)) * if self.case.under(p) { -1.0 } else { 1.0 })).collect()
    }

    /// What reaches over the edge of the board, and how low it is. The board
    /// comes in from above, so the wall is open from there on.
    fn cut_parts(&self) -> Vec<(CrossSection, f64)> {
        let over = |(p, a, high): (&BoardPart, CrossSection, f64)| {
            let raised = if p.what == PartKind::Controller { self.n("raised") } else { 0.0 };
            (a.difference(&self.inner).area() > 0.05).then(|| (grow(&a, 0.4, true).difference(&self.inner), if high < 0.0 { self.board[1] + high } else { self.board[0] + raised } - 0.3))
        };
        self.parts().into_iter().filter_map(over).collect()
    }

    // ---- Where the screws go ----

    fn spots(&self) -> Vec<Spot> {
        self.spots.get_or_init(|| self.find_spots()).clone()
    }
    fn find_spots(&self) -> Vec<Spot> {
        let mut out = vec![];
        if self.hold == "posts" {
            out.extend(self.case.posts.iter().map(|p| Spot { at: p.at, size: self.post_size(p), what: if p.hole > 0.0 { "post" } else { "support" } }));
        }
        if !self.ring() {
            return out;
        }
        let line = loops_of(&grow(&self.within, self.lip / 2.0, true));
        let clear = self.boss() / 2.0 + 1.0;
        if !self.framed() {
            if self.fasten != "snap" {
                out.extend(around(&line, 90.0, 12, &|p| !self.in_opening(p, clear)).into_iter().map(|at| Spot { at, size: self.boss(), what: "plate" }));
            }
            return out;
        }
        let high = loops_of(&grow(&union(&self.high_top()), self.boss() / 2.0, true));
        let frame = around(&line, 110.0, 10, &|p| !self.in_opening(p, clear) && !inside(p, &high));
        let far = |p: DVec2, from: &[DVec2], d: f64| from.iter().all(|f| f.distance(p) > d);
        // A tab is 16 mm wide, and the pillars of the frame are as wide as the lip.
        let apart = if self.hold == "gasket" { (9.5 + self.lip / 2.0).max(18.0) } else { 18.0 };
        // Thin strips beside the openings go as well, so tabs keep away from both.
        let wide: Vec<_> = if self.hold == "gasket" { self.high_parts().iter().chain(&self.stab_openings()).map(|h| grow(h, 2.6, true)).collect() } else { vec![] };
        let plate = around(&line, 80.0, 12, &|p| !self.in_opening(p, clear + 4.0) && !inside(p, &high) && far(p, &frame, apart) && (self.hold == "top" || (self.straight(p, &line, 8.0, 0.8) && self.neck(p, &line, &wide))));
        out.extend(frame.into_iter().map(|at| Spot { at, size: self.boss(), what: "frame" }));
        out.extend(plate.into_iter().map(|at| Spot { at, size: self.boss(), what: if self.hold == "top" { "plate" } else { "tab" } }));
        out
    }

    /// Whether the line goes on here almost straight, this far to both sides.
    fn straight(&self, p: DVec2, line: &Loops, reach: f64, off: f64) -> bool {
        let Some((_, way)) = nearest(p, line) else { return false };
        [-reach, reach].iter().all(|d| nearest(p + way.perp() * *d, line).is_some_and(|(q, w)| q.distance(p + way.perp() * *d) < off && w.dot(way) > 0.97))
    }

    /// The openings in the plate above high parts.
    fn high_parts(&self) -> Vec<CrossSection> {
        if !self.g.on("open") {
            return vec![];
        }
        let space = -self.plate - self.board[0];
        self.parts().into_iter().filter(|(_, _, high)| *high > space - 0.3).map(|(_, a, _)| grow(&a, 1.0, true)).collect()
    }

    /// What the top frame has room for above high parts.
    fn high_top(&self) -> Vec<CrossSection> {
        self.parts().into_iter().filter(|(_, _, high)| self.board[0] + high > self.deck - 0.3).map(|(_, a, _)| grow(&a, 1.0, true)).collect()
    }

    /// Whether a tab here is held by enough of the plate behind it, beside
    /// these openings.
    fn neck(&self, p: DVec2, line: &Loops, wide: &[CrossSection]) -> bool {
        let Some((_, way)) = nearest(p, line) else { return false };
        let own = boxed(p - way * (self.lip / 2.0 + 1.5), DVec2::new(18.0, 9.0 + self.lip), way.to_angle().to_degrees() - 90.0);
        wide.iter().all(|h| own.intersection(h).area() < 0.01)
    }

    fn post_size(&self, p: &Post) -> f64 {
        match (p.hole > 0.0, self.fasten) {
            (true, "snap") => p.hole + 3.0,
            (true, _) => self.boss(),
            _ => 5.0,
        }
    }

    /// Holes that go down to the floor: where, how wide, and whether a screw
    /// goes in from below.
    fn screws_below(&self) -> Vec<(DVec2, f64, bool)> {
        let hole = self.thread().0;
        let of = |s: Spot| match s.what {
            "frame" => Some((s.at, self.screw.head + 0.6, true)),
            "post" if self.fasten != "snap" => Some((s.at, hole, false)),
            "plate" if self.hold == "lip" => Some((s.at, hole, false)),
            _ => None,
        };
        self.spots().into_iter().filter_map(of).collect()
    }

    fn pads(&self) -> Vec<DVec2> {
        let pad = self.n("pad");
        if pad < 1.0 {
            return vec![];
        }
        let line = loops_of(&grow(&self.outer, -(pad / 2.0 + 2.0), true));
        let holes = self.screws_below();
        beside(&line, &|p| holes.iter().all(|(at, across, _)| p.distance(*at) > (pad + across) / 2.0 + 1.0))
    }

    /// Where feet go, and how high each is in its middle.
    fn feet(&self) -> Vec<(DVec2, f64)> {
        if self.g.text("by") != "feet" {
            return vec![];
        }
        let holes = self.screws_below();
        let free = |p: DVec2| holes.iter().all(|(at, across, open)| p.distance(*at) > (if *open { FOOT } else { PEG + 0.3 } + across) / 2.0 + 1.0);
        let spots = beside(&loops_of(&grow(&self.outer, -FOOT / 2.0 - 1.0, true)), &free);
        spots.into_iter().map(|p| (p, self.base.1 - Self::at(self.table, p))).filter(|f| f.1 > 2.5).collect()
    }

    // ---- Stabilizers ----

    /// How the stabilizers are held, if they are made at all. Their heights
    /// are those of MX switches.
    fn mount(&self) -> Option<Mount> {
        if !self.g.on("stabParts") || self.kind.stack != kind_of(SwitchKind::Mx).stack {
            return None;
        }
        match self.g.text("stabs") {
            "board" => Some(Mount::Screws),
            "plate" if self.plate > 0.0 => Some(Mount::Plate),
            _ => None,
        }
    }

    /// The keys that get one. On the board they need its holes.
    fn long_keys(&self) -> Vec<Long> {
        let Some(mount) = self.mount() else { return vec![] };
        let fits = |s: &&BoardSwitch| s.on && s.kind == SwitchKind::Mx && (mount == Mount::Plate || s.bar.is_some());
        let all = self.case.board.switches.iter().filter(fits);
        all.filter_map(|s| Some(Long { at: s.at, turn: along(s), half: s.stabilizer?, units: s.size.max_element() })).collect()
    }

    fn stab_fit(&self) -> Fit {
        Fit { room: self.n("stabRoom"), cross: self.n("stabCross"), wire: self.n("stabWire"), plate: self.plate.min(1.5), board: self.case.board.thickness, ..Default::default() }
    }

    /// The openings above housings that stand on the board.
    fn stab_openings(&self) -> Vec<CrossSection> {
        if self.mount() == Some(Mount::Screws) { self.long_keys().iter().map(|l| l.sides(3.6, [-10.3, 9.0])).collect() } else { vec![] }
    }

    /// What the housings take up above the board, and their hooks and the
    /// washers of their screws below it.
    fn stab_areas(&self, l: &Long) -> [CrossSection; 2] {
        if self.mount() == Some(Mount::Plate) {
            return [l.sides(3.4, [-9.7, 6.5]), CrossSection::empty()];
        }
        let way = DVec2::from_angle(l.turn.to_radians());
        let washers = [-l.half, l.half].map(|x| disc(l.at + way.rotate(DVec2::new(x, STAB_SCREW)), STAB_WASHER));
        [l.sides(3.4, [-9.9, 8.8]), l.sides(1.2, [-10.75, -6.45]).union(&union(&washers))]
    }

    /// What there is to say about stabilizers that are made, or cannot be.
    fn stab_notes(&self) -> Vec<String> {
        let mut out = vec![];
        let (stabs, long) = (self.g.text("stabs"), |mx: bool| self.case.board.switches.iter().any(|s| s.on && s.stabilizer.is_some() && (s.kind == SwitchKind::Mx) == mx));
        if !self.g.on("stabParts") || stabs == "none" {
            return out;
        }
        if long(false) || (long(true) && self.kind.stack != kind_of(SwitchKind::Mx).stack) {
            out.push("Stabilizers are only made for MX switches.".into());
        }
        if stabs == "plate" && self.plate == 0.0 && long(true) {
            out.push("Without a plate there is nothing to clip the stabilizers into.".into());
        }
        if self.plate > 0.0 && !self.stab_openings().is_empty() {
            out.push("The openings for these stabilizers are larger than for bought ones.".into());
        }
        let b = &self.case.board;
        if b.low.is_none() && !(b.holes.is_empty() && b.parts.is_empty()) && !self.long_keys().is_empty() {
            out.push("The small parts of this board are not known. Look whether any are under the stabilizers.".into());
        }
        out
    }

    // ---- The pieces ----

    fn build_case(&mut self) -> Made<Manifold> {
        let color = self.g.color("color");
        let (style, size) = (self.g.text("edge"), self.n("edgeSize").min(self.n("wall") - 0.8));
        let style = if self.framed() || size < 0.15 { "square" } else { style };
        let (body, fits) = edged(&self.outer, [-FAR, self.deck], style, size, color)?;
        if !fits {
            self.notes.push("The upper edge is sharp, because the corners are too tight for this size.".into());
        }
        let mut body = above(&body, self.base.0, self.base.1);
        let floor = self.floor();
        body = body.difference(&above(&column(&self.inner, [-FAR, FAR], color)?, floor.0, floor.1));

        let gasket = if self.hold == "gasket" { self.n("gasket") } else { 0.0 };
        let shelf = match self.hold {
            "top" => -self.plate - self.screw.head_high - 0.5,
            _ => -self.plate - gasket,
        };
        // Above the lip, and around caps that reach over the edge of the board.
        let wide = if self.framed() { self.ledge.clone() } else { self.ledge.union(&self.caps) };
        let from = if self.ring() { shelf } else { -self.plate.max(0.5) };
        body = body.difference(&column(&wide, [from, FAR], color)?);
        for (area, low) in self.cut_parts() {
            body = body.difference(&column(&area, [low, FAR], color)?);
        }

        let (hole, deep) = self.thread();
        for s in self.spots() {
            let low = Self::at(self.base, s.at) - 5.0;
            let drill = |across: f64, z: [f64; 2]| round(s.at, across, z, color);
            match s.what {
                "post" | "support" => {
                    let post = above(&round(s.at, s.size, [low, self.board[1]], color)?, self.base.0, self.base.1);
                    body = body.union(&post);
                    if s.what == "support" {
                        continue;
                    }
                    if self.fasten == "snap" {
                        let across = self.case.posts.iter().find(|p| p.at == s.at).map_or(3.0, |p| p.hole);
                        body = body.union(&self.snap_post(s.at, across, color)?);
                        continue;
                    }
                    let bottom = (self.board[1] - deep).max(Self::at(self.base, s.at) + 1.0);
                    body = body.difference(&drill(hole, [bottom, FAR])?);
                }
                "plate" if self.hold == "lip" => {
                    let bottom = (shelf - deep).max(Self::at(self.base, s.at) + 1.0);
                    body = body.difference(&drill(hole, [bottom, shelf + 1.0])?);
                }
                "frame" => {
                    // A pillar through the space for the plate, with the screw from below.
                    let pillar = disc(s.at, s.size.max(self.lip + 0.6)).intersection(&grow(&self.outer, -0.5, true)).difference(&self.inner);
                    body = body.union(&column(&pillar, [shelf - 1.0, self.deck], color)?);
                    body = body.difference(&drill(self.screw.clear, [low, FAR])?);
                    let seat = self.seat(s.at);
                    body = body.difference(&drill(self.screw.head + 0.6, [low, seat])?);
                }
                _ => {}
            }
        }
        if self.hold == "lip" && self.fasten == "snap" {
            body = body.union(&self.bumps(color)?);
        }
        let deep = self.n("padDeep").min(self.n("floor") - 0.8);
        let feet = self.feet();
        for p in self.pads().into_iter().filter(|p| feet.iter().all(|f| f.0.distance(*p) > self.n("pad") + FOOT)) {
            let (up, at) = self.base;
            let turn = DAffine3::from_rotation_translation(DQuat::from_rotation_arc(DVec3::Z, up), p.extend(Self::at((up, at), p)));
            body = body.difference(&moved(&round(DVec2::ZERO, self.n("pad"), [-3.0, deep], color)?, &turn));
        }
        for (p, _) in &feet {
            body = body.difference(&round(*p, PEG + 0.3, [self.base.1 - 1.0, self.base.1 + self.n("floor") - 0.8], color)?);
        }
        ok(body.difference(&self.tunnels(color, Face::Side)?).difference(&self.tunnels(color, Face::Bottom)?))
    }

    /// What the head of a screw through the case rests on. It is higher in a
    /// low case, so that the head is inside, but stays below the lip.
    fn seat(&self, at: DVec2) -> f64 {
        let lip = -self.plate - if self.hold == "gasket" { self.n("gasket") } else { self.screw.head_high + 0.5 };
        (self.deck - 8.0).max((self.ground(at) + self.screw.head_high + 0.2).min(lip - 1.0)).max(Self::at(self.base, at) + 1.0)
    }
    /// The highest place of the underside around such a head.
    fn ground(&self, at: DVec2) -> f64 {
        circle(at, self.screw.head / 2.0 + 0.3).iter().flatten().map(|p| Self::at(self.base, *p)).fold(f64::MIN, f64::max)
    }

    /// A pin with two springy halves that goes through the board.
    fn snap_post(&self, at: DVec2, hole: f64, color: u8) -> Made<Manifold> {
        let (low, top) = (self.board[1] - 1.0, self.board[0] + 0.15);
        let thin = hole - 0.4;
        let wide = hole + 0.5;
        let profile = [(low, thin), (top, thin), (top + 0.35, wide), (top + 0.7, wide), (top + 2.2, thin - 0.8)];
        let pin = crate::parts::turned([at; 2], &profile.map(|(z, d)| (z, d / 2.0)), color)?;
        let slot = boxed(at, DVec2::new(hole * 0.28, wide + 1.0), 0.0);
        Ok(pin.difference(&column(&slot, [low + 1.2, top + 3.0], color)?))
    }

    fn bump_spots(&self) -> Vec<DVec2> {
        let line = loops_of(&self.ledge);
        around(&line, 70.0, 12, &|p| !self.in_opening(p, 8.0) && self.straight(p, &line, 6.0, 0.35) && !self.caps_near(p))
    }

    /// Small bumps on the wall that hold the plate down.
    fn bumps(&self, color: u8) -> Made<Manifold> {
        let line = loops_of(&self.ledge);
        let mut all = Manifold::empty();
        for p in self.bump_spots() {
            let Some((_, way)) = nearest(p, &line) else { continue };
            let r = 0.9;
            let rod = Manifold::cylinder(10.0, r, r, 24, true);
            let turn = DMat3::from_cols(-way.extend(0.0), DVec3::Z, way.perp().extend(0.0));
            let turn = if turn.determinant() < 0.0 { DMat3::from_cols(way.extend(0.0), DVec3::Z, way.perp().extend(0.0)) } else { turn };
            let rod = moved(&rod, &DAffine3 { matrix3: turn, translation: (p + way * 0.3).extend(r + 0.1) });
            all = all.union(&rod);
        }
        let c = crate::color::rgba(color);
        Ok(all.set_properties(3, move |new, _, _| (0..3).for_each(|k| new[k] = c[k] as f64)))
    }
    fn caps_near(&self, p: DVec2) -> bool {
        inside(p, &loops_of(&grow(&self.caps, 1.0, true)))
    }

    /// Everything that the openings on one face cut away.
    fn tunnels(&self, color: u8, face: Face) -> Made<Manifold> {
        let (outer, inner) = (loops_of(&self.outer), loops_of(&self.inner));
        let mut all = Manifold::empty();
        for o in self.case.openings.iter().filter(|o| o.face == face) {
            let across = o.size.x.max(0.5);
            match face {
                Face::Bottom => all = all.union(&round(o.at, across, [-FAR, self.board[1] - 0.2], color)?),
                Face::Top => all = all.union(&round(o.at, across, [self.board[0] + 0.2, FAR], color)?),
                Face::Side => {
                    let Some(end) = crossings(o.at, o.way, &outer).into_iter().find(|t| *t > 0.0) else { continue };
                    let wall = crossings(o.at, o.way, &inner).into_iter().filter(|t| *t < end).fold(0.0, |a: f64, t| if t.abs() < 30.0 { a.min(t) } else { a });
                    // Its frame has x along the wall, y up and z outward.
                    let side = -o.way.perp();
                    let frame = DAffine3 { matrix3: DMat3::from_cols(-side.extend(0.0), DVec3::Z, o.way.extend(0.0)), translation: o.at.extend(self.up(o)) };
                    let frame = if frame.matrix3.determinant() < 0.0 { DAffine3 { matrix3: DMat3::from_cols(side.extend(0.0), DVec3::Z, o.way.extend(0.0)), ..frame } } else { frame };
                    let cut = |size: DVec2, z: [f64; 2]| -> Made<Manifold> {
                        let r = (size.min_element() / 2.0 - 0.05).min(1.6);
                        Ok(moved(&slab(rounded(size.x, size.y, r), z[0], z[1], color)?, &frame))
                    };
                    let ways = [(o.size, wall - 0.3), (o.grip.max(o.size), 1.0)];
                    for (size, from) in ways.into_iter().take(if o.grip.min_element() > 0.0 && end > 1.4 { 2 } else { 1 }) {
                        all = all.union(&cut(size, [from, end + 20.0])?);
                        // A thin bar above it would only break, so it is open there.
                        let top = self.up(o) + size.y / 2.0;
                        if !self.framed() && top > self.rim - 1.5 {
                            let up = boxed(DVec2::new(0.0, FAR / 2.0), DVec2::new(size.x, FAR), 0.0);
                            all = all.union(&moved(&column(&up, [from, end + 20.0], color)?, &frame));
                        }
                    }
                }
            }
        }
        Ok(all)
    }

    fn plate_area(&self) -> CrossSection {
        // The pillars of the frame, with a little room.
        let pillars: Vec<_> = self.spots().into_iter().filter(|s| s.what == "frame").map(|s| disc(s.at, s.size.max(self.lip + 0.6) + 1.0)).collect();
        match self.hold {
            "posts" => grow(&self.inner, -ROOM, true),
            "gasket" => {
                let (inner, ledge) = (grow(&self.inner, -ROOM, true), grow(&self.ledge, -0.5, true));
                let line = loops_of(&grow(&self.within, self.lip / 2.0, true));
                let tab = |s: Spot| {
                    let way = nearest(s.at, &line).map_or(DVec2::Y, |n| n.1);
                    boxed(s.at - way * 2.0, DVec2::new(16.0, self.lip + 6.0), way.to_angle().to_degrees() - 90.0).intersection(&ledge)
                };
                let tabs: Vec<_> = self.spots().into_iter().filter(|s| s.what == "tab").map(tab).collect();
                inner.union(&union(&tabs).difference(&union(&pillars)))
            }
            _ => {
                let all = grow(&self.ledge, -ROOM, true);
                if pillars.is_empty() { all } else { all.difference(&union(&pillars)) }
            }
        }
    }

    /// The holes in the plate: right through, those that only go into its
    /// lower side to leave room for the clips, and grooves there for wires.
    fn plate_holes(&self) -> [CrossSection; 3] {
        let (mut through, mut below, mut grooves) = (vec![], vec![], vec![]);
        let more = self.n("hole");
        let long_keys = self.long_keys();
        for s in self.case.board.switches.iter().filter(|s| s.on) {
            let k = kind_of(s.kind);
            let hole = k.hole + DVec2::splat(more);
            through.push(boxed(s.at, hole, s.raw_turn));
            if self.plate > k.clip + 0.05 {
                // MX has its clips in front and behind, the others at the sides.
                // Some boards turn an MX switch, so it gets room all around.
                // A Choc switch has two clips on each side, further apart.
                let wide = if s.kind == SwitchKind::Choc { 11.6 } else { CLIP_WIDE };
                below.push(boxed(s.at, DVec2::new(hole.x + 2.0 * CLIP_DEEP, wide), s.raw_turn));
                if s.kind == SwitchKind::Mx {
                    below.push(boxed(s.at, DVec2::new(CLIP_WIDE, hole.y + 2.0 * CLIP_DEEP), s.raw_turn));
                }
            }
            if let Some(half) = s.stabilizer.map(|half| stem_apart(s, half)) {
                let long = along(s);
                let way = DVec2::from_angle(long.to_radians());
                let put = |list: &mut Vec<CrossSection>, [x0, x1, y0, y1]: [f64; 4]| {
                    list.push(boxed(s.at + way.rotate(DVec2::new(x0 + x1, y0 + y1) / 2.0), DVec2::new(x1 - x0, y1 - y0), long));
                };
                let ours = long_keys.iter().any(|l| l.at == s.at);
                if ours && self.plate > 1.55 {
                    put(&mut grooves, [-half, half, -9.1, -6.8]);
                }
                match self.g.text("stabs") {
                    // Those that are made here need larger openings.
                    "board" if ours => {}
                    // One on the board only has to stay clear of the plate.
                    // Where its wire is cannot be told if the switch is turned the other way.
                    "board" => {
                        let across = s.bar.is_none() && (s.raw_turn - long).to_radians().cos().abs() < 0.1;
                        [-half, half].into_iter().for_each(|x| put(&mut through, [x - 3.6, x + 3.6, -8.3, if across { 8.3 } else { 6.3 }]))
                    }
                    "plate" => {
                        for (x, out) in [(-half, -1.0), (half, 1.0)] {
                            put(&mut through, [x - 3.375, x + 3.375, -6.6, 5.7]);
                            put(&mut through, [x - 1.65, x + 1.65, -8.0, 0.0]);
                            put(&mut through, [x.min(x + out * 4.2), x.max(x + out * 4.2), -0.51, 2.45]);
                            // Its clips need a thin plate as well.
                            if self.plate > 1.55 {
                                put(&mut below, [x - 4.4, x + 4.4, if ours { -10.2 } else { -9.0 }, 6.7]);
                            }
                        }
                        let [low, high] = if half < 12.0 { [-5.82, 4.88] } else { [-2.3, 2.3] };
                        put(&mut through, [-half, half, low, high]);
                    }
                    _ => {}
                }
            }
        }
        let mut wide = self.high_parts();
        wide.extend(self.stab_openings());
        if !wide.is_empty() {
            // A thin strip beside such an opening would only break off.
            let left = self.plate_area().difference(&union(&wide));
            let strong = grow(&grow(&left, -1.25, true), 1.25, true);
            through.extend(wide);
            through.push(left.difference(&grow(&strong, 0.02, true)));
        }
        for s in self.spots() {
            match s.what {
                "post" => {
                    let way = self.way_in(&s);
                    if !way.is_empty() {
                        through.push(way);
                    }
                }
                "plate" => through.push(disc(s.at, self.screw.clear)),
                _ => {}
            }
        }
        let all = |l: Vec<CrossSection>| if l.is_empty() { CrossSection::empty() } else { union(&l) };
        [all(through), all(below), all(grooves)]
    }

    /// The hole above a screw, without what the switches beside it need.
    fn way_in(&self, s: &Spot) -> CrossSection {
        let near = self.case.board.switches.iter().filter(|w| w.on && w.at.distance(s.at) < 20.0);
        let keep: Vec<_> = near.map(|w| boxed(w.at, kind_of(w.kind).hole + DVec2::splat(3.0), w.raw_turn)).collect();
        let hole = disc(s.at, if self.fasten == "snap" { s.size } else { self.screw.head + 1.0 });
        let hole = if keep.is_empty() { hole } else { hole.difference(&union(&keep)) };
        // A snap reaches up into the plate, so it needs all of its own width.
        if self.fasten == "snap" { hole.union(&disc(s.at, s.size - 1.9)) } else { hole }
    }

    fn build_plate(&mut self) -> Made<Manifold> {
        let color = self.g.color("plateColor");
        let area = self.plate_area();
        let [through, below, grooves] = self.plate_holes();
        let below = below.union(&grooves);
        let clip = -self.kind.clip;
        let mut plate = column(&area.difference(&through), [-self.plate, 0.0], color)?;
        if !below.is_empty() {
            plate = plate.difference(&column(&below, [-self.plate - 1.0, clip], color)?);
        }
        plate = plate.difference(&self.tunnels(color, Face::Side)?).difference(&self.tunnels(color, Face::Top)?);
        // Crumbs between two holes are of no use.
        let whole = plate.volume();
        let pieces: Vec<_> = plate.decompose().into_iter().filter(|p| p.volume() > whole * 0.02).collect();
        if pieces.len() > 1 {
            self.notes.push(format!("The plate is in {} pieces, because the openings above high parts cut through it.", pieces.len()));
        }
        ok(if pieces.len() > 1 { Manifold::batch_union(&pieces) } else { pieces.into_iter().next().unwrap_or(plate) })
    }

    fn build_top(&mut self) -> Made<Manifold> {
        let color = self.g.color("top");
        let (style, size) = (self.g.text("edge"), self.n("edgeSize").min(self.n("wall") - 0.8).min(self.rim - self.deck - 1.0));
        let (body, fits) = edged(&self.outer, [self.deck, self.rim], if size < 0.15 { "square" } else { style }, size, color)?;
        if !fits {
            self.notes.push("The upper edge is sharp, because the corners are too tight for this size.".into());
        }
        let mut body = body.difference(&column(&soften(&self.caps, 0.8), [self.deck - 1.0, FAR], color)?);
        let (hole, deep) = self.thread();
        for s in self.spots().into_iter().filter(|s| s.what != "tab") {
            body = body.difference(&round(s.at, hole, [self.deck - 1.0, (self.deck + deep).min(self.rim - 0.8)], color)?);
        }
        // Parts that are higher than the plate need room as well.
        let high: Vec<_> = self.parts().into_iter().filter(|(_, _, high)| self.board[0] + high > self.deck - 0.3).collect();
        for (_, a, h) in &high {
            let end = self.board[0] + h + 0.5;
            body = body.difference(&column(&grow(a, 1.0, true), [self.deck - 1.0, if end > self.rim - 0.8 { FAR } else { end }], color)?);
        }
        ok(body.difference(&self.tunnels(color, Face::Side)?).difference(&self.tunnels(color, Face::Top)?))
    }

    fn build_foot(&self, at: DVec2) -> Made<Manifold> {
        let color = self.g.color("feet");
        let foot = round(at, FOOT, [-FAR, self.base.1], color)?.union(&round(at, PEG, [self.base.1 - 1.0, self.base.1 + self.n("floor") - 1.2], color)?);
        ok(above(&foot, self.table.0, self.table.1))
    }

    /// How it stands on the table.
    fn standing(&self) -> Placement {
        Placement { pos: DVec3::Z * -self.table.1, rot: self.stand, scale: 1.0 }
    }

    // ---- Too large for the printer ----

    fn bed(&self) -> DVec2 {
        DVec2::new(self.n("bedX"), self.n("bedY"))
    }

    /// Where to split something this wide, if it has to be.
    fn seams(&self) -> Vec<f64> {
        let outer = loops_of(&self.outer);
        let Some([low, high]) = bounds(outer.iter().flatten()) else { return vec![] };
        let size = high - low;
        let fits = |s: DVec2| turned_to_fit(&rect(DVec2::ZERO, s, 0.0), self.bed()).is_some();
        let split = match self.g.text("split") {
            "never" => false,
            "always" => true,
            _ => turned_to_fit(&outer, self.bed()).is_none(),
        };
        if !split {
            return vec![];
        }
        // A part has room for the joints at both of its ends.
        let most = ((size.x / LEAST) as usize).min(MOST_PIECES);
        let count = (2..=most).find(|n| fits(DVec2::new(size.x / *n as f64 + 2.0 * LAP + 12.0, size.y)));
        let Some(count) = count.or((self.g.text("split") == "always").then_some(2)) else { return vec![] };
        // It stays away from screws, posts and openings.
        let avoid: Vec<(f64, f64)> = self
            .spots()
            .iter()
            .map(|s| (s.at.x, s.size / 2.0 + 2.0))
            .chain(self.case.openings.iter().map(|o| (o.at.x, o.size.x.max(o.grip.x) / 2.0 + 2.0)))
            .chain(self.pads().iter().map(|p| (p.x, self.n("pad") / 2.0 + 1.0)))
            .collect();
        let cost = |x: f64, ideal: f64| {
            let hit = avoid.iter().filter(|(at, r)| x < at + r && x + LAP + 7.0 > at - r).count();
            (x - ideal).abs() + 100.0 * hit as f64
        };
        let mut seams: Vec<f64> = vec![];
        for i in 1..count {
            let ideal = low.x + size.x * i as f64 / count as f64 - LAP / 2.0;
            // A peg must end before the next seam.
            let from = seams.last().map_or(f64::MIN, |s| s + 17.0);
            seams.extend((-24..=24).map(|k| ideal + k as f64 * 0.5).filter(|x| *x >= from).min_by(|a, b| cost(*a, ideal).total_cmp(&cost(*b, ideal))));
        }
        seams
    }

    /// The top is split at another place than the case, and between its screws.
    fn top_seams(&self, seams: &[f64]) -> Vec<f64> {
        let screws: Vec<f64> = self.spots().iter().filter(|s| s.what != "tab").map(|s| s.at.x).collect();
        let r = self.boss() / 2.0 + 0.5;
        let cost = |by: f64, x: f64| (by.abs() - 20.0).abs() + if by > 0.0 { 10.0 } else { 0.0 } + 100.0 * screws.iter().filter(|at| x < *at + r && x + LAP > *at - r).count() as f64;
        let mut out: Vec<f64> = vec![];
        for s in seams {
            let from = out.last().map_or(f64::MIN, |s| s + 17.0);
            let ways = (24..=56).flat_map(|k| [-0.5, 0.5].map(|d| k as f64 * d)).filter(|by| s + by >= from);
            out.push(s + ways.min_by(|a, b| cost(*a, s + a).total_cmp(&cost(*b, s + b))).unwrap_or(20.0));
        }
        out
    }

    /// Splits a body from left to right. Outside there is only a thin line,
    /// because each part reaches into the next behind the wall.
    fn parted(&self, body: Manifold, seams: &[f64], hidden: &dyn Fn(f64) -> Made<Manifold>, pegs: &[DVec3], color: u8) -> Made<Vec<Manifold>> {
        let room = self.n("joint");
        let mut rest = body;
        let mut out = vec![];
        for s in seams {
            let left = |m: &Manifold, x: f64| m.trim_by_plane([-1.0, 0.0, 0.0], -x);
            let right = |m: &Manifold, x: f64| m.trim_by_plane([1.0, 0.0, 0.0], x);
            let mut first = left(&rest, *s).union(&left(&rest, s + LAP).intersection(&hidden(0.0)?));
            let mut second = right(&rest, *s).difference(&left(&hidden(room)?, s + LAP + room));
            for p in pegs.iter().filter(|p| (p.x - s).abs() < 1e-6) {
                let rod = |d: f64, x: [f64; 2]| -> Made<Manifold> {
                    let turn = DAffine3 { matrix3: DMat3::from_cols(DVec3::Y, DVec3::Z, DVec3::X), translation: DVec3::new(0.0, p.y, p.z) };
                    Ok(moved(&round(DVec2::ZERO, d, x, color)?, &turn))
                };
                first = first.union(&rod(self.peg(), [s + LAP - 2.0, s + LAP + 5.0])?);
                // Below a thick floor the start of the peg is in the skin of the next part.
                second = second.difference(&rod(self.peg() + 2.0 * room + 0.1, [s + LAP - 2.0 - room, s + LAP + 5.6])?);
            }
            out.push(ok(first)?);
            rest = ok(second)?;
        }
        out.push(rest);
        // Splitting can leave slivers behind.
        let clean = |m: Manifold| {
            let whole = m.volume();
            let pieces: Vec<_> = m.decompose().into_iter().filter(|p| p.volume() > whole * 0.01).collect();
            Manifold::batch_union(&pieces)
        };
        Ok(out.into_iter().map(clean).collect())
    }

    fn peg(&self) -> f64 {
        if self.ring() { (self.lip - 3.0).clamp(2.0, 4.0) } else { (self.n("floor") + self.n("under") - 3.6).clamp(2.0, 4.0) }
    }

    /// Pegs for each seam of the case, and blocks around them where nothing
    /// is thick enough.
    fn case_pegs(&self, seams: &[f64], color: u8) -> Made<(Vec<DVec3>, Manifold)> {
        let (mut pegs, mut blocks) = (vec![], Manifold::empty());
        let peg = self.peg();
        let stabs: Vec<CrossSection> = self.long_keys().iter().map(|l| self.stab_areas(l)[1].clone()).filter(|a| !a.is_empty()).collect();
        for s in seams {
            if self.ring() {
                let line = loops_of(&grow(&self.inner, self.lip / 2.0, true));
                let screws = self.screws_below();
                let gasket = if self.hold == "gasket" { self.n("gasket") } else if self.hold == "top" { self.screw.head_high } else { 0.0 };
                for t in crossings(DVec2::new(*s, -2000.0), DVec2::Y, &line) {
                    let p = DVec2::new(*s, t - 2000.0);
                    let low = Self::at(self.base, p) + peg / 2.0 + 1.6;
                    let high = -self.plate - gasket - peg / 2.0 - 1.6;
                    // It has to go on straight for the whole length of the peg.
                    let solid = [0.0, LAP + 7.0].iter().all(|d| nearest(p + DVec2::X * *d, &line).is_some_and(|n| n.0.distance(p + DVec2::X * *d) < 0.3));
                    // The screws of the frame go all the way through the case.
                    let free = screws.iter().all(|(at, across, through)| {
                        let near = DVec2::new(at.x.clamp(s + LAP - 2.0, s + LAP + 5.6), p.y);
                        !through || near.distance(*at) > (across + peg) / 2.0 + 0.6
                    });
                    if high >= low && solid && free && !self.in_opening(p, 4.0) && !self.in_opening(p + DVec2::X * LAP, 4.0) {
                        pegs.push(p.extend(high.min(low + 6.0)));
                    }
                }
                continue;
            }
            // Blocks on the floor, with the board above them.
            let floor = self.floor();
            let size = DVec2::new(LAP + 16.0, peg + 4.0);
            let heights = |c: DVec2| {
                let ground = [-1.0, 1.0].map(|k| Self::at(self.base, c + DVec2::X * k * size.x / 2.0)).into_iter().fold(f64::MIN, f64::max);
                (ground, (ground + peg + 3.6).max(Self::at(floor, c) + 0.5).min(self.board[1] - 0.6))
            };
            let blocked = |c: DVec2| {
                let own = boxed(c, size + DVec2::splat(1.0), 0.0);
                let (ground, top) = heights(c);
                let hit = |a: &CrossSection, deep: f64| top > self.board[1] - deep - 0.3 && !own.intersection(a).is_empty();
                top - ground < peg + 2.4
                    || !own.difference(&self.inner).is_empty()
                    || self.case.posts.iter().any(|p| !own.intersection(&disc(p.at, self.post_size(p) + 1.0)).is_empty())
                    || self.case.openings.iter().any(|o| o.face == Face::Bottom && !own.intersection(&disc(o.at, o.size.x + 1.0)).is_empty())
                    || self.case.board.switches.iter().filter(|s| s.on).any(|s| {
                        let deep = kind_of(s.kind).under[s.hotswap as usize] + 1.6 - self.case.board.thickness;
                        under_switch(s).iter().any(|a| hit(a, deep))
                    })
                    || stabs.iter().any(|a| hit(a, STAB_UNDER - 0.3))
                    || self.parts().iter().any(|(p, a, high)| if *high < 0.0 { hit(a, -high) } else { p.what == PartKind::Controller && hit(a, 1.5) })
            };
            let Some([low, high]) = bounds(loops_of(&self.inner).iter().flatten()) else { continue };
            let spots: Vec<f64> = (0..).map(|i| low.y + i as f64 * 2.0).take_while(|y| *y < high.y).filter(|y| !blocked(DVec2::new(s + LAP / 2.0, *y))).collect();
            let (Some(a), Some(b)) = (spots.first(), spots.last()) else { continue };
            for y in if b - a > 12.0 { vec![*a, *b] } else { vec![*a] } {
                let c = DVec2::new(s + LAP / 2.0, y);
                let (ground, top) = heights(c);
                blocks = blocks.union(&above(&column(&boxed(c, size, 0.0), [-FAR, top], color)?, self.base.0, self.base.1));
                pegs.push(DVec3::new(*s, y, (ground + top) / 2.0));
            }
        }
        Ok((pegs, blocks))
    }

    /// A way from front to back through the plate that no opening is in.
    fn plate_path(&self, area: &CrossSection, near: f64) -> Option<Vec<DVec2>> {
        let [low, high] = bounds(loops_of(area).iter().flatten())?;
        let [through, below, grooves] = self.plate_holes();
        let holes = loops_of(&grow(&through.union(&below), 1.0, true));
        // The plate goes on above a groove, so a cut may cross it, but not run along in it.
        let grooves = loops_of(&grow(&grooves, 1.0, true));
        let (cols, rows) = (81i32, ((high.y - low.y).ceil() as i32 + 5));
        let spot = |i: i32, j: i32| DVec2::new(near + (i - cols / 2) as f64, low.y - 2.0 + j as f64);
        let n = (cols * rows) as usize;
        let price: Vec<f64> = (0..rows).flat_map(|j| (0..cols).map(move |i| (i, j))).map(|(i, j)| {
            let p = spot(i, j);
            1.0 + (p.x - near).abs() * 0.03 + if inside(p, &holes) { 1e4 } else if inside(p, &grooves) { 3.0 } else { 0.0 }
        }).collect();
        let mut best = vec![f64::MAX; n];
        let mut from = vec![usize::MAX; n];
        let mut open = std::collections::BinaryHeap::new();
        for i in 0..cols as usize {
            best[i] = price[i];
            open.push((std::cmp::Reverse((price[i] * 1000.0) as u64), i));
        }
        while let Some((_, at)) = open.pop() {
            let (i, j) = ((at as i32) % cols, (at as i32) / cols);
            for (a, b) in [(i + 1, j), (i - 1, j), (i, j + 1), (i, j - 1)] {
                if a < 0 || b < 0 || a >= cols || b >= rows {
                    continue;
                }
                let k = (b * cols + a) as usize;
                // Turning costs a little, so the way has long straight parts.
                let bend = if from[at] != usize::MAX && (from[at] as i32 % cols == i) != (a == i) { 1.5 } else { 0.0 };
                let cost = best[at] + price[k] + bend;
                if cost < best[k] {
                    (best[k], from[k]) = (cost, at);
                    open.push((std::cmp::Reverse((cost * 1000.0) as u64), k));
                }
            }
        }
        let mut at = (0..cols).map(|i| ((rows - 1) * cols + i) as usize).min_by(|a, b| best[*a].total_cmp(&best[*b]))?;
        if best[at] > 1e4 {
            return None;
        }
        let mut path = vec![at];
        while from[at] != usize::MAX {
            at = from[at];
            path.push(at);
        }
        path.reverse();
        let path: Vec<DVec2> = path.into_iter().map(|k| spot(k as i32 % cols, k as i32 / cols)).collect();
        // Only the corners matter.
        let keep = |i: usize| i == 0 || i + 1 == path.len() || (path[i] - path[i - 1]).perp_dot(path[i + 1] - path[i]).abs() > 1e-9;
        Some((0..path.len()).filter(|i| keep(*i)).map(|i| path[i]).collect())
    }

    fn part_plate(&self, plate: Manifold, seams: &[f64], color: u8) -> Made<(Vec<Manifold>, Vec<Vec<DVec2>>)> {
        let area = self.plate_area();
        let (mut out, mut lines, mut rest) = (vec![], vec![], plate);
        for s in seams {
            // Not above the seam of the case, so that each holds the other together.
            let ways = [s + 28.0, s - 22.0].into_iter().filter_map(|x| self.plate_path(&area, x));
            let long = |l: &Vec<DVec2>| l.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>();
            let Some(path) = ways.min_by(|a, b| long(a).total_cmp(&long(b))) else {
                return Err("There is no way to split the plate between its switches. Choose never to split it, or a larger printer.".into());
            };
            let mut left = path.clone();
            left.extend([DVec2::new(-2000.0, path[path.len() - 1].y + 50.0), DVec2::new(-2000.0, path[0].y - 50.0)]);
            left.insert(0, path[0] - DVec2::Y * 50.0);
            left.insert(path.len() + 1, path[path.len() - 1] + DVec2::Y * 50.0);
            let left = section(&crate::planar::tidy(&vec![left], true));
            let gap = self.n("joint") / 2.0;
            let z = [-self.plate - 1.0, 1.0];
            out.push(ok(rest.intersection(&column(&grow(&left, -gap, true), z, color)?))?);
            rest = ok(rest.difference(&column(&grow(&left, gap, true), z, color)?))?;
            lines.push(path);
        }
        out.push(rest);
        Ok((out, lines))
    }

    // ---- What touches what ----

    fn clashes(&self, caps: &[Cap]) -> Vec<Clash> {
        let mut out: Vec<Clash> = vec![];
        let mut say = |at: DVec2, size: f64, text: String| {
            if !out.iter().any(|c| c.at.distance(at) < size.max(0.5) && c.text == text) {
                out.push(Clash { at, size, text });
            }
        };
        let switches: Vec<&BoardSwitch> = self.case.board.switches.iter().filter(|s| s.on).collect();
        // A hollow wedge is deeper than the space at its front.
        let space_at = |a: &CrossSection| self.board[1] - loops_of(a).iter().flatten().map(|p| Self::at(self.floor(), *p)).fold(self.floor().1.min(self.space) - FAR, f64::max);
        let parts = self.parts();
        for s in &switches {
            let k = kind_of(s.kind);
            let need = k.under[s.hotswap as usize] + 1.6 - self.case.board.thickness;
            let space = under_switch(s).iter().map(&space_at).fold(f64::MAX, f64::min);
            if space < need + 0.3 {
                say(s.at, 14.0, format!("The switches reach {need:.1} mm under the board. The space there is {space:.1} mm."));
                break;
            }
        }
        for (p, a, high) in &parts {
            let space = space_at(a);
            if *high < 0.0 && space < -high + 0.3 {
                say(p.at, p.size.max_element(), format!("{} is {:.1} mm high. The space under the board is {space:.1} mm.", first(p), -high));
            }
            let between = -self.plate - self.board[0];
            if self.plate > 0.0 && *high > between && !self.g.on("open") {
                say(p.at, p.size.max_element(), format!("{} is {high:.1} mm high. There are {between:.1} mm between the board and the plate.", first(p)));
            }
        }
        for s in self.spots().iter().filter(|s| matches!(s.what, "post" | "support")) {
            let foot = disc(s.at, s.size);
            for w in &switches {
                for l in under_switch(w) {
                    if let Some(at) = hits(&foot, &l) {
                        say(at, s.size, format!("A post touches {} under the board.", if w.hotswap { "the socket of a switch" } else { "the pins of a switch" }));
                    }
                }
                if s.what == "post" && self.fasten != "snap" {
                    let head = disc(s.at, self.screw.head);
                    if let Some(at) = hits(&head, &boxed(w.at, kind_of(w.kind).hole, w.raw_turn)) {
                        say(at, s.size, "The head of a screw touches a switch above the board.".into());
                    } else if self.plate > 0.0
                        && self.screw.head_high > -self.plate - self.board[0]
                        && let Some(at) = hits(&head.difference(&self.way_in(s)), &boxed(w.at, kind_of(w.kind).hole + DVec2::splat(3.0), w.raw_turn))
                    {
                        // Below the thinnest plate there may still be no room for the smallest screw.
                        let advice = if self.kind.stack - 1.2 < SCREWS[0].1.head_high { "Take away this post, or hold the plate by a lip." } else { "Make the plate thinner, or take smaller screws." };
                        say(at, s.size, format!("The plate touches the head of a screw. {advice}"));
                    }
                }
            }
            for (p, a, high) in &parts {
                // The pins of a controller come out below the board.
                if p.what == PartKind::Controller && *high > 0.0 && let Some(at) = hits(&foot, a) {
                    say(at, s.size, "A post touches the pins of the controller.".into());
                }
                let own = if *high < 0.0 { &foot } else { &disc(s.at, self.screw.head) };
                if let Some(at) = hits(own, a).filter(|_| *high < 0.0 || (s.what == "post" && self.fasten != "snap")) {
                    say(at, s.size, format!("{} touches {}.", if *high < 0.0 { "A post" } else { "The head of a screw" }, named(p)));
                }
            }
            let hole = self.case.posts.iter().find(|p| p.at == s.at).map_or(0.0, |p| p.hole);
            if s.what == "post" && self.fasten != "snap" && self.screw.head < hole + 0.5 {
                say(s.at, s.size, format!("The head of an {} screw goes through a hole of {hole:.1} mm. Take larger screws, or washers.", self.screw.name));
            }
            if !inside(s.at, &loops_of(&self.inner)) {
                say(s.at, s.size, "A post is outside of the board.".into());
            }
        }
        self.stab_clashes(&switches, &parts, caps, &space_at, &mut say);
        let tabs = self.spots().iter().filter(|s| s.what == "tab").count();
        if self.hold == "gasket" && tabs < 3 {
            say(DVec2::ZERO, 20.0, format!("The plate has only {tabs} tabs for gaskets."));
        }
        if self.hold == "lip" && self.fasten == "snap" && self.bump_spots().len() < 3 {
            say(DVec2::ZERO, 20.0, format!("Only {} snaps hold the plate.", self.bump_spots().len()));
        }
        let (_, deep) = self.thread();
        for s in self.spots().iter().filter(|s| s.what == "post" && self.fasten != "snap") {
            let left = self.board[1] - (self.board[1] - deep).max(Self::at(self.base, s.at) + 1.0);
            let need = if self.fasten == "insert" { self.screw.insert_deep } else { 4.0 };
            if left < need - 0.01 {
                say(s.at, s.size, format!("The hole for a screw is {left:.1} mm deep. It has to be {need:.1} mm. Make the space under the board or the floor {:.1} mm larger.", need - left));
            }
        }
        for s in self.spots().iter().filter(|s| s.what == "frame") {
            let out = self.screw.head_high - (self.seat(s.at) - self.ground(s.at));
            if out > 0.05 {
                say(s.at, s.size, format!("The head of a screw sticks out {out:.1} mm below the case. Make the space under the board or the floor larger, or take smaller screws."));
            }
        }
        let outer = loops_of(&self.outer);
        for o in &self.case.openings {
            let middle = self.up(o);
            if o.face == Face::Side {
                if !crossings(o.at, o.way, &outer).iter().any(|t| *t > 0.0) {
                    say(o.at, o.size.x, format!("{}: this opening is outside of the case.", o.name));
                } else if middle - o.size.y / 2.0 < Self::at(self.floor(), o.at) - 0.2 {
                    say(o.at, o.size.x, format!("{}: this opening cuts into the floor.", o.name));
                } else if !self.framed() && middle - o.size.y / 2.0 > self.rim {
                    say(o.at, o.size.x, format!("{}: this opening is above the edge of the case.", o.name));
                }
                if let Some(end) = crossings(o.at, o.way, &outer).into_iter().find(|t| *t > 0.0).filter(|end| *end > 1.0 && o.grip == DVec2::ZERO && o.name == "USB" && *end > 2.5) {
                    say(o.at, o.size.x, format!("{}: the plug has to go through {end:.1} mm of wall. Give the opening room for its grip.", o.name));
                }
            } else if !inside(o.at, &loops_of(&self.inner)) {
                say(o.at, o.size.x, format!("{}: this opening is not above the board.", o.name));
            }
        }
        // Caps go down when they are pressed, so the edge must stay clear of them.
        let wall = if self.framed() { soften(&self.caps, 0.8) } else { self.ledge.union(&self.caps) };
        let solid = self.outer.difference(&wall);
        for c in caps {
            let own = section(&c.shape);
            let pressed = self.kind.seat - self.kind.travel - c.rim;
            if self.rim > pressed - 0.2 && let Some(at) = hits(&grow(&own, 0.15, true), &solid) {
                say(at, 8.0, "A cap touches the edge of the case.".into());
            }
            for s in self.spots().iter().filter(|s| s.what == "plate" && self.hold == "lip") {
                if self.screw.head_high > pressed && let Some(at) = hits(&own, &disc(s.at, self.screw.head)) {
                    say(at, s.size, "A pressed cap touches a screw in the plate.".into());
                }
            }
            for (p, a, high) in &parts {
                if self.board[0] + high > pressed && let Some(at) = hits(&own, a) {
                    say(at, 8.0, format!("A pressed cap touches {}.", named(p)));
                }
            }
            if !switches.iter().any(|s| s.at.distance(c.at) < 2.0) {
                say(c.at, 14.0, "There is no switch under this cap.".into());
            }
        }
        for (i, a) in caps.iter().enumerate() {
            for b in &caps[..i] {
                if a.at.distance(b.at) < 160.0 && let Some(at) = hits(&section(&a.shape), &section(&b.shape)) {
                    say(at, 8.0, "Two caps touch each other.".into());
                }
            }
        }
        out
    }

    /// What the stabilizers touch that are made here.
    fn stab_clashes(&self, switches: &[&BoardSwitch], parts: &[(&BoardPart, CrossSection, f64)], caps: &[Cap], space_at: &dyn Fn(&CrossSection) -> f64, say: &mut dyn FnMut(DVec2, f64, String)) {
        let keys: Vec<(Long, [CrossSection; 2])> = self.long_keys().into_iter().map(|l| (self.stab_areas(&l), l)).map(|(a, l)| (l, a)).collect();
        let screws = self.mount() == Some(Mount::Screws);
        let (inner, spots) = (&self.inner, self.spots());
        // Whatever lies on the board also touches its small parts.
        let small = |p: &&BoardPart| keys.iter().any(|(l, _)| p.at.distance(l.at) < l.half + 14.0 + p.size.length() / 2.0);
        let small = self.case.board.low.iter().flatten().filter(small).map(|p| (p, boxed(p.at, p.size, p.turn), if p.back { -p.high } else { p.high }));
        let parts: Vec<_> = parts.iter().cloned().chain(small).collect();
        for (i, (l, [top, under])) in keys.iter().enumerate() {
            let wire = l.wire();
            let all = top.union(&wire);
            for (o, [other, below]) in &keys[..i] {
                if let Some(at) = hits(&all, &other.union(&o.wire())).or_else(|| hits(under, below)) {
                    say(at, 8.0, "The stabilizers of two keys touch each other.".into());
                }
            }
            for w in switches.iter().filter(|w| w.at.distance(l.at) < l.half + 40.0) {
                let body = boxed(w.at, kind_of(w.kind).hole, w.raw_turn);
                if let Some(at) = hits(&all, &body).or_else(|| under_switch(w).iter().find_map(|a| hits(under, a))) {
                    say(at, 8.0, "A stabilizer touches a switch.".into());
                }
            }
            for (p, a, high) in &parts {
                if *high < 0.0 {
                    if let Some(at) = hits(under, a) {
                        say(at, 8.0, format!("{} touches the screw of a stabilizer.", first(p)));
                    }
                } else if let Some(at) = hits(top, a) {
                    say(at, 8.0, format!("{} is under a stabilizer.", first(p)));
                } else if let Some(at) = hits(&wire, a).filter(|_| *high > STAB_WIRE) {
                    say(at, 8.0, format!("{} is under the wire of a stabilizer.", first(p)));
                }
            }
            for s in spots.iter().filter(|s| matches!(s.what, "post" | "support")) {
                if let Some(at) = hits(under, &disc(s.at, s.size)) {
                    say(at, s.size, "A post touches the screw of a stabilizer.".into());
                }
                // Above the board there is the head of its screw, or its snap.
                let over = if self.fasten == "snap" { s.size - 2.5 } else { self.screw.head };
                if s.what == "post" && let Some(at) = hits(&all, &disc(s.at, over)) {
                    say(at, s.size, if self.fasten == "snap" { "A post touches a stabilizer." } else { "The head of a screw touches a stabilizer." }.into());
                }
            }
            if top.union(under).difference(inner).area() > 0.05 {
                say(l.at, 14.0, "A stabilizer reaches past the edge of the board.".into());
            }
            if screws && caps.iter().any(|c| c.at.distance(l.at) < 2.0 && c.rim > 2.2) {
                say(l.at, 14.0, "A pressed cap touches the housing of a stabilizer. Clip the stabilizers into the plate instead.".into());
            }
        }
        if screws && let Some((l, space)) = keys.iter().map(|(l, [_, under])| (l, space_at(under))).min_by(|a, b| a.1.total_cmp(&b.1)).filter(|k| k.1 < STAB_UNDER - 1e-6) {
            say(l.at, 14.0, format!("The screws of the stabilizers need {STAB_UNDER:.1} mm under the board. The space there is {space:.1} mm."));
        }
    }
}

/// The middle of what two areas share.
fn hits(a: &CrossSection, b: &CrossSection) -> Option<DVec2> {
    let both = a.intersection(b);
    (both.area() > 0.05).then(|| bounds(loops_of(&both).iter().flatten()).map_or(DVec2::ZERO, |[a, b]| (a + b) / 2.0))
}

/// A cap over the board, as wide as it really is.
#[derive(Clone, Debug, PartialEq)]
pub struct Cap {
    pub at: DVec2,
    pub shape: Loops,
    /// How far its rim is below the end of its stem.
    pub rim: f64,
}

/// The screw of a stabilizer: how far behind the stem it is, how wide its
/// washer is, and what it needs under the board.
const STAB_SCREW: f64 = 6.985;
const STAB_WASHER: f64 = 5.0;
const STAB_UNDER: f64 = 2.6;
/// How far its wire is above the board.
const STAB_WIRE: f64 = 0.6;
const FOOT: f64 = 16.0;
const PEG: f64 = 5.0;
const CLIP_WIDE: f64 = 9.0;
const CLIP_DEEP: f64 = 1.0;

fn named(p: &BoardPart) -> String {
    match p.what {
        PartKind::Controller => "the controller".into(),
        PartKind::Usb => "the USB socket".into(),
        PartKind::Button => "the button".into(),
        PartKind::Switch => "the power switch".into(),
        PartKind::Battery => "the battery".into(),
        PartKind::Other => format!("part {}", p.name),
    }
}
/// The same at the start of a sentence.
fn first(p: &BoardPart) -> String {
    let name = named(p);
    name[..1].to_uppercase() + &name[1..]
}

/// From the switch to the stems of its stabilizer. Boards and layouts give it
/// for MX. The other kinds have their own.
fn stem_apart(s: &BoardSwitch, half: f64) -> f64 {
    let long = s.size.max_element();
    let is = |u: f64| (long - u).abs() < 0.01;
    match s.kind {
        SwitchKind::Alps if (2.0..3.0).contains(&long) => 14.096,
        SwitchKind::Alps if is(6.25) => 41.859,
        SwitchKind::Alps if is(6.5) => 45.3,
        SwitchKind::Choc if (2.0..3.0).contains(&long) => 12.0,
        SwitchKind::Choc if is(6.25) => 38.0,
        _ => half,
    }
}

/// How the stabilizer of a long key is turned. At 0 its wire is at the front.
fn along(s: &BoardSwitch) -> f64 {
    let long = if s.size.y > s.size.x { s.turn + 90.0 } else { s.turn };
    // Its wire is on the side away from the pins of the switch.
    // Where that is unknown, it is on the outside, the same on both halves.
    let side = (s.raw_turn - long).to_radians().cos();
    let inward = DVec2::from_angle((long - 90.0).to_radians()).x * s.at.x < -0.01;
    s.bar.unwrap_or(if side < -0.1 || (side < 0.1 && inward) { long + 180.0 } else { long })
}

/// What a switch has under the board: its pins, or the socket they go into.
fn under_switch(s: &BoardSwitch) -> Vec<CrossSection> {
    let way = DVec2::from_angle(s.raw_turn.to_radians());
    let put = |at: DVec2, size: DVec2| boxed(s.at + way.rotate(at), size, s.raw_turn);
    match (s.kind, s.hotswap) {
        (SwitchKind::Choc, true) => vec![put(DVec2::ZERO, DVec2::splat(4.0)), put(DVec2::new(2.5, 4.85), DVec2::new(14.6, 6.7))],
        (SwitchKind::Choc, false) => vec![put(DVec2::ZERO, DVec2::splat(4.0)), put(DVec2::new(2.5, 4.9), DVec2::new(7.0, 3.0))],
        (_, true) => vec![put(DVec2::ZERO, DVec2::new(12.0, 4.2)), put(DVec2::new(-0.6, 3.9), DVec2::new(15.6, 5.9))],
        _ => vec![put(DVec2::ZERO, DVec2::new(12.0, 4.2)), put(DVec2::new(-0.6, 3.8), DVec2::new(8.4, 4.6))],
    }
}

// ---- Everything together ----

/// By how many degrees something has to be turned to fit on the printer.
fn turned_to_fit(outer: &Loops, bed: DVec2) -> Option<f64> {
    (0..180).map(f64::from).find(|a| {
        let way = DVec2::from_angle(a.to_radians());
        let turned: Vec<DVec2> = outer.iter().flatten().map(|p| way.rotate(*p)).collect();
        bounds(&turned).is_some_and(|[a, b]| (b - a).cmple(bed - 2.0).all())
    })
}

fn part(m: &Manifold) -> Made<Arc<Part>> {
    let mut mesh = from_manifold(m)?;
    crate::parts::clean(&mut mesh);
    Ok(Arc::new(Part::mesh(mesh, None)?))
}

/// The biggest and smallest corner of a part once it is placed.
fn reach(p: &Part, place: &Placement) -> [DVec3; 2] {
    p.vertices.iter().map(|v| place.point(v.position.as_dvec3())).fold([DVec3::MAX, DVec3::MIN], |[a, b], p| [a.min(p), b.max(p)])
}

/// Caps are around their own middle. This finds what brings most of them above
/// a switch, also if some are missing.
pub fn onto_switches(case: &Case, caps: &[Cap]) -> DVec2 {
    let mut votes: std::collections::HashMap<(i64, i64), (usize, DVec2)> = Default::default();
    for s in case.board.switches.iter().filter(|s| s.on) {
        for c in caps {
            let by = s.at - c.at;
            let v = votes.entry(((by.x * 2.0).round() as i64, (by.y * 2.0).round() as i64)).or_insert((0, DVec2::ZERO));
            *v = (v.0 + 1, v.1 + by);
        }
    }
    let best = votes.values().max_by(|a, b| a.0.cmp(&b.0).then((b.1 / b.0 as f64).length().total_cmp(&(a.1 / a.0 as f64).length())));
    best.filter(|b| b.0 * 2 >= caps.len().min(case.board.switches.len())).map_or(DVec2::ZERO, |b| b.1 / b.0 as f64)
}

pub fn build(case: &Case, values: &[f64], sketch: Option<&Loops>, caps: &[Cap]) -> Made<Built> {
    let shift = onto_switches(case, caps);
    let caps: Vec<Cap> = caps.iter().map(|c| Cap { at: c.at + shift, shape: c.shape.iter().map(|l| l.iter().map(|p| *p + shift).collect()).collect(), rim: c.rim }).collect();
    let caps = &caps[..];
    let g = case.style.given(values, None)?;
    let sides = outsides(&case.board);
    let half = g.text("half");
    // Which way the middle of a split keyboard is: 1 for the right.
    let halves: Vec<(Case, f64)> = if sides.len() > 1 {
        if sides.len() > 2 {
            return Err("This file has more than two boards. Take one with only yours.".into());
        }
        vec![(only(case, &sides[0]), 1.0), (only(case, &sides[1]), -1.0)]
    } else {
        let middle = if half == "right" { -1.0 } else { 1.0 };
        let mut all = vec![(case.clone(), middle)];
        if half != "one" && g.on("both") {
            all.push((mirrored(case), -middle));
        }
        all
    };
    if halves.len() > 1 && sketch.is_some() && sides.len() > 1 {
        return Err("Two boards cannot share one outline of your own.".into());
    }
    let flipped = |l: &Loops| -> Loops { l.iter().map(|l| l.iter().rev().map(|p| DVec2::new(-p.x, p.y)).collect()).collect() };

    let mut out = Built { parts: vec![None; SLOTS], spots: vec![Placement::default(); SLOTS], facts: Facts::default(), notes: vec![] };
    let mut width = 0.0;
    // The stabilizers of both halves: their sizes, and how one housing and one slider look.
    let (mut spans, mut shapes): (Vec<(f64, f64)>, Option<(Mount, Fit, Manifold, Manifold)>) = (vec![], None);
    for (h, (own, middle)) in halves.iter().enumerate() {
        let sketch = sketch.map(|l| if h == 1 { flipped(l) } else { l.clone() });
        let mut p = Plan::new(own, &g, sketch.as_ref(), *middle)?;
        let seams = p.seams();
        let [color, plate_color, top_color] = ["color", "plateColor", "top"].map(|k| g.color(k));
        let mut lines: Vec<(String, Vec<DVec2>)> = vec![];
        let [low, high] = bounds(loops_of(&p.outer).iter().flatten()).ok_or("The case is empty.")?;

        // The case, and what holds its parts together.
        let mut body = p.build_case()?;
        let mut bodies = vec![];
        if seams.is_empty() {
            bodies.push((0, body));
        } else {
            let (pegs, blocks) = p.case_pegs(&seams, color)?;
            if !blocks.is_empty() {
                let openings = p.tunnels(color, Face::Side)?.union(&p.tunnels(color, Face::Bottom)?);
                body = ok(body.union(&blocks.difference(&openings)))?;
            }
            let zone = |room: f64| -> Made<Manifold> {
                let inside = column(&grow(&p.outer, -(p.n("wall") / 2.0 - room), true), [-FAR, p.deck - if p.framed() { 1.2 } else { 0.0 } + room], color)?;
                Ok(above(&inside, p.base.0, p.base.1 + p.n("floor") / 2.0 - room))
            };
            bodies.extend(p.parted(body, &seams, &zone, &pegs, color)?.into_iter().enumerate());
            let flat = |m: &Manifold| -> Loops { m.project().into_iter().map(|l| l.into_iter().map(DVec2::from).collect()).collect() };
            if bodies.iter().any(|(_, m)| turned_to_fit(&flat(m), p.bed()).is_none()) {
                p.notes.push("Parts of the case are still larger than the printer.".into());
            }
            lines.extend(seams.iter().map(|s| ("case".into(), vec![DVec2::new(*s, low.y), DVec2::new(*s, high.y)])));
        }
        if p.plate > 0.0 {
            let plate = p.build_plate()?;
            if seams.is_empty() {
                bodies.push((8, plate));
            } else {
                let (parts, ways) = p.part_plate(plate, &seams, plate_color)?;
                bodies.extend(parts.into_iter().enumerate().map(|(i, m)| (8 + i, m)));
                lines.extend(ways.into_iter().map(|w| ("plate".into(), w)));
            }
        }
        if p.framed() {
            let top = p.build_top()?;
            // At another place than the seam of the case below it.
            let seams = p.top_seams(&seams);
            let zone = |room: f64| -> Made<Manifold> { column(&grow(&p.outer, -(p.n("wall") / 2.0 - room), true), [-FAR, (p.deck + p.rim) / 2.0 + room], top_color) };
            let parts = if seams.is_empty() { vec![top] } else { p.parted(top, &seams, &zone, &[], top_color)? };
            bodies.extend(parts.into_iter().enumerate().map(|(i, m)| (16 + i, m)));
            lines.extend(seams.iter().map(|s| ("top".into(), vec![DVec2::new(*s, low.y), DVec2::new(*s, high.y)])));
        }
        let feet = p.feet();
        for (i, (at, _)) in feet.iter().enumerate() {
            bodies.push((24 + i, p.build_foot(*at)?));
        }
        if g.text("by") == "feet" && feet.is_empty() && p.n("tilt") > 0.0 {
            p.notes.push("There is too little to tilt for separate feet.".into());
        }

        let long_keys = p.long_keys();
        if let Some(mount) = p.mount().filter(|_| !long_keys.is_empty()) {
            let fit = p.stab_fit();
            if shapes.as_ref().is_none_or(|s| (s.0, s.1) != (mount, fit)) {
                let color = g.color("stabColor");
                shapes = Some((mount, fit, stabilizer::housing(mount, &fit, color)?, stabilizer::slider(&fit, color)?));
            }
            let (_, _, housing, slider) = shapes.as_ref().unwrap();
            if g.text("show") == "together" {
                let each = |m: &Manifold| ok(Manifold::batch_union(&long_keys.iter().flat_map(|l| [-l.half, l.half].map(|x| l.place(m, x, p.board[0]))).collect::<Vec<_>>()));
                bodies.extend([(HOUSINGS, each(housing)?), (SLIDERS, each(slider)?)]);
                let wires = long_keys.iter().map(|l| Ok(l.place(&stabilizer::wire(l.half, &fit, WIRE_COLOR)?, 0.0, p.board[0]))).collect::<Made<Vec<_>>>()?;
                bodies.push((WIRES, ok(Manifold::batch_union(&wires))?));
            } else {
                let [housings, sliders] = stabilizer::flat(2 * long_keys.len(), mount, housing, slider);
                bodies.extend([(HOUSINGS, housings), (SLIDERS, sliders)]);
            }
            spans.extend(long_keys.iter().map(|l| (l.units, l.half)));
        }
        p.notes.extend(p.stab_notes());

        let stand = p.standing();
        let flat = if g.text("by") == "feet" { Placement { pos: DVec3::Z * -p.base.1, ..Default::default() } } else { stand };
        for (i, m) in bodies {
            if m.is_empty() {
                continue;
            }
            let made = part(&m)?;
            let slot = h * HALF + i;
            // The way each piece is printed.
            let over = Placement { rot: DQuat::from_rotation_x(std::f64::consts::PI), ..Default::default() };
            out.spots[slot] = match (g.text("show"), i / 8) {
                ("together", _) => stand,
                // They are laid flat already.
                _ if i >= HOUSINGS => Placement::default(),
                (_, 0) => flat,
                (_, 1) => Placement::default(),
                (_, 3) => stand,
                _ => over,
            };
            out.parts[slot] = Some(made);
        }
        // Halves stand beside each other, with room for hands between them.
        if halves.len() > 1 && g.text("show") == "together" {
            let slots = h * HALF..(h + 1) * HALF;
            let ends = slots.clone().filter_map(|i| Some(reach(out.parts[i].as_ref()?, &out.spots[i])));
            let [a, b] = ends.fold([f64::MAX, f64::MIN], |[a, b], [p, q]| [a.min(p.x), b.max(q.x)]);
            let by = if *middle > 0.0 { -b - 40.0 } else { 40.0 - a };
            slots.for_each(|i| out.spots[i].pos.x += by);
            if h == 0 {
                out.facts.stand = Placement { pos: stand.pos + DVec3::X * by, ..stand };
            }
        } else if h == 0 {
            out.facts.stand = stand;
        }

        // What there is to know about it. A mirrored copy has nothing new to say.
        if h == 0 || sides.len() > 1 {
            let far = |c: &Case, at: DVec2| c.board.switches.iter().filter(|s| s.on).map(|s| s.at.distance(at)).fold(f64::MAX, f64::min);
            let here = |c: &&Cap| sides.len() < 2 || (far(own, c.at) < far(&halves[1 - h].0, c.at)) || (h == 0 && far(own, c.at) == far(&halves[1].0, c.at));
            let caps: Vec<Cap> = caps.iter().filter(here).cloned().collect();
            out.facts.clashes.extend(p.clashes(&caps));
        }
        let front = |y: f64, z: f64| loops_of(&p.outer).iter().flatten().filter(|q| (q.y - y).abs() < 0.5).map(|q| stand.point(q.extend(z)).z).fold(f64::MIN, f64::max);
        if h == 0 {
            let f = &mut out.facts;
            f.square = loops_of(&p.square.simplify(0.02));
            (f.outer, f.inner, f.seams, f.spots) = (loops_of(&p.outer), loops_of(&p.inner), lines, p.spots());
            f.spots.extend(p.pads().into_iter().map(|at| Spot { at, size: p.n("pad"), what: "pad" }));
            f.spots.extend(feet.iter().map(|x| Spot { at: x.0, size: FOOT, what: "foot" }));
            if p.plate > 0.0 {
                f.plate = loops_of(&p.plate_area().difference(&p.plate_holes()[0]));
            }
            f.cap = p.kind.seat;
            let size = high - low;
            f.rows = vec![
                ("Size".into(), format!("{:.1} × {:.1} mm", size.x, size.y)),
                ("Front height".into(), format!("{:.1} mm", front(low.y, p.rim))),
                ("Back height".into(), format!("{:.1} mm", front(high.y, p.rim))),
            ];
            let screws = p.spots().iter().filter(|s| matches!(s.what, "post" | "plate" | "frame")).count();
            if screws > 0 && p.fasten != "snap" {
                f.rows.push(("Screws".into(), format!("{screws} × {}", p.screw.name)));
            }
            if !seams.is_empty() {
                f.rows.push(("Split into".into(), format!("{} parts", seams.len() + 1)));
            }
            let hidden = |s: &&Spot| s.what == "post" && p.way_in(s).difference(&disc(s.at, 1.0)).area() < disc(s.at, p.screw.head).area() * 0.9;
            if p.plate > 0.0 && p.fasten != "snap" && let Some(s) = p.spots().iter().find(hidden) {
                let soldered = own.board.switches.iter().any(|w| w.on && !w.hotswap && w.at.distance(s.at) < 20.0);
                if soldered {
                    f.clashes.push(Clash { at: s.at, size: s.size, text: "The plate covers a screw, and with soldered switches it cannot be put in afterwards. Take away this post, or hold the plate by a lip.".into() });
                } else {
                    p.notes.push("Some screws are partly under the plate. Screw the board on before the plate and the switches go in.".into());
                }
            }
            // A mirrored copy has the same keys, a second board its own.
            let bare: usize = halves.iter().take(sides.len().max(1)).map(|h| h.0.without_bars().count()).sum();
            let made = p.g.on("stabParts");
            if (p.plate > 0.0 || made) && p.g.text("stabs") == "board" && bare > 0 {
                let keys = if bare == 1 { "one long key".into() } else { format!("{bare} long keys") };
                let instead = if p.plate > 0.0 { " They can be clipped into the plate instead." } else { "" };
                let none = if made { " No parts are made for them." } else { "" };
                p.notes.push(format!("The board has no holes for the stabilizers of {keys}.{instead}{none}"));
            }
            if p.hold == "posts" && !own.posts.iter().any(|p| p.hole > 0.0) {
                p.notes.push("This board has no screw holes, so nothing holds it down. Let the plate rest on a lip instead.".into());
            }
            // Drill files have only holes. A keyboard wired by hand has none.
            if !(own.board.holes.is_empty() && own.board.parts.is_empty()) && own.board.parts.iter().all(|p| p.label == crate::board::BY_PINS) {
                p.notes.push(match own.board.parts.len() {
                    0 => "No controller or other part was found on this board. Check whether one needs an opening in the plate, and whether a post touches a part.",
                    _ => "These files do not say which parts are on the board. The controller was found by its pins. Check whether it is on top or underneath, and whether a post touches a part.",
                }.into());
            }
            let bed = p.bed();
            if seams.is_empty() {
                match turned_to_fit(&f.outer, bed) {
                    None => p.notes.push("The case is larger than the printer.".into()),
                    Some(a) if a > 0.0 => p.notes.push(format!("It fits on the printer if you turn it by {a}°.")),
                    _ => {}
                }
            }
            width = bed.x;
        }
        p.notes.drain(..).for_each(|n| if !out.notes.contains(&n) { out.notes.push(n) });
    }

    if let Some((mount, fit, ..)) = &shapes {
        let keys = spans.len();
        let halves: Vec<f64> = spans.iter().map(|s| s.1).collect();
        let mut rows = vec![
            ("Stabilizers".into(), format!("{keys} key{}, {} housings, {} sliders", if keys == 1 { "" } else { "s" }, 2 * keys, 2 * keys)),
            (format!("Wire, {} mm", (fit.wire * 1000.0).round() / 1000.0), stabilizer::wires(&halves, fit)),
        ];
        if *mount == Mount::Screws {
            rows.push(("Screws for them".into(), format!("{} × M2 × {:.0}, with washers", 2 * keys, stabilizer::screw_long(fit.board))));
        }
        let all = &mut out.facts.rows;
        let at = all.iter().position(|r| r.0 == "Split into").unwrap_or(all.len());
        all.splice(at..at, rows);
        if g.text("show") == "apart" {
            // One guide has a slot for every length.
            out.parts[GUIDE] = Some(part(&stabilizer::guide(&spans, fit, WIRE_COLOR)?)?);
        }
    }

    if g.text("show") == "apart" {
        // In rows, the way they could lie on beds beside each other.
        let (mut at, mut deep) = (DVec2::ZERO, 0.0f64);
        for i in 0..SLOTS {
            let Some(p) = &out.parts[i] else { continue };
            let [a, b] = reach(p, &out.spots[i]);
            let size = b - a;
            if at.x > 0.0 && at.x + size.x > width.max(300.0) * 2.0 {
                (at, deep) = (DVec2::new(0.0, at.y + deep + 8.0), 0.0);
            }
            out.spots[i].pos += at.extend(0.0) - a;
            at.x += size.x + 8.0;
            deep = deep.max(size.y);
        }
    }
    Ok(out)
}
