//! Flat faces on bodies that only consist of triangles. Such a body has no
//! faces of its own, so one is made from the connected triangles that lie in
//! one plane around a place, when somebody points at it.

use crate::geom::{EdgeRef, FaceRef, Geom, Part, Rim};
use crate::mesh::Aabb;
use crate::planar;
use glam::{DVec2, DVec3, Vec3};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::f64::consts::TAU;
use std::sync::Arc;

/// How far points may be from the plane at first, in millimetres.
pub const UNEVEN: f64 = 0.01;
/// More edges than this do not help anybody. The longest stay.
const MOST_RIMS: usize = 300;

/// Remembers the place a face was made at, in the body's own coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub at: Vec3,
    /// How far points may be from the plane.
    pub uneven: f64,
    /// Only this far around the place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reach: Option<f64>,
    /// The size of the body then, to notice that all of it was scaled.
    pub low: Vec3,
    pub high: Vec3,
}

/// A flat face made of triangles.
pub struct Patch {
    /// The triangles in it, in order.
    pub tris: Vec<u32>,
    pub point: DVec3,
    pub normal: DVec3,
    /// How far the farthest point is from the plane.
    pub off: f64,
    pub area: f64,
    /// Straight edges have two points. Full circles end where they start.
    pub rims: Vec<Rim>,
    /// The loop that each of them belongs to.
    pub ring_of: Vec<u32>,
    pub rings: Vec<Ring>,
    /// The corners of every loop, with the face on their left.
    pub loops: Vec<Vec<Vec3>>,
    /// Triangles that cover it, for showing it.
    pub cover: Vec<[Vec3; 3]>,
}

type Corners<'a> = Box<dyn Fn(u32) -> [Vec3; 3] + Sync + 'a>;

/// The triangles of a body without faces.
fn corners(part: &Part) -> Option<(usize, Corners<'_>)> {
    match &part.geom {
        Geom::Solid(_) => None,
        Geom::Mesh(m) => Some((m.tris.len(), Box::new(|i| m.tris[i as usize].map(|v| m.positions[v as usize])))),
        Geom::Sculpt(m) => Some((m.tris.len(), Box::new(|i| m.tris[i as usize].map(|v| m.positions[v as usize])))),
    }
}

/// One closed line around a face, or around a hole in it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ring {
    pub middle: Vec3,
    pub length: f32,
    pub hole: bool,
}

/// What an edge of such a face needs to be found again. Triangles change their
/// order all the time, so its number alone means nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Made {
    pub face: FaceRef,
    /// All loops that the face had, to tell which one is which now.
    pub rings: Vec<Ring>,
    pub ring: u32,
    /// Its place in that loop, and how many edges the loop had.
    pub nth: u32,
    pub sides: u32,
    pub length: f32,
}

/// Faces with more loops only remember the edge's own one.
const MOST_RINGS: usize = 24;

fn length(r: &Rim) -> f32 {
    r.points.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// Starts a loop at a place that does not depend on the order of triangles.
fn begin(mut ring: Vec<DVec2>) -> Vec<DVec2> {
    let key = |p: &DVec2| ((p.x * 1e3).round() as i64, (p.y * 1e3).round() as i64);
    if let Some(i) = (0..ring.len()).min_by_key(|i| key(&ring[*i])) {
        ring.rotate_left(i);
    }
    ring
}

/// Twice the area, along the normal.
fn cross(t: &[Vec3; 3]) -> DVec3 {
    let [a, b, c] = t.map(|p| p.as_dvec3());
    (b - a).cross(c - a)
}

#[derive(Clone, Copy)]
struct Plane {
    point: DVec3,
    normal: DVec3,
}

impl Plane {
    fn off(&self, t: &[Vec3; 3]) -> f64 {
        t.iter().map(|p| (p.as_dvec3() - self.point).dot(self.normal).abs()).fold(0.0, f64::max)
    }
    /// Through the middle of some triangles. The sum of their normals depends
    /// on the outline only, so unevenness inside cancels out.
    fn fit<'a>(tris: impl Iterator<Item = &'a [Vec3; 3]>) -> Option<Self> {
        let (mut p, mut n, mut area) = (DVec3::ZERO, DVec3::ZERO, 0.0);
        for t in tris {
            let c = cross(t);
            p += t.iter().map(|p| p.as_dvec3()).sum::<DVec3>() / 3.0 * c.length();
            n += c;
            area += c.length();
        }
        Some(Self { point: p / area, normal: n.try_normalize()? }).filter(|p| p.point.is_finite())
    }
}

