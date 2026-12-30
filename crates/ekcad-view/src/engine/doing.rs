//! What every tool of an AI app does. A tool that changes something goes through
//! the same edits as the interface does.

use super::casing::{CaseEdit, Thing};
use super::features::{kind_of, level, sketch_name};
use super::inspecting::{Amount as Size, between, edge_spot, face_spot, gap, gap_from, point_spot};
use super::helping::{Answer, Ended, Next, is_odd};
use super::keying::changed;
use super::objects::ObjectEdit;
use super::planes::{base_plane, set_copies};
use super::*;
use crate::tools::{self as t, Amount, Axis, CapsHow, CaseFace, CombineHow, CopyHow, Drawn, EdgeNames, FaceName, FinishHow, Flat, From as Side, Ids, JoinHow, KeyLook, KeyNames, Paint, ShapeKind, SolidHow, Tool as Wish, Xyz};
use ekcad_core::color::complete;
use ekcad_core::design::Copies;
use ekcad_core::feature::{Finish, Form, Join, Profile};
use ekcad_core::formula::evaluate;
use ekcad_core::geom::{EdgeRef, apart};
use ekcad_core::patch::{Mark, UNEVEN};
use ekcad_core::project::Source;
use ekcad_core::keycap::Row as KeyRow;
use ekcad_core::keyset::{Key, KeySet, MOST_KEYS};
use ekcad_core::layouts;
use ekcad_core::design::FileBytes;
use ekcad_core::object::{Kind as Sort, Object, MAKERS, Maker, Setting, Value as Given};
use ekcad_core::outline::{BARS, CELLS, Outline};
use ekcad_core::voronoi::{Cells, Source as Pattern};
use ekcad_core::{planar, system};
use ekcad_core::sketch::{Form as Curve, Id, Link as Rule, ORIGIN, Sketch, X_AXIS, Y_AXIS, is_built_in};
use glam::{DMat3, DQuat, DVec2};
use serde_json::{Map, Value, json};
use std::fmt::Write;

type Made<T> = Result<T, String>;

/// The settings of a pattern: in the design, for an AI, and what they are.
const CELL_KEYS: [(&str, &str, &str); 6] = [
    ("size", "cell_size", "from one cell to the next, 1 to 200"),
    ("bars", "bar_width", "between the cells"),
    ("edge", "border", "how wide it is"),
    ("round", "rounding", "percent, 100 makes round holes"),
    ("even", "evenness", "0 to 20, higher makes the cells more alike"),
    ("variation", "variation", "another number places the cells differently"),
];
const MOST_SHAPES: usize = 60;
const MOST_COPIES: usize = 200;
/// Bodies that are listed one by one.
const MOST_LISTED: usize = 12;
/// Faces or edges that are listed.
const MOST_PLACES: usize = 150;
/// Distances between bodies are only worked out below this.
const MOST_TRIANGLES: usize = 400_000;

/// A number as it is easiest to read.
fn tidy(v: f64) -> String {
    format!("{}", (v * 1000.0).round() / 1000.0 + 0.0)
}
fn three(v: [f64; 3], between: &str) -> String {
    v.map(tidy).join(between)
}
fn at(v: [f64; 3]) -> String {
    format!("x {}, y {}, z {}", tidy(v[0]), tidy(v[1]), tidy(v[2]))
}

fn formula(a: &Amount) -> String {
    match a {
        Amount::Number(v) => format!("{v}"),
        Amount::Formula(f) => f.trim().into(),
    }
}
fn formula_or(a: &Option<Amount>, other: &str) -> String {
    a.as_ref().map_or(other.into(), formula)
}

