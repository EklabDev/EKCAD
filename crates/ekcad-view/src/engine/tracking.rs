//! Track mode: pieces that snap together, free paths with points to drag, and
//! supports. The parts themselves are bodies of the timeline step.

use super::*;
use ekcad_core::eval::TrackFacts;
use glam::DVec2;
use ekcad_core::grips::{self, Grip, Knob, Trial};
use ekcad_core::rails::{HEAVY, pack};
use ekcad_core::ways;
use ekcad_core::track::{Attach, Course, Stop, Form, Len, End, Fields, Kind as Of, Moved, OwnShape, Point, Port, Slot, Solved, Spot, Supports, System, Track, Vehicle};
use serde_json::{Map, Value};

/// Something in the view to hold on to.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hot {
    End(End),
    Point(u32, usize),
    /// The arrow that moves the picked point up and down.
    Lift,
    /// What leans the track at the picked point, or turns a place of a junction.
    Turn,
    /// Between two points, where another one can go: the way, and the point before.
    Between(usize, usize),
    /// A handle of the picked piece.
    Grip(Knob),
}

/// What is being dragged, and where it was at first.
#[derive(Clone, Debug)]
pub(super) enum Held {
    Piece { root: u32, at: DVec3, from: DVec3 },
    Point { piece: u32, index: usize, at: DVec3, from: DVec3 },
    Lift { at: DVec3, foot: DVec3, from: f64 },
    Post { piece: u32, index: usize, shift: f64, from: f64 },
    Turn { piece: u32, index: usize },
    /// By how much the pointer missed the middle of the handle.
    Grip { piece: u32, knob: Knob, trial: Rc<Trial>, off: Vec2 },
}

/// The outlines of the track and its connector, to look at.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Drawing {
    /// Each with its color.
    pub section: Vec<(Vec<Vec<DVec2>>, u8)>,
    pub tab: Vec<Vec<DVec2>>,
    pub hole: Vec<Vec<DVec2>>,
}

/// A value beside the handle that is being used.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Tag {
    pub text: String,
    pub x: i32,
    pub y: i32,
}

