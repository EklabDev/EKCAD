//! Lengths, areas and radii of what is clicked, and the distance and the angle
//! between two of them.

use super::*;
use ekcad_core::inspect::{FaceFacts, Near, Piece, Surface, face_facts, nearest};
use ekcad_core::patch::Patch;

const BLUE: Rgba = [110, 190, 255, 255];
const MOST: usize = 200;
/// Shading more triangles than this in every frame would be slow.
const MOST_SHADED: usize = 200_000;

/// The results, as label and value.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Measured {
    pub rows: Vec<(String, Amount)>,
    pub spots: usize,
    /// What was clicked, in words.
    pub items: Vec<String>,
    pub note: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Amount {
    Mm(f64),
    Mm2(f64),
    Degrees(f64),
}

/// What was clicked.
#[derive(Clone)]
pub(super) enum What {
    Point,
    Edge(BodyId, u32),
    Face(BodyId, u32),
    /// A flat face of a body made of triangles.
    Patch(BodyId, Arc<Patch>),
}

impl What {
    fn body(&self) -> Option<BodyId> {
        match self {
            Self::Point => None,
            Self::Edge(b, _) | Self::Face(b, _) | Self::Patch(b, _) => Some(*b),
        }
    }
    fn same(&self, o: &Self) -> bool {
        match (self, o) {
            (Self::Edge(a, m), Self::Edge(b, n)) | (Self::Face(a, m), Self::Face(b, n)) => a == b && m == n,
            (Self::Patch(a, m), Self::Patch(b, n)) => a == b && (Arc::ptr_eq(m, n) || m.tris == n.tris),
            _ => false,
        }
    }
    fn is_face(&self) -> bool {
        matches!(self, Self::Face(..) | Self::Patch(..))
    }
}

/// One thing that is looked at, and what there is to know about it.
#[derive(Clone)]
pub(super) struct Spot {
    what: What,
    /// The place that was clicked, or the middle of an edge.
    point: DVec3,
    /// A place on the axis, or the middle of a ball.
    middle: DVec3,
    kind: Kinds,
    /// The length of an edge, or the area of a face.
    size: f64,
    /// How long all edges around a face are.
    rim: f64,
    on: Option<Placed>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kinds {
    Point,
    Line { dir: DVec3 },
    Round { normal: DVec3, radius: f64 },
    Curve,
    Flat { normal: DVec3 },
    Pipe { axis: DVec3, radius: f64 },
    Cone { axis: DVec3, angle: f64 },
    Ball { radius: f64 },
    Ring { axis: DVec3, major: f64, minor: f64 },
    /// Curved in no particular way.
    Free,
}

impl Kinds {
    fn axis(self) -> Option<DVec3> {
        match self {
            Self::Round { normal: axis, .. } | Self::Pipe { axis, .. } | Self::Cone { axis, .. } | Self::Ring { axis, .. } => Some(axis),
            _ => None,
        }
    }
    fn name(self, what: &What) -> &'static str {
        match self {
            Self::Point => "Point",
            Self::Line { .. } => "Straight edge",
            Self::Round { .. } => "Round edge",
            Self::Curve => "Curved edge",
            Self::Flat { .. } if matches!(what, What::Patch(..)) => "Flat mesh face",
            Self::Flat { .. } => "Flat face",
            Self::Pipe { .. } => "Round face",
            Self::Cone { .. } => "Cone",
            Self::Ball { .. } => "Ball",
            Self::Ring { .. } => "Ring",
            Self::Free => "Curved face",
        }
    }
}

impl Spot {
    fn same(&self, o: &Self) -> bool {
        self.what.same(&o.what) || matches!((&self.what, &o.what), (What::Point, What::Point)) && self.point.distance(o.point) < 1e-6
    }

    fn piece(&self) -> Piece<'_> {
        match &self.what {
            What::Point => Piece::Point(self.point),
            What::Edge(_, n) => Piece::Edge(*n as usize),
            What::Face(_, n) => Piece::Face(*n as usize),
            What::Patch(_, p) => Piece::Tris(&p.tris),
        }
    }
}

