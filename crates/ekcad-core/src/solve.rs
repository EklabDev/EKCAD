//! Finds positions that satisfy every rule of a sketch, moving things as little
//! as possible, and tells what is still free to move.

use crate::sketch::{Form, Id, Link, Sketch, is_built_in};
use glam::DVec2;
use std::collections::{HashMap, HashSet};
use std::ops::{Add, Mul, Sub};

/// A number together with how it changes with up to eight unknowns.
#[derive(Clone, Copy)]
struct Num {
    v: f64,
    g: [f64; 8],
}
impl Num {
    fn map(self, v: f64, slope: f64) -> Self {
        Self { v, g: self.g.map(|g| g * slope) }
    }
    fn sqrt(self) -> Self {
        // Kept away from zero, where the slope would be infinite.
        let r = self.v.max(1e-18).sqrt();
        self.map(r, 0.5 / r)
    }
    fn recip(self) -> Self {
        self.map(1.0 / self.v, -1.0 / (self.v * self.v))
    }
    fn plus(self, k: f64) -> Self {
        Self { v: self.v + k, ..self }
    }
    fn times(self, k: f64) -> Self {
        self.map(self.v * k, k)
    }
}
impl Add for Num {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        Self { v: self.v + o.v, g: std::array::from_fn(|i| self.g[i] + o.g[i]) }
    }
}
impl Sub for Num {
    type Output = Self;
    fn sub(self, o: Self) -> Self {
        self + o.times(-1.0)
    }
}
impl Mul for Num {
    type Output = Self;
    fn mul(self, o: Self) -> Self {
        Self { v: self.v * o.v, g: std::array::from_fn(|i| self.g[i] * o.v + o.g[i] * self.v) }
    }
}
#[derive(Clone, Copy)]
struct Vec2 {
    x: Num,
    y: Num,
}
impl Sub for Vec2 {
    type Output = Self;
    fn sub(self, o: Self) -> Self {
        Self { x: self.x - o.x, y: self.y - o.y }
    }
}
impl Vec2 {
    fn dot(self, o: Self) -> Num {
        self.x * o.x + self.y * o.y
    }
    fn cross(self, o: Self) -> Num {
        self.x * o.y - self.y * o.x
    }
    fn length(self) -> Num {
        self.dot(self).sqrt()
    }
}

/// One rule in terms of the unknowns. `usize::MAX` marks something fixed.
struct Equation {
    rule: Id,
    kind: Kind,
    /// Places of the x coordinates; y follows directly. The last may be radii.
    points: Vec<Slot>,
    radii: Vec<Slot>,
    /// Which side something is on, taken from where it is at the start.
    side: f64,
    /// Turns an angle into something comparable to a length.
    reach: f64,
    target: Option<Id>,
}
#[derive(Clone, Copy)]
struct Slot {
    at: usize,
    fixed: [f64; 2],
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Same,
    SameX,
    SameY,
    /// Two points along x or y, at a distance.
    AcrossX,
    AcrossY,
    Apart,
    OnLine,
    OnCircle,
    OnArc,
    Parallel,
    Perpendicular,
    Angle { flip: bool },
    TangentLineCircle,
    TangentLineArc,
    /// Corner, centre, and the two ends of a line.
    TangentLineAt,
    TangentRound,
    /// Corner and two centres.
    TangentRoundAt,
    EqualLines,
    RadiusIs,
    ArcRadiusIs,
    EqualRadii,
    EqualArcs,
    EqualCircleArc,
    GapLines,
    GapRadii,
    ArcEnds,
    Symmetric,
    Middle,
    Stay,
    /// A radius, or the height of a point over a line.
    Held(f64),
    /// First, second and centre, with the cosine and sine of the angle.
    Turned(f64, f64),
    Shifted(f64, f64),
}

struct System {
    n: usize,
    points: HashMap<Id, usize>,
    radii: HashMap<Id, usize>,
    equations: Vec<Equation>,
    /// Parts of the sketch that have nothing to do with each other. They are
    /// solved one by one, since the work grows much faster than their size.
    pieces: Vec<Piece>,
    /// Where each unknown is within its piece.
    local: Vec<usize>,
}

