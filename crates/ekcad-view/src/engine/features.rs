//! Turning sketches into solids, and working on edges and faces: what a click
//! picks, the live preview, and finishing or cancelling the step.

use ekcad_core::pairs::PairKind;
use super::sketching::{Ink, distance};
use super::*;
use ekcad_core::design::{Copies, Hinge, On};
use ekcad_core::feature::{Drawing, Finish, Form, Join, Profile};
use ekcad_core::formula::evaluate;
use ekcad_core::geom::EdgeRef;
use ekcad_core::outline::{BARS, CELLS, Outline, Region};
use ekcad_core::sketch::{Id, X_AXIS, Y_AXIS, is_built_in};
use ekcad_core::voronoi::{Cells, Source as Pattern};
use glam::DVec2;

/// A step that is being made or changed. It is already part of the design, so
/// the view shows its result, but undo only sees it once it is finished.
pub(super) struct Open {
    pub step: StepId,
    pub new: bool,
    pub before: Snapshot,
}

/// What the pointer is on while picking for a feature.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Aim {
    Area(StepId, usize),
    Curve(StepId, Id),
    Edge(BodyId, u32),
    Face(BodyId, u32),
    /// The face that was made under the pointer.
    Spread,
    /// A plane from the timeline.
    Plane(StepId),
    /// The arrow that sets the distance.
    Arrow,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Make {
    /// Starts an extrude, revolve, sweep, loft, fillet, chamfer, shell, plane,
    /// mirror, circular, row, path or voronoi.
    Begin { kind: String, color: u8 },
    Set { field: String, value: String },
    Toggle { field: String, on: bool },
    Choose { field: String, value: String },
    Join { join: Join },
    Target { id: BodyId },
    Finish,
    Cancel,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FeatureState {
    step: StepId,
    kind: &'static str,
    new: bool,
    /// Key, label, unit, formula, and the value if it differs from the formula.
    fields: Vec<(&'static str, &'static str, &'static str, String, Option<String>)>,
    toggles: Vec<(&'static str, &'static str, bool)>,
    /// Key, label, value, and the values to choose from with their names.
    choices: Vec<(&'static str, &'static str, String, Vec<(String, String)>)>,
    join: Option<Join>,
    target: Option<BodyId>,
    targets: Vec<(BodyId, String)>,
    picked: String,
    hint: &'static str,
    problem: Option<String>,
    note: Option<String>,
    ready: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SketchRow {
    id: StepId,
    kind: &'static str,
    name: String,
    hidden: bool,
}

pub(super) fn sketch_name(design: &Design, step: StepId) -> String {
    match design.step(step).map(|s| &s.op) {
        Some(Op::Sketch { name, .. } | Op::Voronoi { name, .. }) if !name.is_empty() => name.clone(),
        _ => "Sketch".into(),
    }
}

/// Whether a drawing is hidden. None if a step is no drawing. Areas can be
/// picked in sketches and in patterns.
pub(super) fn drawing_hidden(op: &Op) -> Option<bool> {
    if let Op::Sketch { hidden, .. } | Op::Voronoi { hidden, .. } = op { Some(*hidden) } else { None }
}

/// The body whose face a drawing is on, straight or by way of another sketch.
pub(super) fn body_under(design: &Design, step: StepId) -> Option<BodyId> {
    match &design.step(step)?.op {
        Op::Sketch { on: On::Face { body, .. }, .. } | Op::Voronoi { source: Some(Pattern::Face { body, .. }), .. } => Some(*body),
        Op::Voronoi { source: Some(Pattern::Areas { of }), .. } => body_under(design, of.sketch),
        _ => None,
    }
}

/// Hides the drawings that a step was made from. They are only in the way from then on.
pub(super) fn hide_used(design: &mut Design, step: StepId) -> bool {
    let mut any = false;
    for n in design.step(step).map(|s| s.needs()).unwrap_or_default() {
        if let Some(Op::Sketch { hidden, .. } | Op::Voronoi { hidden, .. }) = design.step_mut(n).map(|s| &mut s.op) {
            any |= !*hidden;
            *hidden = true;
        }
    }
    any
}

/// Whether two areas can only be picked together, as all cells of a pattern.
fn together(o: &Outline, a: usize, b: usize) -> bool {
    a == b || o.cells().is_some() && o.regions[a].ink == o.regions[b].ink
}

/// Short names used for icons and headings.
pub(super) fn kind_of(op: &Op) -> &'static str {
    match op {
        Op::Sketch { .. } => "sketch",
        Op::Voronoi { .. } => "voronoi",
        Op::Sign { .. } => "sign",
        Op::Mechanism { .. } => "mechanism",
        Op::Track { .. } => "track",
        Op::Pair { pair } => match pair.kind {
            PairKind::Bevel => "bevel",
            PairKind::Worm => "worm",
        },
        Op::Feature { form: Form::Extrude { .. }, .. } => "extrude",
        Op::Feature { form: Form::Revolve { .. }, .. } => "revolve",
        Op::Feature { form: Form::Sweep { .. }, .. } => "sweep",
        Op::Feature { form: Form::Loft { .. }, .. } => "loft",
        Op::Edges { kind: Finish::Fillet, .. } => "fillet",
        Op::Edges { kind: Finish::Chamfer, .. } => "chamfer",
        Op::Shell { .. } => "shell",
        Op::Plane { .. } => "plane",
        Op::Stretch { .. } => "stretch",
        Op::Copies { how: Copies::Mirror { .. }, .. } => "mirror",
        Op::Copies { how: Copies::Circle { .. }, .. } => "circular",
        Op::Copies { how: Copies::Row { .. }, .. } => "row",
        Op::Copies { how: Copies::Path { .. }, .. } => "path",
        Op::Object { .. } => "object",
        Op::Keys { .. } => "keys",
        Op::Case { .. } => "case",
        Op::Head { .. } => "head",
        Op::Map { .. } => "map",
        Op::Blocks { .. } => "blocks",
        Op::Import { .. } => "import",
        Op::Scad { .. } => "scad",
        Op::ByColor { .. } => "colors",
        Op::Pieces { .. } => "pieces",
        Op::Kept { .. } => "sculpt",
        _ => "",
    }
}

fn empty(op: &Op) -> bool {
    match op {
        Op::Sketch { sketch, .. } => sketch.is_empty(),
        Op::Voronoi { source, .. } => source.is_none(),
        Op::Feature { form, .. } => form.profiles().iter().all(|p| p.regions.is_empty()),
        Op::Edges { edges, .. } => edges.is_empty(),
        Op::Shell { faces, .. } => faces.is_empty(),
        _ => false,
    }
}

/// Whether something still has to be picked before a step can work.
fn incomplete(op: &Op) -> bool {
    empty(op)
        || match op {
            Op::Feature { form: Form::Revolve { axis, .. }, .. } => axis.is_none(),
            Op::Feature { form: Form::Sweep { curves, .. }, .. } => curves.is_empty(),
            Op::Feature { form: Form::Loft { profiles, .. }, .. } => profiles.len() < 2,
            Op::Copies { how: Copies::Path { curves, .. }, .. } => curves.is_empty(),
            _ => false,
        }
}

fn plural(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

pub(super) fn fill(out: &mut Vec<GpuVertex>, plane: &Placement, r: &Region, color: Rgba) {
    for p in r.fill.iter().flatten() {
        out.push(GpuVertex { position: plane.point(DVec3::new(p.x, p.y, 0.0)).as_vec3(), normal: Vec3::Z, color });
    }
}

/// The plane of a new sketch on a face: level where the face allows it.
pub(super) fn level(normal: DVec3) -> DVec3 {
    DVec3::Z.cross(normal).try_normalize().filter(|_| normal.z.abs() < 0.9999).unwrap_or(DVec3::X)
}

impl Engine {
    /// The design changed as part of an open step. Undo does not see it yet.
    pub(super) fn touch(&mut self) {
        self.revs += 1;
        self.rev = self.revs;
        self.changed();
    }

    /// Opens an earlier step for changes. The timeline goes back to it meanwhile.
    pub(super) fn open_step(&mut self, step: StepId) {
        let Some(at) = self.design.steps.iter().position(|s| s.id == step) else { return };
        let before = self.snapshot();
        self.open = Some(Open { step, new: false, before });
        self.selection.clear();
        self.state.mode = Mode::Select;
        self.state.warning = None;
        if self.design.active().len() != at + 1 {
            self.design.rollback = Some(at + 1).filter(|n| *n < self.design.steps.len());
            self.touch();
        }
    }

    /// Accepts the open step, as one entry for undo.
    pub(super) fn finish_open(&mut self) {
        self.begin_next = None;
        if self.open.is_none() {
            return;
        }
        self.close_sketch();
        let Some(open) = self.open.take() else { return };
        self.aim = None;
        self.drag = None;
        if open.new && self.design.step(open.step).is_none_or(|s| empty(&s.op)) {
            return self.restore(open.before);
        }
        let (saved, recovered) = (self.rev == self.saved_rev, self.rev == self.recovery_rev);
        let rollback = self.design.rollback;
        let mut changed = false;
        if !open.new {
            self.design.rollback = open.before.design.rollback;
            changed = self.design.rollback != rollback;
        }
        let text = |d: &Design| serde_json::to_string(d).unwrap_or_default();
        if text(&self.design) == text(&open.before.design) {
            return self.restore(open.before);
        }
        if open.new && matches!(self.design.step(open.step).map(|s| &s.op), Some(Op::Feature { .. } | Op::Voronoi { .. })) {
            changed |= hide_used(&mut self.design, open.step);
        }
        self.selection = self.design.out(BodyId(open.step, 0)).map(|_| BodyId(open.step, 0)).into_iter().collect();
        self.selection.retain(|id| self.design.user_of(*id).is_none());
        if open.new && matches!(self.design.step(open.step).map(|s| &s.op), Some(Op::Plane { .. })) {
            self.use_plane(open.step);
        }
        self.push_undo(Entry::Design(Box::new(open.before)));
        if changed {
            self.touch();
            // What was saved is this same design.
            if saved {
                self.saved_rev = self.rev;
            }
            if recovered {
                self.recovery_rev = self.rev;
            }
        }
    }

    /// Drops the open step, or everything that was changed about it.
    pub(super) fn cancel_open(&mut self) {
        self.begin_next = None;
        self.aim = None;
        self.drag = None;
        if let Some(s) = self.sketching.take() {
            self.camera = s.camera();
        }
        if let Some(open) = self.open.take() {
            self.restore(open.before);
        }
        self.state.warning = None;
    }

    fn restore(&mut self, s: Snapshot) {
        let next = self.design.next.max(s.design.next);
        (self.design, self.selection, self.rev) = (s.design, s.selection, s.rev);
        self.design.next = next;
        self.changed();
    }

    /// The design with an open step as it would be if it were finished now.
    pub(super) fn with_open(&self, mut d: Design) -> Design {
        let Some(open) = &self.open else { return d };
        if open.new && self.design.step(open.step).is_none_or(|s| empty(&s.op)) {
            return open.before.design.clone();
        }
        if !open.new {
            d.rollback = open.before.design.rollback;
        }
        d
    }

    pub(super) fn open_op(&self) -> Option<&Op> {
        let open = self.open.as_ref().filter(|_| self.sketching.is_none())?;
        self.design.step(open.step).map(|s| &s.op)
    }

    pub(super) fn shaping(&self) -> bool {
        self.open.is_some() && self.sketching.is_none()
    }

    /// Follows a body through later steps to what is left of it now.
    fn newest(&self, mut id: BodyId, but: StepId) -> BodyId {
        while let Some(user) = self.design.user_of(id).filter(|u| *u != but) {
            id = BodyId(user, 0);
        }
        id
    }

    /// Bodies that a step can change.
    pub(super) fn targets_for(&self, step: StepId) -> Vec<BodyId> {
        let before = self.design.active().iter().take_while(|s| s.id != step).filter(|s| s.alive());
        before
            .flat_map(|s| (0..s.outs.len()).map(|i| BodyId(s.id, i as u8)))
            .filter(|id| self.design.out(*id).is_some_and(|o| !o.removed && !o.hidden))
            // A case has a place for every piece it could have.
            .filter(|id| self.shown.body(*id).is_some() || !self.design.step(id.0).is_some_and(|s| has_places(&s.op)))
            .filter(|id| self.design.user_of(*id).is_none_or(|u| u == step))
            .collect()
    }

    pub(super) fn make(&mut self, action: Make) {
        self.state.warning = None;
        self.state.notice = None;
        match action {
            Make::Begin { kind, color } => {
                self.finish_open();
                if self.shown_rev != self.rev {
                    // The sketch it starts from is still being worked out.
                    self.begin_next = Some((kind, color));
                } else {
                    self.begin(&kind, color);
                }
            }
            Make::Finish => self.finish_open(),
            Make::Cancel => self.cancel_open(),
            Make::Set { field, value } => self.shape(|op| {
                let value = value.trim().to_string();
                match (op, field.as_str()) {
                    (Op::Feature { form: Form::Extrude { distance, .. }, .. }, "distance") => *distance = value,
                    (Op::Feature { form: Form::Extrude { back, .. }, .. }, "back") => *back = value,
                    (Op::Feature { form: Form::Extrude { taper, .. }, .. }, "taper") => *taper = value,
                    (Op::Feature { form: Form::Revolve { angle, .. }, .. }, "angle") => *angle = value,
                    (Op::Edges { size, .. }, "size") => *size = value,
                    (Op::Shell { thickness, .. }, "thickness") => *thickness = value,
                    (Op::Plane { plane, .. }, "offset") => plane.offset = value,
                    (Op::Plane { plane, .. }, "angle") => plane.angle = value,
                    (Op::Copies { how, .. }, field) => planes::set_copies(how, field, value),
                    (Op::Voronoi { cells, .. }, field) => {
                        if let Some(f) = cells.formula_mut(field) {
                            *f = value;
                        }
                    }
                    _ => {}
                }
            }),
            Make::Toggle { field, on } => self.shape(|op| match (op, field.as_str()) {
                (Op::Feature { form: Form::Extrude { flip, both, .. }, .. }, "flip") => (*flip, *both) = (on, false),
                (Op::Feature { form: Form::Extrude { through, .. }, .. }, "through") => *through = on,
                (Op::Feature { form: Form::Loft { smooth, .. }, .. }, "smooth") => *smooth = on,
                (Op::Copies { join, .. }, "join") => *join = on,
                (Op::Copies { how: Copies::Path { turn, .. }, .. }, "turn") => *turn = on,
                _ => {}
            }),
            Make::Choose { field, value } if field == "use" => self.use_part(value == "cells"),
            Make::Choose { field, value } => self.choose(&field, &value),
            Make::Join { join } => self.set_join(join, None),
            Make::Target { id } => {
                if let Some(Op::Feature { join, .. }) = self.open_op() {
                    self.set_join(*join, Some(id));
                }
            }
        }
    }

    /// Changes the open step and rebuilds.
    pub(super) fn shape(&mut self, edit: impl FnOnce(&mut Op)) {
        let Some(step) = self.open.as_ref().filter(|_| self.sketching.is_none()).map(|o| o.step) else { return };
        let Some(op) = self.design.step_mut(step).map(|s| &mut s.op) else { return };
        let before = op.clone();
        edit(op);
        if *op != before {
            self.touch();
        }
    }

    fn set_join(&mut self, join: Join, target: Option<BodyId>) {
        let Some((step, new)) = self.open.as_ref().map(|o| (o.step, o.new)) else { return };
        let Some(Op::Feature { form, target: old, .. }) = self.open_op() else { return };
        // A sketch on a body belongs to that body.
        let own = form.profiles().first().and_then(|p| body_under(&self.design, p.sketch)).map(|b| self.newest(b, step));
        let list = self.targets_for(step);
        let chosen = self.open.as_ref().and_then(|o| o.before.selection.first().copied());
        let target = [target, *old, own, chosen].into_iter().flatten().find(|t| list.contains(t)).or(list.first().copied());
        if join != Join::New && target.is_none() {
            self.state.warning = Some("There is no other body to join this with.".into());
            return;
        }
        let kept = target.and_then(|t| self.design.out(t)).cloned().unwrap_or_default();
        let paint = self.paint;
        let Some(s) = self.design.step_mut(step) else { return };
        let Op::Feature { form, join: j, target: t } = &mut s.op else { return };
        let was = (*j, *t);
        *j = join;
        *t = target.filter(|_| join != Join::New);
        if let Form::Extrude { flip, through, .. } = form {
            // Cutting starts at the face and goes inward, adding goes outward.
            if new && own.is_some() && was.0 != join {
                *flip = matches!(join, Join::Cut | Join::Intersect);
            }
            // What stands on a face does not go through it.
            *through &= join != Join::New && !(new && own.is_some() && was.0 != join && join == Join::Add);
        }
        if was != (*j, *t) && (was.0 == Join::New) != (join == Join::New) {
            let color = (join == Join::New).then_some(paint);
            s.outs[0] = Out { color, hole: join != Join::New && kept.hole, ..Default::default() };
        }
        self.touch();
    }

    /// Takes the bars or the cells of a pattern for the open step.
    fn use_part(&mut self, cells: bool) {
        let shown = &self.shown;
        let patterns: Vec<StepId> = shown.sketches.iter().filter(|(_, d)| d.outline.cells().is_some()).map(|(id, _)| *id).collect();
        let mut home = None;
        self.shape(|op| {
            let Op::Feature { form, .. } = op else { return };
            for p in form.profiles_mut().iter_mut().filter(|p| patterns.contains(&p.sketch)) {
                p.regions = vec![Outline::part_of_pattern(cells)];
                home = home.or(Some(p.sketch));
            }
        });
        if let Some(d) = home {
            self.turn_join(d, cells);
        }
    }

    /// Goes from raising to cutting or back, when the bars take the place of
    /// the cells or the other way around. A body of its own stays one.
    fn turn_join(&mut self, drawing: StepId, cells: bool) {
        let from = if cells { Join::Add } else { Join::Cut };
        if matches!(self.open_op(), Some(Op::Feature { join, .. }) if *join == from) {
            self.start_join(drawing, cells);
        }
    }

    /// What a step on a face does at first: bars stand on it, cells go through
    /// the body.
    fn start_join(&mut self, drawing: StepId, cells: bool) {
        let Some((step, body)) = self.open.as_ref().map(|o| o.step).zip(body_under(&self.design, drawing)) else { return };
        self.set_join(if cells { Join::Cut } else { Join::Add }, Some(self.newest(body, step)));
        self.shape(|op| {
            if let Op::Feature { form: Form::Extrude { flip, through, both, .. }, join: Join::Add | Join::Cut, .. } = op {
                (*flip, *through, *both) = (cells, cells, false);
            }
        });
    }

    pub(super) fn begin(&mut self, kind: &str, color: u8) {
        self.paint = color;
        self.state.mode = Mode::Select;
        let visible: Vec<StepId> = self
            .design
            .active()
            .iter()
            .filter(|s| !s.suppressed && drawing_hidden(&s.op) == Some(false))
            .filter(|s| self.shown.sketches.get(&s.id).is_some_and(|d| !d.outline.regions.is_empty()))
            .map(|s| s.id)
            .collect();
        let solid = |id: &BodyId| self.shown.body(*id).is_some_and(|b| b.part.is_solid());
        let open: Vec<BodyId> = self.targets_for(0).into_iter().filter(solid).collect();
        if ["plane", "mirror", "circular", "row", "path"].contains(&kind) {
            return self.begin_layout(kind);
        }
        if kind == "voronoi" {
            return self.begin_voronoi(&visible);
        }
        let zero = || "0".to_string();
        let form = match kind {
            "extrude" => Some(Form::Extrude { profiles: vec![], distance: "10".into(), back: zero(), taper: zero(), flip: false, through: false, both: false }),
            "revolve" => Some(Form::Revolve { profiles: vec![], axis: None, angle: "360".into() }),
            "sweep" => Some(Form::Sweep { profiles: vec![], path: None, curves: vec![] }),
            "loft" => Some(Form::Loft { profiles: vec![], smooth: false }),
            _ => None,
        };
        let out = Out { color: Some(color), ..Default::default() };
        let (op, out) = match form {
            Some(form) => {
                if visible.is_empty() {
                    let hidden = self.design.steps.iter().any(|s| drawing_hidden(&s.op) == Some(true));
                    let more = if hidden { ", or show an earlier sketch in Objects" } else { "" };
                    self.state.warning = Some(format!("Draw a closed shape in a sketch first{more}."));
                    return;
                }
                (Op::Feature { form, join: Join::New, target: None }, out)
            }
            None => {
                let chosen = self.selection.iter().find(|id| open.contains(id)).or(open.first()).copied();
                let Some(input) = chosen else {
                    self.state.warning = Some("This needs a solid body. Sculpted bodies and meshes have no edges or faces to pick.".into());
                    return;
                };
                let hole = self.design.out(input).is_some_and(|o| o.hole);
                let op = match kind {
                    "fillet" => Op::Edges { kind: Finish::Fillet, input, edges: vec![], size: "2".into() },
                    "chamfer" => Op::Edges { kind: Finish::Chamfer, input, edges: vec![], size: "1".into() },
                    "shell" => Op::Shell { input, faces: vec![], thickness: "2".into() },
                    _ => return,
                };
                (op, Out { hole, ..Default::default() })
            }
        };
        let picks_areas = matches!(op, Op::Feature { .. });
        let before = self.snapshot();
        let step = self.design.add(op, vec![out]);
        self.open = Some(Open { step, new: true, before });
        self.selection.clear();
        // With only one area to choose from, there is nothing to ask. Of a
        // pattern it is the bars.
        let newest = visible.last().copied().filter(|_| picks_areas && kind != "loft");
        match newest.filter(|s| self.shown.sketches[s].outline.drawn().len() == 1 || self.shown.sketches[s].outline.cells().is_some()) {
            Some(s) => self.toggle_area(s, 0),
            None => self.touch(),
        }
    }

    fn begin_voronoi(&mut self, visible: &[StepId]) {
        if visible.is_empty() && !self.items.iter().any(|i| self.is_drawn(i)) {
            self.state.warning = Some("A pattern goes on a flat face or into a closed shape of a sketch. Add a shape first.".into());
            return;
        }
        let only = visible.last().copied().filter(|s| {
            let o = &self.shown.sketches[s].outline;
            o.cells().is_none() && o.regions.len() == 1
        });
        let before = self.snapshot();
        let count = self.design.steps.iter().filter(|s| matches!(s.op, Op::Voronoi { .. })).count();
        let name = if count == 0 { "Voronoi".into() } else { format!("Voronoi {}", count + 1) };
        let step = self.design.add(Op::Voronoi { name, hidden: false, source: None, cells: Cells::default() }, vec![]);
        self.open = Some(Open { step, new: true, before });
        self.selection.clear();
        match only {
            Some(s) => self.toggle_area(s, 0),
            None => self.touch(),
        }
    }

    fn toggle_area(&mut self, sketch: StepId, area: usize) {
        let Some(drawing) = self.shown.sketches.get(&sketch).cloned() else { return };
        let mark = drawing.outline.mark(area);
        let Some(new) = self.open.as_ref().map(|o| o.new) else { return };
        let mut first = false;
        // Whether bars and cells are chosen, for a pattern.
        let parts = |op: Option<&Op>| {
            let Some(Op::Feature { form, .. }) = op else { return [false; 2] };
            let chosen = |ink| form.profiles().iter().any(|p| p.sketch == sketch && p.regions.iter().any(|r| r.curves == [ink]));
            [chosen(BARS), chosen(CELLS)]
        };
        let before = parts(self.open_op());
        self.shape(|op| {
            if let Op::Voronoi { source, .. } = op {
                match source {
                    Some(Pattern::Areas { of }) if of.sketch == sketch => {
                        match of.regions.iter().position(|r| drawing.outline.find(r).contains(&area)) {
                            Some(i) => _ = of.regions.remove(i),
                            None => of.regions.push(mark),
                        }
                        if of.regions.is_empty() {
                            *source = None;
                        }
                    }
                    _ => *source = Some(Pattern::Areas { of: Profile { sketch, regions: vec![mark] } }),
                }
                return;
            }
            let Op::Feature { form, .. } = op else { return };
            first = form.profiles().iter().all(|p| p.regions.is_empty());
            let several = matches!(form, Form::Extrude { .. } | Form::Loft { .. });
            let profiles = form.profiles_mut();
            if !several {
                profiles.retain(|p| p.sketch == sketch);
            }
            match profiles.iter_mut().find(|p| p.sketch == sketch) {
                Some(p) => match p.regions.iter().position(|r| drawing.outline.find(r).contains(&area)) {
                    Some(i) => _ = p.regions.remove(i),
                    None => p.regions.push(mark),
                },
                None => profiles.push(Profile { sketch, regions: vec![mark] }),
            }
            profiles.retain(|p| !p.regions.is_empty());
            if let Form::Revolve { profiles, axis, .. } = form
                && axis.is_none_or(|a| profiles.is_empty() || drawing.sketch.curves.get(a).is_none())
            {
                // A single construction line is meant to be the axis.
                let mut lines = drawing.sketch.curves.iter().filter(|(id, c)| c.construction && c.form.is_line() && !is_built_in(*id));
                *axis = lines.next().filter(|_| lines.next().is_none()).map(|l| l.0);
            }
        });
        let after = parts(self.open_op());
        let pattern = drawing.outline.cells().is_some();
        if first && new {
            self.start_join(sketch, pattern && after[1]);
        } else if new && pattern && after != before && after[0] != after[1] {
            self.turn_join(sketch, after[1]);
        }
    }

    fn toggle_curve(&mut self, sketch: StepId, curve: Id) {
        let Some(d) = self.shown.sketches.get(&sketch).cloned() else { return };
        self.shape(|op| match op {
            Op::Feature { form: Form::Revolve { axis, .. }, .. } => *axis = Some(curve),
            Op::Feature { form: Form::Sweep { path, curves, .. }, .. } | Op::Copies { how: Copies::Path { sketch: path, curves, .. }, .. } => {
                if *path == Some(sketch) && curves.contains(&curve) {
                    (*path, *curves) = (None, vec![]);
                } else {
                    (*path, *curves) = (Some(sketch), d.sketch.connected(curve));
                    if !curves.contains(&curve) {
                        *curves = vec![curve];
                    }
                }
            }
            _ => {}
        });
    }

    /// What a pattern on a face fills now, and where.
    pub(super) fn filled(&self, step: StepId) -> Option<(Vec<ekcad_core::outline::Loops>, Placement)> {
        let d = self.shown.sketches.get(&step)?;
        Some((d.outline.filled()?.to_vec(), d.plane))
    }
    pub(super) fn all_filled(&self) -> HashMap<StepId, (Vec<ekcad_core::outline::Loops>, Placement)> {
        self.shown.sketches.keys().filter_map(|id| Some((*id, self.filled(*id)?))).collect()
    }

    // ---- Picking ----

    /// Sketches that can be seen, and picked from.
    fn drawings(&self) -> Vec<(StepId, &Arc<Drawing>)> {
        let used = self.open_op().map(|_| self.design.step(self.open.as_ref().unwrap().step).unwrap().needs()).unwrap_or_default();
        let drawn = self.sketching.as_ref().map(|s| s.step);
        self.design
            .active()
            .iter()
            .filter(|s| !s.suppressed && Some(s.id) != drawn)
            .filter(|s| drawing_hidden(&s.op).is_some_and(|h| !h || used.contains(&s.id) || self.open.as_ref().is_some_and(|o| o.step == s.id)))
            .filter_map(|s| Some((s.id, self.shown.sketches.get(&s.id)?)))
            .collect()
    }

    fn on_drawing(&self, d: &Drawing, at: Vec2) -> Option<(f64, DVec2)> {
        let (eye, ray) = self.ray(at);
        let hit = meet(eye, ray, d.plane.pos, d.plane.rot * DVec3::Z)?;
        Some((hit.distance(eye), d.plane.inverse().point(hit).truncate()))
    }

    fn area_at(&self, at: Vec2) -> Option<(f64, Aim)> {
        let mut best: Option<(f64, f64, Aim)> = None;
        // A pattern goes into plain areas, and not into another pattern.
        let plain = matches!(self.open_op(), Some(Op::Voronoi { .. }));
        for (id, d) in self.drawings().into_iter().filter(|(_, d)| !plain || d.outline.cells().is_none()) {
            let Some((far, p)) = self.on_drawing(d, at) else { continue };
            let Some(r) = d.outline.pick(p) else { continue };
            let area = d.outline.regions[r].area;
            // The nearest one; of several in the same plane, the smallest.
            if best.is_none_or(|b| far < b.0 - 0.01 || far < b.0 + 0.01 && area < b.1) {
                best = Some((far, area, Aim::Area(id, r)));
            }
        }
        best.map(|b| (b.0, b.2))
    }

    /// Whether the pointer is on the face that the open pattern already fills.
    fn on_own_face(&self, op: &Op, at: Vec2, far: f64) -> bool {
        let Op::Voronoi { source: Some(Pattern::Face { .. }), .. } = op else { return false };
        let own = self.open.as_ref().and_then(|o| self.shown.sketches.get(&o.step));
        own.and_then(|d| Some((d, self.on_drawing(d, at)?))).is_some_and(|(d, (away, p))| (away - far).abs() < 0.1 && d.outline.pick(p).is_some())
    }

    pub(super) fn curve_at(&self, at: Vec2, wanted: impl Fn(StepId, Id, bool) -> bool) -> Option<Aim> {
        let mut best: Option<(f64, Aim)> = None;
        for (id, d) in self.drawings() {
            let Some((_, p)) = self.on_drawing(d, at) else { continue };
            let mm = self.camera.mm_per_point(d.plane.point(DVec3::new(p.x, p.y, 0.0)).as_vec3(), self.view_size()) as f64;
            for (c, curve) in d.sketch.curves.iter().filter(|(c, k)| wanted(id, *c, k.form.is_line())) {
                let _ = curve;
                let far = distance(&d.sketch, c, p).0 / mm + if is_built_in(c) { 3.0 } else { 0.0 };
                if far < best.map_or(8.0, |b| b.0) {
                    best = Some((far, Aim::Curve(id, c)));
                }
            }
        }
        best.map(|b| b.1)
    }

    /// Planes and lines can come from any body that was there before.
    pub(super) fn came_before(&self, i: &Item, step: StepId, input: Option<BodyId>) -> bool {
        !i.hidden && (!i.used || Some(i.id) == input) && self.design.active().iter().take_while(|s| s.id != step).any(|s| s.id == i.id.0)
    }

    /// Bodies whose edges and faces can be picked: the one that is being worked
    /// on, or any solid while nothing has been picked yet.
    fn workable(&self) -> Vec<&Item> {
        if let Some(s) = &self.sketching {
            return self.items.iter().filter(|i| i.part.is_solid() && self.came_before(i, s.step, None)).collect();
        }
        let Some(op) = self.open_op() else {
            let any = self.state.mode == Mode::Measure;
            return self.items.iter().filter(|i| any && i.part.is_solid() && self.is_drawn(i)).collect();
        };
        let input = op.passes();
        let step = self.open.as_ref().map_or(0, |o| o.step);
        if matches!(op, Op::Plane { .. } | Op::Copies { .. } | Op::Voronoi { .. }) {
            return self.items.iter().filter(|i| i.part.is_solid() && self.came_before(i, step, input)).collect();
        }
        let any = empty(op).then(|| self.targets_for(step)).unwrap_or_default();
        self.items.iter().filter(|i| i.part.is_solid() && (Some(i.id) == input || any.contains(&i.id))).collect()
    }

    pub(super) fn edge_at(&self, at: Vec2) -> Option<Aim> {
        let size = self.view_size();
        let (eye, _) = self.ray(at);
        let mut best: Option<(f32, f64, Aim)> = None;
        let bodies = self.workable();
        let cut = self.section_plane().filter(|(n, w)| n.dot(eye) > *w);
        // Meshes have no edges to pick, but they hide what is behind them.
        let meshes: Vec<&Item> = self.items.iter().filter(|i| !i.part.is_solid() && self.is_drawn(i)).collect();
        for i in &bodies {
            for (n, e) in i.part.edges.iter().enumerate().filter(|(_, e)| !e.seam) {
                let world: Vec<DVec3> = e.points.iter().map(|p| i.place.point(p.as_dvec3())).collect();
                let flat: Vec<Option<Vec2>> = world.iter().map(|p| self.camera.project(p.as_vec3(), size)).collect();
                for k in 1..world.len() {
                    let (Some(a), Some(b)) = (flat[k - 1], flat[k]) else { continue };
                    let t = ((at - a).dot(b - a) / (b - a).length_squared().max(1e-6)).clamp(0.0, 1.0);
                    let gap = at.distance(a.lerp(b, t));
                    if gap > 8.0 {
                        continue;
                    }
                    let p = world[k - 1].lerp(world[k], t as f64);
                    if self.is_cut(p) {
                        continue;
                    }
                    let far = p.distance(eye);
                    if best.is_some_and(|b| gap > b.0 + 2.0 || gap > b.0 - 2.0 && far >= b.1) {
                        continue;
                    }
                    // An edge behind a body cannot be meant.
                    let hidden = bodies.iter().chain(&meshes).any(|i| {
                        let back = i.place.inverse();
                        // What was cut away in front hides nothing.
                        let from = cut.map_or(eye, |(n, w)| eye + (p - eye) * ((w - n.dot(eye)) / n.dot(p - eye)).clamp(0.0, 1.0));
                        let hit = i.part.raycast(back.point(from).as_vec3(), (back.rot * ((p - eye) / far)).as_vec3());
                        hit.is_some_and(|h| (h.0 as f64) * i.place.scale < from.distance(p) - 0.02 - far * 1e-4)
                    });
                    if !hidden {
                        best = Some((gap, far, Aim::Edge(i.id, n as u32)));
                    }
                }
            }
        }
        best.map(|b| b.2)
    }

    pub(super) fn face_at(&self, at: Vec2) -> Option<Aim> {
        let (eye, ray) = self.ray(at);
        let hits = self.workable().into_iter().filter_map(|i| {
            let back = i.place.inverse();
            let (d, _, face) = i.part.raycast(back.point(eye).as_vec3(), (back.rot * ray).as_vec3())?;
            Some((d as f64 * i.place.scale, Aim::Face(i.id, face?)))
        });
        hits.min_by(|a, b| a.0.total_cmp(&b.0)).map(|h| h.1)
    }

    /// The foot of the distance arrow, its direction, and the distance it shows.
    fn arrow(&self) -> Option<(DVec3, DVec3, f64)> {
        if let Some(a) = self.plane_arrow() {
            return Some(a);
        }
        let Some(Op::Feature { form: Form::Extrude { profiles, distance, flip, through: false, .. }, .. }) = self.open_op() else {
            return None;
        };
        let p = profiles.first()?;
        let d = self.shown.sketches.get(&p.sketch)?;
        let r = &d.outline.regions[*d.outline.find(p.regions.first()?).first()?];
        let up = d.plane.rot * DVec3::Z * if *flip { -1.0 } else { 1.0 };
        let length = evaluate(distance, &self.design.parameters).ok().filter(|v| v.abs() <= 10_000.0)?;
        Some((d.plane.point(DVec3::new(r.point.x, r.point.y, 0.0)), up, length))
    }

    /// Where along the arrow's line the pointer is.
    pub(super) fn along_arrow(&self, foot: DVec3, up: DVec3, at: Vec2) -> Option<f64> {
        let (eye, ray) = self.ray(at);
        let n = ray.cross(up).cross(ray);
        (n.dot(up).abs() > 1e-3).then(|| n.dot(eye - foot) / n.dot(up))
    }

    pub(super) fn hover_feature(&mut self, at: Vec2) {
        let size = self.view_size();
        let arrow = self.arrow().filter(|(foot, up, length)| {
            let mm = self.camera.mm_per_point(foot.as_vec3(), size) as f64;
            (0..8).any(|i| {
                let p = *foot + *up * (length + (4.0 + i as f64 * 4.0) * mm);
                self.camera.project(p.as_vec3(), size).is_some_and(|q| q.distance(at) < 9.0)
            })
        });
        let flat = match self.open_op() {
            Some(Op::Copies { how, .. }) => !matches!(how, Copies::Path { .. }),
            Some(Op::Plane { .. } | Op::Voronoi { .. }) => true,
            _ => false,
        };
        if flat && arrow.is_none() {
            self.find_spread(at);
        } else {
            self.spread = None;
        }
        self.aim = if arrow.is_some() {
            Some(Aim::Arrow)
        } else {
            match self.open_op() {
                Some(Op::Feature { form, .. }) => {
                    let home = form.profiles().first().map(|p| p.sketch);
                    let curve = match form {
                        Form::Revolve { .. } if home.is_some() => self.curve_at(at, |s, _, line| Some(s) == home && line),
                        Form::Sweep { .. } if home.is_some() => self.curve_at(at, |s, c, _| Some(s) != home && !is_built_in(c)),
                        _ => None,
                    };
                    curve.or_else(|| self.area_at(at).map(|a| a.1))
                }
                Some(Op::Edges { .. }) => self.edge_at(at),
                Some(Op::Shell { .. }) => self.face_at(at),
                Some(op @ Op::Voronoi { .. }) => {
                    // An area on a face comes before that face.
                    let far = self.pick(at).map_or(f64::MAX, |p| p.1.distance(self.camera.eye().as_dvec3()));
                    self.area_at(at).filter(|a| a.0 < far + 0.1).map(|a| a.1).or_else(|| self.flat_at(op, at).filter(|_| !self.on_own_face(op, at, far)))
                }
                Some(op @ (Op::Plane { .. } | Op::Copies { .. })) => self.aim_layout(op, at),
                _ => None,
            }
        };
        if self.aim != Some(Aim::Spread) {
            self.spread = None;
        }
    }

    pub(super) fn press_feature(&mut self, at: Vec2) -> Option<Drag> {
        self.state.warning = None;
        match self.aim {
            None => return Some(Drag::Orbit { click: false }),
            Some(Aim::Arrow) => {
                let (foot, up, length) = self.arrow()?;
                return Some(Drag::Arrow { foot, up, shift: length - self.along_arrow(foot, up, at)?, start: at });
            }
            Some(Aim::Area(s, r)) => self.toggle_area(s, r),
            Some(Aim::Curve(s, c)) => self.toggle_curve(s, c),
            Some(aim @ (Aim::Plane(_) | Aim::Edge(..) | Aim::Face(..) | Aim::Spread))
                if matches!(self.open_op(), Some(Op::Plane { .. } | Op::Copies { .. } | Op::Voronoi { .. })) =>
            {
                self.press_layout(aim)
            }
            Some(Aim::Plane(_) | Aim::Spread) => {}
            Some(Aim::Edge(body, n)) => {
                let Some(part) = self.item(body).map(|i| i.part.clone()) else { return None };
                let hole = self.design.out(body).is_some_and(|o| o.hole);
                self.shape(|op| {
                    let Op::Edges { input, edges, .. } = op else { return };
                    *input = body;
                    match edges.iter().position(|e| e.find(&part.edges) == Some(n as usize)) {
                        Some(i) => _ = edges.remove(i),
                        None => edges.push(EdgeRef::new(&part.edges, n)),
                    }
                });
                self.inherit(hole);
            }
            Some(Aim::Face(body, n)) => {
                let Some(part) = self.item(body).map(|i| i.part.clone()) else { return None };
                let hole = self.design.out(body).is_some_and(|o| o.hole);
                self.shape(|op| {
                    let Op::Shell { input, faces, .. } = op else { return };
                    *input = body;
                    match faces.iter().position(|f| f.find(&part.faces) == Some(n as usize)) {
                        Some(i) => _ = faces.remove(i),
                        None => faces.push(FaceRef::new(&part.faces, n)),
                    }
                });
                self.inherit(hole);
            }
        }
        None
    }

    /// A changed body stays a hole if it was one.
    fn inherit(&mut self, hole: bool) {
        if let Some(o) = self.open.as_ref().filter(|o| o.new).map(|o| BodyId(o.step, 0)).and_then(|id| self.design.out_mut(id)) {
            o.hole = hole;
        }
    }

    pub(super) fn pull_arrow(&mut self, foot: DVec3, up: DVec3, shift: f64, at: Vec2) {
        let Some(now) = self.along_arrow(foot, up, at) else { return };
        let grid = self.state.grid;
        let mut length = now + shift;
        length = if grid > 0.0 { (length / grid).round() * grid } else { (length * 100.0).round() / 100.0 };
        let plane = matches!(self.open_op(), Some(Op::Plane { .. } | Op::Copies { .. }));
        if length == 0.0 && !plane || length.abs() > 9_999.0 {
            return;
        }
        if self.set_offset(length) {
            return;
        }
        // `up` stays as it was when the drag began, whichever way it goes now.
        let Some(Op::Feature { form, join, target }) = self.open_op() else { return };
        let Some(p) = form.profiles().first() else { return };
        let Some(normal) = self.shown.sketches.get(&p.sketch).map(|d| d.plane.rot * DVec3::Z) else { return };
        let away = up.dot(normal) > 0.0;
        let turned = away != (length > 0.0);
        // Pushing a sketch into the body it is on cuts, pulling it out adds.
        let step = self.open.as_ref().map_or(0, |o| o.step);
        let on_target = target.is_some() && body_under(&self.design, p.sketch).map(|b| self.newest(b, step)) == *target;
        let auto = self.open.as_ref().is_some_and(|o| o.new) && on_target && matches!(join, Join::Add | Join::Cut);
        self.shape(|op| {
            let Op::Feature { form: Form::Extrude { distance, flip, .. }, join, .. } = op else { return };
            *distance = format!("{}", (length.abs() * 1000.0).round() / 1000.0);
            *flip = turned;
            if auto {
                *join = if turned { Join::Cut } else { Join::Add };
            }
        });
    }

    // ---- State and drawing ----

    pub(super) fn sketch_rows(&self) -> Vec<SketchRow> {
        let rows = self.design.active().iter().filter(|s| !s.suppressed).filter_map(|s| match &s.op {
            op @ (Op::Sketch { hidden, .. } | Op::Voronoi { hidden, .. }) => Some(SketchRow { id: s.id, kind: kind_of(op), name: sketch_name(&self.design, s.id), hidden: *hidden }),
            _ => None,
        });
        rows.collect()
    }

    /// Name, formula, and the value now or what is wrong with it.
    pub(super) fn parameter_rows(&self) -> Vec<(String, String, String)> {
        let names = &self.design.parameters;
        let value = |f: &str| evaluate(f, names).map_or_else(|e| e, |v| format!("{}", (v * 1000.0).round() / 1000.0));
        names.iter().map(|(n, f)| (n.clone(), f.clone(), value(f))).collect()
    }

    /// The open step while it still needs something. That is no problem yet.
    pub(super) fn unfinished(&self, step: StepId) -> bool {
        self.open.as_ref().is_some_and(|o| o.step == step) && self.open_op().is_some_and(incomplete)
    }

    pub(super) fn feature_state(&self) -> Option<FeatureState> {
        let op = self.open_op()?;
        let open = self.open.as_ref()?;
        let field = |key, label, unit, formula: &String| {
            let value = evaluate(formula, &self.design.parameters).ok().map(|v| format!("{}", (v * 1000.0).round() / 1000.0));
            (key, label, unit, formula.clone(), value.filter(|v| v != formula))
        };
        let (mut fields, mut toggles, mut join, mut target) = (vec![], vec![], None, None);
        let mut choices = vec![];
        let (mut picked, mut hint);
        match op {
            Op::Feature { form, join: j, target: t } => {
                (join, target) = (Some(*j), *t);
                let areas: usize = form.profiles().iter().map(|p| p.regions.len()).sum();
                picked = plural(areas, "area");
                hint = "Click a closed area of a sketch. Click it again to remove it.";
                let pattern = |p: &&Profile| self.shown.sketches.get(&p.sketch).is_some_and(|d| d.outline.cells().is_some());
                if let Some(p) = form.profiles().iter().find(pattern) {
                    let has = |ink| p.regions.iter().any(|r| r.curves == [ink]);
                    let mut parts = vec![("bars".to_string(), "Bars".to_string()), ("cells".into(), "Cells".into())];
                    let now = match (has(BARS), has(CELLS)) {
                        (true, true) => {
                            parts.push(("both".into(), "Bars and cells".into()));
                            "both"
                        }
                        (_, true) => "cells",
                        _ => "bars",
                    };
                    choices.push(("use", "Use", now.to_string(), parts));
                    picked = if form.profiles().len() == 1 { sketch_name(&self.design, p.sketch) } else { picked };
                    hint = "Raise the bars, or cut the cells out.";
                }
                match form {
                    Form::Extrude { distance, back, taper, flip, through, .. } => {
                        if !through {
                            fields.push(field("distance", "Distance", "mm", distance));
                            fields.push(field("back", "Also backward", "mm", back));
                        }
                        fields.push(field("taper", "Taper", "°", taper));
                        toggles.push(("flip", "Other direction", *flip));
                        if *j != Join::New {
                            toggles.push(("through", "All the way through", *through));
                        }
                    }
                    Form::Revolve { axis, angle, .. } => {
                        fields.push(field("angle", "Angle", "°", angle));
                        if areas > 0 {
                            hint = "Click the line to turn around.";
                        }
                        picked += if axis.is_some() { ", 1 line to turn around" } else { ", no line to turn around" };
                    }
                    Form::Sweep { curves, .. } => {
                        if areas > 0 {
                            hint = "Click a line of another sketch to follow it.";
                        }
                        picked += &if curves.is_empty() { ", no path".into() } else { format!(", a path of {}", plural(curves.len(), "piece")) };
                    }
                    Form::Loft { smooth, .. } => {
                        toggles.push(("smooth", "Smooth sides", *smooth));
                        hint = "Click areas in two or more sketches, in order.";
                    }
                }
            }
            Op::Voronoi { source, cells, .. } => {
                let names = [("size", "Cell size", "mm"), ("bars", "Bar width", "mm"), ("edge", "Border", "mm"), ("round", "Rounding", "%"), ("even", "Evenness", ""), ("variation", "Variation", "")];
                fields.extend(names.into_iter().zip(cells.formulas()).map(|((key, label, unit), f)| field(key, label, unit, f)));
                let count = self.shown.sketches.get(&open.step).and_then(|d| d.outline.cells());
                picked = match count.filter(|_| source.is_some()) {
                    Some(n) => plural(n, "cell"),
                    None => String::new(),
                };
                hint = match source {
                    None => "Click a flat face or a closed area of a sketch. Curved faces are not possible yet.",
                    Some(Pattern::Face { .. }) => "Click another flat face or an area of a sketch to move it there.",
                    Some(Pattern::Kept { .. }) => "The face this was on is gone. Click another one, or an area of a sketch, to move it there.",
                    Some(Pattern::Areas { .. }) => "Click more areas of the sketch, or one again to remove it.",
                };
            }
            Op::Edges { edges, size, kind, .. } => {
                fields.push(field("size", if *kind == Finish::Fillet { "Radius" } else { "Width" }, "mm", size));
                picked = plural(edges.len(), "edge");
                hint = "Click edges. Click one again to remove it.";
            }
            Op::Shell { faces, thickness, .. } => {
                fields.push(field("thickness", "Wall", "mm", thickness));
                picked = plural(faces.len(), "open face");
                hint = "Click the faces that should be open.";
            }
            Op::Plane { plane, .. } => {
                choices.push(("on", "Start from", self.on_value(&plane.on), self.on_options(&plane.on)));
                fields.push(field("offset", "Offset", "mm", &plane.offset));
                fields.push(field("angle", "Angle", "°", &plane.angle));
                let mut around = vec![("x".into(), "Its red axis".into()), ("y".into(), "Its green axis".into())];
                let value = match plane.hinge {
                    Hinge::X => "x",
                    Hinge::Y => "y",
                    Hinge::Edge(_) => {
                        around.push(("edge".into(), "The picked edge".into()));
                        "edge"
                    }
                };
                choices.push(("hinge", "Turn around", value.into(), around));
                picked = String::new();
                hint = "Click a flat face or another plane to start from, or a straight edge to go through.";
            }
            Op::Copies { how, join, .. } => {
                let on = how.on();
                picked = String::new();
                hint = match how {
                    Copies::Mirror { offset, .. } => {
                        choices.push(("on", "Mirror plane", self.on_value(on), self.on_options(on)));
                        fields.push(field("offset", "Offset", "mm", offset));
                        "Click a flat face or a plane to mirror across, or pull the arrow."
                    }
                    Copies::Circle { x, y, edge, count, angle, .. } => {
                        fields.push(field("count", "Number", "", count));
                        fields.push(field("angle", "Over", "°", angle));
                        let mut options = self.on_options(on);
                        let mut value = self.on_value(on);
                        if edge.is_some() {
                            options.insert(0, ("edge".into(), "The picked edge".into()));
                            value = "edge".into();
                        } else {
                            fields.push(field("x", "Center X", "mm", x));
                            fields.push(field("y", "Center Y", "mm", y));
                        }
                        choices.push(("on", "Around the middle of", value, options));
                        "Click a round edge to go around its middle, a straight edge to turn around it, or a face or plane."
                    }
                    Copies::Path { curves, count, turn, .. } => {
                        fields.push(field("count", "Number", "", count));
                        toggles.push(("turn", "Turn along the path", *turn));
                        picked = if curves.is_empty() { "No path".into() } else { format!("A path of {}", plural(curves.len(), "piece")) };
                        "Click a line of a sketch to spread the copies along it."
                    }
                    Copies::Row { count, gap, count2, gap2, .. } => {
                        fields.push(field("count", "Across", "", count));
                        fields.push(field("gap", "Spacing", "mm", gap));
                        fields.push(field("count2", "Rows", "", count2));
                        fields.push(field("gap2", "Row spacing", "mm", gap2));
                        choices.push(("on", "Along", self.on_value(on), self.on_options(on)));
                        "Spacing is measured from one copy to the next. Below 0 goes the other way."
                    }
                };
                toggles.push(("join", "Keep as one body", *join));
            }
            _ => return None,
        }
        let ready = !incomplete(op);
        let targets = if join.is_some() { self.targets_for(open.step) } else { vec![] };
        Some(FeatureState {
            step: open.step,
            kind: kind_of(op),
            new: open.new,
            fields,
            toggles,
            choices,
            join,
            target,
            targets: targets.into_iter().map(|t| (t, body_name(&self.design, t))).collect(),
            picked,
            hint,
            problem: self.shown.problems.get(&open.step).filter(|_| ready).cloned(),
            note: self.shown.notes.get(&open.step).filter(|_| ready).cloned(),
            ready,
        })
    }

    pub(super) fn draw_features(&self, f: &mut Frame) {
        let size = self.view_size();
        let op = self.open_op();
        let form = op.and_then(|o| if let Op::Feature { form, .. } = o { Some(form) } else { None });
        for (id, d) in self.drawings() {
            let chosen: HashSet<usize> = form
                .iter()
                .flat_map(|f| f.profiles())
                .filter(|p| p.sketch == id)
                .flat_map(|p| p.regions.iter().flat_map(|r| d.outline.find(r)))
                .collect();
            let pattern = d.outline.cells().is_some();
            // What a new pattern can go into.
            let ground = matches!(op, Some(Op::Voronoi { .. })) && !pattern;
            for (n, r) in d.outline.regions.iter().enumerate() {
                let color = match self.aim {
                    Some(Aim::Area(s, k)) if s == id && together(&d.outline, k, n) => [255, 180, 110, 150],
                    _ if chosen.contains(&n) => [255, 150, 60, 70],
                    _ if form.is_some() || ground => [96, 150, 230, 60],
                    // It has no lines, so its bars are filled.
                    _ if pattern && r.ink == Some(BARS) => [120, 170, 240, 170],
                    _ => continue,
                };
                fill(&mut f.marks, &d.plane, r, color);
            }
            let mut ink = Ink { camera: &self.camera, size, plane: d.plane, out: &mut f.marks };
            let special: Vec<Id> = match form {
                Some(Form::Revolve { axis, profiles, .. }) if profiles.iter().any(|p| p.sketch == id) => axis.iter().copied().collect(),
                Some(Form::Sweep { path, curves, .. }) if *path == Some(id) => curves.clone(),
                None if let Some(Op::Copies { how: Copies::Path { sketch, curves, .. }, .. }) = op && *sketch == Some(id) => curves.clone(),
                _ => vec![],
            };
            let axes = matches!(form, Some(Form::Revolve { profiles, .. }) if profiles.iter().any(|p| p.sketch == id));
            for (c, _) in d.sketch.curves.iter() {
                let hot = self.aim == Some(Aim::Curve(id, c));
                if is_built_in(c) && !(axes && (c == X_AXIS || c == Y_AXIS)) {
                    continue;
                }
                let (width, color) = match () {
                    _ if hot => (3.0, [255, 196, 140, 255]),
                    _ if special.contains(&c) => (3.0, ORANGE),
                    _ if is_built_in(c) => (1.2, [150, 156, 170, 160]),
                    _ => (1.5, [150, 190, 245, 230]),
                };
                ink.curve(&d.sketch, c, width, color);
            }
        }
        let mut ink = Ink { camera: &self.camera, size, plane: Placement::default(), out: &mut f.marks };
        let mut edge = |body: BodyId, n: usize, color: Rgba| {
            let Some(i) = self.item(body) else { return };
            let Some(e) = i.part.edges.get(n) else { return };
            let points: Vec<Vec3> = e.points.iter().map(|p| i.place.point(p.as_dvec3()).as_vec3()).collect();
            ink.path(&points, 3.5, color);
        };
        if let Some(Op::Edges { input, edges, .. }) = op
            && let Some(i) = self.item(*input)
        {
            edges.iter().filter_map(|e| e.find(&i.part.edges)).for_each(|n| edge(*input, n, ORANGE));
        }
        if let Some(Aim::Edge(b, n)) = self.aim {
            edge(b, n as usize, [255, 196, 140, 255]);
        }
        let mut faces: Vec<(BodyId, u32)> = Vec::new();
        if let Some(Op::Shell { input, faces: marks, .. }) = op
            && let Some(i) = self.item(*input)
        {
            faces.extend(marks.iter().filter_map(|m| m.find(&i.part.faces)).map(|n| (*input, n as u32)));
        }
        if let Some(Aim::Face(b, n)) = self.aim {
            faces.push((b, n));
        }
        faces.into_iter().for_each(|(b, n)| self.shade_face(b, n, f));
        if let Some((foot, up, length)) = self.arrow() {
            let color = if self.aim == Some(Aim::Arrow) { ORANGE } else { [84, 142, 245, 255] };
            let mm = self.camera.mm_per_point(foot.as_vec3(), size) as f64;
            let way = if length < 0.0 { -up } else { up };
            let tip = foot + up * length + way * 18.0 * mm;
            let mut ink = Ink { camera: &self.camera, size, plane: Placement::default(), out: &mut f.marks };
            ink.stroke(foot.as_vec3(), tip.as_vec3(), 2.5, color);
            handles::cone(&mut f.top, tip.as_vec3(), way.as_vec3(), 6.0 * mm as f32, 14.0 * mm as f32, color);
        }
    }

    /// Tints one face of a body.
    pub(super) fn shade_face(&self, body: BodyId, face: u32, f: &mut Frame) {
        if let Some(i) = self.item(body) {
            inspecting::shade(&i.part, &i.place, face, [255, 150, 60, 110], self.section_plane(), f);
        }
    }
}