impl Engine {
    /// A click while inspecting. False if nothing is there.
    pub(super) fn measure(&mut self, at: Vec2, more: bool) -> bool {
        let Some((what, point)) = self.find_at(at) else { return false };
        let spot = match &what {
            What::Point => point_spot(point),
            What::Edge(b, n) => {
                let Some(i) = self.item(*b) else { return false };
                edge_spot(i, *n)
            }
            What::Face(b, n) => {
                let Some(i) = self.item(*b) else { return false };
                face_spot(i, *n, Some(point))
            }
            What::Patch(b, p) => {
                let Some(i) = self.item(*b) else { return false };
                patch_spot(i, p, point)
            }
        };
        let known = self.spots.iter().position(|s| s.same(&spot));
        if more {
            match known {
                Some(n) => _ = self.spots.remove(n),
                None if self.spots.len() >= MOST => self.state.warning = Some(format!("No more than {MOST} at a time.")),
                None => self.spots.push(spot),
            }
        } else {
            // Two places on one face are fine, twice the same edge is not.
            let twice = known.is_some() && self.spots.len() == 1 && !spot.what.is_face();
            if self.spots.len() >= 2 {
                self.spots.clear();
            }
            if !twice {
                self.spots.push(spot);
            }
        }
        self.reckon();
        true
    }

    /// The edge, corner or face at a place of the view, and where in the scene.
    pub(super) fn find_at(&mut self, at: Vec2) -> Option<(What, DVec3)> {
        if let Some(Aim::Edge(body, n)) = self.edge_at(at) {
            self.spread = None;
            let i = self.item(body)?;
            let points = &i.part.edges[n as usize].points;
            let [a, b] = [points[0], points[points.len() - 1]].map(|p| i.place.point(p.as_dvec3()));
            // A corner, if the pointer is on one.
            let corner = [a, b].into_iter().find(|p| self.camera.project(p.as_vec3(), self.view_size()).is_some_and(|q| q.distance(at) < 9.0));
            return Some(match corner.filter(|_| a.distance(b) >= 1e-4) {
                Some(p) => (What::Point, p),
                None => (What::Edge(body, n), a),
            });
        }
        let Some((id, point, _, face)) = self.pick(at) else {
            self.spread = None;
            return None;
        };
        if let Some(n) = face {
            self.spread = None;
            return Some((What::Face(id, n), point));
        }
        self.find_spread(at);
        Some(match &self.spread {
            Some(s) => (What::Patch(id, s.patch.clone()), point),
            None => (What::Point, point),
        })
    }

    /// Works out the results once, when what is selected changes.
    fn reckon(&mut self) {
        let near = match &self.spots[..] {
            [a, b] => gap(a, b),
            _ => None,
        };
        let items = self.spots.iter().map(|s| match s.what.body() {
            Some(b) => format!("{} of {}", s.kind.name(&s.what), body_name(&self.design, b)),
            None => s.kind.name(&s.what).into(),
        });
        let curved = self.spots.len() == 2 && self.spots.iter().any(|s| s.kind == Kinds::Free);
        self.inspected = Measured {
            items: items.collect(),
            rows: between(&self.spots, near),
            spots: self.spots.len(),
            note: curved.then_some("A curved face has no single angle."),
        };
        self.near = near;
    }

    pub(super) fn measured(&self) -> Option<Measured> {
        let on = self.state.mode == Mode::Measure && self.live.is_none();
        on.then(|| if self.spots.is_empty() { Measured::default() } else { self.inspected.clone() })
    }

    /// What was measured may be another shape by now.
    pub(super) fn check_spots(&mut self) {
        let there = |s: &Spot| match (s.what.body(), &s.on) {
            (Some(b), Some(on)) => self.item(b).is_some_and(|i| self.is_drawn(i) && i.place == on.place && Arc::ptr_eq(&i.part, &on.part)),
            _ => true,
        };
        if !self.spots.iter().all(there) {
            self.spots.clear();
        }
    }

