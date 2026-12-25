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
    /// Lays down flat strips, filling hollows first.
    Clay,
    /// Like Flatten, but only takes away what stands out.
    Scrape,
    /// Like Flatten, but only fills what lies lower.
    Fill,
    /// Brings back the surface from before it was sculpted.
    Restore,
    /// Protects the surface from all other brushes.
    Mask,
}

/// How the brush fades from its middle to its rim.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Falloff {
    #[default]
    Smooth,
    /// A pointed top.
    Sharp,
    /// A dome with a steep rim.
    Round,
    /// Straight down to the rim.
    Linear,
    /// Full strength up to the rim.
    Flat,
}

#[derive(Clone, Copy, Debug)]
pub struct Brush {
    pub tool: Tool,
    pub radius: f32,
    /// 0 to 1.
    pub strength: f32,
    pub invert: bool,
    pub color: Rgba,
    pub falloff: Falloff,
}

impl Default for Brush {
    fn default() -> Self {
        Self { tool: Tool::Draw, radius: 6.0, strength: 0.5, invert: false, color: crate::color::rgba(1), falloff: Falloff::Smooth }
    }
}

impl Falloff {
    /// 1 at the centre, fading to 0 at the rim.
    pub fn at(self, distance: f32, radius: f32) -> f32 {
        let t = 1.0 - (distance / radius).min(1.0);
        match self {
            Self::Smooth => t * t * (3.0 - 2.0 * t),
            Self::Sharp => t * t,
            Self::Round => (t * (2.0 - t)).sqrt(),
            Self::Linear => t,
            // A thin soft rim, so that it does not tear the surface.
            Self::Flat => (t * 8.0).min(1.0),
        }
    }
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
    let weight = |p: Vec3, center: Vec3| {
        let d = p.distance_squared(center);
        (d < radius * radius).then(|| brush.falloff.at(d.sqrt(), radius) * strength)
    };

    if tool == Tool::Paint {
        let target = crate::color::painted(brush.color);
        mesh.edit_colors(&patches, |m, verts| {
            verts
                .filter(|&v| m.colors[v] != target && m.mask[v] < 128 && spots.iter().any(|s| m.positions[v].distance_squared(s.0) < radius * radius))
                .map(|v| (v as u32, target))
                .collect()
        });
        return;
    }

    if tool == Tool::Mask {
        let goal = if brush.invert { 0.0 } else { 255.0 };
        mesh.edit_mask(&patches, |m, verts| {
            verts
                .filter_map(|v| {
                    let w = spots.iter().filter_map(|s| weight(m.positions[v], s.0)).fold(0f32, f32::max);
                    let now = m.mask[v] as f32;
                    // Never stop short of the goal through rounding.
                    let by = (goal - now) * (w * 1.5).min(1.0);
                    let new = (now + by.signum() * by.abs().ceil()).clamp(0.0, 255.0) as u8;
                    (w > 0.0 && new != m.mask[v]).then_some((v as u32, new))
                })
                .collect()
        });
        return;
    }
    if tool == Tool::Restore {
        // Paint goes too, once the brush is pressed firmly enough.
        mesh.edit_colors(&patches, |m, verts| {
            verts
                .filter(|&v| crate::color::is_painted(m.colors[v]) && m.mask[v] < 128)
                .filter(|&v| spots.iter().any(|s| weight(m.positions[v], s.0).is_some_and(|w| w > 0.3)))
                .map(|v| (v as u32, crate::color::base(m.colors[v])))
                .collect()
        });
    }

    let sign = if brush.invert { -1.0 } else { 1.0 };
    let step = radius * 0.08 * sign;
    // Average surface under each touch.
    let planes: Vec<_> = if matches!(tool, Tool::Flatten | Tool::Clay | Tool::Scrape | Tool::Fill) {
        spots.iter().map(|s| average_plane(mesh, &patches, s.1, &|p| weight(p, s.0))).collect()
    } else {
        vec![None; spots.len()]
    };

    mesh.edit_positions(&patches, |m, verts| {
        verts
            .filter_map(|v| {
                let p = m.positions[v];
                let free = m.free(v);
                if free == 0.0 {
                    return None;
                }
                let pulls = spots.iter().zip(&planes).filter_map(|(&(center, normal), plane)| {
                    let w = weight(p, center)?;
                    if plane.is_some() && m.normals[v].dot(normal) <= 0.0 {
                        return None;
                    }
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
                        Tool::Scrape | Tool::Fill => {
                            let (origin, n) = (*plane)?;
                            let up = (p - origin).dot(n);
                            let scrape = (tool == Tool::Scrape) != brush.invert;
                            if (up > 0.0) != scrape {
                                return None;
                            }
                            -n * (up * w * 0.5)
                        }
                        Tool::Clay => {
                            let (origin, n) = (*plane)?;
                            // A flat layer just above the average surface.
                            let gap = (origin - p).dot(n) + radius * 0.12 * sign;
                            if gap * sign <= 0.0 {
                                return None;
                            }
                            n * (gap.clamp(-radius * 0.2, radius * 0.2) * w * 0.5)
                        }
                        Tool::Restore => (m.rest[v] - p) * (w * 0.6),
                        Tool::Pinch => toward_axis * (w * 0.15 * sign),
                        Tool::Crease => -normal * (w * step) + toward_axis * (w * 0.1),
                        Tool::Grab | Tool::Paint | Tool::Mask => return None,
                    };
                    Some((w, by))
                });
                Some((v as u32, p + blend(pulls)? * free))
            })
            .collect()
    });
}

