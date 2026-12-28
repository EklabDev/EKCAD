//! Keeps a brush away from what has to fit. Of the pieces of a head only the
//! outer skin can be sculpted: the inside, the seam, the hinge, the closings
//! and the rims of all openings stay as they are, and the wall never gets
//! thinner than it may be.
//!
//! What is fixed follows from the shape before it was sculpted, so it does not
//! have to be saved.

use crate::mesh::{SculptMesh, TriMesh};
use crate::nearest::Nearest;
use crate::transfer::{TransferReport, transfer};
use glam::Vec3;
use rayon::prelude::*;

/// What a part says about itself for this.
#[derive(Clone, Debug, PartialEq)]
pub struct Keep {
    /// A point in its hollow. What faces it is the inside. Nothing if it is not hollow.
    pub middle: Option<Vec3>,
    /// Rods that stay as they are, with their ends and how thick they are.
    pub rods: Vec<(Vec3, Vec3, f32)>,
    /// The thinnest that the wall may become.
    pub least: f32,
}

/// How near to an edge the brush does nothing, and over how far it gets its strength back.
const EDGE: f32 = 1.5;
const FADE: f32 = 4.0;
/// Two triangles that meet at more than this make an edge, as the cosine of 28 degrees.
const BENT: f32 = 0.883;

type Inner = (Nearest, Vec<(Vec3, Vec3)>);

pub struct Guard {
    /// How freely each vertex moves, from 0 to 1.
    pub free: Vec<f32>,
    /// How far each may go in from where it was, if there is no inside, and which way out is.
    deep: Vec<(f32, Vec3)>,
    /// The inside, with the way into the hollow at each point.
    inner: Option<std::sync::Arc<Inner>>,
    /// The thickness each has to keep.
    need: Vec<f32>,
}