    pub(super) fn draw_inspected(&self, f: &mut Frame) {
        if self.state.mode != Mode::Measure || self.live.is_some() {
            return;
        }
        for s in &self.spots {
            if let Some(on) = &s.on {
                self.light(&s.what, &on.part, &on.place, BLUE, f);
            }
        }
        let mut corner = None;
        if let Some((what, point)) = self.hot_spot.as_ref().filter(|h| !self.spots.iter().any(|s| s.what.same(&h.0))) {
            match what.body().and_then(|b| self.item(b)) {
                Some(i) => self.light(what, &i.part, &i.place, ORANGE, f),
                None => corner = Some(*point),
            }
        }
        let size = self.view_size();
        let mut ink = sketching::Ink { camera: &self.camera, size, plane: Placement::default(), out: &mut f.marks };
        corner.iter().for_each(|p| ink.dot(p.as_vec3(), 9.0, ORANGE));
        let few = self.spots.len() <= 2;
        for s in &self.spots {
            if let (true, Kinds::Flat { normal: n } | Kinds::Round { normal: n, .. }) = (few, s.kind) {
                let mm = self.camera.mm_per_point(s.point.as_vec3(), size) as f64;
                ink.stroke(s.point.as_vec3(), (s.point + n * 22.0 * mm).as_vec3(), 2.0, BLUE);
            }
            if few || s.kind == Kinds::Point {
                ink.dot(s.point.as_vec3(), if few { 9.0 } else { 7.0 }, ORANGE);
            }
        }
        if let [a, b] = &self.spots[..] {
            ink.dashes(&[a.point.as_vec3(), b.point.as_vec3()], 1.2, [255, 196, 140, 190]);
            if let Some(n) = self.near.filter(|n| n.gap > 0.0) {
                let ends = [n.a.as_vec3(), n.b.as_vec3()];
                ink.stroke(ends[0], ends[1], 2.6, ORANGE);
                ends.iter().for_each(|p| ink.dot(*p, 6.0, ORANGE));
            }
        }
    }

    fn light(&self, what: &What, part: &Part, place: &Placement, color: Rgba, f: &mut Frame) {
        match what {
            What::Point => {}
            What::Face(_, n) => shade(part, place, *n, [color[0], color[1], color[2], 110], self.section_plane(), f),
            What::Edge(_, n) => {
                let line: Vec<Vec3> = part.edges[*n as usize].points.iter().map(|p| place.point(p.as_dvec3()).as_vec3()).collect();
                let mut ink = sketching::Ink { camera: &self.camera, size: self.view_size(), plane: Placement::default(), out: &mut f.marks };
                kept_line(&line, self.section_plane()).iter().for_each(|l| ink.path(l, 3.5, color));
            }
            What::Patch(_, p) => {
                let up = p.normal * (p.off + 0.03 / place.scale);
                let at = |q: Vec3| place.point(q.as_dvec3() + up).as_vec3();
                for t in p.cover.iter().take(MOST_SHADED) {
                    sheet(t.map(at), [color[0], color[1], color[2], 110], self.section_plane(), f);
                }
            }
        }
    }
}

/// What a section leaves: everything that is not farther along a direction.
type Cut = Option<(DVec3, f64)>;

/// How far a point is on the side that stays, and where a line leaves it.
fn past(p: Vec3, (n, w): (DVec3, f64)) -> f64 {
    w - n.dot(p.as_dvec3())
}
fn border(a: Vec3, b: Vec3, cut: (DVec3, f64)) -> Vec3 {
    let (s, t) = (past(a, cut), past(b, cut));
    a.lerp(b, (s / (s - t)) as f32)
}

/// The part of a clear triangle that a section leaves.
fn sheet(t: [Vec3; 3], color: Rgba, cut: Cut, f: &mut Frame) {
    let mut put = |t: [Vec3; 3]| f.sheets.extend(t.map(|position| GpuVertex { position, normal: Vec3::Z, color }));
    let Some(cut) = cut.filter(|c| t.iter().any(|p| past(*p, *c) < 0.0)) else { return put(t) };
    let mut left = vec![];
    for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
        if past(a, cut) >= 0.0 {
            left.push(a);
        }
        if (past(a, cut) >= 0.0) != (past(b, cut) >= 0.0) {
            left.push(border(a, b, cut));
        }
    }
    (2..left.len()).for_each(|i| put([left[0], left[i - 1], left[i]]));
}