#[derive(Default)]
struct Piece {
    unknowns: Vec<usize>,
    equations: Vec<usize>,
}

/// One line of the system: its value and its slopes.
struct Row {
    equation: usize,
    r: f64,
    g: Vec<(usize, f64)>,
}

impl System {
    fn new(s: &Sketch) -> Self {
        let mut n = 0;
        let mut points = HashMap::new();
        for (id, _) in s.points.iter().filter(|p| !is_built_in(p.0)) {
            points.insert(id, n);
            n += 2;
        }
        let mut radii = HashMap::new();
        for (id, c) in s.curves.iter() {
            if matches!(c.form, Form::Circle { .. }) {
                radii.insert(id, n);
                n += 1;
            }
        }
        let mut all = Self { n, points, radii, equations: vec![], pieces: vec![], local: vec![0; n] };
        for (_, c) in s.curves.iter() {
            if let Form::Arc { center, a, b } = c.form {
                all.push(s, 0, Kind::ArcEnds, &[center, a, b], &[], 1.0, false);
            }
        }
        for (id, r) in s.rules.iter() {
            if r.size.as_ref().is_none_or(|s| !s.driven) {
                all.add(s, id, &r.link);
            }
        }
        all.take_apart();
        all
    }

    fn take_apart(&mut self) {
        fn root(of: &mut [usize], mut i: usize) -> usize {
            while of[i] != i {
                of[i] = of[of[i]];
                i = of[i];
            }
            i
        }
        let unknowns = |e: &Equation| {
            let points = e.points.iter().filter(|s| s.at != usize::MAX).flat_map(|s| [s.at, s.at + 1]);
            points.chain(e.radii.iter().map(|s| s.at).filter(|a| *a != usize::MAX)).collect::<Vec<usize>>()
        };
        let mut of: Vec<usize> = (0..self.n).collect();
        for e in &self.equations {
            let all = unknowns(e);
            for w in all.windows(2) {
                let (a, b) = (root(&mut of, w[0]), root(&mut of, w[1]));
                of[a.max(b)] = a.min(b);
            }
        }
        // Rules between things that cannot move are a piece of their own.
        let mut number: HashMap<Option<usize>, usize> = HashMap::new();
        for (i, e) in self.equations.iter().enumerate() {
            let key = unknowns(e).first().map(|u| root(&mut of, *u));
            let k = *number.entry(key).or_insert(self.pieces.len());
            if k == self.pieces.len() {
                self.pieces.push(Piece::default());
            }
            self.pieces[k].equations.push(i);
        }
        for u in 0..self.n {
            if let Some(k) = number.get(&Some(root(&mut of, u))) {
                self.local[u] = self.pieces[*k].unknowns.len();
                self.pieces[*k].unknowns.push(u);
            }
        }
    }

    fn push(&mut self, s: &Sketch, rule: Id, kind: Kind, points: &[Id], radii: &[Id], side: f64, dimension: bool) {
        let places: Vec<DVec2> = points.iter().map(|p| s.at(*p)).collect();
        let span = places.iter().flat_map(|a| places.iter().map(move |b| a.distance(*b))).fold(0.0, f64::max);
        let slot = |p: &Id| Slot { at: self.points.get(p).copied().unwrap_or(usize::MAX), fixed: s.at(*p).to_array() };
        let radius = |c: &Id| Slot { at: self.radii.get(c).copied().unwrap_or(usize::MAX), fixed: [s.round(*c).map_or(0.0, |r| r.1); 2] };
        self.equations.push(Equation {
            rule,
            kind,
            points: points.iter().map(slot).collect(),
            radii: radii.iter().map(radius).collect(),
            side: if side < 0.0 { -1.0 } else { 1.0 },
            reach: span.clamp(1.0, 1000.0),
            target: dimension.then_some(rule),
        });
    }

