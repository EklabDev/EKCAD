//! A triangle mesh split into small patches so that a brush stroke only ever
//! touches the patches under the brush.
//!
//! Vertices are stored patch by patch. Every patch owns one contiguous range,
//! which gives three things at once: patches can be edited on different CPU
//! cores without locks, a patch can be sent to the graphics card in one write,
//! and undo can save whole patches.

use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use rayon::prelude::*;
use std::ops::Range;
use std::sync::atomic::{AtomicU32, Ordering};

/// Triangles per patch. Small enough that a brush touches little extra,
/// large enough that bookkeeping stays cheap.
const PATCH_TRIS: usize = 4096;

pub type Rgba = [u8; 4];

/// Plain indexed triangles, used to pass geometry between stages.
#[derive(Clone, Default)]
pub struct TriMesh {
    pub positions: Vec<Vec3>,
    /// Where each vertex sat on the original, unsculpted surface.
    pub rest: Vec<Vec3>,
    pub colors: Vec<Rgba>,
    pub tris: Vec<[u32; 3]>,
    /// How far each vertex is protected from sculpting: 0 free, 255 fixed.
    /// Empty when nothing is.
    pub mask: Vec<u8>,
}

impl TriMesh {
    pub fn new(positions: Vec<Vec3>, tris: Vec<[u32; 3]>, color: Rgba) -> Self {
        Self { rest: positions.clone(), colors: vec![color; positions.len()], positions, tris, mask: vec![] }
    }

    pub fn bounds(&self) -> Aabb {
        Aabb::of(self.positions.iter().copied())
    }

    pub fn masked(&self, v: usize) -> u8 {
        self.mask.get(v).copied().unwrap_or(0)
    }

    pub fn area(&self) -> f64 {
        self.tris
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| self.positions[i as usize].as_dvec3());
                (b - a).cross(c - a).length() / 2.0
            })
            .sum()
    }

    /// Joins vertices at the same position. Also returns each triangle's colour,
    /// because joined vertices can no longer hold two colours.
    /// What is at the side where x is positive, and what is at the other. Nothing may go across.
    pub fn sides(&self) -> [TriMesh; 2] {
        [true, false].map(|right| {
            let mut new = self.clone();
            new.tris.retain(|t| (t.iter().map(|i| self.positions[*i as usize].x).sum::<f32>() > 0.0) == right);
            let mut at = vec![u32::MAX; self.positions.len()];
            let mut used = vec![];
            for i in new.tris.iter_mut().flatten() {
                if at[*i as usize] == u32::MAX {
                    at[*i as usize] = used.len() as u32;
                    used.push(*i as usize);
                }
                *i = at[*i as usize];
            }
            let mut left = TriMesh::new(used.iter().map(|i| self.positions[*i]).collect(), new.tris, [0; 4]);
            left.colors = used.iter().map(|i| self.colors[*i]).collect();
            left
        })
    }

    pub fn weld(&self) -> (Vec<Vec3>, Vec<[u32; 3]>, Vec<Rgba>) {
        let mut ids = std::collections::HashMap::with_capacity(self.positions.len());
        let mut positions = Vec::new();
        let joined: Vec<u32> = self
            .positions
            .iter()
            .map(|p| {
                *ids.entry((*p + 0.0).to_array().map(f32::to_bits)).or_insert_with(|| {
                    positions.push(*p);
                    positions.len() as u32 - 1
                })
            })
            .collect();
        let (mut tris, mut colors) = (Vec::new(), Vec::new());
        for t in &self.tris {
            let k = t.map(|i| joined[i as usize]);
            if k[0] != k[1] && k[1] != k[2] && k[2] != k[0] {
                let [a, b, c] = t.map(|i| self.colors[i as usize]);
                tris.push(k);
                colors.push(if b == c { b } else { a });
            }
        }
        (positions, tris, colors)
    }

    pub fn volume(&self) -> f64 {
        self.tris
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| self.positions[i as usize].as_dvec3());
                a.dot(b.cross(c)) / 6.0
            })
            .sum()
    }

    /// Closed and consistently oriented: every directed edge is matched by its reverse.
    pub fn is_watertight(&self) -> bool {
        let tris = self.weld().1;
        let mut edges: Vec<(u32, u32, i32)> = Vec::with_capacity(tris.len() * 3);
        for t in &tris {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                edges.push(if a < b { (a, b, 1) } else { (b, a, -1) });
            }
        }
        edges.par_sort_unstable();
        !tris.is_empty()
            && edges.chunk_by(|x, y| (x.0, x.1) == (y.0, y.1)).all(|g| g.iter().map(|e| e.2).sum::<i32>() == 0)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    pub const EMPTY: Self = Self { min: Vec3::INFINITY, max: Vec3::NEG_INFINITY };

    pub fn of(points: impl IntoIterator<Item = Vec3>) -> Self {
        points.into_iter().fold(Self::EMPTY, |b, p| Self { min: b.min.min(p), max: b.max.max(p) })
    }
    pub fn union(self, o: Self) -> Self {
        Self { min: self.min.min(o.min), max: self.max.max(o.max) }
    }
    pub fn size(&self) -> Vec3 {
        self.max - self.min
    }
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }
    pub fn touches_sphere(&self, c: Vec3, r: f32) -> bool {
        c.clamp(self.min, self.max).distance_squared(c) <= r * r
    }
    /// Distance along the ray to the box, if hit.
    pub fn ray(&self, o: Vec3, inv: Vec3) -> Option<f32> {
        let (a, b) = ((self.min - o) * inv, (self.max - o) * inv);
        let near = a.min(b).max_element().max(0.0);
        (near <= a.max(b).min_element()).then_some(near)
    }
}