/// The pieces of a line that a section leaves.
fn kept_line(line: &[Vec3], cut: Cut) -> Vec<Vec<Vec3>> {
    let Some(cut) = cut else { return vec![line.to_vec()] };
    let mut out: Vec<Vec<Vec3>> = vec![];
    let mut open = false;
    for w in line.windows(2) {
        let (a, b) = (past(w[0], cut) >= -1e-3, past(w[1], cut) >= -1e-3);
        if a || b {
            if !open {
                out.push(vec![if a { w[0] } else { border(w[0], w[1], cut) }]);
            }
            out.last_mut().unwrap().push(if b { w[1] } else { border(w[0], w[1], cut) });
        }
        open = b;
    }
    out
}

/// Colors a face, as if a clear sheet lay on it.
pub(super) fn shade(part: &Part, place: &Placement, face: u32, color: Rgba, cut: Cut, f: &mut Frame) {
    for (t, _) in part.tris.iter().zip(&part.tri_face).filter(|(_, n)| **n == face).take(MOST_SHADED) {
        let at = |k: u32| {
            let v = &part.vertices[k as usize];
            place.point((v.position + v.normal * 0.03).as_dvec3()).as_vec3()
        };
        sheet(t.map(at), color, cut, f);
    }
}

fn placed(i: &Item) -> Option<Placed> {
    Some(Placed { part: i.part.clone(), place: i.place })
}

/// What there is to know about an edge.
pub(super) fn edge_spot(i: &Item, n: u32) -> Spot {
    let e = &i.part.edges[n as usize];
    let world = |p: Vec3| i.place.point(p.as_dvec3());
    let (point, kind) = match (e.axis(), e.radius()) {
        (Some((c, d)), Some(r)) => (i.place.point(c), Kinds::Round { normal: i.place.rot * d, radius: r * i.place.scale }),
        (Some((c, d)), None) if e.is_straight() => (i.place.point(c), Kinds::Line { dir: i.place.rot * d }),
        _ => (world(e.points[e.points.len() / 2]), Kinds::Curve),
    };
    Spot { what: What::Edge(i.id, n), point, middle: point, kind, size: i.part.edge_length(n as usize) * i.place.scale, rim: 0.0, on: placed(i) }
}

/// What there is to know about a face, at the place that was clicked or in its middle.
pub(super) fn face_spot(i: &Item, n: u32, at: Option<DVec3>) -> Spot {
    let face = &i.part.faces[n as usize];
    let point = at.unwrap_or_else(|| i.place.point(face.center.as_dvec3()));
    let flat = Surface::Flat { normal: face.normal.as_dvec3().normalize_or(DVec3::Z) };
    let facts = face_facts(&i.part, n as usize).unwrap_or(FaceFacts { area: 0.0, rim: 0.0, surface: if face.flat { flat } else { Surface::Free } });
    let (turn, k) = (|d: DVec3| (i.place.rot * d).normalize_or(DVec3::Z), i.place.scale);
    let foot = |at: DVec3, axis: DVec3| i.place.point(at) + turn(axis) * (point - i.place.point(at)).dot(turn(axis));
    let (middle, kind) = match facts.surface {
        Surface::Flat { normal } => (point, Kinds::Flat { normal: turn(normal) }),
        Surface::Pipe { at, axis, radius } => (foot(at, axis), Kinds::Pipe { axis: turn(axis), radius: radius * k }),
        Surface::Cone { at, axis, angle } => (foot(at, axis), Kinds::Cone { axis: turn(axis), angle }),
        Surface::Ball { center, radius } => (i.place.point(center), Kinds::Ball { radius: radius * k }),
        Surface::Ring { center, axis, major, minor } => (i.place.point(center), Kinds::Ring { axis: turn(axis), major: major * k, minor: minor * k }),
        Surface::Free => (point, Kinds::Free),
    };
    Spot { what: What::Face(i.id, n), point, middle, kind, size: facts.area * k * k, rim: facts.rim * k, on: placed(i) }
}

