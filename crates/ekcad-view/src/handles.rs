//! On-screen handles, snapping, and the lines drawn over the scene.

use crate::camera::Camera;
use ekcad_core::geom::{Part, Placement};
use ekcad_core::mesh::{Aabb, GpuVertex, Rgba};
use glam::{DVec3, Vec2, Vec3};
use std::f32::consts::TAU;

pub const ORANGE: Rgba = [255, 150, 60, 255];
pub const AXES: [Rgba; 3] = [[235, 86, 80, 255], [92, 196, 96, 255], [84, 142, 245, 255]];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Handle {
    /// Pull one side: axis 0 to 2, and direction 1 or -1.
    Side(u8, i8),
    /// Raise or lower.
    Lift,
    /// Turn around axis 0 to 2 of the work plane.
    Turn(u8),
}

/// What the handles surround.
pub struct Around {
    /// The body's own box and placement. None when several bodies are selected.
    pub own: Option<(Aabb, Placement)>,
    /// Its width is a standard one, so only the height can be pulled.
    pub upright: bool,
    pub center: Vec3,
    /// Highest point along the work plane's normal, above the center.
    pub top: f32,
    pub radius: f32,
}

pub fn side_point(b: &Aabb, axis: u8, dir: i8) -> Vec3 {
    let mut p = b.center();
    p[axis as usize] = if dir > 0 { b.max[axis as usize] } else { b.min[axis as usize] };
    p
}

const SIDES: [(u8, i8); 5] = [(0, 1), (0, -1), (1, 1), (1, -1), (2, 1)];

fn sides(a: &Around) -> impl Iterator<Item = (u8, i8)> {
    let upright = a.upright;
    SIDES.into_iter().filter(move |s| s.0 == 2 || !upright)
}

fn arc(a: &Around, plane: &Placement, axis: u8, mm: f32) -> Vec<Vec3> {
    let dirs = [DVec3::X, DVec3::Y, DVec3::Z].map(|d| (plane.rot * d).as_vec3());
    let (u, v) = (dirs[(axis as usize + 1) % 3], dirs[(axis as usize + 2) % 3]);
    let r = a.radius + 26.0 * mm;
    // A short arc for each axis, spread out so that they do not cross.
    let start = [0.10, 0.06, 0.53][axis as usize];
    (0..=16)
        .map(|i| {
            let (s, c) = ((start + i as f32 / 16.0 * 0.12) * TAU).sin_cos();
            a.center + (u * c + v * s) * r
        })
        .collect()
}

fn lift_base(a: &Around, plane: &Placement, mm: f32) -> (Vec3, Vec3) {
    let up = (plane.rot * DVec3::Z).as_vec3();
    (a.center + up * (a.top + 16.0 * mm), up)
}

/// The handle under the pointer, if any.
pub fn pick(a: &Around, plane: &Placement, camera: &Camera, at: Vec2, size: Vec2) -> Option<Handle> {
    let mm = camera.mm_per_point(a.center, size);
    let gap = |p: Vec3| camera.project(p, size).map_or(f32::MAX, |q| q.distance(at));
    let mut best = (9.0, None);
    let mut offer = |d: f32, h: Handle| {
        if d < best.0 {
            best = (d, Some(h));
        }
    };
    let (base, up) = lift_base(a, plane, mm);
    (0..4).for_each(|i| offer(gap(base + up * i as f32 * 4.0 * mm), Handle::Lift));
    if let Some((b, place)) = &a.own {
        for (axis, dir) in sides(a) {
            offer(gap(place.point(side_point(b, axis, dir).as_dvec3()).as_vec3()), Handle::Side(axis, dir));
        }
    }
    for axis in 0..3 {
        arc(a, plane, axis, mm).into_iter().for_each(|p| offer(gap(p), Handle::Turn(axis)));
    }
    best.1
}