/// What the graphics card receives for each vertex.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct GpuVertex {
    pub position: Vec3,
    pub normal: Vec3,
    pub color: Rgba,
}

#[derive(Clone)]
pub struct Patch {
    pub verts: Range<usize>,
    pub tris: Range<usize>,
    /// Bounds of owned vertices, for finding what a brush touches.
    vert_bounds: Aabb,
    /// Bounds of triangles, which can reach into neighbouring patches.
    tri_bounds: Aabb,
}

#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub point: Vec3,
    pub normal: Vec3,
    pub distance: f32,
    pub tri: u32,
}

/// The saved contents of one patch, for undo.
struct SavedPatch {
    patch: usize,
    positions: Vec<Vec3>,
    colors: Vec<Rgba>,
    mask: Vec<u8>,
}
pub struct UndoStep(Vec<SavedPatch>);

pub struct SculptMesh {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub colors: Vec<Rgba>,
    pub rest: Vec<Vec3>,
    /// 0 where the brush works fully, 255 where the surface is protected.
    pub mask: Vec<u8>,
    /// What no brush can move, whatever the mask says.
    pub guard: Option<std::sync::Arc<crate::guard::Guard>>,
    pub tris: Vec<[u32; 3]>,
    pub patches: Vec<Patch>,
    patch_of: Vec<u32>,
    // Triangles around each vertex, packed into one array.
    adj_start: Vec<u32>,
    adj: Vec<u32>,
    dirty: Vec<bool>,
    // Lets a vertex be claimed once per pass without clearing an array.
    stamp: Vec<AtomicU32>,
    epoch: u32,
    stroke: Option<Vec<Option<SavedPatch>>>,
}

impl Clone for SculptMesh {
    fn clone(&self) -> Self {
        Self {
            positions: self.positions.clone(),
            normals: self.normals.clone(),
            colors: self.colors.clone(),
            rest: self.rest.clone(),
            mask: self.mask.clone(),
            guard: self.guard.clone(),
            tris: self.tris.clone(),
            patches: self.patches.clone(),
            patch_of: self.patch_of.clone(),
            adj_start: self.adj_start.clone(),
            adj: self.adj.clone(),
            dirty: vec![true; self.patches.len()],
            stamp: self.positions.iter().map(|_| AtomicU32::new(0)).collect(),
            epoch: 0,
            stroke: None,
        }
    }
}

