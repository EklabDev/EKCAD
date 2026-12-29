//! Turns the curves of a sketch into closed areas, whatever way they cross.

use crate::shape;
use crate::sketch::{Form, Id, Sketch, TOUCH};
use glam::DVec2;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::f64::consts::{PI, TAU};

/// A piece of a curve.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Seg {
    Line { a: DVec2, b: DVec2 },
    /// Turns left when `sweep` is positive. The ends are kept as well, so that
    /// neighbours meet exactly.
    Arc { center: DVec2, radius: f64, from: f64, sweep: f64, a: DVec2, b: DVec2 },
    /// Closely spaced points of a smooth curve.
    Path(Vec<DVec2>),
}

fn polar(angle: f64) -> DVec2 {
    DVec2::from_angle(angle)
}
/// Brings an angle into 0 to 2 pi.
fn wrap(a: f64) -> f64 {
    let w = a.rem_euclid(TAU);
    if w > TAU - 1e-9 { 0.0 } else { w }
}

impl Seg {
    pub fn arc(center: DVec2, a: DVec2, b: DVec2, left: bool) -> Self {
        let from = (a - center).to_angle();
        let turn = (b - center).to_angle() - from;
        let sweep = if left { wrap(turn) } else { -wrap(-turn) };
        let sweep = if sweep == 0.0 { if left { TAU } else { -TAU } } else { sweep };
        Self::Arc { center, radius: center.distance(a), from, sweep, a, b }
    }
    pub fn circle(center: DVec2, radius: f64) -> Self {
        let a = center + DVec2::X * radius;
        Self::Arc { center, radius, from: 0.0, sweep: TAU, a, b: a }
    }
    pub fn start(&self) -> DVec2 {
        match self {
            Self::Line { a, .. } | Self::Arc { a, .. } => *a,
            Self::Path(p) => p[0],
        }
    }
    pub fn end(&self) -> DVec2 {
        match self {
            Self::Line { b, .. } | Self::Arc { b, .. } => *b,
            Self::Path(p) => p[p.len() - 1],
        }
    }
    /// A point of the piece, for `t` from 0 to 1.
    pub fn point(&self, t: f64) -> DVec2 {
        match self {
            Self::Line { a, b } => a.lerp(*b, t),
            Self::Arc { center, radius, from, sweep, .. } => center + polar(from + sweep * t) * *radius,
            Self::Path(p) => {
                let x = t.clamp(0.0, 1.0) * (p.len() - 1) as f64;
                let i = (x as usize).min(p.len() - 2);
                p[i].lerp(p[i + 1], x - i as f64)
            }
        }
    }
    pub fn reversed(&self) -> Self {
        match self {
            Self::Line { a, b } => Self::Line { a: *b, b: *a },
            Self::Arc { center, radius, from, sweep, a, b } => {
                Self::Arc { center: *center, radius: *radius, from: from + sweep, sweep: -sweep, a: *b, b: *a }
            }
            Self::Path(p) => Self::Path(p.iter().rev().copied().collect()),
        }
    }
    /// The part between two places, ending exactly at the given points.
    fn part(&self, t: [f64; 2], a: DVec2, b: DVec2) -> Self {
        match self {
            Self::Line { .. } => Self::Line { a, b },
            Self::Arc { center, radius, from, sweep, .. } => {
                Self::Arc { center: *center, radius: *radius, from: from + sweep * t[0], sweep: sweep * (t[1] - t[0]), a, b }
            }
            Self::Path(p) => {
                let n = (p.len() - 1) as f64;
                let mut out = vec![a];
                out.extend(p.iter().enumerate().filter(|(i, q)| {
                    let at = *i as f64 / n;
                    at > t[0] && at < t[1] && q.distance(a) > TOUCH * 10.0 && q.distance(b) > TOUCH * 10.0
                }).map(|(_, q)| *q));
                out.push(b);
                Self::Path(out)
            }
        }
    }
    /// Points close enough together to draw it.
    pub fn flat(&self) -> Vec<DVec2> {
        match self {
            Self::Line { a, b } => vec![*a, *b],
            Self::Arc { sweep, a, b, .. } => {
                let n = (sweep.abs() / TAU * 120.0).ceil().max(2.0) as usize;
                let mut out: Vec<_> = (0..=n).map(|i| self.point(i as f64 / n as f64)).collect();
                (out[0], out[n]) = (*a, *b);
                out
            }
            Self::Path(p) => p.clone(),
        }
    }
    /// Direction and bend at the start.
    fn departure(&self) -> (f64, f64) {
        match self {
            Self::Line { a, b } => ((*b - *a).to_angle(), 0.0),
            Self::Arc { radius, from, sweep, .. } => (wrap(from + PI / 2.0 * sweep.signum()), sweep.signum() / radius),
            Self::Path(p) => {
                let d = p[1] - p[0];
                if p.len() < 3 {
                    return (d.to_angle(), 0.0);
                }
                let e = p[2] - p[1];
                let bend = d.angle_to(e) * 2.0 / (d.length() + e.length()).max(1e-12);
                // The first chord already leans into the bend; take that out.
                ((d.to_angle()) - bend * d.length() / 2.0, bend)
            }
        }
    }
    fn bounds(&self) -> [DVec2; 2] {
        match self {
            Self::Arc { center, radius, .. } => [*center - *radius, *center + *radius],
            Self::Line { a, b } => [a.min(*b), a.max(*b)],
            Self::Path(p) => [p.iter().copied().reduce(DVec2::min).unwrap(), p.iter().copied().reduce(DVec2::max).unwrap()],
        }
    }
    /// Where on the piece a nearby point is, or None if it is not on it.
    fn locate(&self, p: DVec2) -> Option<f64> {
        let (t, q) = self.nearest(p);
        (q.distance(p) < TOUCH).then_some(t)
    }
    pub fn nearest(&self, p: DVec2) -> (f64, DVec2) {
        match self {
            Self::Line { a, b } => {
                let d = *b - *a;
                let t = ((p - *a).dot(d) / d.length_squared().max(1e-18)).clamp(0.0, 1.0);
                (t, a.lerp(*b, t))
            }
            Self::Arc { center, from, sweep, a, b, .. } => {
                let turn = wrap(((p - *center).to_angle() - from) * sweep.signum()) / sweep.abs();
                if turn <= 1.0 {
                    (turn, self.point(turn))
                } else if p.distance(*a) < p.distance(*b) {
                    (0.0, *a)
                } else {
                    (1.0, *b)
                }
            }
            Self::Path(points) => {
                let n = (points.len() - 1) as f64;
                points
                    .windows(2)
                    .enumerate()
                    .map(|(i, w)| {
                        let (t, q) = Self::Line { a: w[0], b: w[1] }.nearest(p);
                        ((i as f64 + t) / n, q)
                    })
                    .min_by(|x, y| x.1.distance_squared(p).total_cmp(&y.1.distance_squared(p)))
                    .unwrap()
            }
        }
    }
}