/// Whether a triangle can belong to a face with this normal. The normals of
/// slivers mean nothing.
fn alike(t: &[Vec3; 3], normal: DVec3, uneven: f64) -> bool {
    let c = cross(t);
    let long = (0..3).map(|k| t[k].distance(t[(k + 1) % 3]) as f64).fold(0.0, f64::max);
    c.dot(normal) > 0.5 * c.length() || c.length() < long * uneven.min(0.02)
}

/// The face around one triangle.
fn grow(part: &Part, seed: u32, mark: &Mark) -> Option<Patch> {
    let (count, tri) = corners(part)?;
    let at = mark.at.as_dvec3();
    let size = part.bounds.min.abs().max(part.bounds.max.abs()).max_element() as f64;
    let uneven = mark.uneven.max(size * 5e-7);
    let own = tri(seed);
    let first = cross(&own).try_normalize()?;
    let middle = |t: &[Vec3; 3]| t.iter().map(|p| p.as_dvec3()).sum::<DVec3>() / 3.0;
    let long = (0..3).map(|k| own[k].distance(own[(k + 1) % 3]) as f64).fold(0.0, f64::max);

    // The normal of one small triangle is not exact, so ask those around it too.
    let around = (0..count as u32)
        .into_par_iter()
        .filter_map(|i| {
            let t = tri(i);
            let c = cross(&t);
            let near = t.iter().any(|p| p.as_dvec3().distance_squared(at) < (long * long * 9.0).min(25.0));
            (near && c.dot(first) > 0.8 * c.length()).then_some(c)
        })
        .reduce(|| DVec3::ZERO, |a, b| a + b);
    let start = Plane { point: at, normal: (around + first * 1e-12).try_normalize()? };

    // Everything that might belong to it, whether it is connected or not.
    let mut ids: Vec<u32> = (0..count as u32)
        .into_par_iter()
        .filter(|i| {
            let t = tri(*i);
            let away = middle(&t).distance(at);
            mark.reach.is_none_or(|r| away <= r) && start.off(&t) <= uneven * 2.0 + 0.1 * (away + long) && alike(&t, start.normal, uneven)
        })
        .collect();
    let mine = ids.binary_search(&seed).unwrap_or_else(|i| {
        ids.insert(i, seed);
        i
    });
    let tris: Vec<[Vec3; 3]> = ids.par_iter().map(|i| tri(*i)).collect();
    let mut spots = HashMap::with_capacity(tris.len());
    let mut places: Vec<DVec3> = vec![];
    let named: Vec<[u32; 3]> = tris
        .iter()
        .map(|t| {
            t.map(|p| {
                *spots.entry((p + 0.0).to_array().map(f32::to_bits)).or_insert_with(|| {
                    places.push(p.as_dvec3());
                    places.len() as u32 - 1
                })
            })
        })
        .collect();
    let mut sides: Vec<(u32, u32, u32)> = (0..named.len())
        .into_par_iter()
        .flat_map_iter(|i| {
            let t = named[i];
            (0..3).map(move |k| (t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3]), i as u32))
        })
        .collect();
    sides.par_sort_unstable();
    let mut next = vec![[u32::MAX; 3]; tris.len()];
    for group in sides.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
        if let [a, b] = group {
            for (i, other) in [(a.2, b.2), (b.2, a.2)] {
                let t = named[i as usize];
                let k = (0..3).find(|&k| (t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3])) == (a.0, a.1)).unwrap();
                next[i as usize][k] = other;
            }
        }
    }

    // Start small, and let the plane settle while the face grows.
    let spread = |plane: &Plane, most: usize| {
        let mut seen = vec![false; tris.len()];
        let mut list = vec![mine as u32];
        seen[mine] = true;
        let mut i = 0;
        while i < list.len() && list.len() < most {
            for n in next[list[i] as usize].into_iter().filter(|n| *n != u32::MAX) {
                let t = &tris[n as usize];
                if !seen[n as usize] && plane.off(t) <= uneven && alike(t, plane.normal, uneven) {
                    seen[n as usize] = true;
                    list.push(n);
                }
            }
            i += 1;
        }
        list
    };
    let fit = |list: &[u32]| Plane::fit(list.iter().map(|i| &tris[*i as usize]));
    let far = |p: &Plane, list: &[u32]| list.iter().map(|i| p.off(&tris[*i as usize])).fold(0.0, f64::max);
    let mut plane = start;
    let mut most = 64;
    let mut list: Vec<u32> = vec![];
    let mut rounds = 0;
    loop {
        let mut new = spread(&plane, most);
        new.sort_unstable();
        let full = new.len() >= most;
        let same = new == list;
        list = new;
        rounds += !full as usize;
        // On a round surface the middle moves away from the place. The face
        // ends there, and stays with the plane that all of it fits.
        let better = fit(&list).filter(|p| far(p, &list) <= uneven * 1.25);
        if !full && (same || rounds >= 4 || better.is_none()) {
            break;
        }
        most *= if full { 4 } else { 1 };
        match better {
            Some(p) => plane = p,
            None => most = usize::MAX,
        }
    }
    if list.len() == 1 {
        plane = Plane { point: middle(&own), normal: first };
    }
    let worst = |p: &Plane| far(p, &list);
    // Most faces are meant to be square to the body.
    for axis in [DVec3::X, DVec3::Y, DVec3::Z] {
        let straight = Plane { normal: axis * plane.normal.dot(axis).signum(), ..plane };
        if plane.normal.dot(axis).abs() > 1.0 - 6e-8 && worst(&straight) <= uneven.max(worst(&plane)) {
            plane = straight;
        }
    }
    // The order of the triangles must not show, as it changes in a file.
    plane.normal = ((plane.normal * 1e8).round() / 1e8).normalize();
    plane.point = plane.normal * ((plane.point.dot(plane.normal) * 1e6).round() / 1e6);

    let mut within = vec![false; tris.len()];
    list.iter().for_each(|i| within[*i as usize] = true);
    let x = plane.normal.any_orthonormal_vector();
    let y = plane.normal.cross(x);
    let flat = |p: DVec3| DVec2::new(p.dot(x), p.dot(y));
    let lift = |p: DVec2| (plane.point + x * p.x + y * p.y).as_vec3();
    let mut out: Vec<(u32, u32)> = vec![];
    for i in &list {
        for k in 0..3 {
            let n = next[*i as usize][k];
            if n == u32::MAX || !within[n as usize] {
                out.push((named[*i as usize][k], named[*i as usize][(k + 1) % 3]));
            }
        }
    }
    let mut loops: Vec<Vec<DVec2>> = chains(out, |v| flat(places[v as usize])).into_iter().map(begin).collect();
    loops.sort_by(|a, b| (a[0].x, a[0].y).partial_cmp(&(b[0].x, b[0].y)).unwrap());
    let slack = uneven.clamp(0.005, 0.5);
    let mut rims = vec![];
    let (mut ring_of, mut rings) = (vec![], vec![]);
    let mut plain = vec![];
    for l in &loops {
        let l = begin(simpler(l, slack));
        if l.len() < 3 {
            continue;
        }
        if let Some((c, r)) = circle(&l, slack) {
            let ring: Vec<DVec2> = (0..=96).map(|i| c + DVec2::from_angle(TAU * (i % 96) as f64 / 96.0) * r).collect();
            rims.push(Rim { points: ring.into_iter().map(lift).collect(), seam: false });
        } else {
            rims.extend((0..l.len()).map(|i| Rim { points: vec![lift(l[i]), lift(l[(i + 1) % l.len()])], seam: false }));
        }
        ring_of.resize(rims.len(), rings.len() as u32);
        let side = |i: usize| (l[i], l[(i + 1) % l.len()]);
        let (mut long, mut middle, mut area) = (0.0, DVec2::ZERO, 0.0);
        for (a, b) in (0..l.len()).map(side) {
            long += a.distance(b);
            middle += (a + b) / 2.0 * a.distance(b);
            area += (a - l[0]).perp_dot(b - l[0]);
        }
        rings.push(Ring { middle: lift(middle / long), length: long as f32, hole: area < 0.0 });
        plain.push(l);
    }
    if rims.len() > MOST_RIMS {
        let mut order: Vec<usize> = (0..rims.len()).collect();
        order.sort_by(|a, b| length(&rims[*b]).total_cmp(&length(&rims[*a])));
        order.truncate(MOST_RIMS);
        order.sort_unstable();
        (rims, ring_of) = order.into_iter().map(|i| (rims[i].clone(), ring_of[i])).unzip();
    }
    let cover = if list.len() <= 20_000 {
        list.iter().map(|i| tris[*i as usize]).collect()
    } else {
        let all: Vec<Vec3> = plain.iter().flatten().map(|p| lift(*p)).collect();
        planar::triangles(&plain).into_iter().map(|t| t.map(|i| all[i as usize])).collect()
    };
    Some(Patch {
        off: worst(&plane),
        area: list.iter().map(|i| cross(&tris[*i as usize]).length() / 2.0).sum(),
        tris: list.iter().map(|i| ids[*i as usize]).collect(),
        point: plane.point + x * at.dot(x) + y * at.dot(y),
        normal: plane.normal,
        rims,
        ring_of,
        rings,
        loops: plain.iter().map(|l| l.iter().map(|p| lift(*p)).collect()).collect(),
        cover,
    })
}

