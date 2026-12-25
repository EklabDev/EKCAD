//! Uniform remeshing: rebuilds any closed surface as one even, watertight mesh.
//!
//! 1. Sample signed distance to the surface on a grid, near the surface only.
//!    Inside/outside comes from counting surface crossings, so overlapping
//!    shapes fuse and buried surfaces vanish.
//! 2. Dual marching cubes: one vertex per surface sheet per cell, one quad per
//!    grid edge that crosses the surface.
//! 3. Pull vertices back onto the original triangles, taking colour and rest
//!    position from there.

use crate::mesh::{Rgba, TriMesh};
use glam::Vec3;
use rayon::prelude::*;

/// About 1.3 GB of working memory. A sparse grid would lift this later.
const MAX_CELLS: usize = 110_000_000;
const SLAB: usize = 8;
const NONE: u32 = u32::MAX;

#[derive(Debug, PartialEq)]
pub enum RemeshError {
    Empty,
    TooFine,
}

impl std::fmt::Display for RemeshError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Self::Empty => "Nothing to remesh: the shape has no volume.",
            Self::TooFine => "That detail level needs too much memory. Choose a lower one.",
        })
    }
}

/// Voxel size that gives roughly `target` triangles.
pub fn voxel_for_triangles(mesh: &TriMesh, target: usize) -> f32 {
    // A surface patch crosses grid edges in proportion to its area seen along each axis.
    let crossings: f64 = mesh
        .tris
        .par_iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| mesh.positions[i as usize]);
            let n = (b - a).cross(c - a) * 0.5;
            (n.x.abs() + n.y.abs() + n.z.abs()) as f64
        })
        .sum();
    (2.0 * crossings / target.max(100) as f64).sqrt() as f32
}

#[derive(Clone, Copy)]
struct Sample {
    /// Signed distance, negative inside. Infinite away from the surface.
    d: f32,
    /// Nearest source triangle.
    tri: u32,
}

struct Grid {
    origin: Vec3,
    h: f32,
    n: [usize; 3],
}

impl Grid {
    /// Columns along z are contiguous and rows of y form the parallel slabs.
    fn index(&self, x: usize, y: usize, z: usize) -> usize {
        (y * self.n[0] + x) * self.n[2] + z
    }
    fn point(&self, x: usize, y: usize, z: usize) -> Vec3 {
        self.origin + Vec3::new(x as f32, y as f32, z as f32) * self.h
    }
    /// Grid range covering [lo, hi] on an axis.
    fn range(&self, axis: usize, lo: f32, hi: f32) -> std::ops::Range<usize> {
        let to = |v: f32| (v - self.origin[axis]) / self.h;
        let a = to(lo).ceil().max(0.0) as usize;
        a..((to(hi).floor() + 1.0).max(0.0) as usize).min(self.n[axis])
    }
}

pub fn remesh(src: &TriMesh, h: f32) -> Result<TriMesh, RemeshError> {
    if src.tris.is_empty() || !h.is_finite() || h <= 0.0 {
        return Err(RemeshError::Empty);
    }
    let b = src.bounds();
    // The uneven offset keeps grid lines off flat faces and shared edges.
    let origin = b.min - Vec3::new(1.5137, 1.5271, 1.5419) * h;
    let dims = (b.size() / h).to_array();
    if dims.iter().map(|d| *d as f64 + 5.0).product::<f64>() > MAX_CELLS as f64 {
        return Err(RemeshError::TooFine);
    }
    let grid = Grid { origin, h, n: dims.map(|d| d.ceil() as usize + 5) };
    let samples = sample(src, &grid);
    let out = extract(src, &grid, &samples);
    if out.tris.is_empty() { Err(RemeshError::Empty) } else { Ok(out) }
}

