//! Reading shapes from other programs: STL, OBJ and 3MF as meshes, STEP as solids.

use crate::color;
use crate::geom::Part;
use crate::mesh::{Rgba, TriMesh};
use crate::repair::repair;
use cadrum::Solid;
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Cursor, Read};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Format {
    Stl,
    Obj,
    ThreeMf,
    Step,
}

impl Format {
    pub fn of(path: &std::path::Path) -> Option<Self> {
        Some(match path.extension()?.to_str()?.to_lowercase().as_str() {
            "stl" => Self::Stl,
            "obj" => Self::Obj,
            "3mf" => Self::ThreeMf,
            "step" | "stp" => Self::Step,
            _ => return None,
        })
    }
}

/// More bodies than this in one file are put together.
pub const MOST_BODIES: usize = 200;
const MOST_TRIANGLES: usize = 10_000_000;

pub struct Brought {
    pub name: String,
    pub part: Part,
}

/// Reads a file. Meshes are mended on the way; the note says how.
pub fn read(bytes: &[u8], format: Format, scale: f64) -> Result<(Vec<Brought>, Option<String>), String> {
    if format == Format::Step {
        let solids = Solid::read_step(&mut Cursor::new(bytes), cadrum::Step::default()).map_err(|e| format!("The STEP file cannot be read: {e}"))?;
        if solids.is_empty() {
            return Err("There is no solid in this STEP file.".into());
        }
        let sized = |s: Solid| if scale == 1.0 { s } else { s.scale(glam::DVec3::ZERO, scale) };
        let mut solids: Vec<Solid> = solids.into_iter().map(sized).collect();
        let rest = if solids.len() > MOST_BODIES { solids.split_off(MOST_BODIES - 1) } else { vec![] };
        let mut groups: Vec<Vec<Solid>> = solids.into_iter().map(|s| vec![s]).collect();
        if !rest.is_empty() {
            groups.push(rest);
        }
        let many = groups.len() > 1;
        let part = |(i, g): (usize, Vec<Solid>)| {
            Ok(Brought { name: if many { format!("Solid {}", i + 1) } else { String::new() }, part: Part::solid_with(g, 0)? })
        };
        return Ok((groups.into_iter().enumerate().map(part).collect::<Result<_, String>>()?, None));
    }
    let mut meshes = match format {
        Format::Stl => vec![(String::new(), stl(bytes)?)],
        Format::Obj => obj(&String::from_utf8_lossy(bytes))?,
        _ => three_mf(bytes)?,
    };
    meshes.retain(|m| !m.1.tris.is_empty());
    if meshes.is_empty() {
        return Err("There are no triangles in this file.".into());
    }
    if meshes.iter().map(|m| m.1.tris.len()).sum::<usize>() > MOST_TRIANGLES {
        return Err("This file has more than 10 million triangles.".into());
    }
    if meshes.iter().any(|m| m.1.positions.iter().any(|p| !p.is_finite() || p.abs().max_element() > 1e6)) {
        return Err("Some positions in this file are not usable.".into());
    }
    if meshes.len() > MOST_BODIES {
        let rest = meshes.split_off(MOST_BODIES - 1);
        let mut all = TriMesh::default();
        rest.iter().for_each(|r| append(&mut all, &r.1));
        meshes.push(("The rest".into(), all));
    }
    let mut notes: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for (name, mut m) in meshes {
        m.positions.iter_mut().for_each(|p| *p *= scale as f32);
        m.rest = m.positions.clone();
        let (m, report) = repair(&m);
        if let Some(n) = report.text() {
            notes.push(if name.is_empty() { n } else { format!("{name}: {n}") });
        }
        if !m.tris.is_empty() {
            out.push(Brought { name, part: Part::mesh(m, None)? });
        }
    }
    let more = notes.len().saturating_sub(3);
    notes.truncate(3);
    if more > 0 {
        notes.push(format!("{more} more were mended."));
    }
    if out.is_empty() { Err("Nothing in this file has a surface.".into()) } else { Ok((out, Some(notes.join(" ")).filter(|n| !n.is_empty()))) }
}