    fn add(&mut self, s: &Sketch, id: Id, link: &Link) {
        let line = |c: Id| s.ends(c).filter(|_| s.form(c).is_line());
        let arc = |c: Id| match s.form(c) {
            Form::Arc { center, a, .. } => Some((*center, *a)),
            _ => None,
        };
        let side = |a: Id, b: Id, p: Id| (s.at(b) - s.at(a)).perp_dot(s.at(p) - s.at(a));
        let mut put = |kind, points: &[Id], radii: &[Id], side: f64, d: bool| self.push(s, id, kind, points, radii, side, d);
        match *link {
            Link::Coincident(p, q) => put(Kind::Same, &[p, q], &[], 1.0, false),
            Link::Horizontal(p, q) => put(Kind::SameY, &[p, q], &[], 1.0, false),
            Link::Vertical(p, q) => put(Kind::SameX, &[p, q], &[], 1.0, false),
            Link::Fixed(p, _) => put(Kind::Stay, &[p], &[], 1.0, false),
            Link::Held(c, v) => match (arc(c), s.ends(c), s.center(c)) {
                (Some((m, _)), Some((a, b)), _) => put(Kind::Held(v), &[a, b, m], &[], 1.0, false),
                (None, _, Some(_)) => put(Kind::Held(v), &[], &[c], 1.0, false),
                _ => {}
            },
            Link::Turned(p, q, m, by) => put(Kind::Turned(by.cos(), by.sin()), &[p, q, m], &[], 1.0, false),
            Link::Shifted(p, q, by) => put(Kind::Shifted(by.x, by.y), &[p, q], &[], 1.0, false),
            Link::Distance(p, q) => put(Kind::Apart, &[p, q], &[], 1.0, true),
            Link::Across(p, q) => put(Kind::AcrossX, &[p, q], &[], s.at(q).x - s.at(p).x, true),
            Link::Up(p, q) => put(Kind::AcrossY, &[p, q], &[], s.at(q).y - s.at(p).y, true),
            Link::On(p, c) => match (line(c), arc(c), s.center(c)) {
                (Some((a, b)), ..) => put(Kind::OnLine, &[a, b, p], &[], 1.0, false),
                (_, Some((m, a)), _) => put(Kind::OnArc, &[m, a, p], &[], 1.0, false),
                (.., Some(m)) => put(Kind::OnCircle, &[m, p], &[c], 1.0, false),
                _ => {}
            },
            Link::ToLine(p, c) => {
                if let Some((a, b)) = line(c) {
                    put(Kind::OnLine, &[a, b, p], &[], side(a, b, p), true);
                }
            }
            Link::Midpoint(p, c) => {
                if let Some((a, b)) = line(c) {
                    put(Kind::Middle, &[p, a, b], &[], 1.0, false);
                }
            }
            Link::Symmetric(p, q, c) => {
                if let Some((a, b)) = line(c) {
                    put(Kind::Symmetric, &[p, q, a, b], &[], 1.0, false);
                }
            }
            Link::Parallel(c, d) | Link::Perpendicular(c, d) | Link::Angle(c, d, _) => {
                if let (Some((a, b)), Some((p, q))) = (line(c), line(d)) {
                    let (u, mut v) = (s.at(b) - s.at(a), s.at(q) - s.at(p));
                    let (kind, dimension) = match link {
                        Link::Parallel(..) => (Kind::Parallel, false),
                        Link::Perpendicular(..) => (Kind::Perpendicular, false),
                        Link::Angle(_, _, flip) => {
                            v *= if *flip { -1.0 } else { 1.0 };
                            (Kind::Angle { flip: *flip }, true)
                        }
                        _ => unreachable!(),
                    };
                    put(kind, &[a, b, p, q], &[], u.perp_dot(v), dimension);
                }
            }
            Link::Radius(c) | Link::Diameter(c) => match (arc(c), s.center(c)) {
                (Some((m, a)), _) => put(Kind::ArcRadiusIs, &[m, a], &[], 1.0, true),
                (_, Some(_)) => put(Kind::RadiusIs, &[], &[c], 1.0, true),
                _ => {}
            },
            Link::Concentric(c, d) => {
                if let (Some(m), Some(n)) = (s.center(c), s.center(d)) {
                    put(Kind::Same, &[m, n], &[], 1.0, false);
                }
            }
            Link::Equal(c, d) => match (line(c), line(d), arc(c), arc(d)) {
                (Some((a, b)), Some((p, q)), ..) => put(Kind::EqualLines, &[a, b, p, q], &[], 1.0, false),
                (_, _, Some((m, a)), Some((n, b))) => put(Kind::EqualArcs, &[m, a, n, b], &[], 1.0, false),
                (_, _, Some((m, a)), None) if s.center(d).is_some() => put(Kind::EqualCircleArc, &[m, a], &[d], 1.0, false),
                (_, _, None, Some((m, a))) if s.center(c).is_some() => put(Kind::EqualCircleArc, &[m, a], &[c], 1.0, false),
                (None, None, None, None) => put(Kind::EqualRadii, &[], &[c, d], 1.0, false),
                _ => {}
            },
            Link::Gap(c, d) => match (line(c), line(d)) {
                (Some((a, b)), Some((p, _))) => put(Kind::GapLines, &[a, b, p], &[], side(a, b, p), true),
                _ => {
                    let (Some((_, r)), Some((_, q))) = (s.round(c), s.round(d)) else { return };
                    let side = r - q;
                    // An arc's radius is written as a centre and an end.
                    let mut points = vec![];
                    let mut radii = vec![];
                    for c in [c, d] {
                        match arc(c) {
                            Some((m, a)) => points.extend([m, a]),
                            None => radii.push(c),
                        }
                    }
                    // A circle comes after an arc, so the sign may have to turn.
                    let swapped = arc(c).is_none() && arc(d).is_some();
                    put(Kind::GapRadii, &points, &radii, if swapped { -side } else { side }, true);
                }
            },
            Link::Tangent(c, d) => {
                // A line comes first, and an arc comes before a circle.
                let (l, m) = if line(d).is_some() || line(c).is_none() && arc(c).is_none() { (d, c) } else { (c, d) };
                let corner = s.shared_end(l, m).map(|e| e.0);
                match (line(l), s.center(m)) {
                    (Some((a, b)), Some(center)) => match (corner, arc(m)) {
                        (Some(p), _) => put(Kind::TangentLineAt, &[p, center, a, b], &[], 1.0, false),
                        (None, Some((_, e))) => put(Kind::TangentLineArc, &[a, b, center, e], &[], side(a, b, center), false),
                        (None, None) => put(Kind::TangentLineCircle, &[a, b, center], &[m], side(a, b, center), false),
                    },
                    _ => {
                        let (Some(o), Some(q)) = (s.center(l), s.center(m)) else { return };
                        if let Some(p) = corner {
                            return put(Kind::TangentRoundAt, &[p, o, q], &[], 1.0, false);
                        }
                        let (r1, r2) = (s.round(l).unwrap().1, s.round(m).unwrap().1);
                        let gap = s.at(o).distance(s.at(q));
                        // Side by side, or one inside the other: whichever is closer to now.
                        let outside = (gap - (r1 + r2)).abs() <= (gap - (r1 - r2).abs()).abs();
                        let mut points = vec![o, q];
                        let mut radii = vec![];
                        for c in [l, m] {
                            match arc(c) {
                                Some((_, a)) => points.push(a),
                                None => radii.push(c),
                            }
                        }
                        put(Kind::TangentRound, &points, &radii, if outside { 1.0 } else { -1.0 }, false);
                    }
                }
            }
        }
    }

