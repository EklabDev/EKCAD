//! Building with blocks. Every block sits in a cube of the same size: whole,
//! as three quarters, half or a quarter of it, or with slanted and rounded
//! sides. Each can be turned in 24 ways. Two blocks may share a cube as long
//! as they do not run into each other, like the two halves of a slope.

use crate::color;
use crate::geom::{Part, from_manifold, to_manifold};
use crate::mesh::{TriMesh, ray_triangle};
use glam::{DMat3, DVec3, IVec3, Vec3};
use manifold3d::Manifold;
use rayon::prelude::*;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashMap;
use std::sync::LazyLock;

/// More than this would be too slow to work with.
pub const MOST: usize = 10_000;
/// How far from the middle, in blocks.
pub const FAR: i32 = 500;
/// The smallest and largest side of a block, in millimetres.
pub const SIDES: [f64; 2] = [1.0, 200.0];
/// Straight pieces of a quarter of a circle.
const ROUND: usize = 16;
/// Points along each side of the cube at which it is known what is inside.
const GRID: usize = 16;
/// How far inside the shape such a point has to be.
const SLACK: f64 = 0.02;

/// Key, name and group. Slanted sides are full where y is 0, corners where x is 0 too.
pub const SHAPES: [(&str, &str, &str); 32] = [
    ("cube", "Cube", "Straight"),
    ("threequarter", "Three quarters", "Straight"),
    ("half", "Half", "Straight"),
    ("quarter", "Quarter", "Straight"),
    ("plate", "Thin plate", "Straight"),
    ("beam", "Half beam", "Straight"),
    ("small", "Small cube", "Straight"),
    ("strut", "Strut", "Straight"),
    ("step", "Step", "Straight"),
    ("slope", "Slope", "Slanted"),
    ("corner", "Corner", "Slanted"),
    ("inner", "Inner corner", "Slanted"),
    ("hip", "Hip corner", "Slanted"),
    ("valley", "Valley corner", "Slanted"),
    ("smallslope", "Small slope", "Slanted"),
    ("bevel", "Bevelled cube", "Slanted"),
    ("pyramid", "Pyramid", "Slanted"),
    ("lowslope", "Low slope", "Long slopes"),
    ("highslope", "High slope", "Long slopes"),
    ("lowhip", "Low hip", "Long slopes"),
    ("highhip", "High hip", "Long slopes"),
    ("lowvalley", "Low valley", "Long slopes"),
    ("highvalley", "High valley", "Long slopes"),
    ("roundedge", "Round edge", "Round"),
    ("roundcorner", "Round corner", "Round"),
    ("roundvalley", "Round valley", "Round"),
    ("cove", "Hollow edge", "Round"),
    ("covecorner", "Hollow corner", "Round"),
    ("coveinner", "Hollow inner corner", "Round"),
    ("cylinder", "Cylinder", "Round"),
    ("dome", "Dome", "Round"),
    ("cone", "Cone", "Round"),
];