/// Puts the sides around a face in order. The face is on their left.
fn chains(sides: Vec<(u32, u32)>, at: impl Fn(u32) -> DVec2) -> Vec<Vec<DVec2>> {
    let mut from: HashMap<u32, Vec<usize>> = HashMap::new();
    sides.iter().enumerate().for_each(|(i, s)| from.entry(s.0).or_default().push(i));
    let mut used = vec![false; sides.len()];
    let mut out = vec![];
    for s in 0..sides.len() {
        if used[s] {
            continue;
        }
        let (mut now, mut ring) = (s, vec![]);
        loop {
            used[now] = true;
            let (a, b) = (at(sides[now].0), at(sides[now].1));
            ring.push(a);
            if sides[now].1 == sides[s].0 {
                break;
            }
            // Where the face only touches itself in a point, stay on this side of it.
            let turn = |i: &usize| (a - b).angle_to(at(sides[*i].1) - b).rem_euclid(TAU);
            let free = from.get(&sides[now].1).into_iter().flatten().filter(|i| !used[**i]);
            match free.max_by(|p, q| turn(p).total_cmp(&turn(q))) {
                Some(n) => now = *n,
                None => break,
            }
        }
        out.push(ring);
    }
    out
}

/// Leaves out points that are nearly in line with their neighbours.
fn simpler(ring: &[DVec2], slack: f64) -> Vec<DVec2> {
    let n = ring.len();
    if n < 4 {
        return ring.to_vec();
    }
    let farthest = |from: DVec2| (0..n).max_by(|a, b| ring[*a].distance_squared(from).total_cmp(&ring[*b].distance_squared(from))).unwrap();
    let a = farthest(ring.iter().sum::<DVec2>() / n as f64);
    let b = farthest(ring[a]);
    let mut keep = vec![false; n];
    (keep[a], keep[b]) = (true, true);
    let mut todo = vec![(a, if b > a { b } else { b + n }), (b, if a > b { a } else { a + n })];
    while let Some((i, j)) = todo.pop() {
        let (p, q) = (ring[i % n], ring[j % n]);
        let off = |k: usize| {
            let v = ring[k % n];
            v.distance(p + (q - p) * ((v - p).dot(q - p) / (q - p).length_squared().max(1e-18)).clamp(0.0, 1.0))
        };
        let Some((k, d)) = (i + 1..j).map(|k| (k, off(k))).max_by(|a, b| a.1.total_cmp(&b.1)) else { continue };
        if d > slack {
            keep[k % n] = true;
            todo.extend([(i, k), (k, j)]);
        }
    }
    (0..n).filter(|i| keep[*i]).map(|i| ring[i]).collect()
}

