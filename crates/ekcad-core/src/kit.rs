//! The few shapes that keycaps and their stems are made of. Each can be made as
//! a fine mesh, which is quick, or as an exact solid, which STEP files need.
//! What is built from them is described only once.

use crate::geom::{Part, from_manifold, to_kernel, to_manifold};
use crate::mesh::TriMesh;
use crate::parts::skin;
use crate::planar::{Loops, area, inside, triangles};
use cadrum::{Boolean, Edge, Solid};
use glam::{DAffine3, DVec2, DVec3};
use manifold3d::Manifold;

/// A closed outline of straight lines with round corners. Each corner is the
/// start, the middle and the end of its arc.
#[derive(Clone, Debug)]
pub struct Ring {
    pub corners: Vec<[DVec2; 3]>,
    pub frame: DAffine3,
}

/// The surface that fingers touch, as seen from the plane on top of a cap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bowl {
    Flat,
    /// Hollow from left to right.
    Across { radius: f64, depth: f64 },
    /// Hollow in every direction, wider along x or y by these factors.
    Round { radius: f64, depth: f64, wide: DVec2 },
    /// Higher in the middle, from front to back.
    Arched { radius: f64 },
}

impl Bowl {
    pub fn height(&self, p: DVec2) -> f64 {
        let up = |r: f64, d2: f64| (r * r - d2).max(0.0).sqrt();
        match *self {
            Bowl::Flat => 0.0,
            Bowl::Across { radius: r, depth } => r - depth - up(r, p.x * p.x),
            Bowl::Round { radius: r, depth, wide } => r - depth - up(r, (p / wide).length_squared()),
            Bowl::Arched { radius: r } => up(r, p.y * p.y) - r,
        }
    }
    /// How long a straight step along x and y may be to stay within 0.003 mm.
    fn steps(&self) -> DVec2 {
        let step = |r: f64| (8.0 * r * 0.003).sqrt();
        match *self {
            Bowl::Flat => DVec2::splat(f64::MAX),
            Bowl::Across { radius, .. } => DVec2::new(step(radius), f64::MAX),
            Bowl::Round { radius, wide, .. } => wide * step(radius),
            Bowl::Arched { radius } => DVec2::new(f64::MAX, step(radius)),
        }
    }
}

type Made<T> = Result<T, String>;

pub trait Body: Sized + Clone {
    /// Straight walls from one outline to the next.
    fn loft(rings: &[Ring], color: u8) -> Made<Self>;
    /// An area made thick along z of the frame.
    fn prism(loops: &Loops, frame: &DAffine3, z: [f64; 2], color: u8) -> Made<Self>;
    fn post(at: DVec2, radius: f64, z: [f64; 2], color: u8) -> Made<Self>;
    /// Everything above the surface, within this far from the middle.
    fn above(bowl: &Bowl, frame: &DAffine3, reach: DVec2, color: u8) -> Made<Self>;
    fn add(&self, other: &Self) -> Made<Self>;
    fn cut(&self, other: &Self) -> Made<Self>;
    fn both(&self, other: &Self) -> Made<Self>;
    /// The same shape in one color.
    fn tinted(self, color: u8) -> Self;
    fn is_empty(&self) -> bool;
    fn part(self) -> Made<Part>;
}

/// How far up "everything above" goes.
const SKY: f64 = 30.0;

pub fn block(from: DVec2, to: DVec2) -> Loops {
    vec![vec![from, DVec2::new(to.x, from.y), to, DVec2::new(from.x, to.y)]]
}

// ---- Fine meshes ----

#[derive(Clone)]
pub struct Fine(Manifold);

impl Fine {
    fn checked(m: Manifold) -> Made<Self> {
        m.status().map_err(|e| format!("These shapes could not be combined: {e}"))?;
        Ok(Self(m))
    }
}

impl Body for Fine {
    fn loft(rings: &[Ring], color: u8) -> Made<Self> {
        const STEPS: usize = 8;
        let flat = |r: &Ring| -> Vec<DVec2> {
            let corner = |[a, m, b]: &[DVec2; 3]| -> Vec<DVec2> {
                let size = a.distance(*b);
                if size < 1e-6 {
                    return vec![*a; STEPS + 1];
                }
                // The middle of the arc, from its height above the chord.
                let (half, rise) = (size / 2.0, m.distance((*a + *b) / 2.0));
                let radius = (half * half + rise * rise) / (2.0 * rise);
                let center = *m + ((*a + *b) / 2.0 - *m).normalize() * radius;
                let (from, by) = ((*a - center).to_angle(), (*a - center).angle_to(*b - center));
                (0..=STEPS).map(|i| center + DVec2::from_angle(from + by * i as f64 / STEPS as f64) * radius).collect()
            };
            r.corners.iter().flat_map(corner).collect()
        };
        let outlines: Vec<Vec<DVec2>> = rings.iter().map(flat).collect();
        let points: Vec<Vec<DVec3>> = rings.iter().zip(&outlines).map(|(r, l)| l.iter().map(|p| r.frame.transform_point3(p.extend(0.0))).collect()).collect();
        // Between rims that are not parallel a wall is slightly twisted.
        let mut fine = vec![points[0].clone()];
        for (i, pair) in points.windows(2).enumerate() {
            let parallel = rings[i].frame.matrix3.z_axis.dot(rings[i + 1].frame.matrix3.z_axis) > 1.0 - 1e-9;
            let steps = if parallel { 1 } else { 6 };
            fine.extend((1..=steps).map(|k| pair[0].iter().zip(&pair[1]).map(|(a, b)| a.lerp(*b, k as f64 / steps as f64)).collect()));
        }
        let points = fine;
        let [low, high] = [&outlines[0], &outlines[outlines.len() - 1]].map(|l| triangles(&vec![l.clone()]));
        Ok(Self(skin(&points, &[outlines[0].len()], &low, &high, color)?))
    }

