//! Heads as a step of a design: their settings, the shelf of ready shapes, and
//! the bodies they come to. How a head is made is in `head`.
//!
//! Sizes of the face are shares of what the style has, so a changed face stays
//! changed in the same way when the style is another one.

use crate::geom::{Part, Placement};
use crate::head::{self, Face, Wearer};
use crate::object::{Given, Maker, Object, Setting, Value, Values};
use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, LazyLock, Mutex};

pub const MAKER: &str = "head";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Head {
    pub name: String,
    pub style: Object,
}
impl Default for Head {
    fn default() -> Self {
        Self { name: "Head".into(), style: Object::new(MAKER).unwrap() }
    }
}

/// Every piece keeps its place, whatever the settings are. Between them is room
/// for the parts that a head may be cut into.
pub const SLOTS: usize = 64;
const FRONT: usize = 0;
const BACK: usize = 16;
/// White, dark and iris of one eye, then of the other.
const EYES: usize = 40;
const LASHES: usize = 48;
const BROWS: usize = 49;
const MOUTH: usize = 50;
const NOSE: usize = 51;
const EARS: usize = 52;

/// What the color settings call it.
pub fn piece_kind(slot: usize) -> &'static str {
    match slot {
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
        _ => "",
    }
}
/// Left and right are as one sees them from the front.
pub fn piece_name(slot: usize) -> String {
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
        s => piece_kind(s),
    }
    .into()
}

const HUMAN: [&str; 2] = ["anime", "doll"];

