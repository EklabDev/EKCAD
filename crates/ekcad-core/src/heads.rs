//! Heads as a step of a design: their settings, the shelf of ready shapes, and
//! the bodies they come to. How a head is made is in `head`.
//!
//! Sizes of the face are shares of what the style has, so a changed face stays
//! changed in the same way when the style is another one.

use crate::geom::{Part, Placement};
use crate::guard::Keep;
use crate::head::{self, Closing, Cover, Face, Fine, Opens, Place, Wearer, Wig};
use crate::object::{Given, Maker, Object, Setting, Value, Values};
use glam::{DQuat, DVec2, DVec3};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, LazyLock, Mutex};

pub const MAKER: &str = "head";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Head {
    pub name: String,
    pub style: Object,
    /// Pictures to make it like, one from the front and one from the side.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sheets: Vec<crate::like::Sheet>,
}
impl Default for Head {
    fn default() -> Self {
        Self { name: "Head".into(), style: Object::new(MAKER).unwrap(), sheets: vec![] }
    }
}

/// Every piece keeps its place, whatever the settings are. Between them is room
/// for the parts that a head may be cut into.
pub const SLOTS: usize = 64;
const FRONT: usize = 0;
const BACK: usize = 16;
/// The pegs of a head that is cut.
const PEGS: usize = 32;
/// White, dark and iris of one eye, then of the other.
const EYES: usize = 40;
const LASHES: usize = 48;
const BROWS: usize = 49;
const MOUTH: usize = 50;
const NOSE: usize = 51;
const EARS: usize = 52;
/// What is let into the front falls into parts where that is cut: three more of each.
const MORE: [(usize, usize); 4] = [(LASHES, 54), (BROWS, 57), (MOUTH, 60), (NOSE, 33)];
/// The slot that says what it is.
fn first(slot: usize) -> usize {
    MORE.iter().find(|(_, m)| (*m..*m + 3).contains(&slot)).map_or(slot, |m| m.0)
}

/// What the color settings call it.
pub fn piece_kind(slot: usize) -> &'static str {
    match first(slot) {
        FRONT..BACK => "Front",
        BACK..32 => "Back",
        40 | 43 => "Eye",
        41 | 44 => "Dark",
        42 | 45 => "Iris",
        LASHES => "Lashes",
        BROWS => "Brows",
        MOUTH => "Mouth",
        NOSE => "Nose",
        EARS | 53 => "Ear",
        PEGS => "Peg",
        _ => "",
    }
}
/// Left and right are as one sees them from the front.
pub fn piece_name(slot: usize) -> String {
    // The numbers are those inside of the pieces.
    match slot {
        1..=15 => return format!("Front, part {}", slot + 1),
        17..=31 => return format!("Back, part {}", slot - BACK + 1),
        _ => {}
    }
    match slot {
        FRONT => "Front of the head",
        BACK => "Back of the head",
        40 => "Right eye",
        41 => "Right eye, dark",
        42 => "Right eye, iris",
        43 => "Left eye",
        44 => "Left eye, dark",
        45 => "Left eye, iris",
        EARS => "Right ear",
        53 => "Left ear",
        PEGS => "Pegs",
        s => piece_kind(s),
    }
    .into()
}

const HUMAN: [&str; 2] = ["anime", "doll"];

/// The parts of a face that are changed one at a time. Their settings are in groups of
/// the same names, and so are the shapes on the shelf.
pub const PARTS: [&str; 8] = ["Face", "Brows", "Eyes", "Iris", "Lashes", "Nose", "Mouth", "Ears"];

