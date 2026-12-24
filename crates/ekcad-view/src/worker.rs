//! One background thread for everything slow: rebuilding, files and export.
//! It owns the evaluator, so finished shapes are only ever built once.

use ekcad_core::design::{BodyId, Design};
use ekcad_core::eval::{Evaluated, Evaluator};
use ekcad_core::export::{Part, write_3mf, write_stl};
use ekcad_core::file::{load, save, write_whole};
use ekcad_core::geom::{Placement, world_trimesh};
use ekcad_core::import::{self, Import};
use ekcad_core::mesh::{SculptMesh, TriMesh};
use ekcad_core::remesh::{remesh, voxel_for_triangles};
use ekcad_core::sign::Picture;
use ekcad_core::trace;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

pub enum Job {
    Evaluate { rev: u64, design: Design },
    Save { path: PathBuf, design: Design, what: Saving },
    Load { path: PathBuf, why: Loading },
    Export { path: PathBuf, design: Design, only: Vec<BodyId>, open: bool },
    Remesh { mesh: SculptMesh, triangles: usize },
    /// Reads a drawing, or traces a picture.
    Import { path: PathBuf, picture: Option<Picture>, why: Importing },
    /// Forget everything about the previous design.
    Reset,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Saving {
    Design { rev: u64 },
    Recovery { rev: u64 },
    Part,
}

#[derive(Clone)]
pub enum Loading {
    Design,
    Recovery,
    /// Add to the current design, moved to this place.
    Part(Placement),
}

#[derive(Clone, Copy)]
pub enum Importing {
    Sketch,
    /// Into a sign, in place of this artwork if there is one.
    Sign { art: Option<u32> },
}

pub enum Done {
    Evaluated { rev: u64, result: Evaluated },
    Saved { path: PathBuf, what: Saving, result: Result<(), String> },
    Loaded { path: PathBuf, why: Loading, result: Result<Design, String> },
    Exported(Result<String, String>),
    Remeshed(Result<Arc<SculptMesh>, String>),
    Imported { path: PathBuf, picture: Option<Picture>, why: Importing, result: Result<Import, String> },
}

/// Starts the thread. Results are handed to `reply`.
pub fn start(reply: impl Fn(Done) + Clone + Send + 'static) -> Sender<Job> {
    let (tx, rx) = channel();
    std::thread::Builder::new().name("worker".into()).spawn(move || run(rx, reply)).expect("starting a thread");
    tx
}

fn run(jobs: Receiver<Job>, reply: impl Fn(Done) + Clone + Send + 'static) {
    let mut evaluator = Evaluator::default();
    let mut waiting: Vec<Job> = Vec::new();
    loop {
        if waiting.is_empty() {
            match jobs.recv() {
                Ok(j) => waiting.push(j),
                Err(_) => return,
            }
        }
        waiting.extend(jobs.try_iter());
        let job = waiting.remove(0);
        // Only the newest version of the design is worth rebuilding.
        if matches!(job, Job::Evaluate { .. }) && waiting.iter().any(|j| matches!(j, Job::Evaluate { .. })) {
            continue;
        }
        match job {
            Job::Evaluate { rev, design } => reply(Done::Evaluated { rev, result: evaluator.run(&design) }),
            Job::Save { path, design, what: what @ Saving::Recovery { .. } } => {
                // Recovery copies must not hold up the next edit.
                let (last, reply) = (evaluator.last.clone(), reply.clone());
                std::thread::spawn(move || {
                    let result = guard(|| save(&path, &design, &last));
                    reply(Done::Saved { path, what, result });
                });
            }
            Job::Save { path, design, what } => {
                let result = guard(|| {
                    evaluator.run(&design);
                    save(&path, &design, &evaluator.last)
                });
                reply(Done::Saved { path, what, result });
            }
            Job::Load { path, why } => {
                let result = guard(|| load(&path)).map(|(design, last)| {
                    if !matches!(why, Loading::Part(_)) {
                        evaluator = Evaluator::with(last);
                    }
                    design
                });
                reply(Done::Loaded { path, why, result });
            }
            Job::Export { path, design, only, open } => {
                let result = guard(|| {
                    let e = evaluator.run(&design);
                    export(&path, &design, &e, &only, open)
                });
                reply(Done::Exported(result));
            }
            Job::Remesh { mesh, triangles } => reply(Done::Remeshed(guard(|| {
                let source = mesh.to_trimesh();
                let voxel = voxel_for_triangles(&source, triangles);
                remesh(&source, voxel).map(|m| Arc::new(SculptMesh::new(m))).map_err(|e| e.to_string())
            }))),
            Job::Import { path, picture, why } => {
                let result = guard(|| match &picture {
                    Some(p) => trace::picture(&path, p.colors, p.backdrop),
                    None => import::read(&path),
                });
                reply(Done::Imported { path, picture, why, result });
            }
            Job::Reset => evaluator = Evaluator::default(),
        }
    }
}

fn guard<T>(work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
        .unwrap_or_else(|_| Err("Something went wrong inside the geometry code.".into()))
}

/// The size limit checked on export, in millimetres.
const BED: f32 = 256.0;

fn export(path: &Path, design: &Design, e: &Evaluated, only: &[BodyId], open: bool) -> Result<String, String> {
    let chosen: Vec<_> = e
        .bodies
        .iter()
        .filter(|b| {
            let shown = design.out(b.id).is_some_and(|o| !o.hidden);
            if only.is_empty() { !b.used && !b.hole && shown } else { only.contains(&b.id) }
        })
        .collect();
    if chosen.is_empty() {
        return Err("There is nothing to export. Add a shape first.".into());
    }
    let mut meshes: Vec<(String, TriMesh)> = Vec::new();
    for b in chosen {
        let name = body_name(design, b.id);
        let mesh = world_trimesh(&b.placed())?;
        if !mesh.is_watertight() {
            return Err(format!("Not exported: {name} has open edges."));
        }
        meshes.push((name, mesh));
    }
    let parts: Vec<Part> = meshes.iter().map(|(name, mesh)| Part { name, mesh }).collect();
    let stl = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("stl"));
    write_whole(path, |out| if stl { write_stl(&parts, out) } else { write_3mf(&parts, out) })
        .map_err(|e| format!("Could not save {}: {e}", path.display()))?;
    if open {
        let ok = std::process::Command::new("open").args(["-a", "BambuStudio"]).arg(path).status();
        if !ok.is_ok_and(|s| s.success()) {
            return Err(format!("Saved to {}, but Bambu Studio could not be opened.", path.display()));
        }
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let count = if parts.len() == 1 { "1 part".into() } else { format!("{} parts", parts.len()) };
    let big = parts.iter().find(|p| p.mesh.bounds().size().max_element() > BED);
    let note = big.map_or(String::new(), |p| format!(" {} is larger than a {BED} mm print bed.", p.name));
    Ok(format!("Saved {name} with {count}.{note}"))
}

/// The name shown for a body: its own, or one made from what it is.
pub fn body_name(design: &Design, id: BodyId) -> String {
    use ekcad_core::design::Op;
    use ekcad_core::geom::Combine;
    let (Some(step), Some(out)) = (design.step(id.0), design.out(id)) else { return "Body".into() };
    if !out.name.is_empty() {
        return out.name.clone();
    }
    // A body keeps its name when a step changes it.
    if let Some(before) = step.op.passes() {
        let name = body_name(design, before);
        return if id.1 == 0 { name } else { format!("{name} {}", id.1 + 1) };
    }
    match &step.op {
        Op::Shape { shape } if !shape.text.is_empty() => format!("\"{}\"", shape.text.replace('\n', " ")),
        Op::Shape { shape } => shape.kind.name().into(),
        Op::Combine { kind: Combine::Group, .. } => "Group".into(),
        Op::Combine { kind: Combine::Subtract, .. } => "Cut".into(),
        Op::Combine { kind: Combine::Intersect, .. } => "Overlap".into(),
        Op::Split { input, .. } => format!("{} {}", body_name(design, *input), ["lower", "upper"][id.1.min(1) as usize]),
        Op::Sign { .. } if id.1 == 1 => "Inlay pieces".into(),
        Op::Mechanism { mechanism } => {
            mechanism.slots.get(id.1 as usize).copied().flatten().map_or("Mechanism".into(), |p| mechanism.piece_name(p))
        }
        Op::Sign { sign } => {
            use ekcad_core::sign::Source;
            let text = sign.art.iter().find_map(|a| if let Source::Text(t) = &a.source { Some(t.text.trim()) } else { None });
            text.filter(|t| !t.is_empty()).map_or("Sign".into(), |t| format!("Sign \"{}\"", t.replace('\n', " ").chars().take(40).collect::<String>()))
        }
        Op::Pair { pair } => pair.name(id.1 as usize).into(),
        Op::Sculpt { input, .. } => format!("{} sculpt", body_name(design, *input)),
        Op::Feature { form, .. } => {
            use ekcad_core::feature::Form;
            match form {
                Form::Extrude { .. } => "Extrusion",
                Form::Revolve { .. } => "Revolved body",
                Form::Sweep { .. } => "Sweep",
                Form::Loft { .. } => "Loft",
            }
            .into()
        }
        _ => "Body".into(),
    }
}
