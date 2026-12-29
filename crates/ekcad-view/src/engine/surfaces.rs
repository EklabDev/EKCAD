//! Flat faces on meshes and sculpts, made where the pointer is.

use super::sketching::Ink;
use super::*;
use ekcad_core::patch::{Mark, Patch, UNEVEN};

/// What counts as flat, in millimetres, whatever the scale of a body is.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rough {
    /// How far points may be from the plane.
    pub uneven: f64,
    /// Only this far around the pointer.
    pub reach: Option<f64>,
}

impl Default for Rough {
    fn default() -> Self {
        Self { uneven: UNEVEN, reach: None }
    }
}

/// The face under the pointer, to read.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Surface {
    pub area: f64,
    pub triangles: usize,
    pub uneven: f64,
}

pub(super) struct Spread {
    pub body: BodyId,
    pub face: FaceRef,
    pub patch: Arc<Patch>,
    rough: Rough,
    part: Arc<Part>,
}

impl Engine {
    pub(super) fn set_rough(&mut self, new: Rough) {
        let fits = |v: f64, most: f64| v.is_finite() && (0.001..=most).contains(&v);
        if fits(new.uneven, 1.0) && new.reach.is_none_or(|r| fits(r, 1000.0)) {
            self.state.rough = new;
            self.spread = None;
        }
    }

    /// Makes the face under the pointer, if a body without faces is there.
    pub(super) fn find_spread(&mut self, at: Vec2) {
        let found = self.pick_tri(at).and_then(|(id, tri, point)| {
            let i = self.item(id).filter(|i| !i.part.is_solid())?;
            Some((id, tri, point, i.part.clone(), i.place))
        });
        let Some((body, tri, point, part, place)) = found else {
            self.spread = None;
            return;
        };
        let mut rough = self.state.rough;
        // That is for placing things. To inspect it, all of a face counts.
        if self.state.mode == Mode::Measure && self.sketching.is_none() && self.open.is_none() {
            rough.reach = None;
        }
        // As long as the pointer stays on it, a face stays the same.
        let same = |s: &Spread| s.body == body && s.rough == rough && rough.reach.is_none() && Arc::ptr_eq(&s.part, &part) && s.patch.tris.binary_search(&tri).is_ok();
        if self.spread.as_ref().is_some_and(same) {
            return;
        }
        let at = place.inverse().point(point).as_vec3();
        let mark = Mark::new(&part, at, rough.uneven / place.scale, rough.reach.map(|r| r / place.scale));
        self.spread = part.patch_at(tri, &mark).map(|patch| Spread { body, face: FaceRef::made(mark, &patch), patch, rough, part });
    }

    pub(super) fn surface(&self) -> Option<Surface> {
        let s = self.spread.as_ref()?;
        let k = self.item(s.body)?.place.scale;
        Some(Surface { area: s.patch.area * k * k, triangles: s.patch.tris.len(), uneven: s.patch.off * k })
    }

    /// Whether there is a body on which such a face can be made.
    pub(super) fn has_meshes(&self) -> bool {
        self.items.iter().any(|i| !i.part.is_solid() && self.is_drawn(i))
    }

    /// The normal of that face in the scene, and where a step on it is.
    pub(super) fn spread_on(&self) -> Option<(DVec3, On)> {
        let s = self.spread.as_ref()?;
        let i = self.item(s.body)?;
        let normal = i.place.rot * s.patch.normal;
        let right = i.place.rot.inverse() * level(normal);
        let last = plane_on(&i.part, &s.face, right, &i.place)?;
        Some((normal, On::Face { body: s.body, face: s.face.clone(), right, last }))
    }

    pub(super) fn draw_spread(&self, f: &mut Frame) {
        let Some(s) = &self.spread else { return };
        let Some(i) = self.item(s.body) else { return };
        let k = i.place.scale;
        // Above the highest point, so that an uneven surface does not hide it.
        let up = s.patch.normal * (s.patch.off + 0.03 / k);
        let at = |p: Vec3| i.place.point(p.as_dvec3() + up).as_vec3();
        for t in &s.patch.cover {
            f.sheets.extend(t.map(|p| GpuVertex { position: at(p), normal: Vec3::Z, color: [255, 150, 60, 110] }));
        }
        let size = self.view_size();
        let mut ink = Ink { camera: &self.camera, size, plane: Placement::default(), out: &mut f.marks };
        for r in &s.patch.rims {
            r.points.windows(2).for_each(|w| ink.stroke(at(w[0]), at(w[1]), 1.5, ORANGE));
        }
    }
}
