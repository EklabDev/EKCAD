//! What is known about a piece of land: its heights, and the buildings, roads,
//! water and green on it. It is read from OpenStreetMap once, brought into
//! metres around the middle of the area, and kept with the design. So a model
//! can always be made again, without asking any server.

use crate::planar::{Loops, area as size_of, bounds, loops_of, section};
use glam::DVec2;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A rectangle on the map, in degrees.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Area {
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
}

/// The longest and the shortest side that an area may have, in metres.
pub const SIDES: [f64; 2] = [100.0, 12_000.0];
/// Up to this side there are houses and paths. Larger areas only get what one
/// could still see and print.
pub const DETAILED: f64 = 6_000.0;

const EQUATOR: f64 = 6_378_137.0;
/// How far from round the earth is.
const FLAT: f64 = 0.006_694_38;

impl Area {
    pub fn middle(&self) -> [f64; 2] {
        [(self.south + self.north) / 2.0, (self.west + self.east) / 2.0]
    }
    /// How many metres one degree up and across are here.
    fn degree(&self) -> DVec2 {
        let s = self.middle()[0].to_radians().sin();
        let w = 1.0 - FLAT * s * s;
        let across = EQUATOR / w.sqrt() * self.middle()[0].to_radians().cos();
        let up = EQUATOR * (1.0 - FLAT) / (w * w.sqrt());
        DVec2::new(across, up) * 1f64.to_radians()
    }
    /// Width and depth in metres.
    pub fn size(&self) -> DVec2 {
        DVec2::new(self.east - self.west, self.north - self.south) * self.degree()
    }
    /// From latitude and longitude to metres from the middle.
    pub fn metres(&self, lat: f64, lon: f64) -> DVec2 {
        let m = self.middle();
        DVec2::new(lon - m[1], lat - m[0]) * self.degree()
    }
    /// The other way round: latitude and longitude.
    pub fn degrees(&self, p: DVec2) -> [f64; 2] {
        let (m, d) = (self.middle(), p / self.degree());
        [m[0] + d.y, m[1] + d.x]
    }
    pub fn around(lat: f64, lon: f64, size: DVec2) -> Self {
        let half = size / 2.0 / Area { south: lat, north: lat, west: lon, east: lon }.degree();
        Self { south: lat - half.y, north: lat + half.y, west: lon - half.x, east: lon + half.x }
    }
    /// To about a centimetre. Longer numbers would not come back from a file as they were.
    pub fn rounded(&self) -> Self {
        let r = |v: f64| (v * 1e7).round() / 1e7;
        Self { south: r(self.south), west: r(self.west), north: r(self.north), east: r(self.east) }
    }
    pub fn check(&self) -> Result<(), String> {
        let all = [self.south, self.west, self.north, self.east];
        // Maps of the web end here, and near the poles nothing would fit together.
        if !all.iter().all(|v| v.is_finite()) || self.south < -84.0 || self.north > 84.0 || self.west < -180.0 || self.east > 180.0 || self.south >= self.north || self.west >= self.east {
            return Err("This is not an area on the map.".into());
        }
        let size = self.size();
        if size.min_element() < SIDES[0] {
            return Err(format!("Each side of the area has to be at least {:.0} m long.", SIDES[0]));
        }
        if size.max_element() > SIDES[1] {
            return Err(format!("No side of the area can be longer than {:.0} km.", SIDES[1] / 1000.0));
        }
        Ok(())
    }
    pub fn is_detailed(&self) -> bool {
        self.size().max_element() <= DETAILED
    }
    fn block(&self) -> [DVec2; 2] {
        [-self.size() / 2.0, self.size() / 2.0]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Building,
    Road,
    Path,
    Rail,
    Water,
    Green,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Roof {
    #[default]
    Flat,
    /// All sides rise to one point.
    Point,
    /// Two sides rise to a line.
    Gable,
    /// All sides rise, the long ones to a line.
    Hip,
    Dome,
}

/// Points are kept in tenths of a metre.
type Spot = [i32; 2];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thing {
    pub kind: Kind,
    /// Closed outlines with their holes, or lines that are `wide` metres wide.
    pub lines: Vec<Vec<Spot>>,
    /// 0 for an area.
    #[serde(default, skip_serializing_if = "none")]
    pub wide: f32,
    /// How high a building is above the ground, with its roof.
    #[serde(default, skip_serializing_if = "none")]
    pub tall: f32,
    #[serde(default, skip_serializing_if = "flat")]
    pub roof: Roof,
    /// How much of that is the roof.
    #[serde(default, skip_serializing_if = "none")]
    pub roof_tall: f32,
    /// Nobody noted how high it is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub guessed: bool,
}
fn none(v: &f32) -> bool {
    *v == 0.0
}
fn flat(r: &Roof) -> bool {
    *r == Roof::Flat
}

impl Thing {
    pub fn points(&self) -> Loops {
        self.lines.iter().map(|l| l.iter().map(|p| DVec2::new(p[0] as f64, p[1] as f64) / 10.0).collect()).collect()
    }
}
fn spots(loops: &Loops) -> Vec<Vec<Spot>> {
    let line = |l: &Vec<DVec2>| {
        let mut out: Vec<Spot> = l.iter().map(|p| [(p.x * 10.0).round() as i32, (p.y * 10.0).round() as i32]).collect();
        out.dedup();
        out
    };
    loops.iter().map(line).filter(|l| l.len() > 1).collect()
}

/// The ground as an even grid from the south west, row by row, in metres above the sea.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Heights {
    pub across: usize,
    pub up: usize,
    pub metres: Vec<f32>,
}

impl Heights {
    pub fn is_whole(&self) -> bool {
        self.across > 1 && self.up > 1 && self.across <= 4000 && self.up <= 4000 && self.metres.len() == self.across * self.up && self.metres.iter().all(|m| m.is_finite() && m.abs() < 12_000.0)
    }
    /// At a place given in shares of the width and depth.
    pub fn at(&self, u: f64, v: f64) -> f64 {
        let (x, y) = (u.clamp(0.0, 1.0) * (self.across - 1) as f64, v.clamp(0.0, 1.0) * (self.up - 1) as f64);
        let (i, j) = ((x as usize).min(self.across - 2), (y as usize).min(self.up - 2));
        let (fx, fy) = (x - i as f64, y - j as f64);
        let m = |i: usize, j: usize| self.metres[j * self.across + i] as f64;
        (m(i, j) * (1.0 - fx) + m(i + 1, j) * fx) * (1.0 - fy) + (m(i, j + 1) * (1.0 - fx) + m(i + 1, j + 1) * fx) * fy
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Land {
    pub area: Area,
    /// When it was read from the map.
    pub taken: String,
    pub heights: Option<Heights>,
    /// Who measured the heights.
    #[serde(default)]
    pub heights_by: String,
    /// Water and green areas that are only in part in the file it came from.
    #[serde(default)]
    pub missing: usize,
    pub things: Vec<Thing>,
}

impl Land {
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        let bad = || "The map of this step is damaged.".to_string();
        let land: Land = serde_json::from_slice(bytes).map_err(|_| bad())?;
        land.area.check()?;
        // A file from elsewhere could hold anything.
        if land.heights.as_ref().is_some_and(|h| !h.is_whole()) || land.things.iter().flat_map(|t| t.lines.iter().flatten().flatten()).any(|v| v.abs() > 4_000_000) {
            return Err(bad());
        }
        Ok(land)
    }
    pub fn bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("a map is plain data")
    }
}

// ---- What a server or a file gives ----

pub type Tags = HashMap<String, String>;

/// Latitude and longitude.
type Line = Vec<[f64; 2]>;

pub struct Way {
    pub id: i64,
    pub tags: Tags,
    pub line: Line,
}
pub struct Relation {
    pub id: i64,
    pub tags: Tags,
    /// The ways in it: their number, what they are in it, and where they run.
    pub ways: Vec<(i64, String, Line)>,
}

#[derive(Default)]
pub struct Raw {
    pub ways: Vec<Way>,
    pub relations: Vec<Relation>,
    /// Water and green areas with pieces that are not there.
    pub missing: usize,
}

/// Reads the answer of an Overpass server.
pub fn overpass(bytes: &[u8]) -> Result<Raw, String> {
    #[derive(Deserialize)]
    struct Answer {
        #[serde(default)]
        elements: Vec<Element>,
        remark: Option<String>,
    }
    #[derive(Deserialize)]
    struct Element {
        #[serde(rename = "type")]
        kind: String,
        id: i64,
        #[serde(default)]
        tags: Tags,
        #[serde(default)]
        geometry: Vec<Option<At>>,
        #[serde(default)]
        members: Vec<Member>,
    }
    #[derive(Deserialize)]
    struct Member {
        #[serde(rename = "type")]
        kind: String,
        #[serde(rename = "ref")]
        id: i64,
        #[serde(default)]
        role: String,
        #[serde(default)]
        geometry: Vec<Option<At>>,
    }
    #[derive(Deserialize)]
    struct At {
        lat: f64,
        lon: f64,
    }
    let line = |g: Vec<Option<At>>| -> Line { g.into_iter().flatten().map(|a| [a.lat, a.lon]).collect() };
    let answer: Answer = serde_json::from_slice(bytes).map_err(|_| "The map server sent something that is not a map.")?;
    // It says so here when it gave up halfway, although all else looks fine.
    if answer.remark.is_some_and(|r| r.contains("error")) {
        return Err("The map server gave up because this area holds too much. Choose a smaller one, or try again later.".into());
    }
    let mut raw = Raw::default();
    for e in answer.elements {
        match e.kind.as_str() {
            "way" => raw.ways.push(Way { id: e.id, tags: e.tags, line: line(e.geometry) }),
            "relation" => {
                let ways = e.members.into_iter().filter(|m| m.kind == "way").map(|m| (m.id, m.role, line(m.geometry))).collect();
                raw.relations.push(Relation { id: e.id, tags: e.tags, ways });
            }
            _ => {}
        }
    }
    Ok(raw)
}

/// Reads a file that was exported from openstreetmap.org, with the area it is about.
pub fn osm_file(text: &str) -> Result<(Raw, Area), String> {
    let doc = roxmltree::Document::parse(text).map_err(|_| "This is not a map from OpenStreetMap.")?;
    let root = doc.root_element();
    if root.tag_name().name() != "osm" {
        return Err("This is not a map from OpenStreetMap.".into());
    }
    let number = |n: &roxmltree::Node, key: &str| n.attribute(key).and_then(|v| v.parse::<f64>().ok());
    let id = |n: &roxmltree::Node, key: &str| n.attribute(key).and_then(|v| v.parse::<i64>().ok());
    let is = |name: &'static str| move |n: &roxmltree::Node| n.tag_name().name() == name;
    let tags = |n: &roxmltree::Node| -> Tags { n.children().filter(is("tag")).filter_map(|t| Some((t.attribute("k")?.into(), t.attribute("v")?.into()))).collect() };

    let nodes: HashMap<i64, [f64; 2]> = root.children().filter(is("node")).filter_map(|n| Some((id(&n, "id")?, [number(&n, "lat")?, number(&n, "lon")?]))).collect();
    let mut raw = Raw::default();
    for n in root.children().filter(is("way")) {
        let line = n.children().filter(is("nd")).filter_map(|r| nodes.get(&id(&r, "ref")?).copied()).collect();
        raw.ways.push(Way { id: id(&n, "id").unwrap_or(0), tags: tags(&n), line });
    }
    let lines: HashMap<i64, &Line> = raw.ways.iter().map(|w| (w.id, &w.line)).collect();
    let mut points = 0;
    for n in root.children().filter(is("relation")) {
        let t = tags(&n);
        if t.get("type").is_none_or(|t| t != "multipolygon") || !(is_green(&t) || is_water(&t) || t.contains_key("building") || t.contains_key("building:part")) {
            continue;
        }
        let mut seen = std::collections::HashSet::new();
        let mut whole = true;
        let member = |m: roxmltree::Node| {
            let way = id(&m, "ref").filter(|way| m.attribute("type") == Some("way") && seen.insert(*way))?;
            let line = lines.get(&way).map_or(vec![], |l| (*l).clone());
            whole &= !line.is_empty() || m.attribute("role") == Some("inner");
            points += line.len();
            // Only a file that was made to do harm names the same ways this often.
            (points < 20_000_000).then(|| (way, m.attribute("role").unwrap_or("").to_string(), line))
        };
        let ways = n.children().filter(is("member")).filter_map(member).collect();
        raw.missing += (!whole && (is_green(&t) || is_water(&t))) as usize;
        raw.relations.push(Relation { id: id(&n, "id").unwrap_or(0), tags: t, ways });
    }
    if points >= 20_000_000 {
        return Err("This file holds too much. Export a smaller area.".into());
    }
    let stated = root.children().find(is("bounds")).and_then(|b| Some(Area { south: number(&b, "minlat")?, west: number(&b, "minlon")?, north: number(&b, "maxlat")?, east: number(&b, "maxlon")? }));
    let around = || {
        let first = |a: Area, [lat, lon]: &[f64; 2]| Area { south: a.south.min(*lat), west: a.west.min(*lon), north: a.north.max(*lat), east: a.east.max(*lon) };
        nodes.values().fold(Area { south: 90.0, west: 180.0, north: -90.0, east: -180.0 }, first)
    };
    let area = stated.unwrap_or_else(around).rounded();
    area.check().map_err(|e| format!("This file cannot be used. {e}"))?;
    Ok((raw, area))
}

/// What to ask an Overpass server for.
pub fn question(a: &Area) -> String {
    let b = format!("({:.6},{:.6},{:.6},{:.6})", a.south, a.west, a.north, a.east);
    let green = r#"["landuse"~"^(grass|forest|meadow|orchard|vineyard|cemetery|allotments|recreation_ground|village_green)$"]"#;
    let wood = r#"["natural"~"^(wood|scrub|grassland|heath)$"]"#;
    let park = r#"["leisure"~"^(park|garden|pitch|golf_course|nature_reserve|playground)$"]"#;
    let water = r#"["natural"="water"]"#;
    let basin = r#"["landuse"~"^(reservoir|basin)$"]"#;
    let bank = r#"["waterway"="riverbank"]"#;
    let mut out = String::from("[out:json][timeout:60][maxsize:268435456];\n(\n");
    for t in [green, wood, park, water, basin, bank] {
        out += &format!("way{t}{b};\nrelation[\"type\"=\"multipolygon\"]{t}{b};\n");
    }
    out += &format!("way[\"natural\"=\"coastline\"]{b};\n");
    if a.is_detailed() {
        for t in [r#"["building"]"#, r#"["building:part"]"#] {
            out += &format!("way{t}{b};\nrelation[\"type\"=\"multipolygon\"]{t}{b};\n");
        }
        out += &format!("way[\"highway\"]{b};\nway[\"waterway\"~\"^(river|stream|canal)$\"]{b};\n");
    } else {
        out += &format!("way[\"highway\"~\"^(motorway|trunk|primary|secondary|tertiary)(_link)?$\"]{b};\nway[\"waterway\"~\"^(river|canal)$\"]{b};\n");
    }
    // A box within a large lake or wood does not meet its shore.
    let m = a.middle();
    out += &format!("way[\"railway\"~\"^(rail|light_rail|tram|narrow_gauge)$\"]{b};\n);\nout body geom qt;\n");
    out += &format!("is_in({:.6},{:.6})->.here;\n(\n", m[0], m[1]);
    for t in [wood, water, r#"["landuse"="forest"]"#] {
        out += &format!("way(pivot.here){t};\nrelation(pivot.here){t};\n");
    }
    out + ");\nout body geom qt;\n"
}

// ---- From tags to things ----

/// A length with its unit, in metres.
fn length(text: &str) -> Option<f64> {
    let t = text.trim().to_lowercase().replace(',', ".");
    let end = t.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-')).unwrap_or(t.len());
    let (v, unit) = (t[..end].parse::<f64>().ok()?, t[end..].trim());
    let metres = match unit {
        "" | "m" | "metres" | "meters" | "metre" | "meter" => v,
        "km" => v * 1000.0,
        "cm" => v / 100.0,
        "ft" | "feet" => v * 0.3048,
        u if u.starts_with('\'') => {
            let inches = u[1..].trim_end_matches('"').trim().parse::<f64>().unwrap_or(0.0);
            v * 0.3048 + inches * 0.0254
        }
        _ => return None,
    };
    (metres.is_finite() && metres > 0.0).then_some(metres)
}

const FLOOR: f64 = 3.0;

/// How high a building is, how much of it is the roof, and whether that is a guess.
fn height(tags: &Tags) -> (f64, Roof, f64, bool) {
    let get = |k: &str| tags.get(k).map(String::as_str);
    let count = |k: &str| get(k).and_then(|v| v.trim().replace(',', ".").parse::<f64>().ok()).filter(|v| (0.0..200.0).contains(v));
    let roof = match get("roof:shape") {
        Some("pyramidal" | "cone" | "conical") => Roof::Point,
        Some("gabled" | "gambrel" | "saltbox" | "round") => Roof::Gable,
        Some("hipped" | "half-hipped" | "mansard") => Roof::Hip,
        Some("dome" | "onion") => Roof::Dome,
        _ => Roof::Flat,
    };
    let of_roof = get("roof:height").and_then(length).or(count("roof:levels").filter(|v| *v > 0.0).map(|v| v * FLOOR));
    let stated = get("height").or(get("building:height")).and_then(length);
    let floors = count("building:levels").filter(|v| *v > 0.0).map(|v| v * FLOOR);
    let usual = match get("building").or(get("building:part")).unwrap_or("") {
        "garage" | "garages" | "shed" | "hut" | "carport" | "roof" | "kiosk" | "cabin" | "greenhouse" | "service" | "toilets" => 3.0,
        "house" | "detached" | "semidetached_house" | "terrace" | "bungalow" | "farm" | "barn" | "retail" | "supermarket" => 7.0,
        "apartments" | "hotel" | "dormitory" | "hospital" | "office" | "cathedral" | "church" => 15.0,
        "industrial" | "warehouse" | "hangar" | "stadium" => 10.0,
        _ => 8.0,
    };
    let body = floors.unwrap_or(usual);
    let roof_tall = if roof == Roof::Flat { 0.0 } else { of_roof.unwrap_or((stated.unwrap_or(body) * 0.3).min(4.0)) };
    // Floors do not count the roof, the whole height does.
    let tall = stated.unwrap_or(body + roof_tall).clamp(1.0, 900.0);
    (tall, roof, roof_tall.min(tall * 0.9), stated.is_none() && floors.is_none())
}

/// How wide a road is, and whether it is only a path.
fn road(tags: &Tags) -> Option<(Kind, f64)> {
    let usual = match tags.get("highway")?.as_str() {
        // Large roads are drawn once for each direction.
        "motorway" => 11.0,
        "trunk" => 9.5,
        "primary" => 9.0,
        "secondary" => 8.0,
        "tertiary" => 7.0,
        "motorway_link" | "trunk_link" | "primary_link" | "secondary_link" | "tertiary_link" => 6.0,
        "residential" | "unclassified" | "road" => 6.0,
        "living_street" | "pedestrian" => 5.0,
        "service" | "busway" => 4.0,
        "track" => 2.5,
        "footway" | "cycleway" | "path" | "steps" | "bridleway" => 2.0,
        _ => return None,
    };
    let kind = if usual <= 3.0 { Kind::Path } else { Kind::Road };
    let lanes = tags.get("lanes").and_then(|l| l.parse::<f64>().ok()).filter(|l| (1.0..=12.0).contains(l)).map(|l| l * 3.3);
    let wide = tags.get("width").and_then(|w| length(w)).or(lanes.filter(|_| kind == Kind::Road)).unwrap_or(usual);
    Some((kind, wide.clamp(1.0, 60.0)))
}

fn is_green(t: &Tags) -> bool {
    let has = |k: &str, l: &[&str]| t.get(k).is_some_and(|v| l.contains(&v.as_str()));
    has("landuse", &["grass", "forest", "meadow", "orchard", "vineyard", "cemetery", "allotments", "recreation_ground", "village_green"])
        || has("natural", &["wood", "scrub", "grassland", "heath"])
        || has("leisure", &["park", "garden", "pitch", "golf_course", "nature_reserve", "playground"])
}
fn is_water(t: &Tags) -> bool {
    let has = |k: &str, l: &[&str]| t.get(k).is_some_and(|v| l.contains(&v.as_str()));
    has("natural", &["water"]) || has("landuse", &["reservoir", "basin"]) || has("waterway", &["riverbank"])
}
/// Below the ground one sees nothing of it.
fn is_hidden(t: &Tags) -> bool {
    let is = |k: &str, l: &[&str]| t.get(k).is_some_and(|v| l.contains(&v.as_str()));
    is("tunnel", &["yes", "culvert", "building_passage", "covered"]) || is("location", &["underground"]) || is("covered", &["yes"])
        || t.get("layer").and_then(|l| l.parse::<f64>().ok()).is_some_and(|l| l < 0.0) && !t.contains_key("natural")
}

/// Joins ways that meet at their ends. Gives the closed ones, then those left open.
fn joined(mut lines: Vec<Vec<DVec2>>) -> (Loops, Loops) {
    const SAME: f64 = 0.02;
    lines.retain(|l| l.len() > 1);
    let (mut closed, mut open) = (vec![], vec![]);
    // Where lines start and end, on a grid, so that long shores stay quick.
    let key = |p: DVec2| ((p.x / 0.1).round() as i64, (p.y / 0.1).round() as i64);
    let mut ends: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, l) in lines.iter().enumerate() {
        [l[0], l[l.len() - 1]].into_iter().for_each(|p| ends.entry(key(p)).or_default().push(i));
    }
    let mut used = vec![false; lines.len()];
    let near = |p: DVec2| {
        let (x, y) = key(p);
        (-1..=1).flat_map(move |i| (-1..=1).map(move |j| (x + i, y + j)))
    };
    for i in 0..lines.len() {
        if std::mem::replace(&mut used[i], true) {
            continue;
        }
        let mut chain = lines[i].clone();
        let is_closed = |c: &[DVec2]| c.len() > 3 && c[0].distance(c[c.len() - 1]) < SAME;
        // Forward from its end, then the same from its start.
        for _ in 0..2 {
            while !is_closed(&chain) {
                let end = chain[chain.len() - 1];
                let next = near(end).filter_map(|k| ends.get(&k)).flatten().copied().find(|j| {
                    let l = &lines[*j];
                    !used[*j] && (l[0].distance(end) < SAME || l[l.len() - 1].distance(end) < SAME)
                });
                let Some(j) = next else { break };
                used[j] = true;
                if lines[j][0].distance(end) < SAME {
                    chain.extend(lines[j].iter().skip(1));
                } else {
                    chain.extend(lines[j].iter().rev().skip(1));
                }
            }
            if is_closed(&chain) {
                break;
            }
            chain.reverse();
        }
        if is_closed(&chain) {
            chain.pop();
            closed.push(chain);
        } else {
            open.push(chain);
        }
    }
    (closed, open)
}

