//! The ruler: how far something is from where it was before it was dragged.
//! What is dragged moves at once. As long as nothing else happens, the numbers
//! can be changed, and that same change is written again from the start.

use super::*;
use ekcad_core::formula::evaluate;

const MOST: f64 = 10_000.0;

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum RulerEdit {
    Switch { on: bool },
    /// A number or a formula for one of the fields. With `done` that is all.
    Type { key: String, text: String, done: bool },
    /// Keeps the movement.
    Done,
    /// Puts everything back where it was.
    Cancel,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RulerState {
    pub on: bool,
    #[serde(rename = "box")]
    pub open: Option<RulerBox>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RulerBox {
    /// The middle of what was moved, in points of the view, and how far it reaches.
    pub at: [f32; 2],
    pub reach: f32,
    /// How much of the view is not covered by panels.
    pub room: f32,
    /// It is still being dragged.
    pub moving: bool,
    pub title: &'static str,
    pub note: Option<&'static str>,
    pub fields: Vec<RulerField>,
    /// The field that takes a number when one is just typed.
    pub main: &'static str,
    pub problem: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RulerField {
    pub key: &'static str,
    pub label: &'static str,
    pub unit: &'static str,
    pub value: f64,
}

/// What a drag did, counted from where the drag started.
#[derive(Clone, Copy, Debug)]
pub(super) enum Way {
    /// Along the axes of the work plane.
    Shift(DVec3),
    /// Around axis 0 to 2 of the work plane.
    Turn(u8, f64),
    /// The new size.
    Side { axis: u8, dir: i8, size: f64, even: bool },
}

impl Way {
    fn main(&self) -> &'static str {
        match self {
            Self::Shift(by) => ["x", "y", "z"][by.abs().max_position()],
            Self::Turn(..) => "turn",
            Self::Side { .. } => "size",
        }
    }
}

/// The same, counted from the original place.
#[derive(Clone, Copy, Debug)]
pub(super) enum How {
    Rigid { shift: DVec3, turn: Option<(u8, f64)> },
    Side(Side),
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Side {
    axis: u8,
    dir: i8,
    was: f64,
    size: f64,
    even: bool,
    /// The body as it was.
    place: Placement,
    own: Aabb,
}

impl How {
    fn is_nothing(&self) -> bool {
        match self {
            Self::Rigid { shift, turn } => *shift == DVec3::ZERO && turn.is_none_or(|t| t.1 == 0.0),
            Self::Side(s) => s.size == s.was,
        }
    }
}

/// How everything was.
#[derive(Clone)]
pub(super) struct Start {
    /// The work plane, along which distances are measured.
    frame: Placement,
    /// What it turns around.
    pivot: DVec3,
    radius: f64,
    ghosts: Vec<(Rc<Drawn>, Style)>,
}

impl Start {
    fn movement(&self, shift: DVec3, turn: Option<(u8, f64)>) -> Placement {
        let turn = turn.map_or(DQuat::IDENTITY, |(axis, angle)| DQuat::from_axis_angle(self.frame.rot * DVec3::AXES[axis as usize], angle));
        Placement::at(self.frame.rot * shift).then(&turn_about(self.pivot, turn))
    }
}

pub(super) struct Ruling {
    /// The version of the design that it belongs to.
    rev: u64,
    before: Snapshot,
    redo: Vec<Entry>,
    moves: Vec<BodyId>,
    /// What is selected since.
    selection: Vec<BodyId>,
    start: Start,
    how: How,
    main: &'static str,
    problem: Option<String>,
}

/// Where the side of a body was when it was taken hold of.
#[derive(Clone, Copy)]
pub(super) struct Held {
    pub point: DVec3,
    pub dir: DVec3,
    pub size: f64,
}

fn short_turn(angle: f64) -> f64 {
    use std::f64::consts::{PI, TAU};
    let a = angle.rem_euclid(TAU);
    let a = if a > PI + 1e-9 { a - TAU } else { a };
    if a.abs() < 1e-9 || (a - TAU).abs() < 1e-9 { 0.0 } else { a }
}

/// How much the sides of a body grow when one of them does.
pub(super) fn factors(design: &Design, id: BodyId, axis: usize, f: f64, even: bool) -> [f64; 3] {
    let own = std::array::from_fn(|i| if i == axis { f } else { 1.0 });
    match design.step(id.0).map(|s| &s.op) {
        _ if even => [f; 3],
        Some(Op::Shape { shape }) if !shape.is_round() => own,
        Some(Op::Shape { shape }) if shape.kind != Kind::Sphere => if axis == 2 { own } else { [f, f, 1.0] },
        Some(Op::Shape { .. }) => [f; 3],
        _ => own,
    }
}

impl Engine {
    /// The measurement that can still be changed.
    fn ruling(&self) -> Option<&Ruling> {
        self.ruling.as_ref().filter(|r| r.rev == self.rev && r.selection == self.selection && self.is_plain())
    }

    /// Any other change is the end of it.
    pub(super) fn check_ruling(&mut self) {
        if self.ruling().is_none() {
            self.end_ruling();
        }
    }

    /// Keeps what was done. Back at its original place is as if nothing had
    /// happened, so then there is nothing to undo either.
    pub(super) fn end_ruling(&mut self) {
        let Some(r) = self.ruling.take() else { return };
        let own = matches!(self.undo.last(), Some(Entry::Design(s)) if s.rev == r.before.rev);
        if r.rev != self.rev || !r.how.is_nothing() || !own {
            return;
        }
        self.undo.pop();
        self.redo = r.redo;
        // The design is the same as then, under another number.
        if self.saved_rev == r.before.rev {
            self.saved_rev = self.rev;
        }
    }

    /// How far things have moved so far, if a drag now adds to that.
    pub(super) fn moved_so_far(&self) -> Option<DVec3> {
        match self.ruling() {
            _ if !self.ruler => None,
            Some(Ruling { how: How::Rigid { shift, .. }, start, .. }) if start.frame == self.plane => Some(*shift),
            _ => Some(DVec3::ZERO),
        }
    }

    pub(super) fn turned_so_far(&self, axis: u8) -> f64 {
        match self.ruling() {
            Some(Ruling { how: How::Rigid { turn: Some((k, angle)), .. }, start, .. }) if *k == axis && start.frame == self.plane => *angle,
            _ => 0.0,
        }
    }

    /// The middle that handles turn around stays the same while measuring.
    pub(super) fn ruled_middle(&self) -> Option<DVec3> {
        match self.ruling()? {
            Ruling { how: How::Rigid { shift, .. }, start, .. } => Some(start.pivot + start.frame.rot * *shift),
            _ => None,
        }
    }

    /// Takes hold of a side. If it was pulled just before, the body on screen may
    /// not have its new size yet.
    pub(super) fn hold(&self, axis: u8, dir: i8) -> Option<Held> {
        let (own, place) = self.around()?.own?;
        // What the other sides are at is not known until then.
        let known = matches!(self.ruling(), Some(Ruling { how: How::Side(s), .. }) if (s.axis, s.dir) == (axis, dir));
        if self.holding && !known {
            return None;
        }
        let far = place.point(handles::side_point(&own, axis, -dir).as_dvec3());
        let out = place.rot * (DVec3::AXES[axis as usize] * dir as f64);
        let size = match self.ruling() {
            Some(Ruling { how: How::Side(s), .. }) if (s.axis, s.dir) == (axis, dir) => s.size,
            _ => own.size()[axis as usize] as f64 * place.scale,
        };
        Some(Held { point: far + out * size, dir: out, size })
    }

    fn start(&self) -> Option<Start> {
        // Locked bodies stay, and hidden ones have no handles but move along.
        let free = |i: &&Item| self.selection.contains(&i.id) && self.design.out(i.id).is_some_and(|o| !o.locked);
        let marks = self.items.iter().filter(free).map(|i| self.box_in(&self.plane, i));
        let (low, high) = marks.map(|b| (DVec3::from(b.map(|k| k[0])), DVec3::from(b.map(|k| k[2])))).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))?;
        let pivot = self.ruled_middle().unwrap_or_else(|| self.plane.point((low + high) / 2.0));
        let middle = self.plane.inverse().point(pivot);
        let radius = (high - middle).max(middle - low).length();
        let ghosts = self.items.iter().filter(free).filter(|i| !i.hidden).map(|i| {
            let mut style = Style { model: glam::Mat4::from(i.place.matrix().as_affine3()), ..Default::default() };
            style.look.x = 0.22;
            if matches!(i.part.geom, Geom::Sculpt(_)) {
                style.look.w = 1.0;
            }
            (i.drawn.clone(), style)
        });
        Some(Start { frame: self.plane, pivot, radius, ghosts: ghosts.collect() })
    }

    /// A drag added to what is measured already, and whether it was.
    fn add_to(&self, way: Way) -> Option<(How, bool)> {
        if let Some(r) = self.ruling() {
            let new = match (r.how, way) {
                (How::Rigid { shift, turn }, Way::Shift(by)) if r.start.frame == self.plane => Some(How::Rigid { shift: shift + by, turn }),
                (How::Rigid { shift, turn }, Way::Turn(axis, by)) if r.start.frame == self.plane && turn.is_none_or(|t| t.0 == axis) => {
                    Some(How::Rigid { shift, turn: Some((axis, short_turn(turn.map_or(0.0, |t| t.1) + by))) })
                }
                (How::Side(s), Way::Side { axis, dir, size, even }) if (s.axis, s.dir) == (axis, dir) => Some(How::Side(Side { size, even, ..s })),
                _ => None,
            };
            if let Some(how) = new {
                return Some((how, true));
            }
        }
        let how = match way {
            Way::Shift(shift) => How::Rigid { shift, turn: None },
            Way::Turn(axis, by) => How::Rigid { shift: DVec3::ZERO, turn: Some((axis, short_turn(by))) },
            Way::Side { axis, dir, size, even } => {
                let (own, place) = self.around()?.own?;
                How::Side(Side { axis, dir, was: own.size()[axis as usize] as f64 * place.scale, size, even, place, own })
            }
        };
        Some((how, false))
    }

    /// Applies what a drag did, and keeps it open for changes.
    pub(super) fn rule(&mut self, way: Way) {
        self.check_ruling();
        let Some((how, more)) = self.add_to(way) else { return };
        if more {
            let Some(mut r) = self.ruling.take() else { return };
            (r.how, r.main, r.problem) = (how, way.main(), None);
            return self.write_ruling(r, false);
        }
        // Before the old one is over: handles turned around its middle.
        let start = self.start();
        self.end_ruling();
        let moves = self.movable();
        let Some(start) = start else { return };
        if moves.is_empty() || how.is_nothing() {
            return;
        }
        let new = Ruling { rev: 0, before: self.snapshot(), redo: vec![], moves, selection: vec![], start, how, main: way.main(), problem: None };
        let locked = self.state.warning.take().filter(|_| new.moves.len() < self.selection.len());
        self.write_ruling(new, true);
        self.state.warning = locked;
    }

    /// Makes the design from how it was before and what is measured now.
    fn write_ruling(&mut self, mut r: Ruling, first: bool) {
        let (mut design, mut selection) = (r.before.design.clone(), r.before.selection.clone());
        match r.how {
            // Exactly as before, but the number of a step is never used twice.
            how if how.is_nothing() => design.next = design.next.max(self.design.next),
            How::Rigid { shift, turn } => moved(&mut design, &r.moves, &r.start.movement(shift, turn)),
            How::Side(s) => {
                let by = factors(&design, r.moves[0], s.axis as usize, s.size / s.was, s.even);
                stretched(&mut design, &mut selection, r.moves[0], &s.place, by, handles::side_point(&s.own, s.axis, -s.dir).as_dvec3());
            }
        }
        let text = |d: &Design| serde_json::to_string(d).unwrap_or_default();
        if text(&design) == text(&self.design) {
            if !first {
                self.ruling = Some(r);
            }
            return;
        }
        self.pending = None;
        if let How::Side(s) = r.how {
            // Shown stretched until the new shape is there.
            let i = self.selection.first().and_then(|id| self.item(*id)).or(self.item(r.moves[0]));
            self.pending = i.map(|i| {
                let (own, k) = (i.part.bounds, s.axis as usize);
                let by = factors(&r.before.design, r.moves[0], k, s.size / (own.size()[k] as f64 * i.place.scale), s.even);
                Pending::Stretch(by, handles::side_point(&own, s.axis, -s.dir).as_dvec3())
            });
        }
        self.holding = self.pending.is_some();
        (self.design, self.selection) = (design, selection);
        self.bring_slots(&r.before.design);
        self.state.warning = None;
        if first {
            r.redo = std::mem::take(&mut self.redo);
            self.push_undo(Entry::Design(Box::new(r.before.clone())));
        }
        self.touch();
        (r.rev, r.selection) = (self.rev, self.selection.clone());
        self.ruling = Some(r);
    }

    pub(super) fn rule_with(&mut self, edit: RulerEdit) {
        match edit {
            RulerEdit::Switch { on } => {
                self.ruler = on;
                self.end_ruling();
            }
            RulerEdit::Type { key, text, done } => {
                if self.type_ruler(&key, &text) && done {
                    self.rule_with(RulerEdit::Done);
                }
            }
            RulerEdit::Done => self.end_ruling(),
            RulerEdit::Cancel if self.way.take().is_some() => {
                (self.drag, self.pending) = (None, None);
                self.guides.clear();
            }
            RulerEdit::Cancel => self.unrule(),
        }
    }

    fn unrule(&mut self) {
        self.check_ruling();
        let Some(r) = self.ruling.take() else { return };
        if !matches!(self.undo.last(), Some(Entry::Design(s)) if s.rev == r.before.rev) {
            return;
        }
        self.undo.pop();
        (self.pending, self.holding) = (None, false);
        self.put_design(r.before);
        self.redo = r.redo;
        self.state.warning = None;
    }

    /// Whether the text was a number that is possible there.
    fn type_ruler(&mut self, key: &str, text: &str) -> bool {
        self.check_ruling();
        let value = evaluate(text, &self.design.parameters);
        let Some(mut r) = self.ruling.take() else { return false };
        let new = value.and_then(|v| match (&mut r.how, key) {
            (How::Rigid { shift, .. }, "x" | "y" | "z") if v.abs() <= MOST => Ok(shift[if key == "x" { 0 } else if key == "y" { 1 } else { 2 }] = v),
            (How::Rigid { turn: Some(t), .. }, "turn") => Ok(t.1 = short_turn(v.to_radians())),
            (How::Side(s), "size" | "by") => {
                let size = if key == "by" { s.was + v } else { v };
                if size > 0.0 && size <= MOST && (0.001..=1000.0).contains(&(size / s.was)) { Ok(s.size = size) } else { Err("The size has to be above 0.".into()) }
            }
            _ => Err("That is too far.".into()),
        });
        match new {
            Ok(()) => {
                r.problem = None;
                self.write_ruling(r, false);
                true
            }
            Err(e) => {
                r.problem = Some(e);
                self.ruling = Some(r);
                false
            }
        }
    }

    /// What is measured at this moment, also in the middle of a drag.
    pub(super) fn ruled(&self) -> Option<(Start, How)> {
        if !self.ruler {
            return None;
        }
        if let (Some(way), Some(_)) = (self.way, self.pending) {
            let (how, more) = self.add_to(way)?;
            let start = if more { self.ruling()?.start.clone() } else { self.start()? };
            return Some((start, how));
        }
        self.ruling().map(|r| (r.start.clone(), r.how))
    }

    pub(super) fn ruler_state(&self) -> RulerState {
        RulerState { on: self.ruler, open: self.ruler_box() }
    }

    fn ruler_box(&self) -> Option<RulerBox> {
        let (start, how) = self.ruled()?;
        let moving = self.way.is_some();
        let field = |key, label, value: f64| RulerField { key, label, unit: if key == "turn" { "deg" } else { "mm" }, value: (value * 1e6).round() / 1e6 };
        let mut fields = vec![];
        let (middle, radius) = match how {
            How::Rigid { shift, turn } => {
                if let Some((axis, angle)) = turn {
                    fields.push(field("turn", ["Turn around X", "Turn around Y", "Turn around Z"][axis as usize], angle.to_degrees()));
                }
                fields.extend([field("x", "Along X", shift.x), field("y", "Along Y", shift.y), field("z", "Along Z", shift.z)]);
                (start.pivot + start.frame.rot * shift, start.radius)
            }
            How::Side(s) => {
                fields.extend([field("by", "Moved by", s.size - s.was), field("size", "New size", s.size)]);
                let far = s.place.point(handles::side_point(&s.own, s.axis, -s.dir).as_dvec3());
                (far + s.out() * s.size / 2.0, start.radius * (s.size / s.was).max(1.0))
            }
        };
        let size = self.view_size();
        let at = self.camera.project(middle.as_vec3(), size).unwrap_or(size / 2.0).round();
        let reach = radius as f32 / self.camera.mm_per_point(middle.as_vec3(), size).max(1e-6) + 40.0;
        let own = self.ruling().filter(|_| !moving);
        let tilted = matches!(how, How::Rigid { .. }) && start.frame.rot.angle_between(DQuat::IDENTITY) > 1e-6;
        Some(RulerBox {
            at: at.into(),
            reach: reach.round(),
            room: size.x - self.cover,
            moving,
            title: if matches!(how, How::Side(_)) { "Side pulled" } else { "From where it was" },
            note: tilted.then_some("Along the work plane"),
            fields,
            main: self.way.map(|w| w.main()).or(own.map(|r| r.main)).unwrap_or("x"),
            problem: own.and_then(|r| r.problem.clone()),
        })
    }

    pub(super) fn draw_ruler<'a>(&self, (start, how): &'a (Start, How), f: &mut Frame<'a>) {
        if how.is_nothing() {
            return;
        }
        f.clear.extend(start.ghosts.iter().map(|(d, style)| (&d.model, *style)));
        let size = self.view_size();
        let mut ink = sketching::Ink { camera: &self.camera, size, plane: Placement::default(), out: &mut f.marks };
        match how {
            How::Rigid { shift, turn } => {
                let mut p = start.pivot;
                ink.dot(p.as_vec3(), 7.0, ORANGE);
                for k in 0..3 {
                    let q = p + start.frame.rot * (DVec3::AXES[k] * shift[k]);
                    if shift[k] != 0.0 {
                        ink.stroke(p.as_vec3(), q.as_vec3(), 2.6, handles::AXES[k]);
                    }
                    p = q;
                }
                if (0..3).filter(|k| shift[*k] != 0.0).count() > 1 {
                    ink.dashes(&[start.pivot.as_vec3(), p.as_vec3()], 1.4, ORANGE);
                }
                ink.dot(p.as_vec3(), 7.0, ORANGE);
                if let Some((axis, angle)) = turn.filter(|t| t.1 != 0.0) {
                    let k = axis as usize;
                    let [u, v] = [1, 2].map(|n| start.frame.rot * DVec3::AXES[(k + n) % 3]);
                    let r = start.radius + 12.0 * self.camera.mm_per_point(p.as_vec3(), size) as f64;
                    let at = |a: f64| (p + (u * a.cos() + v * a.sin()) * r).as_vec3();
                    let steps = (angle.abs() / 0.05).ceil().max(1.0) as usize;
                    let arc: Vec<Vec3> = (0..=steps).map(|i| at(angle * i as f64 / steps as f64)).collect();
                    ink.path(&arc, 2.6, handles::AXES[k]);
                    ink.dashes(&[p.as_vec3(), at(0.0)], 1.2, handles::AXES[k]);
                    ink.stroke(p.as_vec3(), at(angle), 1.2, handles::AXES[k]);
                }
            }
            How::Side(s) => {
                let from = s.place.point(handles::side_point(&s.own, s.axis, s.dir).as_dvec3());
                let to = from + s.out() * (s.size - s.was);
                ink.stroke(from.as_vec3(), to.as_vec3(), 2.6, handles::AXES[s.axis as usize]);
                [from, to].iter().for_each(|p| ink.dot(p.as_vec3(), 7.0, ORANGE));
            }
        }
    }
}