pub fn draw(a: &Around, plane: &Placement, camera: &Camera, size: Vec2, hot: Option<Handle>, tris: &mut Vec<GpuVertex>, lines: &mut Vec<GpuVertex>) {
    let mm = camera.mm_per_point(a.center, size);
    let color = |h: Handle, c: Rgba| if hot == Some(h) { ORANGE } else { c };
    let (base, up) = lift_base(a, plane, mm);
    cone(tris, base, up, 6.0 * mm, 14.0 * mm, color(Handle::Lift, AXES[2]));
    if let Some((b, place)) = &a.own {
        for (axis, dir) in sides(a) {
            let p = place.point(side_point(b, axis, dir).as_dvec3()).as_vec3();
            let r = 4.5 * camera.mm_per_point(p, size);
            cube(tris, p, r, place, color(Handle::Side(axis, dir), [245, 245, 245, 255]));
        }
    }
    for axis in 0..3 {
        let c = color(Handle::Turn(axis), AXES[axis as usize]);
        let points = arc(a, plane, axis, mm);
        // Several lines side by side read as one thick one.
        let normal = [DVec3::X, DVec3::Y, DVec3::Z].map(|d| (plane.rot * d).as_vec3())[axis as usize];
        for k in -2..=2 {
            let shift = |p: Vec3| p + (normal * (k as f32) + (p - a.center).normalize() * (k as f32) * 0.5) * 0.5 * mm;
            points.windows(2).for_each(|w| line(lines, shift(w[0]), shift(w[1]), c));
        }
        let n = points.len();
        for (end, from) in [(points[n - 1], points[n - 2]), (points[0], points[1])] {
            cone(tris, end, (end - from).normalize(), 4.0 * mm, 9.0 * mm, c);
        }
    }
}

fn tri(out: &mut Vec<GpuVertex>, p: [Vec3; 3], color: Rgba) {
    let normal = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or(Vec3::Z);
    out.extend(p.map(|position| GpuVertex { position, normal, color }));
}

pub fn cone(out: &mut Vec<GpuVertex>, base: Vec3, dir: Vec3, r: f32, h: f32, color: Rgba) {
    let (u, v) = dir.any_orthonormal_pair();
    let rim = |i: usize| {
        let (s, c) = (i as f32 / 20.0 * TAU).sin_cos();
        base + (u * c + v * s) * r
    };
    for i in 0..20 {
        tri(out, [rim(i), rim(i + 1), base + dir * h], color);
        tri(out, [rim(i + 1), rim(i), base], color);
    }
}

fn cube(out: &mut Vec<GpuVertex>, at: Vec3, r: f32, place: &Placement, color: Rgba) {
    let [x, y, z] = [DVec3::X, DVec3::Y, DVec3::Z].map(|d| (place.rot * d).as_vec3() * r);
    for (n, u, v) in [(x, y, z), (y, z, x), (z, x, y)] {
        for (n, u) in [(n, u), (-n, -u)] {
            let c = [-u - v, u - v, u + v, v - u].map(|p| at + n + p);
            tri(out, [c[0], c[1], c[2]], color);
            tri(out, [c[0], c[2], c[3]], color);
        }
    }
}

pub fn line(out: &mut Vec<GpuVertex>, a: Vec3, b: Vec3, color: Rgba) {
    out.extend([a, b].map(|position| GpuVertex { position, normal: Vec3::Z, color }));
}

/// The twelve edges of a box, placed in the scene.
pub fn box_lines(out: &mut Vec<GpuVertex>, b: &Aabb, m: &glam::DAffine3, color: Rgba) {
    let c = ekcad_core::eval::corners(b).map(|p| m.transform_point3(p.as_dvec3()).as_vec3());
    for i in 0..8usize {
        for bit in [1, 2, 4] {
            if i & bit == 0 {
                line(out, c[i], c[i | bit], color);
            }
        }
    }
}

/// The bed: a line every 10 mm, and the outline of a 256 mm printer.
pub fn bed(out: &mut Vec<GpuVertex>, size: [f32; 3]) {
    grid(out, &Placement::default(), 12, 10.0, [120, 128, 140, 190], [90, 96, 106, 90]);
    let c = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| Vec3::new(x * size[0], y * size[1], 0.0) / 2.0);
    (0..4).for_each(|i| line(out, c[i], c[(i + 1) % 4], [120, 128, 140, 190]));
}

