//! Solid and mesh geometry behind one interface, so that every operation can
//! mix the two. Exact solids stay exact until a mesh is involved.

use crate::color;
use crate::patch::{Made, Mark, Patch};
use crate::mesh::{Aabb, GpuVertex, Rgba, SculptMesh, TriMesh, ray_triangle};
use cadrum::{Boolean, Color, Solid, Tessellation};
use glam::{DAffine3, DQuat, DVec3, Vec3};
use manifold3d::{Manifold, MeshGL};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, OnceLock};

/// Position, rotation and one overall scale.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    pub pos: DVec3,
    pub rot: DQuat,
    pub scale: f64,
}

impl Default for Placement {
    fn default() -> Self {
        Self { pos: DVec3::ZERO, rot: DQuat::IDENTITY, scale: 1.0 }
    }
}

impl Placement {
    pub fn at(pos: DVec3) -> Self {
        Self { pos, ..Default::default() }
    }
    /// Does `inner` first, then `self`.
    pub fn then(&self, inner: &Self) -> Self {
        Self {
            pos: self.pos + self.rot * (inner.pos * self.scale),
            rot: (self.rot * inner.rot).normalize(),
            scale: self.scale * inner.scale,
        }
    }
    pub fn inverse(&self) -> Self {
        let (rot, scale) = (self.rot.inverse(), 1.0 / self.scale);
        Self { pos: rot * (-self.pos * scale), rot, scale }
    }
    pub fn point(&self, p: DVec3) -> DVec3 {
        self.pos + self.rot * (p * self.scale)
    }
    pub fn matrix(&self) -> DAffine3 {
        DAffine3::from_scale_rotation_translation(DVec3::splat(self.scale), self.rot, self.pos)
    }
}

pub enum Geom {
    /// OpenCascade shapes can move between threads but not be shared, hence the lock.
    Solid(Mutex<Vec<Solid>>),
    Mesh(TriMesh),
    Sculpt(Arc<SculptMesh>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub center: Vec3,
    pub normal: Vec3,
    pub flat: bool,
}

/// An edge of a solid, for drawing and picking.
#[derive(Clone, Debug)]
pub struct Rim {
    pub points: Vec<Vec3>,
    /// Where a round face closes on itself. It looks like nothing, so it cannot be picked.
    pub seam: bool,
}

impl Rim {
    /// The line a straight edge is on, or the middle line of a round one.
    pub fn axis(&self) -> Option<(DVec3, DVec3)> {
        let p: Vec<DVec3> = self.points.iter().map(|p| p.as_dvec3()).collect();
        let (a, b) = (*p.first()?, *p.last()?);
        if let Some(d) = (b - a).try_normalize()
            && p.iter().all(|q| (*q - a).reject_from(d).length() < 1e-3)
        {
            return Some(((a + b) / 2.0, d));
        }
        // The circle through three points spread along the edge.
        let (q, r) = (p[p.len() / 3], p[p.len() * 2 / 3]);
        let (u, v) = (q - a, r - a);
        let n = u.cross(v);
        let center = a + (n.cross(u) * v.length_squared() + v.cross(n) * u.length_squared()) / (2.0 * n.length_squared());
        let radius = center.distance(a);
        let round = p.iter().all(|q| (q.distance(center) - radius).abs() < 0.01 * radius.max(0.1));
        (round && n.length() > 1e-9).then(|| (center, n.normalize()))
    }

    /// The radius, if it really is an arc or a circle and not only close to one.
    pub fn radius(&self) -> Option<f64> {
        let (c, d) = self.axis()?;
        let first = self.points[0].as_dvec3() - c;
        let r = first.length();
        let round = first.cross(d).length() > 1e-3 && self.points.iter().all(|p| (p.as_dvec3().distance(c) - r).abs() < (r * 1e-4).max(5e-4));
        round.then_some(r)
    }

    pub fn is_straight(&self) -> bool {
        self.axis().is_some_and(|(c, d)| (self.points[0].as_dvec3() - c).cross(d).length() < 1e-3)
    }

    fn drawn_length(&self) -> f64 {
        self.points.windows(2).map(|w| w[0].as_dvec3().distance(w[1].as_dvec3())).sum()
    }

    /// The length of a straight line or an arc. The drawn one cuts corners.
    fn exact_length(&self) -> Option<f64> {
        if self.is_straight() {
            return Some(self.points[0].as_dvec3().distance(self.points[self.points.len() - 1].as_dvec3()));
        }
        let (c, _) = self.axis()?;
        let angle = |w: &[Vec3]| (w[0].as_dvec3() - c).angle_between(w[1].as_dvec3() - c);
        self.radius().map(|r| r * self.points.windows(2).map(angle).sum::<f64>())
    }
}

/// Geometry in its own coordinates, plus what is needed to draw and pick it.
pub struct Part {
    pub geom: Geom,
    pub vertices: Vec<GpuVertex>,
    pub tris: Vec<[u32; 3]>,
    /// Which face each triangle belongs to. Empty for meshes.
    pub tri_face: Vec<u32>,
    pub faces: Vec<Face>,
    pub edges: Vec<Rim>,
    /// The edges around each face.
    pub sides: Vec<Vec<u32>>,
    pub bounds: Aabb,
    /// Places that need a look, such as where sculpting got lost.
    pub marks: Vec<Vec3>,
    /// What of it has to stay when it is sculpted, for parts that have to fit.
    pub keep: Option<Arc<crate::guard::Keep>>,
    /// The boxes around every so many triangles, for finding what a ray hits.
    pub(crate) blocks: OnceLock<Vec<Aabb>>,
    /// Faces made at places of a mesh, as they are asked for again and again.
    pub(crate) patches: Mutex<Vec<(Mark, Vec3, Option<Arc<Patch>>)>>,
}

/// A part placed in the world, as an input to an operation.
#[derive(Clone)]
pub struct Placed {
    pub part: Arc<Part>,
    pub place: Placement,
}

// Colours travel through the solid kernel as a palette number in the red channel.
pub(crate) fn to_kernel(c: u8) -> Color {
    Color { r: c as f32 / 255.0, g: 0.0, b: 0.0 }
}
pub(crate) fn from_kernel(c: Option<&Color>) -> u8 {
    c.map_or(0, |c| (c.r * 255.0).round() as u8)
}

const DRAW: Tessellation = Tessellation { deflection_linear: 0.02, deflection_angular: 0.1, relative_linear: false };
/// For adding up the length of a curve that has no formula.
const CLOSE: Tessellation = Tessellation { deflection_linear: 0.001, deflection_angular: 0.01, relative_linear: false };
const PRINT: Tessellation = Tessellation { deflection_linear: 0.01, deflection_angular: 0.05, relative_linear: false };

/// How closely triangles follow round shapes in an exported file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Quality {
    Draft,
    #[default]
    Normal,
    Fine,
}