/// One of the shapes. In a file it goes by its key, so that the list may change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Form(u8);
impl Form {
    pub fn named(key: &str) -> Option<Self> {
        SHAPES.iter().position(|s| s.0 == key).map(|i| Self(i as u8))
    }
    pub fn all() -> impl Iterator<Item = Self> {
        (0..SHAPES.len() as u8).map(Self)
    }
    pub fn key(self) -> &'static str {
        SHAPES[self.0 as usize].0
    }
    pub fn name(self) -> &'static str {
        SHAPES[self.0 as usize].1
    }
}
impl Serialize for Form {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.key())
    }
}
impl<'de> Deserialize<'de> for Form {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let key = String::deserialize(d)?;
        Self::named(&key).ok_or_else(|| serde::de::Error::custom(format!("There is no block \"{key}\".")))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub at: [i32; 3],
    pub form: Form,
    /// One of the 24 ways to turn a cube.
    pub turn: u8,
    pub color: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Blocks {
    pub name: String,
    /// The side of a whole block, in millimetres.
    pub size: f64,
    pub list: Vec<Block>,
}
impl Default for Blocks {
    fn default() -> Self {
        Self { name: "Blocks".into(), size: 10.0, list: vec![] }
    }
}

// ---- The shapes ----

/// Below 0 inside of the shape, as long as the point is in the cube.
fn depth(form: Form, p: DVec3) -> f64 {
    let (x, y, z) = (p.x, p.y, p.z);
    let (most, least) = (x.max(y), x.min(y));
    let (u, v, w) = (1.0 - x, 1.0 - y, 1.0 - z);
    let middle = (x - 0.5).hypot(y - 0.5);
    match form.key() {
        "cube" => -1.0,
        "threequarter" => z - 0.75,
        "half" => z - 0.5,
        "quarter" => z - 0.25,
        "plate" => z - 0.125,
        "beam" => y.max(z) - 0.5,
        "small" => x.max(y).max(z) - 0.5,
        "strut" => (x - 0.5).abs().max((y - 0.5).abs()) - 0.25,
        "step" => y.min(z) - 0.5,
        "slope" => y + z - 1.0,
        "corner" => x + y + z - 1.0,
        "inner" => x + y + z - 2.0,
        "hip" => z + most - 1.0,
        "valley" => z + least - 1.0,
        "smallslope" => y + z - 0.5,
        "bevel" => y + z - 1.5,
        "pyramid" => (2.0 * x - 1.0).abs().max((2.0 * y - 1.0).abs()) - w,
        "lowslope" => z - v / 2.0,
        "highslope" => z - 1.0 + y / 2.0,
        "lowhip" => z - (1.0 - most) / 2.0,
        "highhip" => z - 1.0 + most / 2.0,
        "lowvalley" => z - (1.0 - least) / 2.0,
        "highvalley" => z - 1.0 + least / 2.0,
        "roundedge" => y.hypot(z) - 1.0,
        "roundcorner" => p.length() - 1.0,
        "roundvalley" => z.hypot(least) - 1.0,
        "cove" => 1.0 - v.hypot(w),
        "covecorner" => 1.0 - u.min(v).hypot(w),
        "coveinner" => 1.0 - DVec3::new(u, v, w).length(),
        "cylinder" => middle - 0.5,
        "dome" => middle.hypot(z) - 0.5,
        _ => middle - w / 2.0,
    }
}

/// Points on a quarter of a circle, the same whichever end one counts from.
fn arc() -> Vec<[f64; 2]> {
    let c = |i: usize| match i {
        0 => 1.0,
        ROUND => 0.0,
        _ => (std::f64::consts::FRAC_PI_2 * i as f64 / ROUND as f64).cos(),
    };
    (0..=ROUND).map(|i| [c(i), c(ROUND - i)]).collect()
}

fn hull(points: impl IntoIterator<Item = [f64; 3]>) -> Manifold {
    Manifold::hull_pts(&points.into_iter().collect::<Vec<_>>())
}
fn cuboid(a: [f64; 3], b: [f64; 3]) -> Manifold {
    hull((0..8).map(|i| std::array::from_fn(|k| if i >> k & 1 == 0 { a[k] } else { b[k] })))
}
/// Along x, with this outline of y and z.
fn along(outline: &[[f64; 2]]) -> Manifold {
    hull([0.0, 1.0].into_iter().flat_map(|x| outline.iter().map(move |p| [x, p[0], p[1]])))
}
fn solid(form: Form) -> Manifold {
    let quarter = || arc().into_iter().chain([[0.0, 0.0]]).collect::<Vec<_>>();
    let one = [1.0; 3];
    let zero = [0.0; 3];
    // A roof over the square, low at y = 1, and its twin that is low at x = 1.
    let roof = |low: f64, high: f64| (
        hull([[0.0, 0.0, high], [1.0, 0.0, high], [0.0, 1.0, low], [1.0, 1.0, low], zero, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0]]),
        hull([[0.0, 0.0, high], [0.0, 1.0, high], [1.0, 0.0, low], [1.0, 1.0, low], zero, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0]]),
    );
    let both = |m: (Manifold, Manifold)| m.0.intersection(&m.1);
    let either = |m: (Manifold, Manifold)| m.0.union(&m.1);
    let bars = || {
        let round = |x: bool| hull([0.0, 1.0].into_iter().flat_map(|t| quarter().into_iter().map(move |p| if x { [t, p[0], p[1]] } else { [p[0], t, p[1]] })));
        (round(true), round(false))
    };
    let turned = |form: Form| -> Manifold {
        // A hollow is what is left of the cube without its rounded twin.
        let m = solid(form);
        let m = if form.key() == "roundedge" {
            // Half a turn about the middle, along x.
            m.transform(&[1.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, -1.0, 0.0, 1.0, 1.0])
        } else {
            // From one corner of the cube to the opposite one. x and y may be exchanged.
            m.transform(&[0.0, -1.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, -1.0, 1.0, 1.0, 1.0])
        };
        cuboid(zero, one).difference(&m)
    };
    let ball = |c: [f64; 3], r: f64, turns: usize| {
        let a = arc();
        hull(a.iter().flat_map(|up| (0..turns * ROUND).map(|i| {
            let [x, y] = a[i % ROUND];
            let [x, y] = [[x, y], [-y, x], [-x, -y], [y, -x]][i / ROUND];
            [c[0] + r * up[0] * x, c[1] + r * up[0] * y, c[2] + r * up[1]]
        }).chain((turns == 1).then(|| [c[0], c[1] + r * up[0], c[2] + r * up[1]])).collect::<Vec<_>>()).chain([c]))
    };
    let ring = |r: f64, z: f64| {
        let a = arc();
        (0..4 * ROUND).map(|i| {
            let [x, y] = a[i % ROUND];
            let [x, y] = [[x, y], [-y, x], [-x, -y], [y, -x]][i / ROUND];
            [0.5 + r * x, 0.5 + r * y, z]
        }).collect::<Vec<_>>()
    };
    match form.key() {
        "cube" => cuboid(zero, one),
        "threequarter" => cuboid(zero, [1.0, 1.0, 0.75]),
        "half" => cuboid(zero, [1.0, 1.0, 0.5]),
        "quarter" => cuboid(zero, [1.0, 1.0, 0.25]),
        "plate" => cuboid(zero, [1.0, 1.0, 0.125]),
        "beam" => cuboid(zero, [1.0, 0.5, 0.5]),
        "small" => cuboid(zero, [0.5; 3]),
        "strut" => cuboid([0.25, 0.25, 0.0], [0.75, 0.75, 1.0]),
        "step" => cuboid(zero, [1.0, 1.0, 0.5]).union(&cuboid(zero, [1.0, 0.5, 1.0])),
        "slope" => along(&[[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        "corner" => hull([zero, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]),
        "inner" => hull([zero, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 1.0, 0.0], [1.0, 0.0, 1.0], [0.0, 1.0, 1.0]]),
        "hip" => hull([zero, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0], [0.0, 0.0, 1.0]]),
        "valley" => either(roof(0.0, 1.0)),
        "smallslope" => along(&[[0.0, 0.0], [0.5, 0.0], [0.0, 0.5]]),
        "bevel" => along(&[[0.0, 0.0], [1.0, 0.0], [1.0, 0.5], [0.5, 1.0], [0.0, 1.0]]),
        "pyramid" => hull([zero, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0], [0.5, 0.5, 1.0]]),
        "lowslope" => along(&[[0.0, 0.0], [1.0, 0.0], [0.0, 0.5]]),
        "highslope" => along(&[[0.0, 0.0], [1.0, 0.0], [1.0, 0.5], [0.0, 1.0]]),
        "lowhip" => both(roof(0.0, 0.5)),
        "highhip" => both(roof(0.5, 1.0)),
        "lowvalley" => either(roof(0.0, 0.5)),
        "highvalley" => either(roof(0.5, 1.0)),
        "roundedge" => along(&quarter()),
        "roundcorner" => ball(zero, 1.0, 1),
        "roundvalley" => either(bars()),
        "cove" => turned(Form::named("roundedge").unwrap()),
        "covecorner" => turned(Form::named("roundvalley").unwrap()),
        "coveinner" => turned(Form::named("roundcorner").unwrap()),
        "cylinder" => hull(ring(0.5, 0.0).into_iter().chain(ring(0.5, 1.0))),
        "dome" => ball([0.5, 0.5, 0.0], 0.5, 4),
        _ => hull(ring(0.5, 0.0).into_iter().chain([[0.5, 0.5, 1.0]])),
    }
}

