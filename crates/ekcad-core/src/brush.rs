//! Sculpting brushes. Each dab edits only the patches it overlaps.

use crate::mesh::{Rgba, SculptMesh};
use glam::{Mat3, Quat, Vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Draw,
    Smooth,
    Grab,
    Inflate,
    Flatten,
    Pinch,
    Crease,
    Paint,
}

#[derive(Clone, Copy, Debug)]
pub struct Brush {
    pub tool: Tool,
    pub radius: f32,
    /// 0 to 1.
    pub strength: f32,
    pub invert: bool,
    pub color: Rgba,
}

/// 1 at the centre, fading smoothly to 0 at the rim.
fn falloff(distance: f32, radius: f32) -> f32 {
    let t = 1.0 - (distance / radius).min(1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Repeats every touch of the brush: mirrored, turned, or both.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Symmetry {
    /// Its place in the coordinates of the mesh.
    pub center: Vec3,
    pub rot: Quat,
    /// Which of its own directions are mirrored.
    pub mirror: [bool; 3],
    pub turns: u32,
    /// The direction to turn around: 0, 1 or 2.
    pub axis: usize,
}

/// Where one touch goes: turned or mirrored around a center.
#[derive(Clone, Copy, Debug)]
pub struct Image {
    center: Vec3,
    by: Mat3,
}

impl Image {
    pub const SAME: Self = Self { center: Vec3::ZERO, by: Mat3::IDENTITY };

    pub fn point(&self, p: Vec3) -> Vec3 {
        self.center + self.by * (p - self.center)
    }
    pub fn direction(&self, d: Vec3) -> Vec3 {
        self.by * d
    }
}

impl Symmetry {
    /// All images, starting with the touch itself.
    pub fn images(&self) -> Vec<Image> {
        let mut all = vec![Mat3::IDENTITY];
        for k in (0..3).filter(|k| self.mirror[*k]) {
            let mut flip = Vec3::ONE;
            flip[k] = -1.0;
            all.extend(all.clone().into_iter().map(|m| Mat3::from_diagonal(flip) * m));
        }
        let around = [Vec3::X, Vec3::Y, Vec3::Z][self.axis.min(2)];
        let mut out: Vec<Mat3> = Vec::new();
        for i in 0..self.turns.max(1) {
            let turn = Mat3::from_axis_angle(around, std::f32::consts::TAU * i as f32 / self.turns.max(1) as f32);
            for m in &all {
                // Two mirrors together are also half a turn.
                let new = turn * *m;
                if !out.iter().any(|o| o.abs_diff_eq(new, 1e-4)) {
                    out.push(new);
                }
            }
        }
        let rot = Mat3::from_quat(self.rot);
        out.into_iter().map(|m| Image { center: self.center, by: rot * m * rot.transpose() }).collect()
    }
}

/// The patches near any of several places.
fn patches_near(mesh: &SculptMesh, centers: impl Iterator<Item = Vec3>, radius: f32) -> Vec<usize> {
    let mut all: Vec<usize> = centers.flat_map(|c| mesh.patches_in_sphere(c, radius)).collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// Joins the pulls of overlapping touches, so that where they meet the surface
/// moves as far as under a single one, and stays in the middle.
fn blend(pulls: impl Iterator<Item = (f32, Vec3)>) -> Option<Vec3> {
    let (mut most, mut sum, mut total) = (0f32, 0f32, Vec3::ZERO);
    for (w, by) in pulls {
        (most, sum, total) = (most.max(w), sum + w, total + by);
    }
    (sum > 0.0).then(|| total * (most / sum))
}

/// One application of the brush at a point on the surface.
pub fn dab(mesh: &mut SculptMesh, brush: &Brush, center: Vec3, normal: Vec3) {
    dab_all(mesh, brush, center, normal, &[Image::SAME]);
}

/// One application of the brush at all its images, at the same moment.
pub fn dab_all(mesh: &mut SculptMesh, brush: &Brush, center: Vec3, normal: Vec3, images: &[Image]) {
    let Brush { tool, radius, strength, .. } = *brush;
    let spots: Vec<(Vec3, Vec3)> = images.iter().map(|i| (i.point(center), i.direction(normal))).collect();
    let patches = patches_near(mesh, spots.iter().map(|s| s.0), radius);
    let weight = move |p: Vec3, center: Vec3| {
        let d = p.distance_squared(center);
        (d < radius * radius).then(|| falloff(d.sqrt(), radius) * strength)
    };

    if tool == Tool::Paint {
        let target = crate::color::painted(brush.color);
        mesh.edit_colors(&patches, |m, verts| {
            verts
                .filter(|&v| m.colors[v] != target && spots.iter().any(|s| m.positions[v].distance_squared(s.0) < radius * radius))
                .map(|v| (v as u32, target))
                .collect()
        });
        return;
    }

    let sign = if brush.invert { -1.0 } else { 1.0 };
    let step = radius * 0.08 * sign;
    // Average surface under each touch, used by Flatten.
    let planes: Vec<_> = if tool == Tool::Flatten {
        spots.iter().map(|s| average_plane(mesh, &patches, &|p| weight(p, s.0))).collect()
    } else {
        vec![None; spots.len()]
    };

    mesh.edit_positions(&patches, |m, verts| {
        verts
            .filter_map(|v| {
                let p = m.positions[v];
                let pulls = spots.iter().zip(&planes).filter_map(|(&(center, normal), plane)| {
                    let w = weight(p, center)?;
                    let toward_axis = {
                        let d = center - p;
                        d - normal * d.dot(normal)
                    };
                    let by = match tool {
                        Tool::Draw => normal * (w * step),
                        Tool::Inflate => m.normals[v] * (w * step),
                        Tool::Smooth => (m.neighbour_average(v) - p) * w,
                        Tool::Flatten => {
                            let (origin, n) = (*plane)?;
                            -n * ((p - origin).dot(n) * w * 0.5)
                        }
                        Tool::Pinch => toward_axis * (w * 0.15 * sign),
                        Tool::Crease => -normal * (w * step) + toward_axis * (w * 0.1),
                        Tool::Grab | Tool::Paint => return None,
                    };
                    Some((w, by))
                });
                Some((v as u32, p + blend(pulls)?))
            })
            .collect()
    });
}

fn average_plane(
    mesh: &SculptMesh,
    patches: &[usize],
    weight: &impl Fn(Vec3) -> Option<f32>,
) -> Option<(Vec3, Vec3)> {
    let (mut point, mut normal, mut total) = (Vec3::ZERO, Vec3::ZERO, 0.0);
    for v in patches.iter().flat_map(|&p| mesh.patches[p].verts.clone()) {
        if let Some(w) = weight(mesh.positions[v]) {
            point += mesh.positions[v] * w;
            normal += mesh.normals[v] * w;
            total += w;
        }
    }
    (total > 0.0).then(|| (point / total, normal.normalize_or(Vec3::Z)))
}

/// Grab drags the vertices it started with, however far they travel.
pub struct Grab {
    patches: Vec<usize>,
    /// Vertex, starting position, and how it follows the pointer. Sorted by vertex.
    held: Vec<(u32, Vec3, Mat3)>,
}

impl Grab {
    pub fn new(mesh: &SculptMesh, brush: &Brush, center: Vec3) -> Self {
        Self::all(mesh, brush, center, &[Image::SAME])
    }

    pub fn all(mesh: &SculptMesh, brush: &Brush, center: Vec3, images: &[Image]) -> Self {
        let centers: Vec<Vec3> = images.iter().map(|i| i.point(center)).collect();
        let patches = patches_near(mesh, centers.iter().copied(), brush.radius);
        let held = patches
            .iter()
            .flat_map(|&p| mesh.patches[p].verts.clone())
            .filter_map(|v| {
                let p = mesh.positions[v];
                let (mut most, mut sum, mut by) = (0f32, 0f32, Mat3::ZERO);
                for (image, c) in images.iter().zip(&centers) {
                    let w = falloff(p.distance(*c), brush.radius);
                    (most, sum, by) = (most.max(w), sum + w, by + image.by * w);
                }
                (sum > 0.0).then(|| (v as u32, p, by * (most / sum)))
            })
            .collect();
        Self { patches, held }
    }

    pub fn drag(&self, mesh: &mut SculptMesh, offset: Vec3) {
        mesh.edit_positions(&self.patches, |_, verts| {
            let from = self.held.partition_point(|h| (h.0 as usize) < verts.start);
            let to = self.held.partition_point(|h| (h.0 as usize) < verts.end);
            self.held[from..to].iter().map(|&(v, p, by)| (v, p + by * offset)).collect()
        });
    }
}