impl Quality {
    fn steps(self) -> Tessellation {
        let (deflection_linear, deflection_angular) = match self {
            Self::Draft => (0.1, 0.25),
            Self::Normal => return PRINT,
            Self::Fine => (0.003, 0.025),
        };
        Tessellation { deflection_linear, deflection_angular, relative_linear: false }
    }
}

impl Part {
    pub fn solid(mut solids: Vec<Solid>, color: Option<u8>, faces: &[(FaceRef, u8)]) -> Result<Self, String> {
        if solids.is_empty() {
            return Err("Nothing is left.".into());
        }
        // The two ends of an extrusion start out as one face used twice.
        // Copying gives each its own identity, so they can differ in colour.
        for s in &mut solids {
            let ids: HashSet<u64> = s.iter_face().map(|f| f.id()).collect();
            if ids.len() < s.iter_face().count() {
                *s = s.clone();
            }
        }
        if let Some(c) = color {
            for s in &mut solids {
                let ids: Vec<u64> = s.iter_face().map(|f| f.id()).collect();
                s.colormap_mut().clear();
                s.colormap_mut().extend(ids.into_iter().map(|id| (id, to_kernel(c))));
            }
        }
        let mut part = Self::drawn(solids)?;
        if !faces.is_empty() {
            let Geom::Solid(lock) = part.geom else { unreachable!() };
            let mut solids = lock.into_inner().unwrap();
            for (face, c) in faces {
                let Some(index) = face.find(&part.faces) else { continue };
                let mut left = index;
                for s in &mut solids {
                    let ids: Vec<u64> = s.iter_face().map(|f| f.id()).collect();
                    if left < ids.len() {
                        s.colormap_mut().insert(ids[left], to_kernel(*c));
                        break;
                    }
                    left -= ids.len();
                }
            }
            part = Self::drawn(solids)?;
        }
        Ok(part)
    }

    /// Solids that keep their colours. Faces without one get the given one.
    pub fn solid_with(mut solids: Vec<Solid>, color: u8) -> Result<Self, String> {
        for s in &mut solids {
            let bare: Vec<u64> = s.iter_face().map(|f| f.id()).filter(|id| !s.colormap().contains_key(id)).collect();
            s.colormap_mut().extend(bare.into_iter().map(|id| (id, to_kernel(color))));
        }
        Self::solid(solids, None, &[])
    }

    pub fn area(&self) -> f64 {
        match &self.geom {
            Geom::Solid(s) => s.lock().unwrap().iter().map(|s| s.area()).sum(),
            Geom::Mesh(m) => m.area(),
            Geom::Sculpt(m) => m.to_trimesh().area(),
        }
    }

    /// Every colour on the surface, the one with the largest area first.
    pub fn colors(&self) -> Result<Vec<u8>, String> {
        let m = self.trimesh()?;
        let mut area = [0f64; 256];
        for t in &m.tris {
            let [a, b, c] = t.map(|i| m.positions[i as usize]);
            let [x, y, z] = t.map(|i| m.colors[i as usize]);
            area[color::nearest(if y == z { y } else { x }) as usize] += (b - a).cross(c - a).length() as f64;
        }
        let mut out: Vec<u8> = (0..=255).filter(|&c| area[c as usize] > 0.0).collect();
        out.sort_by(|&a, &b| area[b as usize].total_cmp(&area[a as usize]));
        Ok(out)
    }

    /// The colour most of the surface has.
    pub fn main_color(&self) -> u8 {
        match &self.geom {
            Geom::Solid(s) => main_color(&s.lock().unwrap().iter().collect::<Vec<_>>()),
            Geom::Mesh(m) => common_color(&m.colors),
            Geom::Sculpt(m) => common_color(&m.to_trimesh().colors),
        }
    }

    pub fn volume(&self) -> f64 {
        match &self.geom {
            Geom::Solid(s) => s.lock().unwrap().iter().map(|s| s.volume()).sum(),
            Geom::Mesh(m) => m.volume(),
            Geom::Sculpt(m) => m.to_trimesh().volume(),
        }
    }

    /// A point and the normal of a flat face, as exactly as the kernel knows them.
    pub fn flat_face(&self, index: usize) -> Option<(DVec3, DVec3)> {
        let Geom::Solid(s) = &self.geom else { return None };
        let face = self.faces.get(index).filter(|f| f.flat)?;
        let solids = s.lock().unwrap();
        let (p, n) = solids.iter().flat_map(|s| s.iter_face()).nth(index)?.project(face.center.as_dvec3());
        n.try_normalize().map(|n| (p, n))
    }