/// Triangles of a shape in a cube with sides of 1.
pub struct Mould {
    pub points: Vec<DVec3>,
    pub tris: Vec<[u32; 3]>,
}
static MOULDS: LazyLock<Vec<Mould>> = LazyLock::new(|| {
    Form::all().collect::<Vec<_>>().into_par_iter().map(|f| {
        let (values, width, tris) = solid(f).to_mesh_f64();
        // Rounded a little, so that turning them is exact and neighbors meet without gaps.
        let near = |v: f64| (v * 16_777_216.0).round() / 16_777_216.0;
        Mould { points: values.chunks(width).map(|v| DVec3::new(near(v[0]), near(v[1]), near(v[2]))).collect(), tris: tris.chunks(3).map(|t| [t[0] as u32, t[1] as u32, t[2] as u32]).collect() }
    }).collect()
});
pub fn mould(form: Form) -> &'static Mould {
    &MOULDS[form.0 as usize]
}

// ---- Turning them ----

pub const TURNS: u8 = 24;
/// The first four turn about z.
static WAYS: LazyLock<Vec<DMat3>> = LazyLock::new(|| {
    let quarter = [
        DMat3::from_cols(DVec3::Y, DVec3::NEG_X, DVec3::Z),
        DMat3::from_cols(DVec3::X, DVec3::Z, DVec3::NEG_Y),
    ];
    let mut all = vec![];
    for tip in [DMat3::IDENTITY, quarter[1], quarter[0] * quarter[1], quarter[0] * quarter[0] * quarter[1], quarter[0] * quarter[0] * quarter[0] * quarter[1], quarter[1] * quarter[1]] {
        let mut spin = DMat3::IDENTITY;
        for _ in 0..4 {
            all.push(tip * spin);
            spin = quarter[0] * spin;
        }
    }
    all
});
pub fn way(turn: u8) -> DMat3 {
    WAYS[(turn % TURNS) as usize]
}
fn turn_of(m: DMat3) -> u8 {
    WAYS.iter().position(|w| w.abs_diff_eq(m, 0.1)).expect("a turn by quarters") as u8
}
/// First one, then the other.
pub fn after(first: u8, then: u8) -> u8 {
    turn_of(way(then) * way(first))
}
/// Quarter turns about the axis that this direction is closest to.
pub fn about(dir: DVec3, quarters: i32) -> u8 {
    let d = DVec3::from(nearest(dir));
    turn_of(DMat3::from_axis_angle(d, std::f64::consts::FRAC_PI_2 * quarters.rem_euclid(4) as f64))
}
/// Turns so that what was up points this way.
pub fn upright(dir: DVec3) -> u8 {
    let d = DVec3::from(nearest(dir));
    // The back of a block on a wall stays up, so that slopes there look the same as on the floor.
    let side = if d.z.abs() > 0.5 { DVec3::X * d.z } else { DVec3::Z.cross(d) };
    turn_of(DMat3::from_cols(side, d.cross(side), d))
}
/// The closest of the six directions along the axes.
pub fn nearest(dir: DVec3) -> [f64; 3] {
    let a = dir.abs();
    let k = if a.z >= a.x - 1e-9 && a.z >= a.y - 1e-9 { 2 } else if a.x >= a.y { 0 } else { 1 };
    let mut out = [0.0; 3];
    out[k] = if dir[k] < 0.0 { -1.0 } else { 1.0 };
    out
}

