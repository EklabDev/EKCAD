//! The keyboard case that is open, with its board seen from above beside the
//! 3D view. What is picked there is up to the interface.

use super::objects::ObjectEdit;
use super::*;
use ekcad_core::board::{self, BoardPart, BoardSwitch, Hole, SwitchKind};
use ekcad_core::case::{Case, Face, Facts, Opening, Post, nearest, onto_switches};
use ekcad_core::formula::evaluate;
use ekcad_core::keyset::{KeySet, rims};
use ekcad_core::planar::Loops;
use ekcad_core::sketch::Sketch;
use glam::DVec2;
use serde_json::{Map, Value};

pub(super) struct Casing {
    step: StepId,
    pub camera: Camera,
    /// Draws the caps as well.
    pub caps: bool,
    pub follow: bool,
    /// What waits until the case is rebuilt, because it goes by where things are.
    pub next: Vec<CaseEdit>,
    /// The caps then go along, flat or onto the case, as part of the last change.
    pub put: Option<bool>,
}

/// What can be moved and removed in the flat view.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Thing {
    Opening(u32),
    Post(u32),
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum CaseEdit {
    Open { step: StepId },
    Close,
    /// A KiCad board or Gerber files. Makes a new case, or gives the open one
    /// another board.
    Import { path: PathBuf, new: bool },
    /// Without a board, from a set of caps.
    Around { step: StepId },
    Style { action: ObjectEdit },
    /// The switches that were found are right.
    Confirm,
    Switches { list: Vec<usize>, on: Option<bool>, kind: Option<SwitchKind>, hotswap: Option<bool> },
    Thickness { value: f64 },
    AddOpening { face: Face, at: DVec2 },
    AddPost { at: DVec2, hole: f64 },
    SetOpening { id: u32, change: Map<String, Value> },
    SetPost { id: u32, at: DVec2, hole: f64 },
    Move { thing: Thing, to: DVec2 },
    Remove { thing: Thing },
    ResetOpenings,
    ResetPosts,
    /// A closed sketch as the outside, or an even margin.
    Outline { sketch: Option<StepId> },
    /// Starts a sketch with the present outside.
    DrawOutline,
    Caps { step: Option<StepId> },
    /// New caps for the switches of the board.
    MakeCaps,
    /// Puts the caps on the switches, or flat in front of the case to print them.
    PlaceCaps { flat: bool },
    ShowCaps { on: bool },
    /// Pieces that were deleted come back.
    Restore,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaseState {
    pub step: StepId,
    pub name: String,
    pub board: Loops,
    pub board_name: String,
    pub thickness: f64,
    pub sure: bool,
    pub holes: Vec<Hole>,
    pub switches: Vec<BoardSwitch>,
    pub parts: Vec<BoardPart>,
    pub openings: Vec<Opening>,
    pub posts: Vec<Post>,
    pub outline: Option<StepId>,
    pub caps: Option<StepId>,
    pub show_caps: bool,
    pub style: ObjectState,
    pub facts: Arc<Facts>,
    pub removed: bool,
}

impl Engine {
    fn case(&self) -> Option<(StepId, &Case)> {
        let step = self.casing.as_ref()?.step;
        let step = self.design.active().iter().find(|s| s.id == step && s.alive())?;
        if let Op::Case { case } = &step.op { Some((step.id, case)) } else { None }
    }
    pub(super) fn case_step(&self) -> Option<StepId> {
        self.case().map(|c| c.0)
    }

    /// Whether a body belongs to the case that is open, or is one of its caps.
    pub(super) fn in_case(&self, id: StepId) -> Option<bool> {
        let (step, case) = self.case()?;
        Some(id == step || case.caps == Some(id) && self.casing.as_ref().is_some_and(|c| c.caps))
    }

    pub(super) fn open_case(&mut self, step: StepId) {
        self.state.warning = None;
        if !self.design.active().iter().any(|s| s.id == step && s.alive() && matches!(s.op, Op::Case { .. })) {
            self.state.warning = Some("This case is turned off, or comes after the point the timeline is rolled back to.".into());
            return;
        }
        let (camera, caps) = self.casing.as_ref().map_or((self.camera, true), |s| (s.camera, s.caps));
        self.state.mode = Mode::Select;
        self.cut = None;
        self.selection.clear();
        self.casing = Some(Casing { step, camera, caps, follow: true, next: vec![], put: None });
        self.fit();
    }

    pub(super) fn close_case(&mut self) {
        let step = self.case_step();
        if let Some(c) = self.casing.take() {
            self.camera = c.camera;
            self.drag = None;
            self.selection = self.shown.bodies.iter().map(|b| b.id).filter(|id| Some(id.0) == step).collect();
        }
    }

    /// Works on a case without opening it, or makes one. Says which one it is.
    pub(super) fn with_case(&mut self, step: Option<StepId>, work: impl FnOnce(&mut Self)) -> Option<StepId> {
        let mine = std::mem::replace(&mut self.casing, step.map(|step| Casing { step, camera: self.camera, caps: true, follow: false, next: vec![], put: None }));
        let (camera, mode, cut) = (self.camera, self.state.mode, self.cut.take());
        work(self);
        let made = self.case_step();
        self.casing = mine;
        (self.camera, self.state.mode, self.cut) = (camera, mode, cut);
        made
    }

    /// The case was rebuilt.
    pub(super) fn case_made(&mut self) {
        if self.casing.as_ref().is_some_and(|k| k.follow) && self.case().is_some() && self.drag.is_none() {
            self.fit();
        }
        if let Some(flat) = self.casing.as_mut().and_then(|c| c.put.take()) {
            self.place_caps(flat, false, &[]);
        }
        let next = self.casing.as_mut().map(|c| std::mem::take(&mut c.next));
        next.into_iter().flatten().for_each(|action| self.case_with(action, 0));
    }

    fn put_case(&mut self, gesture: u64, new: Case) {
        let Some(step) = self.case_step() else { return };
        self.state.warning = None;
        let put = |d: &mut Design| {
            if let Some(Op::Case { case }) = d.step_mut(step).map(|s| &mut s.op) {
                *case = new;
            }
        };
        if gesture != 0 && self.gesture == (gesture, self.rev) {
            put(&mut self.design);
            self.touch();
        } else {
            let before = self.rev;
            self.change(|d, _| put(d));
            if self.rev == before {
                return;
            }
        }
        self.gesture = (gesture, self.rev);
    }

    pub(super) fn edit_case(&mut self, gesture: u64, edit: impl FnOnce(&mut Case) -> Result<(), String>) {
        let Some(mut new) = self.case().map(|c| c.1.clone()) else { return };
        match edit(&mut new) {
            Ok(()) => self.put_case(gesture, new),
            Err(e) => self.state.warning = Some(e),
        }
    }

    fn new_case(&mut self, case: Case) {
        let place = self.plane;
        let mut made = 0;
        self.change(|d, s| {
            made = d.add(Op::Case { case }, vec![Out { place, ..Default::default() }]);
            s.clear();
        });
        self.open_case(made);
    }

    pub(super) fn case_with(&mut self, action: CaseEdit, gesture: u64) {
        use CaseEdit as E;
        if self.shown_rev != self.rev
            && matches!(action, E::DrawOutline | E::MakeCaps | E::PlaceCaps { .. })
            && let Some(c) = &mut self.casing
        {
            return c.next.push(action);
        }
        match action {
            E::Open { step } => self.open_case(step),
            E::Close => self.close_case(),
            E::Import { path, new } => match board::read(&path) {
                Ok(board) if board.outline.is_empty() && board.switches.is_empty() => {
                    self.state.warning = Some(format!("{} has neither an outline nor switches.", file_name(&path)));
                }
                Ok(board) => {
                    let open = board.outline.is_empty();
                    let name = file_name(&path);
                    let name = name.rsplit_once('.').map_or(name.as_str(), |n| n.0).to_string();
                    let fresh = Case::new(format!("Case for {name}"), board);
                    let told = open.then(|| "This file has no closed outline, so the case goes around the keys. You can draw the outline yourself.".to_string());
                    if new || self.case().is_none() {
                        self.new_case(fresh);
                        self.state.warning = told.or(self.state.warning.take());
                        return;
                    }
                    // The settings stay, and so does what was drawn for the outside.
                    // Which half it is says something about the board, not about the case.
                    let boards = |c: &Case| c.board.outline.iter().filter(|l| ekcad_core::planar::area(l) > 0.0).count();
                    self.edit_case(0, |c| {
                        let half = fresh.style.values.get("half").filter(|_| boards(c) != boards(&fresh)).cloned();
                        *c = Case { style: c.style.clone(), outline: c.outline, caps: c.caps, name: c.name.clone(), ..fresh };
                        half.map_or(Ok(()), |h| c.style.set("half", h))
                    });
                    self.casing.iter_mut().for_each(|c| c.follow = true);
                    self.state.warning = told.or(self.state.warning.take());
                }
                Err(e) => self.state.warning = Some(e),
            },
            E::Around { step } => {
                let Some(Op::Keys { keys }) = self.design.step(step).map(|s| &s.op) else { return };
                let mut case = Case::around(format!("Case for {}", keys.name), &keys.keys);
                case.caps = Some(step);
                self.new_case(case);
                self.casing.iter_mut().for_each(|c| c.put = Some(false));
            }
            E::Style { action } => {
                if let Some(step) = self.case_step() {
                    let was = self.is_apart();
                    self.set_object(step, action, gesture);
                    // Caps cannot stay on a case that is taken apart.
                    let apart = self.is_apart();
                    if apart != was {
                        self.casing.iter_mut().for_each(|c| c.put = Some(apart));
                    }
                }
            }
            E::Confirm => self.edit_case(gesture, |c| Ok(c.board.sure = true)),
            E::Switches { list, on, kind, hotswap } => self.edit_case(gesture, |c| {
                for s in c.board.switches.iter_mut().enumerate().filter(|(i, _)| list.contains(i)).map(|s| s.1) {
                    (s.on, s.kind, s.hotswap) = (on.unwrap_or(s.on), kind.unwrap_or(s.kind), hotswap.unwrap_or(s.hotswap));
                }
                Ok(())
            }),
            E::Thickness { value } => self.edit_case(gesture, |c| {
                if !(0.4..=5.0).contains(&value) {
                    return Err("A board is between 0.4 and 5 mm thick.".into());
                }
                c.board.thickness = value;
                Ok(())
            }),
            E::AddOpening { face, at } => self.edit_case(gesture, |c| {
                let id = c.number();
                let size = if face == Face::Side { DVec2::new(10.0, 5.0) } else { DVec2::splat(4.0) };
                let mut new = Opening { id, face, size, ..Default::default() };
                put_opening(c, &mut new, at)?;
                c.openings.push(new);
                Ok(())
            }),
            E::AddPost { at, hole } => self.edit_case(gesture, |c| {
                let id = c.number();
                c.posts.push(Post { id, at: place(at)?, hole: hole.clamp(0.0, 10.0) });
                Ok(())
            }),
            E::SetOpening { id, change } => self.edit_case(gesture, |c| {
                let Some(old) = c.openings.iter_mut().find(|o| o.id == id) else { return Ok(()) };
                let wrong = |_| "This opening cannot be set to that.".to_string();
                let mut all = serde_json::to_value(&*old).map_err(wrong)?;
                change.into_iter().filter(|(k, _)| k != "id").for_each(|(k, v)| all[k] = v);
                let mut new: Opening = serde_json::from_value(all).map_err(wrong)?;
                place(new.at)?;
                new.way = new.way.try_normalize().unwrap_or(old.way);
                let ok = |v: DVec2, low: f64| v.is_finite().then(|| v.clamp(DVec2::splat(low), DVec2::splat(80.0))).ok_or("Sizes have to be numbers.");
                (new.size, new.grip) = (ok(new.size, 0.5)?, ok(new.grip, 0.0)?);
                new.up = if new.up.is_finite() { new.up.clamp(-50.0, 50.0) } else { old.up };
                new.name = new.name.chars().filter(|c| !c.is_control()).take(40).collect();
                *old = new;
                Ok(())
            }),
            E::SetPost { id, at, hole } => self.edit_case(gesture, |c| {
                let at = place(at)?;
                c.posts.iter_mut().filter(|p| p.id == id).for_each(|p| (p.at, p.hole) = (at, hole.clamp(0.0, 10.0)));
                Ok(())
            }),
            E::Move { thing: Thing::Post(id), to } => self.edit_case(gesture, |c| {
                let at = place(to)?;
                c.posts.iter_mut().filter(|p| p.id == id).for_each(|p| p.at = at);
                Ok(())
            }),
            E::Move { thing: Thing::Opening(id), to } => self.edit_case(gesture, |c| {
                let Some(mut new) = c.openings.iter().find(|o| o.id == id).cloned() else { return Ok(()) };
                put_opening(c, &mut new, to)?;
                c.openings.iter_mut().filter(|o| o.id == id).for_each(|o| *o = new.clone());
                Ok(())
            }),
            E::Remove { thing } => self.edit_case(gesture, |c| {
                c.openings.retain(|o| thing != Thing::Opening(o.id));
                c.posts.retain(|p| thing != Thing::Post(p.id));
                Ok(())
            }),
            E::ResetOpenings => self.edit_case(gesture, |c| Ok(c.reset_openings())),
            E::ResetPosts => self.edit_case(gesture, |c| Ok(c.reset_posts())),
            E::Outline { sketch } => self.use_in_case(sketch, |c, id| c.outline = id),
            E::Caps { step } => self.use_in_case(step, |c, id| c.caps = id),
            E::DrawOutline => self.draw_outline(),
            E::MakeCaps => self.make_caps(),
            E::ShowCaps { on } => self.casing.iter_mut().for_each(|c| c.caps = on),
            E::PlaceCaps { flat } => self.place_caps(flat, true, &[]),
            E::Restore => {
                let Some(step) = self.case_step() else { return };
                self.change(|d, _| d.step_mut(step).iter_mut().for_each(|s| s.outs.iter_mut().for_each(|o| o.removed = false)));
            }
        }
    }

    /// Lets the case use another step, which then has to come before it.
    fn use_in_case(&mut self, other: Option<StepId>, put: impl FnOnce(&mut Case, Option<StepId>)) {
        let Some(step) = self.case_step() else { return };
        self.state.warning = None;
        let mut new = self.design.clone();
        if other.is_some_and(|id| !new.bring_before(id, step)) {
            self.state.warning = Some("This cannot be used here, because it is made from something that comes after the case.".into());
            return;
        }
        if let Some(Op::Case { case }) = new.step_mut(step).map(|s| &mut s.op) {
            put(case, other);
        }
        self.change(|d, _| *d = new);
    }

    fn draw_outline(&mut self) {
        let Some((step, case)) = self.case() else { return };
        if case.board.outline.iter().filter(|l| ekcad_core::planar::area(l) > 0.0).count() > 1 {
            self.state.warning = Some("Two boards cannot share one outline of your own.".into());
            return;
        }
        let square = self.shown.cases.get(&step).map(|f| f.square.clone()).unwrap_or_default();
        let Some(line) = square.first().filter(|l| l.len() > 2) else {
            self.state.warning = Some("The case has to work once before its outline can be drawn.".into());
            return;
        };
        let mut sketch = Sketch::default();
        let points: Vec<_> = line.iter().map(|p| sketch.point((*p * 1000.0).round() / 1000.0)).collect();
        for (i, p) in points.iter().enumerate() {
            sketch.line(*p, points[(i + 1) % points.len()]);
        }
        let place = self.design.step(step).and_then(|s| s.outs.first()).map_or(self.plane, |o| o.place);
        let mut made = 0;
        self.change(|d, _| {
            made = d.add(Op::Sketch { name: "Outline of the case".into(), hidden: true, on: On::Plane(place), sketch }, vec![]);
            d.bring_before(made, step);
            if let Some(Op::Case { case }) = d.step_mut(step).map(|s| &mut s.op) {
                case.outline = Some(made);
            }
        });
        self.close_case();
        self.edit_sketch(made);
    }

    fn make_caps(&mut self) {
        let Some((step, case)) = self.case() else { return };
        let keys = match case.board.keys() {
            Ok(k) => k,
            Err(e) => return self.state.warning = Some(e),
        };
        let mut set = KeySet { name: format!("Caps for {}", if case.board.name.is_empty() { "the board" } else { &case.board.name }), ..Default::default() };
        let choc = case.board.switches.iter().filter(|s| s.on && s.kind == SwitchKind::Choc).count() * 2 > case.board.switches.len();
        if choc && let Some(low) = set.style.maker().and_then(|m| m.presets.iter().find(|p| p.values.get("stem") == Some(&"choc".into()))) {
            set.style.apply(&low.values);
        }
        set.add(keys);
        let place = if self.is_apart() { self.flat_place(&set) } else { self.cap_place(&set) }.unwrap_or(self.plane);
        self.change(|d, _| {
            let id = d.add(Op::Keys { keys: set }, vec![Out { place, ..Default::default() }]);
            d.bring_before(id, step);
            if let Some(Op::Case { case }) = d.step_mut(step).map(|s| &mut s.op) {
                case.caps = Some(id);
            }
        });
    }

    /// Where a set stands when its caps are on the switches of the open case.
    pub(super) fn cap_place(&self, keys: &KeySet) -> Option<Placement> {
        let (step, case) = self.case()?;
        let facts = self.shown.cases.get(&step)?;
        let values = keys.style.formulas().into_iter().map(|f| evaluate(f, &self.design.parameters)).collect::<Result<Vec<_>, _>>().ok()?;
        let rims = rims(keys, &values).ok()?;
        let up = rims.first()?.rim;
        let own = self.design.step(step)?.outs.first()?.place;
        Some(own.then(&facts.stand).then(&Placement::at(onto_switches(case, &rims).extend(facts.cap - up))))
    }

    /// Where a set lies flat in front of the open case.
    pub(super) fn flat_place(&self, keys: &KeySet) -> Option<Placement> {
        let (step, _) = self.case()?;
        let front = self.shown.cases.get(&step)?.outer.iter().flatten().map(|p| p.y).fold(f64::MAX, f64::min);
        let values = keys.style.formulas().into_iter().map(|f| evaluate(f, &self.design.parameters)).collect::<Result<Vec<_>, _>>().ok()?;
        let back = rims(keys, &values).ok()?.iter().flat_map(|c| c.shape.iter().flatten().map(|p| p.y)).fold(f64::MIN, f64::max);
        let own = self.design.step(step)?.outs.first()?.place;
        (front < f64::MAX && back > f64::MIN).then(|| own.then(&Placement::at(glam::DVec3::Y * (front - 10.0 - back))))
    }

    pub(super) fn is_apart(&self) -> bool {
        self.case().is_some_and(|c| c.1.style.values.get("show") == Some(&"apart".into()))
    }

    /// By itself this is a step for undo. Otherwise it belongs to the last one.
    /// `away` are the numbers of caps that stay where they are.
    pub(super) fn place_caps(&mut self, flat: bool, alone: bool, away: &[usize]) {
        let Some((step, Some(caps))) = self.case().map(|c| (c.0, c.1.caps)) else { return };
        // Caps can only be on a case that is put together. Where it stands is
        // known once it was rebuilt.
        if !flat && self.is_apart() {
            self.change(|d, _| {
                if let Some(Op::Case { case }) = d.step_mut(step).map(|s| &mut s.op) {
                    let _ = case.style.set("show", "together".into());
                }
            });
            return self.casing.iter_mut().for_each(|c| (c.caps, c.put) = (true, Some(false)));
        }
        let Some(Op::Keys { keys }) = self.design.step(caps).map(|s| &s.op) else { return };
        let Some(place) = (if flat { self.flat_place(keys) } else { self.cap_place(keys) }) else {
            if alone {
                self.state.warning = Some("The case and the caps both have to work before they can be put together.".into());
            }
            return;
        };
        let picked = |i: usize| !away.contains(&i);
        let put = |d: &mut Design| d.step_mut(caps).iter_mut().for_each(|s| s.outs.iter_mut().enumerate().filter(|o| picked(o.0)).for_each(|o| o.1.place = place));
        if alone {
            self.change(|d, _| put(d));
            self.casing.iter_mut().for_each(|c| c.caps = true);
        } else if self.design.step(caps).is_some_and(|s| s.outs.iter().enumerate().any(|(i, o)| picked(i) && o.place != place)) {
            put(&mut self.design);
            self.touch();
        }
    }

    pub(super) fn case_state(&self) -> Option<CaseState> {
        let (step, c) = self.case()?;
        Some(CaseState {
            step,
            name: c.name.clone(),
            board: c.board.outline.clone(),
            board_name: c.board.name.clone(),
            thickness: c.board.thickness,
            sure: c.board.sure,
            holes: c.board.holes.clone(),
            switches: c.board.switches.clone(),
            parts: c.board.parts.clone(),
            openings: c.openings.clone(),
            posts: c.posts.clone(),
            outline: c.outline,
            caps: c.caps,
            show_caps: self.casing.as_ref().is_some_and(|c| c.caps),
            style: self.object_state(step, &c.style),
            facts: self.shown.cases.get(&step).cloned().unwrap_or_default(),
            removed: self.design.step(step).is_some_and(|s| s.outs.iter().any(|o| o.removed)),
        })
    }
}

fn place(at: DVec2) -> Result<DVec2, String> {
    if at.is_finite() && at.abs().max_element() < 1000.0 { Ok(at) } else { Err("This place does not exist.".into()) }
}

/// In a side it goes to the nearest edge of the board, and looks out from there.
fn put_opening(c: &Case, o: &mut Opening, to: DVec2) -> Result<(), String> {
    o.at = place(to)?;
    if o.face == Face::Side
        && let Some((at, way)) = nearest(to, &c.board.outline.iter().filter(|l| ekcad_core::planar::area(l) > 0.0).cloned().collect())
    {
        (o.at, o.way) = (at, way);
    }
    Ok(())
}
