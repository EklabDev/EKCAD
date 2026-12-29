//! The design: an ordered timeline of steps. Each step makes one or two bodies,
//! possibly from bodies made earlier. Everything else is worked out from this.

use crate::voronoi::{Cells, Source as Pattern};
use crate::bring::Format;
use crate::case::Case;
use crate::heads::Head;
use crate::maps::Map;
use crate::color::Filament;
use crate::feature::{Finish, Form, Join};
use crate::formula::{Names, check_name, rename};
use crate::geom::{Combine, Cut, EdgeRef, FaceRef, Placement};
use crate::mesh::SculptMesh;
use crate::scad::Script;
use crate::shape::Shape;
use crate::mechanism::Mechanism;
use crate::keyset::{KeySet, STEMS};
use crate::object::Object;
use crate::pairs::Pair;
use crate::track::Track;
use crate::sign::{Sign, Source};
use crate::sketch::{Id, Sketch};
use glam::DVec3;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub type StepId = u32;

/// A body: which step made it, and which of that step's results it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BodyId(pub StepId, pub u8);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Op {
    Shape { shape: Shape },
    /// Made from settings that its maker describes.
    Object { object: Object },
    /// Keycaps, one body for each key.
    Keys { keys: KeySet },
    Case { case: Case },
    /// A head to wear.
    Head { head: Head },
    /// A place on the map, whose data is kept with the design.
    Map { map: Map },
    Blocks { blocks: crate::blocks::Blocks },
    Combine { kind: Combine, inputs: Vec<BodyId> },
    Split { input: BodyId, cut: Cut },
    Sculpt {
        input: BodyId,
        triangles: usize,
        /// Goes up with every sculpting session, so later steps notice.
        revision: u64,
        /// Fingerprint of the original the sculpting was made on.
        source: u64,
        /// Do not remesh when the original changes.
        #[serde(default)]
        paused: bool,
    },
    /// A flat drawing. It makes no body, so it has no outs.
    Sketch { name: String, hidden: bool, on: On, sketch: Sketch },
    /// Cells with bars between them, on a face or in areas of a sketch. It is a
    /// drawing too, so it makes no body.
    Voronoi { name: String, hidden: bool, source: Option<Pattern>, cells: Cells },
    /// Makes a solid from sketches, on its own or joined with a body.
    Feature { form: Form, join: Join, target: Option<BodyId> },
    /// Rounds or bevels edges.
    Edges { kind: Finish, input: BodyId, edges: Vec<EdgeRef>, size: String },
    /// Hollows a body out, leaving some faces open.
    Shell { input: BodyId, faces: Vec<FaceRef>, thickness: String },
    /// A plane to draw on, mirror across or line things up with. It makes no body.
    Plane { name: String, hidden: bool, plane: WorkPlane },
    /// Scales each axis of a body by its own factor, in the body's own
    /// coordinates: `by * p + shift`.
    Stretch { input: BodyId, by: DVec3, shift: DVec3 },
    /// Repeats a body. The first result is the body itself.
    Copies {
        input: BodyId,
        how: Copies,
        /// Keep everything as one body.
        join: bool,
    },
    /// Artwork on a base plate. Inlay pieces are a second result.
    Sign { sign: Sign },
    /// A linkage or gear train, shown in its starting position.
    Mechanism { mechanism: Mechanism },
    /// Two gears on shafts that are not parallel.
    Pair { pair: Pair },
    /// Track for toys and models, with its supports.
    Track { track: Track },
    /// Shapes from a file, which is kept with the design.
    Import { name: String, format: Format, scale: f64, stamp: u64 },
    /// What a SCAD file makes. Its files and the result are kept with the design.
    Scad { script: Script },
    /// A sculpt as it was once, on its own.
    Kept { stamp: u64 },
    /// One body for every colour. Painted areas become as thick as `depth`.
    ByColor { input: BodyId, depth: f64, colors: Vec<u8> },
    /// One body for every piece that does not hang together with the others.
    Pieces { input: BodyId },
}

/// A plane made from another one: turned around a line first, then moved
/// straight out by `offset`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkPlane {
    pub on: On,
    pub offset: String,
    pub angle: String,
    pub hinge: Hinge,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Hinge {
    /// The plane's own x or y axis.
    X,
    Y,
    /// A straight edge. The plane then goes through that edge.
    Edge(Side),
}

/// An edge of a body.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Side {
    pub body: BodyId,
    pub edge: EdgeRef,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Copies {
    /// One copy on the other side of a plane.
    Mirror { on: On, offset: String },
    /// Copies around the plane's upright line through (x, y), or around an edge.
    Circle { on: On, x: String, y: String, edge: Option<Side>, count: String, angle: String },
    /// Copies in rows along the plane's x and y.
    Row { on: On, count: String, gap: String, count2: String, gap2: String },
    /// Copies along lines of a sketch, evenly spread. `turn` makes them follow its bends.
    Path { on: On, sketch: Option<StepId>, curves: Vec<Id>, count: String, turn: bool },
}