// ---- What is where ----

/// One bit for every point inside.
type Filled = [[u16; GRID]; GRID];
struct Known {
    filled: Filled,
    /// The same on the six sides: low and high x, y and z.
    sides: [[u16; GRID]; 6],
    /// The first way that looks the same.
    same: u8,
    /// How it looks in a mirror that is upright to x, y or z.
    mirrored: [u8; 3],
}

const HALF: DVec3 = DVec3::splat(0.5);
fn filled(form: Form, back: DMat3) -> Filled {
    let at = |i: usize| (i as f64 + 0.5) / GRID as f64 - 0.5;
    std::array::from_fn(|z| std::array::from_fn(|y| (0..GRID).fold(0, |b, x| b | ((depth(form, back * DVec3::new(at(x), at(y), at(z)) + HALF) < -SLACK) as u16) << x)))
}

static KNOWN: LazyLock<Vec<Known>> = LazyLock::new(|| {
    let at = |i: usize| (i as f64 + 0.5) / GRID as f64 - 0.5;
    Form::all().collect::<Vec<_>>().into_par_iter().flat_map(|form| {
        let all: Vec<Filled> = (0..TURNS).map(|t| filled(form, way(t).transpose())).collect();
        (0..TURNS).map(|t| {
            let back = way(t).transpose();
            let sides = std::array::from_fn(|s| std::array::from_fn(|v| (0..GRID).fold(0, |b, u| {
                let mut p = DVec3::ZERO;
                let k = s / 2;
                p[k] = if s % 2 == 0 { -0.5 } else { 0.5 };
                (p[(k + 1) % 3], p[(k + 2) % 3]) = (at(u), at(v));
                b | ((depth(form, back * p + HALF) < -SLACK) as u16) << u
            })));
            let find = |f: &Filled| all.iter().position(|a| a == f);
            let mirrored = std::array::from_fn(|k| {
                let mut m = DVec3::ONE;
                m[k] = -1.0;
                find(&filled(form, back * DMat3::from_diagonal(m))).expect("every block looks like itself in a mirror") as u8
            });
            Known { filled: all[t as usize], sides, same: find(&all[t as usize]).unwrap() as u8, mirrored }
        }).collect::<Vec<_>>()
    }).collect()
});
fn known(b: &Block) -> &'static Known {
    &KNOWN[b.form.0 as usize * TURNS as usize + (b.turn % TURNS) as usize]
}