/// The circle that a ring of points stands for.
fn circle(ring: &[DVec2], slack: f64) -> Option<(DVec2, f64)> {
    if ring.len() < 12 {
        return None;
    }
    // Least squares for x² + y² = 2ax + 2by + c, around the middle.
    let mid = ring.iter().sum::<DVec2>() / ring.len() as f64;
    let (mut xx, mut xy, mut yy, mut xz, mut yz, mut zz) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    let (mut sx, mut sy) = (0.0, 0.0);
    for p in ring.iter().map(|p| *p - mid) {
        let z = p.length_squared();
        (xx, xy, yy, xz, yz, zz) = (xx + p.x * p.x, xy + p.x * p.y, yy + p.y * p.y, xz + p.x * z, yz + p.y * z, zz + z);
        (sx, sy) = (sx + p.x, sy + p.y);
    }
    debug_assert!(sx.abs() + sy.abs() < 1e-3 * (1.0 + mid.length()));
    let det = xx * yy - xy * xy;
    if det.abs() < 1e-12 {
        return None;
    }
    let c = DVec2::new(xz * yy - yz * xy, yz * xx - xz * xy) / (2.0 * det);
    let r = (zz / ring.len() as f64 + c.length_squared()).sqrt();
    let c = c + mid;
    let n = ring.len();
    let round = (0..n).all(|i| {
        let (a, b) = (ring[i] - c, ring[(i + 1) % n] - c);
        (a.length() - r).abs() < slack.max(r * 0.002) && a.angle_to(b).abs() < 0.6
    });
    round.then_some((c, r))
}