/// Letters and digits only, to compare names that people write differently.
pub(super) fn plain(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn axis(a: Axis) -> usize {
    a as usize
}

fn read_id(id: &str) -> Made<(StepId, Option<u8>)> {
    let wrong = || format!("{id} is not an id. Ids look like b12, b12.3 or s12.");
    let rest = id.trim().strip_prefix(['b', 's', 'B', 'S']).ok_or_else(wrong)?;
    match rest.split_once('.') {
        Some((step, n)) => Ok((step.parse().map_err(|_| wrong())?, Some(n.parse().map_err(|_| wrong())?))),
        None => Ok((rest.parse().map_err(|_| wrong())?, None)),
    }
}

fn names_of(ids: &Ids) -> Vec<&str> {
    match ids {
        Ids::One(s) => s.split([',', ' ']).filter(|s| !s.is_empty()).collect(),
        Ids::Many(l) => l.iter().map(String::as_str).collect(),
    }
}

fn done(text: impl Into<String>) -> Next {
    Next::Done(Ok(Answer::say(text)))
}
pub(super) fn rebuilt(then: impl FnOnce(&mut Engine) -> Made<Next> + 'static) -> Next {
    Next::Rebuilt(Box::new(move |e| then(e).into()))
}

/// Where caps are at a case.
struct Caps {
    how: CapsHow,
    /// The numbers of those that somebody put elsewhere.
    away: Vec<usize>,
}

/// What a delete takes away, as the person was told.
#[derive(PartialEq)]
struct Doomed {
    gone: Vec<StepId>,
    lost: Vec<BodyId>,
    count: usize,
    lines: Vec<String>,
    own: bool,
}

impl Engine {
    pub(super) fn grant(&mut self, wish: Wish) -> Next {
        match wish {
            Wish::StartRequest(r) => Ok(done(format!("Started \"{}\". What you change from now on belongs to it.\n\n{}", r.what.trim(), self.overview()))),
            Wish::GetDesign(_) => Ok(done(self.overview())),
            Wish::GetDetails(w) => self.tell_details(w).map(done),
            Wish::CompareHead(w) => self.compare_head(w).map(|a| Next::Done(Ok(a))),
            Wish::SuggestHead(w) => self.suggest_head(w),
            Wish::TakePicture(w) => self.take_picture(w).map(|a| Next::Done(Ok(a))),
            Wish::ListObjects(w) => self.list_objects(w.kind.as_deref()).map(done),
            Wish::AddShapes(w) => self.make_shapes(w),
            Wish::AddObject(w) => self.make_object(w),
            Wish::ChangeSettings(w) => self.change_settings(w),
            Wish::ChangeBodies(w) => self.change_bodies(w),
            Wish::PlaceBodies(w) => self.place_bodies(w),
            Wish::CopyBodies(w) => self.copy_bodies(w),
            Wish::CombineBodies(w) => self.combine_bodies(w),
            Wish::SplitBody(w) => self.split_body(w),
            Wish::DrawSketch(w) => self.make_sketch(w),
            Wish::DrawPattern(w) => self.make_pattern(w),
            Wish::MakeSolid(w) => self.make_solid(w),
            Wish::FinishBody(w) => self.finish_body(w),
            Wish::Measure(w) => self.tell_sizes(w).map(done),
            Wish::CheckPrint(w) => self.tell_check(w),
            Wish::Keycaps(w) => self.make_keycaps(w),
            Wish::KeyboardCase(w) => self.make_keyboard_case(w),
            Wish::SetNumber(w) => self.set_number(w),
            Wish::ImportFile(w) => self.bring_file(w),
            Wish::Delete(w) => self.delete_things(w),
            Wish::Save(w) => self.save_design(w),
            Wish::Export(w) => self.export_bodies(w),
            Wish::Undo(w) => self.undo_own(w.whole_request).map(|a| Next::Done(Ok(a))),
            // It never comes this far.
            Wish::Wait(_) => Ok(done("Nothing is waiting.")),
        }
        .into()
    }

    // ---- Ids ----

    fn has_step(&self, id: StepId) -> Made<&ekcad_core::design::Step> {
        let step = self.design.step(id).ok_or_else(|| format!("There is no step s{id}. get_design lists what is there."))?;
        if !self.design.active().iter().any(|s| s.id == id) {
            return Err(format!("s{id} comes after the point the timeline is rolled back to, so it is not there now."));
        }
        Ok(step)
    }

    fn all_of(&self, step: StepId) -> Vec<BodyId> {
        let Some(s) = self.design.step(step) else { return vec![] };
        let real = |b: &BodyId| !has_places(&s.op) || self.shown.body(*b).is_some();
        (0..s.outs.len()).filter(|i| !s.outs[*i].removed).map(|i| BodyId(step, i as u8)).filter(real).collect()
    }

    fn body_ids(&self, ids: &Ids) -> Made<Vec<BodyId>> {
        let mut out = vec![];
        for name in names_of(ids) {
            let (step, n) = read_id(name)?;
            self.has_step(step)?;
            let all = self.all_of(step);
            let some: Vec<BodyId> = all.into_iter().filter(|b| n.is_none_or(|n| b.1 == n)).collect();
            if some.is_empty() {
                return Err(format!("There is no body {name}. get_design lists what is there."));
            }
            some.into_iter().for_each(|b| if !out.contains(&b) { out.push(b) });
        }
        if out.is_empty() { Err("Say which bodies, by their ids.".into()) } else { Ok(out) }
    }

    fn one_body(&self, name: &str) -> Made<BodyId> {
        match self.body_ids(&Ids::One(name.into()))?[..] {
            [one] => Ok(one),
            _ => Err(format!("{name} stands for several bodies. Say which one, as in b12.3.")),
        }
    }

    /// A lock also holds for everything that a body is made of.
    fn free(&self, ids: &[BodyId]) -> Made<()> {
        let locked = |id: &BodyId| {
            let mut now = Some(*id);
            while let Some(b) = now {
                if self.design.out(b).is_some_and(|o| o.locked) {
                    return Some(b);
                }
                now = self.design.user_of(b).map(|u| BodyId(u, 0));
            }
            None
        };
        match ids.iter().find_map(locked) {
            Some(id) => Err(format!("{} is locked by the person. Ask them before you unlock it with change_bodies.", self.label(id))),
            None => Ok(()),
        }
    }

    /// Bodies that no later step uses.
    fn unused(&self, ids: &[BodyId]) -> Made<()> {
        match ids.iter().find_map(|id| Some((id, self.design.user_of(*id)?))) {
            Some((id, user)) => Err(format!("{} is already part of s{user}. Use that one, or take it apart first.", self.label(*id))),
            None => Ok(()),
        }
    }

    fn label(&self, id: BodyId) -> String {
        match self.design.step(id.0) {
            Some(s) if s.outs.len() > 1 => format!("b{}.{}", id.0, id.1),
            _ => format!("b{}", id.0),
        }
    }

    fn there(&self, id: BodyId) -> Made<&Item> {
        self.item(id).ok_or_else(|| format!("{} has no shape now. get_design says why.", self.label(id)))
    }

    // ---- Numbers and colors ----

    /// A number to use once. Where a formula stays linked it is `worth`.
    fn number(&self, a: &Amount) -> Made<f64> {
        if let Amount::Formula(f) = a
            && evaluate(f, &[]).is_err()
        {
            self.help.once.set(true);
        }
        self.worth(a)
    }
    fn worth(&self, a: &Amount) -> Made<f64> {
        let v = match a {
            Amount::Number(v) => *v,
            Amount::Formula(f) => evaluate(f, &self.design.parameters)?,
        };
        if v.is_finite() && v.abs() <= 100_000.0 { Ok(v) } else { Err(format!("{v} is too large.")) }
    }
    fn number_or(&self, a: &Option<Amount>, other: f64) -> Made<f64> {
        a.as_ref().map_or(Ok(other), |a| self.number(a))
    }
    fn numbers(&self, v: &Xyz) -> Made<[Option<f64>; 3]> {
        let one = |a: &Option<Amount>| a.as_ref().map(|a| self.number(a)).transpose();
        Ok([one(&v.x)?, one(&v.y)?, one(&v.z)?])
    }

    fn inked(&self, p: &Paint) -> Made<u8> {
        let all = complete(&self.design.filaments);
        let found = match p {
            Paint::Number(n) => Some(*n as usize).filter(|n| *n < all.len()),
            Paint::Name(n) => all.iter().position(|f| plain(&f.name) == plain(n)).or_else(|| n.trim().parse().ok().filter(|n| *n < all.len())),
        };
        found.map(|n| n as u8).ok_or_else(|| {
            let list: Vec<_> = all.iter().enumerate().map(|(i, f)| format!("{i} {}", f.name)).collect();
            format!("There is no such color. These are there: {}.", list.join(", "))
        })
    }
    fn color_name(&self, c: u8) -> String {
        complete(&self.design.filaments).get(c as usize).map_or(format!("{c}"), |f| f.name.clone())
    }

    /// Does an edit with other bodies selected, and gives those selected afterwards.
    fn with(&mut self, ids: &[BodyId], work: impl FnOnce(&mut Self)) -> Vec<BodyId> {
        let mine = std::mem::replace(&mut self.selection, ids.to_vec());
        work(self);
        std::mem::replace(&mut self.selection, mine)
    }

    fn box_of(&self, ids: &[BodyId]) -> Made<handles::Marks> {
        let all = ids.iter().filter_map(|id| Some(self.box_in(&Placement::default(), self.item(*id)?)));
        all.reduce(|a, b| {
            std::array::from_fn(|k| {
                let (lo, hi) = (a[k][0].min(b[k][0]), a[k][2].max(b[k][2]));
                [lo, (lo + hi) / 2.0, hi]
            })
        })
        .ok_or_else(|| "There is no shape to work with.".into())
    }

    // ---- Telling ----

    fn body_line(&self, id: BodyId) -> String {
        let Some(out) = self.design.out(id) else { return String::new() };
        let kind = self.design.step(id.0).map_or("", |s| match &s.op {
            Op::Shape { shape } => shape.kind.name(),
            Op::Object { object } => object.name(),
            Op::Combine { kind: Combine::Group, .. } => "group",
            Op::Combine { kind: Combine::Subtract, .. } => "cut",
            Op::Combine { kind: Combine::Intersect, .. } => "overlap",
            Op::Split { .. } => "split",
            Op::Sculpt { .. } => "sculpted",
            op => kind_of(op),
        });
        let mut line = format!("{} \"{}\" ({})", self.label(id), body_name(&self.design, id), kind.to_lowercase());
        if let Some(i) = self.item(id) {
            let b = marks(&i.bounds);
            let _ = write!(line, ", {} mm, at {}", three([0, 1, 2].map(|k| b[k][2] - b[k][0]), " x "), at([b[0][1], b[1][1], b[2][0]]));
            if !i.part.is_solid() {
                line += ", a mesh";
            }
        } else {
            line += ", no shape";
        }
        if let Some(c) = out.color {
            let _ = write!(line, ", {}", self.color_name(c));
        }
        for (on, what) in [(out.hole, "a hole"), (out.hidden, "hidden"), (out.locked, "locked")] {
            if on {
                let _ = write!(line, ", {what}");
            }
        }
        if let Some(user) = self.design.user_of(id) {
            let _ = write!(line, ", part of s{user}");
        }
        line
    }

    /// Bodies line by line. Those of a large set are told together.
    fn list_bodies(&self, ids: &[BodyId]) -> String {
        let mut lines = vec![];
        let mut told = HashSet::new();
        for id in ids {
            let set: Vec<_> = ids.iter().copied().filter(|b| b.0 == id.0).collect();
            if set.len() <= MOST_LISTED {
                lines.push(self.body_line(*id));
            } else if told.insert(id.0) {
                let name = self.step_rows().into_iter().find(|s| s.id == id.0).map_or(String::new(), |s| s.name);
                let mut line = format!("s{} \"{name}\", {} bodies from b{}.{} on", id.0, set.len(), id.0, set[0].1);
                if let Ok(b) = self.box_of(&set) {
                    let _ = write!(line, ", together {} mm, at {}", three([0, 1, 2].map(|k| b[k][2] - b[k][0]), " x "), at([b[0][1], b[1][1], b[2][0]]));
                }
                lines.push(line);
            }
        }
        lines.join("\n")
    }

    fn areas(&self, step: StepId) -> String {
        let Some(d) = self.shown.sketches.get(&step) else { return "It has not been worked out.".into() };
        if let Some(cells) = d.outline.cells() {
            let sum = |ink| d.outline.regions.iter().filter(|r| r.ink == Some(ink)).map(|r| r.area).sum::<f64>();
            return format!("bars: {} mm², all in one\ncells: {cells}, together {} mm²", tidy(sum(BARS)), tidy(sum(CELLS)));
        }
        let (depth, shift) = (depths(&d.outline), self.middle_of(step));
        let one = |(i, r): (usize, &ekcad_core::outline::Region)| {
            let inside = if depth[i] > 0 { format!(", inside {} other", depth[i]) } else { String::new() };
            let p = r.point - shift;
            format!("area {i}: {} mm² around {}, {}{inside}", tidy(r.area), tidy(p.x), tidy(p.y))
        };
        let all: Vec<_> = d.outline.regions.iter().enumerate().take(40).map(one).collect();
        match all.len() {
            0 => "It has no closed area.".into(),
            _ => all.join("\n"),
        }
    }

    /// Where a sketch on a face has its 0, 0 for an AI app: in the middle of the
    /// face. The sketch itself counts from where the body does.
    fn middle_of(&self, step: StepId) -> DVec2 {
        let Some(Op::Sketch { on: On::Face { body, face, .. }, .. }) = self.design.step(step).map(|s| &s.op) else { return DVec2::ZERO };
        // Where the body was when the sketch was put on it, not where it is now.
        let (Some(b), Some(d)) = (self.shown.body(*body), self.shown.sketches.get(&step)) else { return DVec2::ZERO };
        if face.mark.is_some() {
            return middle_of_rims(&b.part, face, &b.place, &d.plane);
        }
        face.find(&b.part.faces).map_or(DVec2::ZERO, |n| middle_of_face(&b.part, &b.place, n, &d.plane))
    }

    fn plane_line(&self, on: &On) -> String {
        match on {
            On::Face { body, .. } => format!("on a face of {}", self.label(*body)),
            On::Work { plane, .. } => format!("on the plane s{plane}"),
            On::Plane(p) => {
                let n = p.rot * DVec3::Z;
                let name = ["side", "front", "bed"].into_iter().find(|f| base_plane(f).is_some_and(|b| (b.rot * DVec3::Z).dot(n) > 0.9999));
                match name {
                    Some(f) => format!("on {f}, offset {}", tidy(p.pos.dot(n))),
                    None => format!("on a plane at {}", at(p.pos.to_array())),
                }
            }
        }
    }

    fn overview(&self) -> String {
        let mut out = String::new();
        let name = self.state.path.as_deref().map_or("not saved yet".into(), file_name);
        let _ = writeln!(out, "Design: {name}{}", if self.rev != self.saved_rev { ", with changes that are not saved" } else { "" });
        if let Some(n) = self.design.rollback.filter(|n| *n < self.design.steps.len()) {
            let _ = writeln!(out, "The timeline is rolled back: {} later steps are not active.", self.design.steps.len() - n);
        }
        let steps: Vec<_> = self.design.active().iter().filter(|s| s.alive()).collect();
        let bodies: Vec<BodyId> = steps.iter().flat_map(|s| self.all_of(s.id)).collect();
        let (parts, top): (Vec<_>, Vec<_>) = bodies.into_iter().partition(|b| self.design.user_of(*b).is_some());
        if top.is_empty() {
            out += "\nThere are no bodies.\n";
        } else {
            let _ = writeln!(out, "\nBodies:\n{}", self.list_bodies(&top));
        }
        if !parts.is_empty() {
            let list: Vec<_> = parts.iter().take(60).map(|b| format!("{} \"{}\" in s{}", self.label(*b), body_name(&self.design, *b), self.design.user_of(*b).unwrap_or(0))).collect();
            let _ = writeln!(out, "\nInside other bodies: {}{}", list.join(", "), if parts.len() > 60 { ", and more" } else { "" });
        }
        for s in &steps {
            match &s.op {
                Op::Sketch { hidden, on, .. } => {
                    let count = self.shown.sketches.get(&s.id).map_or(0, |d| d.outline.regions.len());
                    let _ = writeln!(out, "Sketch s{} \"{}\", {}, {count} areas{}", s.id, sketch_name(&self.design, s.id), self.plane_line(on), if *hidden { ", hidden" } else { "" });
                }
                Op::Voronoi { name, hidden, source, .. } => {
                    let on = match source {
                        Some(Pattern::Face { body, .. }) => format!("on a face of {}", self.label(*body)),
                        Some(Pattern::Areas { of }) => format!("in areas of s{}", of.sketch),
                        Some(Pattern::Kept { .. }) => "where a face was that is gone".into(),
                        None => "on nothing yet".into(),
                    };
                    let count = self.shown.sketches.get(&s.id).and_then(|d| d.outline.cells()).unwrap_or(0);
                    let _ = writeln!(out, "Pattern s{} \"{name}\", {on}, {count} cells{}", s.id, if *hidden { ", hidden" } else { "" });
                }
                Op::Plane { name, .. } => _ = writeln!(out, "Plane s{} \"{name}\"", s.id),
                _ => {}
            }
        }
        if !self.design.parameters.is_empty() {
            let one = |(n, f): &(String, String)| {
                let v = evaluate(f, &self.design.parameters).map_or("does not work".into(), tidy);
                if v == *f { format!("{n} = {v}") } else { format!("{n} = {f} = {v}") }
            };
            let _ = writeln!(out, "\nNamed numbers: {}", self.design.parameters.iter().map(one).collect::<Vec<_>>().join(", "));
        }
        if !self.selection.is_empty() {
            let list: Vec<_> = self.selection.iter().take(20).map(|b| self.label(*b)).collect();
            let _ = writeln!(out, "\nThe person has selected: {}{}", list.join(", "), if self.selection.len() > 20 { ", and more" } else { "" });
        }
        for s in self.step_rows().iter().filter(|s| s.active) {
            if let Some(p) = &s.problem {
                let _ = writeln!(out, "Problem in s{} \"{}\": {p}", s.id, s.name);
            }
        }
        let filaments: Vec<_> = complete(&self.design.filaments).iter().enumerate().map(|(i, f)| format!("{i} {}{}", f.name, if f.loaded { "" } else { " (not in the printer)" })).collect();
        let bed = self.output.bed;
        let _ = write!(out, "\nFilaments: {}\nThe printer can print {} x {} x {} mm.", filaments.join(", "), bed[0], bed[1], bed[2]);
        out
    }

    fn tell_details(&self, w: t::GetDetails) -> Made<String> {
        let mut out = vec![];
        for name in names_of(&w.ids) {
            let (step, n) = read_id(name)?;
            self.has_step(step)?;
            let bodies = match n {
                Some(_) => vec![self.one_body(name)?],
                None => self.all_of(step),
            };
            let mut text = String::new();
            if n.is_none() || bodies.len() == 1 {
                let row = self.step_rows().into_iter().find(|s| s.id == step);
                if let Some(r) = row {
                    let _ = writeln!(text, "s{step} \"{}\"", r.name);
                    r.problem.iter().for_each(|p| _ = writeln!(text, "Problem: {p}"));
                    r.note.iter().for_each(|p| _ = writeln!(text, "Note: {p}"));
                }
            }
            let _ = writeln!(text, "{}", self.list_bodies(&bodies));
            if let [id] = bodies[..]
                && let Some(i) = self.item(id)
            {
                let r = i.place.rot.to_euler(EulerRot::ZYX);
                let (v, a) = *i.drawn.amounts.get_or_init(|| (i.part.volume(), i.part.area()));
                let scale = i.place.scale;
                let _ = writeln!(
                    text,
                    "Turned by {}. Scale {}. Volume {} mm³, surface {} mm².",
                    at([r.2, r.1, r.0].map(f64::to_degrees)),
                    tidy(scale),
                    tidy(v * scale.powi(3)),
                    tidy(a * scale.powi(2))
                );
                if w.faces_and_edges {
                    text += &places(i);
                }
            } else if w.faces_and_edges && bodies.len() > 1 {
                text += "Ask for one body to see its faces and edges.\n";
            }
            let inputs = self.design.step(step).map(|s| s.inputs()).unwrap_or_default();
            if !inputs.is_empty() {
                let _ = writeln!(text, "Made from {}.", inputs.iter().map(|b| self.label(*b)).collect::<Vec<_>>().join(", "));
            }
            text += &self.settings(step);
            out.push(text.trim_end().to_string());
        }
        if out.is_empty() { Err("Say which bodies or steps, by their ids.".into()) } else { Ok(out.join("\n\n")) }
    }

    /// What change_settings can set in a step.
    fn settings(&self, step: StepId) -> String {
        let Some(op) = self.design.step(step).map(|s| &s.op) else { return String::new() };
        let mut out = String::new();
        let mut put = |key: &str, value: &str, about: &str| {
            if out.is_empty() {
                out += "Settings:\n";
            }
            let _ = writeln!(out, "  {key} = {value}{}", if about.is_empty() { String::new() } else { format!("  ({about})") });
        };
        match op {
            Op::Shape { shape } => {
                shape.fields().iter().for_each(|(f, l)| put(f, &tidy(shape.get(f).unwrap_or(0.0)), l));
                if matches!(shape.kind, Kind::Text | Kind::ScrewHole) {
                    put("text", &format!("\"{}\"", shape.text), "");
                }
                if shape.kind == Kind::Text {
                    put("font", &shape.font, "");
                }
            }
            Op::Feature { form: Form::Extrude { distance, back, taper, through, flip, both, .. }, .. } => {
                put("distance", distance, "");
                put("back", back, "how far it also goes the other way");
                put("taper", taper, "degrees, below 0 gets narrower toward the end");
                put("through", &through.to_string(), if *through && *both { "all the way through the body, to both sides" } else { "all the way through the body" });
                put("flip", &flip.to_string(), "the other way");
            }
            Op::Feature { form: Form::Revolve { angle, .. }, .. } => put("angle", angle, "degrees"),
            Op::Feature { form: Form::Loft { smooth, .. }, .. } => put("smooth", &smooth.to_string(), ""),
            Op::Edges { size, .. } => put("size", size, ""),
            Op::Shell { thickness, .. } => put("thickness", thickness, ""),
            Op::Plane { plane, .. } => {
                put("offset", &plane.offset, "");
                put("angle", &plane.angle, "degrees");
            }
            Op::Copies { how, .. } => match how {
                Copies::Mirror { offset, .. } => put("offset", offset, "where the mirror is"),
                Copies::Circle { x, y, count, angle, .. } => [("x", x), ("y", y), ("count", count), ("angle", angle)].iter().for_each(|(k, v)| put(k, v, "")),
                Copies::Row { count, gap, count2, gap2, .. } => [("count", count), ("gap", gap), ("count_y", count2), ("gap_y", gap2)].iter().for_each(|(k, v)| put(k, v, "")),
                Copies::Path { count, .. } => put("count", count, ""),
            },
            Op::Split { cut, .. } => {
                put("at", &tidy(cut.offset), "where the cut is");
                put("pegs", &cut.pegs.to_string(), "");
                put("peg_size", &tidy(cut.peg_size), "");
                put("clearance", &tidy(cut.clearance), "");
            }
            Op::ByColor { depth, .. } => put("depth", &tidy(*depth), ""),
            Op::Import { scale, .. } => put("scale", &tidy(*scale), ""),
            Op::Voronoi { cells, .. } => {
                CELL_KEYS.iter().zip(cells.formulas()).for_each(|((_, key, about), f)| put(key, f, about));
                let _ = write!(out, "{}", self.areas(step));
            }
            Op::Sketch { sketch, .. } => {
                for (id, r) in sketch.rules.iter() {
                    if let Some(s) = r.size.as_ref().filter(|s| !s.driven) {
                        put(&format!("d{id}"), &s.formula, &rule_name(&r.link));
                    }
                }
                let _ = write!(out, "{}", self.areas(step));
            }
            _ => {
                let Some(object) = op.object() else { return out };
                let state = self.object_state(step, object);
                for s in &state.settings {
                    let now = s.value.as_ref().map_or("nothing".into(), |v| self.value_text(v));
                    let mut about = self.setting_text(&s.setting, false);
                    s.result.iter().for_each(|r| about += &format!(", comes to {r}"));
                    s.problem.iter().for_each(|p| about += &format!(", problem: {p}"));
                    put(&s.setting.key, &now, &about);
                }
                if !state.presets.is_empty() {
                    let _ = writeln!(out, "Presets: {}", state.presets.join("; "));
                }
                match op {
                    Op::Keys { keys } => out += &keys_text(keys),
                    Op::Case { .. } => out += &self.case_text(step),
                    Op::Map { map } => {
                        let facts = self.shown.maps.get(&step).cloned().unwrap_or_default();
                        let m = map.area.middle();
                        let _ = writeln!(out, "Middle: {:.5}, {:.5}", m[0], m[1]);
                        facts.rows.iter().for_each(|(name, value)| _ = writeln!(out, "{name}: {value}"));
                        let _ = writeln!(out, "Only the person can choose another area, in the Maps mode.");
                    }
                    op if molecules::is_ours(op) => out += &self.molecule_text(step, object),
                    Op::Head { .. } => {
                        let rows = self.shown.heads.get(&step).map(|f| f.rows.clone()).unwrap_or_default();
                        rows.iter().for_each(|(name, value)| _ = writeln!(out, "{name}: {value}"));
                    }
                    _ => {}
                }
            }
        }
        out
    }

    pub(super) fn value_text(&self, v: &Given) -> String {
        match v {
            Given::On(on) => on.to_string(),
            Given::Color(c) => self.color_name(*c),
            Given::Picture { name, .. } => name.clone(),
            Given::Text(t) => t.clone(),
        }
    }

    fn setting_text(&self, s: &Setting, whole: bool) -> String {
        let kind = match &s.kind {
            Sort::Number { least, most, unit, whole } => format!("{least} to {most}{}{}", if unit.is_empty() { "".into() } else { format!(" {unit}") }, if *whole { ", whole" } else { "" }),
            Sort::Choice { options } => options.iter().map(|(k, n)| format!("{k}: {n}")).collect::<Vec<_>>().join(" | "),
            Sort::Switch => "true or false".into(),
            Sort::Text { longest, .. } => format!("up to {longest} letters"),
            Sort::Color { .. } => "a color".into(),
            Sort::Picture => "the full path of a PNG or JPG".into(),
            Sort::Data => "only the person can choose it, in its own mode".into(),
            Sort::Font => "a font".into(),
        };
        let mut out = format!("{}; {kind}", s.name);
        if whole {
            if let Some(v) = &s.start {
                out += &format!("; starts as {}", self.value_text(v));
            }
            if let Some((key, values)) = &s.when {
                out += &format!("; only when {key} is {}", values.iter().map(|v| self.value_text(v)).collect::<Vec<_>>().join(" or "));
            }
        }
        out
    }

    fn list_objects(&self, kind: Option<&str>) -> Made<String> {
        let shape_line = |k: Kind| {
            let s = Shape::new(k);
            let sizes: Vec<_> = s.fields().iter().map(|(f, l)| format!("{f} ({l}, starts as {})", tidy(s.get(f).unwrap_or(0.0)))).collect();
            let more = match k {
                Kind::Text => ", and text and font",
                Kind::ScrewHole => ", and text \"countersunk\", \"counterbore\", \"tight\" or nothing",
                _ => "",
            };
            format!("{}: {}{more}", if k == Kind::ScrewHole { "screw_hole".into() } else { k.name().to_lowercase() }, sizes.join(", "))
        };
        let maker_text = |m: &Maker| {
            let mut out = format!("{} \"{}\": {}\nSettings:\n", m.key, m.name, m.about);
            m.settings.iter().for_each(|s| _ = writeln!(out, "  {} ({}; {})", s.key, s.group, self.setting_text(s, true)));
            let presets: Vec<_> = m.presets.iter().map(|p| p.name).collect();
            if !presets.is_empty() {
                let _ = writeln!(out, "Presets: {}", presets.join("; "));
            }
            out
        };
        let Some(kind) = kind.map(plain) else {
            let mut out = String::from("Objects for add_object. Call this again with a key to see its settings.\n");
            MAKERS.iter().filter(|m| !m.place.is_empty() || m.key == ekcad_core::heads::MAKER).for_each(|m| _ = writeln!(out, "  {} \"{}\": {}", m.key, m.name, m.about));
            out += "\nWith tools of their own: keycaps (keycaps), keyboardCase (keyboard_case).\n\nShapes for add_shapes, with their sizes:\n";
            Kind::ALL.iter().for_each(|k| _ = writeln!(out, "  {}", shape_line(*k)));
            return Ok(out);
        };
        if let Some(m) = MAKERS.iter().find(|m| plain(m.key) == kind || plain(m.name) == kind) {
            return Ok(maker_text(m));
        }
        Kind::ALL.into_iter().find(|k| plain(k.name()) == kind).map(shape_line).ok_or_else(|| "There is no such object. Call list_objects without a kind for the list.".into())
    }

    fn case_text(&self, step: StepId) -> String {
        let Some(Op::Case { case }) = self.design.step(step).map(|s| &s.op) else { return String::new() };
        let b = &case.board;
        let mut out = format!("Board \"{}\", {} mm thick, {} switches", b.name, tidy(b.thickness), b.switches.iter().filter(|s| s.on).count());
        out += if b.sure || b.switches.is_empty() { ".\n" } else { ", which were only recognized by their holes. Ask the person whether that is right, then set switches_are_right.\n" };
        if let Some(caps) = case.caps {
            let _ = writeln!(out, "Its keycaps are s{caps}.");
        }
        if let Some(o) = planar::bounds(b.outline.iter().flatten()) {
            let _ = writeln!(out, "The board goes from {}, {} to {}, {} around its middle.", tidy(o[0].x), tidy(o[0].y), tidy(o[1].x), tidy(o[1].y));
        }
        for p in &b.parts {
            let _ = writeln!(out, "Part {} \"{}\" at {}, {}{}", p.name, p.label, tidy(p.at.x), tidy(p.at.y), if p.back { ", underneath" } else { "" });
        }
        for o in &case.openings {
            let _ = writeln!(out, "Opening {} \"{}\" in the {:?} at {}, {}: {} x {} mm, {} above the board", o.id, o.name, o.face, tidy(o.at.x), tidy(o.at.y), tidy(o.size.x), tidy(o.size.y), tidy(o.up));
        }
        for p in &case.posts {
            let _ = writeln!(out, "Post {} at {}, {}{}", p.id, tidy(p.at.x), tidy(p.at.y), if p.hole > 0.0 { format!(", for a hole of {}", tidy(p.hole)) } else { ", only a support".into() });
        }
        if let Some(f) = self.shown.cases.get(&step) {
            f.rows.iter().for_each(|(k, v)| _ = writeln!(out, "{k}: {v}"));
            f.clashes.iter().for_each(|c| _ = writeln!(out, "In the way at {}, {}: {}", tidy(c.at.x), tidy(c.at.y), c.text));
        }
        out
    }

    // ---- Pictures ----

    fn take_picture(&mut self, w: t::TakePicture) -> Made<Answer> {
        let only = w.only.as_ref().map(|i| self.body_ids(i)).transpose()?;
        let near = w.close_to.as_ref().map(|i| self.body_ids(i)).transpose()?;
        let side = |v: Option<u32>, usual: u32| v.unwrap_or(usual).clamp(200, 1600);
        let size = UVec2::new(side(w.width, 1000), side(w.height, 750));
        let (yaw, pitch, flat) = match (w.around, w.above) {
            (None, None) => {
                let quarter = std::f32::consts::FRAC_PI_2;
                let (yaw, pitch, flat) = match w.from.unwrap_or(Side::FrontRight) {
                    Side::Front => (-1.0, 0.0, true),
                    Side::Back => (1.0, 0.0, true),
                    Side::Left => (2.0, 0.0, true),
                    Side::Right => (0.0, 0.0, true),
                    Side::Top => (-1.0, 1.0, true),
                    Side::Bottom => (-1.0, -1.0, true),
                    Side::FrontLeft => (-1.4, 0.35, false),
                    Side::FrontRight => (-0.6, 0.35, false),
                    Side::BackLeft => (1.4, 0.35, false),
                    Side::BackRight => (0.6, 0.35, false),
                    Side::Below => (-0.6, -0.4, false),
                };
                (yaw * quarter, pitch * quarter, flat)
            }
            (yaw, pitch) => {
                let (yaw, pitch) = (yaw.unwrap_or(-55.0), pitch.unwrap_or(30.0));
                if !(yaw.is_finite() && pitch.is_finite()) {
                    return Err("The angles have to be numbers.".into());
                }
                (yaw.to_radians() as f32, pitch.clamp(-90.0, 90.0).to_radians() as f32, false)
            }
        };
        let wanted = |i: &&Item| match &only {
            Some(l) => l.contains(&i.id),
            None => !i.hidden && !i.used,
        };
        let items: Vec<&Item> = self.items.iter().filter(wanted).collect();
        let bounds = |l: &[&Item]| l.iter().map(|i| i.bounds).reduce(Aabb::union);
        let all = bounds(&items);
        let focus = match &near {
            Some(l) => bounds(&items.iter().copied().filter(|i| l.contains(&i.id)).collect::<Vec<_>>()),
            None => all,
        };
        let none = Aabb { min: Vec3::new(-60.0, -60.0, 0.0), max: Vec3::new(60.0, 60.0, 20.0) };
        let focus = focus.unwrap_or(none);
        let mut camera = Camera { yaw, pitch, flat, shift: 0.0, ..Camera::default() };
        camera.fit(focus.center(), (focus.size().length() / 2.0).max(1.0));
        let view = size.as_vec2();
        // Closer or further, until it fills the picture well.
        for _ in 0..6 {
            let corners = (0..8).map(|i| Vec3::new([focus.min.x, focus.max.x][i & 1], [focus.min.y, focus.max.y][i >> 1 & 1], [focus.min.z, focus.max.z][i >> 2]));
            let reach = corners.map(|p| camera.project(p, view).map_or(2.0, |p| ((p / view * 2.0 - 1.0).abs()).max_element())).fold(0.0, f32::max);
            camera.distance = (camera.distance * (reach / 0.88).clamp(0.3, 3.0)).clamp(1.0, 20_000.0);
        }
        let mut cut = Vec4::ZERO;
        if let Some(c) = &w.cut_open {
            let k = axis(c.axis);
            let b = all.unwrap_or(none);
            let place = c.at.map_or((b.min[k] + b.max[k]) / 2.0, |v| v as f32);
            // What is nearer to the eye goes.
            let toward = if camera.eye()[k] >= camera.target[k] { 1.0 } else { -1.0 } * if c.other_side { -1.0 } else { 1.0 };
            cut = (Vec3::AXES[k] * toward).extend(place * toward);
        }
        let mut f = Frame::default();
        handles::bed(&mut f.lines, self.output.bed);
        for i in &items {
            let mut style = Style { model: glam::Mat4::from(i.place.matrix().as_affine3()), ..Default::default() };
            if matches!(i.part.geom, Geom::Sculpt(_)) {
                style.look.w = 1.0;
            }
            if let Some(e) = &i.drawn.edges {
                f.edges.push((e, style));
            }
            if i.hole {
                style.look = Vec4::new(0.45, 1.0, 1.0, style.look.w);
                style.tint = Vec4::new(0.62, 0.65, 0.72, 0.85);
                f.clear.push((&i.drawn.model, style));
            } else {
                f.solids.push((&i.drawn.model, style));
            }
        }
        if only.is_none() {
            let steps = self.design.active().iter().filter(|s| !s.suppressed && features::drawing_hidden(&s.op) == Some(false));
            for d in steps.filter_map(|s| self.shown.sketches.get(&s.id)) {
                let mut ink = sketching::Ink { camera: &camera, size: view, plane: d.plane, out: &mut f.marks };
                d.sketch.curves.iter().filter(|c| !is_built_in(c.0)).for_each(|(c, _)| ink.curve(&d.sketch, c, 2.0, [150, 190, 245, 230]));
                let bars = d.outline.regions.iter().filter(|r| r.ink == Some(BARS) && d.outline.cells().is_some());
                bars.for_each(|r| features::fill(&mut f.marks, &d.plane, r, [120, 170, 240, 170]));
            }
        }
        let png = self.gpu.picture(&self.scene(&camera, view, cut), &f, size)?;
        let mut text = match (w.around, w.above, w.from) {
            (None, None, from) => format!("Seen from {}.", plain_side(from.unwrap_or(Side::FrontRight))),
            _ => format!("Seen from {}° around and {}° above.", yaw.to_degrees().round(), pitch.to_degrees().round()),
        };
        if items.is_empty() {
            text += " There is nothing to see.";
        }
        if w.cut_open.is_some() {
            text += " It is cut open.";
        }
        text += " The squares of the bed are 10 mm.";
        Ok(Answer { text, images: vec![lighting::base64(&png)], failed: false })
    }

    /// Turns the view so that new bodies can be seen, if they are outside it.
    fn show_new(&mut self, ids: &[BodyId]) {
        let quiet = self.signing.is_none() && self.moving.is_none() && self.tracking.is_none() && self.keying.is_none() && self.casing.is_none() && self.heading.is_none() && self.mapping.is_none() && self.molecules.is_none() && self.blocking.is_none() && self.lighting.is_none() && self.scripting.is_none();
        if !quiet || self.turning.is_some() {
            return;
        }
        let size = self.view_size();
        let seen = |i: &Item| {
            let corners = (0..8).map(|n| Vec3::new([i.bounds.min.x, i.bounds.max.x][n & 1], [i.bounds.min.y, i.bounds.max.y][n >> 1 & 1], [i.bounds.min.z, i.bounds.max.z][n >> 2]));
            corners.into_iter().all(|p| self.camera.project(p, size).is_some_and(|p| p.cmpge(Vec2::ZERO).all() && p.cmple(size).all()))
        };
        if self.items.iter().filter(|i| ids.contains(&i.id) && self.is_drawn(i)).all(seen) {
            return;
        }
        let now = self.camera;
        self.with(&[], |e| e.fit());
        let to = std::mem::replace(&mut self.camera, now);
        self.go_to(to);
    }

    // ---- Adding ----

    /// Puts bodies that were just made where they belong, and tells about them.
    /// Without a place they go beside what is there.
    fn settle_in(&mut self, ids: Vec<BodyId>, position: Option<Xyz>, told: String) -> Made<Next> {
        match position {
            Some(p) => self.put_at(&ids, &p)?,
            None => self.clear_of_others(&ids, &[]),
        }
        Ok(rebuilt(move |e| {
            e.show_new(&ids);
            Ok(done(format!("{told}\n{}", e.list_bodies(&ids))))
        }))
    }

    fn put_at(&mut self, ids: &[BodyId], p: &Xyz) -> Made<()> {
        let to = self.numbers(p)?;
        let b = self.box_of(ids)?;
        let now = [b[0][1], b[1][1], b[2][0]];
        let by = DVec3::from_array(std::array::from_fn(|k| to[k].map_or(0.0, |v| v - now[k])));
        self.with(ids, |e| e.transform(Placement::at(by)));
        Ok(())
    }

    fn clear_of_others(&mut self, ids: &[BodyId], beside: &[BodyId]) {
        let Ok(b) = self.box_of(ids) else { return };
        let meets = |i: &&Item| {
            let o = marks(&i.bounds);
            (0..3).all(|k| o[k][0] < b[k][2] - 1e-3 && o[k][2] > b[k][0] + 1e-3)
        };
        let others = || self.items.iter().filter(|i| !i.used && !i.hidden && !ids.contains(&i.id) && !beside.contains(&i.id));
        if others().any(|i| meets(&i)) {
            let right = others().map(|i| i.bounds.max.x as f64).fold(f64::MIN, f64::max);
            let by = DVec3::X * (right + 10.0 - b[0][0]).ceil();
            self.with(ids, |e| e.transform(Placement::at(by)));
        }
    }

    fn make_shapes(&mut self, w: t::AddShapes) -> Made<Next> {
        if w.shapes.is_empty() || w.shapes.len() > MOST_SHAPES {
            return Err(format!("Give 1 to {MOST_SHAPES} shapes."));
        }
        let mut ready = vec![];
        for s in &w.shapes {
            let kind = match s.kind {
                ShapeKind::Box => Kind::Box,
                ShapeKind::Cylinder => Kind::Cylinder,
                ShapeKind::Sphere => Kind::Sphere,
                ShapeKind::Cone => Kind::Cone,
                ShapeKind::Torus => Kind::Torus,
                ShapeKind::Wedge => Kind::Wedge,
                ShapeKind::Pyramid => Kind::Pyramid,
                ShapeKind::Prism => Kind::Prism,
                ShapeKind::Tube => Kind::Tube,
                ShapeKind::Text => Kind::Text,
                ShapeKind::Thread => Kind::Thread,
                ShapeKind::ScrewHole => Kind::ScrewHole,
            };
            let mut shape = Shape::new(kind);
            self.size_shape(&mut shape, &s.size)?;
            shape.text = s.text.clone().unwrap_or(shape.text);
            if let Some(f) = &s.font {
                shape.font = font(f)?;
            }
            let color = s.color.as_ref().map_or(Ok(self.paint), |c| self.inked(c))?;
            let out = Out { color: Some(color), hole: s.hole.unwrap_or(kind == Kind::ScrewHole), name: name(&s.name), ..Default::default() };
            ready.push((shape, out));
        }
        let mut ids = vec![];
        self.change(|d, _| ids = ready.into_iter().map(|(shape, out)| BodyId(d.add(Op::Shape { shape }, vec![out]), 0)).collect());
        Ok(rebuilt(move |e| {
            for (id, s) in ids.iter().zip(&w.shapes) {
                if let Some(r) = &s.rotation {
                    e.turn_to_angles(*id, r)?;
                }
                let zero = |a: &Option<Amount>| Some(a.clone().unwrap_or(Amount::Number(0.0)));
                // Something that is cut out goes down from where it is.
                let down = s.kind == ShapeKind::ScrewHole && s.position.as_ref().is_none_or(|p| p.z.is_none());
                let p = s.position.clone().unwrap_or_default();
                let p = Xyz { x: zero(&p.x), y: zero(&p.y), z: if down { None } else { zero(&p.z) } };
                e.put_at(&[*id], &p)?;
            }
            Ok(rebuilt(move |e| {
                e.show_new(&ids);
                Ok(done(format!("Added:\n{}", e.list_bodies(&ids))))
            }))
        }))
    }

    /// Dimensions by their key, or by the name that is shown for them.
    fn size_shape(&self, shape: &mut Shape, sizes: &Map<String, Value>) -> Made<()> {
        let fields = shape.fields();
        for (key, value) in sizes {
            let k = plain(key);
            let field = fields.iter().find(|(f, _)| plain(f) == k).or_else(|| {
                // A short name counts if it can only mean one of them.
                let one = |fits: &dyn Fn(&str) -> bool| {
                    let mut all = fields.iter().filter(|(_, l)| fits(&plain(l)));
                    all.next().filter(|_| all.next().is_none())
                };
                (!k.is_empty()).then(|| one(&|l| l == k).or_else(|| one(&|l| l.starts_with(&k))).or_else(|| one(&|l| k.len() > 3 && l.contains(&k)))).flatten()
            });
            let Some((field, _)) = field else {
                let list: Vec<_> = fields.iter().map(|(f, l)| format!("{f} ({l})")).collect();
                return Err(format!("A {} has no {key}. It has {}.", shape.kind.name().to_lowercase(), list.join(", ")));
            };
            shape.set(field, self.number(&amount(value)?)?);
        }
        Ok(())
    }

    fn make_object(&mut self, w: t::AddObject) -> Made<Next> {
        let wanted = plain(&w.kind);
        let maker = MAKERS.iter().find(|m| plain(m.key) == wanted || plain(m.name) == wanted).ok_or("There is no such object. list_objects has them.")?;
        let is_head = maker.key == ekcad_core::heads::MAKER;
        if maker.key == ekcad_core::molecule::MAKER {
            return Err("Only the person can choose a molecule, in the Molecule mode. After that, change_settings changes the model.".into());
        }
        if maker.key == ekcad_core::maps::MAKER {
            return Err("Only the person can make a map, in the Maps mode. After that, change_settings changes the model.".into());
        }
        if maker.place.is_empty() && !is_head {
            return Err(format!("Use the tool {} for this.", if maker.key == "keycaps" { "keycaps" } else { "keyboard_case" }));
        }
        let color = self.paint;
        let step = if is_head {
            let mut made = 0;
            self.with(&[], |e| made = e.new_head());
            made
        } else {
            let ids = self.with(&[], |e| e.add_object(maker.key, Placement::default(), color));
            ids.first().ok_or("This could not be added.")?.0
        };
        self.set_all(step, w.preset.as_deref(), &w.settings)?;
        Ok(rebuilt(move |e| {
            let ids = e.all_of(step);
            e.settle_in(ids, w.position, format!("Added s{step}. change_settings changes it."))
        }))
    }

    // ---- Settings ----

    /// Gives an object, a set of keys or a case other settings.
    fn set_all(&mut self, step: StepId, preset: Option<&str>, settings: &Map<String, Value>) -> Made<()> {
        let old = self.design.step(step).and_then(|s| s.op.object()).cloned().ok_or("This has no settings.")?;
        let maker = old.maker().ok_or("This version of EKCAD cannot change this object.")?;
        let mut new = old.clone();
        let mut file = None;
        if let Some(p) = preset {
            let own = self.presets.get(&old.maker).and_then(|l| l.iter().find(|n| plain(n) == plain(p))).cloned();
            let ready = maker.presets.iter().find(|m| plain(m.name) == plain(p)).map(|p| p.name.to_string());
            let (name, own) = match (ready, own) {
                (Some(n), _) => (n, false),
                (None, Some(n)) => (n, true),
                _ => return Err(format!("There is no preset called {p}. These are there: {}.", maker.presets.iter().map(|p| p.name).collect::<Vec<_>>().join("; "))),
            };
            new = self.changed_object(&new, ObjectEdit::Preset { name, own }).ok_or_else(|| self.refused())?.0;
        }
        let (next, picture) = self.with_settings(&new, settings)?;
        (new, file) = (next, picture.or(file));
        if new.maker == ekcad_core::molecule::MAKER && new.values.get(ekcad_core::molecule::OFF) != old.values.get(ekcad_core::molecule::OFF) {
            self.tidy_units(step, &mut new)?;
        }
        if new == old && file.is_none() {
            return Ok(());
        }
        let filaments = self.find_inks(Some(step), &old, &mut new);
        self.put_object(step, new, file, filaments, 0);
        Ok(())
    }

    /// The same settings with some of them changed, and the file of a new picture.
    pub(super) fn with_settings(&mut self, old: &Object, settings: &Map<String, Value>) -> Made<(Object, Option<FileBytes>)> {
        let maker = old.maker().ok_or("This version of EKCAD cannot change this object.")?;
        let (mut new, mut file) = (old.clone(), None);
        for (key, value) in settings {
            let k = plain(key);
            let s = maker.settings.iter().find(|s| plain(&s.key) == k).or_else(|| maker.settings.iter().find(|s| plain(&s.name) == k));
            let s = s.ok_or_else(|| format!("{} has no setting {key}. list_objects with \"{}\" has them all.", maker.name, maker.key))?;
            let edit = match &s.kind {
                Sort::Picture => ObjectEdit::Picture { key: s.key.clone(), path: whole_path(value.as_str().ok_or("A picture is the full path of a file.")?)? },
                Sort::Data => return Err(format!("Only the person can choose another {}, in its own mode.", s.name.to_lowercase())),
                _ => ObjectEdit::Set { key: s.key.clone(), value: self.given(s, value)? },
            };
            let (next, picture) = self.changed_object(&new, edit).ok_or_else(|| self.refused())?;
            (new, file) = (next, picture.or(file));
        }
        Ok((new, file))
    }

    fn refused(&mut self) -> String {
        self.state.warning.take().unwrap_or("This cannot be set.".into())
    }

    fn given(&self, s: &Setting, v: &Value) -> Made<Given> {
        let wrong = || format!("{} cannot be set to {v}. It takes: {}.", s.key, self.setting_text(s, false));
        Ok(match (&s.kind, v) {
            (Sort::Number { .. }, Value::Number(_) | Value::String(_)) => {
                let text = formula(&amount(v)?);
                s.number(&text, &self.design.parameters)?;
                Given::Text(text)
            }
            (Sort::Switch, Value::Bool(on)) => Given::On(*on),
            (Sort::Color { .. }, Value::String(_) | Value::Number(_)) => {
                let paint: Paint = serde_json::from_value(v.clone()).map_err(|_| wrong())?;
                Given::Color(self.inked(&paint)?)
            }
            (Sort::Choice { options }, Value::String(_) | Value::Number(_)) => {
                let text = v.as_str().map_or(v.to_string(), String::from);
                let found = options.iter().find(|o| o.0 == text).or_else(|| options.iter().find(|o| plain(&o.0) == plain(&text) || plain(&o.1) == plain(&text)));
                Given::Text(found.ok_or_else(wrong)?.0.clone())
            }
            (Sort::Font, Value::String(f)) => Given::Text(font(f)?),
            (Sort::Text { .. }, Value::String(t)) => Given::Text(t.clone()),
            (Sort::Text { .. }, Value::Number(n)) => Given::Text(n.to_string()),
            _ => return Err(wrong()),
        })
    }

    fn change_settings(&mut self, w: t::ChangeSettings) -> Made<Next> {
        let (step, _) = read_id(&w.id)?;
        self.has_step(step)?;
        if w.preset.is_none() && w.settings.is_empty() {
            return Err("Say what to change. get_details lists the settings.".into());
        }
        self.free(&self.all_of(step))?;
        if self.design.step(step).is_some_and(|s| s.op.object().is_some()) {
            return self.change_object(step, w.preset, w.settings);
        }
        if w.preset.is_some() {
            return Err("This has no presets.".into());
        }
        let mut new = self.design.clone();
        let names = new.parameters.clone();
        let nothing = |key: &str| format!("s{step} has no setting {key}. get_details lists what can be set.");
        for (key, value) in &w.settings {
            let text = || amount(value).map(|a| formula(&a));
            let number = || self.number(&amount(value)?);
            let on = || value.as_bool().ok_or_else(|| format!("{key} is true or false."));
            if let Op::Import { .. } = new.step(step).unwrap().op {
                if key != "scale" {
                    return Err(nothing(key));
                }
                let scale = number()?;
                self.set_import(step, scale);
                new = self.design.clone();
                continue;
            }
            // Worked out when a cut is switched to all the way through.
            let both_ways = match &new.step(step).unwrap().op {
                Op::Feature { form, join: Join::Cut, target: Some(t) } if key == "through" => form.profiles().first().is_some_and(|p| self.cut_ways(p.sketch, *t).is_ok_and(|w| w.1)),
                _ => false,
            };
            match &mut new.step_mut(step).unwrap().op {
                Op::Shape { shape } => match key.as_str() {
                    "text" => shape.text = value.as_str().ok_or("text has to be text.")?.into(),
                    "font" => shape.font = font(value.as_str().ok_or("font is the name of a font.")?)?,
                    _ => self.size_shape(shape, &Map::from_iter([(key.clone(), value.clone())]))?,
                },
                Op::Feature { form: Form::Extrude { distance, back, taper, through, flip, both, .. }, .. } => match key.as_str() {
                    "distance" => *distance = text()?,
                    "back" => *back = text()?,
                    "taper" => *taper = text()?,
                    "through" => {
                        *both = if *through { *both } else { both_ways };
                        *through = on()?;
                    }
                    "flip" => (*flip, *both) = (on()?, false),
                    _ => return Err(nothing(key)),
                },
                Op::Feature { form: Form::Revolve { angle, .. }, .. } if key == "angle" => *angle = text()?,
                Op::Feature { form: Form::Loft { smooth, .. }, .. } if key == "smooth" => *smooth = on()?,
                Op::Edges { size, .. } if key == "size" => *size = text()?,
                Op::Shell { thickness, .. } if key == "thickness" => *thickness = text()?,
                Op::Plane { plane, .. } if key == "offset" => plane.offset = text()?,
                Op::Plane { plane, .. } if key == "angle" => plane.angle = text()?,
                Op::Copies { how, .. } => {
                    let key = match key.as_str() {
                        "count_y" => "count2",
                        "gap_y" => "gap2",
                        k => k,
                    };
                    let known: &[&str] = match how {
                        Copies::Mirror { .. } => &["offset"],
                        Copies::Circle { .. } => &["x", "y", "count", "angle"],
                        Copies::Row { .. } => &["count", "gap", "count2", "gap2"],
                        Copies::Path { .. } => &["count"],
                    };
                    if !known.contains(&key) {
                        return Err(nothing(key));
                    }
                    set_copies(how, key, text()?);
                }
                Op::Split { cut, .. } => match key.as_str() {
                    "at" => cut.offset = number()?,
                    "pegs" => cut.pegs = on()?,
                    "peg_size" => cut.peg_size = number()?,
                    "clearance" => cut.clearance = number()?,
                    _ => return Err(nothing(key)),
                },
                Op::ByColor { depth, .. } if key == "depth" => *depth = number()?,
                Op::Voronoi { cells, .. } => {
                    let k = CELL_KEYS.iter().find(|k| k.1 == key).ok_or_else(|| nothing(key))?.0;
                    *cells.formula_mut(k).ok_or_else(|| nothing(key))? = text()?;
                }
                Op::Sketch { sketch, .. } => {
                    let id: Id = key.strip_prefix('d').and_then(|k| k.parse().ok()).ok_or_else(|| nothing(key))?;
                    sketch.set_formula(id, &text()?, &names)?;
                }
                _ => return Err(nothing(key)),
            }
        }
        self.change(|d, _| *d = new);
        Ok(rebuilt(move |e| {
            let list = e.list_bodies(&e.all_of(step));
            Ok(done(format!("Changed s{step}.\n{list}\n{}", e.settings(step))))
        }))
    }

    fn change_object(&mut self, step: StepId, preset: Option<String>, settings: Map<String, Value>) -> Made<Next> {
        let mut caps = self.caps_on_cases(|s, c| s == step || c.caps == Some(step));
        let (was, rev) = (self.apart_now(step), self.rev);
        self.set_all(step, preset.as_deref(), &settings)?;
        // Caps cannot stay on a case that is taken apart, and go along with one
        // that gets another shape.
        if self.apart_now(step) != was {
            let how = self.caps_with(step);
            caps.iter_mut().filter(|c| c.0 == step).for_each(|c| c.1.how = how.unwrap_or(c.1.how));
        }
        let same = self.rev == rev;
        Ok(rebuilt(move |e| {
            let notes = if same { String::new() } else { e.put_caps_back(caps)? };
            Ok(rebuilt(move |e| Ok(done(format!("Changed s{step}.\n{notes}{}\n{}", e.list_bodies(&e.all_of(step)), e.settings(step))))))
        }))
    }

    /// The caps that are in their place on a case or in front of it now.
    fn caps_on_cases(&mut self, which: impl Fn(StepId, &ekcad_core::case::Case) -> bool) -> Vec<(StepId, Caps)> {
        let cases: Vec<StepId> = self.design.active().iter().filter(|s| s.alive() && matches!(&s.op, Op::Case { case } if which(s.id, case))).map(|s| s.id).collect();
        cases.into_iter().filter_map(|s| Some((s, self.caps_now(s)?))).collect()
    }

    /// Puts them in the same place again after a change.
    fn put_caps_back(&mut self, caps: Vec<(StepId, Caps)>) -> Made<String> {
        let mut notes = String::new();
        for (case, c) in caps {
            if !self.put_caps(case, &c, false)? {
                let _ = writeln!(notes, "The person locked the keycaps of s{case}, so they stayed where they were.");
            }
        }
        Ok(notes)
    }

    fn apart_now(&mut self, step: StepId) -> bool {
        let mut apart = false;
        if matches!(self.design.step(step).map(|s| &s.op), Some(Op::Case { .. })) {
            self.with_case(Some(step), |e| apart = e.is_apart());
        }
        apart
    }

    // ---- Changing bodies ----

    fn change_bodies(&mut self, w: t::ChangeBodies) -> Made<Next> {
        let ids = self.body_ids(&w.ids)?;
        if w.locked != Some(false) {
            self.free(&ids)?;
        }
        if w.name.is_some() && ids.len() > 1 {
            return Err("Only one body can get a name at a time.".into());
        }
        let color = w.color.as_ref().map(|c| self.inked(c)).transpose()?;
        let new_name = w.name.as_ref().map(|_| name(&w.name));
        self.change(|d, _| {
            for id in &ids {
                let Some(o) = d.out_mut(*id) else { continue };
                o.name = new_name.clone().unwrap_or(std::mem::take(&mut o.name));
                (o.hole, o.hidden, o.locked) = (w.hole.unwrap_or(o.hole), w.hidden.unwrap_or(o.hidden), w.locked.unwrap_or(o.locked));
            }
        });
        match (color, w.face) {
            (Some(c), None) => {
                // The lock is only about later changes.
                let locked: Vec<bool> = ids.iter().map(|id| self.design.out(*id).is_some_and(|o| o.locked)).collect();
                let lock = |d: &mut Design, on: bool| ids.iter().zip(&locked).filter(|l| *l.1).for_each(|(id, _)| _ = d.out_mut(*id).map(|o| o.locked = on));
                lock(&mut self.design, false);
                self.with(&ids, |e| e.set_color(c));
                self.change(|d, _| lock(d, true));
            }
            (Some(c), Some(face)) => {
                let [id] = ids[..] else { return Err("Name one body to color a face of it.".into()) };
                if self.there(id)?.part.faces.len() <= face as usize {
                    return Err(format!("{} has no face {face}. get_details lists its faces.", self.label(id)));
                }
                self.paint = c;
                self.color_face(id, face);
            }
            (None, Some(_)) => return Err("Say which color the face gets.".into()),
            _ => {}
        }
        Ok(rebuilt(move |e| Ok(done(format!("Changed:\n{}", e.list_bodies(&ids))))))
    }

    fn turn_to_angles(&mut self, id: BodyId, to: &Xyz) -> Made<()> {
        let to = self.numbers(to)?;
        let i = self.there(id)?;
        let r = i.place.rot.to_euler(EulerRot::ZYX);
        let now = [r.2, r.1, r.0];
        let [x, y, z] = std::array::from_fn(|k| to[k].map_or(now[k], f64::to_radians));
        let turn = DQuat::from_euler(EulerRot::ZYX, z, y, x) * i.place.rot.inverse();
        let by = turn_about(i.bounds.center().as_dvec3(), turn);
        self.with(&[id], |e| e.transform(by));
        Ok(())
    }

    fn place_bodies(&mut self, w: t::PlaceBodies) -> Made<Next> {
        let ids = self.body_ids(&w.ids)?;
        self.free(&ids)?;
        ids.iter().try_for_each(|id| self.there(*id).map(|_| ()))?;
        if ids.len() > 1 && (w.size.is_some() || w.scale.is_some() || w.rotation.is_some()) {
            return Err("size, scale and rotation are for one body. Use turn_by to turn several together, or combine them first.".into());
        }
        if let Some(s) = &w.size {
            let to = self.numbers(s)?;
            let i = self.there(ids[0])?;
            let (b, scale) = (i.part.bounds, i.place.scale);
            let mut by = [1.0; 3];
            for k in 0..3 {
                if let Some(v) = to[k] {
                    by[k] = v / (b.size()[k] as f64 * scale);
                    if !(v > 0.0 && (0.001..=1000.0).contains(&by[k])) {
                        return Err("Sizes have to be above 0.".into());
                    }
                }
            }
            let foot = Vec3::new(b.center().x, b.center().y, b.min.z).as_dvec3();
            self.with(&ids, |e| e.stretch(by, foot));
            // A stretched body is a new step, which has the old one inside.
            let id = ids[0];
            let user = self.design.user_of(id).filter(|u| matches!(self.design.step(*u).map(|s| &s.op), Some(Op::Stretch { .. })));
            let id = user.map_or(id, |u| BodyId(u, 0));
            return Ok(rebuilt(move |e| {
                let i = e.there(id)?;
                let now = i.part.bounds.size().as_dvec3() * i.place.scale;
                if (0..3).any(|k| to[k].is_some_and(|v| (v - now[k]).abs() > 0.02 + v * 1e-3)) {
                    return Err(format!("This shape keeps its proportions, so it would become {} mm. Give a size that fits those, or make an oval from a sketch.", three(now.to_array(), " x ")));
                }
                e.place_rest(vec![id], w)
            }));
        }
        self.place_rest(ids, w)
    }

    fn place_rest(&mut self, ids: Vec<BodyId>, w: t::PlaceBodies) -> Made<Next> {
        if let Some(s) = &w.scale {
            let s = self.number(s)?;
            if !(0.001..=1000.0).contains(&s) {
                return Err("The scale must be between 0.001 and 1000.".into());
            }
            self.with(&ids, |e| e.edit(Command::SetScale { value: s }));
        }
        if let Some(r) = &w.rotation {
            self.turn_to_angles(ids[0], r)?;
        }
        if let Some(r) = &w.turn_by {
            let [x, y, z] = self.numbers(r)?.map(|v| v.unwrap_or(0.0).to_radians());
            let b = self.box_of(&ids)?;
            let center = DVec3::new(b[0][1], b[1][1], b[2][1]);
            self.with(&ids, |e| e.transform(turn_about(center, DQuat::from_euler(EulerRot::ZYX, z, y, x))));
        }
        if let Some(a) = &w.align {
            self.with(&ids, |e| e.align(axis(a.axis), a.to as usize));
        }
        if let Some(p) = &w.position {
            self.put_at(&ids, p)?;
        }
        if let Some(by) = &w.move_by {
            let by = DVec3::from(self.numbers(by)?.map(|v| v.unwrap_or(0.0)));
            self.with(&ids, |e| e.transform(Placement::at(by)));
        }
        if w.on_bed {
            let low = self.box_of(&ids)?[2][0];
            self.with(&ids, |e| e.transform(Placement::at(DVec3::NEG_Z * low)));
        }
        Ok(rebuilt(move |e| {
            e.show_new(&ids);
            Ok(done(format!("Placed:\n{}", e.list_bodies(&ids))))
        }))
    }

    fn copy_bodies(&mut self, w: t::CopyBodies) -> Made<Next> {
        let ids = self.body_ids(&w.ids)?;
        if w.how == CopyHow::Copy {
            let count = self.number_or(&w.count, 1.0)?.round();
            if !(count >= 1.0 && count * ids.len() as f64 <= MOST_COPIES as f64) {
                return Err(format!("At most {MOST_COPIES} bodies can be copied at once."));
            }
            let b = self.box_of(&ids)?;
            let by = match &w.by {
                Some(by) => DVec3::from(self.numbers(by)?.map(|v| v.unwrap_or(0.0))),
                None => DVec3::X * (b[0][2] - b[0][0] + 5.0),
            };
            let all = self.with_empty(&ids);
            let mut new = vec![];
            self.change(|d, s| {
                s.clear();
                let outer: Vec<_> = all.iter().map(|&id| outer(d, id)).collect();
                for n in 1..=count as usize {
                    let copies = d.duplicate(&all);
                    for (id, outer) in copies.iter().zip(&outer) {
                        if let Some(o) = d.out_mut(*id) {
                            o.place = Placement::at(by * n as f64).then(outer).then(&o.place);
                        }
                    }
                    new.extend(all.iter().zip(copies).filter(|(old, _)| ids.contains(old)).map(|c| c.1));
                }
                // The places of a case that are empty now are found by this.
                s.extend(&new);
            });
            return Ok(rebuilt(move |e| {
                e.show_new(&new);
                Ok(done(format!("Copied:\n{}", e.list_bodies(&new))))
            }));
        }
        let [input] = ids[..] else { return Err("This repeats one body. Combine several first.".into()) };
        self.unused(&[input])?;
        self.free(&[input])?;
        let bed = || On::Plane(Placement::default());
        let count = |a: &Option<Amount>| a.as_ref().map(formula).ok_or("Say how many there are in the end, with count.");
        let how = match w.how {
            CopyHow::Mirror => Copies::Mirror { on: On::Plane(flat(w.across.unwrap_or(Flat::Side), 0.0)), offset: formula_or(&w.offset, "0") },
            CopyHow::Circle => Copies::Circle { on: bed(), x: formula_or(&w.x, "0"), y: formula_or(&w.y, "0"), edge: None, count: count(&w.count)?, angle: formula_or(&w.angle, "360") },
            _ => {
                let b = self.box_of(&[input])?;
                let gap = |k: usize| tidy(b[k][2] - b[k][0] + 5.0);
                Copies::Row { on: bed(), count: count(&w.count)?, gap: formula_or(&w.gap, &gap(0)), count2: formula_or(&w.count_y, "1"), gap2: formula_or(&w.gap_y, &gap(1)) }
            }
        };
        let hole = self.design.out(input).is_some_and(|o| o.hole);
        let mut step = 0;
        self.change(|d, _| step = d.add(Op::Copies { input, how, join: w.join }, vec![Out { hole, ..Default::default() }]));
        Ok(rebuilt(move |e| {
            let new = e.all_of(step);
            e.show_new(&new);
            Ok(done(format!("Made s{step}, which now has {}:\n{}", e.label(input), e.list_bodies(&new))))
        }))
    }

    fn combine_bodies(&mut self, w: t::CombineBodies) -> Made<Next> {
        let ids = self.body_ids(&w.ids)?;
        self.free(&ids)?;
        if w.how == CombineHow::Ungroup {
            if let Some(id) = ids.iter().find(|id| self.combine_of(**id).is_none()) {
                return Err(format!("{} is not a combined body.", self.label(*id)));
            }
            let new = self.with(&ids, |e| e.edit(Command::Ungroup));
            return Ok(rebuilt(move |e| Ok(done(format!("Taken apart:\n{}", e.list_bodies(&new))))));
        }
        self.unused(&ids)?;
        if ids.len() < 2 {
            return Err("It takes two or more bodies.".into());
        }
        let kind = match w.how {
            CombineHow::Subtract => Combine::Subtract,
            CombineHow::Intersect => Combine::Intersect,
            _ => Combine::Group,
        };
        let is_hole = |id: &BodyId| self.design.out(*id).is_some_and(|o| o.hole);
        let amount = |id: BodyId| self.item(id).map_or(0.0, |i| i.drawn.amounts.get_or_init(|| (i.part.volume(), i.part.area())).0 * i.place.scale.powi(3));
        // Holes together are still a hole.
        let hole = kind == Combine::Group && ids.iter().all(is_hole);
        let (tools, solid): (Vec<BodyId>, Vec<BodyId>) = match kind {
            Combine::Subtract => (ids[1..].to_vec(), vec![ids[0]]),
            Combine::Group if !hole => ids.iter().partition(|id| is_hole(id)),
            _ => (vec![], vec![]),
        };
        let before = match solid[..] {
            [one] if !tools.is_empty() => Some((amount(one), tools.iter().map(|t| amount(*t)).sum::<f64>())),
            _ => None,
        };
        let (count, out) = (ids.len(), Out { name: name(&w.name), hole, ..Default::default() });
        let mut step = 0;
        self.change(|d, _| step = d.add(Op::Combine { kind, inputs: ids }, vec![out]));
        Ok(rebuilt(move |e| {
            let id = BodyId(step, 0);
            let mut told = format!("Made one body from {count}:\n{}", e.list_bodies(&[id]));
            if let (Some((solid, tools)), Some(i)) = (before, e.item(id)) {
                let gone = solid - i.part.volume() * i.place.scale.powi(3);
                if gone < tools * 0.05 {
                    let _ = write!(told, "\nOnly {} mm³ of the {} mm³ that should be cut out were inside the body. Look at whether they are in the right place.", tidy(gone.max(0.0)), tidy(tools));
                }
            }
            Ok(done(told))
        }))
    }

    fn split_body(&mut self, w: t::SplitBody) -> Made<Next> {
        let id = self.one_body(&w.id)?;
        self.free(&[id])?;
        self.unused(&[id])?;
        let Some(across) = w.axis else {
            if w.at.is_some() || w.pegs {
                return Err("To cut the body, also give the axis.".into());
            }
            let part = self.there(id)?.part.clone();
            if ekcad_core::pieces::split(&part, 2)?.1 < 2 {
                return Err(format!("{} is one piece. Give an axis to cut it.", self.label(id)));
            }
            let new = self.with(&[id], |e| e.edit(Command::Separate));
            return Ok(rebuilt(move |e| Ok(done(format!("Split:\n{}", e.list_bodies(&new))))));
        };
        let k = axis(across);
        let b = self.box_of(&[id])?;
        let offset = self.number_or(&w.at, b[k][1])?;
        if !(offset > b[k][0] && offset < b[k][2]) {
            return Err(format!("The body goes from {} to {} there, so this does not cut it.", tidy(b[k][0]), tidy(b[k][2])));
        }
        let cut = Cut { axis: k as u8, offset, pegs: w.pegs, peg_size: self.number_or(&w.peg_size, 4.0)?, clearance: self.number_or(&w.clearance, 0.15)? };
        let new = self.with(&[id], |e| e.edit(Command::Split { cut }));
        Ok(rebuilt(move |e| Ok(done(format!("Split:\n{}", e.list_bodies(&new))))))
    }

    // ---- Sketches and solids ----

    fn face_of(&self, id: BodyId, face: &FaceName) -> Made<u32> {
        let i = self.there(id)?;
        if i.part.faces.is_empty() {
            return Err(format!("{} is a mesh, which has no faces to use.", self.label(id)));
        }
        match face {
            FaceName::Number(n) if (*n as usize) < i.part.faces.len() => Ok(*n),
            FaceName::Number(n) => Err(format!("{} has no face {n}. get_details lists its faces.", self.label(id))),
            FaceName::Side(s) => {
                let Some(way) = side_way(s) else {
                    return plain(s).parse().map(FaceName::Number).map_err(|_| format!("{s} is not a side.")).and_then(|n| self.face_of(id, &n));
                };
                let far = |f: &ekcad_core::geom::Face| i.place.point(f.center.as_dvec3()).dot(way);
                let faces = i.part.faces.iter().enumerate().filter(|(_, f)| f.flat && (i.place.rot * f.normal.as_dvec3()).dot(way) > 0.999);
                let best = faces.max_by(|a, b| far(a.1).total_cmp(&far(b.1)));
                best.map(|f| f.0 as u32).ok_or_else(|| format!("{} has no flat face on that side.", self.label(id)))
            }
        }
    }

    /// The flat face of a mesh that is seen from one side.
    fn face_on_mesh(&self, i: &Item, side: &FaceName, at: Option<[f64; 3]>, uneven: Option<f64>) -> Made<FaceRef> {
        let name = self.label(i.id);
        let way = match side {
            FaceName::Side(s) => side_way(s),
            FaceName::Number(_) => None,
        }
        .ok_or_else(|| format!("{name} is a mesh, so its faces have no numbers. Give top, bottom, front, back, left or right, and at for a place."))?;
        let uneven = uneven.unwrap_or(UNEVEN);
        if !(0.001..=1.0).contains(&uneven) {
            return Err("uneven is from 0.001 to 1 mm.".into());
        }
        let back = i.place.inverse();
        let (tri, spot) = match at {
            // As for solids, the one that is farthest out on that side.
            None => i.part.outermost(back.rot * way).ok_or_else(|| format!("{name} has no flat face on that side. Give at for a place on it."))?,
            Some(at) => {
                let at = DVec3::from(at);
                if !at.is_finite() {
                    return Err("at is [x, y, z] in mm.".into());
                }
                let (low, high) = (i.bounds.min.as_dvec3(), i.bounds.max.as_dvec3());
                // From just above the place, or from outside if that is in the body or below.
                let outside = at + way * ((if way.max_element() > 0.5 { high } else { low } - at).dot(way).max(0.0) + 1.0);
                let look = |from: DVec3| i.part.hit(back.point(from).as_vec3(), (back.rot * -way).as_vec3()).map(|h| (h, from));
                let facing = |h: &((f32, Vec3, u32), DVec3)| (i.place.rot * h.0.1.as_dvec3()).dot(way) > 0.0;
                let ((far, _, tri), from) = look(at + way * 0.5).filter(facing).or_else(|| look(outside)).ok_or_else(|| format!("{name} has nothing at that place."))?;
                (tri, back.point(from - way * far as f64 * i.place.scale).as_vec3())
            }
        };
        let mark = Mark::new(&i.part, spot, uneven / i.place.scale, None);
        let patch = i.part.patch_at(tri, &mark).ok_or("No flat face can be made there.")?;
        Ok(FaceRef::made(mark, &patch))
    }

    /// A flat face to draw on, which way is right on it, and its plane now.
    fn flat_face(&self, f: &t::OnFace) -> Made<(BodyId, FaceRef, DVec3, Placement)> {
        let id = self.one_body(&f.body)?;
        self.unused(&[id])?;
        let i = self.there(id)?;
        let (mark, normal) = if i.part.is_solid() {
            if f.at.is_some() || f.uneven.is_some() {
                return Err("at and uneven are only for meshes. Give the number of the face from get_details.".into());
            }
            let n = self.face_of(id, &f.face)?;
            let face = &i.part.faces[n as usize];
            if !face.flat {
                return Err("This face is not flat.".into());
            }
            (FaceRef::new(&i.part.faces, n), face.normal.as_dvec3())
        } else {
            let made = self.face_on_mesh(i, &f.face, f.at, f.uneven)?;
            let patch = made.mark.as_ref().and_then(|m| i.part.patch(m, made.normal)).ok_or("This face cannot be drawn on.")?;
            (made, patch.normal)
        };
        let right = i.place.rot.inverse() * level(i.place.rot * normal);
        let last = plane_on(&i.part, &mark, right, &i.place).ok_or("This face cannot be drawn on.")?;
        Ok((id, mark, right, last))
    }

    fn make_pattern(&mut self, w: t::DrawPattern) -> Made<Next> {
        let source = match (&w.on_face, &w.sketch) {
            (Some(f), None) => {
                let (body, face, right, last) = self.flat_face(f)?;
                Pattern::Face { body, face, right, last, areas: vec![] }
            }
            (None, Some(s)) => {
                let of = self.sketch_id(s)?;
                Pattern::Areas { of: self.profile(of, w.areas.as_ref())? }
            }
            _ => return Err("Give either on_face or a sketch to fill.".into()),
        };
        let mut cells = Cells::default();
        for (new, old) in [&w.cell_size, &w.bar_width, &w.border, &w.rounding, &w.evenness, &w.variation].into_iter().zip(cells.formulas_mut()) {
            if let Some(a) = new {
                self.worth(a)?;
                *old = formula(a);
            }
        }
        let name = match name(&w.name) {
            n if n.is_empty() => "Voronoi".into(),
            n => n,
        };
        let mut step = 0;
        self.change(|d, _| {
            step = d.add(Op::Voronoi { name, hidden: false, source: Some(source), cells }, vec![]);
            features::hide_used(d, step);
        });
        Ok(rebuilt(move |e| Ok(done(format!("Drew the pattern s{step}. Use it with make_solid.\n{}", e.areas(step))))))
    }

    fn make_sketch(&mut self, w: t::DrawSketch) -> Made<Next> {
        let mut shift = DVec2::ZERO;
        let on = match &w.on_face {
            Some(f) => {
                let (id, mark, right, last) = self.flat_face(f)?;
                let i = self.there(id)?;
                // 0, 0 is the middle of the face, which is easier to know.
                shift = match mark.find(&i.part.faces).filter(|_| mark.mark.is_none()) {
                    Some(n) => middle_of_face(&i.part, &i.place, n, &last),
                    None => middle_of_rims(&i.part, &mark, &i.place, &last),
                };
                On::Face { body: id, face: mark, right, last }
            }
            None => On::Plane(flat(w.on.unwrap_or(Flat::Bed), self.number_or(&w.offset, 0.0)?)),
        };
        if w.shapes.is_empty() || w.shapes.len() > 200 {
            return Err("Give 1 to 200 shapes to draw.".into());
        }
        let corners = |s: &Drawn| match s {
            Drawn::Outline { points, corner_radius, .. } => points.len() * if corner_radius.is_some() { 4 } else { 1 },
            Drawn::Path { points, .. } => points.len(),
            _ => 0,
        };
        if w.shapes.iter().map(corners).sum::<usize>() > 3000 {
            return Err("These are too many points for one sketch. Use fewer, or several sketches.".into());
        }
        if w.shapes.iter().any(|s| matches!(s, Drawn::Outline { points, corner_radius: Some(_), .. } if points.len() > 120)) {
            return Err("An outline with rounded corners can have 120 points. Use fewer, or leave corner_radius out.".into());
        }
        let names = self.design.parameters.clone();
        let plane = match &on {
            On::Plane(p) | On::Face { last: p, .. } | On::Work { last: p, .. } => *p,
        };
        let mut sketch = Sketch::default();
        if let Err(all) = sketch.attempt(&names, |k| w.shapes.iter().try_for_each(|s| self.draw_one(k, s, shift, &plane))) {
            // Each one alone, to know which one does not work.
            for (n, s) in w.shapes.iter().enumerate() {
                Sketch::default().attempt(&names, |k| self.draw_one(k, s, shift, &plane)).map_err(|e| format!("Shape {} does not work. {e}", n + 1))?;
            }
            return Err(all);
        }
        let name = match name(&w.name) {
            n if n.is_empty() => format!("Sketch {}", self.design.steps.iter().filter(|s| matches!(s.op, Op::Sketch { .. })).count() + 1),
            n => n,
        };
        let mut step = 0;
        self.change(|d, _| step = d.add(Op::Sketch { name, hidden: false, on, sketch }, vec![]));
        Ok(rebuilt(move |e| {
            let place = e.shown.sketches.get(&step).map(|d| {
                let zero = d.plane.point(e.middle_of(step).extend(0.0));
                let way = |v: DVec3| way_name(d.plane.rot * v).replace("facing ", "");
                format!("Its 0, 0 is at {}. Its x goes to: {}. Its y goes to: {}. Solids go to: {}.", at(zero.to_array()), way(DVec3::X), way(DVec3::Y), way(DVec3::Z))
            });
            Ok(done(format!("Drew the sketch s{step}. {}\n{}", place.unwrap_or_default(), e.areas(step))))
        }))
    }

    fn draw_one(&self, s: &mut Sketch, shape: &Drawn, shift: DVec2, plane: &Placement) -> Made<()> {
        let some = |v: f64, what: &str| if v > 0.0 { Ok(v) } else { Err(format!("{what} has to be above 0.")) };
        // The middle of the sketch is a point that never moves.
        let spot = |s: &mut Sketch, x: &Option<Amount>, y: &Option<Amount>| -> Made<Id> {
            let p = shift + DVec2::new(self.number_or(x, 0.0)?, self.number_or(y, 0.0)?);
            if p == DVec2::ZERO {
                return Ok(ORIGIN);
            }
            let id = s.point(p);
            s.rule(Rule::Fixed(id, p));
            Ok(id)
        };
        let points = |list: &[[f64; 2]], least: usize| {
            let ok = (least..=400).contains(&list.len()) && list.iter().flatten().all(|v| v.is_finite() && v.abs() < 10_000.0);
            if ok { Ok(list.iter().map(|p| shift + DVec2::from(*p)).collect::<Vec<_>>()) } else { Err(format!("It takes {least} to 400 points.")) }
        };
        match shape {
            Drawn::Rectangle { x, y, width, height, corner_radius } => {
                let half = DVec2::new(some(self.worth(width)?, "The width")?, some(self.worth(height)?, "The height")?) / 2.0;
                let middle = spot(s, x, y)?;
                let m = s.at(middle);
                let (p, q) = (s.point(m - half), s.point(m + half));
                let corners = {
                    let lines = s.rectangle(p, q);
                    let r = s.ends(lines[0]).map(|e| e.1).unwrap_or(p);
                    let t = s.ends(lines[2]).map(|e| e.1).unwrap_or(q);
                    [p, r, q, t]
                };
                s.dimension(Rule::Across(p, q), formula(width), m - DVec2::Y * (half.y + 4.0));
                s.dimension(Rule::Up(p, q), formula(height), m + DVec2::X * (half.x + 4.0));
                if let Some(r) = corner_radius {
                    let v = some(self.worth(r)?, "The corner radius")?;
                    for c in corners {
                        s.round_corner(c, v, &formula(r))?;
                    }
                }
                let diagonal = s.line(p, q);
                s.curves.get_mut(diagonal).ok_or("This rectangle does not work.")?.construction = true;
                s.rule(Rule::Midpoint(middle, diagonal));
            }
            Drawn::Circle { x, y, diameter } => {
                let d = some(self.worth(diameter)?, "The diameter")?;
                let center = spot(s, x, y)?;
                let c = s.curve(Curve::Circle { center, radius: d / 2.0 });
                let label = s.at(center) + DVec2::splat(d / 2.0);
                s.dimension(Rule::Diameter(c), formula(diameter), label);
            }
            Drawn::Polygon { x, y, sides, diameter, angle } => {
                if !(3..=64).contains(sides) {
                    return Err("A polygon has 3 to 64 sides.".into());
                }
                let d = some(self.number(diameter)?, "The diameter")?;
                let center = spot(s, x, y)?;
                let way = DVec2::from_angle(self.number_or(angle, 0.0)?.to_radians());
                let corner = s.point(s.at(center) + way * d / 2.0);
                s.rule(Rule::Fixed(corner, s.at(corner)));
                s.polygon(center, corner, *sides as usize);
            }
            Drawn::Slot { from, to, width } => {
                let w = some(self.worth(width)?, "The width")?;
                let ends = points(&[*from, *to], 2)?;
                if ends[0].distance(ends[1]) < 1e-6 {
                    return Err("The ends of a slot have to be apart.".into());
                }
                let [m, n] = [ends[0], ends[1]].map(|p| {
                    let id = s.point(p);
                    s.rule(Rule::Fixed(id, p));
                    id
                });
                let [arc, ..] = s.slot(m, n, w / 2.0);
                s.dimension(Rule::Radius(arc), format!("({}) / 2", formula(width)), ends[0]);
            }
            Drawn::Outline { points: list, smooth, corner_radius } => {
                let mut list = points(list, 3)?;
                if list[0].distance(list[list.len() - 1]) < 1e-6 {
                    list.pop();
                }
                let ids: Vec<Id> = list.iter().map(|p| s.point(*p)).collect();
                if *smooth {
                    s.curve(Curve::Spline { through: ids, closed: true });
                    return Ok(());
                }
                (0..ids.len()).for_each(|i| _ = s.line(ids[i], ids[(i + 1) % ids.len()]));
                if let Some(r) = corner_radius {
                    let v = some(self.worth(r)?, "The corner radius")?;
                    for id in ids {
                        s.round_corner(id, v, &formula(r))?;
                    }
                }
            }
            Drawn::Path { points: list, smooth } => {
                let ids: Vec<Id> = points(list, 2)?.into_iter().map(|p| s.point(p)).collect();
                if *smooth {
                    s.curve(Curve::Spline { through: ids, closed: false });
                } else {
                    ids.windows(2).for_each(|w| _ = s.line(w[0], w[1]));
                }
            }
            Drawn::Text { x, y, text, height, font: f } => {
                let size = some(self.number(height)?, "The height")?;
                let at = spot(s, x, y)?;
                let font = f.as_deref().map_or(Ok(ekcad_core::shape::FONTS[0].to_string()), font)?;
                s.curve(Curve::Text { at, text: text.clone(), font, size });
            }
            Drawn::Projected { body, face, at, uneven, edges, helper } => {
                let id = self.one_body(body)?;
                self.unused(&[id])?;
                let i = self.there(id)?;
                if (at.is_some() || uneven.is_some()) && (i.part.is_solid() || face.is_none()) {
                    return Err("at and uneven are only for a face of a mesh.".into());
                }
                let numbered = |n: u32| (EdgeRef::new(&i.part.edges, n), i.part.edges[n as usize].clone());
                let rims = match (face, edges) {
                    (Some(f), None) if i.part.is_solid() => i.part.rims(&FaceRef::new(&i.part.faces, self.face_of(id, f)?)),
                    (Some(f), None) => i.part.rims(&self.face_on_mesh(i, f, *at, *uneven)?),
                    (None, Some(_)) if !i.part.is_solid() => return Err(format!("{} is a mesh, which has no edges by number. Give a face, such as \"top\".", self.label(id))),
                    (None, Some(_)) => pick_edges(i, edges.as_ref())?.into_iter().map(numbered).collect(),
                    _ => return Err("Give either face or edges of the body to project.".into()),
                };
                if rims.len() > 500 {
                    return Err("These are more than 500 edges. Name the ones you need.".into());
                }
                let to = plane.inverse().then(&i.place);
                rims.into_iter().for_each(|(edge, rim)| _ = s.project(&i.part, &Source { body: id, edge, rim }, &to, *helper));
            }
        }
        Ok(())
    }

    fn sketch_id(&self, name: &str) -> Made<StepId> {
        let (step, _) = read_id(name)?;
        match self.has_step(step)?.op {
            Op::Sketch { .. } => Ok(step),
            _ => Err(format!("{name} is not a sketch.")),
        }
    }

    /// A sketch or a pattern, which both have areas to use.
    fn drawing_id(&self, name: &str) -> Made<StepId> {
        let (step, _) = read_id(name)?;
        match self.has_step(step)?.op {
            Op::Voronoi { .. } => Ok(step),
            _ => self.sketch_id(name),
        }
    }

    fn profile(&self, sketch: StepId, areas: Option<&t::Areas>) -> Made<Profile> {
        let d = self.shown.sketches.get(&sketch).ok_or("This sketch does not work yet.")?;
        let o = &d.outline;
        if o.cells().is_some() {
            let one = Outline::part_of_pattern;
            let regions = match areas {
                None => vec![one(false)],
                Some(t::Areas::Named(n)) => match plain(n).as_str() {
                    "bars" | "filled" => vec![one(false)],
                    "cells" => vec![one(true)],
                    "all" => vec![one(false), one(true)],
                    _ => return Err("areas of a pattern is \"bars\", \"cells\" or \"all\".".into()),
                },
                Some(t::Areas::Numbers(_)) => return Err("The cells of a pattern have no numbers. areas is \"bars\", \"cells\" or \"all\".".into()),
            };
            return Ok(Profile { sketch, regions });
        }
        if o.regions.is_empty() {
            return Err(format!("s{sketch} has no closed area."));
        }
        let picked: Vec<usize> = match areas {
            Some(t::Areas::Numbers(l)) => {
                if let Some(n) = l.iter().find(|n| **n >= o.regions.len()) {
                    return Err(format!("s{sketch} has no area {n}."));
                }
                l.clone()
            }
            Some(t::Areas::Named(n)) if plain(n) == "all" => (0..o.regions.len()).collect(),
            Some(t::Areas::Named(n)) if plain(n) != "filled" => return Err("areas is \"filled\", \"all\" or a list of numbers.".into()),
            _ => depths(o).into_iter().enumerate().filter(|d| d.1 % 2 == 0).map(|d| d.0).collect(),
        };
        Ok(Profile { sketch, regions: picked.into_iter().map(|i| o.mark(i)).collect() })
    }

    fn make_solid(&mut self, w: t::MakeSolid) -> Made<Next> {
        let sketches = names_of(&w.sketch).into_iter().map(|s| self.drawing_id(s)).collect::<Made<Vec<_>>>()?;
        let areas = w.areas.as_ref().filter(|_| sketches.len() == 1);
        let profiles = sketches.iter().map(|s| self.profile(*s, areas)).collect::<Made<Vec<_>>>()?;
        let first = profiles.first().ok_or("Say which sketch.")?.sketch;
        let join = match w.join.unwrap_or(JoinHow::New) {
            JoinHow::New => Join::New,
            JoinHow::Add => Join::Add,
            JoinHow::Cut => Join::Cut,
            JoinHow::Intersect => Join::Intersect,
        };
        let target = match (&w.body, join) {
            (_, Join::New) => None,
            (Some(b), _) => Some(self.one_body(b)?),
            (None, _) => match features::body_under(&self.design, first) {
                Some(body) => Some(body),
                None => return Err("Say which body it is joined with.".into()),
            },
        };
        if let Some(b) = target {
            self.free(&[b])?;
            self.unused(&[b])?;
        }
        if w.through && join != Join::Cut {
            return Err("through only works with cut, and a body to cut.".into());
        }
        let form = match w.how {
            SolidHow::Extrude => {
                let (mut flip, mut both) = (false, false);
                if let (Some(t), Join::Cut | Join::Intersect) = (target, join) {
                    (flip, both) = self.cut_ways(first, t)?;
                    both &= w.through;
                    if both && w.taper.as_ref().map_or(Ok(0.0), |t| self.worth(t))? != 0.0 {
                        return Err("With taper the sketch has to be outside the body, or on its face. Give it an offset.".into());
                    }
                }
                let (distance, back) = (formula_or(&w.distance, "10"), formula_or(&w.back, "0"));
                Form::Extrude { profiles, distance, back, taper: formula_or(&w.taper, "0"), flip, through: w.through, both }
            }
            SolidHow::Revolve => {
                let axis = match w.axis.unwrap_or(Axis::Y) {
                    Axis::X => X_AXIS,
                    Axis::Y => Y_AXIS,
                    Axis::Z => return Err("A sketch has an x and a y axis. Pick one of them.".into()),
                };
                Form::Revolve { profiles, axis: Some(axis), angle: formula_or(&w.angle, "360") }
            }
            SolidHow::Sweep => {
                let path = self.sketch_id(w.path.as_deref().ok_or("Say which sketch is the path.")?)?;
                let d = self.shown.sketches.get(&path).ok_or("The path does not work yet.")?;
                let curves = d.sketch.curves.iter().filter(|(id, c)| !is_built_in(*id) && !c.construction).map(|c| c.0).collect();
                Form::Sweep { profiles, path: Some(path), curves }
            }
            SolidHow::Loft if profiles.len() < 2 => return Err("A loft takes two or more sketches.".into()),
            SolidHow::Loft => Form::Loft { profiles, smooth: w.smooth },
        };
        let color = w.color.as_ref().map_or(Ok(self.paint), |c| self.inked(c))?;
        let hole = target.and_then(|b| self.design.out(b)).is_some_and(|o| o.hole);
        let out = Out { color: (join == Join::New || w.color.is_some()).then_some(color), hole, name: name(&w.name), ..Default::default() };
        let mut step = 0;
        self.change(|d, _| {
            let op = Op::Feature { form, join, target };
            step = d.add(op.clone(), vec![out]);
            features::hide_used(d, step);
        });
        let before = target.and_then(|b| self.item(b)).map(|i| i.part.volume());
        Ok(rebuilt(move |e| {
            let id = BodyId(step, 0);
            if let (Some(v), Some(i)) = (before, e.item(id))
                && (i.part.volume() - v).abs() < 1e-6 * v.abs().max(1.0)
            {
                return Err("This changed nothing: the area does not meet the body. Look at where the sketch is, and which way it goes.".into());
            }
            e.show_new(&[id]);
            Ok(done(format!("Made:\n{}", e.list_bodies(&[id]))))
        }))
    }

    /// Which way a cut from a sketch goes: backward, and if all the way through
    /// has to go to both sides.
    fn cut_ways(&self, sketch: StepId, target: BodyId) -> Made<(bool, bool)> {
        let plane = self.shown.sketches.get(&sketch).ok_or("This sketch does not work yet.")?.plane;
        let (b, up) = (self.there(target)?.bounds, plane.rot * DVec3::Z);
        // Into the face it is drawn on, or toward the middle of the body.
        let on_it = self.is_on(sketch, target);
        let flip = on_it.is_some() || (b.center().as_dvec3() - plane.pos).dot(up) < 0.0;
        let out = |i: usize| (Vec3::new([b.min.x, b.max.x][i & 1], [b.min.y, b.max.y][i >> 1 & 1], [b.min.z, b.max.z][i >> 2]).as_dvec3() - plane.pos).dot(up);
        let (low, high) = (0..8).map(out).fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(v), h.max(v)));
        // From a sketch inside the body, or a face that something was put on.
        Ok((flip, on_it != Some(false) && low < -1e-3 && high > 1e-3))
    }

    /// Whether a sketch is on a face of this body, or of what it was made from.
    /// Then it also says if something was added to that since.
    fn is_on(&self, sketch: StepId, body: BodyId) -> Option<bool> {
        let home = features::body_under(&self.design, sketch)?;
        if body == home {
            return Some(false);
        }
        let step = self.design.step(body.0)?;
        // Copies are somewhere else.
        if matches!(step.op, Op::Copies { join: false, .. }) {
            return None;
        }
        let adds = matches!(step.op, Op::Combine { .. } | Op::Copies { .. } | Op::Feature { join: Join::Add, .. });
        let solid = |b: &BodyId| self.design.out(*b).is_some_and(|o| !o.hole);
        step.inputs().into_iter().filter(solid).find_map(|b| self.is_on(sketch, b)).map(|added| added || adds)
    }

    fn finish_body(&mut self, w: t::FinishBody) -> Made<Next> {
        let id = self.one_body(&w.id)?;
        self.free(&[id])?;
        let i = self.there(id)?;
        if !i.part.is_solid() {
            return Err(format!("{} is a mesh. This only works with solids.", self.label(id)));
        }
        let size = formula(&w.size);
        let op = if w.how == FinishHow::Hollow {
            let faces = w.faces.iter().map(|f| Ok(FaceRef::new(&i.part.faces, self.face_of(id, f)?))).collect::<Made<_>>()?;
            Op::Shell { input: id, faces, thickness: size }
        } else {
            let edges = pick_edges(i, w.edges.as_ref())?;
            let kind = if w.how == FinishHow::Round { Finish::Fillet } else { Finish::Chamfer };
            Op::Edges { kind, input: id, edges: edges.into_iter().map(|n| EdgeRef::new(&i.part.edges, n)).collect(), size }
        };
        let mut new = id;
        self.change(|d, _| new = d.follow_with(id, op));
        Ok(rebuilt(move |e| Ok(done(format!("Made:\n{}", e.list_bodies(&[new]))))))
    }

    // ---- Checking ----

    fn tell_sizes(&self, w: t::Measure) -> Made<String> {
        let spot = |s: &t::Spot| -> Made<(BodyId, inspecting::Spot, bool)> {
            let id = self.one_body(&s.id)?;
            let i = self.there(id)?;
            Ok(match (&s.face, s.edge) {
                (Some(f), _) => (id, face_spot(i, self.face_of(id, f)?, None), false),
                (None, Some(n)) if (n as usize) < i.part.edges.len() => (id, edge_spot(i, n), false),
                (None, Some(n)) => return Err(format!("{} has no edge {n}. get_details lists its edges.", self.label(id))),
                _ => (id, point_spot(i.bounds.center().as_dvec3()), true),
            })
        };
        let row = |(l, v): (String, Size)| match v {
            Size::Mm(v) => format!("{l}: {} mm", tidy(v)),
            Size::Mm2(v) => format!("{l}: {} mm²", tidy(v)),
            Size::Degrees(v) => format!("{l}: {}°", tidy(v)),
        };
        let a = spot(&w.from)?;
        let Some(b) = w.to.as_ref().map(spot).transpose()? else {
            let sizes = between(&[a.1], None).into_iter().map(row).collect::<Vec<_>>().join("\n");
            return if a.2 { self.tell_details(t::GetDetails { ids: Ids::One(w.from.id), faces_and_edges: false }) } else { Ok(sizes) };
        };
        // From all of a body, not from its middle.
        let near = match (a.2, b.2) {
            (true, false) => gap_from(self.there(a.0)?, &b.1),
            (false, true) => gap_from(self.there(b.0)?, &a.1),
            _ => gap(&a.1, &b.1),
        };
        let mut out: Vec<String> = between(&[a.1, b.1], near).into_iter().map(row).collect();
        if a.2 != b.2 {
            let whole = self.label(if a.2 { a.0 } else { b.0 });
            out = out.into_iter().map(|l| if l.starts_with("To the ") { l.replacen("To the", &format!("Middle of {whole} to the"), 1) } else { l.replace("Between the points", "Between their middles") }).collect();
        }
        if a.2 && b.2 {
            out = out.into_iter().map(|l| l.replace("Between the points", "Between their middles")).collect();
            let (i, j) = (self.there(a.0)?, self.there(b.0)?);
            if i.part.tris.len() + j.part.tris.len() < MOST_TRIANGLES && a.0 != b.0 {
                let placed = |i: &Item| Placed { part: i.part.clone(), place: i.place };
                const FAR: f64 = 200.0;
                match apart(&placed(i), &placed(j), FAR) {
                    Ok((_, shared)) if shared > 1e-3 => out.push(format!("They overlap. The volume they share is {} mm³.", tidy(shared))),
                    Ok((gap, _)) if gap >= FAR => out.push(format!("They are more than {FAR} mm apart.")),
                    Ok((gap, _)) if gap < 1e-4 => out.push("They touch.".into()),
                    Ok((gap, _)) => out.push(format!("The gap between them is {} mm.", tidy(gap))),
                    Err(e) => out.push(format!("The gap could not be worked out. {e}")),
                }
            }
        }
        Ok(out.join("\n"))
    }

    fn tell_check(&mut self, w: t::CheckPrint) -> Made<Next> {
        let ids = w.ids.as_ref().map(|i| self.body_ids(i)).transpose()?.unwrap_or_default();
        self.with(&ids, |e| e.check_print(!ids.is_empty()));
        Ok(Next::Worked(Box::new(|e, ended| {
            let Ended::Checked(result) = ended else { return Next::Done(Err("The check was not finished.".into())) };
            let list = match result {
                Ok(l) => l,
                Err(x) => return Next::Done(Err(x)),
            };
            let mut good = 0;
            let mut out = vec![];
            for c in &list {
                let mut wrong = vec![];
                if !c.closed {
                    wrong.push("it has open edges".to_string());
                }
                if !c.fits {
                    wrong.push("it does not fit the printer".into());
                }
                if c.thin > 0.0 {
                    let places: Vec<_> = c.spots.iter().take(3).map(|p| format!("({})", at(p.as_dvec3().to_array()))).collect();
                    wrong.push(format!("{:.1}% of its surface has walls below {} mm, for example at {}", c.thin * 100.0, e.output.thin, places.join(" and ")));
                }
                let b = e.item(c.id).map(|i| i.bounds.min.z as f64).unwrap_or(0.0);
                if b.abs() > 0.01 {
                    wrong.push(format!("its lowest point is at z {}, not on the bed", tidy(b)));
                }
                if wrong.is_empty() {
                    good += 1;
                } else if out.len() < 40 {
                    out.push(format!("{} \"{}\", {} mm: {}.", e.label(c.id), c.name, c.size.map(|v| tidy(v as f64)).join(" x "), wrong.join("; ")));
                }
            }
            if good > 0 {
                out.push(format!("{good} of {} bodies have no problem.", list.len()));
            }
            done(out.join("\n"))
        })))
    }

    // ---- Keyboards ----

    fn make_keycaps(&mut self, w: t::Keycaps) -> Made<Next> {
        let step = w.id.as_ref().map(|i| read_id(i).map(|i| i.0)).transpose()?;
        if let Some(s) = step {
            if !matches!(self.has_step(s)?.op, Op::Keys { .. }) {
                return Err(format!("s{s} is not a set of keycaps."));
            }
            self.free(&self.all_of(s))?;
            // Keys that the person made are not thrown away just like that.
            let whole = w.layout.is_some() || w.file.is_some();
            if (whole || w.remove.is_some()) && !self.is_its_own(s) {
                let name = self.step_rows().into_iter().find(|r| r.id == s).map_or(String::new(), |r| r.name);
                let title = if whole { format!("Replace all keys of {name}?") } else { format!("Remove keys from {name}?") };
                let Some(Op::Keys { keys }) = self.design.step(s).map(|s| &s.op) else { return Err("This is not a set of keycaps.".into()) };
                let lines = match &w.remove {
                    Some(names) if !whole => {
                        let gone = find_keys(keys, names)?;
                        let mut lines: Vec<String> = keys.keys.iter().filter(|k| gone.contains(&k.id)).take(8).map(Key::name).collect();
                        if gone.len() > lines.len() {
                            lines.push(format!("and {} more", gone.len() - lines.len()));
                        }
                        lines
                    }
                    _ => vec![format!("{} keys that are there now go away", keys.keys.len())],
                };
                return Ok(self.ask(title, lines, if whole { "Replace" } else { "Remove" }, None, move |e| e.put_keycaps(Some(s), w).into()));
            }
        } else if w.layout.is_none() && w.file.is_none() && w.add.is_empty() {
            return Err("Say which keys: with layout, file or add.".into());
        }
        self.put_keycaps(step, w)
    }

    fn put_keycaps(&mut self, step: Option<StepId>, w: t::Keycaps) -> Made<Next> {
        let fresh = match (&w.layout, &w.file) {
            (Some(_), Some(_)) => return Err("Give a layout or a file, not both.".into()),
            (Some(l), None) => {
                let plan = layouts::Plan { size: plain(&l.size), iso: l.iso.unwrap_or(true), language: plain(l.language.as_deref().unwrap_or("uk")), stepped: l.stepped_caps_lock };
                let known = |list: &[(&str, &str)], key: &str| if list.iter().any(|l| l.0 == key) { Ok(()) } else { Err(format!("{key} is not one of {}.", list.iter().map(|l| l.0).collect::<Vec<_>>().join(", "))) };
                known(&layouts::SIZES, &plan.size)?;
                known(&layouts::LANGUAGES, &plan.language)?;
                Some(("Keycaps".to_string(), layouts::ready(&plan)))
            }
            (None, Some(f)) => {
                let path = whole_path(f)?;
                let kind = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                if !["kicad_pcb", "json"].contains(&kind.as_str()) {
                    return Err("Keys come from a .kicad_pcb or a .json file.".into());
                }
                let text = ekcad_core::file::read_plain(&path, 200_000_000)?;
                let text = String::from_utf8_lossy(&text);
                let board = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("kicad_pcb"));
                let keys = if board { layouts::from_board(&text) } else { layouts::from_kle(&text) }?;
                Some((path.file_stem().unwrap_or_default().to_string_lossy().into_owned(), keys))
            }
            _ => None,
        };
        let mut on_cases = if w.position.is_none() { self.caps_on_cases(|_, c| c.caps == step && step.is_some()) } else { vec![] };
        // Colors are looked up before the set is changed.
        let look = |k: &KeyLook| -> Made<Map<String, Value>> {
            let mut m = Map::new();
            let mut put = |key: &str, v: Option<Value>| _ = v.map(|v| m.insert(key.into(), v));
            for (key, v) in [("main", &k.label), ("shift", &k.shift), ("alt", &k.alt), ("front", &k.front)] {
                put(key, v.as_ref().map(|v| json!(v)));
            }
            // The names are the same, only written in another way.
            let camel = |v: String| if v == "iso_enter" { "isoEnter".to_string() } else { v };
            for (key, v) in [("row", k.row.map(|v| format!("{v:?}"))), ("homing", k.homing.map(|v| format!("{v:?}"))), ("dish", k.dish.map(|v| format!("{v:?}")))] {
                put(key, v.map(|v| json!(v.to_lowercase())));
            }
            let outline = k.outline.map(|o| match o {
                t::KeyOutline::Plain => "plain",
                t::KeyOutline::IsoEnter => "iso_enter",
                t::KeyOutline::Stepped => "stepped",
            });
            put("outline", outline.map(|o| json!(camel(o.into()))));
            put("turn", k.turn.map(|v| json!(v)));
            put("second", k.second_color.map(|v| json!(v)));
            put("color", k.color.as_ref().map(|c| self.inked(c)).transpose()?.map(|c| json!(c)));
            put("ink", k.ink.as_ref().map(|c| self.inked(c)).transpose()?.map(|c| json!(c)));
            Ok(m)
        };
        let changes = w.change.iter().map(|c| Ok((&c.keys, &c.to, look(&c.to)?))).collect::<Made<Vec<_>>>()?;
        let adds = w.add.iter().map(|k| Ok((k, look(k)?))).collect::<Made<Vec<_>>>()?;
        let new_name = w.name.as_ref().map(|_| name(&w.name)).filter(|n| !n.is_empty());
        let made = self.with_keys(step, |s| {
            if let Some((name, keys)) = fresh {
                s.keys.clear();
                s.name = name;
                s.add(keys);
            }
            s.name = new_name.unwrap_or(std::mem::take(&mut s.name));
            if let Some(names) = &w.remove {
                let gone = find_keys(s, names)?;
                s.keys.retain(|k| !gone.contains(&k.id));
            }
            for (names, to, change) in &changes {
                let ids = find_keys(s, names)?;
                for k in s.keys.iter_mut().filter(|k| ids.contains(&k.id)) {
                    *k = put_look(k, to, change)?;
                }
            }
            for (to, change) in &adds {
                let mut key = Key::default();
                if let Some(l) = s.keys.last() {
                    (key.row, key.at.y) = (l.row, l.at.y);
                    key = put_look(&key, to, change)?;
                    let nose = if change.get("outline") == Some(&json!("isoEnter")) { 0.25 } else { 0.0 };
                    let at = l.at + DVec2::new((l.size.x + key.size.x) / 2.0 + nose, (l.size.y - key.size.y) / 2.0);
                    key.at = DVec2::new(to.x.unwrap_or(at.x), to.y.unwrap_or(at.y));
                } else {
                    key = put_look(&key, to, change)?;
                    key.at = DVec2::new(to.x.unwrap_or(0.0), to.y.unwrap_or(0.0));
                }
                if key.size.x >= 3.0 && to.dish.is_none() {
                    key.dish = Some(ekcad_core::keycap::Dish::Arched);
                }
                if s.add(vec![key]).is_empty() {
                    return Err(format!("A set can have {MOST_KEYS} keys."));
                }
            }
            // New keys go with the others, also where an old one was put elsewhere.
            let new: Vec<usize> = s.keys.iter().filter(|k| k.fresh).map(|k| k.id as usize).collect();
            on_cases.iter_mut().for_each(|c| c.1.away.retain(|i| !new.contains(&(i % ekcad_core::keyset::STEMS))));
            if s.keys.is_empty() { Err("No key would be left. Delete the set instead.".into()) } else { Ok(()) }
        });
        if self.state.warning.is_some() {
            return Err(self.refused());
        }
        let id = made.or(step).ok_or("No keycaps were made.")?;
        self.set_all(id, w.preset.as_deref(), &w.settings)?;
        let (is_new, position) = (step.is_none(), w.position);
        let tell = move |e: &Engine| {
            let Some(Op::Keys { keys }) = e.design.step(id).map(|s| &s.op) else { return String::new() };
            let mut out = format!("{} s{id} \"{}\" with {} keys.", if is_new { "Made" } else { "Changed" }, keys.name, keys.keys.len());
            let over = keys.overlapping();
            if !over.is_empty() {
                let list: Vec<_> = keys.keys.iter().filter(|k| over.contains(&k.id)).map(key_text).collect();
                let _ = write!(out, "\nThese keys lie on each other: {}", list.join(", "));
            }
            out
        };
        Ok(rebuilt(move |e| {
            let (ids, told) = (e.all_of(id), tell(e));
            if is_new || position.is_some() {
                return e.settle_in(ids, position, told);
            }
            let notes = e.put_caps_back(on_cases)?;
            Ok(rebuilt(move |e| Ok(done(format!("{told}\n{notes}{}", e.list_bodies(&ids))))))
        }))
    }

    fn make_keyboard_case(&mut self, w: t::KeyboardCase) -> Made<Next> {
        let step = w.id.as_ref().map(|i| read_id(i).map(|i| i.0)).transpose()?;
        if let Some(s) = step {
            let Op::Case { case } = &self.has_step(s)?.op else { return Err(format!("s{s} is not a keyboard case.")) };
            let name = case.name.clone();
            if w.around.is_some() {
                return Err("around makes a new case. Leave the id out.".into());
            }
            self.free(&self.all_of(s))?;
            if (w.board.is_some() || !w.remove.is_empty()) && !self.is_its_own(s) {
                let (title, yes) = if w.board.is_some() { (format!("Give {name} another board?"), "Replace") } else { (format!("Remove openings or posts from {name}?"), "Remove") };
                let thing = |n: &u32| {
                    let opening = case.openings.iter().find(|o| o.id == *n).map(|o| format!("Opening {} at {}, {}", o.name, tidy(o.at.x), tidy(o.at.y)));
                    let post = || case.posts.iter().find(|p| p.id == *n).map(|p| format!("Post at {}, {}", tidy(p.at.x), tidy(p.at.y)));
                    opening.or_else(post).ok_or_else(|| format!("There is no opening or post {n}. get_details of the case lists them."))
                };
                let mut lines = w.remove.iter().map(thing).collect::<Made<Vec<_>>>()?;
                lines.splice(..0, w.board.clone());
                if lines.len() > 9 {
                    let more = lines.len() - 8;
                    lines.truncate(8);
                    lines.push(format!("and {more} more"));
                }
                return Ok(self.ask(title, lines, yes, None, move |e| e.put_case_together(Some(s), w).into()));
            }
        }
        self.put_case_together(step, w)
    }

    fn put_case_together(&mut self, step: Option<StepId>, w: t::KeyboardCase) -> Made<Next> {
        let rev = self.rev;
        let (was, on) = step.map_or((false, None), |s| (self.apart_now(s), self.caps_now(s)));
        let around = w.around.as_ref().map(|a| read_id(a).map(|a| a.0)).transpose()?;
        let mut notes = vec![];
        let made = match (step, &w.board, around) {
            (_, Some(_), Some(_)) => return Err("Give a board or keycaps to go around, not both.".into()),
            (step, Some(b), _) => {
                let path = whole_path(b)?;
                let made = self.with_case(step, |e| e.case_with(CaseEdit::Import { path, new: step.is_none() }, 0));
                // It says something about the board even if all went well.
                if self.rev != rev {
                    notes.extend(self.state.warning.take());
                }
                made
            }
            (None, None, Some(keys)) => {
                if !matches!(self.has_step(keys)?.op, Op::Keys { .. }) {
                    return Err(format!("s{keys} is not a set of keycaps."));
                }
                self.free(&self.all_of(keys))?;
                self.with_case(None, |e| e.case_with(CaseEdit::Around { step: keys }, 0))
            }
            (Some(s), ..) => Some(s),
            _ => return Err("Say which board the case is for, or which keycaps it goes around.".into()),
        };
        if self.state.warning.is_some() {
            return Err(self.refused());
        }
        let id = made.ok_or("No case was made.")?;
        self.set_all(id, w.preset.as_deref(), &w.settings)?;
        let new_name = name(&w.name);
        self.with_case(Some(id), |e| {
            if !new_name.is_empty() {
                e.edit_case(0, |c| Ok(c.name = new_name));
            }
            if w.switches_are_right {
                e.case_with(CaseEdit::Confirm, 0);
            }
            if let Some(value) = w.board_thickness {
                e.case_with(CaseEdit::Thickness { value }, 0);
            }
        });
        if self.state.warning.is_some() {
            return Err(self.refused());
        }
        for n in &w.remove {
            let Some(Op::Case { case }) = self.design.step(id).map(|s| &s.op) else { continue };
            let thing = if case.openings.iter().any(|o| o.id == *n) {
                Thing::Opening(*n)
            } else if case.posts.iter().any(|p| p.id == *n) {
                Thing::Post(*n)
            } else {
                return Err(format!("There is no opening or post {n}. get_details of the case lists them."));
            };
            self.with_case(Some(id), |e| e.case_with(CaseEdit::Remove { thing }, 0));
        }
        w.openings.iter().try_for_each(|o| self.put_opening(id, o))?;
        for p in &w.posts {
            let Some(Op::Case { case }) = self.design.step(id).map(|s| &s.op) else { continue };
            let edit = match p.id {
                Some(n) => {
                    let old = case.posts.iter().find(|q| q.id == n).ok_or_else(|| format!("There is no post {n}. get_details of the case lists them."))?;
                    CaseEdit::SetPost { id: n, at: DVec2::new(p.x.unwrap_or(old.at.x), p.y.unwrap_or(old.at.y)), hole: p.hole.unwrap_or(old.hole) }
                }
                None => {
                    let need = "A new post needs x and y.";
                    CaseEdit::AddPost { at: DVec2::new(p.x.ok_or(need)?, p.y.ok_or(need)?), hole: p.hole.unwrap_or(0.0) }
                }
            };
            self.with_case(Some(id), |e| e.case_with(edit, 0));
        }
        if self.state.warning.is_some() {
            return Err(self.refused());
        }
        let is_new = step.is_none();
        let now = self.apart_now(id);
        let asked = w.caps.is_some();
        // They stay where they were on the case, unless it was taken apart or
        // put together.
        let caps = match (w.caps, on) {
            (Some(how), _) => Some(Caps { how, away: vec![] }),
            (None, _) if is_new => self.caps_with(id).map(|how| Caps { how, away: vec![] }),
            (None, Some(on)) if was != now => self.caps_with(id).map(|how| Caps { how, ..on }),
            (None, on) => on,
        };
        // Caps can only be on a case that is put together.
        if caps.as_ref().is_some_and(|c| c.how == CapsHow::OnSwitches) && self.apart_now(id) {
            self.set_all(id, None, &Map::from_iter([("show".to_string(), json!("together"))]))?;
        }
        Ok(rebuilt(move |e| {
            if !is_new && w.position.is_none() {
                return e.finish_case(id, caps, asked, notes, is_new);
            }
            let ids = e.all_of(id);
            match &w.position {
                Some(p) => e.put_at(&ids, p)?,
                // Its keycaps come along and go onto it.
                None => {
                    let caps = around.map(|a| e.all_of(a)).unwrap_or_default();
                    e.clear_of_others(&ids, &caps);
                }
            }
            Ok(rebuilt(move |e| e.finish_case(id, caps, asked, notes, is_new)))
        }))
    }

    /// The caps of a case that was moved go with it.
    fn caps_with(&mut self, id: StepId) -> Option<CapsHow> {
        let has = matches!(self.design.step(id).map(|s| &s.op), Some(Op::Case { case }) if case.caps.is_some());
        has.then(|| if self.apart_now(id) { CapsHow::Flat } else { CapsHow::OnSwitches })
    }

    /// Where the caps of a case are now, and which of them, if that is one of its
    /// places for them.
    fn caps_now(&mut self, id: StepId) -> Option<Caps> {
        let Some(Op::Case { case }) = self.design.step(id).map(|s| &s.op) else { return None };
        let step = self.design.step(case.caps?)?;
        let Op::Keys { keys } = &step.op else { return None };
        let keys = keys.clone();
        let there: Vec<(usize, Placement)> = step.outs.iter().enumerate().filter(|o| !o.1.removed).map(|o| (o.0, o.1.place)).collect();
        let mut found = None;
        self.with_case(Some(id), |e| {
            let not_at = |p: Option<Placement>| -> Vec<usize> {
                let is = |o: &&(usize, Placement)| p.is_some_and(|p| p.pos.distance(o.1.pos) < 0.01 && p.rot.angle_between(o.1.rot) < 1e-3);
                there.iter().filter(|o| !is(o)).map(|o| o.0).collect()
            };
            let on = not_at(e.cap_place(&keys).filter(|_| !e.is_apart()));
            let flat = not_at(e.flat_place(&keys));
            let (how, away) = if on.len() <= flat.len() { (CapsHow::OnSwitches, on) } else { (CapsHow::Flat, flat) };
            if away.len() < there.len() {
                found = Some(Caps { how, away });
            }
        });
        found
    }

    /// Puts the caps of a case in their place, unless the person locked them.
    /// Says whether it did.
    fn put_caps(&mut self, id: StepId, to: &Caps, asked: bool) -> Made<bool> {
        let caps = if let Some(Op::Case { case }) = self.design.step(id).map(|s| &s.op) { case.caps } else { None };
        if let Err(e) = self.free(&caps.map(|c| self.all_of(c)).unwrap_or_default()) {
            return if asked { Err(e) } else { Ok(false) };
        }
        self.with_case(Some(id), |e| e.place_caps(to.how == CapsHow::Flat, asked, &to.away));
        Ok(true)
    }

    fn put_opening(&mut self, id: StepId, o: &t::CaseOpening) -> Made<()> {
        let openings = |e: &Self| if let Some(Op::Case { case }) = e.design.step(id).map(|s| &s.op) { case.openings.clone() } else { vec![] };
        let face = o.face.map(|f| match f {
            CaseFace::Side => ekcad_core::case::Face::Side,
            CaseFace::Top => ekcad_core::case::Face::Top,
            CaseFace::Bottom => ekcad_core::case::Face::Bottom,
        });
        let number = match o.id {
            Some(n) => n,
            None => {
                let at = DVec2::new(o.x.ok_or("A new opening needs x and y.")?, o.y.ok_or("A new opening needs x and y.")?);
                self.with_case(Some(id), |e| e.case_with(CaseEdit::AddOpening { face: face.unwrap_or_default(), at }, 0));
                openings(self).last().map_or(0, |o| o.id)
            }
        };
        let old = openings(self).into_iter().find(|p| p.id == number).ok_or_else(|| format!("There is no opening {number}. get_details of the case lists them."))?;
        let mut change = Map::new();
        if let Some(n) = &o.name {
            change.insert("name".into(), json!(n));
        }
        if let Some(f) = face {
            change.insert("face".into(), json!(f));
        }
        if o.width.is_some() || o.height.is_some() {
            change.insert("size".into(), json!([o.width.unwrap_or(old.size.x), o.height.unwrap_or(old.size.y)]));
        }
        if let Some(up) = o.up {
            change.insert("up".into(), json!(up));
        }
        if !change.is_empty() {
            self.with_case(Some(id), |e| e.case_with(CaseEdit::SetOpening { id: number, change }, 0));
        }
        let to_side = face == Some(ekcad_core::case::Face::Side) && old.face != ekcad_core::case::Face::Side;
        if o.id.is_some() && (o.x.is_some() || o.y.is_some() || to_side) {
            let to = DVec2::new(o.x.unwrap_or(old.at.x), o.y.unwrap_or(old.at.y));
            self.with_case(Some(id), |e| e.case_with(CaseEdit::Move { thing: Thing::Opening(number), to }, 0));
        }
        if self.state.warning.is_some() { Err(self.refused()) } else { Ok(()) }
    }

    fn finish_case(&mut self, id: StepId, caps: Option<Caps>, asked: bool, mut notes: Vec<String>, is_new: bool) -> Made<Next> {
        let has = matches!(self.design.step(id).map(|s| &s.op), Some(Op::Case { case }) if case.caps.is_some());
        match caps.as_ref().map(|c| c.how) {
            Some(CapsHow::Make) if has => return Err("This case has keycaps already. Change those with keycaps.".into()),
            Some(CapsHow::Make) => _ = self.with_case(Some(id), |e| e.case_with(CaseEdit::MakeCaps, 0)),
            Some(_) if !has => return Err("This case has no keycaps yet. Use make.".into()),
            Some(_) => {
                if !self.put_caps(id, &caps.unwrap(), asked)? {
                    notes.push("The person locked the keycaps, so they stayed where they were.".into());
                }
            }
            None => {}
        }
        Ok(rebuilt(move |e| {
            let mut ids = e.all_of(id);
            let caps = if let Some(Op::Case { case }) = e.design.step(id).map(|s| &s.op) { case.caps } else { None };
            ids.extend(caps.into_iter().flat_map(|c| e.all_of(c)));
            if is_new {
                e.show_new(&ids);
            }
            if caps.is_some() && notes.is_empty() && e.caps_now(id).is_none_or(|c| !c.away.is_empty()) {
                notes.push("Some or all of its keycaps are not in their place on the case. caps on_switches or flat puts them there.".into());
            }
            let notes = notes.iter().map(|n| format!("{n}\n")).collect::<String>();
            Ok(done(format!("{} the case s{id}.\n{notes}{}\n{}", if is_new { "Made" } else { "Changed" }, e.list_bodies(&ids), e.case_text(id))))
        }))
    }

    // ---- Numbers, files, deleting ----

    fn set_number(&mut self, w: t::SetNumber) -> Made<Next> {
        let name = w.name.trim().to_string();
        let there = self.design.parameters.iter().any(|p| p.0 == name);
        let mut new = self.design.clone();
        let Some(value) = &w.value else {
            if !there {
                return Err(format!("There is no number called {name}."));
            }
            new.remove_parameter(&name)?;
            let title = format!("Remove the number {name}?");
            return Ok(self.ask(title, vec![], "Remove", None, move |e| {
                e.set_parameters(|d| d.remove_parameter(&name));
                done(format!("Removed {name}."))
            }));
        };
        new.set_parameter(there.then_some(name.as_str()), &name, &formula(value))?;
        let (caps, rev) = (self.caps_on_cases(|_, _| true), self.rev);
        self.change(|d, _| *d = new);
        let same = self.rev == rev;
        Ok(rebuilt(move |e| {
            let notes = if same { String::new() } else { e.put_caps_back(caps)? };
            let v = evaluate(&name, &e.design.parameters).map_or("nothing".into(), tidy);
            Ok(done(format!("{name} is {v} now.\n{notes}").trim_end()))
        }))
    }

    fn bring_file(&mut self, w: t::ImportFile) -> Made<Next> {
        let path = whole_path(&w.path)?;
        if ekcad_core::bring::Format::of(&path).is_none() {
            return Err("EKCAD can bring in STL, OBJ, 3MF and STEP files.".into());
        }
        self.state.busy = Some("Importing".into());
        self.job(Job::Bring { path, call: self.call_number() });
        Ok(Next::Worked(Box::new(move |e, ended| {
            let Ended::Brought(path, result) = ended else { return Next::Done(Err("The import was not finished.".into())) };
            let brought = match result {
                Ok(b) => b,
                Err(x) => return Next::Done(Err(x)),
            };
            let new = e.with(&[], |e| e.brought(&path, brought));
            rebuilt(move |e| e.settle_in(new, w.position, "Imported:".into()))
        })))
    }

    /// The design without some bodies and steps.
    fn without(&self, ids: &Ids) -> Made<Design> {
        let (mut bodies, mut steps) = (vec![], vec![]);
        for name in names_of(ids) {
            let (step, _) = read_id(name)?;
            if self.has_step(step)?.outs.is_empty() {
                steps.push(step);
            } else {
                bodies.extend(self.body_ids(&Ids::One(name.into()))?);
            }
        }
        self.free(&bodies)?;
        let spots = self.plane_spots();
        let left = |id: StepId| self.shown.bodies.iter().any(|b| b.id.0 == id && !bodies.contains(&b.id));
        let empty: Vec<StepId> = self.design.steps.iter().filter(|s| has_places(&s.op) && bodies.iter().any(|b| b.0 == s.id) && !left(s.id)).map(|s| s.id).collect();
        let mut new = self.design.clone();
        new.note_planes(|id| spots.get(&id).copied());
        new.note_patterns(|id| self.filled(id));
        empty.iter().for_each(|id| new.remove_step(*id));
        bodies.iter().for_each(|b| new.remove_body(*b));
        steps.iter().for_each(|s| new.remove_step(*s));
        Ok(new)
    }

    /// What goes away with some bodies and steps.
    fn doomed(&self, ids: &Ids) -> Made<Doomed> {
        let new = self.without(ids)?;
        let gone: Vec<StepId> = self.design.steps.iter().map(|s| s.id).filter(|id| new.step(*id).is_none()).collect();
        // Some of a step's bodies can go while the step stays.
        let mut lost: Vec<BodyId> = vec![];
        for s in &self.design.steps {
            for b in self.all_of(s.id) {
                if new.out(b).is_none_or(|o| o.removed) {
                    lost.push(b);
                }
            }
        }
        self.free(&lost)?;
        let own = gone.iter().chain(lost.iter().map(|b| &b.0)).all(|s| self.is_its_own(*s));
        let rows = self.step_rows();
        let name = |id: StepId| rows.iter().find(|r| r.id == id).map_or(String::new(), |r| r.name.clone());
        let goes = |s: StepId| gone.contains(&s) || lost.iter().any(|b| b.0 == s);
        // What the AI made itself goes without a word if the whole goes too.
        let told: Vec<BodyId> = lost.iter().copied().filter(|b| self.design.user_of(*b).is_none_or(|u| !goes(u) || !self.is_its_own(b.0))).collect();
        let before = self.before_request();
        let mut lines: Vec<String> = vec![];
        for b in &told {
            let set = told.iter().filter(|o| o.0 == b.0).count();
            if set > 3 {
                // One line for a whole set, or it would hide everything else.
                if told.iter().find(|o| o.0 == b.0) == Some(b) {
                    lines.push(format!("{}, {set} bodies", name(b.0)));
                }
                continue;
            }
            let now = body_name(&self.design, *b);
            let was = before.filter(|d| d.out(*b).is_some()).map(|d| body_name(d, *b)).filter(|w| *w != now);
            let was = was.map_or(String::new(), |w| format!(" (its name was {w})"));
            let part = self.design.user_of(*b).map_or(String::new(), |u| format!(", part of {}", name(u)));
            lines.push(format!("{now}{was}{part}"));
        }
        let sketches: Vec<String> = gone.iter().filter(|s| self.design.step(**s).is_some_and(|s| s.outs.is_empty())).map(|s| name(*s)).collect();
        let count = told.len() + sketches.len();
        lines.extend(sketches);
        Ok(Doomed { gone, lost, count, lines, own })
    }

    fn delete_things(&mut self, w: t::Delete) -> Made<Next> {
        let asked = self.doomed(&w.ids)?;
        let (own, count, mut lines) = (asked.own, asked.count, asked.lines.clone());
        let ids = w.ids.clone();
        let apply = move |e: &mut Self| -> Made<Next> {
            // Worked out again, since the design may be another one by now.
            let new = e.without(&w.ids)?;
            e.change(|d, _| *d = new);
            Ok(rebuilt(move |_| Ok(done(format!("Deleted {count} {}.", if count == 1 { "thing" } else { "things" })))))
        };
        if own {
            return apply(self);
        }
        if lines.len() > 8 {
            let more = lines.len() - 7;
            lines.truncate(7);
            lines.push(format!("and {more} more"));
        }
        let title = if count == 1 && lines[0].chars().count() < 60 { format!("Delete {}?", lines[0]) } else { format!("Delete {count} {}?", if count == 1 { "thing" } else { "things" }) };
        let lines = if title.contains(&lines[0]) { vec![] } else { lines };
        Ok(self.ask(title, lines, "Delete", None, move |e| {
            // Other changes do not matter, such as a size the person was typing.
            if e.doomed(&ids).ok().as_ref() != Some(&asked) {
                return Next::Done(Err("What this deletes changed in the meantime, so nothing was deleted. Look at the design again.".into()));
            }
            apply(e).into()
        }))
    }

    fn save_design(&mut self, w: t::Save) -> Made<Next> {
        let (path, there) = match &w.path {
            Some(p) => new_file(p, &["ekcad"])?,
            None => {
                let p = self.state.path.clone().ok_or("The design was never saved, so say where, with the full path of an .ekcad file.")?;
                let there = p.exists();
                (p, there)
            }
        };
        let own = there && self.state.path.as_ref() == Some(&path);
        let warning = there.then(|| if own { "This replaces the version that is saved now.".to_string() } else { "This replaces the file that is there.".into() });
        Ok(self.ask("Save the design?".into(), vec![path.display().to_string()], if there { "Replace" } else { "Save" }, warning, move |e| {
            if !there && path.exists() {
                return Next::Done(Err("Another file with this name appeared in the meantime, so nothing was saved.".into()));
            }
            let told = format!("Saved {}.", path.display());
            e.state.busy = Some("Saving".into());
            e.job(Job::Save { path, design: e.current(), what: Saving::Design { rev: e.current_rev() } });
            Next::Worked(Box::new(move |_, ended| match ended {
                Ended::Saved(Ok(())) => done(told),
                Ended::Saved(Err(x)) => Next::Done(Err(x)),
                _ => Next::Done(Err("Saving was not finished.".into())),
            }))
        }))
    }

    fn export_bodies(&mut self, w: t::Export) -> Made<Next> {
        let only = w.ids.as_ref().map(|i| self.body_ids(i)).transpose()?.unwrap_or_default();
        let (path, there) = new_file(&w.path, &["3mf", "stl", "step", "stp", "glb"])?;
        let what = match only.len() {
            0 => "Everything that is not hidden".to_string(),
            1 => body_name(&self.design, only[0]),
            n => format!("{n} bodies"),
        };
        let warning = there.then(|| "This replaces the file that is there.".to_string());
        Ok(self.ask("Export to a file?".into(), vec![what, path.display().to_string()], if there { "Replace" } else { "Export" }, warning, move |e| {
            if !there && path.exists() {
                return Next::Done(Err("Another file with this name appeared in the meantime, so nothing was exported.".into()));
            }
            e.state.busy = Some("Exporting".into());
            let shown = path.display().to_string();
            e.job(Job::Export { path, design: e.current(), only, open: false, output: e.output });
            Next::Worked(Box::new(move |_, ended| match ended {
                Ended::Exported(Ok(m)) => done(format!("{m}\n{shown}")),
                Ended::Exported(Err(x)) => Next::Done(Err(x)),
                _ => Next::Done(Err("The export was not finished.".into())),
            }))
        }))
    }
}