    /// Works with a face as the kernel knows it. None if that goes wrong.
    pub(crate) fn kernel_face<T>(&self, index: usize, f: impl FnOnce(&cadrum::Face) -> T) -> Option<T> {
        let Geom::Solid(s) = &self.geom else { return None };
        let solids = s.lock().unwrap();
        let face = solids.iter().flat_map(|s| s.iter_face()).nth(index)?;
        catch_unwind(AssertUnwindSafe(|| f(face))).ok()
    }

    pub(crate) fn kernel_edge<T>(&self, index: usize, f: impl FnOnce(&cadrum::Edge) -> T) -> Option<T> {
        let Geom::Solid(s) = &self.geom else { return None };
        let solids = s.lock().unwrap();
        let edge = solids.iter().flat_map(|s| s.iter_edge()).nth(index)?;
        catch_unwind(AssertUnwindSafe(|| f(edge))).ok()
    }

    /// How long an edge is.
    pub fn edge_length(&self, index: usize) -> f64 {
        let Some(rim) = self.edges.get(index) else { return 0.0 };
        rim.exact_length().unwrap_or_else(|| {
            let fine = self.kernel_edge(index, |e| e.approximation_segments(CLOSE));
            fine.map_or_else(|| rim.drawn_length(), |p| p.windows(2).map(|w| w[0].distance(w[1])).sum())
        })
    }

    fn drawn(solids: Vec<Solid>) -> Result<Self, String> {
        let mesh = Solid::mesh(&solids, DRAW).map_err(|e| format!("The shape could not be drawn: {e}"))?;
        let mut colors = HashMap::new();
        let mut index = HashMap::new();
        for s in &solids {
            for f in s.iter_face() {
                index.insert(f.id(), index.len() as u32);
                colors.insert(f.id(), from_kernel(s.colormap().get(&f.id())));
            }
        }
        let tris: Vec<[u32; 3]> = mesh.indices.chunks_exact(3).map(|t| [t[0] as u32, t[1] as u32, t[2] as u32]).collect();
        let tri_face: Vec<u32> = mesh.face_ids.iter().map(|id| index.get(id).copied().unwrap_or(0)).collect();
        let mut vertices: Vec<GpuVertex> = mesh
            .vertices
            .iter()
            .zip(&mesh.normals)
            .map(|(p, n)| GpuVertex { position: p.as_vec3(), normal: n.as_vec3(), color: color::rgba(0) })
            .collect();
        // Vertices are never shared between faces, so each can take its face's colour.
        for (t, id) in tris.iter().zip(&mesh.face_ids) {
            let c = color::rgba(colors.get(id).copied().unwrap_or(0));
            t.iter().for_each(|&i| vertices[i as usize].color = c);
        }
        let mut sums = vec![(Vec3::ZERO, Vec3::ZERO, 0.0f32); index.len()];
        for (t, &f) in tris.iter().zip(&tri_face) {
            let [a, b, c] = t.map(|i| vertices[i as usize].position);
            let n = (b - a).cross(c - a);
            let s = &mut sums[f as usize];
            s.0 += (a + b + c) / 3.0 * n.length();
            s.1 += n;
            s.2 += n.length();
        }
        let faces = sums
            .into_iter()
            .map(|(p, n, area)| Face {
                center: p / area.max(1e-12),
                normal: n.normalize_or_zero(),
                flat: area > 0.0 && n.length() > area * 0.9999,
            })
            .collect();
        // Triangles cut corners on round shapes, so take the size from the solid,
        // unless the kernel only gives a loose box.
        let drawn = Aabb::of(vertices.iter().map(|v| v.position));
        let exact = solids
            .iter()
            .map(|s| s.bounding_box().map(|p| p.as_vec3()))
            .map(|[min, max]| Aabb { min, max })
            .reduce(Aabb::union)
            .unwrap_or(drawn);
        let gap = (exact.min - drawn.min).abs().max((exact.max - drawn.max).abs()).max_element();
        let bounds = if gap < 0.05 { exact } else { drawn };
        let mut edges = Vec::new();
        let mut around: Vec<Vec<u32>> = Vec::new();
        for s in &solids {
            let number: HashMap<u64, u32> = s.iter_edge().enumerate().map(|(i, e)| (e.id(), (edges.len() + i) as u32)).collect();
            around.extend(s.iter_face().map(|f| {
                let mut own: Vec<u32> = f.iter_edge().filter_map(|e| number.get(&e.id()).copied()).collect();
                own.sort_unstable();
                own.dedup();
                own
            }));
            let mut sides: HashMap<u64, usize> = HashMap::new();
            s.iter_face().flat_map(|f| f.iter_edge()).for_each(|e| *sides.entry(e.id()).or_default() += 1);
            edges.extend(s.iter_edge().map(|e| Rim {
                points: e.approximation_segments(DRAW).into_iter().map(|p| p.as_vec3()).collect(),
                seam: sides.get(&e.id()).is_none_or(|n| *n < 2),
            }));
        }
        let sides = around;
        Ok(Self { geom: Geom::Solid(Mutex::new(solids)), vertices, tris, tri_face, faces, edges, sides, bounds, marks: vec![], keep: None, patches: Default::default(), blocks: Default::default() })
    }

    pub fn mesh(mut mesh: TriMesh, color: Option<u8>) -> Result<Self, String> {
        if mesh.tris.is_empty() {
            return Err("Nothing is left.".into());
        }
        if let Some(c) = color {
            mesh.colors.fill(color::rgba(c));
        }
        // Separate vertices for flat shading, so cut edges look crisp.
        let mut vertices = Vec::with_capacity(mesh.tris.len() * 3);
        for t in &mesh.tris {
            let [a, b, c] = t.map(|i| mesh.positions[i as usize]);
            let normal = (b - a).cross(c - a).normalize_or(Vec3::Z);
            vertices.extend(t.map(|i| GpuVertex { position: mesh.positions[i as usize], normal, color: mesh.colors[i as usize] }));
        }
        let tris = (0..mesh.tris.len() as u32).map(|t| [t * 3, t * 3 + 1, t * 3 + 2]).collect();
        let bounds = mesh.bounds();
        Ok(Self { geom: Geom::Mesh(mesh), vertices, tris, tri_face: vec![], faces: vec![], edges: vec![], sides: vec![], bounds, marks: vec![], keep: None, patches: Default::default(), blocks: Default::default() })
    }