fn distance_to(t: &[Vec3; 3], p: DVec3) -> f64 {
    let [a, b, c] = t.map(|p| p.as_dvec3());
    let n = (b - a).cross(c - a);
    let sides = [(a, b), (b, c), (c, a)];
    if n.length_squared() > 0.0 && sides.iter().all(|(a, b)| (*b - *a).cross(p - *a).dot(n) >= 0.0) {
        return (p - a).dot(n.normalize()).abs();
    }
    let to = |(a, b): (DVec3, DVec3)| p.distance(a + (b - a) * ((p - a).dot(b - a) / (b - a).length_squared().max(1e-18)).clamp(0.0, 1.0));
    sides.map(to).into_iter().fold(f64::MAX, f64::min)
}

/// The triangle at a place that points the same way, if there is one that near.
fn nearest(part: &Part, at: DVec3, normal: DVec3, within: f64) -> Option<u32> {
    let (count, tri) = corners(part)?;
    let best = (0..count as u32)
        .into_par_iter()
        .filter_map(|i| {
            let t = tri(i);
            let c = cross(&t);
            let d = distance_to(&t, at);
            (d <= within && c.dot(normal) > 0.7 * c.length()).then_some((d, i))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))?;
    Some(best.1)
}

/// How far from its place a face may be to be the same one.
fn near(part: &Part, uneven: f64) -> f64 {
    (uneven * 4.0).max(part.bounds.size().length() as f64 * 1e-4).max(0.02)
}

impl Mark {
    pub fn new(part: &Part, at: Vec3, uneven: f64, reach: Option<f64>) -> Self {
        Self { at, uneven, reach, low: part.bounds.min, high: part.bounds.max }
    }