/// The parts of a line inside of a box.
fn within(line: &[DVec2], [low, high]: [DVec2; 2]) -> Loops {
    let mut out: Loops = vec![];
    let mut now: Vec<DVec2> = vec![];
    for p in line.windows(2) {
        let (a, d) = (p[0], p[1] - p[0]);
        let (mut t0, mut t1) = (0.0f64, 1.0f64);
        let mut hit = true;
        for (d, from, to) in [(d.x, low.x - a.x, high.x - a.x), (d.y, low.y - a.y, high.y - a.y)] {
            if d.abs() < 1e-12 {
                hit &= from <= 0.0 && to >= 0.0;
                continue;
            }
            let (x, y) = if d > 0.0 { (from / d, to / d) } else { (to / d, from / d) };
            (t0, t1) = (t0.max(x), t1.min(y));
        }
        if !hit || t0 >= t1 {
            if now.len() > 1 {
                out.push(std::mem::take(&mut now));
            }
            now.clear();
            continue;
        }
        if t0 > 0.0 || now.is_empty() {
            if now.len() > 1 {
                out.push(std::mem::take(&mut now));
            }
            now = vec![a + d * t0];
        }
        now.push(a + d * t1);
        if t1 < 1.0 {
            out.push(std::mem::take(&mut now));
        }
    }
    if now.len() > 1 {
        out.push(now);
    }
    out
}