    fn start(&self, s: &Sketch) -> Vec<f64> {
        let mut x = vec![0.0; self.n];
        for (id, at) in &self.points {
            let p = s.at(*id);
            (x[*at], x[*at + 1]) = (p.x, p.y);
        }
        for (id, at) in &self.radii {
            x[*at] = s.round(*id).unwrap().1;
        }
        x
    }

    fn finish(&self, s: &mut Sketch, x: &[f64]) {
        for (id, p) in &mut s.points.0 {
            if let Some(at) = self.points.get(id) {
                *p = DVec2::new(x[*at], x[*at + 1]);
            }
        }
        for (id, c) in &mut s.curves.0 {
            if let (Form::Circle { radius, .. }, Some(at)) = (&mut c.form, self.radii.get(id)) {
                *radius = x[*at];
            }
        }
    }

    fn rows(&self, x: &[f64], values: &HashMap<Id, f64>) -> Vec<Row> {
        self.rows_of(&(0..self.equations.len()).collect::<Vec<_>>(), x, values)
    }

    fn rows_of(&self, equations: &[usize], x: &[f64], values: &HashMap<Id, f64>) -> Vec<Row> {
        let mut out = Vec::with_capacity(equations.len() * 2);
        for &index in equations {
            let e = &self.equations[index];
            let mut names = [usize::MAX; 8];
            let mut used = 0;
            let mut num = |at: usize, fixed: f64| {
                let mut g = [0.0; 8];
                if at == usize::MAX {
                    return Num { v: fixed, g };
                }
                names[used] = at;
                g[used] = 1.0;
                used += 1;
                Num { v: x[at], g }
            };
            let next = |s: &Slot, k: usize| if s.at == usize::MAX { usize::MAX } else { s.at + k };
            let p: Vec<Vec2> = e.points.iter().map(|s| Vec2 { x: num(next(s, 0), s.fixed[0]), y: num(next(s, 1), s.fixed[1]) }).collect();
            let r: Vec<Num> = e.radii.iter().map(|s| num(s.at, s.fixed[0])).collect();
            let target = e.target.and_then(|t| values.get(&t).copied()).unwrap_or(0.0);
            // The distance of a point from a line, positive on its left.
            let off = |a: Vec2, b: Vec2, p: Vec2| (b - a).cross(p - a) * (b - a).length().recip();
            let turn = |v: Num, a: Vec2, b: Vec2| v * (a.length() * b.length()).recip();
            let mut put = |v: Num| {
                let g = (0..8).filter(|&i| names[i] != usize::MAX && v.g[i] != 0.0).map(|i| (names[i], v.g[i])).collect();
                out.push(Row { equation: index, r: v.v, g });
            };
            match e.kind {
                Kind::Same => {
                    put(p[0].x - p[1].x);
                    put(p[0].y - p[1].y);
                }
                Kind::SameX => put(p[0].x - p[1].x),
                Kind::SameY => put(p[0].y - p[1].y),
                Kind::Stay => {
                    put(p[0].x.plus(-e.points[0].fixed[0]));
                    put(p[0].y.plus(-e.points[0].fixed[1]));
                }
                Kind::Held(v) if r.is_empty() => put(off(p[0], p[1], p[2]).plus(-v)),
                Kind::Held(v) => put(r[0].plus(-v)),
                Kind::Turned(c, s) => {
                    let (from, to) = (p[0] - p[2], p[1] - p[2]);
                    put(to.x - (from.x.times(c) - from.y.times(s)));
                    put(to.y - (from.x.times(s) + from.y.times(c)));
                }
                Kind::Shifted(x, y) => {
                    put((p[1].x - p[0].x).plus(-x));
                    put((p[1].y - p[0].y).plus(-y));
                }
                Kind::AcrossX => put((p[1].x - p[0].x).times(e.side).plus(-target)),
                Kind::AcrossY => put((p[1].y - p[0].y).times(e.side).plus(-target)),
                Kind::Apart => put((p[0] - p[1]).length().plus(-target)),
                Kind::OnLine | Kind::GapLines => put(off(p[0], p[1], p[2]).times(e.side).plus(-target)),
                Kind::OnCircle => put((p[1] - p[0]).length() - r[0]),
                Kind::OnArc => put((p[2] - p[0]).length() - (p[1] - p[0]).length()),
                Kind::Parallel | Kind::Perpendicular | Kind::Angle { .. } => {
                    let (u, v) = (p[1] - p[0], p[3] - p[2]);
                    let (cross, dot) = (turn(u.cross(v), u, v), turn(u.dot(v), u, v));
                    put(match e.kind {
                        Kind::Parallel => cross,
                        Kind::Perpendicular => dot,
                        Kind::Angle { flip } => {
                            let k = if flip { -1.0 } else { 1.0 };
                            let (cross, dot) = (cross.times(k * e.side), dot.times(k));
                            let angle = cross.v.atan2(dot.v);
                            let slope = Num { v: angle, g: std::array::from_fn(|i| cross.g[i] * dot.v - dot.g[i] * cross.v) };
                            let gap = angle - target.to_radians();
                            slope.plus(gap.sin().atan2(gap.cos()) - angle)
                        }
                        _ => unreachable!(),
                    }
                    .times(e.reach))
                }
                Kind::TangentLineCircle => put(off(p[0], p[1], p[2]).times(e.side) - r[0]),
                Kind::TangentLineArc => put(off(p[0], p[1], p[2]).times(e.side) - (p[3] - p[2]).length()),
                Kind::TangentLineAt => {
                    let (u, v) = (p[1] - p[0], p[3] - p[2]);
                    put(turn(u.dot(v), u, v).times(e.reach));
                }
                Kind::TangentRoundAt => {
                    let (u, v) = (p[1] - p[0], p[2] - p[0]);
                    put(turn(u.cross(v), u, v).times(e.reach));
                }
                Kind::TangentRound => {
                    let gap = (p[0] - p[1]).length();
                    // Arc ends follow the centres in the same order; circles fill the rest.
                    let mut radii = r.clone();
                    if e.points.len() == 4 {
                        radii = vec![(p[2] - p[0]).length(), (p[3] - p[1]).length()];
                    } else if e.points.len() == 3 {
                        // One arc, which always comes before a circle.
                        radii.push((p[2] - p[0]).length());
                    }
                    let (a, b) = (radii[0], radii[1]);
                    put(if e.side > 0.0 {
                        gap - (a + b)
                    } else if a.v > b.v {
                        gap - (a - b)
                    } else {
                        gap - (b - a)
                    });
                }
                Kind::EqualLines => put((p[1] - p[0]).length() - (p[3] - p[2]).length()),
                Kind::RadiusIs => put(r[0].plus(-target)),
                Kind::ArcRadiusIs => put((p[1] - p[0]).length().plus(-target)),
                Kind::EqualRadii => put(r[0] - r[1]),
                Kind::EqualArcs => put((p[1] - p[0]).length() - (p[3] - p[2]).length()),
                Kind::EqualCircleArc => put((p[1] - p[0]).length() - r[0]),
                Kind::GapRadii => {
                    let mut radii: Vec<Num> = p.chunks_exact(2).map(|c| (c[1] - c[0]).length()).collect();
                    radii.extend(&r);
                    put((radii[0] - radii[1]).times(e.side).plus(-target));
                }
                Kind::ArcEnds => put((p[1] - p[0]).length() - (p[2] - p[0]).length()),
                Kind::Symmetric => {
                    let (u, v) = (p[3] - p[2], p[1] - p[0]);
                    let half = Vec2 { x: (p[0].x + p[1].x).times(0.5), y: (p[0].y + p[1].y).times(0.5) };
                    put(u.dot(v) * u.length().recip());
                    put(off(p[2], p[3], half));
                }
                Kind::Middle => {
                    put(p[0].x - (p[1].x + p[2].x).times(0.5));
                    put(p[0].y - (p[1].y + p[2].y).times(0.5));
                }
            }
        }
        out
    }

