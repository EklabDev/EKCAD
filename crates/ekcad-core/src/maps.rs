//! Models of places: the ground with its hills, and on it buildings, roads,
//! railways, water and green, each as a body of its own that is let into the
//! ground. So every one can have its color, and all can be printed at once.

use crate::geom::{Part, from_manifold, to_manifold};
use crate::land::{Area, Heights, Kind, Land, Roof, Thing};
use crate::mesh::TriMesh;
use crate::object::{Given, Maker, Object, Preset, Setting, Value};
use crate::parts::slab;
use crate::planar::{Loops, area as size_of, bounds, grow, loops_of, section, tidy};
use glam::DVec2;
use manifold3d::{CrossSection, Manifold};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

pub const MAKER: &str = "map";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Map {
    pub name: String,
    pub style: Object,
    /// What is on it now, or what one is about to get.
    pub area: Area,
    /// Tells one map from another. 0 while there is none.
    pub stamp: u64,
}
impl Default for Map {
    fn default() -> Self {
        Self { name: "Map".into(), style: Object::new(MAKER).unwrap(), area: Area::default(), stamp: 0 }
    }
}

/// Every layer keeps its place, whether there is anything in it or not.
pub const LAYERS: [&str; 7] = ["Ground", "Green", "Water", "Paths", "Railways", "Roads", "Buildings"];
pub const SLOTS: usize = 8;
const GROUND: usize = 0;
const GREEN: usize = 1;
const WATER: usize = 2;
const PATHS: usize = 3;
const RAILS: usize = 4;
const ROADS: usize = 5;
const BUILDINGS: usize = 6;

pub const CREDIT: &str = "© OpenStreetMap contributors";
pub const LICENSE: &str = "openstreetmap.org/copyright";