impl Guard {
    fn new(mesh: &SculptMesh, keep: &Keep, before: Option<&Guard>) -> Self {
        let (at, tris) = (&mesh.rest, &mesh.tris);
        let n = at.len();
        let faces: Vec<(Vec3, f32, bool)> = tris.par_iter().map(|t| {
            let [a, b, c] = t.map(|i| at[i as usize]);
            let cross = (b - a).cross(c - a);
            let long = a.distance(b).max(b.distance(c)).max(c.distance(a));
            // Slivers have no direction to speak of.
            (cross.normalize_or_zero(), cross.length() / 2.0, cross.length() < 0.01 * long)
        }).collect();
        // Areas without an edge in them, joined triangle by triangle.
        let mut up: Vec<u32> = (0..tris.len() as u32).collect();
        fn top(up: &mut [u32], mut i: u32) -> u32 {
            while up[i as usize] != i {
                up[i as usize] = up[up[i as usize] as usize];
                i = up[i as usize];
            }
            i
        }
        let mut hard = vec![false; n];
        for (t, tri) in tris.iter().enumerate() {
            for k in 0..3 {
                let (a, b) = (tri[k], tri[(k + 1) % 3]);
                for &o in mesh.tris_around(a as usize) {
                    if (o as usize) <= t || !tris[o as usize].contains(&b) {
                        continue;
                    }
                    let (p, q) = (faces[t], faces[o as usize]);
                    if !p.2 && !q.2 && p.0.dot(q.0) > BENT {
                        let (x, y) = (top(&mut up, t as u32), top(&mut up, o));
                        up[x as usize] = y;
                    } else {
                        (hard[a as usize], hard[b as usize]) = (true, true);
                    }
                }
            }
        }
        // How large each area is, and how much of it faces away from the middle.
        let mut sums = std::collections::HashMap::<u32, (f32, f32)>::new();
        let area: Vec<u32> = (0..tris.len() as u32).map(|t| top(&mut up, t)).collect();
        for (t, a) in area.iter().enumerate() {
            let p = tris[t].iter().map(|i| at[*i as usize]).sum::<Vec3>() / 3.0;
            let out = keep.middle.map_or(1.0, |m| faces[t].0.dot((p - m).normalize_or_zero()));
            let s = sums.entry(*a).or_default();
            (s.0, s.1) = (s.0 + faces[t].1, s.1 + out * faces[t].1);
        }
        let normal: Vec<Vec3> = (0..n).into_par_iter().map(|v| mesh.tris_around(v).iter().map(|t| faces[*t as usize].0 * faces[*t as usize].1).sum::<Vec3>().normalize_or(Vec3::Z)).collect();
        // Outside, inside, or neither, which is small things like the walls of a hole.
        let side: Vec<i8> = (0..n).map(|v| {
            let Some(t) = mesh.tris_around(v).first() else { return 0 };
            let (all, out) = sums[&area[*t as usize]];
            let faces = keep.middle.map_or(1.0, |m| normal[v].dot((at[v] - m).normalize_or_zero()));
            if all < 300.0 { 0 } else if out > 0.0 && faces > -0.3 { 1 } else if faces < 0.0 { -1 } else { 0 }
        }).collect();
        // Where the outside ends without an edge, it ends all the same.
        for v in 0..n {
            if side[v] != 1 && mesh.around(v).any(|o| side[o] == 1) {
                hard[v] = true;
            }
        }
        let edges: Vec<Vec3> = (0..n).filter(|v| hard[*v]).map(|v| at[v]).collect();
        let near = (!edges.is_empty()).then(|| Nearest::new(&edges));
        let free: Vec<f32> = (0..n).into_par_iter().map(|v| {
            if side[v] != 1 || hard[v] {
                return 0.0;
            }
            let p = at[v];
            let rods = keep.rods.iter().map(|(a, b, r)| {
                let d = *b - *a;
                let t = ((p - *a).dot(d) / d.length_squared().max(1e-9)).clamp(0.0, 1.0);
                p.distance(*a + d * t) - r
            });
            let far = near.as_ref().and_then(|n| n.find(p)).map_or(f32::MAX, |i| edges[i].distance(p) - EDGE);
            let t = (rods.fold(far, f32::min) / FADE).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        }).collect();
        let make = || {
            let mut inner: Vec<(Vec3, Vec3)> = (0..n).filter(|v| side[*v] == -1 && !hard[*v]).map(|v| (at[v], normal[v])).collect();
            // Large flat triangles have few corners, so points in between count too.
            inner.extend(tris.par_iter().enumerate().filter(|(t, tri)| !faces[*t].2 && tri.iter().all(|v| side[*v as usize] == -1)).flat_map_iter(|(t, tri)| {
                let [a, b, c] = tri.map(|i| at[i as usize]);
                let long = a.distance(b).max(b.distance(c)).max(c.distance(a));
                let n = ((long / 1.5).ceil() as usize).min(60);
                let (way, tri) = (faces[t].0, tri.map(|i| normal[i as usize]));
                (0..=n).flat_map(move |i| (0..=n - i).map(move |j| {
                    let (u, v) = (i as f32 / n as f32, j as f32 / n as f32);
                    (a + (b - a) * u + (c - a) * v, (tri[0] * (1.0 - u - v) + tri[1] * u + tri[2] * v).normalize_or(way))
                }))
            }).collect::<Vec<_>>());
            (!inner.is_empty()).then(|| std::sync::Arc::new((Nearest::new(&inner.iter().map(|p| p.0).collect::<Vec<_>>()), inner)))
        };
        // More triangles on the outside change nothing inside.
        let inner = before.map_or_else(make, |b| b.inner.clone());
        let mut new = Self { deep: vec![(0.0, Vec3::Z); if inner.is_some() { 0 } else { n }], need: vec![0.0; n], free, inner };
        if new.inner.is_some() {
            // Where it is thinner already, it stays as it is.
            new.need = (0..n).into_par_iter().map(|v| if new.free[v] > 0.0 { new.wall(at[v]).min(keep.least) } else { 0.0 }).collect();
        } else {
            let still = SculptMesh::new(TriMesh { positions: at.clone(), rest: at.clone(), colors: mesh.colors.clone(), tris: tris.clone(), mask: vec![] });
            new.deep = (0..n).into_par_iter().map(|v| {
                let thick = still.raycast(at[v] - normal[v] * 0.02, -normal[v]).map_or(0.0, |h| h.distance);
                // Both sides may be pressed in.
                (((thick - keep.least) / 2.0).max(0.0), normal[v])
            }).collect();
        }
        new
    }
    /// How far a point is from the inside.
    fn wall(&self, p: Vec3) -> f32 {
        let Some((tree, list)) = self.inner.as_deref() else { return f32::MAX };
        tree.find(p).map_or(f32::MAX, |i| (list[i].0 - p).dot(list[i].1))
    }
    /// Where a vertex really goes when a brush wants it here.
    pub fn hold(&self, v: usize, rest: Vec3, mut p: Vec3) -> Vec3 {
        if self.free[v] == 0.0 {
            return rest;
        }
        let Some((tree, list)) = self.inner.as_deref() else {
            let (deep, out) = self.deep[v];
            let sunk = (rest - p).dot(out) - deep;
            return if sunk > 0.0 { p + out * sunk } else { p };
        };
        // Pushed out, it may be nearest to another place of the inside.
        for _ in 0..3 {
            let Some(i) = tree.find(p) else { break };
            let less = self.need[v] - (list[i].0 - p).dot(list[i].1);
            if less <= 1e-4 {
                break;
            }
            p -= list[i].1 * less;
        }
        p
    }
}