pub fn maker() -> Maker {
    let (you, face, nose, eyes, mouth, ears, print, color) = ("Your head", "Face", "Nose", "Eyes", "Mouth", "Ears", "Making it", "Colors");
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
            share(nose, "nose", "Nose, forward", [40.0, 170.0]).when("style", &HUMAN),
            share(nose, "noseWide", "Width of the nose", [70.0, 145.0]),
            Setting::length(nose, "noseUp", "Nose higher by", "0", [-6.0, 7.0]).when("style", &HUMAN),
            share(eyes, "eyeWide", "Width of the eyes", [75.0, 125.0]),
            share(eyes, "eyeTall", "Height of the eyes", [60.0, 135.0]),
            share(eyes, "eyeApart", "Distance of the eyes", [92.0, 108.0]),
            Setting::length(eyes, "eyeUp", "Eyes higher by", "0", [-10.0, 14.0]),
            Setting::angle(eyes, "eyeTilt", "Outer corners up by", "0", [-10.0, 12.0]),
            Setting::length(eyes, "browUp", "Brows higher by", "0", [-3.0, 10.0]).when("style", &HUMAN),
            Setting::length(eyes, "hole", "Holes to look through", "1.5", [0.8, 2.5]),
            Setting::length(eyes, "holeStep", "From hole to hole", "2.4", [1.6, 4.0]),
            share(mouth, "mouthWide", "Width of the mouth", [60.0, 135.0]),
            Setting::length(mouth, "mouthUp", "Mouth higher by", "0", [-5.0, 6.0]),
            Setting::length(mouth, "smile", "Corners up by", "0", [-5.0, 6.0]),
            share(mouth, "lips", "Fullness of the lips", [50.0, 140.0]).when("style", &["doll"]),
            share(mouth, "muzzle", "Muzzle, forward", [40.0, 130.0]).when("style", &["furry"]),
            share(mouth, "muzzleWide", "Width of the muzzle", [85.0, 120.0]).when("style", &["furry"]),
            Setting::length(mouth, "mouthOpen", "Mouth open", "10", [4.0, 16.0]).when("style", &["furry"]),
            Setting::switch(ears, "ears", "With ears", true),
            share(ears, "earSize", "Size of the ears", [60.0, 135.0]).when_on("ears"),
            Setting::length(print, "wall", "Wall", "2.6", [2.0, 4.0]),
            Setting::choice(print, "show", "Show it", &[("closed", "Closed"), ("open", "Open"), ("apart", "Taken apart, for printing")]),
            Setting::color(color, "skin", "Head", 0, &["Front", "Back", "Ear"]),
            Setting::color(color, "white", "White of the eyes", 6, &["Eye"]),
            Setting::color(color, "iris", "Iris", 3, &["Iris"]),
            Setting::color(color, "dark", "Pupils and lashes", 7, &["Dark", "Lashes"]),
            Setting::color(color, "brows", "Brows", 5, &["Brows"]).when("style", &HUMAN),
            Setting::color(color, "lipColor", "Mouth", 1, &["Mouth"]).when("style", &HUMAN),
            Setting::color(color, "noseColor", "Nose", 1, &["Nose"]).when("style", &["furry"]),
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
    let groups: [Group; 5] = [
        ("Face", &["half", "chin", "forehead", "cheeks", "jaw", "point"], &[
            ("Standard", &[100.0, 100.0, 100.0, 100.0, 100.0, 100.0]),
            ("Round", &[103.0, 95.0, 102.0, 110.0, 106.0, 86.0]),
            ("Slim", &[95.0, 103.0, 98.0, 94.0, 93.0, 106.0]),
            ("Heart", &[101.0, 100.0, 105.0, 103.0, 91.0, 116.0]),
            ("Strong jaw", &[99.0, 103.0, 99.0, 97.0, 114.0, 84.0]),
        ]),
        ("Eyes", &["eyeWide", "eyeTall", "eyeTilt"], &[
            ("Standard", &[100.0, 100.0, 0.0]),
            ("Large", &[112.0, 122.0, 0.0]),
            ("Round", &[94.0, 124.0, -2.0]),
            ("Sharp", &[108.0, 80.0, 7.0]),
            ("Gentle", &[104.0, 98.0, -7.0]),
            ("Sleepy", &[106.0, 66.0, -3.0]),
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
        ..base
    };
    (face, wearer)
}

// ---- The bodies ----

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Facts {
    pub rows: Vec<(String, String)>,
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
    let mut built = head::build(&fit, [0; 6])?;
    let neck = built.neck_room();
    let mut parts = vec![];
    for (name, mesh) in std::mem::take(&mut built.parts) {
        let two = |at: usize| mesh.sides().into_iter().enumerate().map(move |(i, m)| (at + i * if at == EARS { 1 } else { 3 }, m)).collect();
        let list: Vec<(usize, crate::mesh::TriMesh)> = match name {
            "Front" => vec![(FRONT, mesh)],
            "Back" => vec![(BACK, mesh)],
            "Eyes" => two(EYES),
            "Eye darks" => two(EYES + 1),
            "Iris" => two(EYES + 2),
            "Lashes" => vec![(LASHES, mesh)],
            "Brows" => vec![(BROWS, mesh)],
            "Mouth" => vec![(MOUTH, mesh)],
            "Nose" => vec![(NOSE, mesh)],
            _ => two(EARS),
        };
        for (slot, mesh) in list.into_iter().filter(|l| !l.1.tris.is_empty()) {
            parts.push((slot, Part::smooth(mesh)?));
        }
    }
    let new = Arc::new(Shape { parts, built, larger, neck, rooms });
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
    for (slot, part) in &shape.parts {
        parts[*slot] = Some(Arc::new(part.recolored(color(*slot))));
    }

    // It stands on its lower edge.
    let bounds = |slots: &[usize]| {
        let all = shape.parts.iter().filter(|p| slots.contains(&p.0)).map(|p| p.1.bounds);
        all.fold(None, |sum: Option<crate::mesh::Aabb>, b| Some(sum.map_or(b, |s| s.union(b))))
    };
    let whole = bounds(&[FRONT, BACK]).ok_or("Nothing is left of the head.")?;
    let up = Placement::at(DVec3::Z * -whole.min.z as f64);
    let mut spots = vec![up; SLOTS];
    match g.text("show") {
        "open" => {
            let axis = DVec3::new(0.0, shape.built.axis.x, shape.built.axis.y);
            let turn = DQuat::from_rotation_x(SWING.to_radians());
            let swing = Placement { pos: axis - turn * axis, rot: turn, scale: 1.0 };
            spots[BACK..32].fill(up.then(&swing));
        }
        "apart" => {
            let gap = 15.0;
            let down = |slots: &[usize], x: f64| bounds(slots).map(|b| Placement::at(DVec3::new(x, 0.0, -b.min.z as f64)));
            let wide = whole.size().x as f64;
            spots[..BACK].fill(down(&[FRONT], 0.0).unwrap_or_default());
            // What is let into the front stays in it.
            let front = spots[FRONT];
            spots[LASHES..=NOSE].fill(front);
            spots[BACK..32].fill(down(&[BACK], wide + gap).unwrap_or_default());
            let first = whole.min.y as f64 - gap;
            for (i, side) in [1.0, -1.0].into_iter().enumerate() {
                // The eyes lie on their faces.
                let out = shape.built.seat_out;
                let turn = DQuat::from_rotation_arc(DVec3::new(side * out.x, out.y, out.z), -DVec3::Z);
                let Some((_, white)) = shape.parts.iter().find(|p| p.0 == EYES + i * 3) else { continue };
                let ends = white.vertices.iter().map(|v| turn * v.position.as_dvec3()).fold((DVec3::MAX, DVec3::MIN), |(a, z), p| (a.min(p), z.max(p)));
                let near = if side > 0.0 { ends.0.x } else { ends.1.x };
                spots[EYES + i * 3..EYES + i * 3 + 3].fill(Placement { pos: DVec3::new(side * gap / 2.0 - near, first - ends.1.y, -ends.0.z), rot: turn, scale: 1.0 });
                if let Some(b) = bounds(&[EARS + i]) {
                    let to = DVec3::new(-(wide / 2.0 + gap + b.size().x as f64 / 2.0), side * (b.size().y as f64 / 2.0 + gap / 2.0), 0.0);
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
    let rows = vec![
        ("Around the outside".to_string(), mm(shape.built.around)),
        ("Width, depth, height".into(), format!("{:.0} × {:.0} × {:.0} mm", size.x, size.y, size.z)),
        ("Padding at the forehead".into(), mm(least("the forehead"))),
        ("Padding at the sides".into(), mm(least("the sides"))),
        ("Padding at the back".into(), mm(least("the back of the head"))),
        ("Padding at the crown".into(), mm(least("the crown") + 3.0)),
        ("Opening for the neck".into(), format!("{:.0} mm around", shape.neck)),
    ];
    let mut notes = vec![];
    if wearer.square().is_none() {
        notes.push("Around, width and depth of your head do not belong together. Measure them again, all at the widest place.".to_string());
    }
    if shape.larger > 1.0 {
        notes.push(format!("The whole head is {:.1} % larger than the style has it, so that yours fits.", (shape.larger - 1.0) * 100.0));
    }
    if shape.neck + 1.0 < wearer.neck {
        notes.push(format!("The opening for the neck is only {:.0} mm around, and your neck is {:.0} mm. This style has no more room between its magnets.", shape.neck, wearer.neck));
    }
    Ok(Built { parts, spots, facts: Facts { rows, from: Some((head.clone(), values.to_vec())) }, notes })
}
