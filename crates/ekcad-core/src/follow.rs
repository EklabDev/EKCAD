//! Edges of bodies inside a sketch. Snapping to an edge copies it into the
//! drawing, and the copy goes along when the body changes.

use crate::design::BodyId;
use crate::edit::{Snap, Spot};
use crate::geom::{EdgeRef, FaceRef, Part, Placement, Rim};
use crate::project::{Now, cast, over};
use crate::sketch::{Form, Id, Link, Sketch, is_built_in};
use glam::{DVec2, DVec3, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// Which place of an edge a point stays on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum End {
    Start,
    Finish,
    /// Of an edge that closes on itself.
    Center,
    /// The middle of a circle.
    Hub,
    /// The outermost places of a round edge that is seen from its side.
    Low,
    High,
    /// These belong to a `Held` rule.
    Radius,
    Height,
    /// All of it, for a projected path.
    Whole,
}

impl End {
    /// Which end it is on an edge that may have been found again the other way around.
    pub(crate) fn on(self, rim: &Rim, old: &EdgeRef) -> Self {
        let turned = turned(rim, old);
        match self {
            End::Start if turned => End::Finish,
            End::Finish if turned => End::Start,
            other => other,
        }
    }
}

fn turned(rim: &Rim, old: &EdgeRef) -> bool {
    rim.points.last().zip(rim.points.first()).is_some_and(|(b, a)| (*b - *a).dot(old.along) < 0.0)
}

/// Says what an edge of a body decides.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Follow {
    pub body: BodyId,
    pub edge: EdgeRef,
    pub end: End,
}

/// An edge that lies in the plane of a sketch, in the sketch's coordinates.
#[derive(Clone, Debug)]
pub struct Trace {
    body: BodyId,
    edge: EdgeRef,
    pub places: Vec<(End, DVec2)>,
    /// From start to finish without a bend.
    pub straight: bool,
}

/// Drawn edges have limited precision, so tidy them.
pub(crate) fn tidy(p: DVec3) -> DVec2 {
    (p.truncate() * 1e4).round() / 1e4
}

fn places(points: &[Vec3], to: &Placement) -> Vec<(End, DVec2)> {
    let n = points.len();
    let at = |p: Vec3| tidy(to.point(p.as_dvec3()));
    if n < 2 {
        return vec![];
    }
    if points[0].distance(points[n - 1]) < 1e-5 {
        let middle = points[1..].iter().map(|p| p.as_dvec3()).sum::<DVec3>() / (n - 1) as f64;
        return vec![(End::Center, tidy(to.point(middle)))];
    }
    vec![(End::Start, at(points[0])), (End::Finish, at(points[n - 1]))]
}

/// The edges of a body that lie in a plane. A mesh only has those around a face.
pub fn traces(body: BodyId, part: &Part, place: &Placement, plane: &Placement, on: Option<&FaceRef>) -> Vec<Trace> {
    let to = plane.inverse().then(place);
    let flat = |p: &Vec3| to.point(p.as_dvec3()).z.abs() < 1e-3;
    let own = (0..part.edges.len()).filter(|i| !part.edges[*i].seam).map(|i| (EdgeRef::new(&part.edges, i as u32), part.edges[i].clone()));
    let made = on.filter(|f| f.mark.is_some()).map(|f| part.rims(f)).unwrap_or_default();
    own.chain(made)
        .filter(|(_, r)| r.points.iter().all(flat))
        .map(|(edge, Rim { points, .. })| {
            let (a, b) = (points[0], points[points.len() - 1]);
            let along = (b - a).normalize_or_zero();
            let straight = a.distance(b) > 1e-3 && points.iter().all(|p| (*p - a).cross(along).length() < 1e-3);
            Trace { body, edge, places: places(&points, &to), straight }
        })
        .collect()
}

impl Trace {
    /// The nearest place on a straight edge.
    pub fn foot(&self, p: DVec2) -> Option<DVec2> {
        let [(_, a), (_, b)] = self.places[..] else { return None };
        let t = (p - a).dot(b - a) / (b - a).length_squared();
        self.straight.then(|| a.lerp(b, t.clamp(0.0, 1.0)))
    }
}

/// Tells edges apart, and is the same for everything that follows one of them.
pub(crate) type Key = (BodyId, u32, [u32; 9]);

impl Follow {
    pub(crate) fn key(&self) -> Key {
        let on = self.edge.on.as_ref().map_or(Vec3::ZERO, |m| m.face.center);
        let [a, b, c] = [self.edge.middle, self.edge.along, on].map(|v| v.to_array().map(f32::to_bits));
        (self.body, self.edge.index, [a[0], a[1], a[2], b[0], b[1], b[2], c[0], c[1], c[2]])
    }

    /// What the edge decides now.
    pub fn find(&self, part: &Part, place: &Placement, plane: &Placement) -> Option<Now> {
        let rim = part.rim(&self.edge)?;
        let to = plane.inverse().then(place);
        match self.end.on(&rim, &self.edge) {
            end @ (End::Start | End::Finish | End::Center) => places(&rim.points, &to).into_iter().find(|p| p.0 == end).map(|p| Now::At(p.1)),
            end => cast(&rim.points, &to)?.now(end, turned(&rim, &self.edge)),
        }
    }
}