// ---- Reading what an AI app gave ----

fn amount(v: &Value) -> Made<Amount> {
    match v {
        Value::Number(n) => Ok(Amount::Number(n.as_f64().unwrap_or(0.0))),
        Value::String(s) => Ok(Amount::Formula(s.clone())),
        _ => Err(format!("{v} is not a number.")),
    }
}

fn name(n: &Option<String>) -> String {
    n.as_deref().unwrap_or("").trim().chars().filter(|c| !is_odd(*c)).take(80).collect()
}

fn font(name: &str) -> Made<String> {
    let all = ekcad_core::font::names();
    all.iter().find(|n| plain(n) == plain(name)).cloned().ok_or_else(|| {
        let near: Vec<_> = all.iter().filter(|n| plain(n).contains(&plain(name))).take(8).cloned().collect();
        let near = if near.is_empty() { ekcad_core::shape::FONTS.join(", ") } else { near.join(", ") };
        format!("There is no font called {name}. Try {near}.")
    })
}

fn whole_path(text: &str) -> Made<PathBuf> {
    let text = text.trim();
    let path = match (text.strip_prefix("~/"), std::env::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(text),
    };
    // Asking another computer for a file would tell it who is asking.
    #[cfg(windows)]
    if !matches!(path.components().next(), Some(std::path::Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_))) {
        return Err(format!("{text} is not on a drive of this PC. Start with a drive such as C:/ or ~/."));
    }
    if path.is_absolute() { Ok(path) } else { Err(format!("{text} is not a full path. Start with {} or ~/.", if cfg!(windows) { "a drive such as C:/" } else { "/" })) }
}

