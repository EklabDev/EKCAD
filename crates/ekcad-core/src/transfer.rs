//! Puts sculpting and paint back after the original solid has changed.
//!
//! Every sculpted vertex remembers where it sat on the original surface, so the
//! sculpt is really a map from surface position to offset and colour. A fresh
//! mesh of the changed solid looks itself up in that map.

use crate::color::is_painted;
use crate::mesh::{SculptMesh, TriMesh};
use crate::nearest::Nearest;
use crate::remesh::closest_on_triangle;
use glam::Vec3;
use rayon::prelude::*;

#[derive(Clone, Debug, Default)]
pub struct TransferReport {
    /// Vertices whose sculpting or paint was carried over.
    pub kept: usize,
    /// Vertices where the old sculpting no longer had a matching surface.
    pub lost: usize,
    /// Up to a few hundred places on the new shape where it was lost.
    pub spots: Vec<Vec3>,
}

struct Found {
    distance: f32,
    offset: Vec3,
    color: [u8; 4],
    mask: f32,
    normal: Vec3,
}

pub fn transfer(mut fresh: TriMesh, old: &SculptMesh, voxel: f32) -> (TriMesh, TransferReport) {
    if old.tris.is_empty() {
        return (fresh, TransferReport::default());
    }
    let tree = Nearest::new(&old.rest);
    let look = |p: Vec3| -> Found {
        let v = tree.find(p).unwrap();
        let mut best = Found { distance: f32::INFINITY, offset: Vec3::ZERO, color: [0; 4], mask: 0.0, normal: Vec3::Z };
        for &t in old.tris_around(v) {
            let ids = old.tris[t as usize].map(|i| i as usize);
            let tri = ids.map(|i| old.rest[i]);
            let (q, w) = closest_on_triangle(p, &tri);
            let distance = q.distance(p);
            if distance < best.distance {
                let k = (0..3).max_by(|&a, &b| w[a].total_cmp(&w[b])).unwrap();
                best = Found {
                    distance,
                    offset: (0..3).map(|k| (old.positions[ids[k]] - old.rest[ids[k]]) * w[k]).sum(),
                    color: old.colors[ids[k]],
                    mask: (0..3).map(|k| old.mask[ids[k]] as f32 * w[k]).sum(),
                    normal: (tri[1] - tri[0]).cross(tri[2] - tri[0]).normalize_or_zero(),
                };
            }
        }
        best
    };

    // When the whole shape was stretched, features should stretch along with it.
    // Otherwise they should stay put. Pick whichever matches the surface better.
    let new_box = fresh.bounds();
    let old_box = crate::mesh::Aabb::of(old.rest.iter().copied());
    let ratio = old_box.size() / new_box.size().max(Vec3::splat(1e-6));
    let stretched = |p: Vec3| old_box.min + (p - new_box.min) * ratio;
    let misfit = |map: &(dyn Fn(Vec3) -> Vec3 + Sync)| -> f32 {
        let step = (fresh.positions.len() / 4000).max(1);
        fresh.positions.par_iter().step_by(step).map(|&p| look(map(p)).distance).sum()
    };
    let stretch = misfit(&stretched) < misfit(&|p| p);

    let mut normals = vec![Vec3::ZERO; fresh.positions.len()];
    for t in &fresh.tris {
        let [a, b, c] = t.map(|i| fresh.positions[i as usize]);
        t.iter().for_each(|&i| normals[i as usize] += (b - a).cross(c - a));
    }

    let tolerance = (voxel * 3.0).max(old_box.size().length() * 0.02);
    let results: Vec<(Vec3, [u8; 4], bool, bool, u8)> = fresh
        .positions
        .par_iter()
        .zip(&fresh.colors)
        .zip(&normals)
        .map(|((&p, &base), n)| {
            let f = look(if stretch { stretched(p) } else { p });
            // Fade out where the old surface is far away or faces elsewhere.
            let near = 1.0 - ((f.distance - tolerance) / tolerance).clamp(0.0, 1.0);
            let facing = ((n.normalize_or_zero().dot(f.normal) - 0.2) / 0.4).clamp(0.0, 1.0);
            let w = near * facing;
            let painted = is_painted(f.color);
            let worked = f.offset.length() > voxel * 0.25 || painted;
            let color = if painted && w > 0.5 { f.color } else { base };
            (p + f.offset * w, color, worked && w > 0.5, worked && w <= 0.5, (f.mask * w).round() as u8)
        })
        .collect();

    let mut report = TransferReport::default();
    let lost: Vec<Vec3> = results.iter().zip(&fresh.positions).filter(|(r, _)| r.3).map(|(_, p)| *p).collect();
    report.spots = lost.iter().step_by((lost.len() / 400).max(1)).copied().collect();
    if old.has_mask() {
        fresh.mask = results.iter().map(|r| r.4).collect();
    }
    for (i, (p, c, kept, lost, _)) in results.into_iter().enumerate() {
        fresh.positions[i] = p;
        fresh.colors[i] = c;
        report.kept += kept as usize;
        report.lost += lost as usize;
    }
    (fresh, report)
}