fn patch_spot(i: &Item, p: &Arc<Patch>, point: DVec3) -> Spot {
    let k = i.place.scale;
    // Of very many edges a face only keeps the longest, but each loop knows its length.
    let mut long: Vec<f64> = p.rings.iter().map(|r| r.length as f64).collect();
    for (rim, ring) in p.rims.iter().zip(&p.ring_of).filter(|(r, _)| r.points.len() > 2) {
        if let Some(r) = rim.radius() {
            long[*ring as usize] = std::f64::consts::TAU * r;
        }
    }
    let rim: f64 = long.iter().sum();
    let kind = Kinds::Flat { normal: (i.place.rot * p.normal).normalize_or(DVec3::Z) };
    Spot { what: What::Patch(i.id, p.clone()), point, middle: point, kind, size: p.area * k * k, rim: rim * k, on: placed(i) }
}

pub(super) fn point_spot(point: DVec3) -> Spot {
    Spot { what: What::Point, point, middle: point, kind: Kinds::Point, size: 0.0, rim: 0.0, on: None }
}

/// Where two things come closest to each other. Two points say it themselves.
pub(super) fn gap(a: &Spot, b: &Spot) -> Option<Near> {
    if a.same(b) {
        return None;
    }
    let bare = Placement::default();
    let some = a.on.as_ref().or(b.on.as_ref())?;
    let of = |s: &Spot| s.on.as_ref().map_or((some.part.clone(), bare), |o| (o.part.clone(), o.place));
    let ((p, at), (q, to)) = (of(a), of(b));
    nearest((&p, &at, a.piece()), (&q, &to, b.piece()))
}

/// How close all of a body comes to something.
pub(super) fn gap_from(i: &Item, s: &Spot) -> Option<Near> {
    let on = s.on.as_ref().filter(|_| s.what.body() != Some(i.id))?;
    nearest((&i.part, &i.place, Piece::Whole), (&on.part, &on.place, s.piece()))
}

/// The sizes of one thing, the distances between two, or the totals of many.
pub(super) fn between(spots: &[Spot], near: Option<Near>) -> Vec<(String, Amount)> {
    use Amount::*;
    let mut rows: Vec<(String, Amount)> = Vec::new();
    let mut put = |label: &str, v| rows.push((label.into(), v));
    match spots {
        [] => {}
        [a] => {
            match a.kind {
                Kinds::Round { radius, .. } | Kinds::Pipe { radius, .. } | Kinds::Ball { radius } => {
                    put("Radius", Mm(radius));
                    put("Diameter", Mm(radius * 2.0));
                }
                Kinds::Ring { major, minor, .. } => {
                    put("Radius of the ring", Mm(major));
                    put("Radius of the tube", Mm(minor));
                }
                Kinds::Cone { angle, .. } => put("Angle of the cone", Degrees(angle)),
                _ => {}
            }
            match a.what {
                What::Edge(..) => put("Length", Mm(a.size)),
                What::Point => {}
                _ => {
                    put("Area", Mm2(a.size));
                    put("Around it", Mm(a.rim));
                }
            }
            if !matches!(a.what, What::Edge(..)) {
                ["X", "Y", "Z"].iter().zip(a.point.to_array()).for_each(|(l, v)| put(l, Mm(v)));
            }
        }
        [a, b] => {
            if !a.what.same(&b.what) {
                pair(a, b, near, &mut put);
            }
            let by = b.point - a.point;
            let round = |k: Kinds| matches!(k, Kinds::Round { .. });
            put(if round(a.kind) && round(b.kind) { "Between the middles" } else { "Between the points" }, Mm(by.length()));
            ["Along X", "Along Y", "Along Z"].iter().zip(by.to_array()).for_each(|(l, v)| put(l, Mm(v.abs())));
        }
        _ => {}
    }
    if spots.len() > 1 && !matches!(spots, [a, b] if a.what.same(&b.what)) {
        let total = |face: bool| {
            let own: Vec<f64> = spots.iter().filter(|s| s.what.is_face() == face && !matches!(s.what, What::Point)).map(|s| s.size).collect();
            (own.len() > 1 || own.len() == 1 && spots.len() > 2).then(|| own.iter().sum::<f64>())
        };
        total(false).iter().for_each(|v| put("Total length", Mm(*v)));
        total(true).iter().for_each(|v| put("Total area", Mm2(*v)));
    }
    rows
}

