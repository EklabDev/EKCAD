//! Design files: a zip with the design, sculpted layers, and finished shapes so
//! that a file opens without rebuilding everything.

use crate::design::{Design, FileBytes, Layer, Op, StepId};
use crate::eval::Made;
use crate::geom::{Geom, Part, Placement};
use crate::mesh::{SculptMesh, TriMesh};
use bytemuck::Pod;
use cadrum::Solid;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use crate::heads::{Facts, Head};
use std::path::Path;
use std::sync::Arc;
use zip::write::SimpleFileOptions;

const VERSION: u32 = 14;

#[derive(Serialize, Deserialize)]
struct Header {
    app: String,
    version: u32,
    design: Design,
    results: Vec<SavedResult>,
    /// The settings of the last good heads. They are made again if the present ones have a problem.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    heads: Vec<(StepId, Head, Vec<f64>)>,
}

#[derive(Serialize, Deserialize)]
struct SavedResult {
    step: StepId,
    key: u64,
    base: Placement,
    note: Option<String>,
    parts: Vec<Kind>,
}

#[derive(Serialize, Deserialize, Clone, Copy)]
enum Kind {
    Solid,
    Mesh,
}

/// Reads a whole file. Something else at that place, such as a pipe that never
/// ends, is refused before it is opened.
pub fn read_plain(path: &Path, most: u64) -> Result<Vec<u8>, String> {
    let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
    let bad = |e: std::io::Error| format!("{name} could not be read: {e}");
    if !std::fs::metadata(path).map_err(bad)?.is_file() {
        return Err(format!("{name} is not a file."));
    }
    let mut bytes = vec![];
    File::open(path).map_err(bad)?.take(most + 1).read_to_end(&mut bytes).map_err(bad)?;
    if bytes.len() as u64 > most { Err(format!("{name} is too large.")) } else { Ok(bytes) }
}

/// Writes `path` completely or not at all.
pub fn write_whole(path: &Path, write: impl FnOnce(&mut BufWriter<File>) -> std::io::Result<()>) -> std::io::Result<()> {
    let mut partial = path.as_os_str().to_owned();
    partial.push(".partial");
    let partial = Path::new(&partial);
    let mut out = BufWriter::new(File::create(partial)?);
    let result = write(&mut out).and_then(|()| out.flush()).and_then(|()| out.get_ref().sync_all());
    match result {
        Ok(()) => std::fs::rename(partial, path),
        Err(e) => {
            let _ = std::fs::remove_file(partial);
            Err(e)
        }
    }
}

pub fn save(path: &Path, design: &Design, last: &HashMap<StepId, Made>) -> Result<(), String> {
    // Laid out copies and signs are quick to make again.
    let saved = |m: &&Made| m.sign.is_none() && m.case.is_none() && m.head.is_none() && m.map.is_none() && m.spots.is_empty() && m.parts.iter().all(|p| !matches!(p.geom, Geom::Sculpt(_)));
    let results: Vec<(StepId, &Made)> =
        design.steps.iter().filter_map(|s| Some((s.id, last.get(&s.id).filter(saved)?))).collect();
    let header = Header {
        app: "EKCAD".into(),
        version: VERSION,
        design: design.clone(),
        results: results
            .iter()
            .map(|(step, m)| SavedResult {
                step: *step,
                key: m.key,
                base: m.base,
                note: m.note.clone(),
                parts: m.parts.iter().map(|p| if p.is_solid() { Kind::Solid } else { Kind::Mesh }).collect(),
            })
            .collect(),
        heads: design.steps.iter().filter_map(|s| last.get(&s.id)?.head.as_ref()?.from.clone().map(|(h, v)| (s.id, h, v))).collect(),
    };
    write_whole(path, |out| {
        let mut zip = zip::ZipWriter::new(out);
        // Sculpts can be tens of megabytes. Favour quick saves over small files.
        let options = SimpleFileOptions::default().compression_level(Some(1)).large_file(true);
        zip.start_file("design.json", options)?;
        serde_json::to_writer_pretty(&mut zip, &header)?;
        for s in &design.steps {
            if let Some(f) = &s.file {
                zip.start_file(format!("import/{}", s.id), options)?;
                zip.write_all(&f.0)?;
            }
            for (i, f) in s.kept.iter().enumerate() {
                let folder = if matches!(s.op, Op::Head { .. }) { "picture" } else { "scad" };
                zip.start_file(format!("{folder}/{}/{i}", s.id), options)?;
                zip.write_all(&f.0)?;
            }
            for (layer, more) in [(&s.layer, ""), (&s.before, "-before")] {
                let Some(layer) = layer else { continue };
                zip.start_file(format!("sculpt/{}{more}.mesh", s.id), options)?;
                let m = &layer.0;
                write_mesh(&mut zip, &m.positions, &m.rest, &m.colors, &m.tris, &m.mask)?;
            }
        }
        for (step, made) in &results {
            for (i, part) in made.parts.iter().enumerate() {
                zip.start_file(format!("results/{step}-{i}"), options)?;
                match &part.geom {
                    Geom::Solid(s) => {
                        let mut bytes = Vec::new();
                        Solid::write_brep(&*s.lock().unwrap(), &mut bytes).map_err(std::io::Error::other)?;
                        zip.write_all(&bytes)?;
                    }
                    Geom::Mesh(m) => write_mesh(&mut zip, &m.positions, &m.rest, &m.colors, &m.tris, &m.mask)?,
                    Geom::Sculpt(_) => {}
                }
            }
        }
        zip.finish()?;
        Ok(())
    })
    .map_err(|e| format!("Could not save {}: {e}", path.display()))
}