pub fn maker() -> Maker {
    let (size, ground, buildings, roads, water, color) = ("Size", "Ground", "Buildings", "Roads and railways", "Water and green", "Colors");
    Maker {
        key: MAKER,
        name: "Map",
        about: "A place on the map as a model: its hills, buildings, roads and water",
        place: "",
        settings: vec![
            Setting::length(size, "size", "Longest side", "150", [30.0, 1000.0]),
            Setting::choice(size, "shape", "Shape", &[("whole", "Rectangle"), ("round", "Round"), ("hexagon", "Hexagon")]),
            Setting::length(size, "base", "Least thickness", "3", [1.0, 50.0]),
            Setting::length(size, "deep", "Colors reach down", "0.6", [0.2, 5.0]),
            Setting::switch(size, "credit", "Credit on the underside", true),
            Setting::switch(ground, "hills", "Hills", true),
            Setting::amount(ground, "hillsBy", "Height of the hills", "1", [0.1, 10.0], "×").when_on("hills"),
            Setting::amount(ground, "smooth", "Smoother", "0", [0.0, 10.0], "").when_on("hills"),
            Setting::switch(buildings, "buildings", "Buildings", true),
            Setting::amount(buildings, "tallBy", "Height of the buildings", "1", [0.1, 10.0], "×").when_on("buildings"),
            Setting::length(buildings, "low", "At least this high", "0.8", [0.2, 20.0]).when_on("buildings"),
            Setting::switch(buildings, "roofs", "Roofs", true).when_on("buildings"),
            Setting::length(buildings, "thin", "Leave out if narrower than", "0.4", [0.0, 5.0]).when_on("buildings"),
            Setting::switch(roads, "roads", "Roads", true),
            Setting::switch(roads, "paths", "Paths", false),
            Setting::switch(roads, "rails", "Railways", true),
            Setting::amount(roads, "wideBy", "Width of all of them", "1", [0.2, 5.0], "×"),
            Setting::length(roads, "narrow", "None narrower than", "0.8", [0.2, 5.0]),
            Setting::length(roads, "up", "Higher than the ground", "0.3", [0.0, 5.0]),
            Setting::switch(water, "water", "Water", true),
            Setting::length(water, "down", "Water lower than the ground", "0.6", [0.0, 5.0]).when_on("water"),
            Setting::switch(water, "green", "Parks and woods", true),
            Setting::length(water, "greenUp", "Green higher than the ground", "0.2", [0.0, 5.0]).when_on("green"),
            Setting::color(color, "groundColor", "Ground", 0, &["Ground"]),
            Setting::color(color, "buildingsColor", "Buildings", 6, &["Buildings"]).when_on("buildings"),
            Setting::color(color, "roadsColor", "Roads", 7, &["Roads"]).when_on("roads"),
            Setting::color(color, "pathsColor", "Paths", 5, &["Paths"]).when_on("paths"),
            Setting::color(color, "railsColor", "Railways", 1, &["Railways"]).when_on("rails"),
            Setting::color(color, "waterColor", "Water", 3, &["Water"]).when_on("water"),
            Setting::color(color, "greenColor", "Green", 4, &["Green"]).when_on("green"),
        ],
        presets: vec![
            Preset::new("City", &[("hills", Value::On(true)), ("hillsBy", "1".into()), ("buildings", Value::On(true)), ("tallBy", "1".into()), ("roads", Value::On(true)), ("paths", Value::On(false)), ("rails", Value::On(true)), ("water", Value::On(true)), ("green", Value::On(true))]),
            Preset::new("Mountains", &[("hills", Value::On(true)), ("hillsBy", "1.5".into()), ("buildings", Value::On(false)), ("roads", Value::On(false)), ("paths", Value::On(false)), ("rails", Value::On(false)), ("water", Value::On(true)), ("green", Value::On(false))]),
            Preset::new("Only streets and water", &[("hills", Value::On(false)), ("buildings", Value::On(false)), ("roads", Value::On(true)), ("paths", Value::On(false)), ("rails", Value::On(true)), ("water", Value::On(true)), ("green", Value::On(false))]),
        ],
        pieces: |_| LAYERS.to_vec(),
        build: |_| Err("A map is made in its own mode.".into()),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Facts {
    pub rows: Vec<(String, String)>,
    /// Who has to be named wherever the model is shown or sold.
    pub credits: Vec<String>,
}

pub struct Built {
    pub parts: Vec<Option<Part>>,
    pub facts: Facts,
    pub notes: Vec<String>,
}

/// The ground of the model in millimetres: an even grid around the middle.
struct Ground {
    low: DVec2,
    step: DVec2,
    across: usize,
    up: usize,
    z: Vec<f64>,
}

impl Ground {
    fn spot(&self, i: usize, j: usize) -> DVec2 {
        self.low + self.step * DVec2::new(i as f64, j as f64)
    }
    /// Its height at a place, on the same triangles that are printed.
    fn at(&self, p: DVec2) -> f64 {
        let q = ((p - self.low) / self.step).clamp(DVec2::ZERO, DVec2::new((self.across - 1) as f64, (self.up - 1) as f64));
        let (i, j) = ((q.x as usize).min(self.across - 2), (q.y as usize).min(self.up - 2));
        let (fx, fy) = (q.x - i as f64, q.y - j as f64);
        let z = |i: usize, j: usize| self.z[j * self.across + i];
        let (a, c) = (z(i, j), z(i + 1, j + 1));
        if fx > fy { a + (z(i + 1, j) - a) * fx + (c - z(i + 1, j)) * fy } else { a + (z(i, j + 1) - a) * fy + (c - z(i, j + 1)) * fx }
    }
    /// All between two heights above the ground, or above a fixed height.
    fn between(&self, low: impl Fn(f64) -> f64, high: impl Fn(f64) -> f64) -> Result<Manifold, String> {
        let (nx, ny) = (self.across as u32, self.up as u32);
        let all = |f: &dyn Fn(f64) -> f64| -> Vec<glam::Vec3> { (0..self.up).flat_map(|j| (0..self.across).map(move |i| (i, j))).map(|(i, j)| self.spot(i, j).extend(f(self.z[j * self.across + i])).as_vec3()).collect() };
        let mut m = TriMesh { positions: [all(&low), all(&high)].concat(), ..Default::default() };
        let top = nx * ny;
        for j in 0..ny - 1 {
            for i in 0..nx - 1 {
                let [a, b, c, d] = [j * nx + i, j * nx + i + 1, (j + 1) * nx + i + 1, (j + 1) * nx + i];
                m.tris.extend([[a, c, b], [a, d, c], [a + top, b + top, c + top], [a + top, c + top, d + top]]);
            }
        }
        let edge: Vec<u32> = (0..nx - 1).chain((0..ny - 1).map(|j| j * nx + nx - 1)).chain((1..nx).rev().map(|i| (ny - 1) * nx + i)).chain((1..ny).rev().map(|j| j * nx)).collect();
        for (k, a) in edge.iter().enumerate() {
            let b = edge[(k + 1) % edge.len()];
            m.tris.extend([[*a, b, b + top], [*a, b + top, a + top]]);
        }
        m.colors = vec![crate::color::rgba(0); m.positions.len()];
        to_manifold(&m)
    }
}

/// A line with a width, as an area with round ends and bends.
fn ribbon(line: &[DVec2], wide: f64, out: &mut Loops) {
    let r = wide / 2.0;
    let sides = 10;
    let mut last: Option<DVec2> = None;
    for (i, p) in line.windows(2).enumerate() {
        let d = (p[1] - p[0]).normalize_or_zero();
        if d == DVec2::ZERO {
            continue;
        }
        let n = d.perp() * r;
        out.push(vec![p[0] - n, p[1] - n, p[1] + n, p[0] + n]);
        // A bend that shows gets a round corner, and so do both ends.
        if last.is_none_or(|l| l.dot(d) < 0.995) || i == 0 {
            out.push((0..sides).map(|k| p[0] + DVec2::from_angle(k as f64 * std::f64::consts::TAU / sides as f64 + 0.1) * r).collect());
        }
        last = Some(d);
    }
    if let Some(e) = line.last() {
        out.push((0..sides).map(|k| *e + DVec2::from_angle(k as f64 * std::f64::consts::TAU / sides as f64 + 0.1) * r).collect());
    }
}

/// The body of one building, from far below the ground up to its roof.
fn building(loops: &Loops, floor: f64, eaves: f64, top: f64, roof: Roof) -> Result<Manifold, String> {
    let body = |high: f64| slab(loops.clone(), floor, high, 0);
    let outer = &loops[0];
    let hollow = |l: &[DVec2]| (0..l.len()).any(|i| {
        let (a, b, c) = (l[i], l[(i + 1) % l.len()], l[(i + 2) % l.len()]);
        (b - a).perp_dot(c - b) < -1e-3 * (b - a).length() * (c - b).length()
    });
    // Over a bent outline or a yard, a simple roof would reach over what is not there.
    if roof == Roof::Flat || top - eaves < 0.05 || loops.len() != 1 || hollow(outer) {
        return body(top);
    }
    let middle = {
        let a = size_of(outer);
        let sum: DVec2 = (0..outer.len()).map(|i| { let (p, q) = (outer[i], outer[(i + 1) % outer.len()]); (p + q) * p.perp_dot(q) }).sum();
        if a.abs() < 1e-9 { return body(top) } else { sum / (6.0 * a) }
    };
    let mut points: Vec<[f64; 3]> = outer.iter().map(|p| p.extend(eaves).to_array()).collect();
    let add = |points: &mut Vec<[f64; 3]>, p: DVec2, z: f64| points.push(p.extend(z).to_array());
    match roof {
        Roof::Point | Roof::Flat => add(&mut points, middle, top),
        Roof::Dome => {
            for k in 1..6 {
                let (s, c) = (k as f64 / 6.0 * std::f64::consts::FRAC_PI_2).sin_cos();
                outer.iter().for_each(|p| add(&mut points, middle + (*p - middle) * c, eaves + (top - eaves) * s));
            }
            add(&mut points, middle, top);
        }
        Roof::Gable | Roof::Hip => {
            // The ridge runs along the longest wall.
            let along = (0..outer.len()).map(|i| outer[(i + 1) % outer.len()] - outer[i]).max_by(|a, b| a.length().total_cmp(&b.length())).unwrap().normalize_or(DVec2::X);
            let reach = |d: DVec2| outer.iter().map(|p| (*p - middle).dot(d)).fold(0.0, f64::max);
            let short = if roof == Roof::Hip { (reach(along.perp()) + reach(-along.perp())) / 2.0 } else { 0.0 };
            for d in [along, -along] {
                add(&mut points, middle + d * (reach(d) - short).max(0.0), top);
            }
        }
    }
    let cap = Manifold::hull_pts(&points).set_properties(3, |new, _, _| new.fill(0.0));
    if cap.is_empty() {
        return body(top);
    }
    Ok(body(eaves)?.union(&cap))
}

/// Puts everything within a flat lake on one level. Rivers go downhill and stay.
fn level(ground: &mut Ground, lake: &Loops, sea: Option<f64>) {
    let mut inside = vec![];
    let Some([low, high]) = bounds(lake.iter().flatten()) else { return };
    let row = |y: f64| ((y - ground.low.y) / ground.step.y).clamp(0.0, (ground.up - 1) as f64);
    for j in row(low.y).ceil() as usize..=row(high.y).floor() as usize {
        let y = ground.low.y + ground.step.y * j as f64;
        let mut cuts: Vec<f64> = lake.iter().flat_map(|l| (0..l.len()).map(move |i| (l[i], l[(i + 1) % l.len()]))).filter(|(a, b)| (a.y > y) != (b.y > y)).map(|(a, b)| a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y)).collect();
        cuts.sort_by(f64::total_cmp);
        for c in cuts.chunks_exact(2) {
            let column = |x: f64| (x - ground.low.x) / ground.step.x;
            let (from, to) = (column(c[0]).ceil().max(0.0) as usize, column(c[1]).floor().min((ground.across - 1) as f64));
            if to >= 0.0 {
                inside.extend((from..=to as usize).map(|i| j * ground.across + i));
            }
        }
    }
    if inside.is_empty() {
        return;
    }
    let mut heights: Vec<f64> = inside.iter().map(|k| ground.z[*k]).collect();
    heights.sort_by(f64::total_cmp);
    let share = |s: f64| heights[((heights.len() - 1) as f64 * s) as usize];
    let to = match sea {
        Some(z) => z,
        None if share(0.9) - share(0.1) < 1.0 => share(0.3),
        None => return,
    };
    inside.into_iter().for_each(|k| ground.z[k] = to);
}

pub fn build(map: &Map, values: &[f64], file: Option<&[u8]>) -> Result<Built, String> {
    let g = map.style.given(values, None)?;
    let land = Land::read(file.ok_or("Choose an area on the map, then press \"Get this area\".")?)?;
    make(&g, &land)
}

pub fn make(g: &Given, land: &Land) -> Result<Built, String> {
    let n = |key: &str| g.number(key);
    let metres = land.area.size();
    let shape = g.text("shape");
    let used = if shape == "whole" { metres } else { DVec2::splat(metres.min_element()) };
    let scale = n("size") / used.max_element();
    let half = used * scale / 2.0;
    let outline: Vec<DVec2> = match shape {
        "round" => (0..180).map(|i| DVec2::from_angle(i as f64 * std::f64::consts::TAU / 180.0) * half.x).collect(),
        "hexagon" => (0..6).map(|i| DVec2::from_angle(i as f64 * std::f64::consts::FRAC_PI_3) * half.x).collect(),
        _ => vec![-half, DVec2::new(half.x, -half.y), half, DVec2::new(-half.x, half.y)],
    };
    let shape = section(&vec![outline.clone()]);
    let mut notes = vec![];

    // The ground reaches a little further than the shape that is cut out of it.
    let hills = land.heights.as_ref().filter(|_| g.on("hills"));
    if g.on("hills") && land.heights.is_none() {
        notes.push("The heights of the ground are not known here, so it is flat.".to_string());
    }
    let up = scale * if g.on("hills") { n("hillsBy") } else { 1.0 };
    let smoothed: Option<Heights> = hills.map(|h| { let mut h = h.clone(); crate::terrain::blur(&mut h, n("smooth")); h });
    let grid = |v: f64| if hills.is_some() { ((v * 2.0 / 0.4).ceil() as usize).clamp(8, 280) } else { 2 };
    let over = DVec2::splat(1.0);
    let (across, rows) = (grid(half.x), grid(half.y));
    let mut ground = Ground { low: -half - over, step: (half + over) * 2.0 / DVec2::new((across - 1) as f64, (rows - 1) as f64), across, up: rows, z: vec![] };
    ground.z = (0..rows).flat_map(|j| (0..across).map(move |i| (i, j))).map(|(i, j)| {
        let p = ground.spot(i, j).clamp(-half, half) / scale / metres + 0.5;
        smoothed.as_ref().map_or(0.0, |h| h.at(p.x, p.y) * up)
    }).collect();
    let in_model = |t: &Thing| -> Loops { t.points().into_iter().map(|l| l.into_iter().map(|p| p * scale).collect()).collect() };
    let of = |kind: Kind| land.things.iter().filter(move |t| t.kind == kind);
    if hills.is_some() {
        // First the lakes. The sea lies at 0 wherever both are known.
        for sea in [false, true] {
            of(Kind::Water).filter(|t| t.wide == 0.0 && t.is_sea() == sea).for_each(|t| level(&mut ground, &in_model(t), sea.then_some(0.0)));
        }
    }
    // The lowest place within the shape is the zero of the model.
    let within = |p: DVec2| match g.text("shape") { "whole" => true, _ => crate::planar::inside(p, &vec![outline.clone()]) };
    let inside = (0..rows).flat_map(|j| (0..across).map(move |i| (i, j))).filter(|(i, j)| within(ground.spot(*i, *j))).map(|(i, j)| ground.z[j * across + i]);
    let rim = (0..outline.len()).flat_map(|i| (0..64).map(move |k| (i, k as f64 / 64.0))).map(|(i, t)| ground.at(outline[i].lerp(outline[(i + 1) % outline.len()], t)));
    let zero = inside.chain(rim).fold(f64::MAX, f64::min);
    // What lies lower outside of the shape must not pull its rim down.
    ground.z.iter_mut().for_each(|z| *z = (*z - zero).max(0.0));
    let highest = ground.z.iter().copied().fold(0.0, f64::max);

    // What covers the ground, seen from above. Each keeps off those before it.
    let deep = n("deep");
    let down = if g.on("water") { n("down") } else { 0.0 };
    let clean = |s: CrossSection| -> CrossSection {
        // Slivers that no nozzle can draw would only be in the way.
        let s = s.intersection(&shape);
        grow(&grow(&s, -0.08, true), 0.08, true).intersection(&s).simplify(0.01)
    };
    let flat = |kind: Kind| -> CrossSection {
        let mut areas = CrossSection::empty();
        let mut loops: Loops = vec![];
        let whole: Vec<CrossSection> = of(kind).filter(|t| t.wide == 0.0).map(|t| section(&in_model(t))).collect();
        if !whole.is_empty() {
            areas = CrossSection::batch_union(&whole);
        }
        for t in of(kind).filter(|t| t.wide > 0.0) {
            let wide = t.wide as f64 * scale * if kind == Kind::Water { 1.0 } else { n("wideBy") };
            in_model(t).iter().for_each(|l| ribbon(l, wide.max(n("narrow")), &mut loops));
        }
        if loops.is_empty() { areas } else { areas.union(&section(&loops)) }
    };

    // Buildings, each on the ground where it stands.
    let ceiling = highest + 20.0;
    let mut stand: Vec<(CrossSection, Manifold)> = vec![];
    let (mut small, mut guessed, mut failed) = (0, 0, 0);
    let mut tallest = 0.0f64;
    if g.on("buildings") {
        let list: Vec<&Thing> = of(Kind::Building).collect();
        let (tall_by, low, thin, roofs) = (n("tallBy"), n("low"), n("thin"), g.on("roofs"));
        let made: Vec<Option<Result<(CrossSection, Manifold, bool, f64), String>>> = list.par_iter().map(|t| {
            let own = section(&in_model(t)).intersection(&shape).simplify(0.01);
            if own.is_empty() {
                return None;
            }
            if thin > 0.0 && grow(&own, -thin / 2.0, true).is_empty() || own.area() < 0.05 {
                return Some(Err(String::new()));
            }
            // Pieces that lie apart are buildings of their own.
            let mut all = vec![];
            for loops in own.decompose().iter().map(loops_of) {
                let Some(outer) = loops.iter().find(|l| size_of(l) > 0.0) else { continue };
                let mut loops: Loops = loops.clone();
                loops.sort_by(|a, b| size_of(b).total_cmp(&size_of(a)));
                let floor = outer.iter().map(|p| ground.at(*p)).sum::<f64>() / outer.len() as f64;
                let most = outer.iter().map(|p| ground.at(*p)).fold(0.0, f64::max);
                let tall = (t.tall as f64 * scale * tall_by).max(low);
                // Never lower than the hill it stands on.
                let top = (floor + tall).max(most + low.min(0.4));
                let roof = if roofs { t.roof } else { Roof::Flat };
                let eaves = top - (t.roof_tall as f64 * scale * tall_by).min(tall * 0.9);
                match building(&loops, -20.0, eaves, top, roof) {
                    Ok(m) => all.push((m, top)),
                    Err(e) => return Some(Err(e)),
                }
            }
            let top = all.iter().map(|a| a.1).fold(0.0, f64::max);
            let bodies: Vec<Manifold> = all.into_iter().map(|a| a.0).collect();
            Some(Ok((own, Manifold::batch_union(&bodies), t.guessed, top)))
        }).collect();
        for m in made.into_iter().flatten() {
            match m {
                Ok((own, body, guess, top)) => {
                    guessed += guess as usize;
                    tallest = tallest.max(top);
                    stand.push((own, body));
                }
                Err(e) if e.is_empty() => small += 1,
                Err(_) => failed += 1,
            }
        }
    }
    let count = stand.len();

    // From the most to the least important.
    let mut taken = if stand.is_empty() { CrossSection::empty() } else { CrossSection::batch_union(&stand.iter().map(|s| s.0.clone()).collect::<Vec<_>>()) };
    let on_buildings = taken.clone();
    let mut layers: Vec<(usize, CrossSection, f64)> = vec![];
    for (slot, kind, key, by) in [(ROADS, Kind::Road, "roads", n("up")), (RAILS, Kind::Rail, "rails", n("up")), (PATHS, Kind::Path, "paths", n("up")), (WATER, Kind::Water, "water", -down), (GREEN, Kind::Green, "green", n("greenUp"))] {
        if !g.on(key) {
            continue;
        }
        let all = flat(kind).intersection(&shape);
        let own = clean(all.difference(&taken));
        if !own.is_empty() {
            taken = taken.union(&own);
            layers.push((slot, own, by));
        }
    }

    // The least that is left of the ground under everything.
    let base = n("base").max(deep + down + 0.6);
    let far = tallest.max(ceiling) + 10.0;
    let prism = |s: &CrossSection| slab(loops_of(s), -base - 30.0, far + 10.0, 0);
    let sum = |list: Vec<Manifold>| if list.len() == 1 { list.into_iter().next().unwrap() } else { Manifold::batch_union(&list) };
    let mut parts: Vec<Option<Part>> = (0..SLOTS).map(|_| None).collect();
    let part = |m: &Manifold, key: &str| -> Result<Option<Part>, String> {
        m.status().map_err(|e| format!("The parts of this map could not be combined: {e}"))?;
        // It stands on the plane.
        let m = m.simplify(0.004).translate(0.0, 0.0, base);
        if m.is_empty() { Ok(None) } else { Part::mesh(from_manifold(&m)?, Some(g.color(key))).map(Some) }
    };
    let mut body = ground.between(|_| -base, |z| z)?.intersection(&prism(&shape)?);
    let mut pockets: Vec<Manifold> = vec![];
    let level_with: Vec<(usize, CrossSection)> = layers.iter().filter(|l| l.0 != WATER).map(|l| (l.0, l.1.clone())).collect();
    let mut same = level_with.iter().map(|l| l.1.clone()).collect::<Vec<_>>();
    if !on_buildings.is_empty() {
        same.push(on_buildings.clone());
    }
    let above = if same.is_empty() { None } else { Some(ground.between(|z| z - deep, |_| far)?) };
    if let Some(above) = &above {
        pockets.push(prism(&CrossSection::batch_union(&same))?.intersection(above));
    }
    let colors = [(GREEN, "greenColor"), (WATER, "waterColor"), (PATHS, "pathsColor"), (RAILS, "railsColor"), (ROADS, "roadsColor")];
    for (slot, own, by) in &layers {
        let column = prism(own)?;
        let made = column.intersection(&ground.between(|z| z - deep + by.min(0.0), |z| z + by)?);
        if *slot == WATER {
            pockets.push(column.intersection(&ground.between(|z| z - deep + by.min(0.0), |_| far)?));
        }
        parts[*slot] = part(&made, colors.iter().find(|c| c.0 == *slot).unwrap().1)?;
    }
    if let (Some(above), false) = (&above, stand.is_empty()) {
        let all = sum(stand.into_iter().map(|s| s.1).collect());
        parts[BUILDINGS] = part(&all.intersection(above), "buildingsColor")?;
    }
    if !pockets.is_empty() {
        body = body.difference(&sum(pockets));
    }
    if g.on("credit") {
        match credit(half, g.text("shape") != "whole") {
            Some(text) if base > 0.9 => body = body.difference(&slab(text, -base - 1.0, -base + 0.4, 0)?),
            _ => notes.push("The model is too small for the credit on its underside.".into()),
        }
    }
    parts[GROUND] = part(&body, "groundColor")?;
    if parts[GROUND].is_none() {
        return Err("Nothing is left of the ground.".into());
    }
    if small > 0 {
        notes.push(format!("{small} buildings are too narrow to print at this size and were left out."));
    }
    if failed > 0 {
        notes.push(format!("{failed} buildings could not be made from what the map says about them."));
    }
    if !land.area.is_detailed() {
        notes.push("In an area this large there are no buildings and only the larger roads.".into());
    }
    if land.missing > 0 {
        notes.push(format!("{} water or green areas reach past this file, and what is not in it was left out. Get the area from the map server to have them.", land.missing));
    }
    let extent = bounds(outline.iter()).map_or(half * 2.0, |[a, b]| b - a);
    let real = |v: f64| if v < 1000.0 { format!("{v:.0} m") } else { format!("{:.2} km", v / 1000.0) };
    let mut rows = vec![
        ("Scale".to_string(), format!("1 : {:.0}", (1000.0 / scale / 10.0).round() * 10.0)),
        ("Area".into(), format!("{} × {}", real(used.x * extent.x / (half.x * 2.0)), real(used.y * extent.y / (half.y * 2.0)))),
        ("Size".into(), format!("{:.0} × {:.0} mm", extent.x, extent.y)),
        ("Highest point".into(), format!("{:.0} mm", highest.max(tallest) + base)),
    ];
    if let Some(h) = hills {
        let (a, b) = h.metres.iter().fold((f32::MAX, f32::MIN), |(a, b), m| (a.min(*m), b.max(*m)));
        rows.push(("Ground above the sea".into(), format!("{a:.0} to {b:.0} m")));
    }
    if count > 0 {
        rows.push(("Buildings".into(), if guessed > 0 { format!("{count}, {guessed} with a guessed height") } else { count.to_string() }));
    }
    rows.push(("Map from".into(), land.taken.clone()));
    let mut credits = vec![format!("{CREDIT}, available under the Open Database License, {LICENSE}")];
    if hills.is_some() && !land.heights_by.is_empty() {
        credits.push(land.heights_by.clone());
    }
    Ok(Built { parts, facts: Facts { rows, credits }, notes })
}

/// The letters on the underside, as one reads them from below.
fn credit(half: DVec2, tight: bool) -> Option<Loops> {
    let font = crate::shape::FONTS.iter().find(|f| crate::font::load(f).is_ok())?;
    let lines = |size: f64| crate::shape::outlines(&format!("{CREDIT}\n{LICENSE}"), font, size).ok();
    let plain: Loops = lines(1.0)?.into_iter().flatten().map(|l| l.into_iter().map(DVec2::from_array).collect()).collect();
    let [a, b] = bounds(plain.iter().flatten())?;
    let room = half * if tight { 1.5 } else { 1.8 };
    // Smaller letters would not come out.
    let size = (room.x / (b.x - a.x)).min(room.y / (b.y - a.y)).min(6.0);
    if size < 2.2 {
        return None;
    }
    let turned = plain.into_iter().map(|l| l.into_iter().map(|p| DVec2::new(-p.x, p.y) * size).collect()).collect();
    Some(tidy(&turned, true))
}

