//! One background thread for everything slow: rebuilding, files and export.
//! It owns the evaluator, so finished shapes are only ever built once.

use ekcad_core::design::{BodyId, Design};
use ekcad_core::eval::{Evaluated, Evaluator};
use ekcad_core::bring::{self, Format};
use ekcad_core::color::complete;
use ekcad_core::export::{Part, write_3mf, write_glb, write_step, write_stl};
use ekcad_core::file::{load, save, write_whole};
use ekcad_core::geom::{Placement, Quality, world_trimesh_at};
use ekcad_core::import::{self, Import};
use ekcad_core::mesh::{Aabb, SculptMesh, TriMesh};
use ekcad_core::repair::{repair, thin_walls};
use ekcad_core::simplify::{reduce, reduce_for_export};
use ekcad_core::remesh::{remesh, voxel_for_triangles};
use ekcad_core::sign::Picture;
use ekcad_core::trace;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};

pub enum Job {
    Evaluate { rev: u64, design: Design },
    Save { path: PathBuf, design: Design, what: Saving },
    Load { path: PathBuf, why: Loading },
    Export { path: PathBuf, design: Design, only: Vec<BodyId>, open: bool, output: Output },
    /// Looks for what a printer cannot make.
    Check { design: Design, only: Vec<BodyId>, output: Output },
    /// Reads shapes from another program.
    /// With the number of the call if an AI app asked for it.
    Bring { path: PathBuf, call: Option<u32> },
    /// A new mesh with even triangles, or the same with fewer of them.
    /// With what it was made from, if that has to stay as it is in places.
    Remesh { mesh: SculptMesh, triangles: usize, reduce: bool, base: Option<Arc<ekcad_core::geom::Part>> },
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

/// How things are written to a file for printing.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Output {
    pub quality: Quality,
    /// At most about this many triangles in the whole file.
    pub triangles: Option<usize>,
    /// Width, depth and height of the printer, in millimetres.
    pub bed: [f32; 3],
    /// Walls below this are reported.
    pub thin: f32,
}

impl Default for Output {
    fn default() -> Self {
        Self { quality: Quality::Normal, triangles: None, bed: [256.0; 3], thin: 0.8 }
    }
}

/// What the print check found about one body.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Checked {
    pub id: BodyId,
    pub name: String,
    pub triangles: usize,
    pub size: [f32; 3],
    pub closed: bool,
    pub fits: bool,
    /// The share of the surface with walls that are too thin.
    pub thin: f32,
    #[serde(skip)]
    pub spots: Vec<Vec3>,
}

/// Lets the engine see how far the worker is, and stop it.
#[derive(Default)]
pub struct Control {
    pub stop: AtomicBool,
    pub at: AtomicU32,
    pub of: AtomicU32,
}

pub enum Done {
    Checked(Result<Vec<Checked>, String>),
    Brought { path: PathBuf, call: Option<u32>, result: Result<Brought, String> },
    /// Rebuilding was stopped by the user.
    Stopped { rev: u64 },
    Evaluated { rev: u64, result: Evaluated },
    Saved { path: PathBuf, what: Saving, result: Result<(), String> },
    Loaded { path: PathBuf, why: Loading, result: Result<Design, String> },
    Exported(Result<String, String>),
    Remeshed(Result<Arc<SculptMesh>, String>),
    Imported { path: PathBuf, picture: Option<Picture>, why: Importing, result: Result<Import, String> },
}

pub struct Brought {
    pub bytes: Vec<u8>,
    pub format: Format,
    pub names: Vec<String>,
    pub bounds: Aabb,
}

/// Starts the thread. Results are handed to `reply`.
pub fn start(reply: impl Fn(Done) + Clone + Send + 'static) -> (Sender<Job>, Arc<Control>) {
    let control = Arc::new(Control::default());
    let own = control.clone();
    let (tx, rx) = channel();
    std::thread::Builder::new().name("worker".into()).spawn(move || run(rx, reply, own)).expect("starting a thread");
    (tx, control)
}

