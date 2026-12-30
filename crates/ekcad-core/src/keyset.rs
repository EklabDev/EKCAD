//! A set of keycaps: keys with places, sizes and legends, and one style for all.

use crate::font;
use crate::geom::{Part, Placement};
use crate::keycap::{Cap, Dish, Homing, Ink, Mark, Outline, PROFILES, Row, Stem, StemKind, form, stabilizer};
use crate::object::{Given, Maker, Object, Preset, Setting, Value};
use crate::planar::{Loops, bounds, loops_of, section};
use glam::{DVec2, DVec3};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// A stem that is a body of its own comes this much after its cap.
pub const STEMS: usize = 128;
pub const MOST_KEYS: usize = STEMS;

/// A drawing in place of letters, one unit high.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Art {
    pub name: String,
    #[serde(with = "crate::sign::packed")]
    pub loops: Loops,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Key {
    /// Also says which body it is.
    pub id: u32,
    /// Where its middle is, in units, with y to the back.
    pub at: DVec2,
    /// In units.
    pub size: DVec2,
    /// In degrees.
    pub turn: f64,
    pub row: Row,
    pub outline: Outline,
    pub homing: Homing,
    /// Instead of the dish of the profile.
    pub dish: Option<Dish>,
    /// What it types, and what it types with Shift and with AltGr.
    pub main: String,
    pub shift: String,
    pub alt: String,
    pub front: String,
    pub art: Option<Arc<Art>>,
    pub art_front: bool,
    /// It has the colors of the keys around the letters.
    pub second: bool,
    pub color: Option<u8>,
    pub ink: Option<u8>,
    /// Just added, so its body does not exist yet.
    #[serde(skip)]
    pub fresh: bool,
}

impl Default for Key {
    fn default() -> Self {
        Self {
            id: 0,
            at: DVec2::ZERO,
            size: DVec2::ONE,
            turn: 0.0,
            row: Row::Home,
            outline: Outline::Plain,
            homing: Homing::None,
            dish: None,
            main: String::new(),
            shift: String::new(),
            alt: String::new(),
            front: String::new(),
            art: None,
            art_front: false,
            second: false,
            color: None,
            ink: None,
            fresh: false,
        }
    }
}

/// Whether two rectangles share more than an edge.
fn touch(a: &[DVec2; 4], b: &[DVec2; 4]) -> bool {
    let reach = |r: &[DVec2; 4], way: DVec2| r.iter().map(|p| p.dot(way)).fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(v), h.max(v)));
    [a[1] - a[0], a[3] - a[0], b[1] - b[0], b[3] - b[0]].into_iter().all(|way| {
        let way = way.normalize_or_zero();
        let (a, b) = (reach(a, way), reach(b, way));
        a.0 < b.1 - 0.01 && b.0 < a.1 - 0.01
    })
}