pub fn maker() -> Maker {
    let [face, brows, eyes, iris, lashes, nose, mouth, ears] = PARTS;
    let (you, wear, print) = ("Your head", "Wearing it", "Making it");
    let share = |group: &str, key: &str, name: &str, limits: [f64; 2]| Setting::amount(group, key, name, "100", limits, "%");
    Maker {
        key: MAKER,
        name: "Head",
        about: "A head to wear, made to fit your measurements",
        place: "",
        settings: vec![
            Setting::length(you, "around", "Around the head", "570", [480.0, 660.0]),
            Setting::length(you, "wide", "Width", "151", [120.0, 185.0]),
            Setting::length(you, "deep", "Forehead to back", "196", [145.0, 235.0]),
            Setting::length(you, "tall", "Chin to crown", "226", [185.0, 270.0]),
            Setting::length(you, "pupils", "Between the pupils", "63", [48.0, 80.0]),
            Setting::length(you, "neck", "Around the neck", "380", [250.0, 440.0]),
            Setting::switch(you, "glasses", "With glasses", false),
            Setting::length(you, "room", "Least padding", "8", [3.0, 25.0]),
            Setting::choice(face, "style", "Style", &[("anime", "Anime"), ("doll", "Doll"), ("furry", "Furry")]),
            share(face, "half", "Width of the head", [88.0, 118.0]),
            share(face, "crown", "Height above the eyes", [90.0, 115.0]),
            share(face, "chin", "Length below the eyes", [90.0, 112.0]),
            share(face, "forehead", "Width of the forehead", [90.0, 110.0]),
            share(face, "cheeks", "Cheeks", [88.0, 115.0]),
            share(face, "jaw", "Jaw", [85.0, 118.0]),
            share(face, "point", "Pointed chin", [80.0, 125.0]),
            Setting::length(face, "profile", "Mouth and chin forward by", "0", [-8.0, 10.0]),
            Setting::color(face, "skin", "Head", 0, &["Front", "Back", "Ear", "Peg"]),
            share(nose, "nose", "Nose, forward", [40.0, 170.0]).when("style", &HUMAN),
            share(nose, "noseWide", "Width of the nose", [70.0, 145.0]),
            Setting::length(nose, "noseUp", "Nose higher by", "0", [-6.0, 7.0]).when("style", &HUMAN),
            share(nose, "noseWings", "Sides of the nose", [30.0, 200.0]).when("style", &["doll"]),
            Setting::color(nose, "noseColor", "Nose", 1, &["Nose"]).when("style", &["furry"]),
            share(eyes, "eyeWide", "Width of the eyes", [75.0, 125.0]),
            share(eyes, "eyeTall", "Height of the eyes", [60.0, 135.0]),
            share(eyes, "eyeApart", "Distance of the eyes", [92.0, 108.0]),
            Setting::length(eyes, "eyeUp", "Eyes higher by", "0", [-10.0, 14.0]),
            Setting::angle(eyes, "eyeTilt", "Outer corners up by", "0", [-10.0, 12.0]),
            Setting::amount(eyes, "eyeFront", "Eyes turned to the front", "40", [0.0, 70.0], "%"),
            Setting::length(eyes, "eyeDeep", "Eyes behind the lids by", "3.4", [3.0, 9.0]),
            share(eyes, "lids", "Edge of the lids", [30.0, 200.0]).when("style", &["doll", "furry"]),
            Setting::color(eyes, "white", "White of the eyes", 6, &["Eye"]),
            Setting::length(brows, "browUp", "Brows higher by", "0", [-3.0, 10.0]).when("style", &HUMAN),
            Setting::length(brows, "browOut", "Brows further apart by", "0", [-6.0, 6.0]).when("style", &HUMAN),
            Setting::angle(brows, "browTilt", "Brows, outer ends up by", "0", [-15.0, 15.0]).when("style", &HUMAN),
            share(brows, "browWide", "Length of the brows", [60.0, 125.0]).when("style", &HUMAN),
            share(brows, "browThick", "Thickness of the brows", [50.0, 220.0]).when("style", &HUMAN),
            Setting::color(brows, "brows", "Brows", 5, &["Brows"]).when("style", &HUMAN),
            share(iris, "irisWide", "Width of the iris", [60.0, 135.0]),
            share(iris, "irisTall", "Height of the iris", [60.0, 135.0]),
            Setting::length(iris, "irisOut", "Iris outward by", "0", [-6.0, 6.0]),
            Setting::length(iris, "irisUp", "Iris higher by", "0", [-6.0, 6.0]),
            share(iris, "pupil", "Size of the pupil", [50.0, 170.0]),
            share(iris, "shine", "Size of the shine", [50.0, 170.0]),
            Setting::length(iris, "hole", "Holes to look through", "1.5", [0.8, 2.5]),
            Setting::length(iris, "holeStep", "From hole to hole", "2.4", [1.6, 4.0]),
            Setting::color(iris, "iris", "Iris", 3, &["Iris"]),
            Setting::color(iris, "dark", "Pupil and rim", 7, &["Dark"]),
            share(lashes, "lash", "Thickness of the lashes", [50.0, 200.0]),
            share(lashes, "wing", "Tip of the lashes", [0.0, 160.0]),
            Setting::color(lashes, "lashColor", "Lashes", 7, &["Lashes"]),
            share(mouth, "mouthWide", "Width of the mouth", [60.0, 135.0]),
            Setting::length(mouth, "mouthUp", "Mouth higher by", "0", [-5.0, 6.0]),
            Setting::length(mouth, "smile", "Corners up by", "0", [-5.0, 6.0]),
            share(mouth, "lips", "Fullness of the lips", [50.0, 140.0]).when("style", &["doll"]),
            share(mouth, "muzzle", "Muzzle, forward", [40.0, 130.0]).when("style", &["furry"]),
            share(mouth, "muzzleWide", "Width of the muzzle", [85.0, 120.0]).when("style", &["furry"]),
            Setting::length(mouth, "mouthOpen", "Mouth open", "10", [4.0, 16.0]).when("style", &["furry"]),
            share(mouth, "mouthLine", "Thickness of the mouth", [60.0, 280.0]).when("style", &["anime"]),
            Setting::color(mouth, "lipColor", "Mouth", 1, &["Mouth"]).when("style", &HUMAN),
            Setting::switch(ears, "ears", "With ears", true),
            share(ears, "earSize", "Size of the ears", [60.0, 135.0]).when_on("ears"),
            Setting::length(ears, "earUp", "Ears higher by", "0", [-8.0, 12.0]).when("style", &HUMAN),
            Setting::angle(ears, "earOut", "Ears standing off by", "0", [-6.0, 25.0]).when("style", &HUMAN),
            Setting::angle(ears, "earBack", "Ears leaning back by", "0", [-10.0, 20.0]).when("style", &HUMAN),
            share(ears, "earApart", "Distance of the ears", [75.0, 125.0]).when("style", &["furry"]),
            Setting::angle(ears, "earLean", "Ears leaning outward by", "0", [-15.0, 20.0]).when("style", &["furry"]),
            Setting::angle(ears, "earTurn", "Ears turned to the side by", "0", [-24.0, 30.0]).when("style", &["furry"]),
            Setting::choice(wear, "cover", "How much of it", &[("full", "Whole head"), ("most", "3/4, pulled on from above"), ("half", "Half face, with bands")]),
            Setting::choice(wear, "opens", "Opens with", &[("hinge", "A hinge on the crown"), ("lift", "A back that lifts off")]).when("cover", &["full"]),
            Setting::choice(wear, "closing", "Closes with", &[("magnets", "Magnets"), ("latches", "Latches"), ("screws", "Screws")]).when("cover", &["full"]),
            Setting::length(wear, "band", "Width of the bands", "20", [8.0, 40.0]).when("cover", &["half"]),
            Setting::switch(wear, "vents", "Holes for air under the hair", true),
            Setting::switch(wear, "parted", "Lips open a little, for air", false).when("style", &HUMAN),
            Setting::choice(wear, "wig", "For the wig", &[("none", "Nothing"), ("line", "A line where the hair begins"), ("tape", "Line, and places for hook and loop"), ("sew", "Line, and holes to sew"), ("magnets", "Line, and magnets")]).when("style", &HUMAN),
            Setting::length(print, "wall", "Wall", "2.6", [2.0, 4.0]),
            Setting::switch(print, "fit", "Cut it to fit the printer", true),
            Setting::length(print, "bedX", "Printer, width", "256", [120.0, 1000.0]).when_on("fit"),
            Setting::length(print, "bedY", "Printer, depth", "256", [120.0, 1000.0]).when_on("fit"),
            Setting::length(print, "bedZ", "Printer, height", "256", [120.0, 1000.0]).when_on("fit"),
            Setting::choice(print, "show", "Show it", &[("closed", "Closed"), ("open", "Open"), ("apart", "Taken apart, for printing")]),
        ],
        presets: vec![],
        pieces: |_| vec![],
        build: |_| Err("Heads are made in their own mode.".into()),
    }
}