impl Copies {
    pub fn on(&self) -> &On {
        match self {
            Copies::Mirror { on, .. } | Copies::Circle { on, .. } | Copies::Row { on, .. } | Copies::Path { on, .. } => on,
        }
    }
    pub fn on_mut(&mut self) -> &mut On {
        match self {
            Copies::Mirror { on, .. } | Copies::Circle { on, .. } | Copies::Row { on, .. } | Copies::Path { on, .. } => on,
        }
    }
    fn formulas_mut(&mut self) -> Vec<&mut String> {
        match self {
            Copies::Mirror { offset, .. } => vec![offset],
            Copies::Circle { x, y, count, angle, .. } => vec![x, y, count, angle],
            Copies::Row { count, gap, count2, gap2, .. } => vec![count, gap, count2, gap2],
            Copies::Path { count, .. } => vec![count],
        }
    }
    fn formulas(&self) -> Vec<&String> {
        match self {
            Copies::Mirror { offset, .. } => vec![offset],
            Copies::Circle { x, y, count, angle, .. } => vec![x, y, count, angle],
            Copies::Row { count, gap, count2, gap2, .. } => vec![count, gap, count2, gap2],
            Copies::Path { count, .. } => vec![count],
        }
    }
    /// How many bodies there are in the end, given the values of the formulas.
    pub fn count(&self, v: &[f64]) -> Result<usize, String> {
        let whole = |n: f64, least: f64| {
            if n.round() < least || !n.is_finite() {
                return Err(format!("There must be at least {least} of them."));
            }
            Ok(n.round().min(1e4) as usize)
        };
        let n = match self {
            Copies::Mirror { .. } => 2,
            Copies::Circle { .. } => whole(v[2], 2.0)?,
            Copies::Path { .. } => whole(v[0], 2.0)?,
            Copies::Row { .. } => whole(v[0], 1.0)? * whole(v[2], 1.0)?,
        };
        if n > MOST_COPIES { Err(format!("That is more than {MOST_COPIES} copies.")) } else { Ok(n) }
    }
}

pub const MOST_COPIES: usize = 100;

/// What a sketch is drawn on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum On {
    Plane(Placement),
    Face {
        body: BodyId,
        face: FaceRef,
        /// Which way is right, in the body's own coordinates.
        right: DVec3,
        /// Where it was when it was drawn, in case the face goes away.
        last: Placement,
    },
    /// A plane from the timeline.
    Work { plane: StepId, last: Placement },
}

impl On {
    fn refs(&mut self) -> (Option<&mut BodyId>, Option<&mut StepId>) {
        match self {
            On::Plane(_) => (None, None),
            On::Face { body, .. } => (Some(body), None),
            On::Work { plane, .. } => (None, Some(plane)),
        }
    }
    /// Stays where it is when the step it refers to goes away.
    fn forget(&mut self, id: StepId) {
        match self {
            On::Face { body: BodyId(step, _), last, .. } | On::Work { plane: step, last } if *step == id => *self = On::Plane(*last),
            _ => {}
        }
    }
}

impl Op {
    /// Every body and every sketch this step refers to.
    fn refs(&mut self) -> (Vec<&mut BodyId>, Vec<&mut StepId>) {
        match self {
            Op::Shape { .. } | Op::Object { .. } | Op::Keys { .. } => (vec![], vec![]),
            Op::Combine { inputs, .. } => (inputs.iter_mut().collect(), vec![]),
            Op::Split { input, .. }
            | Op::Sculpt { input, .. }
            | Op::ByColor { input, .. }
            | Op::Pieces { input }
            | Op::Edges { input, .. }
            | Op::Shell { input, .. }
            | Op::Stretch { input, .. } => (vec![input], vec![]),
            Op::Plane { plane, .. } => {
                let (body, step) = plane.on.refs();
                let edge = if let Hinge::Edge(s) = &mut plane.hinge { Some(&mut s.body) } else { None };
                (body.into_iter().chain(edge).collect(), step.into_iter().collect())
            }
            Op::Copies { input, how: Copies::Path { sketch, .. }, .. } => (vec![input], sketch.iter_mut().collect()),
            Op::Copies { input, how, .. } => {
                let (on, edge) = match how {
                    Copies::Circle { on, edge, .. } => (on, edge.as_mut().map(|s| &mut s.body)),
                    how => (how.on_mut(), None),
                };
                let (body, step) = on.refs();
                ([input].into_iter().chain(body).chain(edge).collect(), step.into_iter().collect())
            }
            Op::Voronoi { source, .. } => match source {
                Some(Pattern::Face { body, .. }) => (vec![body], vec![]),
                Some(Pattern::Areas { of }) => (vec![], vec![&mut of.sketch]),
                Some(Pattern::Kept { .. }) | None => (vec![], vec![]),
            },
            Op::Sketch { on, sketch, .. } => {
                let mut bodies: Vec<_> = sketch.follows.0.iter_mut().map(|f| &mut f.1.body).collect();
                let (body, step) = on.refs();
                bodies.extend(body);
                (bodies, step.into_iter().collect())
            }
            Op::Mechanism { .. } | Op::Head { .. } | Op::Map { .. } | Op::Blocks { .. } | Op::Pair { .. } | Op::Import { .. } | Op::Scad { .. } | Op::Kept { .. } => (vec![], vec![]),
            Op::Case { case } => (vec![], [&mut case.outline, &mut case.caps].into_iter().flatten().collect()),
            Op::Track { track } => (vec![], [&mut track.profile, &mut track.tab].into_iter().flatten().collect()),
            Op::Sign { sign } => (vec![], sign.art.iter_mut().filter_map(|a| a.source.sketch()).collect()),
            Op::Feature { form, target, .. } => {
                let (profiles, path) = match form {
                    Form::Sweep { profiles, path, .. } => (profiles, path.as_mut()),
                    other => (other.profiles_mut(), None),
                };
                let sketches = profiles.iter_mut().map(|p| &mut p.sketch).chain(path).collect();
                (target.iter_mut().collect(), sketches)
            }
        }
    }