impl SculptMesh {
    pub fn new(mesh: TriMesh) -> Self {
        let TriMesh { positions, rest, colors, mut tris, mask } = mesh;
        let centers: Vec<Vec3> =
            tris.par_iter().map(|t| t.iter().map(|&i| positions[i as usize]).sum::<Vec3>() / 3.0).collect();
        let mut order: Vec<u32> = (0..tris.len() as u32).collect();
        split(&mut order, &centers);
        tris = order.par_iter().map(|&t| tris[t as usize]).collect();

        // Renumber vertices in the order patches first use them.
        const UNSET: u32 = u32::MAX;
        let mut new_id = vec![UNSET; positions.len()];
        let mut old_id = Vec::with_capacity(positions.len());
        let mut patches = Vec::new();
        for (p, chunk) in tris.chunks_mut(PATCH_TRIS).enumerate() {
            let first = old_id.len();
            for i in chunk.iter_mut().flatten() {
                let slot = &mut new_id[*i as usize];
                if *slot == UNSET {
                    *slot = old_id.len() as u32;
                    old_id.push(*i);
                }
                *i = *slot;
            }
            let start = p * PATCH_TRIS;
            patches.push(Patch {
                verts: first..old_id.len(),
                tris: start..start + chunk.len(),
                vert_bounds: Aabb::EMPTY,
                tri_bounds: Aabb::EMPTY,
            });
        }
        let n = old_id.len();
        let pick = |src: &[Vec3]| old_id.par_iter().map(|&i| src[i as usize]).collect::<Vec<_>>();
        let (positions, rest) = (pick(&positions), pick(&rest));
        let colors = old_id.par_iter().map(|&i| colors[i as usize]).collect();
        let mask = if mask.is_empty() { vec![0; n] } else { old_id.iter().map(|&i| mask[i as usize]).collect() };

        let mut patch_of = vec![0; n];
        for (p, patch) in patches.iter().enumerate() {
            patch_of[patch.verts.clone()].fill(p as u32);
        }
        let mut adj_start = vec![0u32; n + 1];
        tris.iter().flatten().for_each(|&i| adj_start[i as usize + 1] += 1);
        for i in 0..n {
            adj_start[i + 1] += adj_start[i];
        }
        let mut next = adj_start.clone();
        let mut adj = vec![0; tris.len() * 3];
        for (t, tri) in tris.iter().enumerate() {
            for &i in tri {
                adj[next[i as usize] as usize] = t as u32;
                next[i as usize] += 1;
            }
        }

        let mut m = Self {
            normals: vec![Vec3::Z; n],
            dirty: vec![true; patches.len()],
            stamp: (0..n).map(|_| AtomicU32::new(0)).collect(),
            epoch: 0,
            stroke: None,
            positions,
            colors,
            rest,
            mask,
            guard: None,
            tris,
            patches,
            patch_of,
            adj_start,
            adj,
        };
        m.normals = (0..n).into_par_iter().map(|v| m.vertex_normal(v)).collect();
        let all: Vec<usize> = (0..m.patches.len()).collect();
        m.update_bounds(&all);
        m
    }

    pub fn to_trimesh(&self) -> TriMesh {
        TriMesh {
            positions: self.positions.clone(),
            rest: self.rest.clone(),
            colors: self.colors.clone(),
            tris: self.tris.clone(),
            mask: if self.has_mask() { self.mask.clone() } else { vec![] },
        }
    }