    fn prism(loops: &Loops, frame: &DAffine3, z: [f64; 2], color: u8) -> Made<Self> {
        let at = |z: f64| -> Vec<DVec3> { loops.iter().flatten().map(|p| frame.transform_point3(p.extend(z))).collect() };
        let sizes: Vec<usize> = loops.iter().map(|l| l.len()).collect();
        let ends = triangles(loops);
        Ok(Self(skin(&z.map(at), &sizes, &ends, &ends, color)?))
    }

    fn post(at: DVec2, radius: f64, z: [f64; 2], color: u8) -> Made<Self> {
        let round = (0..64).map(|i| at + DVec2::from_angle(i as f64 * std::f64::consts::TAU / 64.0) * radius).collect();
        Self::prism(&vec![round], &DAffine3::IDENTITY, z, color)
    }

    fn above(bowl: &Bowl, frame: &DAffine3, reach: DVec2, color: u8) -> Made<Self> {
        let count = (reach * 2.0 / bowl.steps()).ceil().clamp(DVec2::ONE, DVec2::splat(160.0)).as_uvec2();
        let (nx, ny) = (count.x + 1, count.y + 1);
        let spot = |i: u32, j: u32| -reach + reach * 2.0 * DVec2::new(i as f64, j as f64) / count.as_dvec2();
        let all = || (0..ny).flat_map(|j| (0..nx).map(move |i| (i, j)));
        let low = all().map(|(i, j)| spot(i, j)).map(|p| p.extend(bowl.height(p)));
        let high = all().map(|(i, j)| spot(i, j).extend(SKY));
        let positions: Vec<_> = low.chain(high).map(|p| frame.transform_point3(p).as_vec3()).collect();
        let (mut tris, top) = (vec![], nx * ny);
        for (i, j) in (0..count.y).flat_map(|j| (0..count.x).map(move |i| (i, j))) {
            let [a, b, c, d] = [j * nx + i, j * nx + i + 1, (j + 1) * nx + i + 1, (j + 1) * nx + i];
            tris.extend([[a, c, b], [a, d, c], [a + top, b + top, c + top], [a + top, c + top, d + top]]);
        }
        // Around the edge, counterclockwise.
        let edge = (0..count.x).map(|i| i)
            .chain((0..count.y).map(|j| j * nx + count.x))
            .chain((1..nx).rev().map(|i| count.y * nx + i))
            .chain((1..ny).rev().map(|j| j * nx));
        let edge: Vec<u32> = edge.collect();
        for (k, a) in edge.iter().enumerate() {
            let b = edge[(k + 1) % edge.len()];
            tris.extend([[*a, b, b + top], [*a, b + top, a + top]]);
        }
        let colors = vec![crate::color::rgba(color); positions.len()];
        Ok(Self(to_manifold(&TriMesh { positions, tris, colors, ..Default::default() })?))
    }

    fn add(&self, o: &Self) -> Made<Self> {
        Self::checked(self.0.union(&o.0))
    }
    fn cut(&self, o: &Self) -> Made<Self> {
        Self::checked(self.0.difference(&o.0))
    }
    fn both(&self, o: &Self) -> Made<Self> {
        Self::checked(self.0.intersection(&o.0))
    }
    fn tinted(self, color: u8) -> Self {
        let c = crate::color::rgba(color);
        Self(self.0.set_properties(3, move |new, _, _| (0..3).for_each(|k| new[k] = c[k] as f64)))
    }
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    fn part(self) -> Made<Part> {
        Part::mesh(from_manifold(&self.0)?, None)
    }
}

// ---- Exact solids ----

#[derive(Clone)]
pub struct Exact(Vec<Solid>);

fn fail(e: cadrum::Error) -> String {
    format!("This shape could not be built as an exact solid: {e}")
}