impl SculptMesh {
    /// The same mesh, with what has to fit kept as it was before it was sculpted.
    pub fn guarded(mut self, keep: &Keep) -> Self {
        self.guard = Some(std::sync::Arc::new(Guard::new(&self, keep, None)));
        self
    }
    /// The same after some triangles were divided.
    pub fn guarded_as(mut self, keep: &Keep, before: Option<&Guard>) -> Self {
        self.guard = Some(std::sync::Arc::new(Guard::new(&self, keep, before)));
        self
    }
}

/// The mesh of a part itself, joined at its corners and with enough triangles to sculpt
/// where a brush can go. Everything else keeps its exact shape.
pub fn ready(mesh: &TriMesh, keep: &Keep, triangles: usize) -> TriMesh {
    let mut ids = std::collections::HashMap::with_capacity(mesh.positions.len());
    let mut new = TriMesh::default();
    let id: Vec<u32> = mesh.positions.iter().zip(&mesh.colors).map(|(p, c)| {
        *ids.entry((*p + 0.0).to_array().map(f32::to_bits)).or_insert_with(|| {
            new.positions.push(*p);
            new.colors.push([c[0], c[1], c[2], 255]);
            new.positions.len() as u32 - 1
        })
    }).collect();
    new.tris = mesh.tris.iter().map(|t| t.map(|i| id[i as usize])).filter(|t| t[0] != t[1] && t[1] != t[2] && t[2] != t[0]).collect();
    new.rest = new.positions.clone();
    let first = SculptMesh::new(new.clone()).guarded(keep);
    let guard = first.guard.as_ref().unwrap();
    let can = |t: &[u32; 3]| t.iter().any(|i| guard.free[*i as usize] > 0.0);
    let (mut area, mut count) = (0.0, 0);
    for t in first.tris.iter().filter(|t| can(t)) {
        let [a, b, c] = t.map(|i| first.rest[i as usize]);
        area += (b - a).cross(c - a).length() / 2.0;
        count += 1;
    }
    if count == 0 {
        return new;
    }
    let free: Vec<Vec3> = first.rest.iter().zip(&guard.free).filter(|f| *f.1 > 0.0).map(|f| *f.0).collect();
    let tree = Nearest::new(&free);
    // Halving edges that are longer than this leaves triangles about as large as wanted.
    let longest = (area / triangles.max(1) as f32 * 2.31).sqrt() * 1.35;
    crate::simplify::refine(new, longest, triangles * 2 + mesh.tris.len(), |p| tree.find(p).is_some_and(|i| free[i].distance_squared(p) < 1.5))
}

/// The part made ready for sculpting, with earlier sculpting put back where it may be.
pub fn renew(base: &TriMesh, keep: &Keep, triangles: usize, old: Option<&SculptMesh>) -> (SculptMesh, TransferReport) {
    let fresh = ready(base, keep, triangles);
    let Some(old) = old else { return (SculptMesh::new(fresh), TransferReport::default()) };
    let (moved, report) = transfer(fresh, old, 1.0);
    let new = SculptMesh::new(moved).guarded(keep);
    let guard = new.guard.as_ref().unwrap();
    let positions = (0..new.rest.len()).into_par_iter().map(|v| guard.hold(v, new.rest[v], new.rest[v].lerp(new.positions[v], (guard.free[v] * 4.0).min(1.0)))).collect();
    (SculptMesh::new(TriMesh { positions, ..new.to_trimesh() }), report)
}