impl Block {
    /// The same block with the first of the turns that look alike.
    pub fn tidy(self) -> Self {
        Self { turn: known(&self).same, ..self }
    }
    fn overlaps(&self, o: &Block) -> bool {
        let (a, b) = (&known(self).filled, &known(o).filled);
        self.at == o.at && a.iter().zip(b).any(|(a, b)| a.iter().zip(b).any(|(a, b)| a & b != 0))
    }
    /// They share a piece of a side, and not just an edge.
    fn touches(&self, o: &Block) -> bool {
        let by = IVec3::from(o.at) - IVec3::from(self.at);
        let (a, b) = (known(self), known(o));
        if by == IVec3::ZERO {
            // Points right on a slanted side count for neither, so there may be one in between.
            let near = |x: &Filled, y: &Filled| (0..GRID).any(|k| (0..GRID).any(|j| {
                let v = y[k][j];
                let wide = v << 1 | v >> 1 | v << 2 | v >> 2;
                let up = |k: usize, j: usize| y.get(k).and_then(|r| r.get(j)).copied().unwrap_or(0);
                let rest = up(k + 1, j) | up(k + 2, j) | up(k, j + 1) | up(k, j + 2);
                x[k][j] & (wide | rest) != 0
            }));
            return near(&a.filled, &b.filled) || near(&b.filled, &a.filled);
        }
        if by.abs().element_sum() != 1 {
            return false;
        }
        let k = (0..3).find(|k| by[*k] != 0).unwrap();
        let (mine, other) = if by[k] > 0 { (k * 2 + 1, k * 2) } else { (k * 2, k * 2 + 1) };
        a.sides[mine].iter().zip(&b.sides[other]).any(|(a, b)| a & b != 0)
    }
    /// How it looks in a mirror. The mirror is at `twice` / 2, so it can go through the middle of a block.
    pub fn mirrored(&self, axis: usize, twice: i32) -> Self {
        let mut new = Self { turn: known(self).mirrored[axis], ..*self };
        new.at[axis] = twice - 1 - self.at[axis];
        new
    }
    /// From the shape in its own cube to where it is.
    fn point(&self, p: DVec3) -> DVec3 {
        way(self.turn) * (p - HALF) + HALF + IVec3::from(self.at).as_dvec3()
    }
}

