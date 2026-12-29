//! A pattern of cells with bars between them, inside a flat area. Every place
//! of the area belongs to the nearest of many scattered points.

use crate::design::{BodyId, StepId};
use crate::feature::Profile;
use crate::geom::{FaceRef, Part, Placement};
use crate::outline::{Loops, Seg, flat, join_ends, nest};
use crate::planar::{self, grow, loops_of, section};
use crate::project::{Cast, cast_exact};
use glam::{DVec2, DVec3};
use manifold3d::CrossSection;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

/// More cells than this are refused.
pub const MOST: usize = 2000;
/// Corners closer together than this become one.
const SHORT: f64 = 0.02;
/// How far straight pieces may be from a round outline.
const NEAR: f64 = 0.005;
/// Openings narrower than twice this stay solid.
const SLIT: f64 = 0.2;

/// What the pattern is drawn on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Source {
    Face {
        body: BodyId,
        face: FaceRef,
        /// Which way is right, in the body's own coordinates.
        right: DVec3,
        /// Where it was last, in case the face goes away.
        last: Placement,
        /// Its outline, noted before something is deleted.
        #[serde(skip)]
        areas: Vec<Loops>,
    },
    /// Closed areas of a sketch.
    Areas { of: Profile },
    /// The outline of a face whose body was deleted, while something that was
    /// made from the pattern is still there.
    Kept { areas: Vec<Loops>, plane: Placement },
}

impl Source {
    pub fn body(&self) -> Option<BodyId> {
        if let Self::Face { body, .. } = self { Some(*body) } else { None }
    }
    pub fn sketch(&self) -> Option<StepId> {
        if let Self::Areas { of } = self { Some(of.sketch) } else { None }
    }
}

/// How the cells look. All of them are formulas.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cells {
    /// From one cell to the next.
    pub size: String,
    /// The width of the bars between them.
    pub bars: String,
    /// The width of the border.
    pub edge: String,
    /// Percent of the largest rounding that fits.
    pub round: String,
    /// How often the points move to the middle of their cells.
    pub even: String,
    pub variation: String,
}

impl Default for Cells {
    fn default() -> Self {
        let [size, bars, edge, round, even, variation] = ["8", "1.2", "2", "30", "2", "1"].map(String::from);
        Self { size, bars, edge, round, even, variation }
    }
}

impl Cells {
    pub const KEYS: [&str; 6] = ["size", "bars", "edge", "round", "even", "variation"];

    pub fn formulas(&self) -> Vec<&String> {
        vec![&self.size, &self.bars, &self.edge, &self.round, &self.even, &self.variation]
    }
    pub fn formulas_mut(&mut self) -> Vec<&mut String> {
        vec![&mut self.size, &mut self.bars, &mut self.edge, &mut self.round, &mut self.even, &mut self.variation]
    }
    pub fn formula_mut(&mut self, key: &str) -> Option<&mut String> {
        let i = Self::KEYS.iter().position(|k| *k == key)?;
        self.formulas_mut().into_iter().nth(i)
    }
}

/// The settings as numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub size: f64,
    pub bars: f64,
    pub edge: f64,
    /// From 0 to 1.
    pub round: f64,
    pub even: usize,
    pub variation: u64,
}

impl Settings {
    /// From the values of the formulas, in their order.
    pub fn new(v: &[f64]) -> Result<Self, String> {
        let &[size, bars, edge, round, even, variation] = v else { return Err("Some settings are missing.".into()) };
        let within = |v: f64, low: f64, high: f64, what: &str| if (low..=high).contains(&v) { Ok(()) } else { Err(what.to_string()) };
        within(size, 1.0, 200.0, "The cell size must be between 1 and 200 mm.")?;
        within(bars, 0.2, f64::MAX, "The bars must be at least 0.2 mm wide.")?;
        within(bars, 0.2, size * 0.8, "The bars are too wide for this cell size.")?;
        within(edge, 0.2, 1000.0, "The border must be at least 0.2 mm wide.")?;
        within(round, 0.0, 100.0, "The rounding must be between 0 and 100 %.")?;
        within(even.round(), 0.0, 20.0, "The evenness must be between 0 and 20.")?;
        within(variation.round(), 0.0, 999_999.0, "The variation must be between 0 and 999,999.")?;
        Ok(Self { size, bars, edge, round: round / 100.0, even: even.round() as usize, variation: variation.round() as u64 })
    }
}

