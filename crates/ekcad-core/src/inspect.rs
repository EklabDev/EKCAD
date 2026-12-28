//! What there is to know about faces and edges: areas, radii, and how close
//! two of them come to each other.

use crate::geom::{Geom, Part, Placement};
use cadrum::SurfaceKind;
use glam::{DQuat, DVec3};

/// What kind of surface a face is part of, in the coordinates of its body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Surface {
    Flat { normal: DVec3 },
    Pipe { at: DVec3, axis: DVec3, radius: f64 },
    /// `angle` is between its two sides, in degrees.
    Cone { at: DVec3, axis: DVec3, angle: f64 },
    Ball { center: DVec3, radius: f64 },
    Ring { center: DVec3, axis: DVec3, major: f64, minor: f64 },
    Free,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceFacts {
    pub area: f64,
    /// The length of all edges around it, also of holes.
    pub rim: f64,
    pub surface: Surface,
}

pub fn face_facts(part: &Part, n: usize) -> Option<FaceFacts> {
    let face = part.faces.get(n)?;
    let flat = Surface::Flat { normal: face.normal.as_dvec3().normalize_or(DVec3::Z) };
    let (area, known) = part.kernel_face(n, |f| (f.area(), f.surface()))?;
    let surface = match known {
        Some(s) => {
            let (at, axis) = (s.origin, s.axis_z.normalize_or(DVec3::Z));
            match s.kind {
                SurfaceKind::Plane => flat,
                SurfaceKind::Cylinder { radius } => Surface::Pipe { at, axis, radius },
                SurfaceKind::Cone { semi_angle, .. } => Surface::Cone { at, axis, angle: semi_angle.abs().to_degrees() * 2.0 },
                SurfaceKind::Sphere { radius } => Surface::Ball { center: at, radius },
                SurfaceKind::Torus { major_radius, minor_radius } => Surface::Ring { center: at, axis, major: major_radius, minor: minor_radius },
            }
        }
        None if face.flat => flat,
        None => as_pipe(part, n).unwrap_or(Surface::Free),
    };
    let around = part.sides.get(n).into_iter().flatten().filter(|e| !part.edges[**e as usize].seam);
    Some(FaceFacts { area, rim: around.map(|e| part.edge_length(*e as usize)).sum(), surface })
}

/// A body that was stretched is made of free surfaces, but a hole along that
/// direction is as round as before. So are pipes in some imported files.
fn as_pipe(part: &Part, n: usize) -> Option<Surface> {
    let round = |e: &u32| part.edges.get(*e as usize).and_then(|e| Some((e.axis()?, e.radius()?)));
    let ((at, axis), radius) = part.sides.get(n)?.iter().find_map(round)?;
    let slack = (radius * 1e-4).max(5e-4);
    let mut corners = part.tris.iter().zip(&part.tri_face).filter(|(_, f)| **f as usize == n).flat_map(|(t, _)| t).map(|v| &part.vertices[*v as usize]);
    corners
        .all(|v| {
            let out = (v.position.as_dvec3() - at).cross(axis).length();
            (out - radius).abs() < slack && v.normal.as_dvec3().dot(axis).abs() < 1e-3
        })
        .then_some(Surface::Pipe { at, axis, radius })
}

/// A piece of a body to measure from.
#[derive(Clone, Copy, Debug)]
pub enum Piece<'a> {
    /// In the scene, not in the coordinates of the body.
    Point(DVec3),
    Face(usize),
    Edge(usize),
    /// Triangles of a body without faces.
    Tris(&'a [u32]),
    /// All of a body.
    Whole,
}

/// Where two pieces come closest to each other, in the scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Near {
    pub gap: f64,
    pub a: DVec3,
    pub b: DVec3,
}

type Placed<'a> = (&'a Part, &'a Placement, Piece<'a>);