    /// Which side of a smooth joint each round curve is on.
    fn sides(&self, x: &[f64]) -> Vec<bool> {
        let at = |s: &Slot| if s.at == usize::MAX { DVec2::from_array(s.fixed) } else { DVec2::new(x[s.at], x[s.at + 1]) };
        let side = |e: &Equation| {
            let p: Vec<DVec2> = e.points.iter().map(at).collect();
            match e.kind {
                Kind::TangentLineAt => Some((p[3] - p[2]).perp_dot(p[1] - p[0]) > 0.0),
                Kind::TangentRoundAt => Some((p[1] - p[0]).dot(p[2] - p[0]) > 0.0),
                _ => None,
            }
        };
        self.equations.iter().filter_map(side).collect()
    }

    /// Moves `x` to a solution. `slow` unknowns resist being moved.
    fn settle(&self, x: &mut Vec<f64>, values: &HashMap<Id, f64>, slow: &HashSet<usize>) -> bool {
        self.pieces.iter().fold(true, |all, p| self.settle_piece(p, x, values, slow) && all)
    }

    fn settle_piece(&self, piece: &Piece, x: &mut Vec<f64>, values: &HashMap<Id, f64>, slow: &HashSet<usize>) -> bool {
        let n = piece.unknowns.len();
        let worst = |rows: &[Row]| rows.iter().map(|r| r.r.abs()).fold(0.0, f64::max);
        let total = |rows: &[Row]| rows.iter().map(|r| r.r * r.r).sum::<f64>();
        let mut rows = self.rows_of(&piece.equations, x, values);
        let mut damping = 1e-6;
        for _ in 0..80 {
            if worst(&rows) < 1e-10 {
                return true;
            }
            let mut a = vec![0.0; n * n];
            let mut b = vec![0.0; n];
            for r in &rows {
                for &(i, gi) in &r.g {
                    let i = self.local[i];
                    b[i] -= gi * r.r;
                    for &(j, gj) in &r.g {
                        let j = self.local[j];
                        a[i * n + j] += gi * gj;
                    }
                }
            }
            for i in 0..n {
                a[i * n + i] += damping * if slow.contains(&piece.unknowns[i]) { 1e4 } else { 1.0 };
            }
            let step = cholesky(&mut a, b, n);
            let better = step.and_then(|d| {
                let mut next = x.clone();
                piece.unknowns.iter().zip(d).for_each(|(u, d)| next[*u] += d);
                let new = self.rows_of(&piece.equations, &next, values);
                (total(&new) < total(&rows)).then_some((next, new))
            });
            match better {
                Some((next, new)) => {
                    *x = next;
                    rows = new;
                    damping = (damping * 0.1).max(1e-9);
                }
                None => {
                    damping *= 10.0;
                    if damping > 1e6 {
                        break;
                    }
                }
            }
        }
        worst(&rows) < 1e-7
    }
}