/// What comes out. Every area has one closed set of bars.
#[derive(Clone, Debug)]
pub struct Pattern {
    pub bars: Vec<Loops>,
    pub cells: Vec<Loops>,
}

fn too_many() -> String {
    "That is more than 2,000 cells. Make them larger.".into()
}

/// Fills areas with cells.
pub fn build(areas: &[Loops], s: &Settings) -> Result<Pattern, String> {
    let mut fields: Vec<(usize, planar::Loops)> = vec![];
    for (i, a) in areas.iter().enumerate() {
        let all: planar::Loops = std::iter::once(&a.outer).chain(&a.holes).map(|l| fine(l)).collect();
        let inner = grow(&section(&all), -s.edge, false).simplify(1e-4);
        fields.extend(inner.decompose().iter().map(|c| (i, loops_of(c))).filter(|f| !f.1.is_empty()));
    }
    if fields.is_empty() {
        return Err("The border is wider than this area has room for.".into());
    }
    let sum = |l: &planar::Loops| l.iter().map(|l| planar::area(l)).sum::<f64>();
    let pitch = DVec2::new(s.size, s.size * 0.75f64.sqrt());
    if fields.iter().map(|f| sum(&f.1)).sum::<f64>() / (pitch.x * pitch.y) > MOST as f64 * 1.1 {
        return Err(too_many());
    }
    let mut seeds: Vec<Vec<DVec2>> = vec![];
    for (_, field) in &fields {
        seeds.push(scatter(field, pitch, s));
        if seeds.iter().map(|l| l.len()).sum::<usize>() > MOST {
            return Err(too_many());
        }
    }
    let mut holes: Vec<Vec<Vec<Seg>>> = vec![vec![]; areas.len()];
    let mut cells = vec![];
    for ((i, field), mut points) in fields.iter().zip(seeds) {
        for _ in 0..s.even {
            let near = Near::new(&points);
            let middle = |p: usize| {
                let c = near.cell(p, field, s.size, 0.0);
                centre(field, &c).filter(|m| planar::inside(*m, field)).unwrap_or(points[p])
            };
            points = (0..points.len()).into_par_iter().map(middle).collect();
        }
        let near = Near::new(&points);
        let whole = section(field);
        // The kernel behind it must not be shared between threads.
        let shapes: Vec<Shape> = (0..points.len())
            .into_par_iter()
            .map(|p| {
                let cell = near.cell(p, field, s.size, s.bars / 2.0);
                if cell.len() < 3 {
                    Shape::Nothing
                } else if meets(field, &cell) {
                    Shape::Cut(cell.iter().map(|c| c.0).collect())
                } else if planar::inside(centre_of(&cell), field) {
                    Shape::Done(rounded(&cell, s.round))
                } else {
                    Shape::Nothing
                }
            })
            .collect();
        for shape in shapes {
            let made = match shape {
                Shape::Nothing => vec![],
                Shape::Done(l) => l.into_iter().collect(),
                Shape::Cut(l) => clipped(&section(&vec![l]).intersection(&whole), s),
            };
            for l in made {
                holes[*i].push(l.iter().rev().map(|g| g.reversed()).collect());
                cells.push(Loops { outer: l, holes: vec![] });
            }
        }
    }
    if cells.is_empty() {
        return Err("The bars leave no room for cells. Make the cells larger or the bars thinner.".into());
    }
    if cells.len() > MOST {
        return Err(too_many());
    }
    let bars = areas.iter().zip(holes).map(|(a, more)| Loops { outer: a.outer.clone(), holes: a.holes.iter().cloned().chain(more).collect() });
    Ok(Pattern { bars: bars.collect(), cells })
}

enum Shape {
    Nothing,
    Done(Option<Vec<Seg>>),
    /// Reaches over the border.
    Cut(Vec<DVec2>),
}

/// Straight pieces that stay closer to the outline than those for drawing it.
pub(crate) fn fine(l: &[Seg]) -> Vec<DVec2> {
    let one = |g: &Seg| match g {
        Seg::Arc { radius, sweep, a, b, .. } => {
            let step = 2.0 * (1.0 - NEAR / radius).clamp(0.8, 1.0).acos().max(0.005);
            let n = (sweep.abs() / step).ceil().max(2.0) as usize;
            let mut p: Vec<DVec2> = (0..=n).map(|i| g.point(i as f64 / n as f64)).collect();
            (p[0], p[n]) = (*a, *b);
            p
        }
        other => other.flat(),
    };
    l.iter()
        .flat_map(|g| {
            let mut p = one(g);
            p.pop();
            p
        })
        .collect()
}