fn run(jobs: Receiver<Job>, reply: impl Fn(Done) + Clone + Send + 'static, control: Arc<Control>) {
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
        control.stop.store(false, Relaxed);
        let stopped = || control.stop.load(Relaxed);
        match job {
            Job::Evaluate { rev, design } => {
                let result = {
                    let waiting = std::cell::RefCell::new(&mut waiting);
                    evaluator.run_until(&design, &|at, of| {
                        control.at.store(at as u32, Relaxed);
                        control.of.store(of as u32, Relaxed);
                        // A newer version makes this one pointless.
                        let mut waiting = waiting.borrow_mut();
                        waiting.extend(jobs.try_iter());
                        stopped() || waiting.iter().any(|j| matches!(j, Job::Evaluate { .. }))
                    })
                };
                control.of.store(0, Relaxed);
                match result {
                    Some(result) => reply(Done::Evaluated { rev, result }),
                    None if stopped() => reply(Done::Stopped { rev }),
                    None => {}
                }
            }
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
            Job::Export { path, design, only, open, output } => {
                let result = guard(|| {
                    let e = evaluator.run(&design);
                    export(&path, &design, &e, &only, open, &output, &stopped)
                });
                reply(Done::Exported(result));
            }
            Job::Check { design, only, output } => {
                let result = guard(|| {
                    let e = evaluator.run(&design);
                    check(&design, &e, &only, &output, &stopped)
                });
                reply(Done::Checked(result));
            }
            Job::Bring { path, call } => {
                let result = guard(|| {
                    let format = Format::of(&path).ok_or("EKCAD can bring in STL, OBJ, 3MF and STEP files.")?;
                    let bytes = ekcad_core::file::read_plain(&path, 4_000_000_000)?;
                    let (list, _) = bring::read(&bytes, format, 1.0)?;
                    let bounds = list.iter().map(|b| b.part.bounds).reduce(Aabb::union).ok_or("This file is empty.")?;
                    Ok(Brought { bytes, format, names: list.into_iter().map(|b| b.name).collect(), bounds })
                });
                reply(Done::Brought { path, call, result });
            }
            Job::Remesh { mesh, triangles, reduce: fewer, base } => reply(Done::Remeshed(guard(|| {
                if let Some(base) = &base
                    && let Some(keep) = &base.keep
                {
                    return Ok(Arc::new(ekcad_core::guard::renew(&base.trimesh()?, keep, triangles, Some(&mesh)).0));
                }
                let source = mesh.to_trimesh();
                if fewer {
                    let small = reduce(source, triangles, &stopped);
                    return if stopped() { Err(STOPPED.into()) } else { Ok(Arc::new(SculptMesh::new(small))) };
                }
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

pub const STOPPED: &str = "Stopped.";

fn chosen<'a>(design: &Design, e: &'a Evaluated, only: &[BodyId]) -> Result<Vec<&'a ekcad_core::eval::Body>, String> {
    let shown = |id| design.out(id).is_some_and(|o| !o.hidden);
    let wanted = |b: &&ekcad_core::eval::Body| if only.is_empty() { !b.used && !b.hole && shown(b.id) } else { only.contains(&b.id) };
    let list: Vec<_> = e.bodies.iter().filter(wanted).collect();
    if list.is_empty() { Err("There is nothing to export. Add a shape first.".into()) } else { Ok(list) }
}

struct Ready {
    id: BodyId,
    name: String,
    mesh: TriMesh,
    mended: bool,
}

/// The meshes as they go into the file.
fn meshes(design: &Design, list: &[&ekcad_core::eval::Body], output: &Output, stopped: &dyn Fn() -> bool) -> Result<Vec<Ready>, String> {
    let mut out: Vec<Ready> = Vec::new();
    for b in list {
        if stopped() {
            return Err(STOPPED.into());
        }
        let (mut mesh, mut mended) = (world_trimesh_at(&b.placed(), output.quality)?, false);
        if !mesh.is_watertight() {
            (mesh, _) = repair(&mesh);
            mended = true;
        }
        out.push(Ready { id: b.id, name: body_name(design, b.id), mesh, mended });
    }
    let total: usize = out.iter().map(|r| r.mesh.tris.len()).sum();
    if let Some(most) = output.triangles.filter(|m| *m < total) {
        for r in &mut out {
            let share = (r.mesh.tris.len() as f64 * most as f64 / total as f64) as usize;
            if r.mesh.is_watertight() {
                r.mesh = reduce_for_export(&r.mesh, share.max(100), stopped);
            }
        }
    }
    if stopped() { Err(STOPPED.into()) } else { Ok(out) }
}

/// Whether it fits on the bed as it stands, or turned by a quarter.
fn fits(size: Vec3, bed: [f32; 3]) -> bool {
    let [w, d, h] = bed.map(|v| v + 0.01);
    size.z <= h && (size.x <= w && size.y <= d || size.x <= d && size.y <= w)
}

fn check(design: &Design, e: &Evaluated, only: &[BodyId], output: &Output, stopped: &dyn Fn() -> bool) -> Result<Vec<Checked>, String> {
    let list = meshes(design, &chosen(design, e, only)?, output, stopped)?;
    let one = |r: Ready| {
        let size = r.mesh.bounds().size();
        let closed = r.mesh.is_watertight();
        let (thin, spots) = if closed { thin_walls(&r.mesh, output.thin) } else { (0.0, vec![]) };
        // A few places are only the sharp end of something.
        let thin = if thin < 0.002 { 0.0 } else { thin };
        let spots = if thin > 0.0 { spots } else { vec![] };
        Checked { id: r.id, name: r.name, triangles: r.mesh.tris.len(), size: size.into(), closed, fits: fits(size, output.bed), thin, spots }
    };
    let list = list.into_iter().map(one).collect();
    if stopped() { Err(STOPPED.into()) } else { Ok(list) }
}

fn export(path: &Path, design: &Design, e: &Evaluated, only: &[BodyId], open: bool, output: &Output, stopped: &dyn Fn() -> bool) -> Result<String, String> {
    let list = chosen(design, e, only)?;
    let kind = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let failed = |e: std::io::Error| format!("Could not save {}: {e}", path.display());
    let mut notes = String::new();
    if kind == "step" || kind == "stp" {
        let placed: Vec<_> = list.iter().map(|b| b.placed()).collect();
        let mut bytes = Vec::new();
        write_step(&placed, &design.filaments, &mut bytes)?;
        write_whole(path, |out| std::io::Write::write_all(out, &bytes)).map_err(failed)?;
    } else {
        let ready = meshes(design, &list, output, stopped)?;
        if let Some(r) = ready.iter().find(|r| !r.mesh.is_watertight()) {
            return Err(format!("Not exported: {} has open edges that could not be closed.", r.name));
        }
        let parts: Vec<Part> = ready.iter().map(|r| Part { name: &r.name, mesh: &r.mesh }).collect();
        let colors = &design.filaments;
        write_whole(path, |out| match kind.as_str() {
            "stl" => write_stl(&parts, out),
            "glb" => write_glb(&parts, colors, out),
            _ => write_3mf(&parts, colors, out),
        })
        .map_err(failed)?;
        if let Some(r) = ready.iter().find(|r| r.mended) {
            notes += &format!(" Open edges of {} were closed.", r.name);
        }
        if kind != "glb" {
            if let Some(r) = ready.iter().find(|r| !fits(r.mesh.bounds().size(), output.bed)) {
                let [w, d, h] = output.bed;
                notes += &format!(" {} is larger than the {w} x {d} x {h} mm print bed.", r.name);
            }
            let filaments = complete(colors);
            let mut used = [false; 256];
            ready.iter().flat_map(|r| &r.mesh.colors).for_each(|c| used[ekcad_core::color::nearest(*c) as usize] = true);
            let missing: Vec<&str> = filaments.iter().enumerate().filter(|(i, f)| used[*i] && !f.loaded).map(|(_, f)| f.name.as_str()).collect();
            if kind != "stl" && !missing.is_empty() {
                notes += &format!(" Not loaded in your printer: {}.", missing.join(", "));
            }
        }
    }
    if open {
        let ok = std::process::Command::new("open").args(["-a", "BambuStudio"]).arg(path).status();
        if !ok.is_ok_and(|s| s.success()) {
            return Err(format!("Saved to {}, but Bambu Studio could not be opened.", path.display()));
        }
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let count = if list.len() == 1 { "1 part".into() } else { format!("{} parts", list.len()) };
    Ok(format!("Saved {name} with {count}.{notes}"))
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
        Op::Shape { shape } if shape.kind == ekcad_core::shape::Kind::Text && !shape.text.is_empty() => format!("\"{}\"", shape.text.replace('\n', " ")),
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
        Op::Track { track } => track.slots.get(id.1 as usize).copied().flatten().map_or("Track".into(), |s| track.slot_name(s)),
        Op::Object { object } => object.piece_name(id.1 as usize, &design.parameters).into(),
        Op::Keys { keys } => keys.body_name(id.1),
        Op::Head { .. } => ekcad_core::heads::piece_name(id.1 as usize),
        Op::Case { .. } => ekcad_core::case::piece_name(id.1 as usize),
        Op::Blocks { blocks } => blocks.name.clone(),
        Op::Map { map } => format!("{}, {}", map.name, ekcad_core::maps::LAYERS.get(id.1 as usize).copied().unwrap_or("").to_lowercase()),
        Op::Pair { pair } => pair.name(id.1 as usize).into(),
        Op::Sculpt { input, .. } => format!("{} sculpt", body_name(design, *input)),
        Op::Import { name, .. } => if step.outs.len() > 1 { format!("{name} {}", id.1 + 1) } else { name.clone() },
        Op::Scad { script } => script.name.clone(),
        Op::ByColor { input, .. } | Op::Pieces { input } => format!("{} {}", body_name(design, *input), id.1 + 1),
        Op::Kept { .. } => "Earlier sculpt".into(),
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