    /// How much larger all of the body is now, if it only was scaled.
    fn scaled(&self, now: &Aabb) -> Option<(f32, Vec3)> {
        let (was, is) = (self.high - self.low, now.size());
        let by = is / was.max(Vec3::splat(1e-9));
        let k = by.max_element();
        let even = by.min_element() > k * 0.999 && (k - 1.0).abs() > 1e-3;
        even.then(|| (k, now.min + (self.at - self.low) * k))
    }

    /// Where the place is on the body as it is now.
    fn seed(&self, part: &Part, normal: DVec3) -> Option<(u32, Mark)> {
        if let Some((k, at)) = self.scaled(&part.bounds) {
            let uneven = self.uneven * k as f64;
            if let Some(t) = nearest(part, at.as_dvec3(), normal, near(part, uneven)) {
                return Some((t, Mark { at, uneven, reach: self.reach.map(|r| r * k as f64), ..*self }));
            }
        }
        if let Some(t) = nearest(part, self.at.as_dvec3(), normal, near(part, self.uneven)) {
            return Some((t, *self));
        }
        // The face may have moved in or out.
        let (from, dir) = (self.at, normal.as_vec3());
        let out = part.through(from, dir).into_iter().chain(part.through(from, -dir).into_iter().map(|(d, t)| (-d, t)));
        let (_, tri) = corners(part)?;
        let faces = out.filter(|(_, t)| cross(&tri(*t)).normalize_or_zero().dot(normal) > 0.7);
        let (d, t) = faces.min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))?;
        Some((t, Mark { at: from + dir * d, ..*self }))
    }
}

impl Part {
    /// The face at a place of a body without faces of its own. `normal` is the
    /// way it pointed when it was picked.
    pub fn patch(&self, mark: &Mark, normal: Vec3) -> Option<Arc<Patch>> {
        if self.is_solid() {
            return None;
        }
        let known = |l: &[(Mark, Vec3, Option<Arc<Patch>>)]| l.iter().find(|k| k.0 == *mark && k.1 == normal).map(|k| k.2.clone());
        if let Some(p) = known(&self.patches.lock().unwrap()) {
            return p;
        }
        let found = mark.seed(self, normal.as_dvec3()).and_then(|(t, m)| grow(self, t, &m)).map(Arc::new);
        self.keep_patch(*mark, normal, found.clone());
        found
    }

    /// The face around a triangle that was just hit.
    pub fn patch_at(&self, tri: u32, mark: &Mark) -> Option<Arc<Patch>> {
        // Where shells overlap, several triangles are at the same place. Start
        // from the one that will be found there later, too.
        let normal = cross(&corners(self)?.1(tri)).try_normalize()?;
        let seed = nearest(self, mark.at.as_dvec3(), normal, near(self, mark.uneven)).unwrap_or(tri);
        let patch = Arc::new(grow(self, seed, mark)?);
        self.keep_patch(*mark, patch.normal.as_vec3(), Some(patch.clone()));
        Some(patch)
    }

    fn keep_patch(&self, mark: Mark, normal: Vec3, patch: Option<Arc<Patch>>) {
        let mut list = self.patches.lock().unwrap();
        list.retain(|k| !(k.0 == mark && k.1 == normal));
        if list.len() >= 32 {
            list.remove(0);
        }
        list.push((mark, normal, patch));
    }

    /// The edges of a face that was made, ready to be found again.
    pub fn rims_of(&self, face: &FaceRef, patch: &Patch) -> Vec<(EdgeRef, Rim)> {
        let mut seen: HashMap<u32, u32> = HashMap::new();
        let few = patch.rings.len() <= MOST_RINGS;
        let one = |(i, rim): (usize, &Rim)| {
            let ring = patch.ring_of[i];
            let nth = seen.entry(ring).and_modify(|n| *n += 1).or_insert(0);
            let made = Made {
                face: face.clone(),
                rings: if few { patch.rings.clone() } else { vec![patch.rings[ring as usize]] },
                ring: if few { ring } else { 0 },
                nth: *nth,
                sides: patch.ring_of.iter().filter(|r| **r == ring).count() as u32,
                length: length(rim),
            };
            (EdgeRef { on: Some(Box::new(made)), ..EdgeRef::new(&patch.rims, i as u32) }, rim.clone())
        };
        patch.rims.iter().enumerate().map(one).collect()
    }

