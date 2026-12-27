//! The head that is open: its settings, the shelf of ready shapes, and what of
//! it is drawn.

use super::objects::ObjectEdit;
use super::*;
use super::liking::{LikeState, Liking};
use ekcad_core::heads::{Facts, Head, SHELF, has};

pub(super) struct Heading {
    step: StepId,
    pub camera: Camera,
    pub follow: bool,
    pub liking: Liking,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum HeadEdit {
    /// Without a step it makes a new head.
    Open { step: Option<StepId> },
    Close,
    Style { action: ObjectEdit },
    /// Something from the shelf.
    Pick { group: String, name: String },
    Rename { name: String },
    /// Looks at the head from this side, wherever it faces itself.
    Look { yaw: f32 },
    /// Sculpts the outer skin of one piece, and comes back here afterwards.
    Sculpt { slot: u8, triangles: usize },
    /// Pieces that were deleted come back.
    Restore,
    /// A picture to make it like, from the front or from the side.
    Picture { side: bool, path: PathBuf },
    NoPicture { side: bool },
    PictureLook { side: bool, opacity: Option<f64>, flipped: Option<bool> },
    /// Puts marks on the picture of one side, or stops that.
    Match { side: Option<bool> },
    /// Takes one mark off the picture, or all of them.
    Unmark { side: bool, mark: Option<usize> },
    /// Uses what was suggested, or goes back to how it was.
    Suggested { accept: bool },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeadState {
    pub step: StepId,
    pub name: String,
    pub style: ObjectState,
    pub facts: Arc<Facts>,
    /// Which of the shelf it has now, as the group and the name.
    pub picked: Vec<(&'static str, &'static str)>,
    pub removed: bool,
    /// The pieces with a skin to sculpt, and whether that was done.
    pub skins: Vec<(u8, String, bool)>,
    pub like: Option<LikeState>,
}

impl Engine {
    pub(super) fn head(&self) -> Option<(StepId, &Head)> {
        let step = self.heading.as_ref()?.step;
        let step = self.design.active().iter().find(|s| s.id == step && s.alive())?;
        if let Op::Head { head } = &step.op { Some((step.id, head)) } else { None }
    }
    pub(super) fn head_step(&self) -> Option<StepId> {
        self.head().map(|h| h.0)
    }

    pub(super) fn new_head(&mut self) -> StepId {
        let place = self.plane;
        let mut made = 0;
        self.change(|d, s| {
            made = d.add(Op::Head { head: Head::default() }, vec![Out { place, ..Default::default() }]);
            d.fit_copies();
            s.clear();
        });
        made
    }

    pub(super) fn open_head(&mut self, step: Option<StepId>) {
        self.state.warning = None;
        self.leave_liking();
        let step = step.unwrap_or_else(|| self.new_head());
        if !self.design.active().iter().any(|s| s.id == step && s.alive() && matches!(s.op, Op::Head { .. })) {
            self.state.warning = Some("This head is turned off, or comes after the point the timeline is rolled back to.".into());
            return;
        }
        let camera = self.heading.as_ref().map_or(self.camera, |h| h.camera);
        self.state.mode = Mode::Select;
        self.cut = None;
        self.selection.clear();
        self.heading = Some(Heading { step, camera, follow: true, liking: Liking::default() });
        self.fit();
    }

    pub(super) fn close_head(&mut self) {
        self.leave_liking();
        let step = self.head_step();
        if let Some(h) = self.heading.take() {
            self.camera = h.camera;
            self.drag = None;
            self.selection = self.shown.bodies.iter().map(|b| b.id).filter(|id| Some(id.0) == step).collect();
        }
    }

    /// The head was rebuilt.
    pub(super) fn head_made(&mut self) {
        if self.heading.as_ref().is_some_and(|h| h.follow) && self.head().is_some() && self.drag.is_none() {
            self.fit_again();
        }
    }

    pub(super) fn head_with(&mut self, action: HeadEdit, gesture: u64) {
        use HeadEdit as E;
        if let E::Open { step } = action {
            return self.open_head(step);
        }
        let Some(step) = self.head_step() else { return self.close_head() };
        match action {
            E::Open { .. } => {}
            E::Close => self.close_head(),
            E::Style { action } => self.set_object(step, action, gesture),
            E::Pick { group, name } => {
                let Some(ready) = SHELF.iter().find(|r| r.group == group && r.name == name) else { return };
                let Some(mut style) = self.head().map(|h| h.1.style.clone()) else { return };
                style.apply(&ready.values);
                self.put_object(step, style, None, None, 0);
            }
            E::Rename { name } => {
                let name: String = name.trim().chars().filter(|c| !c.is_control()).take(40).collect();
                if !name.is_empty() {
                    self.change(|d, _| {
                        if let Some(Op::Head { head }) = d.step_mut(step).map(|s| &mut s.op) {
                            head.name = name;
                        }
                    });
                }
            }
            E::Look { yaw } => {
                self.match_side(None);
                self.look_at_head(yaw as f64);
            }
            E::Picture { side, path } => self.put_sheet(side, &path),
            E::NoPicture { side } => self.drop_sheet(side),
            E::PictureLook { side, opacity, flipped } => self.change_sheet(side, gesture, |s| {
                opacity.iter().filter(|o| o.is_finite()).for_each(|o| s.opacity = o.clamp(0.05, 1.0));
                if let Some(f) = flipped {
                    s.flipped = f;
                }
            }),
            E::Match { side } => self.match_side(side),
            E::Unmark { side, mark } => self.mark_with(side, |s| s.marks.iter_mut().enumerate().filter(|(i, _)| mark.is_none_or(|m| m == *i)).for_each(|m| *m.1 = None)),
            E::Suggested { accept } => self.answer_suggestion(accept),
            E::Sculpt { slot, triangles } => {
                let raw = BodyId(step, slot);
                let (before, now) = (self.heading.as_ref().map(|h| h.camera.clone()), self.camera.clone());
                self.close_head();
                self.camera = now;
                self.selection = vec![self.sculpt_of(raw).unwrap_or(raw)];
                self.start_sculpt(triangles);
                if self.live.is_none() && self.sculpt_next.is_none() {
                    // It is locked or part of something else, and the message says so.
                    let why = self.state.warning.take();
                    self.open_head(Some(step));
                    self.state.warning = why;
                    if let (Some(h), Some(c)) = (&mut self.heading, before) {
                        h.camera = c;
                    }
                } else {
                    self.after_sculpt = before.map(|c| (step, c));
                }
            }
            E::Restore => self.change(|d, _| d.step_mut(step).iter_mut().for_each(|s| s.outs.iter_mut().for_each(|o| o.removed = false))),
        }
    }

    /// Turns the view to a side of the head, wherever it faces itself.
    pub(super) fn look_at_head(&mut self, yaw: f64) {
        let Some(step) = self.head_step() else { return };
        let Some(front) = self.items.iter().find(|i| i.id.0 == step && i.id.1 < 16) else { return };
        let way = front.place.rot * DVec3::new(yaw.cos(), yaw.sin(), 0.0);
        // From right above, any way around is as good.
        let around = if way.truncate().length() < 1e-6 { yaw } else { way.y.atan2(way.x) };
        self.turn_to(around as f32, way.z.clamp(-1.0, 1.0).asin() as f32);
    }
    /// The sculpt made from a body.
    fn sculpt_of(&self, id: BodyId) -> Option<BodyId> {
        self.design.active().iter().find(|s| s.alive() && matches!(s.op, Op::Sculpt { input, .. } if input == id)).map(|s| BodyId(s.id, 0))
    }
    /// When half of a head that was sculpted is cut into pieces later, the
    /// sculpting goes on over all of them. It belongs to the change that cut it.
    pub(super) fn tick_sculpts(&mut self) {
        let busy = self.drag.is_some() || self.holding || self.live.is_some() || self.sculpt_next.is_some() || self.open.is_some() || self.is_halfway();
        if busy || self.shown_rev != self.rev || self.sculpts_rev == self.rev {
            return;
        }
        self.sculpts_rev = self.rev;
        let is_half = |id: &BodyId| id.1 < 32;
        // The first sculpt of each half, in the order of the pieces.
        let sculpted = |d: &Design, piece: BodyId| {
            let of = |s: &ekcad_core::design::Step| matches!(s.op, Op::Sculpt { input, .. } if input.0 == piece.0 && input.1 / 16 == piece.1 / 16 && input != piece);
            d.active().iter().filter(|s| s.alive() && s.layer.is_some() && of(s)).min_by_key(|s| s.inputs()[0].1).cloned()
        };
        let heads: Vec<StepId> = self.design.active().iter().filter(|s| s.alive() && matches!(s.op, Op::Head { .. }) && !self.shown.problems.contains_key(&s.id)).map(|s| s.id).collect();
        let now = heads.iter().map(|h| (*h, self.shown.bodies.iter().filter(|b| b.id.0 == *h && is_half(&b.id)).map(|b| b.id.1).collect())).collect();
        let before: HashMap<StepId, Vec<u8>> = std::mem::replace(&mut self.pieces, now);
        // Who took the sculpting off a piece that was there wants it that way.
        let is_new = |id: &BodyId| before.get(&id.0).is_some_and(|had| !had.contains(&id.1));
        let mut add = vec![];
        for b in self.shown.bodies.iter().filter(|b| heads.contains(&b.id.0) && is_half(&b.id) && !b.used && is_new(&b.id)) {
            let Some(from) = sculpted(&self.design, b.id) else { continue };
            let layer = &from.layer.as_ref().unwrap().0;
            // Only what was part of the piece that was sculpted.
            let all = Aabb::of(layer.rest.iter().copied());
            let own = b.part.bounds;
            let share = (own.max.min(all.max) - own.min.max(all.min)).max(Vec3::ZERO) / own.size().max(Vec3::splat(1e-3));
            if share.min_element() > 0.8 {
                add.push((b.id, from));
            }
        }
        // Pieces that are no longer there, while the same sculpting goes on elsewhere.
        let gone: Vec<StepId> = self.design.active().iter().filter(|s| s.alive()).filter_map(|s| {
            let Op::Sculpt { input, .. } = s.op else { return None };
            let lost = heads.contains(&input.0) && is_half(&input) && self.shown.body(input).is_none() && self.design.out(input).is_some_and(|o| !o.removed);
            let other = sculpted(&self.design, input).filter(|_| lost)?;
            let same = |a: &ekcad_core::mesh::SculptMesh, b: &ekcad_core::mesh::SculptMesh| std::ptr::eq(a, b) || (&a.positions, &a.rest, &a.colors) == (&b.positions, &b.rest, &b.colors);
            same(&s.layer.as_ref()?.0, &other.layer.as_ref()?.0).then_some(s.id)
        }).filter(|id| self.design.user_of(BodyId(*id, 0)).is_none()).collect();
        if add.is_empty() && gone.is_empty() {
            return;
        }
        for (piece, from) in add {
            let mut op = from.op.clone();
            if let Op::Sculpt { input, paused, .. } = &mut op {
                (*input, *paused) = (piece, false);
            }
            let step = self.design.add(op, from.outs.clone());
            if let Some(s) = self.design.step_mut(step) {
                s.layer = from.layer.clone();
            }
        }
        gone.into_iter().for_each(|id| self.design.remove_step(id));
        // The slider that is being dragged goes on with the same change.
        let same = self.gesture.1 == self.rev;
        self.touch();
        self.sculpts_rev = self.rev;
        if same {
            self.gesture.1 = self.rev;
        }
    }

    /// Whether a body is part of a head as it looks now, with its sculpting.
    pub(super) fn of_head(&self, step: StepId, id: BodyId) -> bool {
        if id.0 == step {
            return self.sculpt_of(id).is_none();
        }
        matches!(self.design.step(id.0).map(|s| &s.op), Some(Op::Sculpt { input, .. }) if input.0 == step)
    }

    pub(super) fn head_state(&self) -> Option<HeadState> {
        let (step, h) = self.head()?;
        Some(HeadState {
            step,
            name: h.name.clone(),
            style: self.object_state(step, &h.style),
            like: self.like_state(),
            facts: self.shown.heads.get(&step).cloned().unwrap_or_default(),
            picked: SHELF.iter().filter(|r| has(&h.style, r)).map(|r| (r.group, r.name)).collect(),
            removed: self.design.step(step).is_some_and(|s| s.outs.iter().any(|o| o.removed)),
            skins: self.shown.bodies.iter().filter(|b| b.id.0 == step && b.part.keep.is_some() && self.design.out(b.id).is_some_and(|o| !o.removed))
                .map(|b| (b.id.1, crate::worker::body_name(&self.design, b.id), self.sculpt_of(b.id).is_some())).collect(),
        })
    }
}