impl Side {
    fn out(&self) -> DVec3 {
        self.place.rot * (DVec3::AXES[self.axis as usize] * self.dir as f64)
    }
}

/// Moves bodies in the scene, inside any groups they belong to.
pub(super) fn moved(d: &mut Design, ids: &[BodyId], by: &Placement) {
    for &id in ids {
        let outer = outer(d, id);
        if let Some(o) = d.out_mut(id) {
            o.place = outer.inverse().then(by).then(&outer).then(&o.place);
        }
    }
}

/// Stretches one body, which has `place`, away from a point that stays.
pub(super) fn stretched(d: &mut Design, s: &mut Vec<BodyId>, id: BodyId, place: &Placement, by: [f64; 3], anchor: DVec3) {
    let shift = place.rot * (place.scale * (anchor - anchor * DVec3::from(by)));
    let outer = outer(d, id);
    if let Some(step) = d.step_mut(id.0)
        && let Op::Shape { shape } = &mut step.op
    {
        shape.stretch(by);
        // Dragging gives long fractions; keep sizes readable.
        for f in ["width", "depth", "height", "detail"] {
            let v = shape.get(f).unwrap_or(0.0);
            shape.set(f, (v * 1000.0).round() / 1000.0);
        }
        let o = &mut step.outs[0];
        o.place = outer.inverse().then(&Placement::at(shift)).then(&outer).then(&o.place);
    } else if by[0] != by[1] || by[1] != by[2] {
        let by = DVec3::from(by);
        let shift = anchor - anchor * by;
        match d.step_mut(id.0).map(|s| &mut s.op) {
            // Pulling again changes the same step.
            Some(Op::Stretch { by: b, shift: s, .. }) => (*b, *s) = (*b * by, *s * by + shift),
            _ => *s = vec![d.follow_with(id, Op::Stretch { input: id, by, shift })],
        }
    } else {
        let at = place.point(anchor);
        moved(d, &[id], &Placement { pos: at - at * by[0], rot: DQuat::IDENTITY, scale: by[0] });
    }
}