fn average_plane(
    mesh: &SculptMesh,
    patches: &[usize],
    facing: Vec3,
    weight: &impl Fn(Vec3) -> Option<f32>,
) -> Option<(Vec3, Vec3)> {
    let (mut point, mut normal, mut total) = (Vec3::ZERO, Vec3::ZERO, 0.0);
    for v in patches.iter().flat_map(|&p| mesh.patches[p].verts.clone()) {
        // The far side of a thin wall is within reach too, but has no say.
        if mesh.normals[v].dot(facing) > 0.0
            && let Some(w) = weight(mesh.positions[v])
        {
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
                    let w = brush.falloff.at(p.distance(*c), brush.radius);
                    (most, sum, by) = (most.max(w), sum + w, by + image.by * w);
                }
                let free = mesh.free(v);
                (sum > 0.0 && free > 0.0).then(|| (v as u32, p, by * (free * most / sum)))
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

/// Changes to the whole mask at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MaskEdit {
    Clear,
    Invert,
    Soften,
    Grow,
    Shrink,
    /// Everything that is painted in another colour than the one in hand.
    OtherColors,
    /// The flat underside, so that it keeps standing well.
    Bottom,
}

pub fn edit_mask(mesh: &mut SculptMesh, edit: MaskEdit, color: Rgba) {
    let low = mesh.bounds().min.z + mesh.bounds().size().z * 0.002 + 1e-4;
    let repeat = if matches!(edit, MaskEdit::Clear | MaskEdit::Invert | MaskEdit::OtherColors | MaskEdit::Bottom) { 1 } else { 3 };
    for _ in 0..repeat {
        mesh.set_mask(|m, v| {
            let near = || m.around(v).map(|n| m.mask[n]).chain([m.mask[v]]);
            match edit {
                MaskEdit::Clear => 0,
                MaskEdit::Invert => 255 - m.mask[v],
                MaskEdit::Grow => near().max().unwrap_or(0),
                MaskEdit::Shrink => near().min().unwrap_or(0),
                MaskEdit::Soften => {
                    let (sum, n) = near().fold((0u32, 0u32), |(s, n), k| (s + k as u32, n + 1));
                    (sum as f32 / n.max(1) as f32).round() as u8
                }
                MaskEdit::OtherColors => if m.colors[v][..3] == color[..3] { m.mask[v] } else { 255 },
                MaskEdit::Bottom => if m.positions[v].z <= low { 255 } else { m.mask[v] },
            }
        });
    }
}

/// The flat or smoothly curved area around a triangle, up to its edges.
pub fn smooth_area(mesh: &SculptMesh, tri: u32) -> Vec<bool> {
    mesh.area(tri, |a, b| mesh.tri_normal(a).dot(mesh.tri_normal(b)) < 0.86)
}

/// Protects the area around a triangle, or frees it.
pub fn mask_area(mesh: &mut SculptMesh, tris: &[u32], on: bool) {
    let areas: Vec<_> = tris.iter().map(|t| smooth_area(mesh, *t)).collect();
    mesh.set_mask(|m, v| if areas.iter().any(|a| a[v]) { if on { 255 } else { 0 } } else { m.mask[v] });
}

/// Paints the area around a triangle: up to its edges, or as far as its colour goes.
pub fn paint_area(mesh: &mut SculptMesh, tris: &[u32], color: Rgba, edges: bool) {
    let target = crate::color::painted(color);
    let of = |t: u32| mesh.colors[mesh.tris[t as usize][0] as usize];
    let same = |t: u32, c: Rgba| mesh.tris[t as usize].iter().all(|&i| mesh.colors[i as usize][..3] == c[..3]);
    let areas: Vec<_> =
        tris.iter().map(|&t| if edges { smooth_area(mesh, t) } else { mesh.area(t, |_, b| !same(b, of(t))) }).collect();
    let all: Vec<usize> = (0..mesh.patches.len()).collect();
    mesh.edit_colors(&all, |m, verts| {
        verts.filter(|&v| m.mask[v] < 128 && m.colors[v] != target && areas.iter().any(|a| a[v])).map(|v| (v as u32, target)).collect()
    });
}