impl Sketch {
    /// Moves everything that follows a body. False if an edge is gone, and then
    /// what belongs to it stays as it was.
    pub fn catch_up(&mut self, find: impl Fn(&Follow) -> Option<Now>) -> bool {
        let found: Vec<(Id, Key, Option<Now>)> = self.follows.iter().map(|(id, f)| (id, f.key(), find(f))).collect();
        // An edge that became something else must not be followed by halves, and
        // neither may edges that no longer meet where they share a point.
        let mut lost: HashSet<Key> = found.iter().filter(|f| f.2.is_none()).map(|f| f.1).collect();
        let mut shared: HashMap<Id, Vec<&(Id, Key, Option<Now>)>> = HashMap::new();
        found.iter().for_each(|f| shared.entry(f.0).or_default().push(f));
        for l in shared.values() {
            let apart = |a: &Option<Now>, b: &Option<Now>| matches!((a, b), (Some(Now::At(a)), Some(Now::At(b))) if a.distance(*b) > 2e-3);
            if l.iter().any(|f| apart(&f.2, &l[0].2)) {
                lost.extend(l.iter().map(|f| f.1));
            }
        }
        let all = lost.is_empty();
        loop {
            let before = lost.len();
            for l in shared.values().filter(|l| l.len() > 1) {
                if l.iter().any(|f| lost.contains(&f.1)) {
                    lost.extend(l.iter().map(|f| f.1));
                }
            }
            if lost.len() == before {
                break;
            }
        }
        let mut done = HashSet::new();
        let good: Vec<(Id, Now)> = found.iter().filter(|f| !lost.contains(&f.1) && done.insert(f.0)).map(|(id, _, now)| (*id, now.clone().unwrap())).collect();
        let mut sizes = vec![];
        for (id, now) in good {
            match now {
                Now::At(to) => {
                    if let Some(Link::Fixed(p, at)) = self.rules.get_mut(id).map(|r| &mut r.link)
                        && *at != to
                    {
                        *at = to;
                        self.points.get_mut(*p).map(|q| *q = to);
                    }
                }
                Now::Size(to) => sizes.push((id, to)),
                Now::Path(new) => {
                    if let Some(Form::Cast { path, ends }) = self.curves.get_mut(id).map(|c| &mut c.form)
                        && ends.is_empty() == (new[0] == new[new.len() - 1])
                    {
                        *path = new;
                    }
                }
            }
        }
        // These come after the ends that they are measured from.
        for (id, to) in sizes {
            let Some(Link::Held(c, v)) = self.rules.get_mut(id).map(|r| &mut r.link) else { continue };
            *v = to;
            let c = *c;
            match self.curves.get(c).map(|c| c.form.clone()) {
                Some(Form::Circle { .. }) => {
                    if let Some(Form::Circle { radius, .. }) = self.curves.get_mut(c).map(|c| &mut c.form) {
                        *radius = to;
                    }
                }
                Some(Form::Arc { center, a, b }) => {
                    let at = over(self.at(a), self.at(b), to);
                    if !is_built_in(center) && self.at(center).distance(at) > 1e-9 {
                        self.points.get_mut(center).map(|p| *p = at);
                    }
                }
                _ => {}
            }
        }
        all
    }

    /// Keeps a point on a place of an edge. A corner can belong to several.
    pub(crate) fn tie(&mut self, p: Id, at: DVec2, f: Follow) {
        let there = self.rules.0.iter_mut().find_map(|(id, r)| match &mut r.link {
            Link::Fixed(q, to) if *q == p => {
                *to = at;
                Some(*id)
            }
            _ => None,
        });
        self.points.get_mut(p).map(|q| *q = at);
        let rule = there.unwrap_or_else(|| self.rule(Link::Fixed(p, at)));
        if !self.follows.iter().any(|(id, g)| id == rule && *g == f) {
            self.follows.0.push((rule, f));
        }
    }

    /// A point that stays on one end of an edge.
    fn pin(&mut self, t: &Trace, end: End) -> Option<Id> {
        let at = t.places.iter().find(|p| p.0 == end)?.1;
        let there = self.follows.iter().find_map(|(rule, _)| match self.rules.get(rule)?.link {
            Link::Fixed(p, to) => (to.distance(at) < 1e-3).then_some(p),
            _ => None,
        });
        let p = there.unwrap_or_else(|| self.point(at));
        self.tie(p, at, Follow { body: t.body, edge: t.edge.clone(), end });
        Some(p)
    }

    /// Copies a straight edge into the drawing as a helper line.
    pub fn trace(&mut self, t: &Trace) -> Option<Id> {
        let (a, b) = (self.pin(t, End::Start)?, self.pin(t, End::Finish)?);
        let there = self.curves.iter().find(|(id, c)| {
            !is_built_in(*id) && matches!(c.form, Form::Line { a: p, b: q } if (p, q) == (a, b) || (q, p) == (a, b))
        });
        Some(there.map(|c| c.0).unwrap_or_else(|| {
            let l = self.line(a, b);
            self.curves.get_mut(l).unwrap().construction = true;
            l
        }))
    }

    /// Copies what the places snapped to into the drawing.
    pub fn land(&mut self, traces: &[Trace], spots: &[Spot]) -> Vec<Spot> {
        let mut out = spots.to_vec();
        for s in &mut out {
            s.snap = match s.snap {
                Snap::End(i, end) => traces.get(i).and_then(|t| self.pin(t, end)).map_or(Snap::Free, Snap::Point),
                Snap::Edge(i) => traces.get(i).and_then(|t| self.trace(t)).map_or(Snap::Free, Snap::On),
                Snap::EdgeMiddle(i) => traces.get(i).and_then(|t| self.trace(t)).map_or(Snap::Free, Snap::Middle),
                other => other,
            };
        }
        out
    }

    /// The rule that keeps a point on a body.
    pub fn is_following(&self, rule: Id) -> bool {
        self.follows.get(rule).is_some()
    }
}