/// Where a file really ends up, and whether something is there already.
fn new_file(text: &str, kinds: &[&str]) -> Made<(PathBuf, bool)> {
    let path = whole_path(text)?;
    if path.to_string_lossy().contains(is_odd) {
        return Err("The path has letters that cannot be seen. Use another name.".into());
    }
    let kind = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !kinds.contains(&kind.as_str()) {
        return Err(format!("The name of the file has to end with .{}.", kinds.join(" or .")));
    }
    if path.is_dir() {
        return Err("There is a folder with this name.".into());
    }
    let there = path.symlink_metadata().is_ok();
    let folder = path.parent().and_then(|p| system::real(p).ok()).ok_or("There is no such folder.")?;
    let name = path.file_name().ok_or("The name of the file is missing.")?;
    let real = if there { system::real(&path).map_err(|_| "This is a link that leads nowhere.")? } else { folder.join(name) };
    Ok((real, there))
}

fn flat(f: Flat, offset: f64) -> Placement {
    let p = base_plane(match f {
        Flat::Bed => "bed",
        Flat::Front => "front",
        Flat::Side => "side",
    })
    .unwrap_or_default();
    Placement { pos: p.rot * DVec3::Z * offset, ..p }
}

fn plain_side(s: Side) -> &'static str {
    match s {
        Side::Front => "the front",
        Side::Back => "the back",
        Side::Left => "the left",
        Side::Right => "the right",
        Side::Top => "above, with the front at the bottom of the picture",
        Side::Bottom => "below, with the front at the top of the picture",
        Side::FrontLeft => "the front left",
        Side::FrontRight => "the front right",
        Side::BackLeft => "the back left",
        Side::BackRight => "the back right",
        Side::Below => "below at an angle",
    }
}