fn sample(src: &TriMesh, grid: &Grid) -> Vec<Sample> {
    let [nx, ny, nz] = grid.n;
    let h = grid.h;
    let band = h * 1.01;
    let slabs = ny.div_ceil(SLAB);

    // Sort triangles into slabs. Big ones are cut up for the distance pass, so
    // that a long thin diagonal does not visit its whole bounding box.
    type Bins = (Vec<Vec<([Vec3; 3], u32)>>, Vec<Vec<u32>>);
    let bins: Vec<Bins> = src
        .tris
        .par_chunks(16_384)
        .enumerate()
        .map(|(c, chunk)| {
            let mut near = vec![Vec::new(); slabs];
            let mut cross = vec![Vec::new(); slabs];
            for (i, t) in chunk.iter().enumerate() {
                let id = (c * 16_384 + i) as u32;
                let tri = t.map(|i| src.positions[i as usize]);
                let (lo, hi) = span(&tri, 1);
                let r = grid.range(1, lo, hi);
                if !r.is_empty() {
                    (r.start / SLAB..=(r.end - 1) / SLAB).for_each(|s| cross[s].push(id));
                }
                cut_up(tri, h * 8.0, &mut |piece| {
                    let (lo, hi) = span(&piece, 1);
                    let r = grid.range(1, lo - band, hi + band);
                    if !r.is_empty() {
                        (r.start / SLAB..=(r.end - 1) / SLAB).for_each(|s| near[s].push((piece, id)));
                    }
                });
            }
            (near, cross)
        })
        .collect();

    let mut samples = vec![Sample { d: f32::INFINITY, tri: NONE }; nx * ny * nz];
    samples.par_chunks_mut(nx * nz * SLAB).enumerate().for_each(|(s, slab)| {
        let y0 = s * SLAB;
        let y1 = (y0 + SLAB).min(ny);
        for (tri, id) in bins.iter().flat_map(|b| &b.0[s]) {
            let r: [_; 3] = std::array::from_fn(|k| {
                let (lo, hi) = span(tri, k);
                grid.range(k, lo - band, hi + band)
            });
            for y in r[1].start.max(y0)..r[1].end.min(y1) {
                for x in r[0].clone() {
                    let col = ((y - y0) * nx + x) * nz;
                    for z in r[2].clone() {
                        let p = grid.point(x, y, z);
                        let d2 = closest_on_triangle(p, tri).0.distance_squared(p);
                        let cell = &mut slab[col + z];
                        if d2 < cell.d && d2 <= band * band {
                            *cell = Sample { d: d2, tri: *id };
                        }
                    }
                }
            }
        }

        // Count surface crossings up each column to tell inside from outside.
        let mut hits: Vec<(u32, f32, i32)> = Vec::new();
        for &id in bins.iter().flat_map(|b| &b.1[s]) {
            let tri = src.tris[id as usize].map(|i| src.positions[i as usize]);
            let (xs, ys) = (span(&tri, 0), span(&tri, 1));
            let xr = grid.range(0, xs.0, xs.1);
            let yr = grid.range(1, ys.0, ys.1);
            for y in yr.start.max(y0)..yr.end.min(y1) {
                for x in xr.clone() {
                    if let Some((z, dir)) = column_hit(grid.point(x, y, 0), &tri) {
                        hits.push((((y - y0) * nx + x) as u32, z, dir));
                    }
                }
            }
        }
        hits.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let mut hits = hits.into_iter().peekable();
        for (c, column) in slab.chunks_mut(nz).enumerate() {
            let mut winding = 0;
            for (z, cell) in column.iter_mut().enumerate() {
                let height = grid.origin.z + z as f32 * h;
                while let Some(hit) = hits.next_if(|k| k.0 as usize == c && k.1 <= height) {
                    winding += hit.2;
                }
                let d = cell.d.sqrt();
                cell.d = if winding > 0 { -d } else { d };
            }
            while hits.next_if(|k| k.0 as usize == c).is_some() {}
        }
    });
    samples
}

fn span(tri: &[Vec3; 3], axis: usize) -> (f32, f32) {
    let [a, b, c] = tri.map(|p| p[axis]);
    (a.min(b).min(c), a.max(b).max(c))
}

fn cut_up(tri: [Vec3; 3], max: f32, out: &mut impl FnMut([Vec3; 3])) {
    let [a, b, c] = tri;
    let len = [a.distance_squared(b), b.distance_squared(c), c.distance_squared(a)];
    let k = if len[0] >= len[1] && len[0] >= len[2] { 0 } else if len[1] >= len[2] { 1 } else { 2 };
    if len[k] <= max * max {
        return out(tri);
    }
    let (p, q, r) = (tri[k], tri[(k + 1) % 3], tri[(k + 2) % 3]);
    let m = (p + q) * 0.5;
    cut_up([p, m, r], max, out);
    cut_up([m, q, r], max, out);
}

/// Where the vertical line through `p` meets the triangle, and whether going up
/// there enters (+1) or leaves (-1) the solid. Two triangles sharing an edge
/// always agree on which of them owns a line through it.
fn column_hit(p: Vec3, tri: &[Vec3; 3]) -> Option<(f32, i32)> {
    let side = |a: Vec3, b: Vec3| {
        let swap = (a.x, a.y) > (b.x, b.y);
        let (s, e) = if swap { (b, a) } else { (a, b) };
        let (s, e, p) = (s.as_dvec3(), e.as_dvec3(), p.as_dvec3());
        ((e.x - s.x) * (p.y - s.y) - (e.y - s.y) * (p.x - s.x) > 0.0) != swap
    };
    let [a, b, c] = *tri;
    let s = side(a, b);
    if side(b, c) != s || side(c, a) != s {
        return None;
    }
    let n = (b - a).as_dvec3().cross((c - a).as_dvec3());
    if n.z == 0.0 {
        return None;
    }
    let d = (p - a).as_dvec3();
    Some(((a.z as f64 - (n.x * d.x + n.y * d.y) / n.z) as f32, if n.z < 0.0 { 1 } else { -1 }))
}