// ---- Points ----

/// The same number for the same place, whatever else changes.
fn chance(variation: u64, i: i64, j: i64, n: u64) -> f64 {
    let mix = |mut z: u64| {
        z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    let k = [i as u64, j as u64, n].into_iter().fold(mix(variation), |h, v| mix(h ^ v));
    (k >> 11) as f64 / (1u64 << 53) as f64
}

/// One point for each place of a staggered grid, moved about a little. The grid
/// belongs to the plane, so a change of the area leaves the other cells alone.
fn scatter(field: &planar::Loops, pitch: DVec2, s: &Settings) -> Vec<DVec2> {
    let Some([low, high]) = planar::bounds(field.iter().flatten()) else { return vec![] };
    let (first, last) = ((low / pitch).floor() - 2.0, (high / pitch).ceil() + 2.0);
    let row = |j: i64| -> Vec<DVec2> {
        let shift = if j.rem_euclid(2) == 1 { 0.5 } else { 0.0 };
        (first.x as i64..=last.x as i64)
            .map(|i| {
                let r = |n| (chance(s.variation, i, j, n) - 0.5) * 0.9;
                DVec2::new(i as f64 + shift + r(0), j as f64 + r(1)) * pitch
            })
            .filter(|p| p.cmpge(low).all() && p.cmple(high).all() && planar::inside(*p, field))
            .collect()
    };
    let points: Vec<DVec2> = (first.y as i64..=last.y as i64).into_par_iter().flat_map_iter(row).collect();
    if !points.is_empty() {
        return points;
    }
    // Too small for the grid, so it becomes one cell.
    let all: Vec<DVec2> = field.iter().flatten().copied().collect();
    let size = |t: &[DVec2; 3]| (t[1] - t[0]).perp_dot(t[2] - t[0]);
    let tris = planar::triangles(field).into_iter().map(|t| t.map(|i| all[i as usize]));
    tris.max_by(|a, b| size(a).total_cmp(&size(b))).map(|t| (t[0] + t[1] + t[2]) / 3.0).into_iter().collect()
}

// ---- Cells ----

/// A line with its allowed side: where `n · p <= d`.
#[derive(Clone, Copy)]
struct Half {
    n: DVec2,
    d: f64,
}

/// Corners of a convex outline, each with the line that starts there.
type Convex = Vec<(DVec2, Half)>;

/// Cuts away everything beyond a line.
fn cut(p: &Convex, h: Half) -> Convex {
    let off = |v: DVec2| h.n.dot(v) - h.d;
    let mut out = Convex::with_capacity(p.len() + 1);
    for (i, &(a, own)) in p.iter().enumerate() {
        let b = p[(i + 1) % p.len()].0;
        let (x, y) = (off(a), off(b));
        let meet = || a.lerp(b, x / (x - y));
        if x <= 0.0 {
            out.push((a, own));
            if y > 0.0 {
                out.push((meet(), h));
            }
        } else if y <= 0.0 {
            out.push((meet(), own));
        }
    }
    out
}

struct Near<'a> {
    points: &'a [DVec2],
    /// Their numbers from left to right.
    order: Vec<usize>,
    rank: Vec<usize>,
}

impl<'a> Near<'a> {
    fn new(points: &'a [DVec2]) -> Self {
        let mut order: Vec<usize> = (0..points.len()).collect();
        order.sort_by(|a, b| points[*a].x.total_cmp(&points[*b].x).then(a.cmp(b)));
        let mut rank = vec![0; points.len()];
        order.iter().enumerate().for_each(|(r, i)| rank[*i] = r);
        Self { points, order, rank }
    }

    /// Everything within this far to the left and right, the nearest first.
    fn around(&self, p: usize, far: f64) -> Vec<(f64, usize)> {
        let at = self.points[p];
        let close = |i: &&usize| (self.points[**i].x - at.x).abs() <= far;
        let r = self.rank[p];
        let both = self.order[..r].iter().rev().take_while(close).chain(self.order[r + 1..].iter().take_while(close));
        let mut list: Vec<(f64, usize)> = both.map(|i| (self.points[*i].distance(at), *i)).filter(|n| n.0 <= far && n.0 > 1e-9).collect();
        list.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        list
    }

