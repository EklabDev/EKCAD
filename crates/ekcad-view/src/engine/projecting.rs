//! The tool that brings edges of bodies into the open sketch.

use super::features::Aim;
use super::sketching::{HOT, Ink, Pen};
use super::*;
use ekcad_core::geom::EdgeRef;
use ekcad_core::patch::Patch;
use ekcad_core::project::{Cast, Source, cast};

/// More edges than this at once would make every later change slow.
const MOST: usize = 500;

/// What a click would bring in.
#[derive(Clone)]
pub(super) struct Aimed {
    key: Key,
    pub part: Arc<Part>,
    pub place: Placement,
    /// From the body to the plane.
    pub to: Placement,
    pub sources: Vec<Source>,
    pub casts: Vec<Cast>,
    pub too_many: bool,
}

#[derive(Clone)]
enum Key {
    One(Aim),
    /// A face made on a mesh, or one of its sides.
    Made(Arc<Patch>, Option<usize>),
}
impl Key {
    fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::One(a), Self::One(b)) => a == b,
            (Self::Made(a, i), Self::Made(b, j)) => Arc::ptr_eq(a, b) && i == j,
            _ => false,
        }
    }
}

impl Engine {
    /// Finds the edge or face under the pointer, on a body from an earlier step.
    pub(super) fn find_aim(&mut self, at: Vec2) {
        let Some((step, plane)) = self.sketching.as_ref().map(|s| (s.step, s.plane)) else { return };
        let mesh = self.pick_tri(at).and_then(|h| self.item(h.0)).filter(|i| !i.part.is_solid() && self.came_before(i, step, None)).is_some();
        let edge = self.edge_at(at);
        if mesh && edge.is_none() {
            self.find_spread(at);
        } else {
            self.spread = None;
        }
        let found = match (&self.spread, edge.or_else(|| self.face_at(at).filter(|_| !mesh))) {
            (Some(s), _) => Some((s.body, Key::Made(s.patch.clone(), self.side_at(at)))),
            (None, Some(aim @ (Aim::Edge(id, _) | Aim::Face(id, _)))) => Some((id, Key::One(aim))),
            _ => None,
        };
        let aim = found.and_then(|(id, key)| {
            let i = self.item(id)?;
            let to = plane.inverse().then(&i.place);
            let old = self.sketching.as_ref()?.aim.as_ref();
            if let Some(old) = old.filter(|o| o.key.is(&key) && Arc::ptr_eq(&o.part, &i.part) && o.to == to) {
                return Some(old.clone());
            }
            let rims = match &key {
                Key::One(Aim::Edge(_, n)) => vec![(EdgeRef::new(&i.part.edges, *n), i.part.edges[*n as usize].clone())],
                Key::One(Aim::Face(_, n)) => i.part.rims(&FaceRef::new(&i.part.faces, *n)),
                Key::Made(patch, side) => {
                    let all = i.part.rims_of(&self.spread.as_ref()?.face, patch);
                    match side {
                        Some(n) => vec![all.get(*n)?.clone()],
                        None => all,
                    }
                }
                _ => vec![],
            };
            let too_many = rims.len() > MOST;
            let sources: Vec<Source> = rims.into_iter().take(MOST).map(|(edge, rim)| Source { body: id, edge, rim }).collect();
            let casts = sources.iter().filter_map(|s| cast(&s.rim.points, &to)).collect();
            Some(Aimed { key, part: i.part.clone(), place: i.place, to, sources, casts, too_many })
        });
        if let Some(s) = &mut self.sketching {
            s.aim = aim;
        }
    }

    /// The side of the face made on a mesh that the pointer is close to.
    fn side_at(&self, at: Vec2) -> Option<usize> {
        let s = self.spread.as_ref()?;
        let place = self.item(s.body)?.place;
        let size = self.view_size();
        let gap = |r: &ekcad_core::geom::Rim| {
            let flat: Vec<Option<Vec2>> = r.points.iter().map(|p| self.camera.project(place.point(p.as_dvec3()).as_vec3(), size)).collect();
            let one = |w: &[Option<Vec2>]| {
                let (a, b) = (w[0]?, w[1]?);
                let t = ((at - a).dot(b - a) / (b - a).length_squared().max(1e-6)).clamp(0.0, 1.0);
                Some(at.distance(a.lerp(b, t)))
            };
            flat.windows(2).filter_map(one).fold(f32::MAX, f32::min)
        };
        let near = s.patch.rims.iter().enumerate().map(|(i, r)| (gap(r), i)).min_by(|a, b| a.0.total_cmp(&b.0))?;
        (near.0 < 8.0).then_some(near.1)
    }

    /// The edges on the body, where they go, and how the two belong together.
    pub(super) fn draw_aim(&self, f: &mut Frame) {
        let Some(s) = self.sketching.as_ref().filter(|s| s.tool == Pen::Project) else { return };
        let Some(aim) = &s.aim else { return };
        let size = self.view_size();
        let mut ink = Ink { camera: &self.camera, size, plane: s.plane, out: &mut f.marks };
        for from in &aim.sources {
            let line: Vec<Vec3> = from.rim.points.iter().map(|p| aim.place.point(p.as_dvec3()).as_vec3()).collect();
            ink.path(&line, 2.8, HOT);
            if let (true, [first, .., last]) = (aim.sources.len() <= 40, &line[..]) {
                let foot = |p: Vec3| {
                    let q = s.plane.inverse().point(p.as_dvec3());
                    s.plane.point(DVec3::new(q.x, q.y, 0.0)).as_vec3()
                };
                for p in [*first, *last] {
                    if p.distance(foot(p)) > 0.5 {
                        ink.dashes(&[p, foot(p)], 0.8, [255, 196, 140, 150]);
                    }
                }
            }
        }
        for c in &aim.casts {
            let line: Vec<Vec3> = c.line().into_iter().map(|p| ink.world(p)).collect();
            match line[..] {
                [p] => ink.dot(p, 8.0, ORANGE),
                _ => ink.path(&line, 2.2, ORANGE),
            }
        }
    }
}