/// Closest point on a triangle, with its barycentric weights.
pub fn closest_on_triangle(p: Vec3, tri: &[Vec3; 3]) -> (Vec3, [f32; 3]) {
    let [a, b, c] = *tri;
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a + ab * v, [1.0 - v, v, 0.0]);
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a + ac * w, [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * w, [0.0, 1.0 - w, w]);
    }
    let sum = va + vb + vc;
    if sum <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let (v, w) = (vb / sum, vc / sum);
    (a + ab * v + ac * w, [1.0 - v - w, v, w])
}

// Cell corners are numbered x + 2y + 4z. Edges run along x, then y, then z.
const EDGES: [(usize, usize); 12] = [
    (0, 1), (2, 3), (4, 5), (6, 7),
    (0, 2), (1, 3), (4, 6), (5, 7),
    (0, 4), (1, 5), (2, 6), (3, 7),
];
const FACES: [[usize; 4]; 6] =
    [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]];

/// For each inside/outside pattern of a cell: which surface sheet each edge
/// belongs to (255 for none), and how many sheets there are.
fn sheet_table() -> Vec<([u8; 12], u8)> {
    let edge = |a: usize, b: usize| EDGES.iter().position(|&e| e == (a.min(b), a.max(b))).unwrap();
    (0..256usize)
        .map(|mask| {
            let inside = |c: usize| mask >> c & 1 == 1;
            let mut group: [usize; 12] = std::array::from_fn(|i| i);
            let mut join = |a: usize, b: usize| {
                let (from, to) = (group[a], group[b]);
                group.iter_mut().filter(|g| **g == from).for_each(|g| *g = to);
            };
            for f in FACES {
                let e: [usize; 4] = std::array::from_fn(|i| edge(f[i], f[(i + 1) % 4]));
                let crossed: Vec<usize> = (0..4).filter(|&i| inside(f[i]) != inside(f[(i + 1) % 4])).collect();
                match crossed[..] {
                    [a, b] => join(e[a], e[b]),
                    // Both cells sharing this face keep the inside corners apart.
                    [_, _, _, _] => (0..4).filter(|&i| inside(f[i])).for_each(|i| join(e[(i + 3) % 4], e[i])),
                    _ => {}
                }
            }
            let mut names = Vec::new();
            let sheets = std::array::from_fn(|i| {
                if inside(EDGES[i].0) == inside(EDGES[i].1) {
                    return 255;
                }
                names.iter().position(|&n| n == group[i]).unwrap_or_else(|| {
                    names.push(group[i]);
                    names.len() - 1
                }) as u8
            });
            (sheets, names.len() as u8)
        })
        .collect()
}