pub(crate) fn append(to: &mut TriMesh, from: &TriMesh) {
    let start = to.positions.len() as u32;
    to.positions.extend(&from.positions);
    to.rest.extend(&from.rest);
    to.colors.extend(&from.colors);
    to.tris.extend(from.tris.iter().map(|t| t.map(|i| i + start)));
}

fn stl(bytes: &[u8]) -> Result<TriMesh, String> {
    let count = bytes.get(80..84).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()) as usize);
    let mut out = TriMesh::default();
    // Some binary files start with "solid" too, so go by the length first.
    if count > 0 && count.checked_mul(50).is_some_and(|n| bytes.len() >= 84 + n) {
        for t in bytes[84..].chunks_exact(50).take(count) {
            let at = |i: usize| f32::from_le_bytes(t[i..i + 4].try_into().unwrap());
            out.positions.extend([0, 1, 2].map(|k| Vec3::new(at(12 + k * 12), at(16 + k * 12), at(20 + k * 12))));
        }
    } else {
        let text = std::str::from_utf8(bytes).map_err(|_| "This is not a complete STL file.")?;
        for line in text.lines() {
            let mut words = line.split_ascii_whitespace();
            if words.next() == Some("vertex") {
                let v: Vec<f32> = words.filter_map(|w| w.parse().ok()).collect();
                let [x, y, z] = v[..] else { return Err("A vertex in this STL file cannot be read.".into()) };
                out.positions.push(Vec3::new(x, y, z));
            }
        }
    }
    out.tris = (0..out.positions.len() as u32 / 3).map(|t| [t * 3, t * 3 + 1, t * 3 + 2]).collect();
    out.colors = vec![color::rgba(0); out.positions.len()];
    out.rest = out.positions.clone();
    Ok(out)
}

fn snap(c: [f32; 3]) -> Rgba {
    color::rgba(color::nearest([c[0], c[1], c[2], 1.0].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)))
}

fn obj(text: &str) -> Result<Vec<(String, TriMesh)>, String> {
    let mut points: Vec<(Vec3, Option<Rgba>)> = Vec::new();
    // Name, triangles with their colours.
    let mut parts: Vec<(String, Vec<([u32; 3], Rgba)>)> = vec![(String::new(), vec![])];
    for (n, line) in text.lines().enumerate() {
        let mut words = line.split_ascii_whitespace();
        match words.next() {
            Some("v") => {
                let v: Vec<f32> = words.map_while(|w| w.parse().ok()).collect();
                if v.len() < 3 {
                    return Err(format!("Line {} of this OBJ file cannot be read.", n + 1));
                }
                points.push((Vec3::new(v[0], v[1], v[2]), (v.len() >= 6).then(|| snap([v[3], v[4], v[5]]))));
            }
            Some("o") => parts.push((words.collect::<Vec<_>>().join(" "), vec![])),
            Some("f") => {
                let ids: Option<Vec<u32>> = words
                    .map(|w| {
                        let i: i64 = w.split('/').next()?.parse().ok()?;
                        let i = if i < 0 { points.len() as i64 + i } else { i - 1 };
                        (0..points.len() as i64).contains(&i).then_some(i as u32)
                    })
                    .collect();
                let ids = ids.filter(|i| i.len() >= 3).ok_or_else(|| format!("Line {} of this OBJ file refers to a missing point.", n + 1))?;
                for k in 1..ids.len() - 1 {
                    let t = [ids[0], ids[k], ids[k + 1]];
                    let c = points[t[0] as usize].1.unwrap_or(color::rgba(0));
                    parts.last_mut().unwrap().1.push((t, c));
                }
            }
            _ => {}
        }
    }
    let part = |(name, list): (String, Vec<([u32; 3], Rgba)>)| {
        let mut m = TriMesh::default();
        for (t, c) in list {
            let start = m.positions.len() as u32;
            m.positions.extend(t.map(|i| points[i as usize].0));
            m.colors.extend([c; 3]);
            m.tris.push([start, start + 1, start + 2]);
        }
        m.rest = m.positions.clone();
        (name, m)
    };
    Ok(parts.into_iter().map(part).collect())
}