impl Exact {
    fn new(solids: Vec<Solid>, color: u8) -> Self {
        let mut solids: Vec<Solid> = solids.into_iter().map(|s| s.clone()).collect();
        for s in &mut solids {
            let ids: Vec<u64> = s.iter_face().map(|f| f.id()).collect();
            s.colormap_mut().clear();
            s.colormap_mut().extend(ids.into_iter().map(|id| (id, to_kernel(color))));
        }
        Self(solids)
    }
    fn sum(&self) -> Option<Boolean<'_, Solid>> {
        self.0.iter().map(Boolean::from).reduce(|a, b| a + b)
    }
}

fn placed(s: Solid, frame: &DAffine3) -> Solid {
    let (_, rot, at) = frame.to_scale_rotation_translation();
    let (axis, angle) = rot.to_axis_angle();
    let s = if angle.abs() > 1e-12 { s.rotate(DVec3::ZERO, axis, angle) } else { s };
    s.translate(at)
}

impl Body for Exact {
    fn loft(rings: &[Ring], color: u8) -> Made<Self> {
        let wire = |r: &Ring| -> Result<Vec<Edge>, cadrum::Error> {
            let at = |p: DVec2| r.frame.transform_point3(p.extend(0.0));
            let mut out = vec![];
            for (i, [a, m, b]) in r.corners.iter().enumerate() {
                out.push(Edge::arc_3pts(at(*a), at(*m), at(*b))?);
                out.push(Edge::line(at(*b), at(r.corners[(i + 1) % r.corners.len()][0]))?);
            }
            Ok(out)
        };
        let wires = rings.iter().map(wire).collect::<Result<Vec<_>, _>>().map_err(fail)?;
        Ok(Self::new(vec![Solid::loft(wires.iter(), true).map_err(fail)?], color))
    }

    fn prism(loops: &Loops, frame: &DAffine3, z: [f64; 2], color: u8) -> Made<Self> {
        let mut out = vec![];
        for outer in loops.iter().filter(|l| area(l) > 0.0) {
            let own = vec![outer.clone()];
            // Holes belong to the smallest area around them.
            let holes = loops.iter().filter(|l| area(l) < 0.0 && inside(l[0], &own)).filter(|h| {
                !loops.iter().any(|o| area(o) > 0.0 && area(o) < area(outer) && inside(h[0], &vec![o.clone()]))
            });
            let mut edges = vec![];
            for l in std::iter::once(outer).chain(holes) {
                edges.extend(Edge::polygon(&l.iter().map(|p| p.extend(z[0])).collect::<Vec<_>>()).map_err(fail)?);
            }
            out.push(placed(Solid::extrude(&edges, DVec3::Z * (z[1] - z[0])).map_err(fail)?, frame));
        }
        Ok(Self::new(out, color))
    }

    fn post(at: DVec2, radius: f64, z: [f64; 2], color: u8) -> Made<Self> {
        Ok(Self::new(vec![Solid::cylinder(radius, DVec3::Z * (z[1] - z[0])).translate(at.extend(z[0]))], color))
    }

    fn above(bowl: &Bowl, frame: &DAffine3, reach: DVec2, color: u8) -> Made<Self> {
        let slab = |low: f64| Solid::cube((-reach).extend(low), reach.extend(SKY));
        let made = match *bowl {
            Bowl::Flat => slab(0.0),
            Bowl::Across { radius, depth } => {
                let long = reach.y * 2.0 + 20.0;
                Solid::cylinder(radius, DVec3::Y * long).translate(DVec3::new(0.0, -long / 2.0, radius - depth))
            }
            Bowl::Round { radius, depth, wide } => {
                let ball = Solid::sphere(radius);
                let ball = if wide.distance(DVec2::ONE) < 1e-9 { ball } else { ball.stretch(wide.extend(1.0))? };
                ball.translate(DVec3::Z * (radius - depth))
            }
            Bowl::Arched { radius } => {
                let long = reach.x * 2.0 + 20.0;
                let arch = Solid::cylinder(radius, DVec3::X * long).translate(DVec3::new(-long / 2.0, 0.0, -radius));
                (&slab(bowl.height(reach) - 1.0) - &arch).build().map_err(fail)?
            }
        };
        Ok(Self::new(vec![placed(made, frame)], color))
    }

    fn add(&self, o: &Self) -> Made<Self> {
        let all = self.sum().into_iter().chain(o.sum()).reduce(|a, b| a + b);
        all.map_or(Ok(Self(vec![])), |e| e.build_vec().map(Self).map_err(fail))
    }
    fn cut(&self, o: &Self) -> Made<Self> {
        let Some(own) = self.sum().filter(|_| !o.0.is_empty()) else { return Ok(self.clone()) };
        o.0.iter().fold(own, |e, s| e - s).build_vec().map(Self).map_err(fail)
    }
    fn both(&self, o: &Self) -> Made<Self> {
        match (self.sum(), o.sum()) {
            (Some(a), Some(b)) => (a * b).build_vec().map(Self).map_err(fail),
            _ => Ok(Self(vec![])),
        }
    }
    fn tinted(self, color: u8) -> Self {
        Self::new(self.0, color)
    }
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    fn part(self) -> Made<Part> {
        Part::solid(self.0, None, &[])
    }
}