/// Where a straight line, given by a point and a direction, meets a circle.
fn line_circle(a: DVec2, d: DVec2, center: DVec2, r: f64) -> Vec<DVec2> {
    let d = d.normalize_or(DVec2::X);
    let foot = a + d * (center - a).dot(d);
    let h = r * r - foot.distance_squared(center);
    // A line that only just touches still counts.
    if h < -1e-7 * r.max(1.0) {
        return vec![];
    }
    let h = h.max(0.0).sqrt();
    if h < 1e-4 { vec![foot] } else { vec![foot - d * h, foot + d * h] }
}

fn circle_circle(c: DVec2, r: f64, d: DVec2, s: f64) -> Vec<DVec2> {
    let gap = c.distance(d);
    if gap < 1e-9 {
        return vec![];
    }
    let along = (gap * gap + r * r - s * s) / (2.0 * gap);
    let h = r * r - along * along;
    if h < -1e-7 * r.max(s).max(1.0) {
        return vec![];
    }
    let u = (d - c) / gap;
    let (foot, h) = (c + u * along, h.max(0.0).sqrt());
    if h < 1e-4 { vec![foot] } else { vec![foot + u.perp() * h, foot - u.perp() * h] }
}

/// Points where two pieces cross or touch.
pub fn crossings(s: &Seg, t: &Seg) -> Vec<DVec2> {
    let (a, b) = (s.bounds(), t.bounds());
    if (0..2).any(|k| a[0][k] > b[1][k] + TOUCH || b[0][k] > a[1][k] + TOUCH) {
        return vec![];
    }
    let mut out = match (s, t) {
        (Seg::Path(p), other) | (other, Seg::Path(p)) => {
            p.windows(2).flat_map(|w| crossings(&Seg::Line { a: w[0], b: w[1] }, other)).collect()
        }
        (Seg::Line { a, b }, Seg::Line { a: c, b: d }) => {
            let (u, v) = (*b - *a, *d - *c);
            let k = u.perp_dot(v);
            if k.abs() < 1e-9 * u.length() * v.length() { vec![] } else { vec![*a + u * ((*c - *a).perp_dot(v) / k)] }
        }
        (Seg::Line { a, b }, Seg::Arc { center, radius, .. }) | (Seg::Arc { center, radius, .. }, Seg::Line { a, b }) => {
            line_circle(*a, *b - *a, *center, *radius)
        }
        (Seg::Arc { center, radius, .. }, Seg::Arc { center: d, radius: r, .. }) => circle_circle(*center, *radius, *d, *r),
    };
    // Ends that lie on the other piece also cover pieces on top of each other.
    out.extend([s.start(), s.end()].into_iter().filter(|p| t.locate(*p).is_some()));
    out.extend([t.start(), t.end()].into_iter().filter(|p| s.locate(*p).is_some()));
    out.retain(|p| s.locate(*p).is_some() && t.locate(*p).is_some());
    let mut kept: Vec<DVec2> = vec![];
    for p in out {
        if kept.iter().all(|q| q.distance(p) > TOUCH * 2.0) {
            kept.push(p);
        }
    }
    kept
}