/// A place in the world as x and y on a plane.
fn on_plane(plane: &Placement, p: DVec3) -> DVec2 {
    (plane.rot.inverse() * (p - plane.pos)).truncate()
}

/// The middle of the box around a flat face, on a plane in it. Holes in the face
/// do not move it.
fn middle_of_face(part: &ekcad_core::geom::Part, place: &Placement, face: usize, plane: &Placement) -> DVec2 {
    let tris = part.tris.iter().zip(&part.tri_face).filter(|t| *t.1 as usize == face);
    // Sides of triangles that no other triangle has are the rim of the face.
    let mut sides: HashMap<(u32, u32), (u32, u32)> = HashMap::new();
    for (t, _) in tris {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            if sides.remove(&(b, a)).is_none() {
                sides.insert((a, b), (a, b));
            }
        }
    }
    let at = |i: u32| on_plane(plane, place.point(part.vertices[i as usize].position.as_dvec3()));
    let next: HashMap<u32, u32> = sides.into_keys().collect();
    let (mut low, mut high) = (DVec2::MAX, DVec2::MIN);
    for (&a, &b) in &next {
        let (p, q) = (at(a), at(b));
        (low, high) = (low.min(q), high.max(q));
        let Some(&c) = next.get(&b) else { continue };
        let r = at(c);
        // On a round rim the real edge goes a little beyond its points.
        let (u, v) = (q - p, r - q);
        let turn = u.angle_to(v);
        if !(1e-4..0.4).contains(&turn.abs()) || (u.length() / v.length() - 1.0).abs() > 0.2 {
            continue;
        }
        let radius = (r - p).length() / (2.0 * turn.abs().sin().max(1e-9));
        let center = q + (u.normalize() + v.normalize()).perp().normalize() * radius * turn.signum();
        for way in [DVec2::X, DVec2::Y, DVec2::NEG_X, DVec2::NEG_Y] {
            let top = center + way * radius;
            // Only where this piece of the rim is.
            if top.distance(q) <= u.length().max(v.length()) * 0.51 {
                (low, high) = (low.min(top), high.max(top));
            }
        }
    }
    if low.x > high.x { DVec2::ZERO } else { ((low + high) * 500.0).round() / 1000.0 }
}