    /// A mesh whose rounded surfaces look smooth. Only corners sharper than this look crisp.
    pub fn smooth(mesh: TriMesh) -> Result<Self, String> {
        let mut part = Self::mesh(mesh, None)?;
        const SAME: f32 = 0.82;
        let Geom::Mesh(mesh) = &part.geom else { return Ok(part) };
        let mut ids = std::collections::HashMap::with_capacity(mesh.positions.len());
        let id: Vec<u32> = mesh.positions.iter().map(|p| {
            let next = ids.len() as u32;
            *ids.entry((*p + 0.0).to_array().map(f32::to_bits)).or_insert(next)
        }).collect();
        let mut fans = vec![vec![]; ids.len()];
        let faces: Vec<Vec3> = mesh.tris.iter().map(|t| {
            let [a, b, c] = t.map(|i| mesh.positions[i as usize]);
            (b - a).cross(c - a)
        }).collect();
        for (i, t) in mesh.tris.iter().enumerate() {
            t.iter().for_each(|v| fans[id[*v as usize] as usize].push(i as u32));
        }
        for (i, t) in mesh.tris.iter().enumerate() {
            let own = faces[i].normalize_or_zero();
            for (k, v) in t.iter().enumerate() {
                let near = fans[id[*v as usize] as usize].iter().map(|f| faces[*f as usize]);
                part.vertices[i * 3 + k].normal = near.filter(|n| n.normalize_or_zero().dot(own) > SAME).sum::<Vec3>().normalize_or(own);
            }
        }
        Ok(part)
    }

    /// The same mesh in another color, with the light on it as before.
    pub fn recolored(&self, color: u8) -> Self {
        let mut new = self.copy();
        if let Geom::Mesh(m) = &mut new.geom {
            m.colors.fill(color::rgba(color));
            new.vertices.iter_mut().for_each(|v| v.color = color::rgba(color));
        }
        new
    }

    pub fn sculpt(mesh: Arc<SculptMesh>) -> Self {
        let bounds = mesh.bounds();
        Self { geom: Geom::Sculpt(mesh), vertices: vec![], tris: vec![], tri_face: vec![], faces: vec![], edges: vec![], sides: vec![], bounds, marks: vec![], keep: None, patches: Default::default(), blocks: Default::default() }
    }

    /// The same shape once more, so that it can be painted on its own.
    pub fn copy(&self) -> Self {
        let geom = match &self.geom {
            Geom::Solid(s) => Geom::Solid(Mutex::new(s.lock().unwrap().clone())),
            Geom::Mesh(m) => Geom::Mesh(m.clone()),
            Geom::Sculpt(m) => Geom::Sculpt(m.clone()),
        };
        Self {
            geom,
            vertices: self.vertices.clone(),
            tris: self.tris.clone(),
            tri_face: self.tri_face.clone(),
            faces: self.faces.clone(),
            edges: self.edges.clone(),
            sides: self.sides.clone(),
            bounds: self.bounds,
            marks: self.marks.clone(),
            keep: self.keep.clone(),
            patches: Default::default(),
            blocks: Default::default(),
        }
    }

    /// Gives the whole part, or some of its faces, another colour.
    pub fn painted(self, color: Option<u8>, faces: &[(FaceRef, u8)]) -> Result<Self, String> {
        if color.is_none() && faces.is_empty() {
            return Ok(self);
        }
        match self.geom {
            Geom::Solid(s) => Self::solid(s.into_inner().unwrap(), color, faces),
            Geom::Mesh(m) => Self::mesh(m, color),
            Geom::Sculpt(m) => {
                let mut m = (*m).clone();
                if let Some(c) = color {
                    m.colors.fill(color::painted(color::rgba(c)));
                }
                Ok(Self { geom: Geom::Sculpt(Arc::new(m)), ..self })
            }
        }
    }

    /// Seen in a mirror.
    pub fn mirrored(&self, at: DVec3, normal: DVec3) -> Result<Self, String> {
        let (p, n) = (at.as_vec3(), normal.as_vec3());
        let flip = |v: Vec3| v - n * 2.0 * (v - p).dot(n);
        self.reshaped(|s| Ok(s.mirror(at, normal)), flip, true)
    }

    /// Every axis scaled by its own factor, then moved.
    pub fn stretched(&self, by: DVec3, shift: DVec3) -> Result<Self, String> {
        if !(by.min_element() > 0.0 && by.is_finite()) {
            return Err("The size must be above 0.".into());
        }
        let (b, m) = (by.as_vec3(), shift.as_vec3());
        self.reshaped(|s| Ok(s.stretch(by)?.translate(shift)), |v| v * b + m, false)
    }

    fn reshaped(
        &self,
        solid: impl Fn(&Solid) -> Result<Solid, String>,
        point: impl Fn(Vec3) -> Vec3,
        inside_out: bool,
    ) -> Result<Self, String> {
        let bend = |mut m: TriMesh| {
            m.positions.iter_mut().chain(&mut m.rest).for_each(|v| *v = point(*v));
            if inside_out {
                m.tris.iter_mut().for_each(|t| t.swap(1, 2));
            }
            m
        };
        match &self.geom {
            Geom::Solid(s) => Self::solid(s.lock().unwrap().iter().map(solid).collect::<Result<_, _>>()?, None, &[]),
            Geom::Mesh(m) => Self::mesh(bend(m.clone()), None),
            Geom::Sculpt(m) => Ok(Self::sculpt(Arc::new(SculptMesh::new(bend(m.to_trimesh()))))),
        }
    }