/// Points along a smooth curve that passes through the given ones.
pub fn spline(points: &[DVec2], closed: bool) -> Vec<DVec2> {
    let mut p: Vec<DVec2> = vec![];
    for q in points {
        if p.last().is_none_or(|l| l.distance(*q) > TOUCH) {
            p.push(*q);
        }
    }
    if closed && p.len() > 1 && p[0].distance(p[p.len() - 1]) < TOUCH {
        p.pop();
    }
    if p.len() < 2 {
        return vec![points[0], points[0] + DVec2::splat(TOUCH)];
    }
    let n = p.len();
    if n == 2 {
        return p;
    }
    let spans = if closed { n } else { n - 1 };
    let h: Vec<f64> = (0..spans).map(|i| p[i].distance(p[(i + 1) % n])).collect();
    // Bends at the points, so that direction and bend run on smoothly.
    let mut m = vec![vec![0.0; n]; n];
    let mut r = vec![DVec2::ZERO; n];
    for i in 0..n {
        if !closed && (i == 0 || i == n - 1) {
            m[i][i] = 1.0;
            continue;
        }
        let (before, after) = ((i + n - 1) % n, (i + 1) % n);
        let (g, k) = (h[before], h[i]);
        m[i][before] += g;
        m[i][i] += 2.0 * (g + k);
        m[i][after] += k;
        r[i] = 6.0 * ((p[after] - p[i]) / k - (p[i] - p[before]) / g);
    }
    for i in 0..n {
        for j in i + 1..n {
            let f = m[j][i] / m[i][i];
            if f != 0.0 {
                let top = m[i].clone();
                m[j].iter_mut().zip(&top).for_each(|(a, b)| *a -= f * b);
                r[j] = r[j] - r[i] * f;
            }
        }
    }
    let mut bend = vec![DVec2::ZERO; n];
    for i in (0..n).rev() {
        let sum = (i + 1..n).map(|j| bend[j] * m[i][j]).sum::<DVec2>();
        bend[i] = (r[i] - sum) / m[i][i];
    }
    const STEPS: usize = 12;
    let mut out = vec![p[0]];
    for i in 0..spans {
        let j = (i + 1) % n;
        for k in 1..=STEPS {
            let (b, h) = (k as f64 / STEPS as f64, h[i]);
            let a = 1.0 - b;
            out.push(if k == STEPS {
                p[j]
            } else {
                p[i] * a + p[j] * b + ((a * a * a - a) * bend[i] + (b * b * b - b) * bend[j]) * h * h / 6.0
            });
        }
    }
    out
}

/// Points along a smooth curve pulled toward the given ones.
pub fn control(points: &[DVec2], closed: bool) -> Vec<DVec2> {
    let n = points.len();
    if n < 3 {
        return points.to_vec();
    }
    // Doubled end points make an open curve start and end on them.
    let p: Vec<DVec2> = if closed {
        (0..n + 3).map(|i| points[(i + n - 1) % n]).collect()
    } else {
        let (a, z) = (points[0], points[n - 1]);
        [a * 2.0 - points[1], a].into_iter().chain(points[1..n - 1].iter().copied()).chain([z, z * 2.0 - points[n - 2]]).collect()
    };
    const STEPS: usize = 12;
    let mut out = Vec::new();
    for w in p.windows(4) {
        for k in 0..STEPS {
            let t = k as f64 / STEPS as f64;
            let u = 1.0 - t;
            let b = [u * u * u, 3.0 * t * t * t - 6.0 * t * t + 4.0, 3.0 * u * u * u - 6.0 * u * u + 4.0, t * t * t];
            out.push(w.iter().zip(b).map(|(p, b)| *p * b).sum::<DVec2>() / 6.0);
        }
    }
    out.push(if closed { out[0] } else { points[n - 1] });
    out
}

/// A few of the points of a stroke, such that a smooth curve through them stays
/// within `near` of it. A closed stroke must not repeat its first point.
pub fn fit(stroke: &[DVec2], near: f64, closed: bool) -> Vec<DVec2> {
    let n = stroke.len();
    let mut keep: Vec<usize> = if closed { vec![0, n / 3, 2 * n / 3] } else { vec![0, n - 1] };
    keep.dedup();
    while keep.len() < 60.min(n) {
        let path = spline(&keep.iter().map(|i| stroke[*i]).collect::<Vec<_>>(), closed);
        let gap = |p: DVec2| {
            let near = |w: &[DVec2]| {
                let t = ((p - w[0]).dot(w[1] - w[0]) / (w[1] - w[0]).length_squared().max(1e-12)).clamp(0.0, 1.0);
                p.distance(w[0].lerp(w[1], t))
            };
            path.windows(2).map(near).fold(f64::MAX, f64::min)
        };
        // One more point in every stretch that is off, where it is off the most.
        let mut more = Vec::new();
        for (k, &from) in keep.iter().enumerate() {
            let to = match keep.get(k + 1) {
                Some(to) => *to,
                None if closed => n,
                None => break,
            };
            let worst = (from + 1..to).map(|i| (gap(stroke[i]), i)).max_by(|a, b| a.0.total_cmp(&b.0));
            more.extend(worst.filter(|w| w.0 > near).map(|w| w.1));
        }
        if more.is_empty() {
            break;
        }
        keep.extend(more);
        keep.sort();
    }
    keep.into_iter().map(|i| stroke[i]).collect()
}