    /// The part of the plane that is nearest to a point, as far as the field
    /// reaches. All its sides move inward by `back`, except those of the field.
    fn cell(&self, p: usize, field: &planar::Loops, size: f64, back: f64) -> Convex {
        let at = self.points[p];
        let [low, high] = planar::bounds(field.iter().flatten()).unwrap_or([at; 2]).map(|v| v - at);
        let (low, high) = (low - 1.0, high + 1.0);
        let side = |x: f64, y: f64, n: DVec2| (DVec2::new(x, y), Half { n, d: n.dot(DVec2::new(x, y)) });
        let whole: Convex = vec![side(low.x, low.y, -DVec2::Y), side(high.x, low.y, DVec2::X), side(high.x, high.y, DVec2::Y), side(low.x, high.y, -DVec2::X)];
        let reach = |c: &Convex| c.iter().map(|c| c.0.length()).fold(0.0, f64::max);
        let mut far = size * 3.0;
        loop {
            let mut c = whole.clone();
            let mut most = reach(&c);
            for (d, i) in self.around(p, far) {
                if d > most * 2.0 {
                    break;
                }
                c = cut(&c, Half { n: (self.points[i] - at) / d, d: d / 2.0 });
                most = reach(&c);
            }
            if most * 2.0 <= far || far > (high - low).length() * 2.0 {
                return finished(c, at, back, &whole);
            }
            far *= 2.0;
        }
    }
}

/// Puts a cell in its place. Its corners only depend on the lines that meet
/// there, and it starts at the lowest one.
fn finished(c: Convex, at: DVec2, back: f64, whole: &Convex) -> Convex {
    let outer = |h: &Half| whole.iter().any(|w| w.1.n == h.n && w.1.d == h.d);
    let mut out = if back > 0.0 {
        c.iter().filter(|c| !outer(&c.1)).fold(whole.clone(), |r, c| if r.is_empty() { r } else { cut(&r, Half { d: c.1.d - back, ..c.1 }) })
    } else {
        c
    };
    let n = out.len();
    for i in 0..n {
        let (a, b) = (out[(i + n - 1) % n].1, out[i].1);
        let k = a.n.perp_dot(b.n);
        if k.abs() > 1e-3 {
            out[i].0 = DVec2::new(a.d * b.n.y - b.d * a.n.y, b.d * a.n.x - a.d * b.n.x) / k;
        }
    }
    if let Some(first) = (0..n).min_by(|a, b| (out[*a].0.y, out[*a].0.x).partial_cmp(&(out[*b].0.y, out[*b].0.x)).unwrap()) {
        out.rotate_left(first);
    }
    out.iter_mut().for_each(|c| {
        c.1.d += c.1.n.dot(at);
        c.0 += at;
    });
    out
}

fn centre_of(c: &Convex) -> DVec2 {
    c.iter().map(|c| c.0).sum::<DVec2>() / c.len() as f64
}

/// The middle of the part of the field that lies in a cell.
fn centre(field: &planar::Loops, cell: &Convex) -> Option<DVec2> {
    let (mut sum, mut area) = (DVec2::ZERO, 0.0);
    let base = cell.first()?.0;
    for l in field {
        let mut l: Vec<DVec2> = l.iter().map(|p| *p - base).collect();
        for (_, h) in cell {
            let d = h.d - h.n.dot(base);
            let mut out = Vec::with_capacity(l.len() + 2);
            for (i, a) in l.iter().enumerate() {
                let b = l[(i + 1) % l.len()];
                let (x, y) = (h.n.dot(*a) - d, h.n.dot(b) - d);
                if x <= 0.0 {
                    out.push(*a);
                }
                if (x <= 0.0) != (y <= 0.0) {
                    out.push(a.lerp(b, x / (x - y)));
                }
            }
            l = out;
        }
        for (i, a) in l.iter().enumerate() {
            let b = l[(i + 1) % l.len()];
            let k = a.perp_dot(b);
            sum += (*a + b) * k;
            area += k;
        }
    }
    (area > 1e-9).then(|| sum / (3.0 * area) + base)
}