/// The sea, from its shores. A shore has the land on its left.
fn sea(shores: Vec<Vec<DVec2>>, [low, high]: [DVec2; 2]) -> Loops {
    // Shores keep their direction, so they only join end to start.
    let mut chains: Vec<Vec<DVec2>> = vec![];
    let mut left = shores;
    left.retain(|l| l.len() > 1);
    while let Some(mut c) = left.pop() {
        loop {
            if let Some(i) = left.iter().position(|l| l[0].distance(c[c.len() - 1]) < 0.02) {
                c.extend(left.swap_remove(i).into_iter().skip(1));
            } else if let Some(i) = left.iter().position(|l| l[l.len() - 1].distance(c[0]) < 0.02) {
                let mut l = left.swap_remove(i);
                l.extend(c.into_iter().skip(1));
                c = l;
            } else {
                break;
            }
        }
        chains.push(c);
    }
    let size = high - low;
    let round = 2.0 * (size.x + size.y);
    // How far around the edge a point is, counterclockwise from the lowest corner.
    let along = |p: DVec2| -> Option<f64> {
        let e = 1e-6 * size.max_element();
        if (p.y - low.y).abs() < e {
            Some(p.x - low.x)
        } else if (p.x - high.x).abs() < e {
            Some(size.x + p.y - low.y)
        } else if (p.y - high.y).abs() < e {
            Some(size.x + size.y + high.x - p.x)
        } else if (p.x - low.x).abs() < e {
            Some(2.0 * size.x + size.y + high.y - p.y)
        } else {
            None
        }
    };
    let (mut whole, mut pieces): (Loops, Vec<(f64, f64, Vec<DVec2>)>) = (vec![], vec![]);
    for c in &chains {
        let is_ring = c.len() > 3 && c[0].distance(c[c.len() - 1]) < 0.02;
        // Turned around, the water is on the left, as it is in every area.
        let mut c = c.clone();
        c.reverse();
        let mut parts = within(&c, [low, high]);
        if is_ring && parts.len() == 1 && parts[0].len() == c.len() && along(c[0]).is_none() {
            c.pop();
            whole.push(c);
            continue;
        }
        // A ring that starts inside of the box was cut there, too.
        if is_ring && parts.len() > 1 && parts[0][0].distance(c[0]) < 0.02 && along(c[0]).is_none() {
            let first = parts.remove(0);
            parts.last_mut().unwrap().extend(first.into_iter().skip(1));
        }
        // What starts or ends in the middle of nowhere closes nothing.
        pieces.extend(parts.into_iter().filter_map(|p| Some((along(p[0])?, along(p[p.len() - 1])?, p))));
    }
    if pieces.is_empty() {
        // Only islands: all around them is sea.
        if !whole.is_empty() && whole.iter().all(|l| size_of(l) < 0.0) {
            whole.push(vec![low, DVec2::new(high.x, low.y), high, DVec2::new(low.x, high.y)]);
        }
        return whole;
    }
    let corners = [(size.x, DVec2::new(high.x, low.y)), (size.x + size.y, high), (2.0 * size.x + size.y, DVec2::new(low.x, high.y)), (round, low)];
    let mut used = vec![false; pieces.len()];
    for i in 0..pieces.len() {
        if used[i] {
            continue;
        }
        let (mut now, mut line) = (i, vec![]);
        loop {
            used[now] = true;
            line.extend(pieces[now].2.iter().copied());
            let end = pieces[now].1;
            let ahead = |t: f64| (t - end).rem_euclid(round);
            let next = (0..pieces.len()).filter(|j| !used[*j] || *j == i).min_by(|a, b| ahead(pieces[*a].0).total_cmp(&ahead(pieces[*b].0))).unwrap_or(i);
            let far = ahead(pieces[next].0);
            let mut on_the_way: Vec<(f64, DVec2)> = corners.iter().map(|(t, p)| (ahead(*t), *p)).filter(|(t, _)| *t < far).collect();
            on_the_way.sort_by(|a, b| a.0.total_cmp(&b.0));
            line.extend(on_the_way.into_iter().map(|c| c.1));
            if next == i {
                break;
            }
            now = next;
        }
        whole.push(line);
    }
    whole
}