/// The pieces a curve consists of. Text that cannot be drawn gives none.
pub fn segs(s: &Sketch, curve: Id) -> Vec<Seg> {
    match s.form(curve) {
        Form::Line { a, b } => vec![Seg::Line { a: s.at(*a), b: s.at(*b) }],
        Form::Circle { center, radius } => vec![Seg::circle(s.at(*center), *radius)],
        Form::Arc { center, a, b } => vec![Seg::arc(s.at(*center), s.at(*a), s.at(*b), true)],
        Form::Spline { through, closed } => {
            vec![Seg::Path(spline(&through.iter().map(|p| s.at(*p)).collect::<Vec<_>>(), *closed))]
        }
        Form::Control { points, closed } => {
            vec![Seg::Path(control(&points.iter().map(|p| s.at(*p)).collect::<Vec<_>>(), *closed))]
        }
        Form::Cast { ends, path } => {
            let mut path = path.clone();
            if let ([a, b], Some(last)) = (&ends[..], path.len().checked_sub(1)) {
                (path[0], path[last]) = (s.at(*a), s.at(*b));
            }
            vec![Seg::Path(path)]
        }
        Form::Text { at, text, font, size } => text_loops(s.at(*at), text, font, *size)
            .iter()
            .flat_map(|l| (0..l.len()).map(|i| Seg::Line { a: l[i], b: l[(i + 1) % l.len()] }))
            .collect(),
    }
}

fn text_loops(at: DVec2, text: &str, font: &str, size: f64) -> Vec<Vec<DVec2>> {
    let letters = shape::outlines(text, font, size).unwrap_or_default();
    letters.into_iter().flatten().map(|l| l.into_iter().map(|p| DVec2::from_array(p) + at).collect()).collect()
}

/// An area bounded by curves, with nothing crossing it.
#[derive(Clone, Debug)]
pub struct Region {
    /// Curves along its outside, sorted.
    pub curves: Vec<Id>,
    /// A place well inside it.
    pub point: DVec2,
    pub area: f64,
    /// Triangles that cover it.
    pub fill: Vec<[DVec2; 3]>,
    /// Set if this is the inked part of a text.
    pub ink: Option<Id>,
}

/// Finds an area again after the sketch has changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RegionRef {
    pub curves: Vec<Id>,
    pub point: DVec2,
    /// Stands for everything inked in one text.
    pub ink: bool,
}

struct Edge {
    curve: Id,
    seg: Seg,
    ends: [usize; 2],
}

/// The closed outside of an area, and the closed outlines of its holes. The
/// outside runs counterclockwise, the holes clockwise.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Loops {
    pub outer: Vec<Seg>,
    pub holes: Vec<Vec<Seg>>,
}

/// All areas of a sketch. Each edge is seen from both sides: side `2 e` runs
/// along it, side `2 e + 1` runs back.
pub struct Outline {
    edges: Vec<Edge>,
    next: Vec<usize>,
    /// Which area is on the left of each side.
    left: Vec<Option<usize>>,
    pub regions: Vec<Region>,
    given: Option<Given>,
}

/// The ink of the bars and of the cells of a pattern.
pub const BARS: Id = Id::MAX;
pub const CELLS: Id = Id::MAX - 1;

/// Areas that were made as they are, and not from curves.
struct Given {
    /// One for each region.
    loops: Vec<Loops>,
    /// The box around each of them.
    boxes: Vec<[DVec2; 2]>,
    bars: usize,
    /// Bars and cells together.
    whole: Vec<Loops>,
}

fn area(p: &[DVec2]) -> f64 {
    (0..p.len()).map(|i| p[i].perp_dot(p[(i + 1) % p.len()])).sum::<f64>() / 2.0
}

fn within(p: DVec2, l: &[DVec2]) -> bool {
    let mut odd = false;
    for (i, a) in l.iter().enumerate() {
        let b = l[(i + 1) % l.len()];
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            odd = !odd;
        }
    }
    odd
}

pub(crate) fn flat(l: &[Seg]) -> Vec<DVec2> {
    l.iter()
        .flat_map(|s| {
            let mut p = s.flat();
            p.pop();
            p
        })
        .collect()
}

/// Covers the space between outlines with triangles, strip by strip.
fn cover(loops: &[Vec<DVec2>]) -> Vec<[DVec2; 3]> {
    let mut heights: Vec<f64> = loops.iter().flatten().map(|p| p.y).collect();
    heights.sort_by(f64::total_cmp);
    heights.dedup_by(|a, b| (*a - *b).abs() < 1e-7);
    let sides: Vec<[DVec2; 2]> =
        loops.iter().flat_map(|l| (0..l.len()).map(|i| [l[i], l[(i + 1) % l.len()]])).filter(|s| s[0].y != s[1].y).collect();
    let mut out = Vec::new();
    for w in heights.windows(2) {
        let middle = (w[0] + w[1]) / 2.0;
        let at = |s: &[DVec2; 2], y: f64| {
            let t = ((y - s[0].y) / (s[1].y - s[0].y)).clamp(0.0, 1.0);
            DVec2::new(s[0].x + (s[1].x - s[0].x) * t, y)
        };
        let mut row: Vec<_> = sides
            .iter()
            .filter(|s| (s[0].y > middle) != (s[1].y > middle))
            .map(|s| (at(s, middle).x, at(s, w[0]), at(s, w[1])))
            .collect();
        row.sort_by(|a, b| a.0.total_cmp(&b.0));
        for pair in row.chunks_exact(2) {
            out.push([pair[0].1, pair[1].1, pair[1].2]);
            out.push([pair[0].1, pair[1].2, pair[0].2]);
        }
    }
    out
}