/// Whether the outline of the field runs through a cell.
fn meets(field: &planar::Loops, cell: &Convex) -> bool {
    let [low, high] = planar::bounds(cell.iter().map(|c| &c.0)).unwrap();
    field.iter().any(|l| {
        (0..l.len()).any(|i| {
            let (a, b) = (l[i], l[(i + 1) % l.len()]);
            if a.min(b).cmpgt(high).any() || a.max(b).cmplt(low).any() {
                return false;
            }
            let (mut from, mut to) = (0.0f64, 1.0f64);
            for (_, h) in cell {
                let (x, y) = (h.n.dot(a) - h.d, h.n.dot(b) - h.d);
                if x > 0.0 && y > 0.0 {
                    return false;
                }
                if x > 0.0 {
                    from = from.max(x / (x - y));
                } else if y > 0.0 {
                    to = to.min(x / (x - y));
                }
            }
            from < to
        })
    })
}

// ---- Rounding ----

/// Moves all sides of a cell inward.
fn shrunk(c: &Convex, by: f64) -> Convex {
    let out = c.iter().fold(c.clone(), |r, s| if r.is_empty() { r } else { cut(&r, Half { d: s.1.d - by, ..s.1 }) });
    if out.len() < 3 { vec![] } else { out }
}

/// A cell with round corners, from exact lines and arcs.
fn rounded(c: &Convex, share: f64) -> Option<Vec<Seg>> {
    let size = c.iter().map(|p| p.0.distance(c[0].0)).fold(0.0, f64::max);
    let (mut low, mut high) = (0.0, size);
    for _ in 0..40 {
        let r = (low + high) / 2.0;
        if shrunk(c, r).is_empty() { high = r } else { low = r }
    }
    if low < SLIT {
        return None;
    }
    let mut r = low * share;
    if r < SHORT {
        r = 0.0;
    }
    let inner = shrunk(c, r.min(low - 1e-6));
    let mut p: Vec<DVec2> = inner.iter().map(|c| c.0).collect();
    // Sides that are too short to be of use go.
    loop {
        let n = p.len();
        match (0..n).find(|i| n > 1 && p[*i].distance(p[(i + 1) % n]) < SHORT) {
            Some(i) => _ = p.remove(i),
            None => break,
        }
    }
    let n = p.len();
    if r == 0.0 {
        return (n > 2).then(|| (0..n).map(|i| Seg::Line { a: p[i], b: p[(i + 1) % n] }).collect());
    }
    if n < 2 {
        return Some(vec![Seg::circle(p[0], r)]);
    }
    let way = |i: usize| -(p[(i + 1) % n] - p[i % n]).normalize().perp();
    // Where each corner is reached and left. An arc that would be too short
    // to be of use stays a corner.
    let corner = |i: usize| {
        let (b, u, v) = (p[i % n], way(i + n - 1), way(i));
        if n > 2 && u.angle_to(v).abs() * r < SHORT {
            let tip = b + (u + v) * r / (1.0 + u.dot(v));
            return (tip, tip, false);
        }
        (b + u * r, b + v * r, true)
    };
    let mut l = vec![];
    for i in 0..n {
        let (from, to) = (corner(i), corner(i + 1));
        l.push(Seg::Line { a: from.1, b: to.0 });
        if to.2 {
            l.push(Seg::arc(p[(i + 1) % n], to.0, to.1, true));
        }
    }
    Some(l)
}

/// The outlines of what is left of a cell at the border.
fn clipped(c: &CrossSection, s: &Settings) -> Vec<Vec<Seg>> {
    let mut out = vec![];
    // Every strip goes through a hole, so there are never more of them.
    let holes = |c: &CrossSection| loops_of(c).iter().filter(|l| planar::area(l) < 0.0).count();
    let mut todo: Vec<(CrossSection, usize)> = c.decompose().into_iter().map(|c| (holes(&c) + 4, c)).map(|(n, c)| (c, n)).collect();
    while let Some((piece, left)) = todo.pop() {
        if grow(&piece, -SLIT, true).is_empty() {
            continue;
        }
        let l = loops_of(&piece);
        if let Some(hole) = l.iter().find(|l| planar::area(l) < 0.0) {
            // What stands in the middle of a cell needs bars to hold it.
            if left > 0 {
                let rest = piece.difference(&section(&vec![strip(&l, hole, s.bars)]));
                todo.extend(rest.decompose().into_iter().map(|c| (c, left - 1)));
            }
            continue;
        }
        let (mut low, mut high) = (0.0, size(&l));
        for _ in 0..12 {
            let r = (low + high) / 2.0;
            if grow(&piece, -r, true).is_empty() { high = r } else { low = r }
        }
        // Where a cell is narrow, too much rounding would leave two that nearly touch.
        let mut r = (low * s.round).min(low - 0.01);
        let mut small = grow(&piece, -r.max(0.0), false);
        while r >= SHORT && small.decompose().len() != 1 {
            r /= 2.0;
            small = grow(&piece, -r, false);
        }
        let soft = if r < SHORT { piece } else { grow(&small, r, false) };
        for part in soft.simplify(0.002).decompose() {
            // Narrow places may have closed.
            let Some(outer) = loops_of(&part).into_iter().max_by(|a, b| planar::area(a).total_cmp(&planar::area(b))) else { continue };
            if !grow(&part, -SLIT, true).is_empty() {
                out.push(curved(outer));
            }
        }
    }
    out.sort_by(|a, b| {
        let key = |l: &[Seg]| l[0].start();
        (key(a).x, key(a).y).partial_cmp(&(key(b).x, key(b).y)).unwrap()
    });
    out
}