/// Everything in an area that a model can show.
pub fn things(raw: Raw, area: &Area) -> Vec<Thing> {
    let to = |l: &Line| -> Vec<DVec2> { l.iter().map(|[lat, lon]| area.metres(*lat, *lon)).collect() };
    let block = area.block();
    // A little more than the box, so that nothing ends at its very edge.
    let wide = [block[0] - 20.0, block[1] + 20.0];
    let edge = section(&vec![vec![wide[0], DVec2::new(wide[1].x, wide[0].y), wide[1], DVec2::new(wide[0].x, wide[1].y)]]);
    let clipped = |loops: Loops| -> Loops {
        let Some([a, b]) = bounds(loops.iter().flatten()) else { return vec![] };
        if b.x < wide[0].x || b.y < wide[0].y || a.x > wide[1].x || a.y > wide[1].y {
            vec![]
        } else if a.cmpge(wide[0]).all() && b.cmple(wide[1]).all() {
            loops
        } else {
            loops_of(&section(&loops).intersection(&edge))
        }
    };
    let plain = |kind: Kind, loops: Loops| Thing { kind, lines: spots(&loops), wide: 0.0, tall: 0.0, roof: Roof::Flat, roof_tall: 0.0, guessed: false };

    // Areas with their holes, each with its tags.
    let mut areas: Vec<(&Tags, Loops, i64)> = vec![];
    let mut seen = std::collections::HashSet::new();
    for r in raw.relations.iter().filter(|r| r.tags.get("type").is_some_and(|t| t == "multipolygon") && seen.insert((true, r.id))) {
        let of = |inner: bool| r.ways.iter().filter(|w| (w.1 == "inner") == inner).map(|w| to(&w.2)).collect();
        let (outer, _) = joined(of(false));
        let (inner, _) = joined(of(true));
        // Outsides one way round and holes the other, wherever the ways came from.
        let turned = |l: Vec<DVec2>, out: bool| if (size_of(&l) > 0.0) == out { l } else { l.into_iter().rev().collect() };
        let mut loops: Loops = outer.into_iter().map(|l| turned(l, true)).collect();
        if !loops.is_empty() {
            loops.extend(inner.into_iter().map(|l| turned(l, false)));
            areas.push((&r.tags, loops, 0));
        }
    }
    let mut out = vec![];
    let mut shores = vec![];
    for w in raw.ways.iter().filter(|w| w.line.len() > 1 && seen.insert((false, w.id))) {
        let t = &w.tags;
        let line = to(&w.line);
        let is_ring = line.len() > 3 && line[0].distance(line[line.len() - 1]) < 0.02;
        if t.get("natural").is_some_and(|n| n == "coastline") {
            shores.push(line.clone());
        }
        let is_area = t.contains_key("building") || t.contains_key("building:part") || is_green(t) || is_water(t) || t.get("area").is_some_and(|a| a == "yes") && t.contains_key("highway");
        if is_area && is_ring {
            let mut l = line;
            l.pop();
            if size_of(&l) < 0.0 {
                l.reverse();
            }
            areas.push((t, vec![l], w.id));
            continue;
        }
        if is_hidden(t) {
            continue;
        }
        let (kind, wide_) = if let Some(r) = road(t) {
            r
        } else if t.get("railway").is_some_and(|r| ["rail", "light_rail", "tram", "narrow_gauge"].contains(&r.as_str())) {
            // Yards full of sidings would only be one large spot.
            if t.contains_key("service") { continue }
            (Kind::Rail, 3.0)
        } else if let Some(k) = t.get("waterway") {
            let usual = match k.as_str() { "river" => 15.0, "canal" => 10.0, "stream" => 2.0, _ => continue };
            (Kind::Water, t.get("width").and_then(|w| length(w)).unwrap_or(usual).clamp(1.0, 500.0))
        } else {
            continue;
        };
        let lines = spots(&within(&line, wide));
        if !lines.is_empty() {
            out.push(Thing { wide: wide_ as f32, lines, ..plain(kind, vec![]) });
        }
    }

    // Where the parts of a building are known, they stand for the whole.
    let middle = |l: &Loops| { let l = &l[0]; l.iter().sum::<DVec2>() / l.len() as f64 };
    let parts: Vec<(DVec2, f64)> = areas.iter().filter(|a| a.0.contains_key("building:part") && !a.0.contains_key("building")).map(|a| (middle(&a.1), size_of(&a.1[0]))).collect();
    for (t, loops, _) in &areas {
        let is_part = t.contains_key("building:part") && t.get("building:part").is_some_and(|p| p != "no");
        let is_building = t.get("building").is_some_and(|b| b != "no");
        if is_part || is_building {
            if is_hidden(t) {
                continue;
            }
            if is_building && !is_part && !parts.is_empty() {
                let Some([a, b]) = bounds(&loops[0]) else { continue };
                let known: f64 = parts.iter().filter(|(p, _)| p.cmpge(a).all() && p.cmple(b).all() && crate::planar::inside(*p, loops)).map(|p| p.1).sum();
                // A single tower on a roof does not make up a building.
                if known > size_of(&loops[0]) * 0.6 {
                    continue;
                }
            }
            let (tall, roof, roof_tall, guessed) = height(t);
            let lines = spots(&clipped(loops.clone()));
            if !lines.is_empty() {
                out.push(Thing { lines, tall: tall as f32, roof, roof_tall: roof_tall as f32, guessed, ..plain(Kind::Building, vec![]) });
            }
            continue;
        }
        let kind = if is_water(t) { Kind::Water } else if is_green(t) { Kind::Green } else { Kind::Road };
        let l = clipped(loops.clone());
        if !l.is_empty() {
            out.push(plain(kind, l));
        }
    }
    // Shores are known only as far as they meet the area itself.
    let water = sea(shores, block);
    if !water.is_empty() {
        out.push(Thing { tall: -1.0, ..plain(Kind::Water, water) });
    }
    out
}