/// Solves a x = b for a positive matrix. None if it is not.
pub(crate) fn cholesky(a: &mut [f64], mut b: Vec<f64>, n: usize) -> Option<Vec<f64>> {
    for j in 0..n {
        let mut d = a[j * n + j];
        for k in 0..j {
            d -= a[j * n + k] * a[j * n + k];
        }
        if d <= 0.0 || !d.is_finite() {
            return None;
        }
        let d = d.sqrt();
        a[j * n + j] = d;
        for i in j + 1..n {
            let (head, tail) = a.split_at(i * n);
            let (rj, ri) = (&head[j * n..j * n + j], &tail[..j]);
            let sum: f64 = rj.iter().zip(ri).map(|(x, y)| x * y).sum();
            a[i * n + j] = (a[i * n + j] - sum) / d;
        }
    }
    for i in 0..n {
        for k in 0..i {
            b[i] -= a[i * n + k] * b[k];
        }
        b[i] /= a[i * n + i];
    }
    for i in (0..n).rev() {
        for k in i + 1..n {
            b[i] -= a[k * n + i] * b[k];
        }
        b[i] /= a[i * n + i];
    }
    Some(b)
}

/// Tells whether two states of a sketch have all smooth joints the same way round.
pub fn same_sides(a: &Sketch, b: &Sketch) -> bool {
    let (s, t) = (System::new(a), System::new(b));
    s.sides(&s.start(a)) == t.sides(&t.start(b))
}