    pub fn is_solid(&self) -> bool {
        matches!(self.geom, Geom::Solid(_))
    }

    /// Closed triangles at print quality. Vertices are split where colours meet.
    pub fn trimesh(&self) -> Result<TriMesh, String> {
        self.trimesh_at(Quality::Normal)
    }

    pub fn trimesh_at(&self, quality: Quality) -> Result<TriMesh, String> {
        let solids = match &self.geom {
            Geom::Mesh(m) => return Ok(m.clone()),
            Geom::Sculpt(m) => return Ok(m.to_trimesh()),
            // A copy, so that nobody waits for these solids meanwhile.
            Geom::Solid(s) => s.lock().unwrap().clone(),
        };
        let mesh = Solid::mesh(&solids, quality.steps()).map_err(|e| format!("Meshing failed: {e}"))?;
        let colors: HashMap<u64, u8> = solids.iter().flat_map(|s| s.colormap()).map(|(id, c)| (*id, from_kernel(Some(c)))).collect();
        let mut spot = HashMap::new();
        let mut ids = HashMap::new();
        let mut out = TriMesh::default();
        for (t, face) in mesh.indices.chunks_exact(3).zip(&mesh.face_ids) {
            let c = colors.get(face).copied().unwrap_or(0);
            let mut key = [0u32; 3];
            let tri = [0, 1, 2].map(|k| {
                let p = mesh.vertices[t[k]];
                let grid = (p * 1e4).round().as_i64vec3();
                let next = spot.len() as u32;
                // Faces meet at the same points, up to rounding. Use the first one seen.
                let (spot, p) = *spot.entry(grid).or_insert((next, p.as_vec3()));
                key[k] = spot;
                *ids.entry((spot, c)).or_insert_with(|| {
                    out.positions.push(p);
                    out.colors.push(color::rgba(c));
                    out.positions.len() as u32 - 1
                })
            });
            if key[0] != key[1] && key[1] != key[2] && key[2] != key[0] {
                out.tris.push(tri);
            }
        }
        out.rest = out.positions.clone();
        Ok(out)
    }

    /// A point and the normal of a flat face, also of one made on a mesh.
    pub fn face_plane(&self, face: &FaceRef) -> Option<(DVec3, DVec3)> {
        match &face.mark {
            Some(m) if !self.is_solid() => self.patch(m, face.normal).map(|p| (p.point, p.normal)),
            _ => self.flat_face(face.find(&self.faces)?),
        }
    }

    /// An edge, also one around a face made on a mesh.
    pub fn rim(&self, e: &EdgeRef) -> Option<Rim> {
        match &e.on {
            None => self.edges.get(e.find(&self.edges)?).cloned(),
            Some(made) => self.rim_of(e, made),
        }
    }

    /// All edges around a face.
    pub fn rims(&self, face: &FaceRef) -> Vec<(EdgeRef, Rim)> {
        if let Some(m) = face.mark.as_ref().filter(|_| !self.is_solid()) {
            return self.patch(m, face.normal).map(|p| self.rims_of(face, &p)).unwrap_or_default();
        }
        self.rim_numbers(face).into_iter().map(|e| (EdgeRef::new(&self.edges, e), self.edges[e as usize].clone())).collect()
    }

    /// The edges around a face of a solid, by number.
    pub fn rim_numbers(&self, face: &FaceRef) -> Vec<u32> {
        let own = face.find(&self.faces).and_then(|n| self.sides.get(n));
        own.into_iter().flatten().copied().filter(|e| !self.edges[*e as usize].seam).collect()
    }

    /// Points on an edge as the kernel has them. Those for drawing are rounded.
    pub fn exact_rim(&self, index: u32) -> Vec<DVec3> {
        let drawn = || self.edges[index as usize].points.iter().map(|p| p.as_dvec3()).collect();
        self.kernel_edge(index as usize, |e| e.approximation_segments(CLOSE)).filter(|p| p.len() > 1).unwrap_or_else(drawn)
    }

    /// Nearest hit of a ray in the part's own coordinates: distance, normal, face.
    pub fn raycast(&self, origin: Vec3, dir: Vec3) -> Option<(f32, Vec3, Option<u32>)> {
        self.hit(origin, dir).map(|h| (h.0, h.1, self.tri_face.get(h.2 as usize).copied()))
    }

    /// The same with the triangle that was hit.
    pub fn hit(&self, origin: Vec3, dir: Vec3) -> Option<(f32, Vec3, u32)> {
        self.bounds.ray(origin, dir.recip())?;
        if let Geom::Sculpt(m) = &self.geom {
            return m.raycast(origin, dir).map(|h| (h.distance, h.normal, h.tri));
        }
        const BLOCK: usize = 1024;
        let corner = |i: &u32| self.vertices[*i as usize].position;
        let blocks = self.blocks.get_or_init(|| {
            let around = |l: &[[u32; 3]]| {
                let b = Aabb::of(l.iter().flatten().map(corner));
                let more = b.min.abs().max(b.max.abs()) * 1e-6 + 1e-6;
                Aabb { min: b.min - more, max: b.max + more }
            };
            self.tris.par_chunks(BLOCK).map(around).collect()
        });
        let inv = dir.recip();
        let mut near: Vec<(f32, usize)> = blocks.iter().enumerate().filter_map(|(i, b)| Some((b.ray(origin, inv)?, i * BLOCK))).collect();
        near.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut best: Option<(f32, usize)> = None;
        for (from, first) in near {
            if best.is_some_and(|b| b.0 < from) {
                break;
            }
            for (i, t) in self.tris[first..].iter().take(BLOCK).enumerate() {
                let [a, b, c] = t.map(|i| corner(&i));
                // Of two at the same distance, the first in the list.
                if let Some((d, ..)) = ray_triangle(origin, dir, a, b, c)
                    && best.is_none_or(|b| (d, first + i) < b)
                {
                    best = Some((d, first + i));
                }
            }
        }
        best.map(|(d, i)| {
            let [a, b, c] = self.tris[i].map(|i| self.vertices[i as usize].position);
            (d, (b - a).cross(c - a).normalize_or(Vec3::Z), i as u32)
        })
    }
}

