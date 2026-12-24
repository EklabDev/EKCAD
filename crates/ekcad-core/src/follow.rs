//! Edges of bodies inside a sketch. Snapping to an edge copies it into the
//! drawing, and the copy goes along when the body changes.

use crate::design::BodyId;
use crate::edit::{Snap, Spot};
use crate::geom::{EdgeRef, Part, Placement};
use crate::sketch::{Form, Id, Link, Sketch, is_built_in};
use glam::{DVec2, DVec3, Vec3};
use serde::{Deserialize, Serialize};

/// Which place of an edge a point stays on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum End {
    Start,
    Finish,
    /// Of an edge that closes on itself.
    Center,
}

/// Belongs to a `Fixed` rule, and says where its point has to be.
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
fn tidy(p: DVec3) -> DVec2 {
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

/// The edges of a body that lie in a plane.
pub fn traces(body: BodyId, part: &Part, place: &Placement, plane: &Placement) -> Vec<Trace> {
    let to = plane.inverse().then(place);
    let flat = |p: &Vec3| to.point(p.as_dvec3()).z.abs() < 1e-3;
    (0..part.edges.len())
        .filter(|i| !part.edges[*i].seam && part.edges[*i].points.iter().all(flat))
        .map(|i| {
            let points = &part.edges[i].points;
            let (a, b) = (points[0], points[points.len() - 1]);
            let along = (b - a).normalize_or_zero();
            let straight = a.distance(b) > 1e-3 && points.iter().all(|p| (*p - a).cross(along).length() < 1e-3);
            Trace { body, edge: EdgeRef::new(&part.edges, i as u32), places: places(points, &to), straight }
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

impl Follow {
    /// Where the point belongs now.
    pub fn find(&self, part: &Part, place: &Placement, plane: &Placement) -> Option<DVec2> {
        let rim = &part.edges[self.edge.find(&part.edges)?].points;
        // The edge may have been found again the other way around.
        let turned = (rim[rim.len() - 1] - rim[0]).dot(self.edge.along) < 0.0;
        let end = match self.end {
            End::Start if turned => End::Finish,
            End::Finish if turned => End::Start,
            other => other,
        };
        places(rim, &plane.inverse().then(place)).into_iter().find(|p| p.0 == end).map(|p| p.1)
    }
}

impl Sketch {
    /// Moves everything that follows a body. False if an edge is gone, and then
    /// its points stay where they were.
    pub fn catch_up(&mut self, find: impl Fn(&Follow) -> Option<DVec2>) -> bool {
        let mut all = true;
        for (rule, f) in &self.follows.0 {
            let Some(to) = find(f) else {
                all = false;
                continue;
            };
            if let Some(Link::Fixed(p, at)) = self.rules.get_mut(*rule).map(|r| &mut r.link)
                && *at != to
            {
                *at = to;
                self.points.get_mut(*p).map(|q| *q = to);
            }
        }
        all
    }

    /// A point that stays on one end of an edge.
    fn pin(&mut self, t: &Trace, end: End) -> Option<Id> {
        let at = t.places.iter().find(|p| p.0 == end)?.1;
        let there = self.follows.iter().find_map(|(rule, _)| match self.rules.get(rule)?.link {
            Link::Fixed(p, to) => (to.distance(at) < 1e-3).then_some(p),
            _ => None,
        });
        Some(there.unwrap_or_else(|| {
            let p = self.point(at);
            let rule = self.rule(Link::Fixed(p, at));
            self.follows.0.push((rule, Follow { body: t.body, edge: t.edge.clone(), end }));
            p
        }))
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