    /// The body that goes on under this step's name if the step is turned off.
    pub fn passes(&self) -> Option<BodyId> {
        match self {
            Op::Feature { join, target, .. } if *join != Join::New => *target,
            Op::Edges { input, .. } | Op::Shell { input, .. } | Op::Stretch { input, .. } | Op::Copies { input, .. } => Some(*input),
            _ => None,
        }
    }

    /// The settings of an object, or those of a whole set of keys.
    pub fn object(&self) -> Option<&Object> {
        match self {
            Op::Object { object } | Op::Keys { keys: KeySet { style: object, .. } } | Op::Case { case: Case { style: object, .. } } | Op::Head { head: Head { style: object, .. } } | Op::Map { map: Map { style: object, .. } } => Some(object),
            _ => None,
        }
    }
    pub fn object_mut(&mut self) -> Option<&mut Object> {
        match self {
            Op::Object { object } | Op::Keys { keys: KeySet { style: object, .. } } | Op::Case { case: Case { style: object, .. } } | Op::Head { head: Head { style: object, .. } } | Op::Map { map: Map { style: object, .. } } => Some(object),
            _ => None,
        }
    }

    pub fn formulas(&self) -> Vec<&String> {
        match self {
            Op::Feature { form, .. } => form.formulas(),
            Op::Voronoi { cells, .. } => cells.formulas(),
            Op::Edges { size, .. } => vec![size],
            Op::Shell { thickness, .. } => vec![thickness],
            Op::Plane { plane, .. } => vec![&plane.offset, &plane.angle],
            Op::Copies { how, .. } => how.formulas(),
            Op::Object { object } | Op::Keys { keys: KeySet { style: object, .. } } | Op::Case { case: Case { style: object, .. } } | Op::Head { head: Head { style: object, .. } } | Op::Map { map: Map { style: object, .. } } => object.formulas(),
            _ => vec![],
        }
    }

    fn formulas_mut(&mut self) -> Vec<&mut String> {
        match self {
            Op::Sketch { sketch, .. } => sketch.rules.0.iter_mut().filter_map(|r| Some(&mut r.1.size.as_mut()?.formula)).collect(),
            Op::Feature { form: Form::Extrude { distance, back, taper, .. }, .. } => vec![distance, back, taper],
            Op::Feature { form: Form::Revolve { angle, .. }, .. } => vec![angle],
            Op::Voronoi { cells, .. } => cells.formulas_mut(),
            Op::Edges { size, .. } => vec![size],
            Op::Shell { thickness, .. } => vec![thickness],
            Op::Plane { plane, .. } => vec![&mut plane.offset, &mut plane.angle],
            Op::Copies { how, .. } => how.formulas_mut(),
            Op::Object { object } | Op::Keys { keys: KeySet { style: object, .. } } | Op::Case { case: Case { style: object, .. } } | Op::Head { head: Head { style: object, .. } } | Op::Map { map: Map { style: object, .. } } => object.formulas_mut(),
            _ => vec![],
        }
    }

    /// The plane this step is on, if it has one.
    pub fn on(&self) -> Option<&On> {
        match self {
            Op::Sketch { on, .. } => Some(on),
            Op::Plane { plane, .. } => Some(&plane.on),
            Op::Copies { how, .. } => Some(how.on()),
            _ => None,
        }
    }
    pub fn on_mut(&mut self) -> Option<&mut On> {
        match self {
            Op::Sketch { on, .. } => Some(on),
            Op::Plane { plane, .. } => Some(&mut plane.on),
            Op::Copies { how, .. } => Some(how.on_mut()),
            _ => None,
        }
    }
}

/// Tells one file or sculpt from another.
pub fn stamp(bytes: &[u8]) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

/// Settings of one body a step makes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Out {
    pub name: String,
    pub place: Placement,
    pub hole: bool,
    pub hidden: bool,
    pub locked: bool,
    /// Deleted, while the step's other body lives on.
    pub removed: bool,
    /// One colour for the whole body. None keeps the colours it was made from.
    pub color: Option<u8>,
    pub faces: Vec<(FaceRef, u8)>,
}

