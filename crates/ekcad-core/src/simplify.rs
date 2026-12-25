//! Fewer triangles where they do no good, and more where the brush needs them.

use crate::mesh::{Rgba, TriMesh};
use glam::{DMat3, DVec3, Vec3};
use rayon::prelude::*;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

/// The squared distance to a set of planes, as a function of position.
#[derive(Clone, Copy, Default)]
struct Quadric {
    a: [f64; 6],
    b: DVec3,
    c: f64,
}

impl Quadric {
    fn plane(n: DVec3, p: DVec3, weight: f64) -> Self {
        let d = -n.dot(p);
        let w = n * weight;
        Self { a: [w.x * n.x, w.x * n.y, w.x * n.z, w.y * n.y, w.y * n.z, w.z * n.z], b: w * d, c: weight * d * d }
    }
    fn add(&mut self, o: &Self) {
        self.a.iter_mut().zip(&o.a).for_each(|(a, b)| *a += b);
        self.b += o.b;
        self.c += o.c;
    }
    fn matrix(&self) -> DMat3 {
        let [xx, xy, xz, yy, yz, zz] = self.a;
        DMat3::from_cols(DVec3::new(xx, xy, xz), DVec3::new(xy, yy, yz), DVec3::new(xz, yz, zz))
    }
    fn at(&self, p: DVec3) -> f64 {
        (p.dot(self.matrix() * p) + 2.0 * self.b.dot(p) + self.c).max(0.0)
    }
    /// The best place, unless the planes leave it open.
    fn best(&self) -> Option<DVec3> {
        let m = self.matrix();
        let size = self.a[0] + self.a[3] + self.a[5];
        (m.determinant().abs() > size.powi(3) * 1e-5).then(|| m.inverse() * -self.b).filter(|p| p.is_finite())
    }
}