    /// Differs when the shape, paint or protection does. The order of the points
    /// does not count, because it changes when a file is opened.
    pub fn fingerprint(&self) -> u64 {
        // The mixing step of splitmix64.
        let mix = |v: u64| {
            let v = (v ^ (v >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            let v = (v ^ (v >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            v ^ (v >> 31)
        };
        let points = (0..self.positions.len()).into_par_iter().map(|i| {
            let [x, y, z] = self.positions[i].to_array().map(|v| v.to_bits() as u64);
            let look = u32::from_le_bytes(self.colors[i]) as u64 | (self.mask[i] as u64) << 32;
            mix(mix(mix(x | y << 32) ^ z) ^ look)
        });
        points.reduce(|| 0, u64::wrapping_add).wrapping_add(self.tris.len() as u64)
    }

    pub fn has_mask(&self) -> bool {
        self.mask.iter().any(|m| *m > 0)
    }

    /// How freely a vertex moves, from 0 to 1.
    pub fn free(&self, v: usize) -> f32 {
        (1.0 - self.mask[v] as f32 / 255.0) * self.guard.as_ref().map_or(1.0, |g| g.free[v])
    }

    pub fn bounds(&self) -> Aabb {
        self.patches.iter().fold(Aabb::EMPTY, |b, p| b.union(p.vert_bounds))
    }

    fn vertex_normal(&self, v: usize) -> Vec3 {
        self.tris_around(v)
            .iter()
            .map(|&t| {
                let [a, b, c] = self.tris[t as usize].map(|i| self.positions[i as usize]);
                (b - a).cross(c - a)
            })
            .sum::<Vec3>()
            .normalize_or(Vec3::Z)
    }

    pub fn tris_around(&self, v: usize) -> &[u32] {
        &self.adj[self.adj_start[v] as usize..self.adj_start[v + 1] as usize]
    }

    /// Average position of the vertices joined to `v`.
    pub fn neighbour_average(&self, v: usize) -> Vec3 {
        let around = self.tris_around(v);
        let sum: Vec3 = around.iter().flat_map(|&t| self.tris[t as usize]).map(|i| self.positions[i as usize]).sum();
        // Each neighbour is counted twice, and `v` itself once per triangle.
        let n = around.len() as f32;
        (sum - self.positions[v] * n) / (2.0 * n).max(1.0)
    }

    pub fn raycast(&self, origin: Vec3, dir: Vec3) -> Option<Hit> {
        let inv = dir.recip();
        let mut near: Vec<(f32, usize)> = self
            .patches
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.tri_bounds.ray(origin, inv).map(|d| (d, i)))
            .collect();
        near.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut best: Option<Hit> = None;
        for (d, p) in near {
            if best.is_some_and(|h| h.distance < d) {
                break;
            }
            for tri in self.patches[p].tris.clone() {
                let t = &self.tris[tri];
                let [a, b, c] = t.map(|i| self.positions[i as usize]);
                if let Some((distance, u, v)) = ray_triangle(origin, dir, a, b, c)
                    && best.is_none_or(|h| distance < h.distance)
                {
                    let [na, nb, nc] = t.map(|i| self.normals[i as usize]);
                    best = Some(Hit {
                        point: origin + dir * distance,
                        normal: (na * (1.0 - u - v) + nb * u + nc * v).normalize_or(Vec3::Z),
                        distance,
                        tri: tri as u32,
                    });
                }
            }
        }
        best
    }

    /// Patches owning at least one vertex that could be inside the sphere.
    pub fn patches_in_sphere(&self, center: Vec3, radius: f32) -> Vec<usize> {
        (0..self.patches.len()).filter(|&i| self.patches[i].vert_bounds.touches_sphere(center, radius)).collect()
    }

    pub fn begin_stroke(&mut self) {
        self.stroke = Some((0..self.patches.len()).map(|_| None).collect());
    }

    /// Ends the stroke, returning what is needed to undo it.
    pub fn end_stroke(&mut self) -> Option<UndoStep> {
        let saved: Vec<_> = self.stroke.take()?.into_iter().flatten().collect();
        (!saved.is_empty()).then_some(UndoStep(saved))
    }

    fn save_for_undo(&mut self, patches: &[usize]) {
        let Some(stroke) = &mut self.stroke else { return };
        for &p in patches {
            if stroke[p].is_none() {
                let r = self.patches[p].verts.clone();
                stroke[p] = Some(SavedPatch {
                    patch: p,
                    positions: self.positions[r.clone()].to_vec(),
                    colors: self.colors[r.clone()].to_vec(),
                    mask: self.mask[r].to_vec(),
                });
            }
        }
    }

    /// Swaps in the saved patches, turning `step` into its own opposite (redo).
    pub fn swap(&mut self, step: &mut UndoStep) {
        let mut moved = Vec::new();
        for s in &mut step.0 {
            let r = self.patches[s.patch].verts.clone();
            self.positions[r.clone()].swap_with_slice(&mut s.positions);
            self.colors[r.clone()].swap_with_slice(&mut s.colors);
            self.mask[r.clone()].swap_with_slice(&mut s.mask);
            moved.push(r.map(|v| v as u32).collect::<Vec<_>>());
        }
        self.after_move(&step.0.iter().map(|s| s.patch).collect::<Vec<_>>(), &moved);
    }

    /// Runs `edit` on each patch in parallel. It sees the whole mesh as it was
    /// before this call and returns new positions as (vertex, position).
    pub fn edit_positions(
        &mut self,
        patches: &[usize],
        edit: impl Fn(&Self, Range<usize>) -> Vec<(u32, Vec3)> + Sync,
    ) {
        let edits: Vec<_> = patches
            .par_iter()
            .map(|&p| {
                let mut list = edit(self, self.patches[p].verts.clone());
                if let Some(g) = &self.guard {
                    list.iter_mut().for_each(|(v, p)| *p = g.hold(*v as usize, self.rest[*v as usize], *p));
                }
                (p, list)
            })
            .filter(|(_, e)| !e.is_empty())
            .collect();
        let touched: Vec<usize> = edits.iter().map(|e| e.0).collect();
        self.save_for_undo(&touched);
        for (_, list) in &edits {
            for &(v, p) in list {
                self.positions[v as usize] = p;
            }
        }
        let moved: Vec<Vec<u32>> = edits.into_iter().map(|(_, l)| l.into_iter().map(|e| e.0).collect()).collect();
        self.after_move(&touched, &moved);
    }

    pub fn edit_colors(&mut self, patches: &[usize], edit: impl Fn(&Self, Range<usize>) -> Vec<(u32, Rgba)> + Sync) {
        let edits: Vec<_> = patches
            .par_iter()
            .map(|&p| (p, edit(self, self.patches[p].verts.clone())))
            .filter(|(_, e)| !e.is_empty())
            .collect();
        self.save_for_undo(&edits.iter().map(|e| e.0).collect::<Vec<_>>());
        for (p, list) in edits {
            self.dirty[p] = true;
            for (v, c) in list {
                self.colors[v as usize] = c;
            }
        }
    }

    /// Works like `edit_colors`, for the mask.
    pub fn edit_mask(&mut self, patches: &[usize], edit: impl Fn(&Self, Range<usize>) -> Vec<(u32, u8)> + Sync) {
        let edits: Vec<_> = patches
            .par_iter()
            .map(|&p| (p, edit(self, self.patches[p].verts.clone())))
            .filter(|(_, e)| !e.is_empty())
            .collect();
        self.save_for_undo(&edits.iter().map(|e| e.0).collect::<Vec<_>>());
        for (p, list) in edits {
            self.dirty[p] = true;
            for (v, m) in list {
                self.mask[v as usize] = m;
            }
        }
    }

    /// Sets the mask of every vertex at once.
    pub fn set_mask(&mut self, new: impl Fn(&Self, usize) -> u8 + Sync) {
        let all: Vec<usize> = (0..self.patches.len()).collect();
        self.edit_mask(&all, |m, verts| verts.map(|v| (v as u32, new(m, v))).filter(|(v, k)| m.mask[*v as usize] != *k).collect());
    }

    /// Vertices joined to `v`, each of them twice on a closed surface.
    pub fn around(&self, v: usize) -> impl Iterator<Item = usize> + '_ {
        self.tris_around(v).iter().flat_map(|&t| self.tris[t as usize]).map(|i| i as usize).filter(move |i| *i != v)
    }

    /// The vertices of the area around a triangle, up to where `stop` says that
    /// the step from one triangle to the next leaves it.
    pub fn area(&self, from: u32, stop: impl Fn(u32, u32) -> bool) -> Vec<bool> {
        let mut seen = vec![false; self.tris.len()];
        let mut verts = vec![false; self.positions.len()];
        let mut open = vec![from];
        seen[from as usize] = true;
        while let Some(t) = open.pop() {
            let ids = self.tris[t as usize];
            ids.iter().for_each(|&i| verts[i as usize] = true);
            for k in 0..3 {
                let (a, b) = (ids[k], ids[(k + 1) % 3]);
                for &n in self.tris_around(a as usize) {
                    if !seen[n as usize] && self.tris[n as usize].contains(&b) && !stop(t, n) {
                        seen[n as usize] = true;
                        open.push(n);
                    }
                }
            }
        }
        verts
    }

    pub fn tri_normal(&self, t: u32) -> Vec3 {
        let [a, b, c] = self.tris[t as usize].map(|i| self.positions[i as usize]);
        (b - a).cross(c - a).normalize_or(Vec3::Z)
    }

    /// Refreshes bounds and normals around moved vertices only.
    fn after_move(&mut self, patches: &[usize], moved: &[Vec<u32>]) {
        self.epoch += 1;
        let (this, epoch) = (&*self, self.epoch);
        // The ring of vertices around the moved ones also changes direction.
        let normals: Vec<Vec<(u32, Vec3)>> = moved
            .par_iter()
            .map(|list| {
                let mut out = Vec::with_capacity(list.len() + 64);
                for &v in list {
                    for &t in this.tris_around(v as usize) {
                        for i in this.tris[t as usize] {
                            if this.stamp[i as usize].swap(epoch, Ordering::Relaxed) != epoch {
                                out.push((i, this.vertex_normal(i as usize)));
                            }
                        }
                    }
                }
                out
            })
            .collect();
        let mut touched = vec![false; self.patches.len()];
        patches.iter().for_each(|&p| touched[p] = true);
        for (v, n) in normals.into_iter().flatten() {
            self.normals[v as usize] = n;
            touched[self.patch_of[v as usize] as usize] = true;
        }
        let touched: Vec<usize> = (0..touched.len()).filter(|&p| touched[p]).collect();
        touched.iter().for_each(|&p| self.dirty[p] = true);
        self.update_bounds(&touched);
    }

    fn update_bounds(&mut self, patches: &[usize]) {
        let this = &*self;
        let new: Vec<_> = patches
            .par_iter()
            .map(|&p| {
                let patch = &this.patches[p];
                let at = |i: &u32| this.positions[*i as usize];
                (
                    p,
                    Aabb::of(this.positions[patch.verts.clone()].iter().copied()),
                    Aabb::of(this.tris[patch.tris.clone()].iter().flatten().map(at)),
                )
            })
            .collect();
        for (p, v, t) in new {
            self.patches[p].vert_bounds = v;
            self.patches[p].tri_bounds = t;
        }
    }

    /// Patches changed since the last call, for sending to the graphics card.
    pub fn take_dirty(&mut self) -> Vec<usize> {
        let list = (0..self.dirty.len()).filter(|&p| self.dirty[p]).collect();
        self.dirty.fill(false);
        list
    }

    pub fn gpu_vertices(&self, verts: Range<usize>) -> Vec<GpuVertex> {
        verts
            .map(|v| {
                let [r, g, b, _] = self.colors[v];
                let fixed = self.guard.as_ref().map_or(0, |g| ((1.0 - g.free[v]) * 255.0) as u8);
                // A sculpt is never see-through, so the last value is free for the mask.
                GpuVertex { position: self.positions[v], normal: self.normals[v], color: [r, g, b, 255 - fixed.max(self.mask[v])] }
            })
            .collect()
    }
}

/// Recursively halves the longest side until pieces are one patch in size.
fn split(order: &mut [u32], centers: &[Vec3]) {
    if order.len() <= PATCH_TRIS {
        return;
    }
    let b = Aabb::of(order.iter().map(|&t| centers[t as usize]));
    let axis = b.size().max_position();
    // Cut on a patch boundary so every patch but the last is full.
    let mid = (order.len() / 2).next_multiple_of(PATCH_TRIS);
    let mid = if mid >= order.len() { mid - PATCH_TRIS } else { mid };
    order.select_nth_unstable_by(mid, |&a, &b| centers[a as usize][axis].total_cmp(&centers[b as usize][axis]));
    let (l, r) = order.split_at_mut(mid);
    rayon::join(|| split(l, centers), || split(r, centers));
}

pub fn ray_triangle(o: Vec3, d: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<(f32, f32, f32)> {
    let (e1, e2) = (b - a, c - a);
    let p = d.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-12 {
        return None;
    }
    let s = (o - a) / det;
    let u = s.dot(p);
    let q = s.cross(e1);
    let v = d.dot(q);
    let t = e2.dot(q);
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 0.0).then_some((t, u, v))
}