impl Default for Out {
    fn default() -> Self {
        Self {
            name: String::new(),
            place: Placement::default(),
            hole: false,
            hidden: false,
            locked: false,
            removed: false,
            color: None,
            faces: vec![],
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Step {
    pub id: StepId,
    pub suppressed: bool,
    pub op: Op,
    pub outs: Vec<Out>,
    /// Sculpting is large, so it is saved beside the design instead of in it.
    #[serde(skip)]
    pub layer: Option<Layer>,
    /// The sculpt from before the original last changed.
    #[serde(skip)]
    pub before: Option<Layer>,
    /// The file that was imported, or the result of a SCAD file.
    #[serde(skip)]
    pub file: Option<FileBytes>,
    /// The files of a script, in the order of its list.
    #[serde(skip)]
    pub kept: Vec<FileBytes>,
}

#[derive(Clone)]
pub struct FileBytes(pub Arc<Vec<u8>>);
impl std::fmt::Debug for FileBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "File({} bytes)", self.0.len())
    }
}

#[derive(Clone)]
pub struct Layer(pub Arc<SculptMesh>);
impl std::fmt::Debug for Layer {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Layer({} triangles)", self.0.tris.len())
    }
}

impl Step {
    /// The script of a step that has one.
    pub fn script(&self) -> Option<&Script> {
        if let Op::Scad { script } = &self.op { Some(script) } else { None }
    }
    pub fn script_mut(&mut self) -> Option<&mut Script> {
        if let Op::Scad { script } = &mut self.op { Some(script) } else { None }
    }
    /// Puts files in the place of all the script had.
    pub fn keep_files(&mut self, files: Vec<(String, FileBytes)>) {
        let Some(script) = self.script_mut() else { return };
        script.files = files.iter().map(|(path, b)| crate::scad::Kept { path: path.clone(), stamp: stamp(&b.0) }).collect();
        self.kept = files.into_iter().map(|f| f.1).collect();
    }
    /// The files of the script with their names.
    pub fn kept_files(&self) -> impl Iterator<Item = (&str, &FileBytes)> {
        self.script().into_iter().flat_map(|s| &s.files).map(|f| f.path.as_str()).zip(&self.kept)
    }

    /// Bodies this step uses up.
    pub fn inputs(&self) -> Vec<BodyId> {
        match &self.op {
            Op::Shape { .. } | Op::Object { .. } | Op::Keys { .. } | Op::Case { .. } | Op::Head { .. } | Op::Map { .. } | Op::Blocks { .. } | Op::Sketch { .. } | Op::Voronoi { .. } | Op::Plane { .. } | Op::Sign { .. } | Op::Mechanism { .. } | Op::Pair { .. } | Op::Track { .. } | Op::Import { .. } | Op::Scad { .. } | Op::Kept { .. } => vec![],
            Op::Combine { inputs, .. } => inputs.clone(),
            Op::Split { input, .. } | Op::Sculpt { input, .. } | Op::ByColor { input, .. } | Op::Pieces { input } => vec![*input],
            op => op.passes().into_iter().collect(),
        }
    }

    /// Steps that must come before this one.
    pub fn needs(&self) -> HashSet<StepId> {
        let mut op = self.op.clone();
        let (bodies, sketches) = op.refs();
        bodies.into_iter().map(|b| b.0).chain(sketches.into_iter().map(|s| *s)).collect()
    }