impl Outline {
    /// The areas of a pattern. All bars go together, and so do all cells.
    pub fn given(bars: Vec<Loops>, cells: Vec<Loops>, whole: Vec<Loops>) -> Self {
        let count = bars.len();
        let loops: Vec<Loops> = bars.into_iter().chain(cells).collect();
        let region = |(i, l): (usize, &Loops)| {
            let flats: Vec<Vec<DVec2>> = std::iter::once(&l.outer).chain(&l.holes).map(|w| flat(w)).collect();
            // There can be thousands of round corners to draw.
            let drawn: Vec<Vec<DVec2>> = std::iter::once(&l.outer).chain(&l.holes).map(|w| crate::voronoi::fine(w)).collect();
            let all: Vec<DVec2> = drawn.iter().flatten().copied().collect();
            let fill: Vec<[DVec2; 3]> = crate::planar::triangles(&drawn).into_iter().map(|t| t.map(|i| all[i as usize])).collect();
            let size = |t: &[DVec2; 3]| (t[1] - t[0]).perp_dot(t[2] - t[0]).abs();
            let point = fill.iter().max_by(|a, b| size(a).total_cmp(&size(b))).map_or(all[0], |t| (t[0] + t[1] + t[2]) / 3.0);
            let ink = if i < count { BARS } else { CELLS };
            Region { curves: vec![ink], point, area: flats.iter().map(|l| area(l)).sum(), fill, ink: Some(ink) }
        };
        let regions: Vec<Region> = loops.iter().enumerate().map(region).collect();
        let boxes = regions.iter().map(|r| crate::planar::bounds(r.fill.iter().flatten()).unwrap_or_default()).collect();
        Self { edges: vec![], next: vec![], left: vec![], regions, given: Some(Given { loops, boxes, bars: count, whole }) }
    }

    /// How many cells a pattern has. None if this is no pattern.
    pub fn cells(&self) -> Option<usize> {
        self.given.as_ref().map(|g| g.loops.len() - g.bars)
    }

    /// The areas that a pattern fills.
    pub fn filled(&self) -> Option<&[Loops]> {
        self.given.as_ref().map(|g| &g.whole[..])
    }

    /// Stands for all bars or all cells of a pattern.
    pub fn part_of_pattern(cells: bool) -> RegionRef {
        RegionRef { curves: vec![if cells { CELLS } else { BARS }], point: DVec2::ZERO, ink: true }
    }

    /// What counts as the drawn shape: all areas, but only the bars of a pattern.
    pub fn drawn(&self) -> Vec<usize> {
        (0..self.given.as_ref().map_or(self.regions.len(), |g| g.bars)).collect()
    }

    pub fn new(s: &Sketch) -> Self {
        let pieces: Vec<(Id, Seg)> =
            s.curves.iter().filter(|(_, c)| !c.construction).flat_map(|(id, _)| segs(s, id).into_iter().map(move |g| (id, g))).collect();
        let mut spots: Vec<DVec2> = Vec::new();
        let mut grid = std::collections::HashMap::<(i64, i64), Vec<usize>>::new();
        let mut spot = |p: DVec2| -> usize {
            let cell = (p / (TOUCH * 4.0)).floor();
            let cell = (cell.x as i64, cell.y as i64);
            for i in -1..=1 {
                for j in -1..=1 {
                    if let Some(k) = grid.get(&(cell.0 + i, cell.1 + j)).and_then(|l| l.iter().find(|k| spots[**k].distance(p) < TOUCH * 3.0)) {
                        return *k;
                    }
                }
            }
            spots.push(p);
            grid.entry(cell).or_default().push(spots.len() - 1);
            spots.len() - 1
        };
        // Cut every piece wherever another one meets it.
        let mut cuts: Vec<Vec<DVec2>> = pieces.iter().map(|(_, g)| vec![g.start(), g.end()]).collect();
        let boxes: Vec<_> = pieces.iter().map(|(_, g)| g.bounds()).collect();
        for i in 0..pieces.len() {
            for j in i + 1..pieces.len() {
                if (0..2).any(|k| boxes[i][0][k] > boxes[j][1][k] + TOUCH || boxes[j][0][k] > boxes[i][1][k] + TOUCH) {
                    continue;
                }
                for p in crossings(&pieces[i].1, &pieces[j].1) {
                    cuts[i].push(p);
                    cuts[j].push(p);
                }
            }
        }
        let mut rough = Vec::new();
        for ((curve, g), cuts) in pieces.iter().zip(cuts) {
            let mut at: Vec<(f64, usize)> = cuts[2..].iter().filter_map(|p| Some((g.locate(*p)?, spot(*p)))).collect();
            let (first, last) = (spot(cuts[0]), spot(cuts[1]));
            at.retain(|(_, v)| *v != first && *v != last);
            at.extend([(0.0, first), (1.0, last)]);
            at.sort_by(|a, b| a.0.total_cmp(&b.0));
            at.dedup_by_key(|a| a.1);
            // A whole circle starts and ends at the same place.
            if at.len() == 1 {
                if matches!(g, Seg::Line { .. }) {
                    continue;
                }
                at = vec![(0.0, first), (1.0, last)];
            }
            for w in at.windows(2) {
                rough.push((*curve, g, [w[0], w[1]]));
            }
        }
        let edges = rough.into_iter().map(|(curve, g, [p, q])| Edge {
            curve,
            seg: g.part([p.0, q.0], spots[p.1], spots[q.1]),
            ends: [p.1, q.1],
        });
        // Where two pieces lie on top of each other, one is enough.
        let mut kept: Vec<Edge> = Vec::new();
        let mut seen = std::collections::HashMap::<[usize; 2], Vec<usize>>::new();
        for e in edges {
            let mut key = e.ends;
            key.sort();
            let list = seen.entry(key).or_default();
            if list.iter().any(|&k| kept[k].seg.nearest(e.seg.point(0.5)).1.distance(e.seg.point(0.5)) < TOUCH * 10.0) {
                continue;
            }
            list.push(kept.len());
            kept.push(e);
        }
        let mut all = Self { edges: kept, next: vec![], left: vec![], regions: vec![], given: None };
        // Pieces that lead nowhere, and bridges between shapes, bound nothing.
        loop {
            let before = all.edges.len();
            let mut degree = vec![0; spots.len()];
            all.edges.iter().flat_map(|e| e.ends).for_each(|v| degree[v] += 1);
            all.edges.retain(|e| e.ends.iter().all(|v| degree[*v] > 1));
            if all.edges.len() < before {
                continue;
            }
            all.connect(spots.len());
            let cycle = all.cycles();
            let mut index = 0;
            all.edges.retain(|_| {
                index += 1;
                cycle.0[index * 2 - 2] != cycle.0[index * 2 - 1]
            });
            if all.edges.len() == before {
                all.fill(s, cycle.1);
                return all;
            }
        }
    }

