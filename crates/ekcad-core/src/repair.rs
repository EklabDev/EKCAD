//! Mends meshes from elsewhere, and looks for what a printer cannot make.

use crate::mesh::{Rgba, SculptMesh, TriMesh};
use crate::simplify::paint_faces;
use glam::Vec3;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Report {
    /// Triangles without an area, or there twice.
    pub dropped: usize,
    pub turned: usize,
    pub filled: usize,
    pub closed: bool,
}

impl Report {
    pub fn text(&self) -> Option<String> {
        let mut out = Vec::new();
        if self.filled > 0 {
            out.push(format!("{} closed", if self.filled == 1 { "1 hole was".into() } else { format!("{} holes were", self.filled) }));
        }
        if self.turned > 0 {
            out.push(format!("{} triangles faced the wrong way", self.turned));
        }
        if self.dropped > 0 {
            out.push(format!("{} useless triangles were left out", self.dropped));
        }
        let mended = (!out.is_empty()).then(|| format!("Mended: {}.", out.join(", ")));
        let open = (!self.closed).then(|| "It still has open edges.".to_string());
        let all: Vec<String> = mended.into_iter().chain(open).collect();
        (!all.is_empty()).then(|| all.join(" "))
    }
}

/// Joins what nearly touches, turns every triangle outward and closes holes.
pub fn repair(mesh: &TriMesh) -> (TriMesh, Report) {
    let mut report = Report::default();
    // Join vertices that differ only by rounding.
    let size = mesh.bounds().size().max_element().max(1e-6);
    let step = size * 2e-6;
    let mut near = mesh.clone();
    let mut spots: HashMap<[i64; 3], Vec3> = HashMap::with_capacity(near.positions.len());
    for p in &mut near.positions {
        let cell = |v: f32| (v / step).round() as i64;
        let key = [cell(p.x), cell(p.y), cell(p.z)];
        // Its neighbours too, or two points could round apart.
        let found = (0..27).find_map(|i| spots.get(&[key[0] + i % 3 - 1, key[1] + i / 3 % 3 - 1, key[2] + i / 9 - 1]).filter(|q| q.distance(*p) <= step));
        *p = *found.unwrap_or(p);
        spots.entry(key).or_insert(*p);
    }
    let (positions, mut tris, mut paint) = near.weld();
    let before = mesh.tris.len();
    let mut seen = HashSet::with_capacity(tris.len());
    let fresh: Vec<bool> = tris
        .iter()
        .map(|t| {
            let mut key = *t;
            key.sort_unstable();
            seen.insert(key)
        })
        .collect();
    let mut keep = fresh.iter();
    tris.retain(|_| *keep.next().unwrap());
    let mut keep = fresh.iter();
    paint.retain(|_| *keep.next().unwrap());
    report.dropped = before - tris.len();

    report.turned = turn_outward(&positions, &mut tris);
    let mut positions = positions;
    report.filled = close_holes(&mut positions, &mut tris, &mut paint);
    let whole = TriMesh::new(positions, tris, [0; 4]);
    report.closed = whole.is_watertight();
    (paint_faces(&whole, &paint), report)
}

type Sides = HashMap<(u32, u32), Vec<(u32, bool)>>;

/// The triangles at every edge, and whether they run along it upward.
fn sides(tris: &[[u32; 3]]) -> Sides {
    let mut out: Sides = HashMap::with_capacity(tris.len() * 3 / 2);
    for (t, tri) in tris.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            out.entry((a.min(b), a.max(b))).or_default().push((t as u32, a < b));
        }
    }
    out
}