/// Remembers a face so it can be found again after the shape has changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FaceRef {
    pub index: u32,
    pub count: u32,
    pub center: Vec3,
    pub normal: Vec3,
    /// On a body that has no faces of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<Mark>,
}

impl FaceRef {
    /// A face of a mesh.
    pub fn made(mark: Mark, patch: &Patch) -> Self {
        Self { index: 0, count: 0, center: patch.point.as_vec3(), normal: patch.normal.as_vec3(), mark: Some(mark) }
    }

    pub fn new(faces: &[Face], index: u32) -> Self {
        let f = &faces[index as usize];
        Self { index, count: faces.len() as u32, center: f.center, normal: f.normal, mark: None }
    }

    /// While the number of faces is unchanged a face keeps its place in the
    /// list. Otherwise look for the closest one that points the same way.
    pub fn find(&self, faces: &[Face]) -> Option<usize> {
        let alike = |f: &Face| f.normal.dot(self.normal) > 0.95 || self.normal == Vec3::ZERO && f.normal == Vec3::ZERO;
        let i = self.index as usize;
        if faces.len() == self.count as usize && faces.get(i).is_some_and(alike) {
            return Some(i);
        }
        let far = |f: &Face| f.center.distance_squared(self.center);
        (0..faces.len()).filter(|&i| alike(&faces[i])).min_by(|&a, &b| far(&faces[a]).total_cmp(&far(&faces[b])))
    }
}

/// Remembers an edge so it can be found again after the shape has changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EdgeRef {
    pub index: u32,
    pub count: u32,
    pub middle: Vec3,
    /// From one end to the other, or zero for closed edges.
    pub along: Vec3,
    /// The face it goes around, on a body that has no edges of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<Box<Made>>,
}

impl EdgeRef {
    pub(crate) fn shape(e: &Rim) -> (Vec3, Vec3) {
        let n = e.points.len();
        let middle = e.points.iter().sum::<Vec3>() / n.max(1) as f32;
        (middle, if n > 1 { (e.points[n - 1] - e.points[0]).normalize_or_zero() } else { Vec3::ZERO })
    }

    pub fn new(edges: &[Rim], index: u32) -> Self {
        let (middle, along) = Self::shape(&edges[index as usize]);
        Self { index, count: edges.len() as u32, middle, along, on: None }
    }