fn three_mf(bytes: &[u8]) -> Result<Vec<(String, TriMesh)>, String> {
    let bad = |e: &dyn std::fmt::Display| format!("This 3MF file cannot be read: {e}");
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| bad(&e))?;
    let mut texts: HashMap<String, String> = HashMap::new();
    let names: Vec<String> = zip.file_names().filter(|n| n.to_lowercase().ends_with(".model")).map(String::from).collect();
    for n in names {
        let mut text = String::new();
        // A small file must not unpack into something that fills the memory.
        zip.by_name(&n).map_err(|e| bad(&e))?.take(2_000_000_000).read_to_string(&mut text).map_err(|e| bad(&e))?;
        texts.insert(n.trim_start_matches('/').to_string(), text);
    }
    let options = || roxmltree::ParsingOptions { nodes_limit: u32::MAX, ..Default::default() };
    let docs: HashMap<&str, roxmltree::Document> = texts
        .iter()
        .map(|(n, t)| Ok((n.as_str(), roxmltree::Document::parse_with_options(t, options()).map_err(|e| bad(&e))?)))
        .collect::<Result<_, String>>()?;
    let main = ["3D/3dmodel.model"].into_iter().find(|n| docs.contains_key(n)).or_else(|| docs.keys().copied().min()).ok_or_else(|| bad(&"it has no model"))?;
    let unit = match docs[main].root_element().attribute("unit") {
        Some("micron") => 0.001,
        Some("centimeter") => 10.0,
        Some("inch") => 25.4,
        Some("foot") => 304.8,
        Some("meter") => 1000.0,
        _ => 1.0,
    };
    let reader = ThreeMf { docs };
    let mut out = Vec::new();
    let doc = &reader.docs[main];
    let build = doc.descendants().find(|n| n.has_tag_name_any("build"));
    for item in build.iter().flat_map(|b| b.children()).filter(|n| n.has_tag_name_any("item")) {
        let Some(id) = item.attribute("objectid") else { continue };
        let file = path_of(&item).unwrap_or(main.to_string());
        let place = Mat4::from_scale(Vec3::splat(unit)) * matrix(item.attribute("transform"));
        reader.object(&file, id, place, "", 0, &mut out)?;
    }
    Ok(out)
}

trait AnyNamespace {
    fn has_tag_name_any(&self, name: &str) -> bool;
}
impl AnyNamespace for roxmltree::Node<'_, '_> {
    fn has_tag_name_any(&self, name: &str) -> bool {
        self.is_element() && self.tag_name().name() == name
    }
}

/// The file an item is in, when a model is spread over several.
fn path_of(n: &roxmltree::Node) -> Option<String> {
    n.attributes().find(|a| a.name() == "path").map(|a| a.value().trim_start_matches('/').to_string())
}

fn matrix(text: Option<&str>) -> Mat4 {
    let v: Vec<f32> = text.unwrap_or("").split_ascii_whitespace().filter_map(|w| w.parse().ok()).collect();
    if v.len() != 12 {
        return Mat4::IDENTITY;
    }
    let row = |i: usize| Vec3::new(v[i * 3], v[i * 3 + 1], v[i * 3 + 2]);
    Mat4::from_cols(row(0).extend(0.0), row(1).extend(0.0), row(2).extend(0.0), row(3).extend(1.0))
}

struct ThreeMf<'a> {
    docs: HashMap<&'a str, roxmltree::Document<'a>>,
}