    fn side(&self, h: usize) -> Seg {
        let g = &self.edges[h / 2].seg;
        if h % 2 == 0 { g.clone() } else { g.reversed() }
    }

    /// Finds for each side the next one around the area on its left.
    fn connect(&mut self, spots: usize) {
        let mut out: Vec<Vec<(f64, f64, usize)>> = vec![vec![]; spots];
        for h in 0..self.edges.len() * 2 {
            let (angle, bend) = self.side(h).departure();
            out[self.edges[h / 2].ends[h % 2]].push((wrap(angle), bend, h));
        }
        self.next = vec![0; self.edges.len() * 2];
        for list in &mut out {
            list.sort_by(|a, b| a.0.total_cmp(&b.0));
            // Pieces leaving in the same direction are told apart by their bend.
            let n = list.len();
            if n > 1 {
                let alike = |a: f64, b: f64| wrap(b - a).min(wrap(a - b)) < 1e-4;
                let from = (0..n).find(|&i| !alike(list[(i + n - 1) % n].0, list[i].0)).unwrap_or(0);
                list.rotate_left(from);
                let mut i = 0;
                while i < n {
                    let mut j = i + 1;
                    while j < n && alike(list[j - 1].0, list[j].0) {
                        j += 1;
                    }
                    list[i..j].sort_by(|a, b| a.1.total_cmp(&b.1));
                    i = j;
                }
            }
            for i in 0..n {
                self.next[list[i].2 ^ 1] = list[(i + n - 1) % n].2;
            }
        }
    }

    /// Numbers the closed walks, and lists the sides of each.
    fn cycles(&self) -> (Vec<usize>, Vec<Vec<usize>>) {
        let mut number = vec![usize::MAX; self.next.len()];
        let mut list = Vec::new();
        for h in 0..self.next.len() {
            if number[h] == usize::MAX {
                let mut walk = vec![];
                let mut at = h;
                while number[at] == usize::MAX {
                    number[at] = list.len();
                    walk.push(at);
                    at = self.next[at];
                }
                list.push(walk);
            }
        }
        (number, list)
    }

    fn fill(&mut self, s: &Sketch, cycles: Vec<Vec<usize>>) {
        let walks: Vec<Vec<Seg>> = cycles.iter().map(|c| c.iter().map(|h| self.side(*h)).collect()).collect();
        let nested = nest(&walks);
        self.left = vec![None; self.next.len()];
        let texts: Vec<(Id, Vec<Vec<DVec2>>)> = s
            .curves
            .iter()
            .filter_map(|(id, c)| match &c.form {
                Form::Text { at, text, font, size } if !c.construction => Some((id, text_loops(s.at(*at), text, font, *size))),
                _ => None,
            })
            .collect();
        for (outer, holes) in nested {
            let loops: Vec<Vec<DVec2>> = std::iter::once(outer).chain(holes.iter().copied()).map(|w| flat(&walks[w])).collect();
            let fill = cover(&loops);
            let size = |t: &[DVec2; 3]| (t[1] - t[0]).perp_dot(t[2] - t[0]).abs();
            let Some(best) = fill.chunks_exact(2).max_by(|a, b| (size(&a[0]) + size(&a[1])).total_cmp(&(size(&b[0]) + size(&b[1])))) else {
                continue;
            };
            let point = (best[0][0] + best[0][1] + best[0][2] + best[1][2]) / 4.0;
            let area = loops.iter().map(|l| area(l)).sum();
            if area < 1e-6 {
                continue;
            }
            for w in std::iter::once(outer).chain(holes) {
                cycles[w].iter().for_each(|h| self.left[*h] = Some(self.regions.len()));
            }
            let mut curves: Vec<Id> = cycles[outer].iter().map(|h| self.edges[h / 2].curve).collect();
            curves.sort();
            curves.dedup();
            let ink = texts
                .iter()
                .find(|(id, l)| curves == [*id] && l.iter().filter(|l| within(point, l)).count() % 2 == 1)
                .map(|t| t.0);
            self.regions.push(Region { curves, point, area, fill, ink });
        }
    }