    /// Works like `FaceRef::find`, with the direction in place of the normal.
    pub fn find(&self, edges: &[Rim]) -> Option<usize> {
        let alike = |e: &Rim| {
            let along = Self::shape(e).1;
            !e.seam && (along.dot(self.along).abs() > 0.95 || self.along == Vec3::ZERO && along == Vec3::ZERO)
        };
        let i = self.index as usize;
        if edges.len() == self.count as usize && edges.get(i).is_some_and(alike) {
            return Some(i);
        }
        let far = |i: usize| Self::shape(&edges[i]).0.distance_squared(self.middle);
        let best = (0..edges.len()).filter(|&i| alike(&edges[i])).min_by(|&a, &b| far(a).total_cmp(&far(b)));
        // A side that only leans more than before is still the same one.
        let leans = |e: &Rim| !e.seam && Self::shape(e).1.dot(self.along).abs() > 0.3;
        let same = edges.len() == self.count as usize && edges.get(i).is_some_and(leans);
        if same && best.is_none_or(|b| far(i) <= far(b)) { Some(i) } else { best }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Combine {
    /// Everything joined, minus everything marked as a hole.
    Group,
    /// The first body minus all the others.
    Subtract,
    Intersect,
}

/// How far apart two bodies are, up to `far`, and the volume they share.
pub fn apart(a: &Placed, b: &Placed, far: f64) -> Result<(f64, f64), String> {
    let [a, b] = [a, b].map(|p| world_trimesh(p).and_then(|m| to_manifold(&m)));
    let (a, b) = (a?, b?);
    Ok((a.min_gap(&b, far), a.intersection(&b).volume()))
}

/// Combines bodies in world coordinates. `true` marks a hole.
pub fn combine(kind: Combine, inputs: &[(Placed, bool)]) -> Result<Part, String> {
    let (add, cut): (Vec<_>, Vec<_>) = match kind {
        Combine::Group => inputs.iter().partition(|i| !i.1),
        Combine::Subtract => (inputs.iter().take(1).collect(), inputs.iter().skip(1).collect()),
        Combine::Intersect => (inputs.iter().collect(), vec![]),
    };
    // A group of holes only is itself a hole-shaped body.
    let (add, cut) = if add.is_empty() { (cut, add) } else { (add, cut) };
    if add.is_empty() {
        return Err("Nothing to combine.".into());
    }
    if inputs.iter().all(|i| i.0.part.is_solid()) {
        combine_solids(kind, &add, &cut)
    } else {
        combine_meshes(kind, &add, &cut)
    }
}

fn combine_solids(kind: Combine, add: &[&(Placed, bool)], cut: &[&(Placed, bool)]) -> Result<Part, String> {
    let bring = |list: &[&(Placed, bool)]| list.iter().map(|i| world_solids(&i.0)).collect::<Vec<_>>();
    let (add, mut cut) = (bring(add), bring(cut));
    // What a hole leaves behind belongs to the body it cut, not to the hole.
    let main = main_color(&add.iter().flatten().collect::<Vec<_>>());
    for s in cut.iter_mut().flatten() {
        let ids: Vec<u64> = s.iter_face().map(|f| f.id()).collect();
        s.colormap_mut().clear();
        s.colormap_mut().extend(ids.into_iter().map(|id| (id, to_kernel(main))));
    }
    let mut expr = match kind {
        Combine::Intersect => add.iter().filter_map(|one| sum(std::slice::from_ref(one))).reduce(|a, b| a * b),
        _ => sum(&add),
    }
    .ok_or("Nothing to combine.")?;
    for s in cut.iter().flatten() {
        expr = expr - s;
    }
    let mut result = expr.build_vec().map_err(|e| format!("These shapes could not be combined: {e}"))?;
    // Merge leftover seams between flat faces, unless that would mix colours.
    let mut colors = result.iter().flat_map(|s| s.iter_face().map(|f| from_kernel(s.colormap().get(&f.id()))));
    let first = colors.next();
    if colors.all(|c| Some(c) == first) {
        drop(colors);
        for s in &mut result {
            if let Ok(clean) = s.clean()
                && same_volume(s, &clean)
            {
                *s = clean;
            }
        }
        return Part::solid(result, first, &[]);
    }
    drop(colors);
    Part::solid(result, None, &[])
}

/// Whether merging faces left the shape as it was.
pub(crate) fn same_volume(a: &Solid, b: &Solid) -> bool {
    if (a.volume() - b.volume()).abs() <= a.volume().abs() * 1e-6 {
        return true;
    }
    // The kernel is less exact about flat faces with spline edges. Ask the drawn shape.
    let drawn = |s: &Solid| {
        let m = Solid::mesh(std::slice::from_ref(s), DRAW).ok()?;
        let p = |i: usize| m.vertices[m.indices[i]];
        Some((0..m.indices.len() / 3).map(|t| p(t * 3).dot(p(t * 3 + 1).cross(p(t * 3 + 2))) / 6.0).sum::<f64>())
    };
    matches!((drawn(a), drawn(b)), (Some(a), Some(b)) if (a - b).abs() <= a.abs() * 2e-4)
}

/// The colour of the largest area.
fn main_color(solids: &[&Solid]) -> u8 {
    let mut area = [0.0; 256];
    for s in solids {
        s.iter_face().for_each(|f| area[from_kernel(s.colormap().get(&f.id())) as usize] += f.area());
    }
    (0..=255u8).max_by(|&a, &b| area[a as usize].total_cmp(&area[b as usize]).then(b.cmp(&a))).unwrap_or(0)
}

fn common_color(colors: &[Rgba]) -> u8 {
    let mut count = [0usize; 256];
    colors.iter().for_each(|c| count[color::nearest(*c) as usize] += 1);
    (0..=255u8).rev().max_by_key(|&i| count[i as usize]).unwrap_or(0)
}

fn sum(set: &[Vec<Solid>]) -> Option<Boolean<'_, Solid>> {
    set.iter().flatten().map(Boolean::from).reduce(|a, b| a + b)
}

pub(crate) fn world_solids(p: &Placed) -> Vec<Solid> {
    let Geom::Solid(solids) = &p.part.geom else { return vec![] };
    let (axis, angle) = p.place.rot.to_axis_angle();
    solids
        .lock()
        .unwrap()
        .iter()
        .map(|s| {
            let mut s = if p.place.scale == 1.0 { s.clone() } else { s.scale(DVec3::ZERO, p.place.scale) };
            if angle.abs() > 1e-12 {
                s = s.rotate(DVec3::ZERO, axis, angle);
            }
            s.translate(p.place.pos)
        })
        .collect()
}

/// Triangles in world coordinates.
pub fn world_trimesh(p: &Placed) -> Result<TriMesh, String> {
    world_trimesh_at(p, Quality::Normal)
}

pub fn world_trimesh_at(p: &Placed, quality: Quality) -> Result<TriMesh, String> {
    let mut m = p.part.trimesh_at(quality)?;
    let t = p.place.matrix();
    m.positions.iter_mut().for_each(|v| *v = t.transform_point3(v.as_dvec3()).as_vec3());
    m.rest = m.positions.clone();
    Ok(m)
}

fn combine_meshes(kind: Combine, add: &[&(Placed, bool)], cut: &[&(Placed, bool)]) -> Result<Part, String> {
    let bring = |i: &&(Placed, bool)| to_manifold(&world_trimesh(&i.0)?);
    let main = {
        let mut count: HashMap<Rgba, usize> = HashMap::new();
        for i in add {
            world_trimesh(&i.0)?.colors.into_iter().for_each(|c| *count.entry(color::rgba(color::nearest(c))).or_default() += 1);
        }
        count.into_iter().max_by_key(|c| (c.1, c.0)).map_or(color::rgba(0), |c| c.0)
    };
    let mut parts = add.iter().map(bring).collect::<Result<Vec<_>, _>>()?.into_iter();
    let first = parts.next().ok_or("Nothing to combine.")?;
    let mut all = parts.fold(first, |a, b| if kind == Combine::Intersect { a.intersection(&b) } else { a.union(&b) });
    for c in cut {
        // What a hole leaves behind belongs to the body it cut.
        let mut m = world_trimesh(&c.0)?;
        m.colors.fill(main);
        all = all.difference(&to_manifold(&m)?);
    }
    Part::mesh(from_manifold(&all)?, None)
}

pub(crate) fn from_manifold(all: &Manifold) -> Result<TriMesh, String> {
    all.status().map_err(|e| format!("These shapes could not be combined: {e}"))?;
    let out = all.to_meshgl();
    let n = out.num_prop();
    let mut mesh = TriMesh::default();
    for v in out.vert_properties().chunks_exact(n) {
        mesh.positions.push(Vec3::new(v[0], v[1], v[2]));
        // Cutting blends colours along paint edges. Snap back to a real one.
        let c: Rgba = [v[3], v[4], v[5], 255.0].map(|c| c.round() as u8);
        mesh.colors.push(color::rgba(color::nearest(c)));
    }
    mesh.tris = out.tri_verts().chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect();
    // The library may keep doubled vertices apart. Give each pair one position.
    for (from, to) in out.merge_from_vert().into_iter().zip(out.merge_to_vert()) {
        mesh.positions[from as usize] = mesh.positions[to as usize];
    }
    mesh.rest = mesh.positions.clone();
    Ok(mesh)
}

pub(crate) fn to_manifold(m: &TriMesh) -> Result<Manifold, String> {
    let props: Vec<f32> = m
        .positions
        .iter()
        .zip(&m.colors)
        .flat_map(|(p, c)| [p.x, p.y, p.z, c[0] as f32, c[1] as f32, c[2] as f32])
        .collect();
    let gl = MeshGL::new(&props, 6, m.tris.as_flattened()).map_err(|e| e.to_string())?.merge(0.0);
    Manifold::from_meshgl(&gl).map_err(|e| format!("One of the shapes is not closed: {e}"))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cut {
    /// 0, 1 or 2 for a cut across x, y or z.
    pub axis: u8,
    pub offset: f64,
    pub pegs: bool,
    pub peg_size: f64,
    pub clearance: f64,
}

/// Cuts a body in two. The second value says whether requested pegs fitted.
pub fn split(body: &Placed, cut: &Cut) -> Result<(Vec<Part>, bool), String> {
    let axis = [DVec3::X, DVec3::Y, DVec3::Z][cut.axis.min(2) as usize];
    let b = crate::eval::world_bounds(body);
    let (lo, hi) = (b.min.as_dvec3(), b.max.as_dvec3());
    if cut.offset <= lo.dot(axis) || cut.offset >= hi.dot(axis) {
        return Err("The cut misses this body.".into());
    }
    let reach = (hi - lo).length() + 10.0;
    let on = (lo + hi) / 2.0 * (DVec3::ONE - axis) + axis * cut.offset;
    // One big block covering everything above the cut.
    let block = Solid::cube(-DVec3::splat(reach), DVec3::splat(reach)).translate(on + axis * reach);
    let block = Placed { part: Arc::new(Part::solid(vec![block], None, &[])?), place: Placement::default() };
    let mut below = combine(Combine::Subtract, &[(body.clone(), false), (block.clone(), false)])?;
    let mut above = combine(Combine::Intersect, &[(body.clone(), false), (block, false)])?;
    if !cut.pegs {
        return Ok((vec![below, above], true));
    }

    let r = cut.peg_size / 2.0;
    if !(r > 0.0 && cut.clearance >= 0.0) {
        return Err("Pegs need a size above 0 mm.".into());
    }
    let spots = peg_spots(body, axis, on, r, reach)?;
    let place = |part| (Placed { part: Arc::new(part), place: Placement::default() }, false);
    for &spot in &spots {
        let rod = |r: f64, up: f64| -> Result<Part, String> {
            let rod = Solid::cylinder(r, axis * (up + r)).translate(spot - axis * r);
            Part::solid(vec![rod], None, &[])
        };
        let color = |p: &Part| p.vertices.first().map_or(0, |v| color::nearest(v.color));
        let mut peg = rod(r, r * 2.0)?;
        if let Geom::Solid(s) = peg.geom {
            peg = Part::solid(s.into_inner().unwrap(), Some(color(&below)), &[])?;
        }
        below = combine(Combine::Group, &[place(below), place(peg)])?;
        above = combine(Combine::Subtract, &[place(above), place(rod(r + cut.clearance, r * 2.0 + cut.clearance)?)])?;
    }
    Ok((vec![below, above], !spots.is_empty()))
}

/// Up to two places on the cut with material all around, as far apart as possible.
fn peg_spots(body: &Placed, axis: DVec3, on: DVec3, r: f64, reach: f64) -> Result<Vec<DVec3>, String> {
    let shell = SculptMesh::new(world_trimesh(body)?);
    let solid_at = |p: DVec3| {
        // Leaving through a surface means we started inside it.
        let dir = Vec3::new(0.5377, 0.6123, 0.5794).normalize();
        shell.raycast(p.as_vec3(), dir).is_some_and(|h| {
            let t = shell.raycast(h.point - dir * 1e-3, dir).unwrap_or(h);
            t.normal.dot(dir) > 0.0
        })
    };
    let (u, v) = axis.any_orthonormal_pair();
    let around = |spot: DVec3| {
        (0..8).all(|i| {
            let (s, c) = (i as f64 / 8.0 * std::f64::consts::TAU).sin_cos();
            let side = spot + (u * c + v * s) * r * 1.8;
            solid_at(side + axis * r * 2.6) && solid_at(side - axis * r * 1.2)
        })
    };
    const N: i32 = 12;
    let step = reach / 2.0 / N as f64;
    let mut good = Vec::new();
    for i in -N..=N {
        for j in -N..=N {
            let spot = on + (u * i as f64 + v * j as f64) * step;
            if around(spot) {
                good.push(spot);
            }
        }
    }
    let mut best: Vec<DVec3> = good.iter().copied().min_by(|a, b| a.distance(on).total_cmp(&b.distance(on))).into_iter().collect();
    let mut gap = r * 5.0;
    for (i, a) in good.iter().enumerate() {
        for b in &good[i + 1..] {
            if a.distance(*b) > gap {
                gap = a.distance(*b);
                best = vec![*a, *b];
            }
        }
    }
    Ok(best)
}