    /// Finds one of those edges on the body as it is now.
    pub(crate) fn rim_of(&self, edge: &EdgeRef, was: &Made) -> Option<Rim> {
        let mark = was.face.mark.as_ref()?;
        let patch = self.patch(mark, was.face.normal)?;
        // All of the body may have been scaled.
        let k = mark.scaled(&self.bounds).map_or(1.0, |s| s.0);
        let moved = |p: Vec3| if k == 1.0 { p } else { self.bounds.min + (p - mark.low) * k };
        let normal = patch.normal.as_vec3();
        // The loops that changed the least belong together, one to one.
        let mut pairs: Vec<(f32, usize, usize)> = vec![];
        for (i, a) in was.rings.iter().enumerate() {
            for (j, b) in patch.rings.iter().enumerate().filter(|b| b.1.hole == a.hole) {
                pairs.push(((moved(a.middle) - b.middle).reject_from(normal).length() + (a.length * k - b.length).abs() / 2.0, i, j));
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut from, mut to) = (vec![false; was.rings.len()], vec![false; patch.rings.len()]);
        let mut ring = None;
        for (_, i, j) in pairs {
            if !from[i] && !to[j] {
                (from[i], to[j]) = (true, true);
                if i == was.ring as usize {
                    ring = Some(j);
                    break;
                }
            }
        }
        let ring = ring?;
        let sides: Vec<&Rim> = patch.rims.iter().zip(&patch.ring_of).filter(|r| *r.1 as usize == ring).map(|r| r.0).collect();
        // The face is always on their left, so the direction tells opposite sides apart.
        let alike = |r: &&Rim| {
            let along = EdgeRef::shape(r).1;
            along.dot(edge.along) > 0.95 || along == Vec3::ZERO && edge.along == Vec3::ZERO
        };
        if sides.len() == was.sides as usize
            && let Some(r) = sides.get(was.nth as usize).filter(|r| alike(r))
        {
            return Some((*r).clone());
        }
        let (a, b) = (was.rings.get(was.ring as usize)?, patch.rings[ring]);
        let place = (edge.middle - a.middle) / a.length;
        let far = |r: &Rim| ((EdgeRef::shape(r).0 - b.middle) / b.length).distance(place) + (length(r) / b.length - was.length / a.length).abs();
        sides.into_iter().filter(alike).min_by(|a, b| far(a).total_cmp(&far(b))).cloned()
    }

    /// The triangle that lies farthest out on one side and faces that way, and
    /// a place on it.
    pub fn outermost(&self, way: DVec3) -> Option<(u32, Vec3)> {
        let (count, tri) = corners(self)?;
        let middle = |t: &[Vec3; 3]| t.iter().map(|p| p.as_dvec3()).sum::<DVec3>() / 3.0;
        let best = (0..count as u32)
            .into_par_iter()
            .filter_map(|i| {
                let t = tri(i);
                let c = cross(&t);
                let far = (middle(&t).dot(way) * 1e3).round();
                (c.length() > 0.0 && c.dot(way) > 0.999 * c.length()).then(|| (far, c.length(), i))
            })
            // The largest one of those that are as far out.
            .max_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)).then(b.2.cmp(&a.2)))?;
        Some((best.2, middle(&tri(best.2)).as_vec3()))
    }

    /// Every triangle on a ray, with its distance.
    fn through(&self, from: Vec3, dir: Vec3) -> Vec<(f32, u32)> {
        let Some((count, tri)) = corners(self) else { return vec![] };
        let hit = |i: u32| {
            let [a, b, c] = tri(i);
            crate::mesh::ray_triangle(from, dir, a, b, c).map(|h| (h.0, i))
        };
        (0..count as u32).into_par_iter().filter_map(hit).collect()
    }
}