/// Makes the sketch obey its rules. If that is impossible the sketch stays as
/// it was, and the rules that could not be met are returned.
pub fn solve(s: &mut Sketch, values: &HashMap<Id, f64>, held: &[Id]) -> Result<(), Vec<Id>> {
    let system = System::new(s);
    let mut x = system.start(s);
    let slow: HashSet<usize> = held
        .iter()
        .flat_map(|p| system.points.get(p).map(|a| [*a, a + 1]).into_iter().flatten().chain(system.radii.get(p).copied()))
        .collect();
    // A dimension that changes a lot is walked there, so shapes do not flip over.
    let now: HashMap<Id, f64> = values.keys().map(|id| (*id, s.measure(&s.rules.get(*id).unwrap().link))).collect();
    let jump = values.iter().map(|(id, v)| (v - now[id]).abs() / v.max(now[id]).max(1.0)).fold(0.0, f64::max);
    let steps = if held.is_empty() { (jump * 12.0).ceil().clamp(1.0, 12.0) as usize } else { 1 };
    // Rules only know radii.
    let scale = |id: &Id| if matches!(s.rules.get(*id).unwrap().link, Link::Diameter(_)) { 0.5 } else { 1.0 };
    for i in 1..=steps {
        let t = i as f64 / steps as f64;
        let part: HashMap<Id, f64> = values.iter().map(|(id, v)| (*id, (now[id] + (v - now[id]) * t) * scale(id))).collect();
        // Stops on the way may be impossible although the end is not.
        if !system.settle(&mut x, &part, &slow) && i == steps {
            let rows = system.rows(&x, &part);
            let mut bad: Vec<Id> = rows.iter().filter(|r| r.r.abs() > 1e-4).map(|r| system.equations[r.equation].rule).collect();
            bad.retain(|b| *b != 0);
            bad.dedup();
            return Err(bad);
        }
    }
    // A circle turned inside out, or a joint that jumped to the other side of a
    // line, obeys the rules but is not what anyone drew.
    if system.sides(&x) != system.sides(&system.start(s)) || system.radii.values().any(|a| x[*a] < 1e-6) {
        return Err(vec![]);
    }
    system.finish(s, &x);
    Ok(())
}