/// How two different things lie to each other.
fn pair(a: &Spot, b: &Spot, near: Option<Near>, put: &mut impl FnMut(&str, Amount)) {
    use Amount::*;
    use Kinds::*;
    // Sides that meet have an angle. That they touch is no news.
    let meet = a.what.body() == b.what.body() && near.is_some_and(|n| n.gap == 0.0);
    if let Some(n) = near.filter(|_| !meet) {
        put("Nearest", Mm(n.gap));
    }
    // Between two directions without a front and a back.
    let fold = |d: DVec3, e: DVec3| d.cross(e).length().atan2(d.dot(e).abs()).to_degrees();
    // As good as parallel: there is a distance. The angle is told if there is one.
    let (even, slight) = (|x: f64| x < 0.1, |x: f64| x > 0.005);
    let by = b.middle - a.middle;
    match (a.kind, b.kind) {
        (Flat { normal: n }, Flat { normal: m }) => {
            let off = fold(n, m);
            if even(off) {
                put("Between the faces", Mm(by.dot(n).abs()));
            }
            if slight(off) {
                put("Angle", Degrees(180.0 - n.angle_between(m).to_degrees()));
            }
        }
        (Line { dir: d }, Line { dir: e }) => {
            let off = fold(d, e);
            if even(off) {
                put("Between the edges", Mm(by.reject_from(d).length()));
            }
            if slight(off) {
                put("Angle", Degrees(off));
            }
        }
        (Line { dir: d }, Flat { normal: n }) | (Flat { normal: n }, Line { dir: d }) => {
            let off = 90.0 - fold(d, n);
            if even(off) {
                put("To the face", Mm(by.dot(n).abs()));
            }
            if slight(off) {
                put("Angle", Degrees(off));
            }
        }
        (Flat { normal: n }, k) | (k, Flat { normal: n }) => match k {
            Free => {}
            Ball { .. } | Ring { .. } => put("Middle to the face", Mm(by.dot(n).abs())),
            Pipe { axis, .. } | Cone { axis, .. } => {
                let off = 90.0 - fold(axis, n);
                if even(off) {
                    put("Axis to the face", Mm(by.dot(n).abs()));
                }
                if slight(off) {
                    put("Angle of the axis", Degrees(off));
                }
            }
            _ => {
                put("To the face", Mm(by.dot(n).abs()));
                if let Some(off) = k.axis().map(|d| fold(d, n)).filter(|v| slight(*v)) {
                    put("Angle", Degrees(off));
                }
            }
        },
        (Line { dir: d }, k) | (k, Line { dir: d }) => match k {
            Free => {}
            Ball { .. } | Ring { .. } => put("Middle to the edge", Mm(by.reject_from(d).length())),
            Pipe { axis, .. } | Cone { axis, .. } => {
                let off = fold(axis, d);
                if even(off) {
                    put("Axis to the edge", Mm(by.reject_from(d).length()));
                }
                if slight(off) {
                    put("Angle to the axis", Degrees(off));
                }
            }
            _ => put("To the edge", Mm(by.reject_from(d).length())),
        },
        (Ball { .. }, Ball { .. }) => put("Between the middles", Mm(by.length())),
        (j, k) => {
            if let (Some(d), Some(e)) = (j.axis(), k.axis()) {
                let off = fold(d, e);
                if even(off) {
                    put("Between the axes", Mm(by.reject_from(d).length()));
                }
                if slight(off) {
                    put("Angle of the axes", Degrees(off));
                }
            }
        }
    }
}