    /// The area at a point.
    pub fn pick(&self, p: DVec2) -> Option<usize> {
        let inside = |t: &[DVec2; 3]| {
            let k = [0, 1, 2].map(|i| (t[(i + 1) % 3] - t[i]).perp_dot(p - t[i]));
            k.iter().all(|k| *k >= 0.0) || k.iter().all(|k| *k <= 0.0)
        };
        let close = |i: usize| self.given.as_ref().is_none_or(|g| p.cmpge(g.boxes[i][0]).all() && p.cmple(g.boxes[i][1]).all());
        self.regions.iter().enumerate().position(|(i, r)| close(i) && r.fill.iter().any(inside))
    }

    pub fn mark(&self, region: usize) -> RegionRef {
        let r = &self.regions[region];
        RegionRef { curves: r.curves.clone(), point: r.point, ink: r.ink.is_some() }
    }

    /// The areas a reference stands for now. Usually one, or none if it is gone.
    pub fn find(&self, r: &RegionRef) -> Vec<usize> {
        if r.ink {
            return (0..self.regions.len()).filter(|&i| self.regions[i].ink.is_some_and(|t| r.curves == [t])).collect();
        }
        let old: HashSet<Id> = r.curves.iter().copied().collect();
        let score = |i: usize| {
            let shared = self.regions[i].curves.iter().filter(|c| old.contains(c)).count();
            shared as f64 / (old.len() + self.regions[i].curves.len() - shared) as f64
        };
        let near = |i: usize| self.regions[i].point.distance(r.point);
        let best = (0..self.regions.len()).max_by(|&a, &b| {
            let (x, y) = (score(a), score(b));
            if (x - y).abs() > 1e-9 { x.total_cmp(&y) } else { near(b).total_cmp(&near(a)) }
        });
        match best {
            Some(i) if score(i) >= 0.5 => vec![i],
            // Redrawn with other curves, but still in the same place.
            _ => self.pick(r.point).filter(|&i| score(i) > 0.0).into_iter().collect(),
        }
    }

    /// The outlines around several areas together, without the lines between them.
    pub fn loops(&self, regions: &[usize]) -> Vec<Loops> {
        if let Some(g) = &self.given {
            return if (0..g.loops.len()).all(|i| regions.contains(&i)) { g.whole.clone() } else { regions.iter().map(|i| g.loops[*i].clone()).collect() };
        }
        let inside = |h: usize| self.left[h].is_some_and(|r| regions.contains(&r));
        let bounds = |h: usize| inside(h) && !inside(h ^ 1);
        let mut done = vec![false; self.next.len()];
        let mut walks = Vec::new();
        for h in 0..self.next.len() {
            if !bounds(h) || done[h] {
                continue;
            }
            let mut walk = vec![];
            let mut at = h;
            while !done[at] {
                done[at] = true;
                walk.push(self.side(at));
                at = self.next[at];
                while !bounds(at) {
                    at = self.next[at ^ 1];
                }
            }
            walks.push(walk);
        }
        nest(&walks)
            .into_iter()
            .map(|(outer, holes)| Loops { outer: walks[outer].clone(), holes: holes.iter().map(|h| walks[*h].clone()).collect() })
            .collect()
    }
}

/// Sorts closed walks into outsides, each with the holes directly inside it.
pub(crate) fn nest(walks: &[Vec<Seg>]) -> Vec<(usize, Vec<usize>)> {
    let flats: Vec<Vec<DVec2>> = walks.iter().map(|w| flat(w)).collect();
    let areas: Vec<f64> = flats.iter().map(|f| area(f)).collect();
    let mut out: Vec<(usize, Vec<usize>)> = (0..walks.len()).filter(|&i| areas[i] > 0.0).map(|i| (i, vec![])).collect();
    for h in (0..walks.len()).filter(|&i| areas[i] < 0.0) {
        // The point furthest left cannot touch anything that surrounds it.
        let p = flats[h].iter().copied().min_by(|a, b| a.x.total_cmp(&b.x)).unwrap();
        let around = out
            .iter_mut()
            .filter(|(o, _)| areas[*o] > -areas[h] + 1e-9 && !flats[*o].iter().any(|q| q.distance(p) < TOUCH) && within(p, &flats[*o]))
            .min_by(|a, b| areas[a.0].total_cmp(&areas[b.0]));
        if let Some((_, holes)) = around {
            holes.push(h);
        }
    }
    out
}