/// What the rules of a solved sketch leave open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Freedom {
    /// In how many independent ways something can still move.
    pub left: usize,
    /// Points that cannot move, and circles whose size cannot change.
    pub settled: HashSet<Id>,
    /// Rules that say nothing new.
    pub extra: Vec<Id>,
}

pub fn freedom(s: &Sketch, values: &HashMap<Id, f64>) -> Freedom {
    let system = System::new(s);
    let x = system.start(s);
    let mut news: HashMap<Id, bool> = HashMap::new();
    let (mut held, mut found) = (vec![0.0; system.n], 0);
    for piece in &system.pieces {
        let mut basis: Vec<Vec<f64>> = Vec::new();
        for row in system.rows_of(&piece.equations, &x, values) {
            let mut v = vec![0.0; piece.unknowns.len()];
            row.g.iter().for_each(|(i, g)| v[system.local[*i]] += g);
            let size = v.iter().map(|a| a * a).sum::<f64>().sqrt();
            for _ in 0..2 {
                for b in &basis {
                    let dot: f64 = b.iter().zip(&v).map(|(a, b)| a * b).sum();
                    v.iter_mut().zip(b).for_each(|(v, b)| *v -= dot * b);
                }
            }
            let rest = v.iter().map(|a| a * a).sum::<f64>().sqrt();
            let new = rest > size.max(1e-9) * 1e-6;
            if new {
                v.iter_mut().for_each(|a| *a /= rest);
                basis.push(v);
            }
            *news.entry(system.equations[row.equation].rule).or_default() |= new;
        }
        found += basis.len();
        piece.unknowns.iter().enumerate().for_each(|(i, u)| held[*u] = basis.iter().map(|b| b[i] * b[i]).sum());
    }
    let tied = |i: usize| held[i] > 1.0 - 1e-6;
    let mut settled: HashSet<Id> = s.points.iter().map(|p| p.0).filter(|p| is_built_in(*p)).collect();
    settled.extend(system.points.iter().filter(|(_, a)| tied(**a) && tied(**a + 1)).map(|p| *p.0));
    settled.extend(system.radii.iter().filter(|(_, a)| tied(**a)).map(|p| *p.0));
    let extra = s.rules.iter().map(|r| r.0).filter(|id| news.get(id) == Some(&false)).collect();
    Freedom { left: system.n - found, settled, extra }
}
