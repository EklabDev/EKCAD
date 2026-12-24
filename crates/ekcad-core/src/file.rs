//! Design files: a zip with the design, sculpted layers, and finished shapes so
//! that a file opens without rebuilding everything.

use crate::design::{Design, Layer, StepId};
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
use std::path::Path;
use std::sync::Arc;
use zip::write::SimpleFileOptions;

const VERSION: u32 = 5;

#[derive(Serialize, Deserialize)]
struct Header {
    app: String,
    version: u32,
    design: Design,
    results: Vec<SavedResult>,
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
    let saved = |m: &&Made| m.sign.is_none() && m.spots.is_empty() && m.parts.iter().all(|p| !matches!(p.geom, Geom::Sculpt(_)));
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
    };
    write_whole(path, |out| {
        let mut zip = zip::ZipWriter::new(out);
        // Sculpts can be tens of megabytes. Favour quick saves over small files.
        let options = SimpleFileOptions::default().compression_level(Some(1)).large_file(true);
        zip.start_file("design.json", options)?;
        serde_json::to_writer_pretty(&mut zip, &header)?;
        for s in &design.steps {
            if let Some(layer) = &s.layer {
                zip.start_file(format!("sculpt/{}.mesh", s.id), options)?;
                let m = &layer.0;
                write_mesh(&mut zip, &m.positions, &m.rest, &m.colors, &m.tris)?;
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
                    Geom::Mesh(m) => write_mesh(&mut zip, &m.positions, &m.rest, &m.colors, &m.tris)?,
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
        if let crate::design::Op::Sculpt { .. } = s.op
            && let Ok(bytes) = read(&format!("sculpt/{}.mesh", s.id))
        {
            let mesh = read_mesh(&bytes).ok_or_else(|| bad(&"its sculpting is damaged."))?;
            s.layer = Some(Layer(Arc::new(SculptMesh::new(mesh))));
        }
    }
    let mut last = HashMap::new();
    for r in header.results {
        // Saved shapes only save time. If one cannot be read, it is rebuilt.
        let parts: Option<Vec<Arc<Part>>> = r
            .parts
            .iter()
            .enumerate()
            .map(|(i, kind)| {
                let bytes = read(&format!("results/{}-{i}", r.step)).ok()?;
                let part = match kind {
                    Kind::Solid => Part::solid(Solid::read_brep(&mut &bytes[..]).ok()?, None, &[]),
                    Kind::Mesh => Part::mesh(read_mesh(&bytes)?, None),
                };
                part.ok().map(Arc::new)
            })
            .collect();
        if let Some(parts) = parts {
            last.insert(r.step, Made { key: r.key, parts, base: r.base, spots: vec![], note: r.note, sign: None });
        }
    }
    Ok((design, last))
}

fn write_mesh(out: &mut impl Write, positions: &[Vec3], rest: &[Vec3], colors: &[[u8; 4]], tris: &[[u32; 3]]) -> std::io::Result<()> {
    out.write_all(&(positions.len() as u64).to_le_bytes())?;
    out.write_all(&(tris.len() as u64).to_le_bytes())?;
    out.write_all(bytemuck::cast_slice(positions))?;
    out.write_all(bytemuck::cast_slice(rest))?;
    out.write_all(bytemuck::cast_slice(colors))?;
    out.write_all(bytemuck::cast_slice(tris))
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
    };
    mesh.tris.iter().flatten().all(|&i| (i as usize) < v).then_some(mesh)
}