/// The shortest distance between two pieces. Starts with what is drawn, and then
/// moves to the real surfaces of solids.
pub fn nearest(a: Placed, b: Placed) -> Option<Near> {
    let (one, two) = (corners(a), corners(b));
    // Turned so that a flat piece lies flat, or the boxes around tilted
    // triangles would overlap far too much.
    let normal: DVec3 = one.iter().map(|t| (t[1] - t[0]).cross(t[2] - t[0])).sum();
    let turn = DQuat::from_rotation_arc(normal.normalize_or(DVec3::Z), DVec3::Z);
    let turned = |l: Vec<[DVec3; 3]>| Tree::new(l.into_iter().map(|t| t.map(|p| turn * p)).collect());
    let (one, two) = (turned(one)?, turned(two)?);
    let mut best = Near { gap: f64::INFINITY, a: DVec3::ZERO, b: DVec3::ZERO };
    one.close_to(&two, 0, 0, &mut best);
    let crossing = best.gap == 0.0;
    let back = turn.inverse();
    let start = Near { gap: best.gap, a: back * best.a, b: back * best.b };
    // Of a whole body only the face counts that is the nearest one.
    let (a, b) = ((a.0, a.1, at_face(a, start.a)), (b.0, b.1, at_face(b, start.b)));
    // What is drawn is at most this far from the real surfaces.
    let drawn = DRAWN / 2.0 * (a.1.scale.abs() + b.1.scale.abs());

    // From one to the other and back, until it gets no shorter.
    let on = |s: Placed, tree: &Tree, p: DVec3| {
        let own = s.1.inverse().point(p);
        let at = match s.2 {
            Piece::Point(p) => return Some(p),
            Piece::Face(n) if s.0.is_solid() => s.0.kernel_face(n, |f| f.project(own).0)?,
            // Where it is square to an arc can be its far side, with an end much closer.
            Piece::Edge(n) if s.0.is_solid() => s.0.kernel_edge(n, |e| {
                let all = [e.project(own).0, e.start_point(), e.end_point()];
                all.into_iter().filter(|p| p.is_finite()).min_by(|p, q| p.distance(own).total_cmp(&q.distance(own)))
            })??,
            _ => return Some(back * tree.nearest(turn * p)),
        };
        at.is_finite().then(|| s.1.point(at))
    };
    let round = |from: DVec3| {
        let p = on(a, &one, from)?;
        let q = on(b, &two, p)?;
        Some(Near { gap: p.distance(q), a: p, b: q })
    };
    let mut real: Option<Near> = None;
    let (mut from, mut last, mut base) = (start.b, 0.0, start.b);
    for _ in 0..200 {
        let Some(mut next) = round(from) else { break };
        // Round surfaces close to each other only get there in tiny steps, each a
        // bit shorter than the one before. So look where all of them would lead.
        let step = next.b - from;
        let shorter = if last > 0.0 { step.length() / last } else { 0.0 };
        last = step.length();
        if shorter > 0.05 && shorter < 1.0 {
            let far = next.b + step * (shorter / (1.0 - shorter)).min(1e4);
            if let Some(leap) = round(far).filter(|l| l.gap < next.gap) {
                (next, last) = (leap, 0.0);
            }
        }
        if real.is_some_and(|r| r.gap - next.gap < 1e-9) {
            // The last steps can be too tiny to tell anything, so also search
            // further in the direction it has come from.
            let way = next.b - base;
            let was = next.gap;
            let (mut low, mut high) = (0.0, 1.0);
            for _ in 0..if way.length() > 1e-6 && was > 1e-6 { 24 } else { 0 } {
                let (s, t) = (low + (high - low) * 0.382, low + (high - low) * 0.618);
                let (Some(m), Some(n)) = (round(next.b + way * s), round(next.b + way * t)) else { break };
                let best = if m.gap < n.gap { m } else { n };
                if m.gap < n.gap { high = t } else { low = s }
                if best.gap < real.map_or(f64::MAX, |r| r.gap) {
                    real = Some(best);
                }
            }
            let found = real.filter(|r| r.gap < was - 1e-7);
            real = found.or(Some(next));
            let Some(found) = found else { break };
            (from, last, base) = (found.b, 0.0, next.b);
            continue;
        }
        real = Some(next);
        from = next.b;
        if next.gap < 1e-9 {
            break;
        }
    }
    let found = match real {
        Some(r) if r.gap < if crossing { drawn } else { start.gap + drawn } => r,
        _ => start,
    };
    Some(if found.gap < 1e-6 { Near { gap: 0.0, ..found } } else { found })
}