fn extract(src: &TriMesh, grid: &Grid, samples: &[Sample]) -> TriMesh {
    let [nx, ny, nz] = grid.n;
    let table = sheet_table();
    let corner = |x, y, z, c: usize| &samples[grid.index(x + (c & 1), y + (c >> 1 & 1), z + (c >> 2))];
    let mask_at = |x, y, z| (0..8).fold(0, |m, c| m | (corner(x, y, z, c).d.is_sign_negative() as usize) << c);

    struct Row {
        cells: Vec<(u32, u32)>,
        verts: Vec<(Vec3, Rgba, Vec3, u8)>,
    }
    let rows: Vec<Row> = (0..ny - 1)
        .into_par_iter()
        .map(|y| {
            let mut row = Row { cells: Vec::new(), verts: Vec::new() };
            for x in 0..nx - 1 {
                for z in 0..nz - 1 {
                    let mask = mask_at(x, y, z);
                    if mask == 0 || mask == 255 {
                        continue;
                    }
                    let (sheets, count) = &table[mask];
                    row.cells.push(((x * nz + z) as u32, row.verts.len() as u32));
                    let base = grid.point(x, y, z);
                    let near: [Sample; 8] = std::array::from_fn(|c| *corner(x, y, z, c));
                    for s in 0..*count {
                        let (mut sum, mut n) = (Vec3::ZERO, 0.0);
                        for (e, &(a, b)) in EDGES.iter().enumerate().filter(|(e, _)| sheets[*e] == s) {
                            let (da, db) = (near[a].d.abs(), near[b].d.abs());
                            let t = if da + db > 0.0 && (da + db).is_finite() { da / (da + db) } else { 0.5 };
                            let at = |c: usize| Vec3::new((c & 1) as f32, (c >> 1 & 1) as f32, (c >> 2) as f32);
                            sum += at(a).lerp(at(b), t);
                            n += 1.0;
                            debug_assert!(e < 12);
                        }
                        row.verts.push(settle(src, base + sum / n * grid.h, &near, grid.h));
                    }
                }
            }
            row
        })
        .collect();

    // Number the vertices, then note where each cell's vertices begin.
    let mut starts = Vec::with_capacity(rows.len());
    let mut total = 0u32;
    for r in &rows {
        starts.push(total);
        total += r.verts.len() as u32;
    }
    let mut first = vec![NONE; nx * ny * nz];
    first.par_chunks_mut(nx * nz).zip(rows.par_iter().zip(&starts)).for_each(|(slab, (row, start))| {
        row.cells.iter().for_each(|&(cell, v)| slab[cell as usize] = start + v);
    });

    let tris: Vec<Vec<[u32; 3]>> = (0..ny - 1)
        .into_par_iter()
        .map(|y| {
            let mut out = Vec::new();
            let step = [nz as isize, (nx * nz) as isize, 1];
            for x in 0..nx - 1 {
                for z in 0..nz - 1 {
                    let i = grid.index(x, y, z);
                    let inside = samples[i].d.is_sign_negative();
                    let at = [x, y, z];
                    for a in 0..3 {
                        let (b, c) = ((a + 1) % 3, (a + 2) % 3);
                        let other = samples[(i as isize + step[a]) as usize].d.is_sign_negative();
                        // The grid border is always outside, so no quad is lost here.
                        if inside == other || at[b] == 0 || at[c] == 0 {
                            continue;
                        }
                        // The four cells around this edge, anticlockwise seen from +a.
                        let quad = [(0, 0), (1, 0), (1, 1), (0, 1)].map(|(db, dc)| {
                            let mut p = at;
                            p[b] -= db;
                            p[c] -= dc;
                            let from = db << b | dc << c;
                            let e = EDGES.iter().position(|&e| e == (from, from | 1 << a)).unwrap();
                            first[grid.index(p[0], p[1], p[2])] + table[mask_at(p[0], p[1], p[2])].0[e] as u32
                        });
                        let [p, q, r, s] = if inside { quad } else { [quad[3], quad[2], quad[1], quad[0]] };
                        let pos = |v: u32| {
                            let row = starts.partition_point(|&s| s <= v) - 1;
                            rows[row].verts[(v - starts[row]) as usize].0
                        };
                        if pos(p).distance_squared(pos(r)) <= pos(q).distance_squared(pos(s)) {
                            out.extend([[p, q, r], [p, r, s]]);
                        } else {
                            out.extend([[q, r, s], [q, s, p]]);
                        }
                    }
                }
            }
            out
        })
        .collect();

    let mut mesh = TriMesh { tris: tris.concat(), ..Default::default() };
    for (p, c, r, m) in rows.into_iter().flat_map(|r| r.verts) {
        mesh.positions.push(p);
        mesh.colors.push(c);
        mesh.rest.push(r);
        if !src.mask.is_empty() {
            mesh.mask.push(m);
        }
    }
    mesh
}

/// Pulls a vertex onto the source surface and picks up its attributes.
fn settle(src: &TriMesh, p: Vec3, near: &[Sample; 8], h: f32) -> (Vec3, Rgba, Vec3, u8) {
    let mut best = (f32::INFINITY, p, NONE, [1.0, 0.0, 0.0]);
    let mut last = NONE;
    for s in near.iter().filter(|s| s.tri != NONE) {
        if s.tri == last {
            continue;
        }
        last = s.tri;
        let tri = src.tris[s.tri as usize].map(|i| src.positions[i as usize]);
        let (q, w) = closest_on_triangle(p, &tri);
        let d = q.distance_squared(p);
        if d < best.0 {
            best = (d, q, s.tri, w);
        }
    }
    let (d2, q, tri, w) = best;
    if tri == NONE {
        return (p, [200, 200, 200, 255], p, 0);
    }
    let t = src.tris[tri as usize];
    let rest = (0..3).map(|k| src.rest[t[k] as usize] * w[k]).sum();
    // Colours stand for filaments, so take the nearest instead of blending.
    let k = (0..3).max_by(|&a, &b| w[a].total_cmp(&w[b])).unwrap();
    // Farther than this means a buried surface, not the one being rebuilt.
    let at = if d2 <= (0.6 * h).powi(2) { q } else { p };
    let mask = (0..3).map(|k| src.masked(t[k] as usize) as f32 * w[k]).sum::<f32>().round() as u8;
    (at, src.colors[t[k] as usize], rest, mask)
}