// ---- The shelf ----

/// Something to pick by its picture. It sets all that belongs to its group.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ready {
    pub group: &'static str,
    pub name: &'static str,
    pub values: Values,
}

pub static SHELF: LazyLock<Vec<Ready>> = LazyLock::new(|| {
    /// The settings of a group, and the names in it with what they set these to.
    type Group = (&'static str, &'static [&'static str], &'static [(&'static str, &'static [f64])]);
    let groups: [Group; 8] = [
        ("Face", &["half", "chin", "forehead", "cheeks", "jaw", "point"], &[
            ("Standard", &[100.0, 100.0, 100.0, 100.0, 100.0, 100.0]),
            ("Round", &[103.0, 95.0, 102.0, 110.0, 106.0, 86.0]),
            ("Slim", &[95.0, 103.0, 98.0, 94.0, 93.0, 106.0]),
            ("Heart", &[101.0, 100.0, 105.0, 103.0, 91.0, 116.0]),
            ("Strong jaw", &[99.0, 103.0, 99.0, 97.0, 114.0, 84.0]),
        ]),
        ("Brows", &["browUp", "browTilt", "browWide", "browThick"], &[
            ("Standard", &[0.0, 0.0, 100.0, 100.0]),
            ("Thin", &[1.0, 0.0, 104.0, 60.0]),
            ("Thick", &[0.0, 0.0, 100.0, 175.0]),
            ("Stern", &[-1.0, 10.0, 100.0, 130.0]),
            ("Worried", &[2.0, -11.0, 92.0, 110.0]),
        ]),
        ("Eyes", &["eyeWide", "eyeTall", "eyeTilt"], &[
            ("Standard", &[100.0, 100.0, 0.0]),
            ("Large", &[112.0, 122.0, 0.0]),
            ("Round", &[94.0, 124.0, -2.0]),
            ("Sharp", &[108.0, 80.0, 7.0]),
            ("Gentle", &[104.0, 98.0, -7.0]),
            ("Sleepy", &[106.0, 66.0, -3.0]),
        ]),
        ("Iris", &["irisWide", "irisTall", "pupil"], &[
            ("Standard", &[100.0, 100.0, 100.0]),
            ("Large", &[120.0, 116.0, 100.0]),
            ("Small", &[78.0, 80.0, 100.0]),
            ("Wide pupil", &[104.0, 104.0, 145.0]),
            ("Narrow pupil", &[100.0, 100.0, 62.0]),
        ]),
        ("Lashes", &["lash", "wing"], &[
            ("Standard", &[100.0, 100.0]),
            ("Fine", &[62.0, 60.0]),
            ("Full", &[155.0, 120.0]),
            ("Winged", &[115.0, 155.0]),
        ]),
        ("Nose", &["nose", "noseWide", "noseUp"], &[
            ("Standard", &[100.0, 100.0, 0.0]),
            ("Small", &[62.0, 85.0, 1.0]),
            ("Turned up", &[105.0, 95.0, 4.0]),
            ("Long", &[145.0, 100.0, -3.0]),
        ]),
        ("Mouth", &["mouthWide", "smile"], &[
            ("Standard", &[100.0, 0.0]),
            ("Small", &[70.0, 0.0]),
            ("Smile", &[122.0, 4.5]),
            ("Serious", &[104.0, -3.0]),
        ]),
        ("Ears", &["earSize"], &[("Standard", &[100.0]), ("Small", &[72.0]), ("Large", &[128.0]), ("None", &[])]),
    ];
    let mut shelf = vec![];
    for (group, keys, list) in groups {
        for (name, numbers) in list {
            let mut values: Values = keys.iter().zip(*numbers).map(|(k, v)| (k.to_string(), Value::Text(v.to_string()))).collect();
            if group == "Ears" {
                values.insert("ears".into(), Value::On(!numbers.is_empty()));
            }
            shelf.push(Ready { group, name, values });
        }
    }
    shelf
});
/// Whether a head has this from the shelf now.
pub fn has(style: &Object, ready: &Ready) -> bool {
    let settings = style.maker().map_or(&[][..], |m| &m.settings);
    ready.values.iter().all(|(k, v)| {
        let Some(now) = settings.iter().find(|s| s.key == *k).and_then(|s| style.value(s)) else { return false };
        match (now, v) {
            (Value::Text(a), Value::Text(b)) => a.trim().parse::<f64>().ok() == b.parse::<f64>().ok(),
            (a, b) => a == b,
        }
    })
}

// ---- From settings to a face ----

/// The face that the settings describe, before it is made larger for its wearer.
pub(crate) fn faced(head: &Head, values: &[f64]) -> Result<Face, String> {
    Ok(measured(&head.style.given(values, None)?).0)
}

fn measured(g: &Given) -> (Face, Wearer) {
    let n = |key: &str| g.number(key);
    let wearer = Wearer {
        around: n("around"), wide: n("wide"), deep: n("deep"), tall: n("tall"), pupils: n("pupils"),
        glasses: g.on("glasses"), room: n("room"), neck: n("neck"),
    };
    let base = match g.text("style") {
        "doll" => Face::doll(),
        "furry" => Face::furry(),
        _ => Face::anime(),
    };
    // What a style does not have is not asked for, and stays as it is.
    let asked = |key: &str| g.maker.settings.iter().find(|s| s.key == key).and_then(|s| s.when.as_ref()).is_none_or(|(on, l)| on != "style" || l.contains(&g.text("style").into()));
    let share = |key: &str, v: f64| if asked(key) { v * n(key) / 100.0 } else { v };
    let more = |key: &str, v: f64| if asked(key) { v + n(key) } else { v };
    let face = Face {
        half: share("half", base.half),
        crown: share("crown", base.crown),
        chin: share("chin", base.chin),
        forehead: share("forehead", base.forehead),
        cheeks: share("cheeks", base.cheeks),
        jaw: share("jaw", base.jaw),
        point: share("point", base.point),
        profile: more("profile", base.profile),
        nose: share("nose", base.nose),
        nose_wide: share("noseWide", base.nose_wide),
        nose_up: more("noseUp", base.nose_up),
        // The eyes go along with the width, or they would reach around the sides of a slim head.
        eye_wide: share("eyeWide", share("half", base.eye_wide)),
        eye_tall: share("eyeTall", base.eye_tall),
        eye_apart: share("eyeApart", share("half", base.eye_apart)),
        eye_up: more("eyeUp", base.eye_up),
        eye_tilt: more("eyeTilt", base.eye_tilt),
        brow_up: more("browUp", base.brow_up),
        eye_front: n("eyeFront") / 100.0,
        eye_deep: n("eyeDeep"),
        lids: share("lids", base.lids),
        wings: share("noseWings", base.wings),
        fine: Fine {
            iris: DVec2::new(n("irisWide"), n("irisTall")) / 100.0,
            iris_at: DVec2::new(n("irisOut"), n("irisUp")),
            pupil: share("pupil", 1.0),
            shine: share("shine", 1.0),
            lash: share("lash", 1.0),
            wing: share("wing", 1.0),
            brow_wide: share("browWide", 1.0),
            brow_thick: share("browThick", 1.0),
            brow_out: more("browOut", 0.0),
            brow_tilt: more("browTilt", 0.0),
            line: share("mouthLine", 1.0),
            ear_up: more("earUp", 0.0),
            // Those of an animal are other settings, and what is not asked for adds nothing.
            ear_out: more("earOut", 0.0) + more("earTurn", 0.0),
            ear_lean: more("earBack", 0.0) + more("earLean", 0.0),
            ear_apart: share("earApart", 1.0),
        },
        hole: n("hole"),
        hole_step: n("holeStep"),
        mouth_wide: share("mouthWide", base.mouth_wide),
        mouth_at: base.mouth_at - n("mouthUp") / base.chin,
        smile: more("smile", base.smile),
        lips: share("lips", base.lips),
        muzzle: share("muzzle", base.muzzle),
        muzzle_wide: share("muzzleWide", base.muzzle_wide),
        mouth_open: if asked("mouthOpen") { n("mouthOpen") } else { base.mouth_open },
        ears: if g.on("ears") { base.ears * n("earSize") / 100.0 } else { 0.0 },
        wall: n("wall"),
        neck: n("neck"),
        cover: match g.text("cover") { "most" => Cover::Most, "half" => Cover::Half, _ => Cover::Full },
        opens: if g.text("opens") == "lift" { Opens::Lift } else { Opens::Hinge },
        closing: match g.text("closing") { "latches" => Closing::Latches, "screws" => Closing::Screws, _ => Closing::Magnets },
        vents: g.on("vents"),
        parted: asked("parted") && g.on("parted"),
        wig: if !asked("wig") { Wig::None } else { match g.text("wig") { "line" => Wig::Line, "tape" => Wig::Tape, "sew" => Wig::Sew, "magnets" => Wig::Magnets, _ => Wig::None } },
        band: if g.text("cover") == "half" { n("band") } else { base.band },
        bed: g.on("fit").then(|| DVec3::new(n("bedX"), n("bedY"), n("bedZ"))),
        ..base
    };
    (face, wearer)
}

// ---- The bodies ----

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Facts {
    pub rows: Vec<(String, String)>,
    /// What one has to buy for it.
    pub needs: String,
    /// How much larger than its settings say it was made for its wearer. 0 if that is not known.
    #[serde(skip)]
    pub larger: f64,
    /// The settings it was made from, and what their formulas came to.
    #[serde(skip)]
    pub from: Option<(Head, Vec<f64>)>,
}

pub struct Built {
    /// One for every slot, with nothing in those that are not needed.
    pub parts: Vec<Option<Arc<Part>>>,
    pub spots: Vec<Placement>,
    pub facts: Facts,
    pub notes: Vec<String>,
}

/// All that takes long to make. Colors and how it is shown come after.
struct Shape {
    parts: Vec<(usize, Part)>,
    /// Which piece of the front it is let into.
    into: Vec<(usize, usize)>,
    /// The pegs beside each other on the bed.
    pegs: Option<Part>,
    /// How each piece of the halves lies on the bed, and whether it fits.
    lies: Vec<(usize, DQuat, bool)>,
    built: head::Built,
    larger: f64,
    /// How far around a neck may be, as measured on the halves.
    neck: f64,
    rooms: Vec<(&'static str, f64)>,
}

/// The last few, because trying out colors or opening a head changes no shape.
static LAST: Mutex<Vec<(String, Arc<Shape>)>> = Mutex::new(vec![]);
const KEEP: usize = 3;

fn shape(face: &Face, wearer: &Wearer) -> Result<Arc<Shape>, String> {
    let key = format!("{face:?} {wearer:?}");
    let last = || LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, s)) = last().iter().find(|l| l.0 == key) {
        return Ok(s.clone());
    }
    let (fit, larger) = head::fitted(face, wearer);
    fit.check()?;
    let rooms = head::spare(&fit, wearer);
    let mut built = head::build_for(&fit, wearer, [0; 6])?;
    let neck = built.neck_room();
    let (mut parts, mut into, mut lies, mut pegs) = (vec![], vec![], vec![], None);
    let mut count = std::collections::HashMap::<&str, usize>::new();
    for ((name, mesh), piece) in std::mem::take(&mut built.parts).into_iter().zip(built.into.clone()) {
        let two = |at: usize| mesh.sides().into_iter().enumerate().map(move |(i, m)| (at + i * if at == EARS { 1 } else { 3 }, m)).collect();
        let nth = count.entry(name).or_default();
        *nth += 1;
        let slot = |at: usize| {
            let more = MORE.iter().find(|m| m.0 == at).map_or(at + 1, |m| m.1);
            if *nth == 1 { at } else { more + (*nth - 2).min(if at < EYES { 14 } else { 2 }) }
        };
        let list: Vec<(usize, crate::mesh::TriMesh)> = match name {
            "Front" => vec![(slot(FRONT), mesh)],
            "Back" => vec![(slot(BACK), mesh)],
            "Eyes" => two(EYES),
            "Eye darks" => two(EYES + 1),
            "Iris" => two(EYES + 2),
            "Lashes" => vec![(slot(LASHES), mesh)],
            "Brows" => vec![(slot(BROWS), mesh)],
            "Mouth" => vec![(slot(MOUTH), mesh)],
            "Nose" => vec![(slot(NOSE), mesh)],
            "Pegs" => {
                pegs = Some(Part::smooth(head::pegs_on_bed(built.pegs)?)?);
                vec![(PEGS, mesh)]
            }
            _ => two(EARS),
        };
        for (slot, mesh) in list.into_iter().filter(|l| !l.1.tris.is_empty()) {
            if slot < PEGS {
                let points: Vec<DVec3> = mesh.positions.iter().step_by((mesh.positions.len() / 20000).max(1)).map(|p| p.as_dvec3()).collect();
                let (turn, over) = fit.bed.map_or((DQuat::IDENTITY, 0.0), |bed| head::lie(&points, bed));
                lies.push((slot, turn, over < 1.0));
            } else if slot != PEGS && !(EYES..LASHES).contains(&slot) && !(EARS..EARS + 2).contains(&slot) {
                into.push((slot, piece));
            }
            let mut part = Part::smooth(mesh)?;
            let at = DVec3::new(0.0, built.axis.x, built.axis.y);
            // Of all else, like the eyes, nothing can be sculpted without it no longer fitting.
            if slot < PEGS {
                let hinge = (fit.cover == Cover::Full && fit.opens == Opens::Hinge).then(|| ((at - DVec3::X * 26.0).as_vec3(), (at + DVec3::X * 26.0).as_vec3(), 26.0));
                part.keep = Some(Arc::new(Keep { middle: Some(DVec3::new(0.0, -6.0, -0.12 * fit.chin).as_vec3()), rods: hinge.into_iter().collect(), least: (fit.wall as f32 - 1.0).max(1.4) }));
            } else if (EARS..EARS + 2).contains(&slot) {
                part.keep = Some(Arc::new(Keep { middle: None, rods: built.pins.iter().map(|(a, b)| (a.as_vec3(), b.as_vec3(), 3.0)).collect(), least: 2.0 }));
            }
            parts.push((slot, part));
        }
    }
    let new = Arc::new(Shape { parts, into, pegs, lies, built, larger, neck, rooms });
    let mut all = last();
    all.truncate(KEEP - 1);
    all.insert(0, (key, new.clone()));
    Ok(new)
}