fn size(l: &planar::Loops) -> f64 {
    planar::bounds(l.iter().flatten()).map_or(0.0, |[a, b]| (b - a).min_element())
}

/// A straight bar through a hole, the shortest way across the cell.
fn strip(all: &planar::Loops, hole: &[DVec2], wide: f64) -> Vec<DVec2> {
    let [low, high] = planar::bounds(hole).unwrap();
    let middle = (low + high) / 2.0;
    let from = if planar::inside(middle, &vec![hole.to_vec()]) { middle } else { hole[0] };
    let outer = all.iter().max_by(|a, b| planar::area(a).total_cmp(&planar::area(b))).unwrap();
    let foot = |i: usize| {
        let (a, b) = (outer[i], outer[(i + 1) % outer.len()]);
        a.lerp(b, ((from - a).dot(b - a) / (b - a).length_squared().max(1e-18)).clamp(0.0, 1.0))
    };
    let to = (0..outer.len()).map(foot).min_by(|a, b| a.distance(from).total_cmp(&b.distance(from))).unwrap();
    let way = (to - from).normalize_or(DVec2::X);
    let [low, high] = planar::bounds(outer).unwrap();
    let (long, side) = (way * (high - low).length() * 2.0, way.perp() * wide / 2.0);
    vec![from - long - side, from + long - side, from + long + side, from - long + side]
}

/// Finds the arcs in a closed row of points.
fn curved(mut p: Vec<DVec2>) -> Vec<Seg> {
    // Two points that nearly are one, or a line that turns back on itself.
    loop {
        let n = p.len();
        let bad = |i: usize| {
            let (a, b, c) = (p[(i + n - 1) % n], p[i], p[(i + 1) % n]);
            b.distance(c) < SHORT / 4.0 || (b - a).angle_to(c - b).abs() > 2.7 && a.distance(b).min(b.distance(c)) < 0.2
        };
        match (0..n).find(|i| n > 3 && bad(*i)) {
            Some(i) => _ = p.remove(i),
            None => break,
        }
    }
    let n = p.len();
    let long = |i: usize| p[i].distance(p[(i + 1) % n]);
    // Start behind the longest side, so that no arc is cut in two.
    let first = (0..n).max_by(|a, b| long(*a).total_cmp(&long(*b)).then(b.cmp(a))).unwrap();
    p.rotate_left((first + 1) % n);
    p.push(p[0]);
    let mut out = vec![];
    let mut i = 0;
    while i < n {
        let mut best = None;
        for j in i + 3..=n {
            match round(&p[i..=j]) {
                Some(g) => best = Some((j, g)),
                None => break,
            }
        }
        match best {
            Some((j, g)) => {
                out.push(g);
                i = j;
            }
            None => {
                out.push(Seg::Line { a: p[i], b: p[i + 1] });
                i += 1;
            }
        }
    }
    out
}