pub fn grid(out: &mut Vec<GpuVertex>, plane: &Placement, count: i32, step: f64, main: Rgba, minor: Rgba) {
    let half = count as f64 * step;
    for i in -count..=count {
        let at = i as f64 * step;
        let color = if i % 5 == 0 { main } else { minor };
        for (a, b) in [((at, -half), (at, half)), ((-half, at), (half, at))] {
            let p = |(x, y): (f64, f64)| plane.point(DVec3::new(x, y, 0.0)).as_vec3();
            line(out, p(a), p(b), color);
        }
    }
}

pub fn ring(out: &mut Vec<GpuVertex>, point: Vec3, normal: Vec3, radius: f32) {
    let (u, v) = normal.any_orthonormal_pair();
    let at = |i: usize| {
        let (s, c) = (i as f32 / 64.0 * TAU).sin_cos();
        point + normal * radius * 0.05 + (u * c + v * s) * radius
    };
    (0..64).for_each(|i| line(out, at(i), at(i + 1), ORANGE));
    line(out, point, point + normal * radius * 0.4, ORANGE);
}

/// Lines along the edges of a solid, where one face meets another at an angle.
pub fn edges(part: &Part) -> (Vec<GpuVertex>, Vec<u32>) {
    use std::collections::HashMap;
    let key = |p: Vec3| (p * 2000.0).round().as_ivec3();
    let mut seen: HashMap<[glam::IVec3; 2], (u32, [Vec3; 2], bool)> = HashMap::new();
    for (t, &face) in part.tris.iter().zip(&part.tri_face) {
        for k in 0..3 {
            let (a, b) = (&part.vertices[t[k] as usize], &part.vertices[t[(k + 1) % 3] as usize]);
            let (ka, kb) = (key(a.position), key(b.position));
            let flip = (kb.x, kb.y, kb.z) < (ka.x, ka.y, ka.z);
            let (id, normals) = if flip { ([kb, ka], [b.normal, a.normal]) } else { ([ka, kb], [a.normal, b.normal]) };
            seen.entry(id)
                .and_modify(|e| {
                    let smooth = e.1[0].dot(normals[0]) > 0.99 && e.1[1].dot(normals[1]) > 0.99;
                    e.2 |= e.0 != face && !smooth;
                })
                .or_insert((face, normals, false));
        }
    }
    let mut lines = Vec::new();
    for ([a, b], (.., sharp)) in seen {
        if sharp {
            line(&mut lines, a.as_vec3() / 2000.0, b.as_vec3() / 2000.0, [18, 20, 24, 190]);
        }
    }
    let count = lines.len() as u32;
    (lines, (0..count).collect())
}

/// Low, middle and high position of a box along each axis.
pub type Marks = [[f64; 3]; 3];

pub fn marks(b: &Aabb) -> Marks {
    std::array::from_fn(|k| [b.min[k] as f64, b.center()[k] as f64, b.max[k] as f64])
}

/// Adjusts a movement along one axis so that an edge or centre of the moving
/// box lines up with another box, or else `base` lands on the grid. Also returns the
/// line it snapped to.
pub fn snap(moving: &[f64; 3], by: f64, others: &[[f64; 3]], reach: f64, base: f64, step: f64) -> (f64, Option<f64>) {
    let mut best: Option<(f64, f64)> = None;
    for target in others.iter().flatten() {
        for own in moving {
            let need = target - own;
            if (need - by).abs() < reach.min(best.map_or(f64::MAX, |b| (b.0 - by).abs())) {
                best = Some((need, *target));
            }
        }
    }
    match best {
        Some((need, target)) => (need, Some(target)),
        None if step > 0.0 => (((base + by) / step).round() * step - base, None),
        None => (by, None),
    }
}