/// A list of blocks, by the cube they are in.
pub struct Yard<'a> {
    list: &'a [Block],
    at: HashMap<[i32; 3], Vec<usize>>,
}
impl<'a> Yard<'a> {
    pub fn new(list: &'a [Block]) -> Self {
        let mut at: HashMap<_, Vec<usize>> = HashMap::with_capacity(list.len());
        list.iter().enumerate().for_each(|(i, b)| at.entry(b.at).or_default().push(i));
        Self { list, at }
    }
    pub fn fits(&self, b: &Block) -> bool {
        b.at.iter().all(|v| v.abs() <= FAR) && self.at.get(&b.at).is_none_or(|l| l.iter().all(|i| !self.list[*i].overlaps(b)))
    }
    /// What is against this block.
    pub fn against(&self, b: &Block) -> impl Iterator<Item = usize> {
        let cubes = [IVec3::ZERO, IVec3::X, IVec3::Y, IVec3::Z, IVec3::NEG_X, IVec3::NEG_Y, IVec3::NEG_Z].map(|d| (IVec3::from(b.at) + d).to_array());
        cubes.into_iter().filter_map(|c| self.at.get(&c)).flatten().copied().filter(|i| self.list[*i] != *b && self.list[*i].touches(b)).collect::<Vec<_>>().into_iter()
    }
    /// How many pieces fall apart.
    pub fn pieces(&self) -> usize {
        let mut seen = vec![false; self.list.len()];
        let mut count = 0;
        for start in 0..self.list.len() {
            if seen[start] {
                continue;
            }
            (count, seen[start]) = (count + 1, true);
            let mut next = vec![start];
            while let Some(i) = next.pop() {
                for j in self.against(&self.list[i]) {
                    if !std::mem::replace(&mut seen[j], true) {
                        next.push(j);
                    }
                }
            }
        }
        count
    }
}

/// The first block on a ray: which one, how far, and the direction of its side.
/// All of it in cubes, not in millimetres.
pub fn hit(list: &[Block], from: DVec3, dir: DVec3) -> Option<(usize, f64, DVec3)> {
    let mut best: Option<(usize, f64, DVec3)> = None;
    for (i, b) in list.iter().enumerate() {
        let low = IVec3::from(b.at).as_dvec3();
        let (a, c) = ((low - from) / dir, (low + 1.0 - from) / dir);
        let (near, far) = (a.min(c).max_element(), a.max(c).min_element());
        if near > far + 1e-9 || far < 0.0 || best.is_some_and(|x| x.1 < near) {
            continue;
        }
        // Close to the block, so that small numbers are enough.
        let start = near.max(0.0);
        let back = way(b.turn).transpose();
        let (o, d) = ((back * (from + dir * start - low - HALF) + HALF).as_vec3(), (back * dir).as_vec3());
        let m = mould(b.form);
        for t in &m.tris {
            let [p, q, r] = t.map(|i| m.points[i as usize].as_vec3());
            let normal = (q - p).cross(r - p);
            if normal.dot(d) < 0.0 && let Some((far, ..)) = ray_triangle(o - d, d, p, q, r) {
                let far = start + far as f64 - 1.0;
                if far > -1e-6 && best.is_none_or(|x| far < x.1) {
                    best = Some((i, far, (way(b.turn) * normal.as_dvec3()).normalize()));
                }
            }
        }
    }
    best
}