/// For two bodies in their own size.
const DRAWN: f64 = 0.05;

fn at_face<'a>(s: Placed<'a>, p: DVec3) -> Piece<'a> {
    match s.2 {
        Piece::Whole if s.0.is_solid() => s.0.face_at(s.1.inverse().point(p)).map_or(s.2, Piece::Face),
        _ => s.2,
    }
}

/// What a piece is drawn with, in the scene. A line is a triangle without width.
fn corners((part, place, piece): Placed) -> Vec<[DVec3; 3]> {
    let world = |p: glam::Vec3| place.point(p.as_dvec3());
    let tri = |t: usize| part.tris[t].map(|v| world(part.vertices[v as usize].position));
    match piece {
        Piece::Point(p) => vec![[p; 3]],
        Piece::Face(n) => (0..part.tris.len()).filter(|t| part.tri_face.get(*t) == Some(&(n as u32))).map(tri).collect(),
        Piece::Edge(n) => part.edges.get(n).map_or(vec![], |e| e.points.windows(2).map(|w| [world(w[0]), world(w[1]), world(w[1])]).collect()),
        Piece::Tris(_) | Piece::Whole => {
            let of = |t: u32| match &part.geom {
                Geom::Sculpt(m) => m.tris[t as usize].map(|v| world(m.positions[v as usize])),
                Geom::Mesh(m) => m.tris[t as usize].map(|v| world(m.positions[v as usize])),
                Geom::Solid(_) => tri(t as usize),
            };
            match (piece, &part.geom) {
                (Piece::Tris(list), _) => list.iter().map(|t| of(*t)).collect(),
                (_, Geom::Sculpt(m)) => (0..m.tris.len() as u32).map(of).collect(),
                (_, Geom::Mesh(m)) => (0..m.tris.len() as u32).map(of).collect(),
                (_, Geom::Solid(_)) => (0..part.tris.len() as u32).map(of).collect(),
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Box3 {
    min: DVec3,
    max: DVec3,
}

impl Box3 {
    fn of(tris: &[[DVec3; 3]]) -> Self {
        let none = Self { min: DVec3::INFINITY, max: DVec3::NEG_INFINITY };
        tris.iter().flatten().fold(none, |b, p| Self { min: b.min.min(*p), max: b.max.max(*p) })
    }
    fn gap(&self, o: &Self) -> f64 {
        (self.min - o.max).max(o.min - self.max).max(DVec3::ZERO).length()
    }
}

struct Node {
    around: Box3,
    from: usize,
    to: usize,
    /// The two halves, if it was worth halving.
    halves: Option<(usize, usize)>,
}

struct Tree {
    tris: Vec<[DVec3; 3]>,
    nodes: Vec<Node>,
}

impl Tree {
    fn new(tris: Vec<[DVec3; 3]>) -> Option<Self> {
        if tris.is_empty() || tris.iter().flatten().any(|p| !p.is_finite()) {
            return None;
        }
        let mut tree = Self { nodes: Vec::with_capacity(tris.len()), tris };
        tree.halve(0, tree.tris.len());
        Some(tree)
    }

    fn halve(&mut self, from: usize, to: usize) -> usize {
        let around = Box3::of(&self.tris[from..to]);
        let own = self.nodes.len();
        self.nodes.push(Node { around, from, to, halves: None });
        if to - from > 4 {
            let axis = (around.max - around.min).max_position();
            let half = (to - from) / 2;
            let middle = |t: &[DVec3; 3]| t[0][axis] + t[1][axis] + t[2][axis];
            self.tris[from..to].select_nth_unstable_by(half, |a, b| middle(a).total_cmp(&middle(b)));
            let halves = (self.halve(from, from + half), self.halve(from + half, to));
            self.nodes[own].halves = Some(halves);
        }
        own
    }

    fn close_to(&self, o: &Self, i: usize, j: usize, best: &mut Near) {
        let (m, n) = (&self.nodes[i], &o.nodes[j]);
        if m.around.gap(&n.around) >= best.gap {
            return;
        }
        // The larger one is halved, and the nearer half looked at first.
        let mut next = match (m.halves, n.halves) {
            (None, None) => {
                for s in &self.tris[m.from..m.to] {
                    let own = Box3::of(&[*s]);
                    for t in &o.tris[n.from..n.to] {
                        if own.gap(&Box3::of(&[*t])) < best.gap {
                            triangles(s, t, best);
                        }
                    }
                }
                return;
            }
            (Some((a, b)), h) if h.is_none() || m.to - m.from >= n.to - n.from => [(a, j), (b, j)],
            (_, Some((a, b))) => [(i, a), (i, b)],
            _ => return,
        };
        let gap = |p: &(usize, usize)| self.nodes[p.0].around.gap(&o.nodes[p.1].around);
        if gap(&next[1]) < gap(&next[0]) {
            next.swap(0, 1);
        }
        next.iter().for_each(|p| self.close_to(o, p.0, p.1, best));
    }

    fn nearest(&self, p: DVec3) -> DVec3 {
        let point = Self { tris: vec![[p; 3]], nodes: vec![Node { around: Box3 { min: p, max: p }, from: 0, to: 1, halves: None }] };
        let mut best = Near { gap: f64::INFINITY, a: p, b: p };
        self.close_to(&point, 0, 0, &mut best);
        best.a
    }
}

/// The nearest points of two triangles, if they are nearer than the best so far.
fn triangles(s: &[DVec3; 3], t: &[DVec3; 3], best: &mut Near) {
    let mut offer = |a: DVec3, b: DVec3| {
        let gap = a.distance(b);
        if gap < best.gap {
            *best = Near { gap, a, b };
        }
    };
    for i in 0..3 {
        for j in 0..3 {
            let (a, b) = lines(s[i], s[(i + 1) % 3], t[j], t[(j + 1) % 3]);
            offer(a, b);
        }
    }
    for (one, two, swap) in [(s, t, false), (t, s, true)] {
        let normal = (two[1] - two[0]).cross(two[2] - two[0]);
        let size = normal.length_squared();
        if size < 1e-24 {
            continue;
        }
        let inside = |p: DVec3| (0..3).all(|k| (two[(k + 1) % 3] - two[k]).cross(p - two[k]).dot(normal) >= 0.0);
        let high = one.map(|p| (p - two[0]).dot(normal));
        for k in 0..3 {
            let foot = one[k] - normal * (high[k] / size);
            if inside(foot) {
                if swap { offer(foot, one[k]) } else { offer(one[k], foot) }
            }
            // A side that goes through the other one.
            let (h, g) = (high[k], high[(k + 1) % 3]);
            if h * g < 0.0 {
                let p = one[k].lerp(one[(k + 1) % 3], h / (h - g));
                if inside(p) {
                    offer(p, p);
                }
            }
        }
    }
}

/// The nearest points of two pieces of lines.
fn lines(a: DVec3, b: DVec3, c: DVec3, d: DVec3) -> (DVec3, DVec3) {
    let (u, v, w) = (b - a, d - c, a - c);
    let (uu, vv, uv) = (u.length_squared(), v.length_squared(), u.dot(v));
    let (uw, vw) = (u.dot(w), v.dot(w));
    let at = |n: f64, d: f64| if d > 1e-18 { (n / d).clamp(0.0, 1.0) } else { 0.0 };
    let mut s = at(uv * vw - vv * uw, uu * vv - uv * uv);
    let t = at(uv * s + vw, vv);
    s = at(uv * t - uw, uu);
    // The other way round once more, for when the first had to be held back.
    let t = at(uv * s + vw, vv);
    (a + u * s, c + v * t)
}

impl Part {
    /// The face that comes closest to a point.
    fn face_at(&self, p: DVec3) -> Option<usize> {
        let mut best = (Near { gap: f64::INFINITY, a: p, b: p }, None);
        for (t, face) in self.tris.iter().zip(&self.tri_face) {
            let was = best.0.gap;
            triangles(&t.map(|v| self.vertices[v as usize].position.as_dvec3()), &[p; 3], &mut best.0);
            if best.0.gap < was {
                best.1 = Some(*face as usize);
            }
        }
        best.1
    }
}