/// The same for a face made on a mesh.
fn middle_of_rims(part: &ekcad_core::geom::Part, face: &FaceRef, place: &Placement, plane: &Placement) -> DVec2 {
    let all = part.rims(face);
    let points = all.iter().flat_map(|r| &r.1.points).map(|p| on_plane(plane, place.point(p.as_dvec3())));
    let (low, high) = points.fold((DVec2::MAX, DVec2::MIN), |(l, h), p| (l.min(p), h.max(p)));
    if low.x > high.x { DVec2::ZERO } else { ((low + high) * 500.0).round() / 1000.0 }
}

fn side_way(name: &str) -> Option<DVec3> {
    Some(match plain(name).as_str() {
        "top" => DVec3::Z,
        "bottom" => DVec3::NEG_Z,
        "front" => DVec3::NEG_Y,
        "back" => DVec3::Y,
        "left" => DVec3::NEG_X,
        "right" => DVec3::X,
        _ => return None,
    })
}

/// How many other areas each area is inside of.
fn depths(o: &Outline) -> Vec<usize> {
    let outsides: Vec<planar::Loops> = (0..o.regions.len())
        .map(|i| {
            let around = |l: ekcad_core::outline::Loops| l.outer.iter().flat_map(|s| s.flat()).collect::<Vec<DVec2>>();
            o.loops(&[i]).into_iter().map(around).collect()
        })
        .collect();
    let inside = |p: DVec2, l: &planar::Loops| l.iter().any(|one| planar::inside(p, &vec![one.clone()]));
    o.regions.iter().enumerate().map(|(i, r)| (0..outsides.len()).filter(|j| *j != i && inside(r.point, &outsides[*j])).count()).collect()
}