/// How far the back swings open in the picture of it.
const SWING: f64 = 75.0;

pub fn build(head: &Head, values: &[f64]) -> Result<Built, String> {
    let g = head.style.given(values, None)?;
    let (face, wearer) = measured(&g);
    let shape = shape(&face, &wearer)?;
    let color = |slot: usize| {
        let kind = piece_kind(slot);
        let of = |s: &&Setting| matches!(&s.kind, crate::object::Kind::Color { pieces } if pieces.iter().any(|p| p == kind));
        g.maker.settings.iter().find(of).map_or(0, |s| g.color(&s.key))
    };
    let mut parts: Vec<Option<Arc<Part>>> = vec![None; SLOTS];
    let apart = g.text("show") == "apart";
    for (slot, part) in &shape.parts {
        let part = if let (PEGS, true, Some(pegs)) = (*slot, apart, &shape.pegs) { pegs } else { part };
        parts[*slot] = Some(Arc::new(part.recolored(color(*slot))));
    }

    // The pegs of the back would stay behind, and inside of the walls nobody sees them.
    if g.text("show") == "open" && face.cover == Cover::Full {
        parts[PEGS] = None;
    }

    // It stands on its lower edge.
    let bounds = |slots: &[usize]| {
        let all = shape.parts.iter().filter(|p| slots.contains(&p.0)).map(|p| p.1.bounds);
        all.fold(None, |sum: Option<crate::mesh::Aabb>, b| Some(sum.map_or(b, |s| s.union(b))))
    };
    let halves: Vec<usize> = (FRONT..PEGS).collect();
    let whole = bounds(&halves).ok_or("Nothing is left of the head.")?;
    let up = Placement::at(DVec3::Z * -whole.min.z as f64);
    let mut spots = vec![up; SLOTS];
    match g.text("show") {
        "open" if face.cover != Cover::Full => {}
        "open" if face.opens == Opens::Lift => spots[BACK..PEGS].fill(up.then(&Placement::at(DVec3::Y * 110.0))),
        "open" => {
            let axis = DVec3::new(0.0, shape.built.axis.x, shape.built.axis.y);
            let turn = DQuat::from_rotation_x(SWING.to_radians());
            let swing = Placement { pos: axis - turn * axis, rot: turn, scale: 1.0 };
            spots[BACK..32].fill(up.then(&swing));
        }
        "apart" => {
            let gap = 15.0;
            // The pieces of the front in one row, those of the back in one behind it. Each
            // lies as it fits on the bed.
            let (mut first, mut next) = (0.0, 0.0);
            for (from, to) in [(FRONT, BACK), (BACK, PEGS)] {
                let mut laid = vec![];
                for (slot, turn, _) in shape.lies.iter().filter(|l| (from..to).contains(&l.0)) {
                    let Some((_, part)) = shape.parts.iter().find(|p| p.0 == *slot) else { continue };
                    let (low, high) = part.vertices.iter().map(|v| *turn * v.position.as_dvec3()).fold((DVec3::MAX, DVec3::MIN), |(a, z), p| (a.min(p), z.max(p)));
                    laid.push((*slot, *turn, low, high));
                }
                let deep = laid.iter().map(|l| l.3.y - l.2.y).fold(0.0, f64::max);
                let long: f64 = laid.iter().map(|l| l.3.x - l.2.x + gap).sum::<f64>() - gap;
                let mut x = -long / 2.0;
                for (slot, turn, low, high) in laid {
                    spots[slot] = Placement { pos: DVec3::new(x - low.x, next - low.y + (deep - high.y + low.y) / 2.0, -low.z), rot: turn, scale: 1.0 };
                    x += high.x - low.x + gap;
                }
                if from == FRONT {
                    first = next;
                }
                next += deep + gap;
            }
            // What is let into the front stays in it.
            for (slot, piece) in &shape.into {
                spots[*slot] = spots[FRONT + piece];
            }
            spots[PEGS] = Placement::at(DVec3::new(0.0, next, 0.0));
            let first = first - gap;
            let wide = whole.size().x as f64;
            for (i, side) in [1.0, -1.0].into_iter().enumerate() {
                // The eyes lie on their faces.
                let out = shape.built.seat_out;
                let turn = DQuat::from_rotation_arc(DVec3::new(side * out.x, out.y, out.z), -DVec3::Z);
                let Some((_, white)) = shape.parts.iter().find(|p| p.0 == EYES + i * 3) else { continue };
                let ends = white.vertices.iter().map(|v| turn * v.position.as_dvec3()).fold((DVec3::MAX, DVec3::MIN), |(a, z), p| (a.min(p), z.max(p)));
                let near = if side > 0.0 { ends.0.x } else { ends.1.x };
                spots[EYES + i * 3..EYES + i * 3 + 3].fill(Placement { pos: DVec3::new(side * gap / 2.0 - near, first - ends.1.y, -ends.0.z), rot: turn, scale: 1.0 });
                if let Some(b) = bounds(&[EARS + i]) {
                    let to = DVec3::new(-side * (wide / 2.0 + gap + b.size().x as f64 / 2.0), first - b.size().y as f64 / 2.0, 0.0);
                    spots[EARS + i] = Placement::at(DVec3::new(to.x - b.center().x as f64, to.y - b.center().y as f64, -b.min.z as f64));
                }
            }
        }
        _ => {}
    }

    let mm = |v: f64| format!("{v:.0} mm");
    let least = |name: &str| shape.rooms.iter().filter(|r| r.0 == name).map(|r| r.1).fold(f64::MAX, f64::min) + wearer.room;
    // With the ears of an animal, which are pieces of their own.
    let all: Vec<usize> = (0..SLOTS).collect();
    let size = bounds(&all).map_or(whole, |b| b).size();
    let mut rows = vec![
        ("Around the outside".to_string(), mm(shape.built.around)),
        ("Width, depth, height".into(), format!("{:.0} × {:.0} × {:.0} mm", size.x, size.y, size.z)),
        ("Padding at the forehead".into(), mm(least("the forehead"))),
        ("Padding at the sides".into(), mm(least("the sides"))),
        ("Padding at the back".into(), mm(least("the back of the head"))),
        ("Padding at the crown".into(), mm(least("the crown") + 3.0)),
    ];
    match face.cover {
        Cover::Full => rows.push(("Opening for the neck".into(), format!("{:.0} mm around", shape.neck))),
        Cover::Most => rows.extend(shape.built.way_in.map(|w| ("Opening to put it on".into(), format!("{:.0} × {:.0} mm", w[1], w[0])))),
        Cover::Half => {}
    }
    let (air, far) = head::air(&shape.built.air);
    let near: f64 = shape.built.air.iter().filter(|a| a.place == Place::Mouth).map(|a| a.area).sum();
    let cm = |v: f64| format!("{:.1} cm²", v / 100.0);
    rows.push(("Openings for air".into(), cm(air)));
    rows.push(("Of these at the mouth".into(), if near > 0.0 { cm(near) } else { "none".into() }));
    if shape.lies.len() > if face.cover == Cover::Full { 2 } else { 1 } {
        rows.push(("Cut into".into(), format!("{} pieces, with {} pegs", shape.lies.len(), shape.built.pegs)));
    }
    let mut notes = vec![];
    if wearer.square().is_none() {
        notes.push("Around, width and depth of your head do not belong together. Measure them again, all at the widest place.".to_string());
    }
    if shape.larger > 1.0 {
        notes.push(format!("The whole head is {:.1} % larger than the style has it, so that yours fits.", (shape.larger - 1.0) * 100.0));
    }
    if face.cover == Cover::Full && shape.neck + 1.0 < wearer.neck {
        notes.push(format!("The opening for the neck is only {:.0} mm around, and your neck is {:.0} mm. This style has no more room between what closes it.", shape.neck, wearer.neck));
    }
    if let Some([.., room]) = shape.built.way_in.filter(|w| w[2] < -4.0) {
        notes.push(format!("The opening is about {:.0} mm too narrow on each side to put it on over your head. Make the head wider, or take the whole head in two halves.", -room));
    }
    if face.cover != Cover::Half {
        if air < head::AIR {
            notes.push(format!("The openings for air are too small: {} instead of at least {}. Turn on the holes for air, or make the holes to look through larger.", cm(air), cm(head::AIR)));
        } else if far < head::AIR_APART {
            notes.push("All openings for air are close together, so one hand or a collar could cover them. Turn on the holes for air.".into());
        }
    }
    if face.cover == Cover::Full && face.closing == Closing::Screws {
        notes.push("With screws nobody can take the head off quickly, and you cannot do it alone. Magnets and latches open with a pull.".into());
    }
    if shape.lies.iter().any(|l| !l.2) {
        notes.push("A piece of it is still too large for this printer.".into());
    }
    Ok(Built { parts, spots, facts: Facts { rows, needs: needs(&face, &shape.built), larger: shape.larger, from: Some((head.clone(), values.to_vec())) }, notes })
}

