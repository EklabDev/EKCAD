//! The head that is open: its settings, the shelf of ready shapes, and what of
//! it is drawn.

use super::objects::ObjectEdit;
use super::*;
use ekcad_core::heads::{Facts, Head, SHELF, has};

pub(super) struct Heading {
    step: StepId,
    pub camera: Camera,
    pub follow: bool,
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
    /// Pieces that were deleted come back.
    Restore,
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
}

impl Engine {
    fn head(&self) -> Option<(StepId, &Head)> {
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
        let step = step.unwrap_or_else(|| self.new_head());
        if !self.design.active().iter().any(|s| s.id == step && s.alive() && matches!(s.op, Op::Head { .. })) {
            self.state.warning = Some("This head is turned off, or comes after the point the timeline is rolled back to.".into());
            return;
        }
        let camera = self.heading.as_ref().map_or(self.camera, |h| h.camera);
        self.state.mode = Mode::Select;
        self.cut = None;
        self.selection.clear();
        self.heading = Some(Heading { step, camera, follow: true });
        self.fit();
    }

    pub(super) fn close_head(&mut self) {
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
                let Some(front) = self.items.iter().find(|i| i.id.0 == step && i.id.1 < 16) else { return };
                let way = front.place.rot * glam::DVec3::new((yaw as f64).cos(), (yaw as f64).sin(), 0.0);
                // From right above, any way around is as good.
                let around = if way.truncate().length() < 1e-6 { yaw as f64 } else { way.y.atan2(way.x) };
                self.turn_to(around as f32, way.z.clamp(-1.0, 1.0).asin() as f32);
            }
            E::Restore => self.change(|d, _| d.step_mut(step).iter_mut().for_each(|s| s.outs.iter_mut().for_each(|o| o.removed = false))),
        }
    }

    pub(super) fn head_state(&self) -> Option<HeadState> {
        let (step, h) = self.head()?;
        Some(HeadState {
            step,
            name: h.name.clone(),
            style: self.object_state(step, &h.style),
            facts: self.shown.heads.get(&step).cloned().unwrap_or_default(),
            picked: SHELF.iter().filter(|r| has(&h.style, r)).map(|r| (r.group, r.name)).collect(),
            removed: self.design.step(step).is_some_and(|s| s.outs.iter().any(|o| o.removed)),
        })
    }
}