fn rule_name(l: &Rule) -> String {
    match l {
        Rule::Across(..) => "width",
        Rule::Up(..) => "height",
        Rule::Diameter(_) => "diameter",
        Rule::Radius(_) => "radius",
        Rule::Angle(..) => "angle",
        _ => "distance",
    }
    .into()
}

fn way_name(n: DVec3) -> String {
    let names = [("right", DVec3::X), ("left", DVec3::NEG_X), ("back", DVec3::Y), ("front", DVec3::NEG_Y), ("top", DVec3::Z), ("bottom", DVec3::NEG_Z)];
    match names.iter().find(|w| w.1.dot(n) > 0.9999) {
        Some(w) => format!("facing {}", w.0),
        None => format!("facing {}", three(n.to_array(), ", ")),
    }
}

/// The faces and edges of a body with their numbers.
fn places(i: &Item) -> String {
    if i.part.faces.is_empty() {
        return "It is a mesh, so its faces and edges have no numbers. draw_sketch can still draw on its flat sides, by name, and at any place with at.\n".into();
    }
    let mut out = String::from("Faces, by number, with their middles:\n");
    for (number, f) in i.part.faces.iter().enumerate().take(MOST_PLACES) {
        let mut p = i.place.point(f.center.as_dvec3());
        let mut how = "curved".to_string();
        if f.flat {
            // The same point as 0, 0 of a sketch on it.
            let n = i.place.rot * f.normal.as_dvec3();
            let x = level(n);
            let plane = Placement { pos: p, rot: DQuat::from_mat3(&DMat3::from_cols(x, n.cross(x), n)).normalize(), scale: 1.0 };
            p = plane.point(middle_of_face(&i.part, &i.place, number, &plane).extend(0.0));
            how = way_name(n);
        }
        let _ = writeln!(out, "  {number}: {how}, {}", at(p.to_array()));
    }
    out += "Edges, by number:\n";
    let edges: Vec<_> = i.part.edges.iter().enumerate().filter(|e| !e.1.seam).collect();
    for (n, e) in edges.iter().take(MOST_PLACES) {
        let (a, b) = (i.place.point(e.points[0].as_dvec3()), i.place.point(e.points[e.points.len() - 1].as_dvec3()));
        let round = e.axis().filter(|(c, d)| (e.points[0].as_dvec3() - *c).cross(*d).length() > 1e-3);
        let _ = match round {
            Some((c, _)) => writeln!(out, "  {n}: round, radius {}, around {}", tidy(e.points[0].as_dvec3().distance(c) * i.place.scale), at(i.place.point(c).to_array())),
            None => writeln!(out, "  {n}: from {} to {}", at(a.to_array()), at(b.to_array())),
        };
    }
    let more = i.part.faces.len().saturating_sub(MOST_PLACES) + edges.len().saturating_sub(MOST_PLACES);
    if more > 0 {
        let _ = writeln!(out, "  and {more} more");
    }
    out
}