/// Moves a chain of pieces sideways: to the left if `by` is positive. Corners
/// stay sharp. Piece n of the result belongs to piece n of the chain.
pub fn offset(chain: &[Seg], by: f64, closed: bool) -> Result<Vec<Seg>, String> {
    let too_far = || "This is too far. The outline would close up on itself.".to_string();
    let mut out: Vec<Seg> = Vec::new();
    for g in chain {
        out.push(match g {
            Seg::Line { a, b } => {
                let side = (*b - *a).normalize_or(DVec2::X).perp() * by;
                Seg::Line { a: *a + side, b: *b + side }
            }
            Seg::Arc { center, radius, from, sweep, a, b } => {
                let r = radius - by * sweep.signum();
                if r < 1e-6 {
                    return Err(too_far());
                }
                let move_out = |p: &DVec2| *center + (*p - *center) * (r / radius);
                Seg::Arc { center: *center, radius: r, from: *from, sweep: *sweep, a: move_out(a), b: move_out(b) }
            }
            Seg::Path(p) => {
                let n = p.len();
                let around = closed && chain.len() == 1;
                Seg::Path(
                    (0..n)
                        .map(|i| {
                            let before = if i > 0 { p[i - 1] } else if around { p[n - 2] } else { p[0] };
                            let after = if i + 1 < n { p[i + 1] } else if around { p[1] } else { p[n - 1] };
                            p[i] + (after - before).normalize_or(DVec2::X).perp() * by
                        })
                        .collect(),
                )
            }
        });
    }
    let n = out.len();
    for i in 0..n {
        let j = (i + 1) % n;
        if j == 0 && (!closed || n == 1) {
            break;
        }
        let (p, q) = (out[i].end(), out[j].start());
        let corner = if p.distance(q) < 1e-6 {
            p
        } else {
            let old = chain[i].end();
            let meet = match (&out[i], &out[j]) {
                (Seg::Line { a, b }, Seg::Line { a: c, b: d }) => {
                    let (u, v) = (*b - *a, *d - *c);
                    let k = u.perp_dot(v);
                    if k.abs() < 1e-9 { vec![] } else { vec![*a + u * ((*c - *a).perp_dot(v) / k)] }
                }
                (Seg::Line { a, b }, Seg::Arc { center, radius, .. }) | (Seg::Arc { center, radius, .. }, Seg::Line { a, b }) => {
                    line_circle(*a, *b - *a, *center, *radius)
                }
                (Seg::Arc { center, radius, .. }, Seg::Arc { center: d, radius: r, .. }) => circle_circle(*center, *radius, *d, *r),
                _ => return Err("A smooth curve can only be offset if it meets its neighbors without a corner.".into()),
            };
            meet.into_iter().min_by(|a, b| a.distance(old).total_cmp(&b.distance(old))).ok_or_else(too_far)?
        };
        move_end(&mut out[i], corner, false);
        move_end(&mut out[j], corner, true);
    }
    for (new, old) in out.iter().zip(chain) {
        let same_way = match (new, old) {
            (Seg::Line { a, b }, Seg::Line { a: c, b: d }) => (*b - *a).dot(*d - *c) > 0.0,
            (Seg::Arc { sweep, .. }, Seg::Arc { sweep: s, .. }) => (sweep - s).abs() < PI,
            _ => true,
        };
        if !same_way {
            return Err(too_far());
        }
    }
    Ok(out)
}

/// Makes the pieces of a closed line meet exactly.
pub(crate) fn join_ends(walk: &mut [Seg]) {
    let n = walk.len();
    for i in 0..if n > 1 { n } else { 0 } {
        let to = walk[(i + 1) % n].start();
        if walk[i].end() != to {
            move_end(&mut walk[i], to, false);
        }
    }
}

fn move_end(g: &mut Seg, to: DVec2, start: bool) {
    match g {
        Seg::Line { a, b } => *(if start { a } else { b }) = to,
        Seg::Path(p) => {
            let i = if start { 0 } else { p.len() - 1 };
            p[i] = to;
        }
        Seg::Arc { center, sweep, a, b, .. } => {
            let (a, b) = if start { (to, *b) } else { (*a, to) };
            *g = Seg::arc(*center, a, b, *sweep > 0.0);
        }
    }
}

/// Puts loose pieces in order, end to end. Fails if they do not form one chain.
pub fn chain(pieces: Vec<(Id, Seg)>) -> Option<Vec<(Id, Seg)>> {
    let mut left = pieces;
    let mut out = vec![left.pop()?];
    while !left.is_empty() {
        let (first, last) = (out[0].1.start(), out[out.len() - 1].1.end());
        let near = |a: DVec2, b: DVec2| a.distance(b) < TOUCH * 10.0;
        let touches = |to: DVec2| left.iter().position(|(_, g)| near(g.start(), to) || near(g.end(), to));
        if let Some(i) = touches(last) {
            let (id, g) = left.remove(i);
            out.push((id, if near(g.start(), last) { g } else { g.reversed() }));
        } else if let Some(i) = touches(first) {
            let (id, g) = left.remove(i);
            out.insert(0, (id, if near(g.end(), first) { g } else { g.reversed() }));
        } else {
            return None;
        }
    }
    Some(out)
}