fn turn_outward(positions: &[Vec3], tris: &mut [[u32; 3]]) -> usize {
    let sides = sides(tris);
    let mut turn: Vec<Option<bool>> = vec![None; tris.len()];
    let mut total = 0;
    for first in 0..tris.len() {
        if turn[first].is_some() {
            continue;
        }
        turn[first] = Some(false);
        let mut piece = vec![first];
        let mut at = 0;
        while at < piece.len() {
            let t = piece[at];
            at += 1;
            for k in 0..3 {
                let (a, b) = (tris[t][k], tris[t][(k + 1) % 3]);
                let list = &sides[&(a.min(b), a.max(b))];
                // More than two at an edge say nothing about each other.
                if let [x, y] = list[..] {
                    let o = if x.0 as usize == t { y } else { x };
                    if turn[o.0 as usize].is_none() {
                        turn[o.0 as usize] = Some(turn[t].unwrap() ^ (x.1 == y.1));
                        piece.push(o.0 as usize);
                    }
                }
            }
        }
        // Its volume tells whether the whole piece is inside out.
        let volume: f64 = piece
            .iter()
            .map(|&t| {
                let [a, b, c] = tris[t].map(|i| positions[i as usize].as_dvec3());
                a.dot(b.cross(c)) * if turn[t] == Some(true) { -1.0 } else { 1.0 }
            })
            .sum();
        // A hollow inside another piece faces inward and is right to do so. That
        // only shows when nothing else was wrong with it.
        let mixed = piece.iter().any(|&t| turn[t] == Some(true));
        let alone = piece.len() == tris.len();
        let flip = volume < 0.0 && (mixed || alone);
        for t in piece {
            if (turn[t] == Some(true)) != flip {
                tris[t].swap(1, 2);
                total += 1;
            }
        }
    }
    total
}

fn close_holes(positions: &mut Vec<Vec3>, tris: &mut Vec<[u32; 3]>, paint: &mut Vec<Rgba>) -> usize {
    // Open edges, the way a triangle that closes them would run.
    let mut next: HashMap<u32, Vec<(u32, Rgba)>> = HashMap::new();
    for ((a, b), list) in sides(tris) {
        if let [(t, up)] = list[..] {
            let (from, to) = if up { (b, a) } else { (a, b) };
            next.entry(from).or_default().push((to, paint[t as usize]));
        }
    }
    let mut starts: Vec<u32> = next.keys().copied().collect();
    starts.sort_unstable();
    let mut filled = 0;
    for s in starts {
        while let Some((mut at, color)) = next.get_mut(&s).and_then(|l| l.pop()) {
            let mut ring = vec![s];
            while at != s {
                ring.push(at);
                match next.get_mut(&at).and_then(|l| l.pop()) {
                    Some(n) => at = n.0,
                    None => break,
                }
            }
            if at != s || ring.len() < 3 {
                continue;
            }
            filled += 1;
            if ring.len() == 3 {
                tris.push([ring[0], ring[1], ring[2]]);
                paint.push(color);
                continue;
            }
            let middle = ring.iter().map(|&i| positions[i as usize]).sum::<Vec3>() / ring.len() as f32;
            positions.push(middle);
            let m = positions.len() as u32 - 1;
            for i in 0..ring.len() {
                tris.push([ring[i], ring[(i + 1) % ring.len()], m]);
                paint.push(color);
            }
        }
    }
    filled
}

/// Walls thinner than `least`: the share of the surface, from 0 to 1, and some
/// of the places.
pub fn thin_walls(mesh: &TriMesh, least: f32) -> (f32, Vec<Vec3>) {
    if mesh.tris.is_empty() {
        return (0.0, vec![]);
    }
    let shell = SculptMesh::new(TriMesh { mask: vec![], ..mesh.clone() });
    // Look at evenly spread places, so that long triangles count for their size.
    const PLACES: usize = 6000;
    let mut sums = Vec::with_capacity(shell.tris.len());
    let mut total = 0f64;
    for t in &shell.tris {
        let [a, b, c] = t.map(|i| shell.positions[i as usize]);
        total += (b - a).cross(c - a).length() as f64;
        sums.push(total);
    }
    let found: Vec<Vec3> = (0..PLACES)
        .into_par_iter()
        .filter_map(|i| {
            let t = sums.partition_point(|s| *s < total * (i as f64 + 0.5) / PLACES as f64).min(sums.len() - 1);
            let [a, b, c] = shell.tris[t].map(|i| shell.positions[i as usize]);
            let (u, v) = ((i as f32 * 0.618_034).fract(), (i as f32 * 0.754_877_7).fract());
            let (u, v) = if u + v > 1.0 { (1.0 - u, 1.0 - v) } else { (u, v) };
            let p = a + (b - a) * u + (c - a) * v;
            let n = (b - a).cross(c - a).normalize_or_zero();
            let hit = shell.raycast(p - n * 1e-3, -n)?;
            // The other side has to face away, or it is only a sharp corner.
            let other = shell.tri_normal(hit.tri);
            (hit.distance + 1e-3 < least * 0.98 && other.dot(n) < -0.85).then_some(p)
        })
        .collect();
    let share = found.len() as f32 / PLACES as f32;
    (share, found.into_iter().take(400).collect())
}