/// What to buy for a head.
fn needs(f: &Face, built: &head::Built) -> String {
    let mut list = vec![];
    // Pairs of small and large magnets, and what they are for.
    if f.cover == Cover::Full {
        if f.opens == Opens::Hinge {
            list.push("The hinge needs a rod of 4 mm, 50 mm long.".to_string());
        }
        let twice = f.opens == Opens::Lift;
        list.push(match f.closing {
            Closing::Magnets => format!("The seam takes 2 pairs of magnets of 8 × 3 mm below and {} pairs of 5 × 2 mm above. Put them in so that they pull.", if twice { 4 } else { 2 }),
            Closing::Latches => "The latches are part of the print. Use PETG for them, as PLA tires sooner.".into(),
            Closing::Screws => format!("The seam takes {} countersunk screws M3 × 10 with nuts.", if twice { 4 } else { 2 }),
        });
    }
    if f.cover == Cover::Half {
        list.push(format!("It takes two elastic bands {:.0} mm wide: one around the back of the head, and one from the crown down to it.", f.band));
    }
    list.push("Each eye takes 3 pairs of magnets of 5 × 2 mm.".into());
    match f.wig {
        Wig::Magnets => list.push("The wig takes 5 magnets of 5 × 2 mm inside, and as many in the wig.".into()),
        Wig::Tape => list.push("The wig takes 3 pieces of hook and loop, 30 × 18 mm.".into()),
        _ => {}
    }
    if built.pegs > 0 {
        list.push("Glue the pieces with the pegs between them. The numbers inside tell their order. Use epoxy for PETG.".into());
    }
    list.push("This is no safety test. Try the head with somebody present, and take it off every 15 to 30 minutes.".into());
    list.join(" ")
}
