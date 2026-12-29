//! Turns areas of sketches into solids, and works on the edges and faces of
//! solids that already exist.

use crate::design::StepId;
use crate::geom::{Combine, EdgeRef, FaceRef, Geom, Part, Placed, Placement, combine};
use crate::outline::{Loops, Outline, RegionRef, Seg, chain, offset, segs};
use crate::kit::{Body as _, Fine};
use crate::sketch::{Id, Sketch};
use crate::solve::Freedom;
use cadrum::{Boundary, Edge, Frame, Solid};
use glam::{DVec2, DVec3};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::f64::consts::TAU;
use std::sync::Arc;

/// A finished sketch: solved, placed in the world, with its areas.
pub struct Drawing {
    pub sketch: Sketch,
    pub plane: Placement,
    pub outline: Arc<Outline>,
    pub freedom: Freedom,
    pub key: u64,
    /// How far what grows from here has to start inside the body, because the
    /// face it is on is made of triangles and not quite flat.
    pub sink: f64,
}

/// Areas of one sketch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub sketch: StepId,
    pub regions: Vec<RegionRef>,
}

/// What a feature does with its areas. Sizes are formulas.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Form {
    Extrude {
        profiles: Vec<Profile>,
        distance: String,
        /// How far it also goes the other way.
        back: String,
        taper: String,
        flip: bool,
        /// All the way through the body, whatever its size.
        through: bool,
        /// With `through`: to both sides of the sketch.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        both: bool,
    },
    Revolve {
        profiles: Vec<Profile>,
        /// A line of the same sketch.
        axis: Option<Id>,
        angle: String,
    },
    Sweep {
        profiles: Vec<Profile>,
        path: Option<StepId>,
        curves: Vec<Id>,
    },
    Loft {
        profiles: Vec<Profile>,
        smooth: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Join {
    New,
    Add,
    Cut,
    Intersect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Finish {
    Fillet,
    Chamfer,
}

impl Form {
    pub fn profiles(&self) -> &Vec<Profile> {
        match self {
            Self::Extrude { profiles, .. } | Self::Revolve { profiles, .. } | Self::Sweep { profiles, .. } | Self::Loft { profiles, .. } => profiles,
        }
    }
    pub fn profiles_mut(&mut self) -> &mut Vec<Profile> {
        match self {
            Self::Extrude { profiles, .. } | Self::Revolve { profiles, .. } | Self::Sweep { profiles, .. } | Self::Loft { profiles, .. } => profiles,
        }
    }
    pub fn formulas(&self) -> Vec<&String> {
        match self {
            Self::Extrude { distance, back, taper, through: false, .. } => vec![distance, back, taper],
            Self::Extrude { taper, .. } => vec![taper],
            Self::Revolve { angle, .. } => vec![angle],
            _ => vec![],
        }
    }
}

type Drawings = HashMap<StepId, Arc<Drawing>>;

/// More cells than this are made of triangles. The kernel would take too long.
pub const EXACT: usize = 150;
pub const MANY: &str = "With this many cells the result is a mesh, so its edges cannot be rounded later.";

/// What a feature adds or cuts away.
pub enum Tool {
    Exact(Vec<Solid>),
    /// Each area as flat outlines, its place, and from where to where it goes.
    Fine(Vec<(crate::planar::Loops, Placement, [f64; 2])>),
}

impl Tool {
    pub fn part(self, color: u8, faces: &[(FaceRef, u8)]) -> Result<Part, String> {
        match self {
            Self::Exact(s) => Part::solid(s, Some(color), faces),
            Self::Fine(all) => {
                let one = |(l, at, z): &(crate::planar::Loops, Placement, [f64; 2])| Fine::prism(l, &at.matrix(), *z, color);
                let mut made = all.iter().map(one).collect::<Result<Vec<_>, _>>()?.into_iter();
                let first = made.next().ok_or("The result has no volume.")?;
                made.try_fold(first, |a, b| a.add(&b))?.part()
            }
        }
    }
}

fn trouble(what: &str) -> impl Fn(cadrum::Error) -> String {
    let what = what.to_string();
    move |e| format!("{what} {e}")
}

/// The kernel's version of a piece, placed in space.
fn edge(g: &Seg, at: &Placement) -> Result<Edge, String> {
    let p = |v: DVec2| at.point(DVec3::new(v.x, v.y, 0.0));
    let made = match g {
        Seg::Line { a, b } => Edge::line(p(*a), p(*b)),
        Seg::Arc { center, radius, sweep, .. } if sweep.abs() > TAU - 1e-6 => {
            Edge::circle(*radius, at.rot * DVec3::Z).map(|e| e.translate(p(*center)))
        }
        Seg::Arc { a, b, .. } => Edge::arc_3pts(p(*a), p(g.point(0.5)), p(*b)),
        Seg::Path(l) if l[0].distance(l[l.len() - 1]) < 1e-9 => {
            Edge::bspline(&l[1..].iter().map(|v| p(*v)).collect::<Vec<_>>(), Boundary::Periodic)
        }
        Seg::Path(l) => Edge::bspline(&l.iter().map(|v| p(*v)).collect::<Vec<_>>(), Boundary::NotAKnot),
    };
    made.map_err(trouble("The outline could not be used."))
}

fn edges(l: &[Seg], at: &Placement) -> Result<Vec<Edge>, String> {
    l.iter().map(|g| edge(g, at)).collect()
}

fn minus(a: Solid, holes: Vec<Solid>) -> Result<Solid, String> {
    holes.into_iter().try_fold(a, |a, h| (&a - &h).build().map_err(trouble("A hole could not be cut.")))
}

/// Areas of a profile as outlines, in the coordinates of their sketch.
pub(crate) fn loops(p: &Profile, drawing: &Drawing) -> Result<Vec<Loops>, String> {
    let mut found = Vec::new();
    for r in &p.regions {
        let now = drawing.outline.find(r);
        if now.is_empty() {
            return Err("An area this step uses is no longer closed. Edit the sketch or pick the area again.".into());
        }
        found.extend(now);
    }
    found.sort();
    found.dedup();
    Ok(drawing.outline.loops(&found))
}

/// The solid of a feature, in the coordinates of its first sketch.
/// `reach` is how far "all the way" is.
pub fn build(form: &Form, join: Join, values: &[f64], d: &Drawings, reach: f64, exact: bool) -> Result<Tool, String> {
    let profiles = form.profiles();
    if profiles.iter().all(|p| p.regions.is_empty()) {
        return Err("Pick a closed area of a sketch.".into());
    }
    let home = d.get(&profiles[0].sketch).ok_or("The sketch this step needs is missing or turned off.")?.plane.inverse();
    let frame = |s: StepId| d.get(&s).map(|d| home.then(&d.plane)).ok_or("The sketch this step needs is missing or turned off.".to_string());
    let loops = |p: &Profile, d: &Drawings| loops(p, d.get(&p.sketch).ok_or("The sketch this step needs is missing or turned off.")?);
    // Patterns become triangles if they have many cells or change a mesh.
    let most = profiles.iter().filter_map(|p| d.get(&p.sketch)?.outline.cells()).max();
    let fine = most.is_some_and(|n| n > EXACT || !exact);
    if most.is_some_and(|n| n > EXACT) && !matches!(form, Form::Extrude { .. }) {
        return Err(format!("A pattern with more than {EXACT} cells can only be extruded."));
    }
    let mut flat = Vec::new();
    let mut out = Vec::new();
    match form {
        Form::Extrude { flip, through, both, .. } => {
            let (front, back, taper) = if *through { (reach, if *both { reach } else { 0.0 }, values[0]) } else { (values[0], values[1], values[2]) };
            if back < 0.0 || front + back <= 0.0 && !(front < 0.0 && back == 0.0) {
                return Err("The distance must not be 0.".into());
            }
            if front.abs() > 10_000.0 || back > 10_000.0 {
                return Err("The distance is too large. The limit is 10,000 mm.".into());
            }
            if taper.abs() > 80.0 {
                return Err("The taper must be between -80° and 80°.".into());
            }
            let way = if *flip { -1.0 } else { 1.0 };
            let outward = *flip == (front < 0.0);
            let overlaps = join == Join::Add && outward || join == Join::Cut && !outward;
            if fine && taper != 0.0 {
                return Err("A taper is not possible with a pattern on a mesh or with this many cells.".into());
            }
            for p in profiles {
                let at = frame(p.sketch)?;
                let sink = d.get(&p.sketch).map_or(0.0, |d| d.sink).max(if fine { 0.002 } else { 0.0 });
                let back = if overlaps && sink > back { sink * if front < 0.0 { -1.0 } else { 1.0 } } else { back };
                if fine {
                    let lines = loops(p, d)?.iter().flat_map(|l| std::iter::once(&l.outer).chain(&l.holes).map(|l| crate::voronoi::fine(l)).collect::<Vec<_>>()).collect();
                    let z = [-back * way, front * way];
                    flat.push((lines, at, [z[0].min(z[1]), z[0].max(z[1])]));
                    continue;
                }
                for l in loops(p, d)? {
                    let up = at.rot * DVec3::Z * way;
                    if taper == 0.0 {
                        let mut all = edges(&l.outer, &at)?;
                        for h in &l.holes {
                            all.extend(edges(h, &at)?);
                        }
                        let solid = Solid::extrude(&all, up * (front + back)).map_err(trouble("The area could not be extruded."))?;
                        out.push(solid.translate(up * -back));
                    } else {
                        let mut halves = Vec::new();
                        for h in [front, -back].into_iter().filter(|h| *h != 0.0) {
                            halves.push(tapered(&l, &at, up * h, h.abs() * taper.to_radians().tan())?);
                        }
                        let one = halves.pop().unwrap();
                        out.push(match halves.pop() {
                            Some(two) => (&one + &two).build().map_err(trouble("The two sides could not be joined."))?,
                            None => one,
                        });
                    }
                }
            }
        }
        Form::Revolve { axis, .. } => {
            let axis = axis.ok_or("Pick a line to turn around.")?;
            let angle = values[0];
            if angle == 0.0 || angle.abs() > 360.0 {
                return Err("The angle must be up to 360°, and not 0°.".into());
            }
            for p in profiles {
                let at = frame(p.sketch)?;
                let s = &d[&p.sketch].sketch;
                let ends = s.curves.get(axis).and_then(|_| s.ends(axis));
                let (a, b) = ends.map(|(a, b)| (s.at(a), s.at(b))).ok_or("The line to turn around is gone. Pick another one.")?;
                let way = (b - a).normalize_or(DVec2::X);
                for l in loops(p, d)? {
                    let sides: Vec<f64> = l.outer.iter().flat_map(|g| g.flat()).map(|q| way.perp_dot(q - a)).collect();
                    if sides.iter().any(|s| *s > 1e-4) && sides.iter().any(|s| *s < -1e-4) {
                        return Err("The area lies on both sides of the line it turns around.".into());
                    }
                    let mut all = edges(&l.outer, &at)?;
                    for h in &l.holes {
                        all.extend(edges(h, &at)?);
                    }
                    let (o, w) = (at.point(DVec3::new(a.x, a.y, 0.0)), at.rot * DVec3::new(way.x, way.y, 0.0));
                    out.push(Solid::revolve(&all, o, w, angle.to_radians()).map_err(trouble("The area could not be turned."))?);
                }
            }
        }
        Form::Sweep { path, curves, .. } => {
            let path = path.filter(|_| !curves.is_empty()).ok_or("Pick the lines to follow.")?;
            let at = frame(path)?;
            let s = &d[&path].sketch;
            if curves.iter().any(|c| s.curves.get(*c).is_none()) {
                return Err("Part of the path is gone. Pick the path again.".into());
            }
            let pieces = curves.iter().flat_map(|c| segs(s, *c).into_iter().map(|g| (*c, g))).collect();
            let ordered = chain(pieces).ok_or("The path must be one connected line.")?;
            let mut spine: Vec<Seg> = ordered.into_iter().map(|p| p.1).collect();
            for w in spine.windows(2) {
                let (a, b) = (w[0].reversed(), &w[1]);
                let turn = |g: &Seg| (g.point(1e-4) - g.start()).normalize_or_zero();
                if turn(&a).dot(turn(b)) > -0.999 {
                    return Err("The path has a sharp corner. Round it with a fillet in the sketch.".into());
                }
            }
            // Start at the end where the area is.
            let first = frame(profiles[0].sketch)?;
            let r = profiles.iter().find_map(|p| p.regions.first()).unwrap();
            let near = first.point(DVec3::new(r.point.x, r.point.y, 0.0));
            let end = |v: DVec2| at.point(DVec3::new(v.x, v.y, 0.0)).distance(near);
            if end(spine[spine.len() - 1].end()) < end(spine[0].start()) {
                spine = spine.iter().rev().map(|g| g.reversed()).collect();
            }
            let up = at.rot * DVec3::Z;
            let along = spine[0].point(1e-4) - spine[0].start();
            let along = at.rot * DVec3::new(along.x, along.y, 0.0).normalize_or(DVec3::X);
            let spine = edges(&spine, &at)?;
            for p in profiles {
                let place = frame(p.sketch)?;
                if along.dot(place.rot * DVec3::Z).abs() < 0.1 {
                    return Err("The path must lead away from the area, not run along it.".into());
                }
                for l in loops(p, d)? {
                    let sweep = |g: &[Seg]| Solid::sweep(&edges(g, &place)?, &spine, Frame::Up(up)).map_err(trouble("The area could not follow the path."));
                    let holes = l.holes.iter().map(|h| sweep(h)).collect::<Result<Vec<_>, _>>()?;
                    out.push(minus(sweep(&l.outer)?, holes)?);
                }
            }
        }
        Form::Loft { smooth, .. } => {
            let mut rings = Vec::new();
            for p in profiles.iter().filter(|p| !p.regions.is_empty()) {
                let l = loops(p, d)?;
                let [one] = &l[..] else { return Err("Pick areas that form one shape in each sketch.".into()) };
                rings.push((frame(p.sketch)?, one.clone()));
            }
            if rings.len() < 2 {
                return Err("Pick areas in two or more sketches.".into());
            }
            let count = rings[0].1.holes.len();
            if rings.iter().any(|r| r.1.holes.len() != count) {
                return Err("Every area needs the same number of holes.".into());
            }
            let skin = |pick: &dyn Fn(&Loops) -> Vec<Seg>| -> Result<Solid, String> {
                let list = rings.iter().map(|(at, l)| edges(&pick(l), at)).collect::<Result<Vec<_>, _>>()?;
                Solid::loft(&list, !smooth).map_err(trouble("These areas could not be connected."))
            };
            let holes = (0..count).map(|i| skin(&|l| l.holes[i].clone())).collect::<Result<Vec<_>, _>>()?;
            out.push(minus(skin(&|l| l.outer.clone())?, holes)?);
        }
    }
    if !flat.is_empty() {
        return Ok(Tool::Fine(flat));
    }
    if out.is_empty() || out.iter().any(|s| !s.volume().is_finite() || s.volume().abs() < 1e-9) {
        return Err("The result has no volume.".into());
    }
    Ok(Tool::Exact(out))
}

/// Walls that lean outward by `grow` over the given height.
fn tapered(l: &Loops, at: &Placement, up: DVec3, grow: f64) -> Result<Solid, String> {
    let skin = |ring: &[Seg]| -> Result<Solid, String> {
        let top = offset(ring, -grow, true).map_err(|_| "The taper is too steep for this height.")?;
        let top = edges(&top, &Placement { pos: at.pos + up, ..*at })?;
        Solid::loft(&[edges(ring, at)?, top], true).map_err(trouble("The tapered walls could not be built."))
    };
    minus(skin(&l.outer)?, l.holes.iter().map(|h| skin(h)).collect::<Result<_, _>>()?)
}

/// Joins a new solid with a body. The result is in the body's own coordinates.
pub fn join(kind: Join, body: &Placed, tool: Tool, plane: &Placement) -> Result<(Part, Option<String>), String> {
    let part = tool.part(body.part.main_color(), &[])?;
    let tool = Placed { part: Arc::new(part), place: body.place.inverse().then(plane) };
    let body = Placed { part: body.part.clone(), place: Placement::default() };
    let before = body.part.volume();
    let kind_of = match kind {
        Join::Add => Combine::Group,
        Join::Cut => Combine::Subtract,
        _ => Combine::Intersect,
    };
    let missed = match kind {
        Join::Intersect => "The shapes do not overlap, so nothing would be left.",
        _ => "This cut would remove the whole body.",
    };
    let part = combine(kind_of, &[(body, false), (tool, false)]).map_err(|e| if e == "Nothing is left." { missed.into() } else { e })?;
    let same = (part.volume() - before).abs() < before.abs() * 1e-7;
    let note = (same && kind != Join::Intersect).then(|| "This step does not change the body. Check its direction.".to_string());
    Ok((part, note))
}

/// Rounds or bevels edges.
pub fn finish(kind: Finish, body: &Placed, marks: &[EdgeRef], size: f64) -> Result<Part, String> {
    let Geom::Solid(solids) = &body.part.geom else { return Err("Only solid bodies have edges to round.".into()) };
    if marks.is_empty() {
        return Err("Pick one or more edges.".into());
    }
    if size <= 0.0 {
        return Err("The size must be more than 0.".into());
    }
    let mut chosen: Vec<usize> = marks.iter().filter_map(|m| m.find(&body.part.edges)).collect();
    chosen.sort();
    chosen.dedup();
    let color = body.part.main_color();
    let mut first = 0;
    let mut out = Vec::new();
    // A copy, so that nobody waits for these solids meanwhile.
    let solids = solids.lock().unwrap().clone();
    for s in solids.iter() {
        let count = s.iter_edge().count();
        let list: Vec<&Edge> = s.iter_edge().enumerate().filter(|(i, _)| chosen.contains(&(i + first))).map(|e| e.1).collect();
        first += count;
        if list.is_empty() {
            out.push(s.clone());
            continue;
        }
        let size = size / body.place.scale;
        let made = match kind {
            Finish::Fillet => s.fillet_edges(size, list),
            Finish::Chamfer => s.chamfer_edges(size, list),
        };
        let made = made.ok().filter(|m| m.volume().is_finite() && m.volume() > 0.0);
        out.push(made.ok_or("This size does not fit these edges. Try a smaller one.")?);
    }
    Part::solid_with(out, color)
}

/// Hollows a body out, leaving the picked faces open.
pub fn shell(body: &Placed, marks: &[FaceRef], thickness: f64) -> Result<Part, String> {
    let Geom::Solid(solids) = &body.part.geom else { return Err("Only solid bodies can be hollowed out.".into()) };
    if marks.is_empty() {
        return Err("Pick one or more faces to leave open.".into());
    }
    if thickness <= 0.0 {
        return Err("The wall must be thicker than 0.".into());
    }
    let chosen: Vec<usize> = marks.iter().filter_map(|m| m.find(&body.part.faces)).collect();
    let color = body.part.main_color();
    let mut first = 0;
    let mut out = Vec::new();
    // A copy, so that nobody waits for these solids meanwhile.
    let solids = solids.lock().unwrap().clone();
    for s in solids.iter() {
        let count = s.iter_face().count();
        let list: Vec<_> = s.iter_face().enumerate().filter(|(i, _)| chosen.contains(&(i + first))).map(|e| e.1).collect();
        first += count;
        if list.is_empty() {
            out.push(s.clone());
            continue;
        }
        let made = s.shell(-thickness / body.place.scale, list).ok().filter(|m| m.volume().is_finite() && m.volume() > 0.0 && m.volume() < s.volume());
        out.push(made.ok_or("These walls do not fit. Try a thinner wall.")?);
    }
    Part::solid_with(out, color)
}