impl Key {
    /// How far to the back the middle of its back half is.
    fn back(&self) -> f64 {
        self.at.y + (self.size.y - 1.0).max(0.0) / 2.0
    }
    /// What it covers, as rectangles in units.
    fn areas(&self) -> Vec<[DVec2; 4]> {
        let turn = DVec2::from_angle(self.turn.to_radians());
        let rect = |middle: DVec2, size: DVec2| {
            let h = size / 2.0;
            [DVec2::new(-h.x, -h.y), DVec2::new(h.x, -h.y), h, DVec2::new(-h.x, h.y)].map(|p| self.at + turn.rotate(middle + p))
        };
        let mut all = vec![rect(DVec2::ZERO, self.size)];
        if self.outline == Outline::IsoEnter {
            all.push(rect(DVec2::new(-0.125, 0.5), DVec2::new(1.5, 1.0)));
        }
        all
    }
    pub fn name(&self) -> String {
        let text = [&self.main, &self.shift, &self.front].into_iter().find(|t| !t.trim().is_empty());
        match (text, &self.art) {
            (Some(t), _) => format!("Key {}", t.trim()),
            (None, Some(a)) => format!("Key {}", a.name),
            _ if self.size.x >= 3.0 => "Spacebar".into(),
            _ => "Blank key".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeySet {
    pub name: String,
    /// The settings that count for every cap.
    pub style: Object,
    pub keys: Vec<Key>,
}

impl Default for KeySet {
    fn default() -> Self {
        Self { name: "Keycaps".into(), style: Object::new("keycaps").expect("it is one of the makers"), keys: vec![] }
    }
}

impl KeySet {
    pub fn free_id(&self) -> Option<u32> {
        (0..MOST_KEYS as u32).find(|i| self.keys.iter().all(|k| k.id != *i))
    }

    /// Puts keys in, and says which numbers they got. What does not fit stays out.
    pub fn add(&mut self, keys: Vec<Key>) -> Vec<u32> {
        let mut new = vec![];
        for mut k in keys {
            let Some(id) = self.free_id() else { break };
            (k.id, k.fresh) = (id, true);
            self.keys.push(k);
            new.push(id);
        }
        new
    }

    /// Which body belongs to which key.
    pub fn key_of(&self, body: u8) -> Option<&Key> {
        self.keys.iter().find(|k| k.id as usize == body as usize % STEMS)
    }

    /// Keys that were moved get the row of the others that are as far back.
    pub fn take_rows(&mut self, moved: &[u32]) {
        let still: Vec<(f64, Row)> = self.keys.iter().filter(|k| !moved.contains(&k.id)).map(|k| (k.back(), k.row)).collect();
        for k in self.keys.iter_mut().filter(|k| moved.contains(&k.id)) {
            let y = k.back();
            // The row that most of them have.
            let near = |row: Row| still.iter().filter(|s| (s.0 - y).abs() < 0.3 && s.1 == row).count();
            if let Some(row) = Row::ALL.into_iter().filter(|r| near(*r) > 0).max_by_key(|r| near(*r)) {
                k.row = row;
            }
        }
    }

    /// Whether a key could be put in without lying on another one.
    pub fn has_room(&self, key: &Key) -> bool {
        let area = key.areas();
        !self.keys.iter().any(|k| k.areas().iter().any(|a| area.iter().any(|b| touch(a, b))))
    }

    /// The keys that lie on others.
    pub fn overlapping(&self) -> Vec<u32> {
        let mut hit = vec![false; self.keys.len()];
        let areas: Vec<_> = self.keys.iter().map(|k| k.areas()).collect();
        for i in 0..self.keys.len() {
            for j in 0..i {
                if areas[i].iter().any(|a| areas[j].iter().any(|b| touch(a, b))) {
                    (hit[i], hit[j]) = (true, true);
                }
            }
        }
        self.keys.iter().zip(hit).filter(|h| h.1).map(|h| h.0.id).collect()
    }

    /// The name of one of its bodies.
    pub fn body_name(&self, body: u8) -> String {
        let name = self.key_of(body).map_or("Key".into(), |k| k.name());
        if body as usize >= STEMS { format!("{name}, stem") } else { name }
    }

    /// How many results this needs, and which of them are there.
    pub fn slots(&self) -> Vec<bool> {
        let mut out = vec![];
        let apart = matches!(self.style.values.get("apart"), Some(Value::On(true)));
        for k in &self.keys {
            for i in std::iter::once(k.id as usize).chain(apart.then_some(k.id as usize + STEMS)) {
                if out.len() <= i {
                    out.resize(i + 1, false);
                }
                out[i] = true;
            }
        }
        out
    }
}

// ---- Settings ----

const STYLES: [(&str, &str); 4] = [("color", "A second color"), ("engraved", "Engraved"), ("raised", "Raised"), ("none", "Nothing")];
pub(crate) const LOW: &str = "Low, for Choc";
pub(crate) const STEM_KINDS: [(&str, &str); 5] =
    [("mx", "Cherry MX"), ("box", "Round, for box switches"), ("choc", "Choc"), ("alps", "Alps"), ("none", "No stem")];

pub fn maker() -> Maker {
    let (shape, own, stem, legend, color, more) = ("Shape", "Own shape", "Stem", "Legends", "Colors", "Making");
    let profiles: Vec<(&str, &str)> = PROFILES.into_iter().chain([("own", "My own")]).collect();
    let own_only = |s: Setting| s.when("profile", &["own"]);
    let shown: &[&str] = &["color", "engraved", "raised"];
    let on_mx: &[&str] = &["mx", "box", "choc", "alps"];
    Maker {
        key: "keycaps",
        name: "Keycaps",
        about: "Caps in one style for a whole keyboard",
        place: "",
        settings: vec![
            Setting::choice(shape, "profile", "Profile", &profiles),
            own_only(Setting::length(own, "baseWidth", "Width at the rim", "18.16", [8.0, 30.0])),
            own_only(Setting::length(own, "baseDepth", "Depth at the rim", "18.16", [8.0, 30.0])),
            own_only(Setting::length(own, "topWidth", "Width on top", "12", [5.0, 30.0])),
            own_only(Setting::length(own, "topDepth", "Depth on top", "14", [5.0, 30.0])),
            own_only(Setting::length(own, "height", "Height", "9", [4.0, 40.0])),
            own_only(Setting::angle(own, "tilt", "Tilt toward you", "0", [-25.0, 25.0])),
            own_only(Setting::length(own, "skew", "Top moved back", "1", [-8.0, 8.0])),
            own_only(Setting::length(own, "corner", "Corner radius at the rim", "0.8", [0.2, 6.0])),
            own_only(Setting::length(own, "topCorner", "Corner radius on top", "1.5", [0.2, 6.0])),
            Setting::length(shape, "higher", "Higher by", "0", [-4.0, 20.0]),
            Setting::length(shape, "wall", "Wall", "1.5", [0.8, 4.0]),
            Setting::length(shape, "thick", "Thickness of the top", "1.8", [0.8, 6.0]),
            Setting::choice(shape, "dish", "Dish", &[("profile", "As in the profile"), ("cylinder", "From side to side"), ("sphere", "Round"), ("flat", "Flat")]),
            Setting::length(shape, "dishDepth", "Depth of the dish", "0.8", [0.1, 4.0]).when("dish", &["cylinder", "sphere"]),
            Setting::length(shape, "pitchX", "From key to key, sideways", "19.05", [14.0, 30.0]),
            Setting::length(shape, "pitchY", "From key to key, to the back", "19.05", [14.0, 30.0]),
            Setting::choice(stem, "stem", "Switches", &STEM_KINDS),
            Setting::length(stem, "room", "Room in the stem", "0.1", [-0.2, 0.6]).when("stem", on_mx),
            Setting::length(stem, "up", "Starts above the rim", "0", [0.0, 5.0]).when("stem", on_mx),
            Setting::switch(stem, "stabs", "Stabilizer stems from 2U", true).when("stem", &["mx", "box", "choc"]),
            Setting::length(stem, "stabGap", "Stabilizers off the middle, 0 = usual", "0", [0.0, 80.0]).when_on("stabs"),
            Setting::choice(legend, "mark", "Legends", &STYLES),
            Setting::font(legend, "font", "Font", "Arial Bold").when("mark", shown),
            Setting::choice(legend, "spot", "Place", &[("center", "In the middle"), ("corner", "At the top left")]).when("mark", shown),
            Setting::length(legend, "size", "Height of a letter", "4.5", [1.0, 20.0]).when("mark", shown),
            Setting::length(legend, "frontSize", "Height on the front", "2.5", [1.0, 10.0]).when("mark", shown),
            Setting::length(legend, "deep", "Depth or height", "0.6", [0.1, 3.0]).when("mark", shown),
            Setting::color(color, "color", "Letters and numbers", 0, &[]),
            Setting::color(color, "ink", "Their legends", 1, &[]),
            Setting::color(color, "color2", "Other keys", 0, &[]),
            Setting::color(color, "ink2", "Their legends", 1, &[]),
            Setting::choice(more, "homing", "Homing keys", &[("key", "As each key says"), ("none", "Without marks")]),
            Setting::switch(more, "apart", "Stem as its own body, for sculpting", false),
            Setting::switch(more, "exact", "Exact solids for STEP, much slower", false),
        ],
        presets: vec![
            Preset::new("Cherry, two colors", &[("profile", "cherry".into()), ("mark", "color".into()), ("spot", "corner".into())]),
            Preset::new("SA, two colors", &[("profile", "sa".into()), ("mark", "color".into()), ("spot", "center".into())]),
            Preset::new(LOW, &[
                ("profile", "own".into()), ("baseWidth", "17.5".into()), ("baseDepth", "16.5".into()), ("topWidth", "14.5".into()), ("topDepth", "13.5".into()),
                ("height", "6".into()), ("tilt", "0".into()), ("skew", "0".into()), ("wall", "1.2".into()), ("thick", "1.2".into()),
                ("dish", "cylinder".into()), ("dishDepth", "0.5".into()), ("stem", "choc".into()), ("pitchX", "18".into()), ("pitchY", "17".into()),
            ]),
            Preset::new("Blank", &[("mark", "none".into())]),
        ],
        pieces: |_| vec!["Cap"],
        // Sets are built from their keys, not from here.
        build: |g| Ok((vec![Arc::into_inner(cap(g, &Key::default(), &mut vec![])?.build()?.0).ok_or("This cap is in use.")?], vec![])),
    }
}

/// Everything about one cap, from the style and the key.
pub fn cap(g: &Given, key: &Key, notes: &mut Vec<String>) -> Result<Cap, String> {
    let n = |k: &str| g.number(k);
    let own_form = g.text("profile") == "own";
    let mut f = form(g.text("profile"), key.row);
    if own_form {
        f.base = DVec2::new(n("baseWidth"), n("baseDepth"));
        f.top = DVec2::new(n("topWidth"), n("topDepth"));
        (f.height, f.tilt, f.skew, f.corner, f.top_corner) = (n("height"), n("tilt"), n("skew"), n("corner"), n("topCorner"));
        f.dish = Dish::Cylinder;
    }
    f.height += n("higher");
    match g.text("dish") {
        "cylinder" => (f.dish, f.depth) = (Dish::Cylinder, n("dishDepth")),
        "sphere" => (f.dish, f.depth) = (Dish::Sphere, n("dishDepth")),
        "flat" => f.dish = Dish::Flat,
        _ => {}
    }
    if let Some(d) = key.dish {
        f.dish = d;
        if d == Dish::Arched {
            f.depth = 1.2;
        }
    }
    let pitch = DVec2::new(n("pitchX"), n("pitchY"));
    if own_form {
        // Sizes are for the usual distance between keys, and these are not.
        let by = DVec2::splat(crate::keycap::PITCH) - pitch;
        (f.base, f.top) = (f.base + by, f.top + by);
    }
    let size = match key.outline {
        Outline::IsoEnter => DVec2::new(1.25, 2.0),
        Outline::Stepped => DVec2::new(1.75, key.size.y),
        Outline::Plain => key.size,
    };
    let kind = match g.text("stem") {
        "box" => StemKind::Box,
        "choc" => StemKind::Choc,
        "alps" => StemKind::Alps,
        "none" => StemKind::None,
        _ => StemKind::Mx,
    };
    let gap = Some(n("stabGap")).filter(|v| *v > 0.0);
    let sides = stabilizer(size.max_element()).filter(|_| g.on("stabs")).map(|s| gap.unwrap_or(s));
    if sides.is_some_and(|s| s + 3.0 > size.max_element() * pitch.max_element() / 2.0) {
        return Err(format!("The stabilizer stems do not fit into {}.", key.name()));
    }
    let mark = match g.text("mark") {
        "engraved" => Mark::Engraved,
        "raised" => Mark::Raised,
        _ => Mark::Color,
    };
    let [color, ink] = if key.second { ["color2", "ink2"] } else { ["color", "ink"] }.map(|k| g.color(k));
    let mut cap = Cap {
        form: f,
        size,
        pitch,
        outline: key.outline,
        wall: n("wall"),
        thick: n("thick"),
        stem: Stem { kind, room: n("room"), up: n("up"), sides },
        homing: if g.text("homing") == "none" { Homing::None } else { key.homing },
        mark,
        deep: n("deep"),
        inks: vec![],
        color: key.color.unwrap_or(color),
        ink: key.ink.unwrap_or(ink),
        apart: g.on("apart"),
        exact: g.on("exact"),
    };
    // The surface must not lie open to the inside.
    if mark != Mark::Raised && g.text("mark") != "none" && cap.deep > cap.thick - 0.4 {
        cap.deep = (cap.thick - 0.4).max(0.1);
        notes.push(format!("The legends are only {:.1} mm deep, because the top is thin.", cap.deep));
    }
    if g.text("mark") != "none" {
        cap.inks = inks(g, key, &cap, notes);
    }
    Ok(cap)
}

/// Letters with their middle at 0, or nothing if the font lacks them.
fn letters(text: &str, font: &str, size: f64, notes: &mut Vec<String>) -> Option<Loops> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    // Arrows and signs are not in every font.
    let found = [font, "Arial Unicode MS", if cfg!(windows) { "Segoe UI Symbol" } else { "Apple Symbols" }].iter().map(|f| font::lines(text, f, size, 0.0)).collect::<Vec<_>>();
    let lines = match found.into_iter().reduce(|a, b| a.or_else(|e| b.map_err(|_| e))).unwrap() {
        Ok(l) => l,
        Err(e) => {
            if !notes.contains(&e) {
                notes.push(e);
            }
            return None;
        }
    };
    let loops: Loops = lines.into_iter().next()?.0.into_iter().flat_map(|g| g.loops.into_iter().map(move |l| l.into_iter().map(|p| p + DVec2::X * g.x).collect())).collect();
    let loops = loops_of(&section(&loops).simplify(0.01));
    let [low, high] = bounds(loops.iter().flatten())?;
    // Letters stand on one line. Arrows and signs have their middle in the middle.
    let plain = text.chars().all(|c| c.is_alphanumeric() || c.is_whitespace());
    let y = if plain { size / 2.0 } else { (low.y + high.y) / 2.0 };
    let middle = DVec2::new((low.x + high.x) / 2.0, y);
    Some(loops.into_iter().map(|l| l.into_iter().map(|p| p - middle).collect()).collect())
}

/// Makes it fit into a space, and puts it there. `side` is -1 to 1 for where
/// in that space it goes.
fn put(loops: Loops, space: [DVec2; 2], side: DVec2) -> Loops {
    let Some([low, high]) = bounds(loops.iter().flatten()) else { return vec![] };
    let (size, room) = (high - low, space[1] - space[0]);
    let scale = (room / size).min_element().min(1.0);
    let (low, high) = (low * scale, high * scale);
    let middle = (space[0] + space[1]) / 2.0;
    // From the middle it keeps its own height, so that a row of letters lines up.
    let at = |k: usize| {
        if side[k] < 0.0 {
            space[0][k] - low[k]
        } else if side[k] > 0.0 {
            space[1][k] - high[k]
        } else {
            middle[k].max(space[0][k] - low[k]).min(space[1][k] - high[k])
        }
    };
    let by = DVec2::new(at(0), at(1));
    loops.into_iter().map(|l| l.into_iter().map(|p| p * scale + by).collect()).collect()
}

fn inks(g: &Given, key: &Key, cap: &Cap, notes: &mut Vec<String>) -> Vec<Ink> {
    let (size, small, name) = (g.number("size"), g.number("frontSize"), g.text("font"));
    let mut top: Loops = vec![];
    let mut front: Loops = vec![];
    let page = cap.page(false) / 2.0;
    let wall = cap.page(true) / 2.0;
    let art = |high: f64| {
        let a = key.art.as_ref()?;
        Some(a.loops.iter().map(|l| l.iter().map(|p| *p * high).collect()).collect::<Loops>())
    };
    if let Some(a) = art(small * 1.4).filter(|_| key.art_front) {
        front.extend(put(a, [-wall, wall], DVec2::ZERO));
    } else if let Some(l) = letters(&key.front, name, small, notes) {
        front.extend(put(l, [-wall, wall], DVec2::ZERO));
    }
    if let Some(a) = art(size * 1.5).filter(|_| !key.art_front) {
        top.extend(put(a, [-page, page], DVec2::ZERO));
    } else {
        // Words are smaller than letters.
        let high = |t: &str| if t.trim().chars().count() > 1 { size * 0.62 } else { size };
        let corner = g.text("spot") == "corner";
        let has = |t: &String| !t.trim().is_empty();
        let several = has(&key.main) && (has(&key.shift) || has(&key.alt));
        let mut write = |text: &str, high: f64, space: [DVec2; 2], side: [f64; 2]| {
            if let Some(l) = letters(text, name, high, notes) {
                top.extend(put(l, space, side.into()));
            }
        };
        if !several {
            let text = if has(&key.main) { &key.main } else { &key.shift };
            write(text, high(text), [-page, page], if corner { [-1.0, 1.0] } else { [0.0, 0.0] });
        } else {
            // Shift above, the key itself below it, and AltGr at the right.
            let high = high(&key.main).min(size * 0.72);
            let split = if has(&key.alt) { page.x * 0.12 } else { page.x };
            let half = 0.3;
            let left = if corner || has(&key.alt) { -1.0 } else { 0.0 };
            if has(&key.shift) {
                write(&key.shift, high, [DVec2::new(-page.x, half), DVec2::new(split, page.y)], [left, 1.0]);
                write(&key.main, high, [-page, DVec2::new(split, -half)], [left, -1.0]);
            } else {
                write(&key.main, size, [-page, DVec2::new(split, page.y)], [left, 1.0]);
            }
            write(&key.alt, high, [DVec2::new(split + 0.5, -page.y), DVec2::new(page.x, -half)], [1.0, -1.0]);
        }
    }
    // Every short line costs an exact solid a face.
    let near = if cap.exact { 0.03 } else { 0.005 };
    let ink = |loops: Loops, front: bool| (!loops.is_empty()).then(|| Ink { loops: loops_of(&section(&loops).simplify(near)), front });
    [ink(top, false), ink(front, true)].into_iter().flatten().collect()
}

// ---- Building ----

pub struct Built {
    /// One for every slot. Empty slots have a tiny stand-in that is not shown.
    pub parts: Vec<Arc<Part>>,
    pub spots: Vec<Placement>,
    pub notes: Vec<String>,
}

/// Where the rims of all caps are, seen from above.
pub fn rims(set: &KeySet, values: &[f64]) -> Result<Vec<crate::case::Cap>, String> {
    let g = set.style.given(values, None)?;
    let pitch = DVec2::new(g.number("pitchX"), g.number("pitchY"));
    let one = |k: &Key| {
        let c = cap(&g, k, &mut vec![])?;
        let (at, way) = (k.at * pitch, DVec2::from_angle(k.turn.to_radians()));
        Ok(crate::case::Cap { at, shape: vec![c.rim().into_iter().map(|p| at + way.rotate(p)).collect()], rim: c.stem.up })
    };
    set.keys.iter().map(one).collect()
}

pub fn build(set: &KeySet, values: &[f64]) -> Result<Built, String> {
    if set.keys.is_empty() {
        return Err("There are no keys in this set yet.".into());
    }
    let g = set.style.given(values, None)?;
    let made: Vec<Result<_, String>> = set
        .keys
        .par_iter()
        .map(|k| {
            let mut notes = vec![];
            let made = cap(&g, k, &mut notes).and_then(|c| c.cached()).map_err(|e| format!("{}: {e}", k.name()))?;
            Ok((made, notes))
        })
        .collect();
    let slots = set.slots();
    let nothing = {
        let one = crate::parts::slab(crate::kit::block(DVec2::ZERO, DVec2::splat(0.01)), 0.0, 0.01, 0)?;
        Arc::new(Part::mesh(crate::geom::from_manifold(&one)?, None)?)
    };
    let mut out = Built { parts: vec![nothing; slots.len()], spots: vec![Placement::default(); slots.len()], notes: vec![] };
    let pitch = DVec2::new(g.number("pitchX"), g.number("pitchY"));
    for (k, made) in set.keys.iter().zip(made) {
        let ((cap, stem), notes) = made?;
        let place = Placement { pos: (k.at * pitch).extend(0.0), rot: glam::DQuat::from_axis_angle(DVec3::Z, k.turn.to_radians()), scale: 1.0 };
        for (i, part) in [(k.id as usize, Some(cap)), (k.id as usize + STEMS, stem)] {
            if let (Some(part), true) = (part, i < slots.len()) {
                (out.parts[i], out.spots[i]) = (part, place);
            }
        }
        notes.into_iter().for_each(|n| if !out.notes.contains(&n) { out.notes.push(n) });
    }
    Ok(out)
}