pub fn load(path: &Path) -> Result<(Design, HashMap<StepId, Made>), String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let bad = |e: &dyn std::fmt::Display| format!("{name} could not be opened: {e}");
    let file = File::open(path).map_err(|e| bad(&e))?;
    let mut zip = zip::ZipArchive::new(BufReader::new(file)).map_err(|_| bad(&"it is not an EKCAD design."))?;
    let mut read = |entry: &str| -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        zip.by_name(entry).map_err(|e| bad(&e))?.read_to_end(&mut bytes).map_err(|e| bad(&e))?;
        Ok(bytes)
    };
    let json = read("design.json").map_err(|_| bad(&"it is not an EKCAD design."))?;
    let version = serde_json::from_slice::<serde_json::Value>(&json).ok().and_then(|v| v["version"].as_u64());
    if version.is_some_and(|v| v > VERSION as u64) {
        return Err(bad(&"it was made by a newer version of EKCAD."));
    }
    let header: Header = serde_json::from_slice(&json).map_err(|e| bad(&e))?;
    let mut design = header.design;
    for s in &mut design.steps {
        if matches!(&s.op, Op::Import { .. }) || matches!(&s.op, Op::Sketch { sketch, .. } if sketch.picture.is_some())
            || matches!(&s.op, Op::Object { object } if object.picture().is_some())
            || matches!(&s.op, Op::Map { map } if map.stamp != 0)
        {
            s.file = Some(FileBytes(Arc::new(read(&format!("import/{}", s.id))?)));
        }
        if let Op::Head { head } = &mut s.op {
            renew(head);
        }
        if let Op::Head { head } = &s.op {
            s.kept = (0..head.sheets.len()).map(|i| Ok(FileBytes(Arc::new(read(&format!("picture/{}/{i}", s.id))?)))).collect::<Result<_, String>>()?;
        }
        if let Op::Scad { script } = &s.op {
            let names: Vec<String> = script.files.iter().map(|f| f.path.clone()).collect();
            if script.mesh != 0 {
                s.file = Some(FileBytes(Arc::new(read(&format!("import/{}", s.id))?)));
            }
            let kept = names.into_iter().enumerate().map(|(i, n)| Ok((n, FileBytes(Arc::new(read(&format!("scad/{}/{i}", s.id))?)))));
            // What the design says about its files is not trusted: whether they may
            // be run depends on what is really in them.
            let kept = kept.collect::<Result<Vec<_>, String>>()?;
            s.keep_files(kept);
        }
        if let Op::Sculpt { .. } | Op::Kept { .. } = s.op {
            let mut layer = |more: &str| -> Result<Option<Layer>, String> {
                let Ok(bytes) = read(&format!("sculpt/{}{more}.mesh", s.id)) else { return Ok(None) };
                let mesh = read_mesh(&bytes).ok_or_else(|| bad(&"its sculpting is damaged."))?;
                Ok(Some(Layer(Arc::new(SculptMesh::new(mesh)))))
            };
            s.layer = layer("")?;
            s.before = layer("-before")?;
        }
    }
    let mut last = HashMap::new();
    for r in header.results {
        // The light on round shapes is not in the file, but follows from the mesh.
        let round = design.step(r.step).is_some_and(|s| match &s.op {
            Op::Blocks { .. } => true,
            Op::Object { object } => object.maker == crate::molecule::MAKER,
            _ => false,
        });
        // Saved shapes only save time. If one cannot be read, it is rebuilt.
        let parts: Option<Vec<Arc<Part>>> = r
            .parts
            .iter()
            .enumerate()
            .map(|(i, kind)| {
                let bytes = read(&format!("results/{}-{i}", r.step)).ok()?;
                let part = match kind {
                    Kind::Solid => Part::solid(Solid::read_brep(&mut &bytes[..]).ok()?, None, &[]),
                    Kind::Mesh if round => Part::smooth(read_mesh(&bytes)?),
                    Kind::Mesh => Part::mesh(read_mesh(&bytes)?, None),
                };
                part.ok().map(Arc::new)
            })
            .collect();
        if let Some(parts) = parts {
            last.insert(r.step, Made { key: r.key, parts, base: r.base, spots: vec![], note: r.note, sign: None, track: None, case: None, head: None, map: None });
        }
    }
    for (step, mut head, mut values) in header.heads {
        renew(&mut head);
        // The numbers have no names, so they do not fit once there are other settings.
        let formulas = head.style.formulas();
        if formulas.len() != values.len() {
            let Ok(again) = formulas.into_iter().map(|f| crate::formula::evaluate(f, &design.parameters)).collect() else { continue };
            values = again;
        }
        let facts = Facts { from: Some((head, values)), ..Default::default() };
        last.insert(step, Made { key: 0, parts: vec![], base: Placement::default(), spots: vec![], note: None, sign: None, track: None, case: None, head: Some(Arc::new(facts)), map: None });
    }
    Ok((design, last))
}

