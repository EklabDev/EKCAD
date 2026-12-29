//! Turning the view to a side, and what a right-click is on.
use super::*;
use std::f32::consts::TAU;
use std::sync::atomic::{AtomicU64, Ordering};

/// Where the view looks from: yaw and pitch. The interface reads it while the
/// view turns, without a whole new state each time.
#[derive(Clone, Default, Debug)]
pub struct Facing(Arc<AtomicU64>);

impl Facing {
    pub fn get(&self) -> [f32; 2] {
        let v = self.0.load(Ordering::Relaxed);
        [f32::from_bits((v >> 32) as u32), f32::from_bits(v as u32)]
    }
    pub(super) fn set(&self, c: &Camera) {
        self.0.store((c.yaw.to_bits() as u64) << 32 | c.pitch.to_bits() as u64, Ordering::Relaxed);
    }
}
impl PartialEq for Facing {
    fn eq(&self, o: &Self) -> bool {
        Arc::ptr_eq(&self.0, &o.0)
    }
}

/// The view on its way to another side.
pub(super) struct Turning {
    from: Camera,
    to: Camera,
    start: Instant,
    /// Where it was last. If something else moves the view, that wins.
    last: Camera,
}
const TURN_TIME: f32 = 0.28;

impl Engine {
    pub(super) fn turn_to(&mut self, yaw: f32, pitch: f32) {
        if !yaw.is_finite() || !pitch.is_finite() {
            return;
        }
        let from = self.camera;
        // The short way around.
        let by = (yaw - from.yaw + TAU / 2.0).rem_euclid(TAU) - TAU / 2.0;
        let to = Camera { yaw: from.yaw + by, pitch: pitch.clamp(-TAU / 4.0, TAU / 4.0), ..from };
        self.go_to(to);
    }

    /// Fits the view after something was rebuilt. A turn that is on its way still gets
    /// to the side that was asked for.
    pub(super) fn fit_again(&mut self) {
        let Some(t) = self.turning.take() else { return self.fit() };
        let now = std::mem::replace(&mut self.camera, t.to);
        self.fit();
        let to = std::mem::replace(&mut self.camera, now);
        self.go_to(to);
    }

    pub(super) fn go_to(&mut self, to: Camera) {
        self.turning = Some(Turning { from: self.camera, to, start: Instant::now(), last: self.camera });
    }

    /// Moves the view along.
    pub(super) fn keep_turning(&mut self) {
        // Modes bring their own view back, but these count for all of them.
        let shift = -(self.cover / self.view_size().x.max(1.0)).min(0.7);
        // Marks on a picture only fit without perspective.
        let flat = !self.state.perspective || self.is_matching();
        for c in std::iter::once(&mut self.camera).chain(self.turning.as_mut().map(|t| &mut t.last)) {
            (c.flat, c.shift) = (flat, shift);
        }
        self.turning = self.turning.take().filter(|t| t.last == self.camera);
        if let Some(t) = &mut self.turning {
            let k = (t.start.elapsed().as_secs_f32() / TURN_TIME).min(1.0);
            let s = k * k * (3.0 - 2.0 * k);
            let mix = |a: f32, b: f32| a + (b - a) * s;
            self.camera = Camera {
                target: t.from.target.lerp(t.to.target, s),
                distance: mix(t.from.distance, t.to.distance),
                yaw: mix(t.from.yaw, t.to.yaw),
                pitch: mix(t.from.pitch, t.to.pitch),
                ..self.camera
            };
            t.last = self.camera;
            if k >= 1.0 {
                self.turning = None;
            }
        }
        self.state.look.set(&self.camera);
    }

    /// A right-click: picks what is under the pointer, unless it is picked
    /// already, and tells the interface to open a menu there.
    pub(super) fn open_menu(&mut self, at: Vec2) {
        self.pointer = at;
        if self.sketching.is_some() {
            self.pick_drawn(at);
        } else if self.live.is_some() {
        } else if self.signing.is_some() {
            self.menu_sign(at);
        } else if self.moving.is_some() {
            self.menu_mechanism(at);
        } else if self.tracking.is_some() {
            self.menu_track(at);
        } else if self.keying.is_some() {
            self.menu_keys(at);
        } else if self.blocking.is_some() {
            self.menu_blocks(at);
        } else if self.casing.is_some() || self.heading.is_some() || self.mapping.is_some() || self.molecules.is_some() || self.lighting.is_some() || self.scripting.is_some() {
        } else if !self.shaping() {
            match self.pick(at) {
                Some((id, ..)) if self.selection.contains(&id) => {}
                Some((id, ..)) => self.selection = vec![id],
                None => self.selection.clear(),
            }
        }
        let count = self.state.menu.map_or(0, |m| m.count) + 1;
        self.state.menu = Some(Menu { at: at.to_array(), count });
    }
}

/// Where a menu belongs, in points of the view. The count tells one from the next.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Menu {
    pub at: [f32; 2],
    pub count: u32,
}