impl Thing {
    /// The sea lies at height 0, whatever was measured there.
    pub fn is_sea(&self) -> bool {
        self.kind == Kind::Water && self.tall < 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn total(l: &Loops) -> f64 {
        section(l).area()
    }
    const BOX: [DVec2; 2] = [DVec2::ZERO, DVec2::splat(100.0)];
    fn line(l: &[[f64; 2]]) -> Vec<DVec2> {
        l.iter().map(|p| DVec2::from_array(*p)).collect()
    }

    #[test]
    fn the_sea_is_right_of_its_shore() {
        // Going north through the middle, with land in the west.
        let north = line(&[[50.0, -10.0], [50.0, 110.0]]);
        let s = sea(vec![north.clone()], BOX);
        assert!((total(&s) - 5000.0).abs() < 1.0);
        assert!(crate::planar::inside(DVec2::new(75.0, 50.0), &s) && !crate::planar::inside(DVec2::new(25.0, 50.0), &s));
        let s = sea(vec![north.into_iter().rev().collect()], BOX);
        assert!(crate::planar::inside(DVec2::new(25.0, 50.0), &s) && !crate::planar::inside(DVec2::new(75.0, 50.0), &s));
        // In two ways, with a bend, and an island in the sea.
        let island = line(&[[70.0, 40.0], [80.0, 40.0], [80.0, 50.0], [70.0, 50.0], [70.0, 40.0]]);
        let s = sea(vec![line(&[[40.0, 50.0], [50.0, 110.0]]), line(&[[50.0, -10.0], [40.0, 50.0]]), island.clone()], BOX);
        assert!(total(&s) > 5000.0 && !crate::planar::inside(DVec2::new(75.0, 45.0), &s) && crate::planar::inside(DVec2::new(75.0, 60.0), &s));
        // Only the island.
        assert!((total(&sea(vec![island], BOX)) - 9900.0).abs() < 1.0);
        // A strait between two shores.
        let s = sea(vec![line(&[[30.0, -5.0], [30.0, 105.0]]), line(&[[60.0, 105.0], [60.0, -5.0]])], BOX);
        assert!((total(&s) - 3000.0).abs() < 1.0);
        // A cape that comes in and leaves on the same side.
        let s = sea(vec![line(&[[60.0, -5.0], [60.0, 40.0], [40.0, 40.0], [40.0, -5.0]])], BOX);
        assert!((total(&s) - 9200.0).abs() < 1.0, "{}", total(&s));
        let s = sea(vec![line(&[[40.0, -5.0], [40.0, 40.0], [60.0, 40.0], [60.0, -5.0]])], BOX);
        assert!((total(&s) - 800.0).abs() < 1.0, "{}", total(&s));
        // A ring around an island that reaches out of the box.
        let s = sea(vec![line(&[[50.0, 50.0], [150.0, 40.0], [150.0, 60.0], [50.0, 50.0]])], BOX);
        assert!((total(&s) - 9750.0).abs() < 1.0, "{}", total(&s));
        assert!(sea(vec![], BOX).is_empty());
    }

    #[test]
    fn lengths_and_heights_are_understood() {
        for (t, v) in [("12", 12.0), ("12.5 m", 12.5), ("12,5", 12.5), ("40 ft", 12.192), ("6'", 1.8288), ("5'6\"", 1.6764)] {
            assert!((length(t).unwrap() - v).abs() < 1e-6, "{t}");
        }
        assert!(length("tall").is_none() && length("-3").is_none() && length("3 storeys").is_none());
        let tags = |l: &[(&str, &str)]| -> Tags { l.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect() };
        assert_eq!(height(&tags(&[("building", "yes"), ("height", "20"), ("building:levels", "9")])), (20.0, Roof::Flat, 0.0, false));
        assert_eq!(height(&tags(&[("building", "yes"), ("building:levels", "3"), ("roof:shape", "gabled"), ("roof:height", "2")])), (11.0, Roof::Gable, 2.0, false));
        assert_eq!(height(&tags(&[("building", "garage")])), (3.0, Roof::Flat, 0.0, true));
        assert_eq!(road(&tags(&[("highway", "primary"), ("lanes", "4")])).unwrap(), (Kind::Road, 13.2));
        assert_eq!(road(&tags(&[("highway", "footway"), ("lanes", "4")])).unwrap(), (Kind::Path, 2.0));
        assert!(road(&tags(&[("highway", "proposed")])).is_none());
    }

    #[test]
    fn degrees_become_metres() {
        // A degree of latitude is 110.57 km at the equator and 111.69 km at the poles.
        let a = Area::around(0.0, 0.0, DVec2::splat(2000.0));
        assert!((a.size() - 2000.0).abs().max_element() < 0.01 && ((a.north - a.south) * 110_574.0 - 2000.0).abs() < 1.0);
        let a = Area::around(60.0, 10.0, DVec2::new(3000.0, 1000.0));
        assert!((a.size() - DVec2::new(3000.0, 1000.0)).abs().max_element() < 0.01);
        assert!(((a.east - a.west) * 55_800.0 - 3000.0).abs() < 3.0);
        let [lat, lon] = a.degrees(DVec2::new(700.0, -200.0));
        assert!((a.metres(lat, lon) - DVec2::new(700.0, -200.0)).length() < 1e-6);
        assert!(Area::around(50.0, 8.0, DVec2::splat(50.0)).check().is_err() && Area::around(50.0, 8.0, DVec2::splat(20_000.0)).check().is_err());
        assert!(Area { south: f64::NAN, ..a }.check().is_err());
    }
}