/// Brings a head from an older version up to date: lashes once had the color of the pupils.
fn renew(head: &mut Head) {
    let all = &mut head.style.values;
    if !all.contains_key("lashColor") && let Some(dark) = all.get("dark").cloned() {
        all.insert("lashColor".into(), dark);
    }
}

fn write_mesh(out: &mut impl Write, positions: &[Vec3], rest: &[Vec3], colors: &[[u8; 4]], tris: &[[u32; 3]], mask: &[u8]) -> std::io::Result<()> {
    out.write_all(&(positions.len() as u64).to_le_bytes())?;
    out.write_all(&(tris.len() as u64).to_le_bytes())?;
    out.write_all(bytemuck::cast_slice(positions))?;
    out.write_all(bytemuck::cast_slice(rest))?;
    out.write_all(bytemuck::cast_slice(colors))?;
    out.write_all(bytemuck::cast_slice(tris))?;
    // Files from before there were masks end here.
    if mask.iter().any(|m| *m > 0) { out.write_all(mask) } else { Ok(()) }
}

fn read_mesh(mut bytes: &[u8]) -> Option<TriMesh> {
    fn take<T: Pod>(bytes: &mut &[u8], n: usize) -> Option<Vec<T>> {
        let (head, tail) = bytes.split_at_checked(n.checked_mul(size_of::<T>())?)?;
        *bytes = tail;
        Some(head.chunks_exact(size_of::<T>()).map(bytemuck::pod_read_unaligned).collect())
    }
    let counts: Vec<u64> = take(&mut bytes, 2)?;
    let (v, t) = (counts[0] as usize, counts[1] as usize);
    let mesh = TriMesh {
        positions: take(&mut bytes, v)?,
        rest: take(&mut bytes, v)?,
        colors: take(&mut bytes, v)?,
        tris: take(&mut bytes, t)?,
        mask: if bytes.is_empty() { vec![] } else { take(&mut bytes, v)? },
    };
    mesh.tris.iter().flatten().all(|&i| (i as usize) < v).then_some(mesh)
}