static EDGES: LazyLock<Vec<Vec<[DVec3; 2]>>> = LazyLock::new(|| {
    Form::all().map(|f| {
        let m = mould(f);
        let mut sides: HashMap<[u32; 2], Vec<DVec3>> = HashMap::new();
        for t in &m.tris {
            let [a, b, c] = t.map(|i| m.points[i as usize]);
            let n = (b - a).cross(c - a).normalize_or_zero();
            for k in 0..3 {
                let (i, j) = (t[k], t[(k + 1) % 3]);
                sides.entry([i.min(j), i.max(j)]).or_default().push(n);
            }
        }
        let mut all: Vec<_> = sides.into_iter().filter(|(_, n)| n.len() == 2 && n[0].dot(n[1]) < 0.95).map(|(e, _)| e).collect();
        all.sort();
        all.into_iter().map(|e| e.map(|i| m.points[i as usize])).collect()
    }).collect()
});
/// The sharp edges of a block, with sides of 1.
pub fn edges(b: &Block) -> impl Iterator<Item = [DVec3; 2]> {
    EDGES[b.form.0 as usize].iter().map(|e| e.map(|p| b.point(p)))
}

/// Triangles of some blocks, with sides of 1, for showing them before they are made.
pub fn preview(list: &[Block]) -> TriMesh {
    let mut m = TriMesh::default();
    for b in list {
        let (from, shape) = (m.positions.len() as u32, mould(b.form));
        m.positions.extend(shape.points.iter().map(|p| b.point(*p).as_vec3()));
        m.colors.extend(shape.points.iter().map(|_| color::rgba(b.color)));
        m.tris.extend(shape.tris.iter().map(|t| t.map(|i| i + from)));
    }
    m.rest = m.positions.clone();
    m
}

// ---- The model ----

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Facts {
    pub count: usize,
    pub pieces: usize,
    /// How many blocks it is wide, deep and high.
    pub size: [i32; 3],
}
pub fn facts(list: &[Block]) -> Facts {
    let size = std::array::from_fn(|k| {
        let along = || list.iter().map(|b| b.at[k]);
        along().max().zip(along().min()).map_or(0, |(a, b)| a - b + 1)
    });
    Facts { count: list.len(), pieces: Yard::new(list).pieces(), size }
}

/// Whole cubes of one color next to each other are one box, which is much less to join.
fn boxes(list: &[Block]) -> (Vec<([i32; 3], [i32; 3], u8)>, Vec<Block>) {
    let cube = Form::named("cube").unwrap();
    let (whole, rest): (Vec<Block>, Vec<Block>) = list.iter().partition(|b| b.form == cube);
    let mut all: Vec<([i32; 3], [i32; 3], u8)> = whole.iter().map(|b| (b.at, b.at.map(|v| v + 1), b.color)).collect();
    for k in 0..3 {
        let [u, v] = [(k + 1) % 3, (k + 2) % 3];
        all.sort_by_key(|(a, b, c)| (*c, a[u], a[v], b[u], b[v], a[k]));
        let mut out: Vec<([i32; 3], [i32; 3], u8)> = vec![];
        for x in all {
            match out.last_mut() {
                Some(l) if l.2 == x.2 && l.0[u] == x.0[u] && l.0[v] == x.0[v] && l.1[u] == x.1[u] && l.1[v] == x.1[v] && l.1[k] == x.0[k] => l.1[k] = x.1[k],
                _ => out.push(x),
            }
        }
        all = out;
    }
    (all, rest)
}