fn pick_edges(i: &Item, wanted: Option<&EdgeNames>) -> Made<Vec<u32>> {
    let all = i.part.edges.iter().enumerate().filter(|e| !e.1.seam);
    let ends = |e: &ekcad_core::geom::Rim| e.points.iter().map(|p| i.place.point(p.as_dvec3()).z).fold((f64::MAX, f64::MIN), |(l, h), z| (l.min(z), h.max(z)));
    let (low, high) = (i.bounds.min.z as f64, i.bounds.max.z as f64);
    let list: Vec<u32> = match wanted {
        Some(EdgeNames::Numbers(l)) => {
            if let Some(n) = l.iter().find(|n| i.part.edges.get(**n as usize).is_none_or(|e| e.seam)) {
                return Err(format!("There is no edge {n}. get_details lists the edges."));
            }
            l.clone()
        }
        None => all.map(|e| e.0 as u32).collect(),
        Some(EdgeNames::Named(n)) => {
            let which = plain(n);
            let fits = |e: &ekcad_core::geom::Rim| -> Made<bool> {
                let (l, h) = ends(e);
                Ok(match which.as_str() {
                    "all" => true,
                    "top" => l > high - 0.01,
                    "bottom" => h < low + 0.01,
                    "upright" => {
                        let d = (i.place.rot * (e.points[e.points.len() - 1] - e.points[0]).as_dvec3()).normalize_or_zero();
                        let straight = e.axis().is_some_and(|(c, d)| (e.points[0].as_dvec3() - c).cross(d).length() < 1e-3);
                        straight && d.z.abs() > 0.9999
                    }
                    _ => return Err(format!("{n} is not all, top, bottom or upright.")),
                })
            };
            let mut some = vec![];
            for (k, e) in all {
                if fits(e)? {
                    some.push(k as u32);
                }
            }
            some
        }
    };
    if list.is_empty() { Err("There are no such edges.".into()) } else { Ok(list) }
}

fn key_text(k: &Key) -> String {
    let label = k.main.trim();
    format!("{} \"{}\"", k.id, if label.is_empty() { k.name() } else { label.into() })
}

fn keys_text(set: &KeySet) -> String {
    let mut out = String::from("Keys, as number \"label\" width at x, y in units:\n");
    for row in KeyRow::ALL {
        let mut keys: Vec<_> = set.keys.iter().filter(|k| k.row == row).collect();
        keys.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
        if !keys.is_empty() {
            let one = |k: &&Key| format!("{} {} at {}, {}", key_text(k), tidy(k.size.x), tidy(k.at.x), tidy(k.at.y));
            let _ = writeln!(out, "  {row:?}: {}", keys.iter().map(one).collect::<Vec<_>>().join("; "));
        }
    }
    out
}

fn put_look(old: &Key, to: &KeyLook, change: &Map<String, Value>) -> Made<Key> {
    let mut m = change.clone();
    if to.width.is_some() || to.depth.is_some() {
        m.insert("size".into(), json!([to.width.unwrap_or(old.size.x), to.depth.unwrap_or(old.size.y)]));
    }
    let mut new = changed(old, &m)?;
    // It grows to one side, unless it is told where it goes.
    let at = DVec2::new(to.x.unwrap_or(new.at.x), to.y.unwrap_or(new.at.y));
    if !(at.is_finite() && at.abs().max_element() <= 100.0) {
        return Err("This place does not exist.".into());
    }
    new.at = at;
    Ok(new)
}

fn find_keys(set: &KeySet, names: &KeyNames) -> Made<Vec<u32>> {
    let one = |v: &Value| -> Made<Vec<u32>> {
        if let Some(n) = v.as_u64() {
            return set.keys.iter().find(|k| k.id as u64 == n).map(|k| vec![k.id]).ok_or_else(|| format!("There is no key with the number {n}."));
        }
        let text = v.as_str().ok_or_else(|| format!("{v} is not a key."))?.trim();
        let low = text.to_lowercase();
        let letter = |k: &Key| k.main.chars().count() == 1 && k.main.chars().all(char::is_alphabetic);
        let digit = |k: &Key| [&k.main, &k.shift].iter().any(|t| t.chars().count() == 1 && t.chars().all(|c| c.is_ascii_digit()));
        let same = |t: &str| !t.trim().is_empty() && t.trim().to_lowercase() == low;
        let mut found: Vec<u32> = set.keys.iter().filter(|k| same(&k.main)).map(|k| k.id).collect();
        if found.is_empty() {
            let fits = |k: &&Key| match low.as_str() {
                "all" => true,
                "letters" => letter(k),
                "numbers" => digit(k),
                "functions" => k.main.len() > 1 && k.main.starts_with('F') && k.main[1..].bytes().all(|b| b.is_ascii_digit()),
                "modifiers" => k.second,
                "space" | "spacebar" | "" => k.size.x >= 3.0 && k.main.trim().is_empty(),
                "function row" | "number row" | "top row" | "home row" | "bottom row" | "space row" => low == format!("{:?} row", k.row).to_lowercase(),
                _ => same(&k.shift) || same(&k.alt) || same(&k.front),
            };
            found = set.keys.iter().filter(fits).map(|k| k.id).collect();
        }
        if found.is_empty() { Err(format!("There is no key {text}. get_details of the set lists its keys. Rows are called \"function row\", \"number row\", \"top row\", \"home row\", \"bottom row\" and \"space row\".")) } else { Ok(found) }
    };
    let lists = match names {
        KeyNames::One(n) => vec![one(&json!(n))?],
        KeyNames::Many(l) => l.iter().map(one).collect::<Made<_>>()?,
    };
    let mut all: Vec<u32> = lists.concat();
    all.sort_unstable();
    all.dedup();
    if all.is_empty() { Err("Say which keys.".into()) } else { Ok(all) }
}