pub(super) struct Tracking {
    /// None until there is something in it.
    pub step: Option<StepId>,
    picked: Vec<u32>,
    /// Where the next piece goes.
    end: Option<End>,
    point: Option<usize>,
    post: Option<(u32, usize)>,
    hot: Option<Hot>,
    seen: Track,
    solved: Rc<Solved>,
    camera: Camera,
    pub follow: bool,
    drags: u64,
    /// The handles of the picked piece, in the coordinates of the track.
    grips: Vec<Grip>,
    /// What would be built next, as the panel has it set, and where it would go.
    plan: Option<(Of, Map<String, Value>)>,
    ghost: Vec<(Vec<Spot>, f64)>,
    blocked: Option<String>,
    drawing: Drawing,
    usual: Vec<Of>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum TrackEdit {
    Open { step: Option<StepId> },
    Close,
    /// Puts a piece on the end that is picked, or else next to everything.
    Add { kind: Of, #[serde(default)] own: Map<String, Value> },
    /// Shows where a piece would go without adding it.
    Plan { kind: Option<Of>, #[serde(default)] own: Map<String, Value> },
    /// A fan with straight track and a buffer stop on each way.
    Yard { count: u32 },
    /// Turns a ready-made junction into one that can be changed by hand.
    ByHand { piece: u32 },
    /// Adds a way between two places of a junction, or takes it away.
    Link { piece: u32, from: usize, to: usize },
    /// Adds a way to a new end.
    Branch { piece: u32, from: usize },
    Remove { pieces: Vec<u32> },
    SetKind { piece: u32, kind: Of },
    /// One field of some pieces. Without a value they follow the track again,
    /// and without a field in everything.
    Own { pieces: Vec<u32>, field: Option<String>, #[serde(default)] value: Value },
    Fields { fields: Fields },
    /// Starts from a ready-made system, or from one of the user's.
    System { system: Option<System>, name: Option<String> },
    /// An older one with this name is only replaced if that is asked for.
    SaveSystem { name: String, #[serde(default)] replace: bool },
    RenameSystem { name: String, to: String },
    /// Two short pieces to print, to see whether they fit.
    TestPair,
    DropSystem { name: String },
    Unit { unit: f64 },
    Supports { supports: Supports },
    Vehicle { vehicle: Vehicle },
    /// A car of a size that suits the track.
    FitVehicle,
    Options { bed: f64, numbers: bool },
    Flat { on: bool },
    Sketches { profile: Option<StepId>, tab: Option<StepId> },
    Place { piece: u32, at: DVec3, yaw: f64 },
    Detach { piece: u32 },
    /// Attaches the piece by its next end.
    Turn { piece: u32 },
    /// Fills a gap: with ordinary pieces, or with one that bends to fit.
    CloseGap { bent: bool },
    SetPoint { piece: u32, index: usize, at: DVec3, tilt: Option<f64> },
    AddPoint { piece: u32, index: usize },
    RemovePoint { piece: u32, index: usize },
    MovePost { piece: u32, index: usize, shift: f64, off: bool },
    ResetPosts,
    /// Makes a piece from a body of the design.
    MakeShape { name: String, body: BodyId },
    SetShape { name: String, ports: Vec<Port> },
    SaveShape { name: String },
    LoadShape { name: String },
    DropShape { name: String },
    Pick { pieces: Vec<u32>, #[serde(default)] end: Option<End>, #[serde(default)] point: Option<usize>, extend: bool },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PieceRow {
    pub id: u32,
    pub name: String,
    pub length: f64,
    pub ports: usize,
    /// How many of these there are, not counting tracks side by side.
    pub ends: usize,
    pub attached: bool,
    /// All fields that count for it.
    pub fields: Fields,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackState {
    pub step: Option<StepId>,
    /// Without the triangles of the user's own shapes.
    pub track: Track,
    pub pieces: Vec<PieceRow>,
    pub picked: Vec<u32>,
    pub end: Option<End>,
    pub point: Option<usize>,
    pub post: Option<Moved>,
    pub open: Vec<End>,
    pub length: f64,
    /// How far apart the ends are that could be joined next.
    pub gap: Option<f64>,
    pub facts: Arc<TrackFacts>,
    pub problem: Option<String>,
    pub working: bool,
    pub systems: Vec<String>,
    /// Pieces in the user's library.
    pub library: Vec<String>,
    /// Bodies that a piece can be made from.
    pub bodies: Vec<(BodyId, String)>,
    pub others: Vec<(StepId, String)>,
    /// How steeply the track goes up where the next piece starts, and how it leans.
    pub slope: f64,
    pub lean: f64,
    /// What keeps the planned piece from being built.
    pub blocked: Option<String>,
    /// Junctions of a size that suits the track.
    pub usual: Vec<Of>,
    pub drawing: Drawing,
    pub tag: Option<Tag>,
}

/// A system as the user saved it.
#[derive(Serialize, Deserialize)]
struct Saved {
    unit: f64,
    fields: Fields,
    supports: Supports,
    vehicle: Vehicle,
}

const BLUE: Rgba = [84, 142, 245, 255];
const GREEN: Rgba = [60, 190, 120, 255];
const LEAN: Rgba = [230, 180, 50, 255];

fn knob_color(k: Knob) -> Rgba {
    match k {
        Knob::Lean(_) => LEAN,
        Knob::Rise | Knob::Slope | Knob::Height | Knob::Lift => [60, 175, 200, 255],
        Knob::Angle | Knob::Way(_) | Knob::Turn | Knob::Turns => [175, 120, 235, 255],
        _ => BLUE,
    }
}

impl Engine {
    fn track(&self) -> Option<(StepId, &Track)> {
        let step = self.tracking.as_ref()?.step?;
        match &self.design.step(step)?.op {
            Op::Track { track } => Some((step, track)),
            _ => None,
        }
    }

    pub(super) fn open_track(&mut self, step: Option<StepId>) {
        self.state.warning = None;
        if step.is_some_and(|step| !self.design.active().iter().any(|s| s.id == step && s.alive())) {
            self.state.warning = Some("This track is turned off, or comes after the point the timeline is rolled back to.".into());
            return;
        }
        let camera = self.tracking.as_ref().map_or(self.camera, |s| s.camera);
        self.state.mode = Mode::Select;
        self.cut = None;
        self.selection.clear();
        self.tracking = Some(Tracking {
            step,
            picked: vec![],
            end: None,
            point: None,
            post: None,
            hot: None,
            seen: Track::default(),
            solved: Default::default(),
            camera,
            follow: true,
            drags: u64::MAX / 4,
            grips: vec![],
            plan: None,
            ghost: vec![],
            blocked: None,
            drawing: Drawing::default(),
            usual: vec![],
        });
        self.list_tracks();
        self.check_track();
        if step.is_some() {
            self.fit();
        }
    }

    pub(super) fn close_track(&mut self) {
        if let Some(t) = self.tracking.take() {
            self.camera = t.camera;
            self.drag = None;
            // All parts, so that they can be moved together.
            let Some(s) = t.step.and_then(|s| self.design.step(s)) else { return };
            self.selection = (0..s.outs.len()).filter(|i| !s.outs[*i].removed).map(|i| BodyId(s.id, i as u8)).collect();
        }
    }

    /// After any change: works out where everything is, and drops what is gone.
    pub(super) fn check_track(&mut self) {
        let Some(t) = &self.tracking else { return };
        let there = t.step.is_none_or(|step| self.design.active().iter().any(|s| s.id == step && s.alive()));
        let now = self.track().filter(|_| there).map(|t| t.1.clone());
        let Some(t) = &mut self.tracking else { return };
        if !there {
            t.step = None;
        }
        // An empty track keeps the system that was chosen last.
        let mut now = now.unwrap_or_else(|| Track { pieces: vec![], slots: vec![], moved: vec![], ..t.seen.clone() });
        t.solved = Rc::new(now.solve());
        now.shapes.iter_mut().for_each(|s| s.mesh = Default::default());
        t.picked.retain(|p| now.piece(*p).is_some());
        t.end = t.end.filter(|e| t.solved.open.contains(e));
        let points = match t.picked[..] {
            [p] => now.piece(p).map_or(0, |p| match &p.kind {
                Of::Path { points, .. } => points.len(),
                Of::Ways { ways, .. } => ways::knots(ways).len(),
                _ => 0,
            }),
            _ => 0,
        };
        t.point = t.point.filter(|p| *p < points);
        t.post = t.post.filter(|p| now.piece(p.0).is_some());
        t.hot = None;
        if t.drawing.section.is_empty() || t.seen.fields != now.fields {
            let (tab, hole) = ekcad_core::rails::outlines(&now.fields, &None).unwrap_or_default();
            t.drawing = Drawing { section: ekcad_core::rails::section_of(&now.fields, &None).unwrap_or_default(), tab, hole };
        }
        let sizes = |t: &Track| (t.unit, t.bed, t.vehicle);
        if t.usual.is_empty() || t.seen.fields != now.fields || sizes(&t.seen) != sizes(&now) {
            t.usual = now.usual();
        }
        t.seen = now;
        self.refresh_track();
    }

    /// After a change of what is picked or planned.
    fn refresh_track(&mut self) {
        let next = self.next_end();
        let Some(t) = &mut self.tracking else { return };
        t.grips = match t.picked[..] {
            [id] if !t.seen.flat => grips::grips(&t.seen, &t.solved, id),
            _ => vec![],
        };
        (t.ghost, t.blocked) = (vec![], None);
        let (Some((kind, own)), Some(to)) = (t.plan.clone(), next) else { return };
        let mut new = Track { slots: vec![], ..t.seen.clone() };
        let id = put_on(&mut new, kind, own, Some(to), DVec3::ZERO);
        if let Err(e) = new.check() {
            t.blocked = Some(e);
            return;
        }
        let solved = new.solve();
        t.blocked = solved.notes.iter().find(|n| n.piece == Some(id)).map(|n| n.text.clone());
        if let Some(p) = solved.piece(id) {
            let lanes = p.fields.lanes_at();
            for x in lanes {
                let shifted = |s: &Spot| Spot { p: s.at(x, 0.0), ..*s };
                t.ghost.extend(p.routes.iter().map(|r| (r.spots.iter().map(shifted).collect(), p.fields.width / 2.0)));
            }
        }
    }

    /// The track was rebuilt.
    pub(super) fn track_made(&mut self) {
        if self.tracking.as_ref().is_some_and(|t| t.follow && t.step.is_some()) && self.drag.is_none() {
            self.fit();
        }
    }

    /// Every edit to the track. The first one makes the step.
    fn edit_track(&mut self, gesture: u64, edit: impl FnOnce(&mut Track) -> Result<(), String>) -> bool {
        self.state.notice = None;
        let Some(open) = &self.tracking else { return false };
        let (at, place) = (open.step, self.plane);
        let mut new = self.track().map(|t| t.1.clone()).unwrap_or_else(|| open.seen.clone());
        if let Err(e) = edit(&mut new).and_then(|()| new.check()) {
            self.state.warning = Some(e);
            return false;
        }
        // Until there is a piece, the settings are only kept here.
        if at.is_none() && new.pieces.is_empty() && new.shapes.is_empty() {
            self.state.warning = None;
            if let Some(t) = &mut self.tracking {
                t.seen = new;
            }
            return true;
        }
        let made = std::cell::Cell::new(at);
        let put = |d: &mut Design, s: &mut Vec<BodyId>| {
            let step = at.unwrap_or_else(|| d.add(Op::Track { track: Track::default() }, vec![Out { place, ..Default::default() }]));
            let Some(step) = d.step_mut(step) else { return };
            if let Op::Track { track } = &mut step.op {
                *track = new;
            }
            made.set(Some(step.id));
            s.clear();
        };
        if gesture != 0 && self.gesture == (gesture, self.rev) {
            put(&mut self.design, &mut self.selection);
            self.state.warning = None;
            self.touch();
        } else {
            let before = self.rev;
            self.change(put);
            if self.rev == before {
                return true;
            }
        }
        self.gesture = (gesture, self.rev);
        if let Some(t) = self.tracking.as_mut().filter(|t| t.step != made.get()) {
            t.step = made.get();
            self.check_track();
        }
        true
    }

    fn pick_track(&mut self, pieces: Vec<u32>, end: Option<End>) {
        if let Some(t) = &mut self.tracking {
            (t.picked, t.end, t.point, t.post) = (pieces, end.filter(|e| t.solved.open.contains(e)), None, None);
        }
        self.refresh_track();
    }

    pub(super) fn track_with(&mut self, action: TrackEdit, gesture: u64) {
        use TrackEdit as E;
        if let E::Open { step } = action {
            let same = self.tracking.as_ref().is_some_and(|t| t.step == step);
            return if same { () } else { self.open_track(step) };
        }
        if self.tracking.is_none() {
            return;
        }
        let gone = || "This piece is gone.".to_string();
        match action {
            E::Open { .. } => {}
            E::Close => self.close_track(),
            E::Add { kind, own } => self.add_piece(kind, own, gesture),
            E::Plan { kind, own } => {
                if let Some(t) = &mut self.tracking {
                    t.plan = kind.map(|k| (k, own));
                }
                self.refresh_track();
            }
            E::Yard { count } => self.add_yard(count, gesture),
            E::ByHand { piece } => {
                self.edit_track(gesture, |t| {
                    let p = t.piece(piece).ok_or_else(gone)?;
                    let kind = t.by_hand(p).ok_or("This piece cannot be changed into a junction.")?;
                    t.reshape(piece, |p| Ok(p.kind = kind))
                });
            }
            E::Link { piece, from, to } => _ = self.edit_track(gesture, |t| edit_ways(t, piece, |w| ways::link(w, from, to))),
            E::Branch { piece, from } => {
                let made = std::cell::Cell::new(None);
                self.edit_track(gesture, |t| {
                    let f = t.fields_of(t.piece(piece).ok_or_else(gone)?);
                    let (long, wide) = (t.unit.min(t.bed * 0.6), f.half() * 2.0 + 1.0);
                    edit_ways(t, piece, |w| {
                        ways::branch_off(w, from, long, wide)?;
                        made.set(Some(ways::knots(w).len() - 1));
                        Ok(())
                    })
                });
                if let (Some(t), Some(i)) = (&mut self.tracking, made.get()) {
                    (t.picked, t.point) = (vec![piece], Some(i));
                }
            }
            E::Remove { pieces } => {
                // Goes on from where the first one was.
                let end = pieces.first().and_then(|p| self.track()?.1.piece(*p)?.on).map(|a| a.to);
                if self.edit_track(gesture, |t| Ok(t.remove(&pieces))) {
                    self.pick_track(end.iter().map(|e| e.0).collect(), end);
                }
            }
            E::SetKind { piece, kind } => {
                self.edit_track(gesture, |t| t.reshape(piece, |p| Ok(p.kind = kind)));
            }
            E::Own { pieces, field, value } => {
                self.edit_track(gesture, |t| {
                    for id in pieces {
                        let own = &mut t.piece_mut(id).ok_or_else(gone)?.own;
                        match &field {
                            None => own.clear(),
                            Some(f) if value.is_null() => _ = own.remove(f),
                            Some(f) => _ = own.insert(f.clone(), value.clone()),
                        }
                    }
                    Ok(())
                });
            }
            E::Fields { fields } => {
                self.edit_track(gesture, |t| {
                    // The usual car follows the track until someone changes it.
                    if (Vehicle { on: t.vehicle.on, color: t.vehicle.color, ..Vehicle::fitting(&t.fields) }) == t.vehicle {
                        t.vehicle = Vehicle { on: t.vehicle.on, color: t.vehicle.color, ..Vehicle::fitting(&fields) };
                    }
                    Ok(t.fields = fields)
                });
            }
            E::System { system, name } => {
                let saved = match (system, name) {
                    (Some(s), _) => {
                        let new = Track::new(s);
                        Some((new.system, Saved { unit: new.unit, fields: new.fields, supports: new.supports, vehicle: new.vehicle }))
                    }
                    (None, Some(n)) => self.read_track::<Saved>("Track systems", &n).map(|s| (n, s)),
                    _ => None,
                };
                if let Some((name, s)) = saved {
                    self.edit_track(gesture, |t| {
                        let on = t.vehicle.on;
                        (t.system, t.unit, t.fields, t.supports) = (name, s.unit, s.fields, s.supports);
                        t.vehicle = Vehicle { on, ..s.vehicle };
                        Ok(())
                    });
                }
            }
            E::SaveSystem { name, replace } => {
                let Some(t) = self.track().map(|t| t.1).or(self.tracking.as_ref().map(|t| &t.seen)) else { return };
                let saved = Saved { unit: t.unit, fields: t.fields.clone(), supports: t.supports, vehicle: t.vehicle };
                if self.write_track("Track systems", &name, &saved, replace) {
                    self.edit_track(gesture, |t| Ok(t.system = name.trim().into()));
                    self.state.notice = Some(format!("Saved the track system {}", name.trim()));
                }
            }
            E::RenameSystem { name, to } => {
                let Some(saved) = self.read_track::<Saved>("Track systems", &name) else { return };
                if self.write_track("Track systems", &to, &saved, false) {
                    self.drop_track("Track systems", &name);
                    if self.tracking.as_ref().is_some_and(|t| t.seen.system == name) {
                        self.edit_track(gesture, |t| Ok(t.system = to.trim().into()));
                    }
                }
            }
            E::TestPair => {
                let Some(t) = &self.tracking else { return };
                let long = (2.0 * ekcad_core::rails::connector_room(&t.seen, &t.seen.fields) + 12.0).max(35.0).round();
                let mut new = Track { pieces: vec![], slots: vec![], moved: vec![], shapes: vec![], ..t.seen.clone() };
                new.vehicle.on = false;
                new.supports.on = false;
                (new.supports.plate, new.flat) = (0.0, false);
                self.open_track(None);
                if let Some(t) = &mut self.tracking {
                    t.seen = new;
                }
                let wide = self.tracking.as_ref().map_or(0.0, |t| t.seen.fields.half() * 2.0 + 10.0);
                self.edit_track(gesture, |t| {
                    for i in 0..2 {
                        t.add(Of::Straight { length: Len::Mm(long), rise: 0.0 }, None, DVec3::Y * wide * i as f64, 0.0);
                    }
                    Ok(())
                });
                self.state.notice = Some("Two short pieces in a track of their own. Print them, and push them together or onto the track you have.".into());
            }
            E::DropSystem { name } => self.drop_track("Track systems", &name),
            E::Unit { unit } => _ = self.edit_track(gesture, |t| Ok(t.unit = unit)),
            E::Supports { supports } => _ = self.edit_track(gesture, |t| Ok(t.supports = supports)),
            E::Vehicle { vehicle } => _ = self.edit_track(gesture, |t| Ok(t.vehicle = vehicle)),
            E::FitVehicle => _ = self.edit_track(gesture, |t| Ok(t.vehicle = Vehicle { on: true, color: t.vehicle.color, ..Vehicle::fitting(&t.fields) })),
            E::Options { bed, numbers } => _ = self.edit_track(gesture, |t| Ok((t.bed, t.numbers) = (bed, numbers))),
            E::Flat { on } => {
                if self.edit_track(gesture, |t| Ok(t.flat = on)) {
                    self.tracking.iter_mut().for_each(|t| t.follow = true);
                }
            }
            E::Sketches { profile, tab } => _ = self.edit_track(gesture, |t| Ok((t.profile, t.tab) = (profile, tab))),
            E::Place { piece, at, yaw } => {
                self.edit_track(gesture, |t| {
                    let p = t.piece_mut(piece).ok_or_else(gone)?;
                    if !at.is_finite() || !yaw.is_finite() || at.abs().max_element() > 1e5 {
                        return Err("That place is too far away.".into());
                    }
                    Ok((p.at, p.yaw) = (at, yaw.rem_euclid(360.0)))
                });
            }
            E::Detach { piece } => _ = self.edit_track(gesture, |t| Ok(t.detach(piece))),
            E::Turn { piece } => {
                let Some(solved) = self.tracking.as_ref().map(|t| t.solved.clone()) else { return };
                let Some(own) = solved.piece(piece) else { return };
                let ends = own.centers.len();
                self.edit_track(gesture, |t| {
                    let taken: Vec<usize> = t.pieces.iter().filter_map(|p| p.on).filter(|a| a.to.0 == piece).map(|a| a.to.1).collect();
                    let on = t.piece_mut(piece).ok_or_else(gone)?.on.as_mut().ok_or("Only a piece that is attached can be turned.")?;
                    // Pieces further on need their ends.
                    let (end, lane) = (own.end(on.mine), own.lane(on.mine));
                    // The same lane as before, which is on the other side if it is turned around.
                    let same = |e: usize| e + ends * if own.first(e) == own.first(end) { lane } else { own.lanes - 1 - lane };
                    let next = (1..ends).map(|k| same((end + k) % ends)).find(|k| !taken.contains(k));
                    on.mine = next.ok_or("All of its ends are in use. Take the next piece off first.")?;
                    Ok(())
                });
            }
            E::CloseGap { bent } => self.close_gap(bent, gesture),
            E::SetPoint { piece, index, at, tilt } => {
                self.edit_track(gesture, |t| set_point(t, piece, index, at, Some(tilt)));
            }
            E::AddPoint { piece, index } => {
                let made = std::cell::Cell::new(index);
                let ok = self.edit_track(gesture, |t| {
                    let Of::Path { points, closed } = &mut t.piece_mut(piece).ok_or_else(gone)?.kind else { return Err(gone()) };
                    let n = points.len();
                    let i = index.min(n - 1);
                    if i + 1 < n || *closed {
                        // Halfway to the next one.
                        let at = (points[i].at + points[(i + 1) % n].at) / 2.0;
                        points.insert(i + 1, Point { at, tilt: None });
                    } else {
                        let by = points[i].at - points[i - 1].at;
                        points.push(Point { at: points[i].at + DVec3::new(by.x, by.y, 0.0).normalize_or(DVec3::X) * by.length().max(20.0), tilt: None });
                    }
                    Ok(made.set(i + 1))
                });
                if let Some(t) = self.tracking.as_mut().filter(|_| ok) {
                    (t.picked, t.point) = (vec![piece], Some(made.get()));
                }
            }
            E::RemovePoint { piece, index } => {
                self.edit_track(gesture, |t| {
                    if matches!(t.piece(piece).ok_or_else(gone)?.kind, Of::Ways { .. }) {
                        return edit_ways(t, piece, |w| ways::remove_knot(w, index));
                    }
                    let Of::Path { points, .. } = &mut t.piece_mut(piece).ok_or_else(gone)?.kind else { return Err(gone()) };
                    if index >= points.len() || index == 0 {
                        return Err("The first point is where the path starts, so it stays.".into());
                    }
                    points.remove(index);
                    Ok(())
                });
            }
            E::MovePost { piece, index, shift, off } => {
                self.edit_track(gesture, |t| {
                    t.moved.retain(|m| (m.piece, m.index) != (piece, index));
                    if shift != 0.0 || off {
                        t.moved.push(Moved { piece, index, shift, off });
                    }
                    Ok(())
                });
                if off && let Some(t) = &mut self.tracking {
                    t.post = None;
                }
            }
            E::ResetPosts => _ = self.edit_track(gesture, |t| Ok(t.moved.clear())),
            E::MakeShape { name, body } => self.make_shape(name.trim().to_string(), body, gesture),
            E::SetShape { name, ports } => {
                self.edit_track(gesture, |t| {
                    if ports.is_empty() || ports.len() > 8 || ports.iter().any(|p| !p.pos.is_finite() || !p.yaw.is_finite()) {
                        return Err("A piece has between 1 and 8 ends.".into());
                    }
                    let used = |k: usize, t: &Track| t.pieces.iter().any(|p| {
                        let own = |id: u32| t.piece(id).is_some_and(|p| p.kind == Of::Own { shape: name.clone() });
                        p.on.is_some_and(|a| own(a.to.0) && a.to.1 >= k || own(p.id) && a.mine >= k) || matches!(p.kind, Of::Link { to } if own(to.0) && to.1 >= k)
                    });
                    if used(ports.len(), t) {
                        return Err("Something is attached to that end.".into());
                    }
                    t.shapes.iter_mut().find(|s| s.name == name).ok_or("That shape is gone.")?.ports = ports;
                    Ok(())
                });
            }
            E::SaveShape { name } => {
                let shape = self.track().and_then(|t| t.1.shape(&name)).cloned();
                if let Some(s) = shape && self.write_track("Track pieces", &name, &s, false) {
                    self.state.notice = Some(format!("Added {name} to your track pieces"));
                }
            }
            E::LoadShape { name } => {
                if let Some(s) = self.read_track::<OwnShape>("Track pieces", &name) {
                    let has = self.track().is_some_and(|t| t.1.shape(&s.name).is_some());
                    let shape = s.name.clone();
                    if has || self.edit_track(gesture, |t| Ok(t.shapes.push(s))) {
                        self.add_piece(Of::Own { shape }, Map::new(), gesture);
                    }
                }
            }
            E::DropShape { name } => self.drop_track("Track pieces", &name),
            E::Pick { pieces, end, point, extend } => {
                let Some(t) = &mut self.tracking else { return };
                if extend {
                    for p in pieces {
                        match t.picked.iter().position(|q| *q == p) {
                            Some(i) => _ = t.picked.remove(i),
                            None => t.picked.push(p),
                        }
                    }
                    (t.end, t.point, t.post) = (None, None, None);
                } else {
                    self.pick_track(pieces, end);
                    if let Some(t) = &mut self.tracking {
                        t.point = point;
                    }
                }
            }
        }
        self.refresh_track();
    }

    /// The end that the next piece goes on.
    fn next_end(&self) -> Option<End> {
        let t = self.tracking.as_ref()?;
        let first = |e: &End| t.solved.piece(e.0).is_some_and(|p| p.first(e.1));
        let last = |id: u32| t.solved.open.iter().find(|e| e.0 == id && !first(e)).or(t.solved.open.iter().find(|e| e.0 == id)).copied();
        t.end.or_else(|| t.picked.iter().find_map(|p| last(*p)))
    }

    fn add_piece(&mut self, kind: Of, own: Map<String, Value>, gesture: u64) {
        let alone = matches!(kind, Of::Path { closed: true, .. });
        let on = self.next_end().filter(|_| !alone);
        // Beside everything else if it is not attached.
        let far = self.tracking.as_ref().map_or(0.0, |t| {
            let spots = t.solved.pieces.iter().flat_map(|p| p.routes.iter().flat_map(|r| r.spots.iter().map(|s| s.p.y - p.fields.half())).chain(p.ports.iter().map(|q| q.pos.y - p.fields.half())));
            spots.fold(f64::MAX, f64::min)
        });
        let made = std::cell::Cell::new(0);
        let ok = self.edit_track(gesture, |t| {
            let room = match &kind {
                Of::Path { points, .. } => points.iter().map(|p| p.at.y).fold(0.0, f64::max),
                Of::Curve { left: true, .. } => t.fields.radius,
                _ => 0.0,
            };
            let at = if t.pieces.is_empty() { DVec3::ZERO } else { DVec3::Y * (far - room - t.fields.half() - 20.0).round() };
            made.set(put_on(t, kind, own, on, at));
            Ok(())
        });
        if ok {
            let id = made.get();
            self.pick_track(vec![id], None);
            // Goes on at the far side of the new piece.
            let end = self.next_end();
            self.pick_track(vec![id], end);
        }
    }

    /// From one track to several, each with a place to stop.
    fn add_yard(&mut self, count: u32, gesture: u64) {
        let Some(t) = &self.tracking else { return };
        let Some(Of::Form { length, gap, switch, .. }) = t.seen.usual().into_iter().find(|k| matches!(k, Of::Form { form: Form::Fan, .. })) else { return };
        let on = self.next_end();
        let made = std::cell::Cell::new(0);
        let ok = self.edit_track(gesture, |t| {
            let at = if t.pieces.is_empty() { DVec3::ZERO } else { DVec3::Y * -(t.unit * 2.0) };
            let one = Map::from_iter([("lanes".to_string(), Value::from(1))]);
            let fan = put_on(t, Of::Form { form: Form::Fan, left: true, length, gap, count, stops: false, switch: switch && count == 3 }, one.clone(), on, at);
            made.set(fan);
            for i in 1..=count as usize {
                let a = put_on(t, Of::Straight { length: Len::Units(1.0), rise: 0.0 }, one.clone(), Some(End(fan, i)), DVec3::ZERO);
                put_on(t, Of::Buffer { length: Len::Units(0.5) }, one.clone(), Some(End(a, 1)), DVec3::ZERO);
            }
            Ok(())
        });
        if ok {
            self.pick_track(vec![made.get()], None);
        }
    }

    fn gap(&self) -> Option<(End, End)> {
        let t = self.tracking.as_ref()?;
        // From the picked end if there is one, to the end nearest to it.
        if let Some(e) = t.end {
            let at = t.solved.port(e)?;
            let far = |o: &End| t.solved.port(*o).map_or(f64::MAX, |p| p.pos.distance(at.pos));
            if let Some(o) = t.solved.open.iter().filter(|o| o.0 != e.0).min_by(|a, b| far(a).total_cmp(&far(b))) {
                return Some((e, *o));
            }
        }
        t.seen.nearest_gap(&t.solved)
    }

    fn close_gap(&mut self, bent: bool, gesture: u64) {
        let Some((a, b)) = self.gap() else {
            self.state.warning = Some("There are no two open ends to join.".into());
            return;
        };
        let solved = self.tracking.as_ref().unwrap().solved.clone();
        // From a way out to a way in, if there is a choice.
        let first = |e: End| solved.piece(e.0).is_some_and(|p| p.first(e.1));
        let (a, b) = if first(a) && !first(b) { (b, a) } else { (a, b) };
        let lanes = |t: &Track| t.fields.lanes.max(1) as usize;
        if bent {
            let made = std::cell::Cell::new(0);
            if self.edit_track(gesture, |t| Ok(made.set(t.add(Of::Link { to: b }, Some(Attach { to: a, mine: 0 }), DVec3::ZERO, 0.0)))) {
                self.pick_track(vec![made.get()], None);
            }
            return;
        }
        let (Some(from), Some(to)) = (solved.port(a), solved.port(b)) else { return };
        let ids = std::cell::RefCell::new(vec![]);
        let ok = self.edit_track(gesture, |t| {
            let way = t.close_with(from, to).ok_or("No combination of up to five ordinary pieces fits this gap. Use a piece that bends to fit, or move the ends.")?;
            let mut on = a;
            // The same lane all the way.
            let mine = Track::lane_for(&solved, a, lanes(t), 2);
            for (kind, own) in way.kinds {
                let id = t.add(kind, Some(Attach { to: on, mine }), DVec3::ZERO, 0.0);
                t.piece_mut(id).unwrap().own = own;
                on = End(id, 1 + mine);
                ids.borrow_mut().push(id);
            }
            Ok(())
        });
        if ok {
            self.pick_track(ids.into_inner(), None);
        }
    }

    fn make_shape(&mut self, name: String, body: BodyId, gesture: u64) {
        let Some(item) = self.item(body) else { return };
        let mesh = match ekcad_core::geom::world_trimesh(&Placed { part: item.part.clone(), place: item.place }) {
            Ok(m) if m.tris.len() > HEAVY => Err(format!("This body has {} triangles, and a piece can have {HEAVY}. Remesh it at a lower detail first.", m.tris.len())),
            Ok(m) if !m.is_watertight() => Err("This body has open edges, so it cannot be a piece.".into()),
            m => m,
        };
        let mut mesh = match mesh {
            Ok(m) => m,
            Err(e) => return self.state.warning = Some(e),
        };
        let taken = self.track().is_some_and(|t| t.1.shape(&name).is_some());
        if name.is_empty() || taken || self.track_path("Track pieces", &name).is_none() {
            self.state.warning = Some(if taken { "There is a piece with that name already." } else { "Give the piece a name without / or : in it." }.into());
            return;
        }
        // Standing on the ground, with its ends to the left and right.
        let b = mesh.bounds();
        let home = Vec3::new(b.min.x, b.center().y, b.min.z);
        mesh.positions.iter_mut().for_each(|p| *p -= home);
        let ports = vec![Port { yaw: 180.0, ..Default::default() }, Port { pos: DVec3::X * b.size().x as f64, ..Default::default() }];
        let shape = OwnShape { name: name.clone(), ports, mesh: Arc::new(pack(&mesh)) };
        if self.edit_track(gesture, |t| Ok(t.shapes.push(shape))) {
            self.add_piece(Of::Own { shape: name }, Map::new(), gesture);
        }
    }

    // ---- The user's own systems and pieces ----

    fn track_path(&self, folder: &str, name: &str) -> Option<PathBuf> {
        let name = name.trim();
        let ok = !name.is_empty() && !name.starts_with('.') && !name.contains(['/', ':']) && name.len() < 100;
        ok.then(|| self.folder.join(folder).join(format!("{name}.json")))
    }

    fn list_tracks(&mut self) {
        let list = |folder: &str| {
            let files = std::fs::read_dir(self.folder.join(folder)).into_iter().flatten();
            let mut names: Vec<String> = files.filter_map(|f| f.ok()?.path().file_name()?.to_str()?.strip_suffix(".json").map(String::from)).collect();
            names.sort_by_key(|n| n.to_lowercase());
            names
        };
        self.track_files = (list("Track systems"), list("Track pieces"));
    }

    fn read_track<T: serde::de::DeserializeOwned>(&mut self, folder: &str, name: &str) -> Option<T> {
        let read = self.track_path(folder, name).and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok());
        if read.is_none() {
            self.state.warning = Some(format!("{name} could not be read."));
        }
        read
    }

    fn write_track(&mut self, folder: &str, name: &str, what: &impl Serialize, replace: bool) -> bool {
        let Some(path) = self.track_path(folder, name) else {
            self.state.warning = Some("Choose another name. It cannot be empty, start with a dot, or contain / or :.".into());
            return false;
        };
        if path.exists() && !replace {
            self.state.warning = Some(format!("You already have one called {}. Choose another name.", name.trim()));
            return false;
        }
        let done = std::fs::create_dir_all(path.parent().unwrap()).and_then(|()| {
            ekcad_core::file::write_whole(&path, |out| std::io::Write::write_all(out, &serde_json::to_vec(what).unwrap_or_default()))
        });
        if let Err(e) = done {
            self.state.warning = Some(format!("{} could not be saved: {e}", name.trim()));
            return false;
        }
        self.list_tracks();
        true
    }

    fn drop_track(&mut self, folder: &str, name: &str) {
        if let Some(p) = self.track_path(folder, name) {
            if let Err(e) = std::fs::remove_file(p) {
                self.state.warning = Some(format!("{name} could not be removed: {e}"));
            }
            self.list_tracks();
        }
    }

    // ---- The 3D view ----

    fn track_place(&self) -> Placement {
        let Some(t) = &self.tracking else { return Placement::default() };
        let own = t.step.and_then(|s| self.design.step(s)).and_then(|s| s.outs.iter().find(|o| !o.removed).or(s.outs.first())).map_or(self.plane, |o| o.place);
        own.then(&Placement::at(DVec3::Z * t.seen.supports.plate))
    }

    /// The points of the picked path, in the world.
    fn path_points(&self) -> Vec<DVec3> {
        let Some(t) = &self.tracking else { return vec![] };
        let [id] = t.picked[..] else { return vec![] };
        let (Some(p), Some(s)) = (t.seen.piece(id), t.solved.piece(id)) else { return vec![] };
        let home = self.track_place().then(&Placement { pos: s.at, rot: DQuat::from_rotation_z(s.yaw.to_radians()), scale: 1.0 });
        match &p.kind {
            Of::Path { points, .. } => points.iter().map(|p| home.point(p.at)).collect(),
            Of::Ways { ways, .. } => ways::knots(ways).iter().map(|k| home.point(k.0.at.extend(0.0))).collect(),
            _ => vec![],
        }
    }

    /// Where more points can go: the way, the point before, and the place in
    /// the world.
    fn betweens(&self) -> Vec<(usize, usize, DVec3)> {
        let Some(t) = &self.tracking else { return vec![] };
        let [id] = t.picked[..] else { return vec![] };
        let (Some(p), Some(s)) = (t.seen.piece(id), t.solved.piece(id)) else { return vec![] };
        let place = self.track_place();
        let home = Placement { pos: s.at, rot: DQuat::from_rotation_z(s.yaw.to_radians()), scale: 1.0 };
        let along = |r: &ekcad_core::track::Route, q: DVec3| r.spots.iter().min_by(|a, b| a.p.distance(q).total_cmp(&b.p.distance(q))).map_or(0.0, |s| s.s);
        let mut out = Vec::new();
        match &p.kind {
            Of::Path { points, closed } => {
                let Some(r) = s.routes.first() else { return vec![] };
                let mut at: Vec<f64> = points.iter().map(|q| along(r, home.point(q.at))).collect();
                if *closed {
                    at[0] = 0.0;
                    at.push(r.length());
                } else if let Some(l) = at.last_mut() {
                    *l = r.length();
                }
                out.extend(at.windows(2).enumerate().map(|(i, w)| (0, i, place.point(r.spot((w[0] + w[1]) / 2.0).p))));
            }
            Of::Ways { ways, .. } => {
                for (i, (w, r)) in ways.iter().zip(&s.routes).enumerate() {
                    let mut at: Vec<f64> = w.stops.iter().map(|q| along(r, home.point(q.at.extend(0.0)))).collect();
                    // A loop ends where it began.
                    (at[0], *at.last_mut().unwrap()) = (0.0, r.length());
                    out.extend(at.windows(2).enumerate().map(|(j, w)| (i, j, place.point(r.spot((w[0] + w[1]) / 2.0).p))));
                }
            }
            _ => {}
        }
        out
    }

    /// The track at the picked point: its place, where it goes, and how it
    /// leans there. Places of junctions lie flat.
    fn point_spot(&self) -> Option<(DVec3, Spot)> {
        let t = self.tracking.as_ref()?;
        let at = *self.path_points().get(t.point?)?;
        let place = self.track_place();
        let s = t.solved.piece(*t.picked.first()?)?;
        let own = place.inverse().point(at);
        let near = s.routes.iter().flat_map(|r| &r.spots).min_by(|a, b| a.p.distance(own).total_cmp(&b.p.distance(own)))?;
        let mut near = *near;
        if let Some(Of::Ways { ways, .. }) = t.seen.piece(s.id).map(|p| &p.kind) {
            let yaw = (ways::knots(ways).get(t.point?)?.0.yaw + s.yaw).to_radians();
            (near.t, near.u) = (DVec3::new(yaw.cos(), yaw.sin(), 0.0), DVec3::Z);
        }
        Some((at, Spot { p: at, t: place.rot * near.t, u: place.rot * near.u, s: near.s }))
    }

    /// The handle that leans or turns the picked point.
    fn turn_mark(&self) -> Option<DVec3> {
        let t = self.tracking.as_ref()?;
        let (at, s) = self.point_spot()?;
        let mm = self.camera.mm_per_point(at.as_vec3(), self.view_size()) as f64;
        let ways = matches!(t.seen.piece(*t.picked.first()?)?.kind, Of::Ways { .. });
        Some(at + if ways { s.t } else { -s.left() } * 44.0 * mm)
    }

    /// Where a handle is drawn, in the world: its foot and its middle.
    fn grip_mark(&self, g: &Grip) -> (DVec3, DVec3) {
        let place = self.track_place();
        let foot = place.point(g.at);
        let mm = self.camera.mm_per_point(foot.as_vec3(), self.view_size()) as f64;
        // Beyond the arrow for the next piece.
        let long = if g.knob == Knob::Length { 48.0 } else { 34.0 };
        (foot, foot + place.rot * g.dir * long * mm)
    }

    /// A place a little above an end, so that it is not inside the track.
    fn end_mark(&self, e: End) -> Option<(DVec3, DVec3)> {
        let t = self.tracking.as_ref()?;
        let (p, port) = (t.solved.piece(e.0)?, t.solved.port(e)?);
        let place = self.track_place();
        Some((place.point(port.pos + DVec3::Z * p.fields.height * 0.5), place.rot * port.dir()))
    }

    /// The slot of a body under the pointer, and where it was hit.
    fn track_at(&self, at: Vec2) -> Option<(Slot, DVec3)> {
        let t = self.tracking.as_ref()?;
        let (id, point, ..) = self.pick(at)?;
        (Some(id.0) == t.step).then_some(())?;
        Some((t.seen.slots.get(id.1 as usize).copied().flatten()?, point))
    }

    pub(super) fn hover_track(&mut self, at: Vec2) {
        let size = self.view_size();
        let near = |p: DVec3, far: f32| self.camera.project(p.as_vec3(), size).map(|q| q.distance(at)).filter(|d| *d < far);
        let Some(t) = self.tracking.as_ref() else { return };
        let mut best: Option<(f32, Hot)> = None;
        let mut take = |d: Option<f32>, h: Hot| {
            if let Some(d) = d.filter(|d| best.is_none_or(|b| *d < b.0)) {
                best = Some((d, h));
            }
        };
        if !t.seen.flat {
            let points = self.path_points();
            for (i, p) in points.iter().enumerate() {
                take(near(*p, 9.0), Hot::Point(t.picked[0], i));
            }
            for (way, i, p) in self.betweens() {
                take(near(p, 7.0), Hot::Between(way, i));
            }
            for g in &t.grips {
                take(near(self.grip_mark(g).1, 10.0), Hot::Grip(g.knob));
            }
            take(self.turn_mark().and_then(|p| near(p, 9.0)), Hot::Turn);
            let lifts = matches!(t.picked.first().and_then(|p| t.seen.piece(*p)).map(|p| &p.kind), Some(Of::Path { .. }));
            if let Some(p) = t.point.filter(|_| lifts).and_then(|i| points.get(i)) {
                let mm = self.camera.mm_per_point(p.as_vec3(), size) as f64;
                for k in 3..11 {
                    take(near(*p + self.track_place().rot * DVec3::Z * mm * 5.0 * k as f64, 7.0), Hot::Lift);
                }
            }
            for e in &t.solved.open {
                if let Some((p, d)) = self.end_mark(*e) {
                    let mm = self.camera.mm_per_point(p.as_vec3(), size) as f64;
                    take(near(p + d * mm * 16.0, 11.0), Hot::End(*e));
                }
            }
        }
        let hot = best.map(|b| b.1);
        if let Some(t) = &mut self.tracking {
            t.hot = hot;
        }
    }

    /// Points of a path come before the piece they are on.
    pub(super) fn menu_track(&mut self, at: Vec2) {
        self.hover_track(at);
        let under = self.track_at(at).map(|(slot, _)| slot);
        let Some(t) = self.tracking.as_mut() else { return };
        if let Some(Hot::Point(_, index)) = t.hot {
            (t.point, t.end) = (Some(index), None);
            return self.refresh_track();
        }
        if let Some(Slot::Support(piece, index)) = under {
            (t.picked, t.end, t.point, t.post) = (vec![], None, None, Some((piece, index as usize)));
            return self.refresh_track();
        }
        let piece = match under {
            Some(Slot::Piece(p, _) | Slot::Switch(p) | Slot::Blade(p, _) | Slot::Disc(p)) => Some(p),
            _ => None,
        };
        if piece.is_none_or(|p| !t.picked.contains(&p)) {
            self.pick_track(piece.into_iter().collect(), None);
        }
    }

    pub(super) fn press_track(&mut self, at: Vec2, shift: bool) -> Option<Drag> {
        let up = self.track_place().rot * DVec3::Z;
        let (eye, ray) = self.ray(at);
        let points = self.path_points();
        let t = self.tracking.as_mut()?;
        t.drags += 1;
        let gesture = t.drags;
        let drag = |held: Held| Some(Drag::Track { held, start: at, moved: false, gesture });
        match t.hot {
            Some(Hot::End(e)) => {
                self.pick_track(vec![e.0], Some(e));
                return None;
            }
            Some(Hot::Point(piece, index)) => {
                // From one place of a junction to another: a way between them.
                if shift && let Some(from) = t.point.filter(|p| *p != index) && matches!(t.seen.piece(piece)?.kind, Of::Ways { .. }) {
                    self.track_with(TrackEdit::Link { piece, from, to: index }, 0);
                    return None;
                }
                t.point = Some(index);
                t.end = None;
                let from = meet(eye, ray, points[index], up)?;
                return drag(Held::Point { piece, index, at: points[index], from });
            }
            Some(Hot::Lift) => {
                let foot = points[t.point?];
                let from = self.along_arrow(foot, up, at)?;
                return drag(Held::Lift { at: foot, foot, from });
            }
            Some(Hot::Turn) => {
                let (piece, index) = (*t.picked.first()?, t.point?);
                return drag(Held::Turn { piece, index });
            }
            Some(Hot::Grip(knob)) => {
                let piece = *t.picked.first()?;
                let trial = Rc::new(Trial::new(&t.seen, &t.solved, piece)?);
                let g = *t.grips.iter().find(|g| g.knob == knob)?;
                let foot = self.camera.project(self.track_place().point(g.at).as_vec3(), self.view_size())?;
                return drag(Held::Grip { piece, knob, trial, off: foot - at });
            }
            Some(Hot::Between(way, i)) => {
                let piece = *t.picked.first()?;
                let there = self.betweens().into_iter().find(|b| (b.0, b.1) == (way, i))?.2;
                let own = self.track_place().inverse().point(there);
                let s = self.tracking.as_ref()?.solved.piece(piece)?;
                let own = Placement { pos: s.at, rot: DQuat::from_rotation_z(s.yaw.to_radians()), scale: 1.0 }.inverse().point(own);
                let made = std::cell::Cell::new(0);
                let ok = self.edit_track(gesture, |t| {
                    if let Of::Path { points, .. } = &mut t.piece_mut(piece).ok_or("This piece is gone.")?.kind {
                        points.insert(i + 1, Point { at: own, tilt: None });
                        made.set(i + 1);
                        return Ok(());
                    }
                    edit_ways(t, piece, |w| {
                        let s = ways::insert(w, way, i).ok_or("This way is gone.")?;
                        made.set(ways::knots(w).iter().position(|k| k.0.at.distance(s.at) < 0.05).unwrap_or(0));
                        Ok(())
                    })
                });
                let index = made.get();
                let t = self.tracking.as_mut().filter(|_| ok)?;
                (t.picked, t.end, t.point) = (vec![piece], None, Some(index));
                let from = meet(eye, ray, there, up)?;
                return Some(Drag::Track { held: Held::Point { piece, index, at: there, from }, start: at, moved: false, gesture });
            }
            None => {}
        }
        let Some((slot, point)) = self.track_at(at) else { return Some(Drag::Orbit { click: !shift }) };
        match slot {
            Slot::Piece(id, _) | Slot::Switch(id) | Slot::Blade(id, _) | Slot::Disc(id) => {
                if shift {
                    self.track_with(TrackEdit::Pick { pieces: vec![id], end: None, point: None, extend: true }, 0);
                    return None;
                }
                let again = self.tracking.as_ref()?.picked == [id];
                if !again {
                    self.pick_track(vec![id], None);
                } else if let Some(t) = &mut self.tracking {
                    t.post = None;
                }
                let t = self.tracking.as_ref()?;
                if t.seen.flat {
                    return Some(Drag::Orbit { click: false });
                }
                // All that hangs together moves together.
                let mut root = id;
                while let Some(a) = t.seen.piece(root)?.on.filter(|a| t.seen.piece(a.to.0).is_some()) {
                    root = a.to.0;
                }
                let from = meet(eye, ray, point, up)?;
                drag(Held::Piece { root, at: t.solved.piece(root)?.at, from })
            }
            Slot::Support(piece, index) => {
                let index = index as usize;
                let from = self.along_track(piece, at)?;
                let t = self.tracking.as_mut()?;
                (t.picked, t.end, t.point, t.post) = (vec![], None, None, Some((piece, index as usize)));
                let shift = t.seen.moved.iter().find(|m| (m.piece, m.index) == (piece, index)).map_or(0.0, |m| m.shift);
                if t.seen.flat { None } else { drag(Held::Post { piece, index, shift, from }) }
            }
            _ => Some(Drag::Orbit { click: false }),
        }
    }

    /// How far along a piece the pointer is.
    fn along_track(&self, piece: u32, at: Vec2) -> Option<f64> {
        let place = self.track_place();
        let size = self.view_size();
        let r = self.tracking.as_ref()?.solved.piece(piece)?.routes.first()?.clone();
        let l = r.length();
        let far = |s: f64| self.camera.project(place.point(r.spot(s).p).as_vec3(), size).map_or(f32::MAX, |q| q.distance(at));
        let n = (l / 2.0).ceil().clamp(2.0, 2000.0);
        (0..=n as usize).map(|i| l * i as f64 / n).min_by(|a, b| far(*a).total_cmp(&far(*b)))
    }

    pub(super) fn drag_track(&mut self, held: &Held, at: Vec2, straight: bool, gesture: u64) {
        // The view stays put from here on.
        self.unfollow();
        let place = self.track_place();
        let up = place.rot * DVec3::Z;
        let (eye, ray) = self.ray(at);
        let grid = if self.state.grid > 0.0 { self.state.grid } else { 0.01 };
        let tidy = |v: DVec3| (v / grid).round() * grid;
        let across = |from: DVec3| {
            let mut by = place.rot.inverse() * (meet(eye, ray, from, up)? - from) / place.scale;
            if straight {
                let less = if by.x.abs() > by.y.abs() { 1 } else { 0 };
                by[less] = 0.0;
            }
            by.z = 0.0;
            Some(by)
        };
        match *held {
            Held::Turn { piece, index } => {
                let Some((foot, s)) = self.point_spot() else { return };
                let ways = matches!(self.tracking.as_ref().and_then(|t| t.seen.piece(piece)).map(|p| &p.kind), Some(Of::Ways { .. }));
                let step = if straight { 1.0 } else { 5.0 };
                let tidy = |v: f64| (v / step).round() * step;
                if ways {
                    let Some(to) = meet(eye, ray, foot, up) else { return };
                    let by = place.rot.inverse() * (to - foot);
                    let Some(own) = self.tracking.as_ref().and_then(|t| t.solved.piece(piece)).map(|p| p.yaw) else { return };
                    let yaw = tidy(by.y.atan2(by.x).to_degrees() - own);
                    self.edit_track(gesture, |t| edit_ways(t, piece, |w| turn_knot(w, index, yaw)));
                } else {
                    // Around the track, as seen along it.
                    let Some(to) = meet(eye, ray, foot, s.t) else { return };
                    let right = s.t.cross(up).normalize_or(DVec3::X);
                    let high = right.cross(s.t);
                    let tilt = tidy((to - foot).dot(high).atan2((to - foot).dot(right)).to_degrees());
                    self.edit_track(gesture, |t| {
                        let Some(Of::Path { points, .. }) = t.piece_mut(piece).map(|p| &mut p.kind) else { return Ok(()) };
                        if let Some(p) = points.get_mut(index) {
                            p.tilt = Some(tilt);
                        }
                        Ok(())
                    });
                }
            }
            Held::Grip { piece, knob, ref trial, off } => {
                let Some(t) = &self.tracking else { return };
                let Some(was) = t.grips.iter().find(|g| g.knob == knob).map(|g| g.value) else { return };
                let size = self.view_size();
                let step = knob.step(&t.seen);
                let spot = |v: f64| Some(self.camera.project(place.point(trial.at(knob, v)?.at).as_vec3(), size)?);
                let far = |v: f64| spot(v).map_or(f32::MAX, |p| p.distance(at + off));
                // Seen from the end, it cannot be judged how far it goes.
                if let (Some(a), Some(b)) = (spot(was), spot(was + step)) && a.distance(b) < step as f32 * 0.02 {
                    return;
                }
                // Downhill from where it is, in ever smaller steps.
                let (mut v, mut best, mut by) = (was, far(was), step * 8.0);
                while by > step / 16.0 {
                    let (a, b) = (far(v + by), far(v - by));
                    if a.min(b) < best {
                        (v, best) = if a < b { (v + by, a) } else { (v - by, b) };
                    } else {
                        by /= 2.0;
                    }
                }
                let step = if straight { if step < 1.0 { 0.01 } else { 1.0 } } else { step };
                let to = (v / step).round() * step;
                // The nearest value that is allowed.
                let to = [to, to + step, to - step].into_iter().find(|v| trial.at(knob, *v).is_some());
                if let Some(to) = to.filter(|to| (to - was).abs() > 1e-9) {
                    self.edit_track(gesture, |t| grips::set(t, piece, knob, to));
                }
            }
            Held::Piece { root, at: was, from } => {
                let Some(by) = across(from) else { return };
                let to = tidy(was + by) * DVec3::new(1.0, 1.0, 0.0) + DVec3::Z * was.z;
                let reach = self.reach(from).max(6.0) * 1.5;
                self.edit_track(gesture, |t| {
                    let Some(p) = t.piece_mut(root) else { return Ok(()) };
                    p.at = to;
                    let Some((yaw, by)) = snap_ends(t, root, reach) else { return Ok(()) };
                    if let Some(p) = t.piece_mut(root) {
                        (p.at, p.yaw) = (by, yaw);
                    }
                    Ok(())
                });
            }
            Held::Point { piece, index, at: was, from } => {
                let Some(by) = across(from) else { return };
                let to = place.inverse().point(was) + by;
                let to = tidy(to) * DVec3::new(1.0, 1.0, 0.0) + DVec3::Z * to.z;
                self.move_point(piece, index, to, gesture);
            }
            Held::Lift { at: was, foot, from } => {
                let Some(now) = self.along_arrow(foot, up, at) else { return };
                let mut to = place.inverse().point(was);
                to.z = ((to.z + (now - from) / place.scale) / grid).round() * grid;
                let t = self.tracking.as_ref();
                if let Some((piece, index)) = t.and_then(|t| Some((*t.picked.first()?, t.point?))) {
                    self.move_point(piece, index, to, gesture);
                }
            }
            Held::Post { piece, index, shift, from } => {
                if let Some(now) = self.along_track(piece, at) {
                    let shift = (shift + now - from).round();
                    self.track_with(TrackEdit::MovePost { piece, index, shift: if shift == 0.0 { 0.01 } else { shift }, off: false }, gesture);
                }
            }
        }
    }

    /// Moves a point of a path to a place in the track's own coordinates.
    fn move_point(&mut self, piece: u32, index: usize, to: DVec3, gesture: u64) {
        let Some(s) = self.tracking.as_ref().and_then(|t| t.solved.piece(piece)) else { return };
        let home = Placement { pos: s.at, rot: DQuat::from_rotation_z(s.yaw.to_radians()), scale: 1.0 };
        let at = home.inverse().point(to);
        self.edit_track(gesture, |t| {
            if matches!(t.piece(piece).map(|p| &p.kind), Some(Of::Ways { .. })) {
                return edit_ways(t, piece, |w| {
                    let yaw = ways::knots(w).get(index).ok_or("This place is gone.")?.0.yaw;
                    ways::move_knot(w, index, Stop { at: at.truncate(), yaw });
                    Ok(())
                });
            }
            set_point(t, piece, index, at, None)
        });
    }

    /// Ends that were brought together stay together.
    pub(super) fn drop_piece(&mut self, held: &Held, gesture: u64) {
        let Held::Piece { root, .. } = held else { return };
        let Some(t) = &self.tracking else { return };
        let group = t.seen.branch(*root);
        let met = t.solved.joints.iter().find_map(|(a, b)| match (group.contains(&a.0), group.contains(&b.0)) {
            (true, false) => Some((*a, *b)),
            (false, true) => Some((*b, *a)),
            _ => None,
        });
        if let Some((mine, to)) = met {
            self.edit_track(gesture, |t| {
                t.reroot(mine.0);
                if let Some(p) = t.piece_mut(mine.0) {
                    p.on = Some(Attach { to, mine: mine.1 });
                }
                Ok(())
            });
            self.state.notice = Some("Joined".into());
        }
    }

    pub(super) fn clear_track_pick(&mut self) {
        self.pick_track(vec![], None);
    }

    pub(super) fn track_tint(&self, id: BodyId) -> Option<Vec4> {
        let t = self.tracking.as_ref()?;
        let picked = match t.seen.slots.get(id.1 as usize).copied().flatten()? {
            Slot::Piece(p, _) | Slot::Switch(p) | Slot::Blade(p, _) | Slot::Disc(p) => t.picked.contains(&p),
            Slot::Support(p, i) => t.post == Some((p, i as usize)),
            _ => false,
        };
        picked.then_some(Vec4::new(1.0, 0.59, 0.24, 0.7))
    }

    pub(super) fn draw_track(&self, f: &mut Frame) {
        let Some(t) = &self.tracking else { return };
        if t.seen.flat {
            return;
        }
        let place = self.track_place();
        let size = self.view_size();
        // Where the track runs, while the parts are being made and for what is picked.
        let late = self.shown_rev != self.rev;
        for p in &t.solved.pieces {
            let picked = t.picked.contains(&p.id);
            if !late && !picked {
                continue;
            }
            for r in &p.routes {
                let spot = |s: &Spot| place.point(s.p).as_vec3();
                r.spots.windows(2).for_each(|w| line(&mut f.top_lines, spot(&w[0]), spot(&w[1]), if picked { ORANGE } else { BLUE }));
            }
        }
        let mut arrow = |foot: DVec3, dir: DVec3, long: f64, color: Rgba| {
            let mm = self.camera.mm_per_point(foot.as_vec3(), size) as f64;
            let tip = foot + dir * long * mm;
            let mut ink = sketching::Ink { camera: &self.camera, size, plane: Placement::default(), out: &mut f.marks };
            ink.stroke(foot.as_vec3(), tip.as_vec3(), 2.5, color);
            handles::cone(&mut f.top, tip.as_vec3(), dir.as_vec3(), 6.0 * mm as f32, 13.0 * mm as f32, color);
        };
        for e in &t.solved.open {
            if let Some((p, d)) = self.end_mark(*e) {
                let color = if t.hot == Some(Hot::End(*e)) { [255, 196, 140, 255] } else if self.next_end() == Some(*e) { ORANGE } else { GREEN };
                arrow(p, d, 12.0, color);
            }
        }
        // What would be built next.
        let color = if t.blocked.is_some() { [235, 90, 80, 255] } else { [120, 205, 255, 255] };
        for (spots, half) in &t.ghost {
            let at = |s: &Spot, x: f64| place.point(s.at(x, 0.0)).as_vec3();
            for w in spots.windows(2) {
                for x in [*half, -*half] {
                    line(&mut f.top_lines, at(&w[0], x), at(&w[1], x), color);
                }
            }
            let mut last = f64::MIN;
            for (i, s) in spots.iter().enumerate() {
                if s.s - last > *half || i + 1 == spots.len() {
                    line(&mut f.top_lines, at(s, *half), at(s, -*half), color);
                    last = s.s;
                }
            }
        }
        let busy = matches!(self.drag, Some(Drag::Track { .. }));
        let mut ink = sketching::Ink { camera: &self.camera, size, plane: Placement::default(), out: &mut f.marks };
        for g in &t.grips {
            let hot = t.hot == Some(Hot::Grip(g.knob)) || matches!(&self.drag, Some(Drag::Track { held: Held::Grip { knob, .. }, .. }) if *knob == g.knob);
            if busy && !hot {
                continue;
            }
            let (foot, tip) = self.grip_mark(g);
            let color = if hot { ORANGE } else { knob_color(g.knob) };
            ink.stroke(foot.as_vec3(), tip.as_vec3(), 1.5, color);
            ink.dot(tip.as_vec3(), 13.0, [255, 255, 255, 255]);
            ink.dot(tip.as_vec3(), 9.0, color);
        }
        for (way, i, p) in self.betweens() {
            let hot = t.hot == Some(Hot::Between(way, i));
            ink.dot(p.as_vec3(), if hot { 10.0 } else { 7.0 }, if hot { ORANGE } else { [255, 255, 255, 200] });
        }
        if let (Some(tip), Some((foot, _))) = (self.turn_mark(), self.point_spot()) {
            let color = if t.hot == Some(Hot::Turn) || matches!(self.drag, Some(Drag::Track { held: Held::Turn { .. }, .. })) { ORANGE } else { LEAN };
            ink.stroke(foot.as_vec3(), tip.as_vec3(), 1.5, color);
            ink.dot(tip.as_vec3(), 13.0, [255, 255, 255, 255]);
            ink.dot(tip.as_vec3(), 9.0, color);
        }
        let points = self.path_points();
        let up = place.rot * DVec3::Z;
        let lifts = matches!(t.picked.first().and_then(|p| t.seen.piece(*p)).map(|p| &p.kind), Some(Of::Path { .. }));
        let mut arrow = |foot: DVec3, dir: DVec3, long: f64, color: Rgba| {
            let mm = self.camera.mm_per_point(foot.as_vec3(), size) as f64;
            let tip = foot + dir * long * mm;
            let mut ink = sketching::Ink { camera: &self.camera, size, plane: Placement::default(), out: &mut f.marks };
            ink.stroke(foot.as_vec3(), tip.as_vec3(), 2.5, color);
            handles::cone(&mut f.top, tip.as_vec3(), dir.as_vec3(), 6.0 * mm as f32, 13.0 * mm as f32, color);
        };
        if let Some(p) = t.point.filter(|_| lifts).and_then(|i| points.get(i)) {
            let held = matches!(self.drag, Some(Drag::Track { held: Held::Lift { .. }, .. }));
            arrow(*p, up, 38.0, if held || t.hot == Some(Hot::Lift) { ORANGE } else { BLUE });
        }
        for (i, p) in points.iter().enumerate() {
            let foot = place.inverse().point(*p) * DVec3::new(1.0, 1.0, 0.0);
            line(&mut f.lines, p.as_vec3(), place.point(foot).as_vec3(), [84, 142, 245, 150]);
            let on = t.point == Some(i) || t.hot.is_some_and(|h| matches!(h, Hot::Point(_, k) if k == i));
            let mut ink = sketching::Ink { camera: &self.camera, size, plane: Placement::default(), out: &mut f.marks };
            ink.dot(p.as_vec3(), 12.0, [255, 255, 255, 255]);
            ink.dot(p.as_vec3(), 8.0, if on { ORANGE } else { BLUE });
        }
    }

    pub(super) fn track_state(&self) -> Option<TrackState> {
        let t = self.tracking.as_ref()?;
        let next = self.next_end();
        let others = self.design.active().iter().filter(|x| x.alive() && matches!(x.op, Op::Track { .. }));
        let gap = self.gap().and_then(|(a, b)| Some(t.solved.port(a)?.pos.distance(t.solved.port(b)?.pos)));
        let rows = t.seen.pieces.iter().zip(&t.solved.pieces).map(|(p, s)| PieceRow {
            id: p.id,
            name: t.seen.name(p),
            length: s.routes.first().map_or(0.0, |r| (r.length() * 10.0).round() / 10.0),
            ports: s.ports.len(),
            ends: s.centers.len(),
            attached: p.on.is_some(),
            fields: s.fields.clone(),
        });
        Some(TrackState {
            step: t.step,
            track: t.seen.clone(),
            pieces: rows.collect(),
            picked: t.picked.clone(),
            end: next,
            point: t.point,
            post: t.post.map(|(piece, index)| {
                let own = t.seen.moved.iter().find(|m| (m.piece, m.index) == (piece, index));
                own.copied().unwrap_or(Moved { piece, index, shift: 0.0, off: false })
            }),
            open: t.solved.open.clone(),
            length: t.solved.length().round(),
            gap: gap.map(|g| (g * 10.0).round() / 10.0),
            facts: t.step.and_then(|s| self.shown.tracks.get(&s).cloned()).unwrap_or_default(),
            problem: t.step.and_then(|s| self.shown.problems.get(&s).cloned()).filter(|_| !t.seen.pieces.is_empty()),
            working: self.shown_rev != self.rev,
            systems: self.track_files.0.clone(),
            library: self.track_files.1.clone(),
            bodies: self.items.iter().filter(|i| !i.used && Some(i.id.0) != t.step).map(|i| (i.id, body_name(&self.design, i.id))).collect(),
            slope: next.and_then(|e| t.solved.port(e)).map_or(0.0, |p| p.pitch.round()),
            lean: next.and_then(|e| t.solved.piece(e.0).map(|p| p.tilts.get(e.1).copied().unwrap_or(0.0).round())).unwrap_or(0.0),
            blocked: t.blocked.clone(),
            usual: t.usual.clone(),
            drawing: t.drawing.clone(),
            tag: self.track_tag(),
            others: others.enumerate().map(|(i, x)| (x.id, format!("Track {}", i + 1))).collect(),
        })
    }
}

impl Engine {
    /// What the handle under the pointer does, and its value.
    fn track_tag(&self) -> Option<Tag> {
        let t = self.tracking.as_ref()?;
        let held = match &self.drag {
            Some(Drag::Track { held: Held::Grip { knob, .. }, .. }) => Some(Hot::Grip(*knob)),
            Some(Drag::Track { held: Held::Turn { .. }, .. }) => Some(Hot::Turn),
            Some(Drag::Track { held: Held::Lift { .. }, .. }) => Some(Hot::Lift),
            Some(_) => return None,
            None => t.hot,
        };
        let tidy = |v: f64| (v * 100.0).round() / 100.0 + 0.0;
        let points = self.path_points();
        let (text, at) = match held? {
            Hot::Grip(k) => {
                let g = t.grips.iter().find(|g| g.knob == k)?;
                (format!("{} {} {}", k.label(), tidy(g.value), k.unit()).trim().replace(" °", "°"), self.grip_mark(g).1)
            }
            Hot::Turn => {
                let (_, s) = self.point_spot()?;
                let ways = matches!(t.seen.piece(*t.picked.first()?)?.kind, Of::Ways { .. });
                let tilt = || {
                    let right = s.t.cross(self.track_place().rot * DVec3::Z).normalize_or(DVec3::X);
                    (-s.left()).dot(right.cross(s.t)).atan2((-s.left()).dot(right)).to_degrees()
                };
                (if ways { "Direction".to_string() } else { format!("Lean {}°", tilt().round() + 0.0) }, self.turn_mark()?)
            }
            Hot::Lift => {
                let p = *points.get(t.point?)?;
                (format!("Height {} mm", tidy(self.track_place().inverse().point(p).z)), p + self.track_place().rot * DVec3::Z * self.camera.mm_per_point(p.as_vec3(), self.view_size()) as f64 * 52.0)
            }
            Hot::Between(way, i) => ("Drag to add a point".into(), self.betweens().into_iter().find(|b| (b.0, b.1) == (way, i))?.2),
            Hot::End(_) | Hot::Point(..) => return None,
        };
        let q = self.camera.project(at.as_vec3(), self.view_size())?;
        Some(Tag { text, x: q.x.round() as i32, y: q.y.round() as i32 })
    }
}

/// Adds a piece to an end, by the lane that suits it.
fn put_on(t: &mut Track, kind: Of, own: Map<String, Value>, on: Option<End>, at: DVec3) -> u32 {
    let id = t.add(kind, None, at, 0.0);
    t.piece_mut(id).unwrap().own = own;
    if let Some(to) = on {
        let p = t.piece(id).unwrap();
        // Its ends can only be counted if its sizes make sense.
        let ok = t.check().is_ok();
        let (lanes, ends) = (t.fields_of(p).lanes.max(1) as usize, if ok { t.ends(p) } else { 1 });
        let lanes = if matches!(p.kind, Of::Own { .. }) { 1 } else { lanes };
        let mine = Track::lane_for(&if ok { t.solve() } else { Solved::default() }, to, lanes, ends);
        t.piece_mut(id).unwrap().on = Some(Attach { to, mine });
    }
    id
}

/// Changes the ways of a junction. What is attached to it stays at its end.
fn edit_ways(t: &mut Track, piece: u32, edit: impl FnOnce(&mut Vec<Course>) -> Result<(), String>) -> Result<(), String> {
    t.reshape(piece, |p| {
        let Of::Ways { ways, .. } = &mut p.kind else { return Err("This piece is not a junction made by hand.".into()) };
        edit(ways)
    })
}

fn turn_knot(w: &mut [Course], index: usize, yaw: f64) -> Result<(), String> {
    let at = ways::knots(w).get(index).ok_or("This place is gone.")?.0.at;
    ways::move_knot(w, index, Stop { at, yaw });
    Ok(())
}

/// Changes a point of a path. The first one is where the piece itself starts.
fn set_point(t: &mut Track, piece: u32, index: usize, at: DVec3, tilt: Option<Option<f64>>) -> Result<(), String> {
    let p = t.piece_mut(piece).ok_or("This piece is gone.")?;
    let (attached, yaw, home) = (p.on.is_some(), p.yaw, p.at);
    let Of::Path { points, .. } = &mut p.kind else { return Err("Only free paths have points.".into()) };
    let q = points.get_mut(index).ok_or("This point is gone.")?;
    if let Some(tilt) = tilt {
        q.tilt = tilt.map(|v| v.clamp(-180.0, 180.0));
    }
    if index > 0 {
        q.at = at;
    } else if at != DVec3::ZERO {
        if attached {
            return Err("The path starts at the piece before it. Detach it to move its start.".into());
        }
        // The other points stay where they are.
        points.iter_mut().skip(1).for_each(|q| q.at -= at);
        p.at = home + DQuat::from_rotation_z(yaw.to_radians()) * at;
    }
    Ok(())
}

/// Turns and moves a group of pieces so that one of its ends meets another one
/// close by. Returns the new direction and place of its first piece.
fn snap_ends(t: &Track, root: u32, reach: f64) -> Option<(f64, DVec3)> {
    let solved = t.solve();
    let group = t.branch(root);
    let (mine, others): (Vec<End>, Vec<End>) = solved.open.iter().partition(|e| group.contains(&e.0));
    let first = solved.piece(root)?;
    let mut best: Option<(f64, f64, DVec3)> = None;
    for a in &mine {
        for b in &others {
            let (p, q) = (solved.port(*a)?, solved.port(*b)?);
            let far = p.pos.distance(q.pos);
            let turn = ekcad_core::track::between(p.yaw + 180.0, q.yaw);
            if far < reach && turn.abs() < 50.0 && (p.pitch + q.pitch).abs() < 0.5 && best.is_none_or(|b| far < b.0) {
                let by = DQuat::from_rotation_z(turn.to_radians()) * (first.at - p.pos);
                best = Some((far, first.yaw + turn, q.pos + by));
            }
        }
    }
    best.map(|b| (b.1.rem_euclid(360.0), b.2))
}