pub fn build(blocks: &Blocks) -> Result<(Part, Option<String>), String> {
    if blocks.list.is_empty() {
        return Err("There are no blocks yet.".into());
    }
    if !(SIDES[0]..=SIDES[1]).contains(&blocks.size) {
        return Err(format!("Blocks can be {} to {} mm large.", SIDES[0], SIDES[1]));
    }
    if blocks.list.len() > MOST {
        return Err(format!("There can be at most {MOST} blocks."));
    }
    let (whole, rest) = boxes(&blocks.list);
    let scale = |p: DVec3| (p * blocks.size).as_vec3();
    let cube = Form::named("cube").unwrap();
    let made = whole.iter().map(|(a, b, c)| {
        let (low, size) = (IVec3::from(*a).as_dvec3(), (IVec3::from(*b) - IVec3::from(*a)).as_dvec3());
        let m = mould(cube);
        (a, TriMesh::new(m.points.iter().map(|p| scale(low + *p * size)).collect(), m.tris.clone(), color::rgba(*c)))
    }).chain(rest.iter().map(|b| {
        let m = mould(b.form);
        (&b.at, TriMesh::new(m.points.iter().map(|p| scale(b.point(*p))).collect(), m.tris.clone(), color::rgba(b.color)))
    }));
    // What is close together is joined first, all over the model at the same time.
    let mut groups: HashMap<[i32; 3], Vec<TriMesh>> = HashMap::new();
    made.for_each(|(at, m)| groups.entry(at.map(|v| v.div_euclid(6))).or_default().push(m));
    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_by_key(|g| g.0);
    let joined = groups.par_iter().map(|(_, list)| {
        let list = list.iter().map(to_manifold).collect::<Result<Vec<_>, _>>()?;
        let one = Manifold::batch_union(&list);
        // This makes it do the work here, and not all at once in the end.
        let _ = one.num_tri();
        Ok(one)
    }).collect::<Result<Vec<_>, String>>()?;
    let part = Part::smooth(from_manifold(&Manifold::batch_union(&joined))?)?;
    let pieces = Yard::new(&blocks.list).pieces();
    let note = (pieces > 1).then(|| format!("These are {pieces} separate pieces. Blocks only hold together where their sides touch."));
    Ok((part, note))
}

// ---- Pictures for the interface ----

/// Every shape as flat pieces with their light, from the back to the front, in a square from 0 to 1.
pub fn pictures() -> Vec<(&'static str, &'static str, &'static str, Vec<(Vec<[f32; 2]>, f32)>)> {
    let eye = DVec3::new(0.62, 1.0, 0.72).normalize();
    let right = DVec3::Z.cross(eye).normalize();
    let up = eye.cross(right);
    let sun = DVec3::new(0.95, 0.55, 1.3).normalize();
    Form::all().map(|f| {
        let m = mould(f);
        let mut list: Vec<_> = m.tris.iter().filter_map(|t| {
            let p = t.map(|i| m.points[i as usize] - HALF);
            let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
            let flat = p.map(|p| [(0.5 + p.dot(right) * 0.58) as f32, (0.5 - p.dot(up) * 0.58) as f32]);
            (n.dot(eye) > 1e-3).then(|| ((p[0] + p[1] + p[2]).dot(eye), flat.to_vec(), (0.35 + 0.65 * n.dot(sun).max(0.0)) as f32))
        }).collect();
        list.sort_by(|a, b| a.0.total_cmp(&b.0));
        (f.key(), f.name(), SHAPES[f.0 as usize].2, list.into_iter().map(|(_, p, l)| (p, l)).collect())
    }).collect()
}

/// Its triangles as the view wants them: every corner on its own.
pub fn corners(m: &TriMesh) -> Vec<(Vec3, Vec3, crate::mesh::Rgba)> {
    m.tris.iter().flat_map(|t| {
        let [a, b, c] = t.map(|i| m.positions[i as usize]);
        let n = (b - a).cross(c - a).normalize_or(Vec3::Z);
        t.map(|i| (m.positions[i as usize], n, m.colors[i as usize]))
    }).collect()
}