impl ThreeMf<'_> {
    fn object(&self, file: &str, id: &str, place: Mat4, name: &str, depth: usize, out: &mut Vec<(String, TriMesh)>) -> Result<(), String> {
        if depth > 16 || out.len() > 5000 {
            return Err("The parts of this 3MF file are nested too deeply.".into());
        }
        let Some(doc) = self.docs.get(file) else { return Ok(()) };
        let Some(o) = doc.descendants().find(|n| n.has_tag_name_any("object") && n.attribute("id") == Some(id)) else { return Ok(()) };
        let name = o.attribute("name").filter(|n| !n.is_empty()).unwrap_or(name);
        for c in o.descendants().filter(|n| n.has_tag_name_any("component")) {
            if let Some(id) = c.attribute("objectid") {
                let file = path_of(&c).unwrap_or(file.to_string());
                self.object(&file, id, place * matrix(c.attribute("transform")), name, depth + 1, out)?;
            }
        }
        let Some(mesh) = o.children().find(|n| n.has_tag_name_any("mesh")) else { return Ok(()) };
        let number = |n: &roxmltree::Node, k: &str| n.attribute(k).and_then(|v| v.parse::<f32>().ok());
        let corner = |n: &roxmltree::Node, k: &str| n.attribute(k).and_then(|v| v.parse::<u32>().ok());
        let points: Vec<Vec3> = mesh
            .descendants()
            .filter(|n| n.has_tag_name_any("vertex"))
            .map(|n| Some(place.transform_point3(Vec3::new(number(&n, "x")?, number(&n, "y")?, number(&n, "z")?))))
            .collect::<Option<_>>()
            .ok_or("A point in this 3MF file cannot be read.")?;
        // Colours are kept in lists of their own, which triangles point into.
        let mut lists: HashMap<&str, Vec<Rgba>> = HashMap::new();
        for g in doc.descendants().filter(|n| n.has_tag_name_any("colorgroup") || n.has_tag_name_any("basematerials")) {
            let of = |n: roxmltree::Node| {
                let hex = n.attribute("color").or(n.attribute("displaycolor")).unwrap_or("#D6D6D0").trim_start_matches('#').to_string();
                let v = |i: usize| hex.get(i..i + 2).and_then(|h| u8::from_str_radix(h, 16).ok()).unwrap_or(214);
                color::rgba(color::nearest([v(0), v(2), v(4), 255]))
            };
            lists.insert(g.attribute("id").unwrap_or(""), g.children().filter(|n| n.is_element()).map(of).collect());
        }
        let look = |pid: Option<&str>, i: Option<u32>| lists.get(pid?)?.get(i? as usize).copied();
        let plain = look(o.attribute("pid"), corner(&o, "pindex")).unwrap_or(color::rgba(0));
        let mut m = TriMesh::default();
        let mirrored = place.determinant() < 0.0;
        for t in mesh.descendants().filter(|n| n.has_tag_name_any("triangle")) {
            let ids = [corner(&t, "v1"), corner(&t, "v2"), corner(&t, "v3")];
            let [Some(a), Some(b), Some(c)] = ids else { return Err("A triangle in this 3MF file cannot be read.".into()) };
            if [a, b, c].iter().any(|i| *i as usize >= points.len()) {
                return Err("A triangle in this 3MF file refers to a missing point.".into());
            }
            let color = look(t.attribute("pid").or(o.attribute("pid")), corner(&t, "p1")).unwrap_or(plain);
            let start = m.positions.len() as u32;
            m.positions.extend([a, b, c].map(|i| points[i as usize]));
            m.colors.extend([color; 3]);
            m.tris.push(if mirrored { [start, start + 2, start + 1] } else { [start, start + 1, start + 2] });
        }
        m.rest = m.positions.clone();
        out.push((name.to_string(), m));
        Ok(())
    }
}