struct Move {
    cost: f64,
    ends: [u32; 2],
    /// Older offers for the same vertices no longer count.
    age: [u32; 2],
    to: Vec3,
}
impl PartialEq for Move {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Move {}
impl PartialOrd for Move {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Move {
    fn cmp(&self, o: &Self) -> Ordering {
        o.cost.total_cmp(&self.cost).then(o.ends.cmp(&self.ends))
    }
}

struct Work<'a> {
    mesh: &'a mut TriMesh,
    /// The colour of each triangle.
    paint: Vec<Rgba>,
    alive: Vec<bool>,
    around: Vec<Vec<u32>>,
    quadrics: Vec<Quadric>,
    age: Vec<u32>,
}

impl Work<'_> {
    fn others(&self, v: u32) -> Vec<u32> {
        let mut out: Vec<u32> =
            self.around[v as usize].iter().flat_map(|&t| self.mesh.tris[t as usize]).filter(|i| *i != v).collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    fn offer(&self, a: u32, b: u32) -> Option<Move> {
        // What is protected stays exactly as it is.
        let held = |v: u32| self.mesh.masked(v as usize) > 127;
        if held(a) || held(b) {
            return None;
        }
        let mut q = self.quadrics[a as usize];
        q.add(&self.quadrics[b as usize]);
        let (pa, pb) = (self.mesh.positions[a as usize].as_dvec3(), self.mesh.positions[b as usize].as_dvec3());
        let long = pa.distance(pb);
        let middle = (pa + pb) / 2.0;
        let best = q.best().filter(|p| p.distance(middle) <= long * 1.5);
        let to = best.unwrap_or_else(|| {
            [middle, pa, pb].into_iter().min_by(|x, y| q.at(*x).total_cmp(&q.at(*y))).unwrap()
        });
        // On flat ground every place is as good. Prefer short edges there.
        let cost = q.at(to) + long * long * 1e-9;
        Some(Move { cost, ends: [a, b], age: [self.age[a as usize], self.age[b as usize]], to: to.as_vec3() })
    }

    /// Whether moving both ends there leaves a proper surface.
    fn allowed(&self, m: &Move) -> bool {
        let [a, b] = m.ends;
        let (na, nb) = (self.others(a), self.others(b));
        let shared = na.iter().filter(|v| nb.binary_search(v).is_ok()).count();
        let both = self.around[a as usize].iter().filter(|&&t| self.mesh.tris[t as usize].contains(&b)).count();
        if shared != 2 || both != 2 || na.len() + nb.len() < 8 {
            return false;
        }
        for v in [a, b] {
            for &t in &self.around[v as usize] {
                let tri = self.mesh.tris[t as usize];
                if tri.contains(&a) && tri.contains(&b) {
                    continue;
                }
                let at = |i: u32| self.mesh.positions[i as usize];
                let normal = |p: [Vec3; 3]| (p[1] - p[0]).cross(p[2] - p[0]);
                let old = normal(tri.map(at));
                let new = normal(tri.map(|i| if i == v { m.to } else { at(i) }));
                if new.length_squared() < 1e-20 || new.normalize_or_zero().dot(old.normalize_or_zero()) < 0.2 {
                    return false;
                }
            }
        }
        true
    }
}

/// Leaves about `target` triangles, taking those away that matter least to the
/// shape. Borders between colours and protected areas stay. `paint` holds one
/// colour per triangle; it comes back for the triangles that are left.
fn reduce_with(mut mesh: TriMesh, paint: Vec<Rgba>, target: usize, stop: &dyn Fn() -> bool) -> (TriMesh, Vec<Rgba>) {
    let n = mesh.positions.len();
    let mut around = vec![Vec::with_capacity(6); n];
    mesh.tris.iter().enumerate().for_each(|(t, tri)| tri.iter().for_each(|&i| around[i as usize].push(t as u32)));
    let planes: Vec<(DVec3, DVec3, f64)> = mesh
        .tris
        .par_iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| mesh.positions[i as usize].as_dvec3());
            let x = (b - a).cross(c - a);
            (x.normalize_or_zero(), a, x.length() / 2.0)
        })
        .collect();
    let mut quadrics: Vec<Quadric> = around
        .par_iter()
        .map(|list| {
            let mut q = Quadric::default();
            list.iter().for_each(|&t| q.add(&Quadric::plane(planes[t as usize].0, planes[t as usize].1, planes[t as usize].2 / 3.0)));
            q
        })
        .collect();
    let mut edges: Vec<[u32; 2]> = Vec::with_capacity(mesh.tris.len() * 3 / 2);
    for (t, tri) in mesh.tris.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            if a < b {
                edges.push([a, b]);
            }
            // A wall along every border between two colours keeps it in place.
            let border = around[a as usize].iter().any(|&o| paint[o as usize][..3] != paint[t][..3] && mesh.tris[o as usize].contains(&b));
            if border {
                let (pa, pb) = (mesh.positions[a as usize].as_dvec3(), mesh.positions[b as usize].as_dvec3());
                let side = (pb - pa).cross(planes[t].0).normalize_or_zero();
                let q = Quadric::plane(side, pa, pa.distance_squared(pb) * 4.0);
                quadrics[a as usize].add(&q);
                quadrics[b as usize].add(&q);
            }
        }
    }
    let count = mesh.tris.len();
    let mut w = Work { alive: vec![true; count], paint, around, quadrics, age: vec![0; n], mesh: &mut mesh };
    let mut queue: BinaryHeap<Move> = edges.par_iter().filter_map(|e| w.offer(e[0], e[1])).collect::<Vec<_>>().into();
    let mut left = count;
    let mut turns = 0u32;
    while left > target {
        let Some(m) = queue.pop() else { break };
        turns += 1;
        if turns.is_multiple_of(8192) && stop() {
            break;
        }
        let [a, b] = m.ends;
        if m.age != [w.age[a as usize], w.age[b as usize]] || !w.allowed(&m) {
            continue;
        }
        let (pa, pb) = (w.mesh.positions[a as usize], w.mesh.positions[b as usize]);
        let t = ((m.to - pa).dot(pb - pa) / pa.distance_squared(pb).max(1e-20)).clamp(0.0, 1.0);
        w.mesh.positions[a as usize] = m.to;
        w.mesh.rest[a as usize] = w.mesh.rest[a as usize].lerp(w.mesh.rest[b as usize], t);
        if t > 0.5 {
            w.mesh.colors[a as usize] = w.mesh.colors[b as usize];
        }
        let q = w.quadrics[b as usize];
        w.quadrics[a as usize].add(&q);
        for t in std::mem::take(&mut w.around[b as usize]) {
            if w.mesh.tris[t as usize].contains(&a) {
                w.alive[t as usize] = false;
                left -= 1;
                for v in w.mesh.tris[t as usize] {
                    w.around[v as usize].retain(|o| *o != t);
                }
            } else {
                w.mesh.tris[t as usize].iter_mut().filter(|i| **i == b).for_each(|i| *i = a);
                w.around[a as usize].push(t);
            }
        }
        w.age[a as usize] += 1;
        w.age[b as usize] = u32::MAX;
        for v in w.others(a) {
            queue.extend(w.offer(a.min(v), a.max(v)));
        }
    }
    let Work { alive, paint, .. } = w;
    let keep = |t: &usize| alive[*t];
    let paint = (0..count).filter(keep).map(|t| paint[t]).collect();
    mesh.tris = (0..count).filter(keep).map(|t| mesh.tris[t]).collect();
    (compact(mesh), paint)
}

/// Drops vertices that no triangle uses.
pub(crate) fn compact(mesh: TriMesh) -> TriMesh {
    let mut ids = vec![u32::MAX; mesh.positions.len()];
    let mut out = TriMesh::default();
    for t in &mesh.tris {
        out.tris.push(t.map(|i| {
            let slot = &mut ids[i as usize];
            if *slot == u32::MAX {
                *slot = out.positions.len() as u32;
                out.positions.push(mesh.positions[i as usize]);
                out.rest.push(mesh.rest[i as usize]);
                out.colors.push(mesh.colors[i as usize]);
                if !mesh.mask.is_empty() {
                    out.mask.push(mesh.mask[i as usize]);
                }
            }
            *slot
        }));
    }
    out
}