/// The arc that a row of points lies on.
fn round(p: &[DVec2]) -> Option<Seg> {
    let (a, m, b) = (p[0], p[p.len() / 2], p[p.len() - 1]);
    let (u, v) = (m - a, b - a);
    let k = 2.0 * u.perp_dot(v);
    if k.abs() < 1e-9 {
        return None;
    }
    let c = a + DVec2::new(v.y * u.length_squared() - u.y * v.length_squared(), u.x * v.length_squared() - v.x * u.length_squared()) / k;
    let r = c.distance(a);
    // A corner within the slack must not become part of it.
    if p.windows(3).any(|w| (w[1] - w[0]).angle_to(w[2] - w[1]) * k.signum() <= 0.0 || (w[1] - w[0]).angle_to(w[2] - w[1]).abs() > 0.6) {
        return None;
    }
    let mut all = 0.0;
    for w in p.windows(2) {
        let turn = (w[0] - c).angle_to(w[1] - c);
        // The middle of a step must be near as well.
        let sag = r * (1.0 - (turn / 2.0).cos());
        if turn * k <= 0.0 || turn.abs() > 0.6 || sag > NEAR * 6.0 || (w[1].distance(c) - r).abs() > NEAR * 1.5 {
            return None;
        }
        all += turn;
    }
    (r < 2000.0 && all.abs() < 6.0).then(|| Seg::arc(c, a, b, k > 0.0))
}

// ---- Where it goes ----

/// The outline of a flat face as closed lines, on the plane it lies in.
pub fn face_areas(part: &Part, face: &FaceRef, place: &Placement, plane: &Placement) -> Result<Vec<Loops>, String> {
    let to = plane.inverse().then(place);
    let down = |p: DVec3| to.point(p).truncate();
    let lines = |l: Vec<DVec2>| -> Vec<Seg> { (0..l.len()).map(|i| Seg::Line { a: l[i], b: l[(i + 1) % l.len()] }).collect() };
    let mut walks: Vec<Vec<Seg>> = vec![];
    if let Some(m) = face.mark.as_ref().filter(|_| !part.is_solid()) {
        let patch = part.patch(m, face.normal).ok_or("The face this is on is gone.")?;
        // Triangles are cut as triangles, so straight sides are exact here.
        let all = patch.loops.iter().map(|l| l.iter().map(|p| down(p.as_dvec3())).collect::<Vec<_>>());
        let clean = loops_of(&planar::section(&all.collect()).simplify(1e-3));
        walks.extend(clean.into_iter().map(lines));
    } else {
        let mut left: Vec<Seg> = vec![];
        for n in part.rim_numbers(face) {
            // As exact as the kernel has it, so that walls on this outline are flush.
            match cast_exact(&part.exact_rim(n), &to) {
                Some(Cast::Line { a, b, .. }) => left.push(Seg::Line { a, b }),
                Some(Cast::Circle { center, radius }) => walks.push(vec![Seg::circle(center, radius)]),
                Some(Cast::Arc { center, a, b, .. }) => left.push(Seg::arc(center, a, b, true)),
                Some(Cast::Path(l)) if l[0].distance(l[l.len() - 1]) < 1e-6 => walks.push(vec![Seg::Path(l)]),
                Some(Cast::Path(l)) => left.push(Seg::Path(l)),
                Some(Cast::Dot(_)) | None => {}
            }
        }
        while let Some(first) = left.pop() {
            let mut walk = vec![first];
            loop {
                let (start, end) = (walk[0].start(), walk[walk.len() - 1].end());
                let gap = |g: &Seg| g.start().distance(end).min(g.end().distance(end));
                let next = (0..left.len()).min_by(|a, b| gap(&left[*a]).total_cmp(&gap(&left[*b])));
                let close = if walk.len() > 1 { start.distance(end) } else { f64::MAX };
                match next.filter(|n| gap(&left[*n]) < 1e-3 && gap(&left[*n]) < close) {
                    Some(n) => {
                        let g = left.remove(n);
                        walk.push(if g.start().distance(end) <= g.end().distance(end) { g } else { g.reversed() });
                    }
                    None if close < 1e-3 => break,
                    None => return Err("The outline of this face is not closed.".into()),
                }
            }
            join_ends(&mut walk);
            walks.push(walk);
        }
        // The largest one is the outside.
        let area = |w: &Vec<Seg>| planar::area(&flat(w));
        let largest = (0..walks.len()).max_by(|a, b| area(&walks[*a]).abs().total_cmp(&area(&walks[*b]).abs()));
        for (i, w) in walks.iter_mut().enumerate() {
            if (area(w) > 0.0) != (Some(i) == largest) {
                *w = w.iter().rev().map(|g| g.reversed()).collect();
            }
        }
    }
    let found: Vec<Loops> = nest(&walks).into_iter().map(|(o, h)| Loops { outer: walks[o].clone(), holes: h.into_iter().map(|h| walks[h].clone()).collect() }).collect();
    if found.is_empty() { Err("The outline of this face is not closed.".into()) } else { Ok(found) }
}