    /// Whether anything comes out of this step. A step that is turned off may
    /// still hand on the body it would have changed.
    pub fn alive(&self) -> bool {
        !self.suppressed || self.op.passes().is_some()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Design {
    pub next: StepId,
    pub steps: Vec<Step>,
    /// Only this many steps are active. None means all of them.
    pub rollback: Option<usize>,
    /// Named numbers that formulas can use.
    #[serde(default)]
    pub parameters: Names,
    /// What the numbers of the palette stand for. Empty means the usual colours.
    #[serde(default)]
    pub filaments: Vec<Filament>,
}

impl Design {
    pub fn step(&self, id: StepId) -> Option<&Step> {
        self.steps.iter().find(|s| s.id == id)
    }
    pub fn step_mut(&mut self, id: StepId) -> Option<&mut Step> {
        self.steps.iter_mut().find(|s| s.id == id)
    }
    pub fn out(&self, id: BodyId) -> Option<&Out> {
        self.step(id.0)?.outs.get(id.1 as usize)
    }
    pub fn out_mut(&mut self, id: BodyId) -> Option<&mut Out> {
        self.step_mut(id.0)?.outs.get_mut(id.1 as usize)
    }
    pub fn active(&self) -> &[Step] {
        &self.steps[..self.rollback.unwrap_or(self.steps.len()).min(self.steps.len())]
    }

    /// Adds a step at the end of the active part of the timeline.
    pub fn add(&mut self, op: Op, outs: Vec<Out>) -> StepId {
        self.next += 1;
        let step = Step { id: self.next, suppressed: false, op, outs, layer: None, before: None, file: None, kept: vec![] };
        match &mut self.rollback {
            Some(at) if *at < self.steps.len() => {
                self.steps.insert(*at, step);
                *at += 1;
            }
            _ => self.steps.push(step),
        }
        self.next
    }

    /// The active step that uses up this body, if any.
    pub fn user_of(&self, id: BodyId) -> Option<StepId> {
        self.active().iter().find(|s| s.alive() && s.inputs().contains(&id)).map(|s| s.id)
    }

    /// Takes a step out of the timeline. Bodies it had used come back, and steps
    /// that cannot exist without it go too.
    pub fn remove_step(&mut self, id: StepId) {
        let Some(at) = self.steps.iter().position(|s| s.id == id) else { return };
        let gone = self.steps.remove(at);
        if let Some(r) = &mut self.rollback
            && at < *r
        {
            *r -= 1;
        }
        // Later steps go on with the body this step had changed.
        if let Some(before) = gone.op.passes() {
            let place = gone.outs[0].place;
            if let Some(o) = self.out_mut(before) {
                o.place = place.then(&o.place);
                if o.name.is_empty() {
                    o.name = gone.outs[0].name.clone();
                }
                (o.hidden, o.locked, o.hole) = (gone.outs[0].hidden, gone.outs[0].locked, gone.outs[0].hole);
            }
            for s in &mut self.steps {
                s.op.refs().0.into_iter().filter(|b| b.0 == id).for_each(|b| *b = before);
                // Several copies turn back into the one body they came from.
                if let Op::Combine { inputs, .. } = &mut s.op {
                    let mut seen = HashSet::new();
                    inputs.retain(|i| seen.insert(*i));
                }
            }
            return;
        }
        let kept = self.leave_patterns(|b| b.0 == id);
        let mut orphans = Vec::new();
        for s in &mut self.steps {
            let step = s.id;
            if let Some(on) = s.op.on_mut() {
                on.forget(id);
            }
            // A sign goes on without artwork that came from a removed sketch.
            if let Op::Sign { sign } = &mut s.op {
                let gone: Vec<u32> = sign.art.iter().filter(|a| matches!(a.source, Source::Sketch { step } if step == id)).map(|a| a.id).collect();
                gone.into_iter().for_each(|a| sign.remove_art(a));
                for a in &mut sign.art {
                    if let Source::Text(t) = &mut a.source {
                        t.along = t.along.filter(|s| *s != id);
                    }
                }
            }
            // A case goes on without its caps, and around its board.
            if let Op::Case { case } = &mut s.op {
                (case.outline, case.caps) = (case.outline.filter(|s| *s != id), case.caps.filter(|s| *s != id));
            }
            if s.op.refs().1.iter().any(|r| **r == id) {
                orphans.push(step);
                continue;
            }
            match &mut s.op {
                Op::Combine { inputs, .. } => {
                    inputs.retain(|i| i.0 != id);
                    if inputs.is_empty() {
                        orphans.push(step);
                    }
                }
                Op::Sketch { sketch, .. } => {
                    // The drawing stays where it was, and can be changed from now on.
                    sketch.leave(|b| b.0 == id);
                }
                Op::Voronoi { .. } => {}
                Op::Plane { plane, .. } => {
                    if matches!(&plane.hinge, Hinge::Edge(s) if s.body.0 == id) {
                        plane.hinge = Hinge::X;
                    }
                }
                Op::Feature { join: join @ Join::Add, target, .. } if target.is_some_and(|t| t.0 == id) => {
                    // What was added can stand on its own.
                    (*join, *target) = (Join::New, None);
                }
                Op::Track { track } => {
                    // It goes on with an ordinary shape.
                    if track.profile == Some(id) {
                        track.profile = None;
                    }
                    if track.tab == Some(id) {
                        track.tab = None;
                    }
                }
                Op::Shape { .. } | Op::Object { .. } | Op::Keys { .. } | Op::Sign { .. } | Op::Mechanism { .. } | Op::Import { .. } | Op::Scad { .. } | Op::Kept { .. } => {}
                _ => {
                    if s.inputs().iter().any(|i| i.0 == id) {
                        orphans.push(step);
                    }
                }
            }
        }
        orphans.into_iter().for_each(|o| self.remove_step(o));
        self.drop_unused(kept);
    }

    /// Patterns on a face that goes away keep what they fill now, for what was
    /// made from them. If that is not known, another face has to be picked.
    fn leave_patterns(&mut self, gone: impl Fn(BodyId) -> bool) -> Vec<StepId> {
        let mut kept = vec![];
        for s in &mut self.steps {
            if let Op::Voronoi { source, .. } = &mut s.op
                && let Some(Pattern::Face { body, last, areas, .. }) = source
                && gone(*body)
            {
                *source = Some(Pattern::Kept { areas: std::mem::take(areas), plane: *last });
                kept.push(s.id);
            }
        }
        kept
    }

    /// Without its face there is nothing left to fill, unless something else was
    /// made from it.
    fn drop_unused(&mut self, patterns: Vec<StepId>) {
        for p in patterns {
            if !self.steps.iter().any(|s| s.needs().contains(&p)) {
                self.remove_step(p);
            }
        }
    }

    /// Deletes a body together with everything that only existed to make it.
    pub fn remove_body(&mut self, id: BodyId) {
        let Some(step) = self.step_mut(id.0) else { return };
        if let Some(out) = step.outs.get_mut(id.1 as usize) {
            out.removed = true;
        }
        if step.outs.iter().any(|o| !o.removed) {
            let kept = self.leave_patterns(|b| b == id);
            return self.drop_unused(kept);
        }
        let (inputs, needs) = (step.inputs(), step.needs());
        self.remove_step(id.0);
        for i in inputs {
            if !self.steps.iter().any(|s| s.inputs().contains(&i)) {
                self.remove_body(i);
            }
        }
        let mut needs: Vec<StepId> = needs.into_iter().collect();
        while let Some(n) = needs.pop() {
            let hidden = matches!(self.step(n).map(|s| &s.op), Some(Op::Sketch { hidden: true, .. } | Op::Voronoi { hidden: true, .. }));
            if hidden && !self.steps.iter().any(|s| s.needs().contains(&n)) {
                if let Some(s) = self.step(n).filter(|s| matches!(s.op, Op::Voronoi { .. })) {
                    needs.extend(s.needs());
                }
                self.remove_step(n);
            }
        }
    }

    /// Breaks a group apart, leaving its pieces where they are now.
    pub fn ungroup(&mut self, id: StepId) {
        let Some(step) = self.step(id) else { return };
        if !matches!(step.op, Op::Combine { .. }) {
            return;
        }
        let (place, inputs) = (step.outs[0].place, step.inputs());
        for i in inputs {
            if let Some(o) = self.out_mut(i) {
                o.place = place.then(&o.place);
            }
        }
        self.remove_step(id);
    }

    /// Remembers where every plane is now, for steps whose plane goes away.
    pub fn note_planes(&mut self, spot: impl Fn(StepId) -> Option<Placement>) {
        for s in &mut self.steps {
            let id = s.id;
            if let Some(On::Face { last, .. } | On::Work { last, .. }) = s.op.on_mut()
                && let Some(p) = spot(id)
            {
                *last = p;
            }
        }
    }

    /// Remembers what every pattern on a face fills now, in case that goes away.
    pub fn note_patterns(&mut self, now: impl Fn(StepId) -> Option<(Vec<crate::outline::Loops>, Placement)>) {
        for s in &mut self.steps {
            if let Op::Voronoi { source: Some(Pattern::Face { last, areas, .. }), .. } = &mut s.op
                && let Some((a, p)) = now(s.id)
            {
                (*areas, *last) = (a, p);
            }
        }
    }

    /// Gives every step that can make several bodies as many results as it now needs.
    pub fn fit_copies(&mut self) {
        let names = self.parameters.clone();
        for s in &mut self.steps {
            if let Op::Sign { sign } = &s.op {
                s.outs.resize_with(if sign.inlay.is_some() { 2 } else { 1 }, Out::default);
                continue;
            }
            if let Op::Keys { keys } = &mut s.op {
                let place = s.outs.iter().find(|o| !o.removed).or(s.outs.first()).map_or(Placement::default(), |o| o.place);
                // A cap that was deleted leaves the set.
                keys.keys.retain(|k| k.fresh || s.outs.get(k.id as usize).is_none_or(|o| !o.removed));
                let slots = keys.slots();
                s.outs.resize_with(slots.len(), || Out { place, ..Default::default() });
                for k in &mut keys.keys {
                    if std::mem::take(&mut k.fresh) {
                        [k.id as usize, k.id as usize + STEMS].into_iter().for_each(|i| _ = s.outs.get_mut(i).map(|o| *o = Out { place, ..Default::default() }));
                    }
                }
                s.outs.iter_mut().zip(slots).filter(|(_, wanted)| !wanted).for_each(|(o, _)| *o = Out { place, removed: true, ..Default::default() });
                continue;
            }
            if let Op::Case { .. } | Op::Head { .. } | Op::Map { .. } = s.op {
                let place = s.outs.first().map_or(Placement::default(), |o| o.place);
                let slots = match s.op {
                    Op::Case { .. } => crate::case::SLOTS,
                    Op::Map { .. } => crate::maps::SLOTS,
                    _ => crate::heads::SLOTS,
                };
                s.outs.resize_with(slots, || Out { place, ..Default::default() });
                continue;
            }
            if let Op::Object { object } = &s.op {
                // While a number makes no sense, everything stays as it was.
                let Some(count) = object.pieces(&names).map(|p| p.len()) else { continue };
                let place = s.outs.iter().find(|o| !o.removed).or(s.outs.first()).map_or(Placement::default(), |o| o.place);
                s.outs.resize_with(count, || Out { place, ..Default::default() });
                // If only a piece was left that is gone now, the rest comes back.
                if s.outs.iter().all(|o| o.removed) {
                    s.outs.iter_mut().for_each(|o| o.removed = false);
                }
                continue;
            }
            let slots = match &mut s.op {
                Op::Mechanism { mechanism } => {
                    let (new, free) = mechanism.fit_slots();
                    Some((new, free, mechanism.slots.len()))
                }
                Op::Track { track } => {
                    let (new, free) = track.fit_slots();
                    Some((new, free, track.slots.len()))
                }
                _ => None,
            };
            if let Some((new, free, count)) = slots {
                let place = s.outs.iter().find(|o| !o.removed).or(s.outs.first()).map_or(Placement::default(), |o| o.place);
                s.outs.resize_with(count, Out::default);
                new.into_iter().for_each(|i| s.outs[i] = Out { place, ..Default::default() });
                free.into_iter().for_each(|i| s.outs[i] = Out { place, removed: true, ..Default::default() });
                continue;
            }
            let Op::Copies { how, join, .. } = &s.op else { continue };
            let values: Result<Vec<f64>, _> = how.formulas().into_iter().map(|f| crate::formula::evaluate(f, &names)).collect();
            let Some(n) = values.and_then(|v| how.count(&v)).ok().filter(|_| !*join).or(join.then_some(1)) else { continue };
            s.outs.truncate(n);
            while s.outs.len() < n {
                let first = &s.outs[0];
                let name = if first.name.is_empty() { String::new() } else { format!("{} {}", first.name, s.outs.len() + 1) };
                s.outs.push(Out { name, place: Placement::default(), removed: false, ..first.clone() });
            }
        }
    }

    /// Moves a step along the timeline, as far as the steps it depends on allow.
    pub fn move_step(&mut self, id: StepId, to: usize) {
        let Some(from) = self.steps.iter().position(|s| s.id == id) else { return };
        let needs = self.steps[from].needs();
        let first = self.steps.iter().rposition(|s| needs.contains(&s.id)).map_or(0, |i| i + 1);
        let last = self.steps.iter().position(|s| s.needs().contains(&id)).map_or(self.steps.len(), |i| i) - 1;
        let step = self.steps.remove(from);
        self.steps.insert(to.clamp(first, last.max(first)), step);
    }

    /// Puts a step before one that is about to use it. Fails if it needs
    /// something that only comes later.
    pub fn bring_before(&mut self, id: StepId, user: StepId) -> bool {
        let at = |d: &Self, id| d.steps.iter().position(|s| s.id == id);
        if let (Some(a), Some(b)) = (at(self, id), at(self, user)) && a > b {
            self.move_step(id, b);
        }
        at(self, id) < at(self, user)
    }

    /// Copies bodies, and all steps behind them, into a design of their own.
    pub fn extract(&self, bodies: &[BodyId]) -> Self {
        // A case only brings its caps if they are copied as well.
        let left = |s: &Step| if let Op::Case { case } = &s.op { case.caps.filter(|c| !bodies.iter().any(|b| b.0 == *c)) } else { None };
        let mut part = self.take(bodies, |s| {
            let mut needs = s.needs();
            left(s).iter().for_each(|c| _ = needs.remove(c));
            needs
        });
        for s in &mut part.steps {
            if left(s).is_some() && let Op::Case { case } = &mut s.op {
                case.caps = None;
            }
        }
        part
    }

    /// Copies bodies within this design. Planes and other bodies that the copied
    /// steps only refer to are shared instead of copied.
    pub fn duplicate(&mut self, bodies: &[BodyId]) -> Vec<BodyId> {
        self.put_back(&self.extract_part(bodies))
    }

    /// Like `extract`, but only fit to be put back into this same design.
    pub fn extract_part(&self, bodies: &[BodyId]) -> Self {
        self.take(bodies, |s| {
            let sketches = if let Op::Voronoi { source: Some(Pattern::Areas { .. }), .. } | Op::Feature { .. } | Op::Sign { .. } | Op::Copies { how: Copies::Path { .. }, .. } = s.op { s.needs() } else { HashSet::new() };
            s.inputs().iter().map(|b| b.0).chain(sketches).collect()
        })
    }

    /// Whether everything that an extracted part refers to is still here.
    pub fn can_put_back(&self, part: &Self) -> bool {
        part.steps.iter().flat_map(|s| s.needs()).all(|n| part.step(n).is_some() || self.active().iter().any(|s| s.id == n))
    }

    pub fn put_back(&mut self, part: &Self) -> Vec<BodyId> {
        self.put(part, true)
    }

    /// Adds a step that changes a body, right where the body is used if it is
    /// part of a group. Returns the changed body.
    pub fn follow_with(&mut self, id: BodyId, op: Op) -> BodyId {
        let old = self.out(id).cloned().unwrap_or_default();
        let out = Out { hole: old.hole, hidden: old.hidden, locked: old.locked, ..Default::default() };
        let user = self.user_of(id);
        let new = BodyId(self.add(op, vec![out]), 0);
        if let Some(user) = user {
            let from = self.steps.iter().position(|s| s.id == new.0).unwrap();
            let step = self.steps.remove(from);
            let to = self.steps.iter().position(|s| s.id == user).unwrap();
            self.steps[to].op.refs().0.into_iter().filter(|b| **b == id).for_each(|b| *b = new);
            self.steps.insert(to, step);
        }
        new
    }

    fn take(&self, bodies: &[BodyId], needs: impl Fn(&Step) -> HashSet<StepId>) -> Self {
        let mut wanted: HashSet<StepId> = HashSet::new();
        let mut queue: Vec<StepId> = bodies.iter().map(|b| b.0).collect();
        while let Some(id) = queue.pop() {
            if wanted.insert(id)
                && let Some(s) = self.step(id)
            {
                queue.extend(needs(s));
            }
        }
        let mut steps: Vec<Step> = self.steps.iter().filter(|s| wanted.contains(&s.id)).cloned().collect();
        // One half of a split comes without the other.
        for s in steps.iter_mut().filter(|s| s.outs.len() > 1) {
            for (i, o) in s.outs.iter_mut().enumerate() {
                let id = BodyId(s.id, i as u8);
                // A pattern needs the half it is on.
                let fills = |t: &Step| matches!(&t.op, Op::Voronoi { source: Some(s), .. } if s.body() == Some(id));
                let used = self.steps.iter().any(|t| wanted.contains(&t.id) && (t.inputs().contains(&id) || fills(t)));
                o.removed |= !bodies.contains(&id) && !used;
            }
        }
        Self { next: self.next, steps, rollback: None, parameters: self.parameters.clone(), filaments: self.filaments.clone() }
    }

    /// Adds all of another design, returning its finished bodies.
    pub fn insert(&mut self, other: &Self) -> Vec<BodyId> {
        self.put(other, false)
    }

    fn put(&mut self, other: &Self, same: bool) -> Vec<BodyId> {
        let mut ids = HashMap::new();
        // A name that already stands for something else here gets a new one.
        let mut renamed = Vec::new();
        for (name, formula) in &other.parameters {
            match self.parameters.iter().find(|p| p.0 == *name) {
                Some(p) if p.1 == *formula => {}
                None => renamed.push((name.clone(), name.clone(), formula.clone())),
                Some(_) => {
                    let taken = |n: &String| self.parameters.iter().chain(&other.parameters).any(|p| p.0 == *n);
                    let new = (2..).map(|i| format!("{name}_{i}")).find(|n| !taken(n)).unwrap();
                    renamed.push((name.clone(), new, formula.clone()));
                }
            }
        }
        let swap_names = |text: &str| renamed.iter().fold(text.to_string(), |t, (old, new, _)| rename(&t, old, new));
        self.parameters.extend(renamed.iter().map(|(_, new, f)| (new.clone(), swap_names(f))));
        for s in &other.steps {
            let mut op = s.op.clone();
            let (bodies, sketches) = op.refs();
            let new = |old: StepId| ids.get(&old).copied().unwrap_or(if same { old } else { 0 });
            bodies.into_iter().for_each(|b| b.0 = new(b.0));
            sketches.into_iter().for_each(|s| *s = new(*s));
            op.formulas_mut().into_iter().for_each(|f| *f = swap_names(f));
            let id = self.add(op, s.outs.clone());
            let new = self.step_mut(id).unwrap();
            new.layer = s.layer.clone();
            new.before = s.before.clone();
            new.file = s.file.clone();
            new.kept = s.kept.clone();
            new.suppressed = s.suppressed;
            ids.insert(s.id, id);
        }
        let mut out = Vec::new();
        for s in other.steps.iter().filter(|s| !s.suppressed) {
            for (i, o) in s.outs.iter().enumerate() {
                if !o.removed && other.user_of(BodyId(s.id, i as u8)).is_none() {
                    out.push(BodyId(ids[&s.id], i as u8));
                }
            }
        }
        out
    }

    /// Adds a named number, or changes one. `old` is its name so far.
    pub fn set_parameter(&mut self, old: Option<&str>, name: &str, formula: &str) -> Result<(), String> {
        let name = name.trim();
        if old != Some(name) {
            check_name(name)?;
            if self.parameters.iter().any(|p| p.0 == name) {
                return Err(format!("{name} already exists."));
            }
        }
        let mut new = self.parameters.clone();
        match old.and_then(|old| new.iter_mut().find(|p| p.0 == old)) {
            Some(p) => *p = (name.into(), formula.trim().into()),
            None => new.push((name.into(), formula.trim().into())),
        }
        if let Some(old) = old.filter(|o| *o != name) {
            new.iter_mut().for_each(|p| p.1 = rename(&p.1, old, name));
        }
        crate::formula::evaluate(name, &new)?;
        self.parameters = new;
        if let Some(old) = old.filter(|o| *o != name) {
            self.steps.iter_mut().flat_map(|s| s.op.formulas_mut()).for_each(|f| *f = rename(f, old, name));
        }
        Ok(())
    }

    /// Removes a named number, unless something still uses it.
    pub fn remove_parameter(&mut self, name: &str) -> Result<(), String> {
        let uses = |f: &String| rename(f, name, "_") != *f;
        let mut copy = self.clone();
        let steps = copy.steps.iter_mut().flat_map(|s| s.op.formulas_mut()).any(|f| uses(f));
        if steps || self.parameters.iter().any(|p| p.0 != name && uses(&p.1)) {
            return Err(format!("{name} is still used. Change the sizes that use it first."));
        }
        self.parameters.retain(|p| p.0 != name);
        Ok(())
    }
}