/// Fewer triangles for a sculpt, whose vertices each have one colour.
pub fn reduce(mesh: TriMesh, target: usize, stop: &dyn Fn() -> bool) -> TriMesh {
    let paint = mesh
        .tris
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| mesh.colors[i as usize]);
            if b == c { b } else { a }
        })
        .collect();
    reduce_with(mesh, paint, target, stop).0
}

/// Fewer triangles for a finished shape, whose triangles each have one colour.
pub fn reduce_for_export(mesh: &TriMesh, target: usize, stop: &dyn Fn() -> bool) -> TriMesh {
    let (positions, tris, paint) = mesh.weld();
    let welded = TriMesh::new(positions, tris, [0; 4]);
    let (small, paint) = reduce_with(welded, paint, target, stop);
    paint_faces(&small, &paint)
}

/// Gives every triangle its own colour by splitting vertices where colours meet.
pub fn paint_faces(mesh: &TriMesh, paint: &[Rgba]) -> TriMesh {
    let mut ids: HashMap<(u32, Rgba), u32> = HashMap::new();
    let mut out = TriMesh::default();
    for (t, c) in mesh.tris.iter().zip(paint) {
        out.tris.push(t.map(|i| {
            *ids.entry((i, *c)).or_insert_with(|| {
                out.positions.push(mesh.positions[i as usize]);
                out.rest.push(mesh.rest[i as usize]);
                out.colors.push(*c);
                out.positions.len() as u32 - 1
            })
        }));
    }
    out
}

/// More detail near some places: cuts edges longer than `longest` whose middle
/// is `wanted`, until none is left or there are `most` triangles.
pub fn refine(mut mesh: TriMesh, longest: f32, most: usize, wanted: impl Fn(Vec3) -> bool + Sync) -> TriMesh {
    for _ in 0..6 {
        let cut: Vec<[u32; 2]> = mesh
            .tris
            .par_iter()
            .flat_map_iter(|t| {
                let mesh = &mesh;
                let wanted = &wanted;
                (0..3).filter_map(move |k| {
                    let (a, b) = (t[k], t[(k + 1) % 3]);
                    let (p, q) = (mesh.positions[a as usize], mesh.positions[b as usize]);
                    (a < b && p.distance_squared(q) > longest * longest && wanted((p + q) / 2.0)).then_some([a, b])
                })
            })
            .collect();
        if cut.is_empty() || mesh.tris.len() + cut.len() * 2 > most {
            break;
        }
        let mut middle: HashMap<[u32; 2], u32> = HashMap::with_capacity(cut.len());
        for [a, b] in cut {
            let (i, j) = (a as usize, b as usize);
            let id = mesh.positions.len() as u32;
            mesh.positions.push((mesh.positions[i] + mesh.positions[j]) / 2.0);
            mesh.rest.push((mesh.rest[i] + mesh.rest[j]) / 2.0);
            mesh.colors.push(mesh.colors[i]);
            if !mesh.mask.is_empty() {
                mesh.mask.push(((mesh.mask[i] as u16 + mesh.mask[j] as u16) / 2) as u8);
            }
            middle.insert([a, b], id);
        }
        let at = &mesh.positions;
        let mut tris = Vec::with_capacity(mesh.tris.len() + middle.len() * 2);
        for &t in &mesh.tris {
            let m = [0, 1, 2].map(|k| middle.get(&[t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3])]).copied());
            match m.iter().flatten().count() {
                0 => tris.push(t),
                1 => {
                    let k = m.iter().position(|m| m.is_some()).unwrap();
                    let (a, b, c, n) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3], m[k].unwrap());
                    tris.extend([[a, n, c], [n, b, c]]);
                }
                2 => {
                    // Turn it so that the edge from a to b is the one left whole.
                    let k = m.iter().position(|m| m.is_none()).unwrap();
                    let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
                    let (p, q) = (m[(k + 1) % 3].unwrap(), m[(k + 2) % 3].unwrap());
                    tris.push([p, c, q]);
                    let far = |x: u32, y: u32| at[x as usize].distance_squared(at[y as usize]);
                    if far(a, p) <= far(b, q) { tris.extend([[a, b, p], [a, p, q]]) } else { tris.extend([[a, b, q], [b, p, q]]) }
                }
                _ => {
                    let [p, q, r] = m.map(|m| m.unwrap());
                    tris.extend([[t[0], p, r], [p, t[1], q], [r, q, t[2]], [p, q, r]]);
                }
            }
        }
        mesh.tris = tris;
    }
    mesh
}
