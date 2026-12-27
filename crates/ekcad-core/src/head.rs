//! Heads to wear. The outside is one closed skin around a middle point, shaped
//! by settings. The inside follows from the wearer's measurements and the wall.
//! Eyes, seam and hinge are cut last, so nothing that changes the skin can
//! reach them.
//!
//! x goes to the side, the face looks to -y, z goes up. The point 0, 0, 0 is
//! in the middle of the wearer's head, at the height of the eyes.

use crate::color::rgba;
use crate::geom::{from_manifold, to_manifold};
use crate::mesh::TriMesh;
use crate::parts::slab;
use crate::planar::Loops;
use glam::{DQuat, DVec2, DVec3, Vec3};
use manifold3d::Manifold;
use rayon::prelude::*;

mod work;
pub use work::{AIR, AIR_APART, Air, Closing, Cover, Opens, Place, Wig, air, lie};

/// How finely the skin is divided: squares along one edge of the cube it is made from.
const FINE: usize = 136;
/// How much finer it is at the nose than on average.
const CLOSE: f64 = 0.62;

/// A smooth line through points that never swings past them.
struct Line(Vec<[f64; 2]>, Vec<f64>);
impl Line {
    /// The points have rising first numbers.
    fn new(points: &[[f64; 2]]) -> Self {
        let n = points.len();
        let slope: Vec<f64> = points.windows(2).map(|p| (p[1][1] - p[0][1]) / (p[1][0] - p[0][0])).collect();
        let at = |i: usize| match i {
            0 => slope[0],
            i if i == n - 1 => slope[n - 2],
            i if slope[i - 1] * slope[i] <= 0.0 => 0.0,
            i => {
                let (a, b) = (points[i][0] - points[i - 1][0], points[i + 1][0] - points[i][0]);
                let (u, v) = (2.0 * b + a, b + 2.0 * a);
                (u + v) / (u / slope[i - 1] + v / slope[i])
            }
        };
        Self(points.to_vec(), (0..n).map(at).collect())
    }
    /// The same line with an even bend, so that light runs smoothly over what it
    /// makes. It evens out what is shorter than this share of its length.
    fn soft(self, share: f64) -> Self {
        const N: usize = 400;
        let (low, high) = (self.0[0][0], self.0[self.0.len() - 1][0]);
        let mut p: Vec<[f64; 2]> = (0..=N).map(|i| low + (high - low) * i as f64 / N as f64).map(|x| [x, self.at(x)]).collect();
        for _ in 0..(2.0 * (share * N as f64).powi(2)) as usize {
            let mut before = p[0][1];
            for i in 1..N {
                let old = p[i][1];
                p[i][1] = (before + 2.0 * old + p[i + 1][1]) / 4.0;
                before = old;
            }
        }
        Self::new(&p)
    }
    fn at(&self, x: f64) -> f64 {
        let (p, m) = (&self.0, &self.1);
        let x = x.clamp(p[0][0], p[p.len() - 1][0]);
        let i = p.partition_point(|q| q[0] <= x).clamp(1, p.len() - 1) - 1;
        let h = p[i + 1][0] - p[i][0];
        let t = (x - p[i][0]) / h;
        let (t2, t3) = (t * t, t * t * t);
        p[i][1] * (2.0 * t3 - 3.0 * t2 + 1.0) + p[i + 1][1] * (3.0 * t2 - 2.0 * t3) + h * (m[i] * (t3 - 2.0 * t2 + t) + m[i + 1] * (t3 - t2))
    }
}

/// The one who wears it, in mm.
#[derive(Clone, Debug)]
pub struct Wearer {
    pub around: f64,
    pub wide: f64,
    pub deep: f64,
    /// From the chin to the crown.
    pub tall: f64,
    pub pupils: f64,
    pub glasses: bool,
    /// The least room for padding. Forehead and mouth get as much more as the shape has.
    pub room: f64,
    /// Around the neck. The closed head has an opening for it.
    pub neck: f64,
}
impl Default for Wearer {
    fn default() -> Self {
        Self { around: 570.0, wide: 151.0, deep: 196.0, tall: 226.0, pupils: 63.0, glasses: false, room: 8.0, neck: 380.0 }
    }
}
impl Wearer {
    /// From the crown down to the eyes, as a share of the height.
    const EYES: f64 = 0.495;

    /// How square the head is seen from above, so that its circumference comes
    /// out right. Nothing if the three measurements cannot belong together.
    pub fn square(&self) -> Option<f64> {
        let around = |n: f64| {
            let at = |i: usize| {
                let (s, c) = (i as f64 / 400.0 * std::f64::consts::FRAC_PI_2).sin_cos();
                DVec2::new(self.wide / 2.0 * c.powf(2.0 / n), self.deep / 2.0 * s.powf(2.0 / n))
            };
            4.0 * (0..400).map(|i| at(i).distance(at(i + 1))).sum::<f64>()
        };
        let (mut low, mut high) = (1.7, 4.0);
        if !(around(low)..=around(high)).contains(&self.around) {
            return None;
        }
        for _ in 0..40 {
            let mid = (low + high) / 2.0;
            if around(mid) < self.around { low = mid } else { high = mid }
        }
        Some(low)
    }

    /// Places on the head that need room, with a name for each and what is
    /// needed there besides the padding.
    pub fn places(&self) -> Vec<(&'static str, DVec3, f64)> {
        let (w, d) = (self.wide / 2.0, self.deep / 2.0);
        let (crown, chin) = (self.tall * Self::EYES, -self.tall * (1.0 - Self::EYES));
        let n = self.square().unwrap_or(2.4);
        let mut list = vec![
            ("the crown", DVec3::new(0.0, 6.0, crown), 3.0),
            ("the chin", DVec3::new(0.0, -d + 12.0, chin), 0.0),
            // Air moves here, so nothing should touch it.
            ("the nose", DVec3::new(0.0, -d - 13.0, -0.17 * self.tall), 9.0 - self.room),
        ];
        // The widest part is a hand above the eyes.
        for i in 0..24 {
            let (s, c) = (i as f64 / 24.0 * std::f64::consts::TAU).sin_cos();
            let on = DVec3::new(w * c.signum() * c.abs().powf(2.0 / n), d * s.signum() * s.abs().powf(2.0 / n), 0.17 * self.tall);
            list.push((if s > 0.7 { "the back of the head" } else if s < -0.7 { "the forehead" } else { "the sides" }, on, 0.0));
        }
        for side in [-1.0, 1.0] {
            // They lie flat under a wig cap, and padding is not needed on top.
            list.push(("the ears", DVec3::new(side * (w + 7.0), 12.0, -0.07 * self.tall), 2.0 - self.room));
            list.push(("the jaw", DVec3::new(side * 0.36 * self.wide, -10.0, -0.32 * self.tall), 0.0));
            if self.glasses {
                list.push(("the glasses", DVec3::new(side * (w + 5.0), -10.0, 0.0), 2.0 - self.room));
                list.push(("the glasses", DVec3::new(side * self.pupils / 2.0, -d - 15.0, 0.0), 2.0 - self.room));
            }
        }
        list
    }
    /// How far a point is outside of the head, about: a round top on the widest ring, and
    /// narrower again below it. Below zero it is inside. How square it is takes long to find,
    /// so that is given.
    fn outside(&self, n: f64, p: DVec3) -> f64 {
        let ring = 0.17 * self.tall;
        let k = 1.0 - 0.25 * ((ring - p.z) / (0.5 * self.tall)).clamp(0.0, 1.0);
        let up = (p.z - ring).max(0.0);
        let around = ((p.x.abs() / (k * self.wide / 2.0)).powf(n) + (p.y.abs() / (k * self.deep / 2.0)).powf(n)).powf(2.0 / n);
        let v = (around + (up / (self.tall * Self::EYES - ring + 0.01 * self.tall)).powi(2)).sqrt();
        DVec3::new(p.x, p.y, up).length() * (1.0 - 1.0 / v.max(0.05))
    }
    /// The front of the right eye.
    fn eye(&self) -> DVec3 {
        DVec3::new(self.pupils / 2.0, -self.deep / 2.0 + 12.0, 0.0)
    }
}

/// What kind of head it is. It decides the shape of the eyes, the rest are settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Anime,
    /// Like a ball-jointed doll: closer to a real face.
    Doll,
    Furry,
}

/// What makes a face its own. 1 is as the style has it, and lengths, in mm, and angles
/// are what is added to that.
#[derive(Clone, Debug, PartialEq)]
pub struct Fine {
    /// How wide and tall the iris is, and how far it is moved outward and up.
    pub iris: DVec2,
    pub iris_at: DVec2,
    pub pupil: f64,
    pub shine: f64,
    /// How thick the lashes are, and how far their tip reaches out.
    pub lash: f64,
    pub wing: f64,
    pub brow_wide: f64,
    pub brow_thick: f64,
    pub brow_out: f64,
    pub brow_tilt: f64,
    /// How thick a mouth is that is only a line.
    pub line: f64,
    pub ear_up: f64,
    /// How far ears stand off, or how far those of an animal turn to the side.
    pub ear_out: f64,
    /// How far they lean back, or to the side.
    pub ear_lean: f64,
    pub ear_apart: f64,
}
impl Default for Fine {
    fn default() -> Self {
        Self {
            iris: DVec2::ONE, iris_at: DVec2::ZERO, pupil: 1.0, shine: 1.0, lash: 1.0, wing: 1.0,
            brow_wide: 1.0, brow_thick: 1.0, brow_out: 0.0, brow_tilt: 0.0, line: 1.0, ear_up: 0.0, ear_out: 0.0, ear_lean: 0.0, ear_apart: 1.0,
        }
    }
}

/// The sizes of a face, in mm.
#[derive(Clone, Debug)]
pub struct Face {
    pub style: Style,
    /// Half the width, and how far it reaches to the front and the back.
    pub half: f64,
    pub front: f64,
    pub back: f64,
    /// From the eyes up to the crown and down to the chin.
    pub crown: f64,
    pub chin: f64,
    /// 1 is the plain base. More is fuller, wider or longer.
    pub cheeks: f64,
    pub jaw: f64,
    pub point: f64,
    pub forehead: f64,
    /// Seen from the side: how far mouth and chin stand in front of the eyes, in mm.
    pub profile: f64,
    /// How far the nose stands out, where 1 is as the style has it (with a muzzle, that
    /// counts instead), half its width, and how much higher than usual its tip is.
    pub nose: f64,
    pub nose_wide: f64,
    pub nose_up: f64,
    /// How much the sides of the nose show.
    pub wings: f64,
    pub eye_apart: f64,
    pub eye_wide: f64,
    pub eye_tall: f64,
    pub eye_up: f64,
    pub eye_tilt: f64,
    /// How far the lids stand out around the eyes.
    pub lids: f64,
    pub mouth_wide: f64,
    pub mouth_at: f64,
    pub smile: f64,
    /// How full the lips are. At 0 the mouth is a line.
    pub lips: f64,
    /// From the middle of the eyes up to the brows.
    pub brow_up: f64,
    /// How far a muzzle stands out, where 1 is as the style has it, half its
    /// width, and how far its mouth is open.
    pub muzzle: f64,
    pub muzzle_wide: f64,
    pub mouth_open: f64,
    pub ears: f64,
    /// How far the face around the eyes turns to the front, from 0, where it follows
    /// the round of the head, to 1.
    pub eye_front: f64,
    /// The least depth from the skin to the eye pieces.
    pub eye_deep: f64,
    pub fine: Fine,
    /// The holes to see through: how wide, and from one to the next.
    pub hole: f64,
    pub hole_step: f64,
    pub wall: f64,
    /// Where the seam is at the height of the eyes. It leans, to pass behind the ears.
    pub seam: f64,
    /// How far around a neck may be that the closed head goes around.
    pub neck: f64,
    pub cover: Cover,
    pub opens: Opens,
    pub closing: Closing,
    /// Holes for air under the hair, and whether the lips are open a little.
    pub vents: bool,
    pub parted: bool,
    pub wig: Wig,
    /// How wide the bands of a half face are.
    pub band: f64,
    /// The size of the printer it is cut for.
    pub bed: Option<DVec3>,
}
impl Default for Face {
    fn default() -> Self {
        Self::anime()
    }
}
impl Face {
    pub fn anime() -> Self {
        Self {
            style: Style::Anime, half: 97.0, front: 125.0, back: 138.6, crown: 142.0, chin: 131.0,
            cheeks: 1.0, jaw: 1.0, point: 1.0, forehead: 1.0, profile: 0.0, nose: 1.0, nose_wide: 6.0, nose_up: 0.0, wings: 0.0,
            eye_apart: 98.0, eye_wide: 49.0, eye_tall: 35.0, eye_up: -25.0, eye_tilt: 4.0, lids: 0.0,
            mouth_wide: 32.0, mouth_at: 0.72, smile: 2.0, lips: 0.0, brow_up: 28.0, muzzle: 0.0, muzzle_wide: 45.0, mouth_open: 11.0,
            ears: 1.0, eye_front: 0.40, eye_deep: 3.4, fine: Fine::default(), hole: 1.5, hole_step: 2.4, wall: 2.6, seam: 32.0, neck: 380.0,
            cover: Cover::Full, opens: Opens::Hinge, closing: Closing::Magnets, vents: false, parted: false, wig: Wig::None, band: 20.0, bed: None,
        }
    }
    pub fn doll() -> Self {
        Self {
            style: Style::Doll, half: 99.0, front: 120.0, back: 134.0, crown: 143.0, chin: 135.0, cheeks: 1.04, jaw: 1.07,
            nose_wide: 7.6, wings: 4.0, eye_apart: 95.0, eye_wide: 47.0, eye_tall: 31.0, eye_up: -15.0, eye_tilt: 2.0, lids: 2.0,
            mouth_wide: 36.0, mouth_at: 0.66, smile: 1.0, lips: 4.6, brow_up: 32.0, ears: 1.10, ..Self::anime()
        }
    }
    pub fn furry() -> Self {
        Self {
            style: Style::Furry, half: 116.0, front: 120.0, back: 128.0, crown: 138.0, chin: 126.0,
            eye_apart: 118.0, eye_wide: 62.0, eye_tall: 52.0, eye_up: -10.0, eye_tilt: 8.0, lids: 2.4,
            ears: 1.0, mouth_wide: 60.0, mouth_at: 0.672, smile: 9.0, muzzle: 1.0, muzzle_wide: 37.0, mouth_open: 10.0, nose_wide: 12.0, ..Self::anime()
        }
    }
    /// Whether the eyes leave room for each other and for what holds them.
    pub fn check(&self) -> Result<(), String> {
        let edge = grow(&eye(self), SMALL[0] / 2.0 + 3.6);
        if edge.iter().any(|p| p.x < 1.5) {
            return Err("The eyes meet in the middle. Make them narrower, or put them further apart.".into());
        }
        if self.hole_step < self.hole + 0.5 {
            return Err("The holes to look through run into each other. Put them further apart, or make them smaller.".into());
        }
        let s = skin_of(self, FINE / 2);
        if Seat::new(self, &s, &normals(&s.shown, &s.tris)).sunk > WRAPPED {
            return Err("The eyes reach around the sides of the head. Make them narrower, put them closer together, or make the head wider.".into());
        }
        Ok(())
    }
    /// 1 for the usual size: what small shapes on the face grow with.
    fn size(&self) -> f64 {
        self.chin / 131.0
    }
}

/// The height of the tip of the nose.
fn tip(f: &Face) -> f64 {
    Outline::of(f).tip * (f.crown + f.chin) - f.chin + f.nose_up
}
/// Half the width of the nose of a muzzle at a height, and below zero outside of it:
/// a triangle with round corners, wide above.
fn leather_at(f: &Face, z: f64) -> f64 {
    let l = [[-0.62, -0.4], [-0.56, 0.08], [-0.40, 0.34], [-0.10, 0.70], [0.16, 0.95], [0.34, 1.0], [0.50, 0.86], [0.60, 0.50], [0.64, -0.4]];
    Line::new(&l).at((z - tip(f)) / f.nose_wide) * f.nose_wide
}
fn leather(f: &Face) -> Vec<DVec2> {
    let l: Vec<DVec2> = (0..=60).map(|i| tip(f) + (-0.62 + 1.26 * i as f64 / 60.0) * f.nose_wide).map(|z| DVec2::new(leather_at(f, z), z)).filter(|p| p.x > 0.05).collect();
    l.iter().copied().chain(l.iter().rev().map(|p| DVec2::new(-p.x, p.y))).collect()
}

/// The outline of a style, from the chin at 0 to the crown at 1. `wide` is half the
/// width as a share of the largest. All others are measured from the side, as
/// shares of the height, where 0 is the forehead and less is behind it.
struct Outline {
    wide: &'static [[f64; 2]],
    /// What one sees from the side, with nose, lips and chin. The skin follows it exactly.
    line: &'static [[f64; 2]],
    /// Between its first and last height, how the face runs on beside nose and mouth.
    face: &'static [[f64; 2]],
    /// The same without the nose alone.
    lips: &'static [[f64; 2]],
    /// The height of the tip of the nose.
    tip: f64,
    /// Where the chin is lowest and the crown is highest.
    ends: [f64; 2],
    /// How far the skin reaches back below the jaw, at rising heights.
    floor: &'static [[f64; 2]],
    /// The lower edge of the head, from the chin to the back: how far behind, and how high.
    jaw: &'static [[f64; 2]],
}
impl Outline {
    fn of(f: &Face) -> &'static Self {
        match f.style { Style::Anime => &ANIME, Style::Doll => &DOLL, Style::Furry => &FURRY }
    }
    /// The line with a part of it replaced.
    fn with(&self, part: &[[f64; 2]]) -> Vec<[f64; 2]> {
        let (Some(first), Some(last)) = (part.first(), part.last()) else { return self.line.to_vec() };
        let keep = |p: &&[f64; 2]| p[0] < first[0] - 1e-9 || p[0] > last[0] + 1e-9;
        let mut l: Vec<[f64; 2]> = self.line.iter().filter(keep).chain(part).copied().collect();
        l.sort_by(|a, b| a[0].total_cmp(&b[0]));
        l
    }
}
/// How far in front of the middle something on the outline is, with the settings of the face.
fn reach(f: &Face, h: f64, v: f64) -> f64 {
    let more = 1.0 + (f.forehead - 1.0) * bump(h - 0.62, 0.20);
    let low = 1.0 - ((h - 0.10) / 0.26).clamp(0.0, 1.0);
    (f.front + v * (f.crown + f.chin)) * more + f.profile * low * low * (3.0 - 2.0 * low)
}
const ANIME: Outline = Outline {
    wide: &[
        [0.0, 0.0], [0.012, 0.075], [0.031, 0.175], [0.067, 0.355], [0.102, 0.51], [0.138, 0.63], [0.173, 0.71], [0.244, 0.82], [0.32, 0.90], [0.40, 0.955], [0.50, 0.99],
        [0.60, 1.0], [0.67, 0.983], [0.742, 0.945], [0.813, 0.88], [0.849, 0.832], [0.884, 0.763], [0.92, 0.667], [0.955, 0.52], [0.985, 0.31], [1.0, 0.0],
    ],
    line: &[
        [0.005, -0.1050], [0.011, -0.0962], [0.021, -0.0894], [0.054, -0.0754], [0.113, -0.0449], [0.136, -0.0371], [0.166, -0.0161], [0.206, -0.0022], [0.251, 0.0239], [0.276, 0.0340],
        [0.285, 0.0305], [0.317, -0.0048], [0.333, -0.0189], [0.352, -0.0286], [0.373, -0.0338], [0.420, -0.0347], [0.465, -0.0263], [0.535, -0.0085], [0.600, -0.0025], [0.635, -0.0026],
        [0.677, -0.0075], [0.740, -0.0218], [0.792, -0.0422], [0.831, -0.0667], [0.853, -0.0856], [0.875, -0.1081], [0.896, -0.1326], [0.913, -0.1560], [0.927, -0.1794], [0.943, -0.2118],
        [0.951, -0.2316], [0.968, -0.2785], [0.974, -0.2986], [0.978, -0.3157], [0.994, -0.4069],
    ],
    face: &[[0.113, -0.0449], [0.18, -0.032], [0.27, -0.031], [0.36, -0.0345], [0.420, -0.0347]],
    lips: &[[0.206, -0.0022], [0.27, -0.012], [0.34, -0.026], [0.420, -0.0347]],
    tip: 0.276,
    ends: [-0.14, -0.50],
    floor: &[[0.004, -0.175], [0.010, -0.205], [0.016, -0.24], [0.022, -0.32], [0.05, -0.56], [0.10, -0.74], [0.15, -0.812]],
    jaw: &[[-0.13, 0.002], [-0.166, 0.006], [-0.209, 0.014], [-0.251, 0.021], [-0.293, 0.029], [-0.314, 0.036], [-0.336, 0.054], [-0.378, 0.083], [-0.420, 0.107], [-0.47, 0.130], [-0.56, 0.139], [-1.3, 0.139]],
};
const DOLL: Outline = Outline {
    wide: &[
        // Widest at the temples, and narrower all the way down to the chin.
        [0.0, 0.0], [0.008, 0.120], [0.036, 0.247], [0.065, 0.351], [0.094, 0.442], [0.122, 0.518], [0.151, 0.582], [0.180, 0.636], [0.209, 0.681], [0.242, 0.731], [0.280, 0.774], [0.330, 0.821], [0.400, 0.884], [0.459, 0.930],
        [0.516, 0.969], [0.561, 0.992], [0.605, 1.000], [0.664, 0.983], [0.709, 0.959], [0.744, 0.931], [0.777, 0.898], [0.811, 0.850], [0.846, 0.797], [0.879, 0.732], [0.903, 0.679], [0.926, 0.609], [0.948, 0.525], [0.972, 0.392], [0.989, 0.232], [1.0, 0.0],
    ],
    line: &[
        [0.004, -0.1322], [0.005, -0.1224], [0.007, -0.1078], [0.009, -0.0985], [0.011, -0.0923], [0.019, -0.0786], [0.031, -0.0673], [0.049, -0.0614], [0.085, -0.0623], [0.096, -0.0599],
        [0.106, -0.0528], [0.121, -0.0337], [0.128, -0.0275], [0.139, -0.0236], [0.162, -0.0237], [0.179, -0.0016], [0.193, 0.0069], [0.208, 0.0077], [0.233, -0.0028], [0.243, -0.0023],
        [0.250, 0.0058], [0.261, 0.0320], [0.268, 0.0440], [0.278, 0.0536], [0.290, 0.0587], [0.301, 0.0584], [0.312, 0.0534], [0.354, 0.0144], [0.387, -0.0127], [0.404, -0.0233],
        [0.422, -0.0287], [0.445, -0.0280], [0.537, -0.0066], [0.598, -0.0010], [0.629, -0.0016], [0.682, -0.0090], [0.744, -0.0244], [0.796, -0.0449], [0.850, -0.0770], [0.891, -0.1110],
        [0.911, -0.1331], [0.929, -0.1574], [0.947, -0.1869], [0.964, -0.2198], [0.973, -0.2396], [0.982, -0.2654], [0.989, -0.2920], [0.994, -0.3193],
    ],
    face: &[[0.085, -0.0623], [0.15, -0.045], [0.25, -0.034], [0.34, -0.031], [0.445, -0.0280]],
    lips: &[[0.233, -0.0028], [0.29, -0.009], [0.35, -0.020], [0.422, -0.0287]],
    tip: 0.294,
    ends: [-0.145, -0.45],
    floor: &[[0.003, -0.180], [0.009, -0.210], [0.015, -0.24], [0.022, -0.29], [0.05, -0.42], [0.10, -0.60], [0.17, -0.76]],
    jaw: &[[-0.14, 0.0], [-0.174, 0.003], [-0.209, 0.010], [-0.232, 0.015], [-0.255, 0.031], [-0.278, 0.051], [-0.2935, 0.072], [-0.34, 0.150], [-0.379, 0.212], [-0.43, 0.235], [-0.56, 0.232], [-1.3, 0.225]],
};
const FURRY: Outline = Outline {
    wide: &[
        // Full cheeks beside the muzzle, and a small chin.
        [0.0, 0.0], [0.0215, 0.24], [0.067, 0.46], [0.134, 0.67], [0.20, 0.835], [0.27, 0.95], [0.34, 0.998], [0.40, 1.0], [0.48, 0.985], [0.59, 0.965], [0.70, 0.92], [0.80, 0.825], [0.88, 0.69], [0.94, 0.51], [0.98, 0.30], [1.0, 0.0],
    ],
    line: &[
        [0.005, -0.1360], [0.059, -0.0801], [0.073, -0.0605], [0.094, -0.0256], [0.102, -0.0162], [0.109, -0.0111], [0.117, -0.0102], [0.125, -0.0156], [0.133, -0.0284], [0.150, -0.0644],
        [0.153, -0.0684], [0.156, -0.0683], [0.158, -0.0649], [0.161, -0.0539], [0.170, 0.0005], [0.174, 0.0196], [0.179, 0.0362], [0.185, 0.0503], [0.194, 0.0637], [0.212, 0.0786],
        [0.222, 0.0844], [0.237, 0.0892], [0.250, 0.0875], [0.262, 0.0788], [0.273, 0.0640], [0.294, 0.0225], [0.309, 0.0001], [0.322, -0.0130], [0.340, -0.0211], [0.380, -0.0212],
        [0.498, -0.0038], [0.550, -0.0009], [0.631, -0.0051], [0.669, -0.0116], [0.706, -0.0208], [0.731, -0.0302], [0.759, -0.0446], [0.789, -0.0634], [0.816, -0.0836], [0.837, -0.1025],
        [0.858, -0.1249], [0.883, -0.1549], [0.904, -0.1835], [0.930, -0.2257], [0.948, -0.2608], [0.956, -0.2802], [0.976, -0.3442], [0.981, -0.3629], [0.984, -0.3773], [0.987, -0.3947],
        [0.993, -0.4385],
    ],
    face: &[[0.059, -0.0801], [0.068, -0.0690], [0.080, -0.0615], [0.10, -0.054], [0.17, -0.035], [0.26, -0.025], [0.340, -0.0211]],
    lips: &[],
    tip: 0.232,
    ends: [-0.165, -0.52],
    floor: &[[0.004, -0.19], [0.010, -0.215], [0.020, -0.255], [0.05, -0.38], [0.10, -0.56], [0.17, -0.74]],
    jaw: &[[-0.16, 0.0], [-0.188, 0.002], [-0.215, 0.010], [-0.229, 0.013], [-0.255, 0.052], [-0.282, 0.092], [-0.309, 0.137], [-0.336, 0.181], [-0.363, 0.215], [-0.41, 0.235], [-1.3, 0.235]],
};

/// The skin as sections at rising heights: how wide each is, where it is widest,
/// and how far it goes to the front and back from there.
struct Sections {
    wide: Line,
    middle: Line,
    front: Line,
    back: Line,
    square: Line,
}
impl Sections {
    fn new(f: &Face) -> Self {
        let z = |h: f64| h * (f.crown + f.chin) - f.chin;
        let tall = f.crown + f.chin;
        let line = |l: &[[f64; 2]], even: f64| Line::new(&l.iter().map(|[h, v]| [z(*h), *v]).collect::<Vec<_>>()).soft(even);
        // Squares of the sizes, so that both ends close round.
        let sq = |l: Vec<[f64; 2]>, even: f64| line(&l.iter().map(|[h, v]| [*h, v.max(0.0).powi(2)]).collect::<Vec<_>>(), even);
        let shape = Outline::of(f);
        let more = |k: f64, h: f64, at: f64, wide: f64| 1.0 + (k - 1.0) * bump(h - at, wide);
        let wide = shape.wide.iter().map(|[h, v]| [*h, f.half * v * more(f.cheeks, *h, 0.30, 0.14) * more(f.jaw, *h, 0.13, 0.09) / more(f.point, *h, 0.0, 0.07)]).collect();
        // Where the sections are widest: under the chin far in front, else beside the ears.
        let [low, high] = shape.ends.map(|v| -reach(f, 0.0, v));
        let middle = [[0.0, low], [0.05, low + 0.08 * f.front], [0.10, low + 0.20 * f.front], [0.17, -0.28 * f.front], [0.28, -0.08 * f.front], [0.45, 0.02 * f.front], [0.80, 0.05 * f.front], [1.0, high]];
        let lies = Line::new(&middle).soft(0.02);
        // Both ends close in a point.
        let closed = |l: Vec<[f64; 2]>| [vec![[0.0, 0.0]], l, vec![[1.0, 0.0]]].concat();
        let front = shape.with(shape.face).iter().map(|[h, v]| [*h, reach(f, *h, *v) + lies.at(*h)]).collect();
        let deep = f.front + f.back;
        let back = [[0.20, 0.872], [0.24, 0.895], [0.28, 0.914], [0.36, 0.948], [0.44, 0.972], [0.52, 0.990], [0.56, 0.996], [0.60, 0.998], [0.64, 0.992], [0.68, 0.981], [0.76, 0.952], [0.80, 0.926], [0.84, 0.893], [0.88, 0.850], [0.92, 0.797], [0.945, 0.752], [0.96, 0.722], [0.975, 0.682], [0.985, 0.642], [0.995, 0.593]];
        let back = shape.floor.iter().map(|[h, v]| [*h, -v * tall]).chain(back.map(|[h, v]| [h, v * deep])).map(|[h, y]| [h, y - f.front - lies.at(h)]).collect();
        Self {
            wide: sq(wide, 0.034),
            middle: line(&middle, 0.02),
            front: sq(closed(front), 0.010),
            back: sq(closed(back), 0.020),
            square: line(&[[0.0, 1.9], [0.14, 1.95], [0.28, 2.15], [0.45, 2.3], [0.65, 2.15], [1.0, 2.0]], 0.034),
        }
    }
    fn inside(&self, f: &Face, p: DVec3) -> bool {
        if p.z <= -f.chin || p.z >= f.crown {
            return false;
        }
        let w = self.wide.at(p.z).max(0.0).sqrt();
        let y = p.y - self.middle.at(p.z);
        let (d, n) = if y < 0.0 { (self.front.at(p.z), self.square.at(p.z)) } else { (self.back.at(p.z), 2.0) };
        (p.x.abs() / w).powf(n) + (y.abs() / d.max(0.0).sqrt()).powf(n) < 1.0
    }
}

/// From 0 to 1 without a corner.
fn ease(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn bump(x: f64, wide: f64) -> f64 {
    (-(x / wide).powi(2)).exp()
}

/// What lies on the skin of a face, pushed out or in along y.
struct Details {
    /// The outline from the side without the nose, how far the nose stands
    /// before it, and how wide it is.
    side: Line,
    nose: Line,
    wide: Line,
    tip: f64,
    muzzle: Line,
    /// How far the middle of the face still is behind the outline, at each height:
    /// evened out, and all of it.
    missing: [Line; 2],
}
impl Details {
    /// `middle` is how far the plain skin reaches to the front in its middle, at rising heights.
    fn new(f: &Face, middle: &[[f64; 2]]) -> Self {
        let (shape, tall, k, w) = (Outline::of(f), f.crown + f.chin, f.size(), f.nose_wide);
        let z = |h: f64| h * tall - f.chin;
        let side = shape.with(shape.lips);
        let bare = Line::new(&side);
        let beside = Line::new(&shape.with(shape.face));
        let muzzle = shape.line.iter().map(|[h, v]| [z(*h), f.muzzle * tall * (v - beside.at(*h)).max(0.0)]).collect::<Vec<_>>();
        let nose = shape.line.iter().map(|[h, v]| [z(*h) + f.nose_up, f.nose * tall * (v - bare.at(*h)).max(0.0)]).collect::<Vec<_>>();
        // A larger or smaller muzzle moves the outline with it.
        let more = |h: f64| if f.style == Style::Furry { (f.muzzle - 1.0) * tall * (bare.at(h) - beside.at(h)).max(0.0) } else { 0.0 };
        let side = Line::new(&side.iter().map(|[h, v]| [z(*h), reach(f, *h, *v) + more(*h)]).collect::<Vec<_>>());
        let tip = tip(f);
        // A nose with sides keeps a narrow ridge up to the eyes.
        let (b, up) = if f.wings > 0.0 { (40.0 * k, 1.15) } else { (33.0 * k, 1.7) };
        let wide = Line::new(&[[tip - 22.0 * k, 1.5 * w], [tip - 6.0 * k, 1.15 * w], [tip, w], [tip + 0.35 * b, 1.08 * w], [tip + 0.9 * b, up * w], [tip + 1.6 * b, 1.8 * up * w]]).soft(0.034);
        let mut all = Self { side, nose: Line::new(&nose), wide, tip, muzzle: Line::new(&muzzle), missing: [0, 1].map(|_| Line::new(&[[0.0, 0.0], [1.0, 0.0]])) };
        // The outline is what counts, so whatever else lies in the middle is part of it.
        let missing: Vec<[f64; 2]> = middle.iter().map(|[z, y]| {
            let on = DVec3::new(0.0, -y, *z);
            [*z, all.side.at(*z) - y - all.muzzle(f, on) - all.small(f, on)]
        }).collect();
        all.missing = [Line::new(&missing).soft(0.03), Line::new(&missing)];
        all
    }
    /// What brings the skin to the outline, wide enough to run out into the cheeks.
    fn rest(&self, f: &Face, p: DVec3) -> f64 {
        let h = (p.z + f.chin) / (f.crown + f.chin);
        let fade = ((h - 0.004) / 0.012).clamp(0.0, 1.0) * ((0.95 - h) / 0.10).clamp(0.0, 1.0);
        let k = f.size();
        let wide = if f.muzzle > 0.0 { 22.0 } else { 26.0 } * k + 40.0 * k * ((h - 0.42) / 0.2).clamp(0.0, 1.0);
        // What changes quickly with the height, like the lips, belongs to the middle alone.
        let [even, all] = [0, 1].map(|i| self.missing[i].at(p.z));
        fade * (even * bump(p.x, wide) + (all - even) * bump(p.x, 14.0 * k))
    }
    fn nose(&self, p: DVec3) -> f64 {
        let (x, w) = (p.x, self.wide.at(p.z));
        self.nose.at(p.z) * 0.5 * ((1.0 + (x / (1.35 * w)).powi(2)).powf(-1.8) + bump(x, 1.15 * w))
    }
    /// The muzzle, which the inside follows too.
    fn muzzle(&self, f: &Face, p: DVec3) -> f64 {
        if f.muzzle == 0.0 {
            return 0.0;
        }
        // From the jaw over the pads of the whiskers to the narrow bridge of the nose.
        let (x, z) = (p.x.abs(), (p.z + f.chin) / (f.crown + f.chin));
        let along = |l: [[f64; 2]; 8]| Line::new(&l).at(z);
        let wide = f.muzzle_wide * along([[0.0, 0.62], [0.12, 0.62], [0.150, 0.70], [0.18, 0.94], [0.215, 0.97], [0.25, 0.76], [0.285, 0.52], [0.34, 0.56]]);
        let full = along([[0.0, 2.2], [0.13, 2.2], [0.165, 2.6], [0.19, 3.0], [0.215, 3.0], [0.245, 2.4], [0.28, 2.0], [0.34, 2.0]]);
        // It ends beside the mouth and does not run on into the cheeks.
        ease((1.36 - x / f.muzzle_wide) / 0.50) * self.muzzle.at(p.z) * (-(x / wide).powf(full)).exp() * (1.0 + 0.07 * bump(x - 0.42 * wide, 0.26 * wide) * bump(z - 0.195, 0.035))
    }
    /// How much higher the mouth of a muzzle is here than under the pads: a little in
    /// the middle, where the lip is split, and more to the corners.
    fn mouth_up(f: &Face, x: f64, split: f64) -> f64 {
        let half = f.mouth_wide / 2.0;
        let out = ((x.abs() - 0.45 * half) / (0.55 * half)).max(0.0);
        let o = out.min(1.3);
        f.smile * (o * o * (1.0 - o / 3.9) * 1.345 + split * bump(x, 0.24 * half))
    }
    /// The lines that make a muzzle that of a cat. The inside follows them, so the wall keeps its thickness.
    fn cat(&self, f: &Face, p: DVec3) -> f64 {
        if f.muzzle == 0.0 {
            return 0.0;
        }
        let (k, x) = (f.size(), p.x.abs());
        let within = |low: f64, high: f64, z: f64| ((z - low) / (2.5 * k)).clamp(0.0, 1.0) * ((high - z) / (2.5 * k)).clamp(0.0, 1.0);
        let (top, bottom, lip) = (self.tip + 0.60 * f.nose_wide, self.tip - 0.55 * f.nose_wide, -f.mouth_at * f.chin + f.mouth_open / 2.0 - 2.0 * k);
        // Around each round pad, above it and to the side.
        let q = DVec2::new((x - 0.46 * f.muzzle_wide) / (0.52 * f.muzzle_wide), (p.z - self.tip + 7.0 * k) / (13.0 * k));
        let r = q.length().max(0.1);
        let on = ((q.y / r + 0.45) / 0.5).clamp(0.0, 1.0) * ((x - f.nose_wide) / (6.0 * k)).clamp(0.0, 1.0);
        // Around the nose, the nostrils, the split of the upper lip, and the pads.
        -1.3 * k * bump(x - leather_at(f, p.z).max(0.0) - 3.0 * k, 3.0 * k) * within(bottom, top + 1.0 * k, p.z)
            - 1.5 * k * bump(x - 0.52 * f.nose_wide, 2.4 * k) * bump(p.z - self.tip + 1.5 * k, 2.2 * k)
            - 3.6 * k * bump(x, 3.4 * k) * within(lip, bottom + 1.5 * k, p.z)
            - 4.0 * k * bump(r - 1.10, 0.20) * ease(on) * on
    }
    fn facing(f: &Face, p: DVec3) -> f64 {
        let t = ((-p.y - 0.30 * f.front) / (0.35 * f.front)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }
    /// All that is too small for the inside to follow.
    fn small(&self, f: &Face, p: DVec3) -> f64 {
        let k = f.size();
        let (x, tip) = (p.x.abs(), self.tip);
        let mut out = 0.0;
        if f.wings > 0.0 {
            let w = f.nose_wide;
            out += f.wings * bump(x - 1.30 * w, 0.66 * w) * bump(p.z - tip + 3.0 * k, 6.5 * k);
            // Only a hint of nostrils.
            out -= 0.18 * f.wings * bump(x - 0.80 * w, 0.45 * w) * bump(p.z - tip + 11.0 * k, 2.8 * k);
        }
        let (ex, ez) = (f.eye_apart / 2.0, f.eye_up);
        out -= hollow(f, p);
        out += 2.5 * k * f.cheeks * bump(x - 0.52 * f.half, 32.0 * k) * bump(p.z - ez + 46.0 * k, 24.0 * k);
        if f.lids > 0.0 {
            // Like the edge of a lid, with a fold above it.
            let q = DVec2::from_angle(-f.eye_tilt.to_radians()).rotate(DVec2::new(x - ex, p.z - ez)) * 2.0 / DVec2::new(f.eye_wide, f.eye_tall);
            let r = q.length();
            let above = (0.5 + q.y / r.max(0.1)).clamp(0.0, 1.0);
            out += f.lids * bump(r - 1.05, 0.24) * (0.4 + 0.6 * above) - 0.5 * f.lids * bump(r - 1.55, 0.15) * above * bump(q.x - 0.15, 0.8);
        }
        let up = p.z + f.mouth_at * f.chin;
        let half = f.mouth_wide / 2.0;
        if f.muzzle == 0.0 {
            // A soft place for the mouth, and a dent above the chin.
            out += k * (1.6 * bump(x, 16.0 * k) * bump(up, 9.0 * k) - 1.8 * bump(x, 14.0 * k) * bump(up + (11.0 + 0.8 * f.lips) * k, 5.5 * k));
        }
        if f.lips > 0.0 {
            let l = f.lips;
            let taper = (1.0 - (x / half).powi(4)).max(0.0);
            let upper = bump(up - 0.85 * l, 0.80 * l) * (0.80 + 0.35 * bump(x - 0.24 * half, 0.28 * half));
            let lower = 1.15 * bump(up + 1.0 * l, 0.92 * l) * bump(x, 0.75 * half);
            out += 0.85 * l * taper * (upper + lower) - 0.45 * l * taper * bump(up, 0.32 * l) * bump(x, 0.70 * half);
            // The channel from nose to lip.
            out -= 0.9 * k * bump(x, 3.2 * k) * bump(up - 3.0 * l, 1.3 * l);
        }
        out
    }
}

/// The eyes lie a little deeper than brow and cheek.
fn hollow(f: &Face, p: DVec3) -> f64 {
    4.0 * f.size() * bump(p.x.abs() - f.eye_apart / 2.0, 0.70 * f.eye_wide) * bump(p.z - f.eye_up, 0.80 * f.eye_tall)
}

/// The face around an eye is flatter than the head and looks more to the front, so
/// that the flat eye piece lies close behind it everywhere.
struct Area {
    /// Within this it is flat. It runs out from there.
    edge: Vec<DVec2>,
    /// How far the skin moves along y, as a square function around a middle.
    by: [f64; 6],
    middle: DVec2,
    /// Where it begins beside the nose, and where all of it is reached.
    from: [f64; 2],
}
impl Area {
    /// How far around the opening it is even, and how far it runs out to the side, up and down.
    const EVEN: f64 = 9.0;
    const OUT: [f64; 3] = [42.0, 46.0, 58.0];
    /// How much of the round of the head is left on it.
    const ROUND: f64 = 0.10;

    fn new(f: &Face, points: &[DVec3]) -> Option<Self> {
        if f.eye_front <= 0.0 {
            return None;
        }
        let opening = eye(f);
        let edge = grow(&opening, Self::EVEN);
        let near: Vec<DVec3> = points.iter().filter(|p| p.x > 0.0 && p.y < 0.0 && within(&edge, DVec2::new(p.x, p.z))).map(|p| *p + DVec3::Y * hollow(f, *p)).collect();
        let was = plane(&near)?;
        let middle = on_eye(f, [0.0, 0.0]);
        let round = bowl(&near, middle, 1.0 / f.eye_wide)?;
        // It turns about a line nearer to the nose, so what moves is the outer corner.
        let at = on_eye(f, [-0.45, 0.0]);
        let a = (was[0].atan() * (1.0 - f.eye_front.min(1.0))).tan();
        let is = [a, was[1], was[2] + (was[0] - a) * at.x];
        // From the round to the new plane, but for what is left of the round. A small turn leaves more.
        let less = (1.0 - Self::ROUND) * ease(f.eye_front / 0.2);
        let flat = |l: [f64; 3], k: f64| [k * (l[0] * middle.x + l[1] * middle.y + l[2]), k * l[0], k * l[1]];
        let (new, old) = (flat(is, 1.0), flat(was, less - 1.0));
        let by = std::array::from_fn(|i| new.get(i).unwrap_or(&0.0) + old.get(i).unwrap_or(&0.0) - less * round[i]);
        let inner = opening.iter().map(|p| p.x).fold(f64::MAX, f64::min);
        Some(Self { edge, by, middle, from: [0.0, inner - 2.0] })
    }
    /// How far the skin moves there, along y.
    fn moves(&self, f: &Face, p: DVec3) -> f64 {
        let q = DVec2::new(p.x.abs(), p.z);
        if p.y > -4.0 {
            return 0.0;
        }
        // Outside, it moves as much as the edge does on the way there, and less farther away.
        let way = q - self.middle;
        let edge = (0..self.edge.len()).find_map(|i| {
            let (a, b) = (self.edge[i] - self.middle, self.edge[(i + 1) % self.edge.len()] - self.middle);
            let (m, n) = (way.perp_dot(a), way.perp_dot(b));
            let on = a.lerp(b, m / (m - n));
            (m * n <= 0.0 && m != n && on.dot(way) > 0.0).then_some(on)
        }).unwrap_or(DVec2::X);
        // Without a corner where the one passes into the other.
        let t = way.length() / edge.length();
        let to = edge * if t < 0.8 { t } else { 0.8 + 0.3 * ((t - 0.8) / 0.3).tanh() };
        let away = (way - edge * t.min(1.0)) / f.size();
        let far = (away.x / Self::OUT[0]).hypot(away.y / Self::OUT[if away.y > 0.0 { 1 } else { 2 }]);
        let share = ease(1.0 - far) * ease((q.x - self.from[0]) / (self.from[1] - self.from[0])) * ease((-4.0 - p.y) / 40.0);
        let (d, b) = (to, self.by);
        share * (b[0] + b[1] * d.x + b[2] * d.y + b[3] * d.x * d.x + b[4] * d.x * d.y + b[5] * d.y * d.y)
    }
}
/// The square function around a middle that fits the depth of points best: what
/// belongs to 1, x, z, x², x z and z². `scale` brings the measures near to 1.
fn bowl(points: &[DVec3], middle: DVec2, scale: f64) -> Option<[f64; 6]> {
    let mut m = [[0.0f64; 7]; 6];
    for p in points {
        let d = (DVec2::new(p.x, p.z) - middle) * scale;
        let l = [1.0, d.x, d.y, d.x * d.x, d.x * d.y, d.y * d.y, p.y];
        (0..6).for_each(|i| (0..7).for_each(|j| m[i][j] += l[i] * l[j]));
    }
    for i in 0..6 {
        let best = (i..6).max_by(|a, b| m[*a][i].abs().total_cmp(&m[*b][i].abs()))?;
        m.swap(i, best);
        if m[i][i].abs() < 1e-9 {
            return None;
        }
        let row = m[i];
        for (_, other) in m.iter_mut().enumerate().filter(|(j, _)| *j != i) {
            let k = other[i] / row[i];
            other.iter_mut().zip(row).for_each(|(a, b)| *a -= k * b);
        }
    }
    let s = [1.0, scale, scale, scale * scale, scale * scale, scale * scale];
    Some(std::array::from_fn(|i| m[i][6] / m[i][i] * s[i]))
}
/// The plane y = a x + b z + c that fits points best.
fn plane(points: &[DVec3]) -> Option<[f64; 3]> {
    if points.len() < 3 {
        return None;
    }
    let mid = points.iter().sum::<DVec3>() / points.len() as f64;
    let (mut xx, mut xz, mut zz, mut xy, mut zy) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for p in points.iter().map(|p| *p - mid) {
        (xx, xz, zz, xy, zy) = (xx + p.x * p.x, xz + p.x * p.z, zz + p.z * p.z, xy + p.x * p.y, zy + p.z * p.y);
    }
    let d = xx * zz - xz * xz;
    let (a, b) = ((xy * zz - zy * xz) / d, (zy * xx - xy * xz) / d);
    (a.is_finite() && b.is_finite()).then(|| [a, b, mid.y - a * mid.x - b * mid.z])
}

/// A closed mesh around the middle, from the corner points of a cube that was blown up to a ball.
fn ball(n: usize) -> (Vec<DVec3>, Vec<[u32; 3]>) {
    let mut ids = std::collections::HashMap::new();
    let (mut points, mut tris) = (Vec::new(), Vec::new());
    let m = n as i32;
    let axes = [[0, 1, 2], [1, 2, 0], [2, 0, 1]];
    for [a, b, c] in axes {
        for side in [-m, m] {
            let mut id = |i: i32, j: i32| {
                let mut k = [0i32; 3];
                (k[a], k[b], k[c]) = (2 * i - m, 2 * j - m, side);
                *ids.entry(k).or_insert_with(|| {
                    // Even angles instead of even lengths.
                    let v = DVec3::from_array(k.map(|k| (k as f64 / m as f64 * std::f64::consts::FRAC_PI_4).tan()));
                    points.push(v.normalize());
                    points.len() as u32 - 1
                })
            };
            for i in 0..m {
                for j in 0..m {
                    let q = [id(i, j), id(i + 1, j), id(i + 1, j + 1), id(i, j + 1)];
                    let q = if side > 0 { q } else { [q[3], q[2], q[1], q[0]] };
                    tris.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
                }
            }
        }
    }
    (points, tris)
}

/// Gathers the points of a ball toward the face, without making triangles longer one way.
fn closer(way: DVec3) -> DVec3 {
    let to = DVec3::new(0.0, -1.0, -0.42).normalize();
    let c = way.dot(to);
    let side = way - to * c;
    // Seen from the point opposite, everything shrinks alike.
    let (a, k) = (1.0 + c, CLOSE * CLOSE);
    let b = side.length_squared();
    if a < 1e-9 {
        return way;
    }
    (side * (2.0 * CLOSE * a) + to * (a * a - k * b)) / (a * a + k * b)
}

/// The skin without and with its details, on the same triangles.
pub struct Skin {
    pub plain: Vec<DVec3>,
    pub shown: Vec<DVec3>,
    pub tris: Vec<[u32; 3]>,
}

fn normals(points: &[DVec3], tris: &[[u32; 3]]) -> Vec<DVec3> {
    let mut n = vec![DVec3::ZERO; points.len()];
    for t in tris {
        let [a, b, c] = t.map(|i| points[i as usize]);
        t.iter().for_each(|i| n[*i as usize] += (b - a).cross(c - a));
    }
    n.into_iter().map(|n| n.normalize_or_zero()).collect()
}

pub fn skin(f: &Face) -> Skin {
    skin_of(f, FINE)
}
fn skin_of(f: &Face, fine: usize) -> Skin {
    let (ways, tris) = ball(fine);
    let sections = Sections::new(f);
    let from = DVec3::new(0.0, -6.0, -0.12 * f.chin);
    let mut plain: Vec<DVec3> = ways
        .par_iter()
        .map(|way| {
            let way = &closer(*way);
            let (mut near, mut far) = (0.0, 2.0 * (f.crown + f.chin + f.back));
            for _ in 0..44 {
                let mid = (near + far) / 2.0;
                if sections.inside(f, from + *way * mid) { near = mid } else { far = mid }
            }
            from + *way * near
        })
        .collect();
    // Takes the edge off where the front and back halves of the sections meet.
    let mut around = vec![(DVec3::ZERO, 0.0); plain.len()];
    for _ in 0..12 {
        around.fill((DVec3::ZERO, 0.0));
        for (i, t) in tris.iter().enumerate() {
            // Without the diagonal of each square, which would favor one side.
            for k in if i % 2 == 0 { [0, 1] } else { [1, 2] } {
                let (a, b) = (t[k] as usize, t[(k + 1) % 3] as usize);
                around[a].0 += plain[b];
                around[a].1 += 1.0;
            }
        }
        plain.iter_mut().zip(&around).for_each(|(p, (sum, n))| *p = p.lerp(*sum / *n, 0.5));
    }
    // The middle of the face, from below the chin over the front to the crown.
    let mut middle: Vec<[f64; 2]> = plain.iter().filter(|p| p.x.abs() < 1e-6 && p.y < sections.middle.at(p.z)).map(|p| [p.z, -p.y]).collect();
    middle.sort_by(|a, b| a[0].total_cmp(&b[0]));
    middle.dedup_by(|a, b| a[0] - b[0] < 1e-6);
    let details = Details::new(f, &middle);
    // The inside is hollow behind mouth and muzzle, and a little behind the nose. It
    // follows what is pressed in, so that the wall keeps its thickness there.
    let near = |p: &DVec3| {
        // The mouth of a muzzle is no straight line, and what lies around it goes along.
        let up = if f.muzzle > 0.0 { {
            let over = p.z + f.mouth_at * f.chin;
            Details::mouth_up(f, p.x, 0.36 + 0.24 * (over / (4.0 * f.size()) + 0.5).clamp(0.0, 1.0)) * bump(over, if over > 0.0 { 16.0 } else { 10.0 } * f.size())
        } } else { 0.0 };
        let at = *p - DVec3::Z * up;
        Details::facing(f, *p) * (details.muzzle(f, at) + details.rest(f, at) + details.cat(f, *p))
    };
    let mut shown: Vec<DVec3> = plain.iter().map(|p| *p - DVec3::Y * (near(p) + Details::facing(f, *p) * (details.nose(*p) + details.small(f, *p)))).collect();
    let bare: Vec<DVec3> = plain.iter().map(|p| *p - DVec3::Y * near(p)).collect();
    plain.iter_mut().for_each(|p| p.y -= near(p) + Details::facing(f, *p) * (0.5 * details.nose(*p) + details.small(f, *p).min(0.0)));
    if let Some(area) = Area::new(f, &bare) {
        let by: Vec<f64> = bare.par_iter().map(|p| area.moves(f, *p)).collect();
        for ((p, q), by) in plain.iter_mut().zip(&mut shown).zip(by) {
            p.y += by;
            q.y += by;
        }
    }
    Skin { plain, shown, tris }
}

/// The face from the side, as drawn for its style and changed by the settings: how far in front of the middle
/// it is, and at which height, from the chin to the crown.
pub fn side_line(f: &Face) -> Vec<DVec2> {
    let details = Details::new(f, &[[-f.chin, 0.0], [f.crown, 0.0]]);
    (4..=180).map(|i| i as f64 / 200.0 * (f.crown + f.chin) - f.chin).map(|z| DVec2::new(details.side.at(z) + details.nose.at(z), z)).collect()
}

/// Where the marks of a picture belong, from the front and from the side.
/// See `like` for what each of them is.
pub(crate) fn spots(f: &Face) -> ([DVec2; 12], [DVec2; 5]) {
    let sections = Sections::new(f);
    let wide = |z: f64| sections.wide.at(z).max(0.0).sqrt();
    let edge = eye(f);
    let end = |high: bool| edge.iter().copied().max_by(|a, b| if high { a.y.total_cmp(&b.y) } else { b.y.total_cmp(&a.y) }).unwrap();
    let lips = -f.mouth_at * f.chin;
    let (w, j, m) = (wide(f.eye_up), wide(lips), f.mouth_wide / 2.0);
    let front = [
        DVec2::new(-w, f.eye_up), DVec2::new(w, f.eye_up), DVec2::new(-j, lips), DVec2::new(j, lips),
        edge[60], edge[0], end(true), end(false),
        DVec2::new(-m, lips + f.smile), DVec2::new(m, lips + f.smile), DVec2::new(0.0, lips), DVec2::new(0.0, -f.chin),
    ];
    let details = Details::new(f, &[[-f.chin, 0.0], [f.crown, 0.0]]);
    let side = |z: f64| DVec2::new(details.side.at(z) + details.nose.at(z), z);
    // On the outline of a style these are always at the same share of the height.
    let shape = Outline::of(f);
    let find = |low: f64, high: f64, out: bool| {
        let near = shape.line.iter().filter(|p| p[0] >= low && p[0] <= high);
        near.max_by(|a, b| if out { a[1].total_cmp(&b[1]) } else { b[1].total_cmp(&a[1]) }).map_or(low, |p| p[0]) * (f.crown + f.chin) - f.chin
    };
    let mouth = (f.chin + lips) / (f.crown + f.chin);
    (front, [side(find(shape.tip, 0.60, false)), side(tip(f)), side(lips), side(find(0.02, mouth - 0.03, true)), side(find(0.45, 0.72, true))])
}

fn solid(points: &[DVec3], tris: &[[u32; 3]], color: u8) -> Result<Manifold, String> {
    to_manifold(&TriMesh::new(points.iter().map(|p| p.as_vec3()).collect(), tris.to_vec(), rgba(color)))
}
fn moved(points: &[DVec3], normals: &[DVec3], by: f64) -> Vec<DVec3> {
    points.iter().zip(normals).map(|(p, n)| *p + *n * by).collect()
}

/// A closed smooth line through points.
fn round(points: &[DVec2], steps: usize) -> Vec<DVec2> {
    let n = points.len();
    let at = |i: usize| points[i % n];
    let piece = |i: usize| {
        let [a, b, c, d] = [at(i + n - 1), at(i), at(i + 1), at(i + 2)];
        (0..steps).map(move |s| {
            let t = s as f64 / steps as f64;
            0.5 * (2.0 * b + (c - a) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t + (3.0 * b - 3.0 * c + d - a) * t * t * t)
        })
    };
    (0..n).flat_map(piece).collect()
}

/// What an outline drawn on the front (x and height) covers, from this far in front of the middle.
fn through(outline: Vec<DVec2>, from: f64, color: u8) -> Result<Manifold, String> {
    let area: f64 = (0..outline.len()).map(|i| outline[i].perp_dot(outline[(i + 1) % outline.len()])).sum();
    let mut outline = outline;
    if area < 0.0 {
        outline.reverse();
    }
    let loops: Loops = vec![outline];
    let mut m = from_manifold(&slab(loops, from, 400.0, color)?)?;
    m.positions.iter_mut().for_each(|p| *p = Vec3::new(p.x, -p.z, p.y));
    to_manifold(&m)
}

/// The opening of an eye, drawn once for the side where x is positive. The outer corner is at u = 1.
pub fn eye(f: &Face) -> Vec<DVec2> {
    let shape = match f.style {
        Style::Anime => [
            [-0.98, -0.06], [-0.82, 0.52], [-0.38, 0.92], [0.16, 0.99], [0.66, 0.72], [1.0, 0.10],
            [0.88, -0.50], [0.48, -0.90], [0.0, -1.0], [-0.50, -0.90], [-0.86, -0.54],
        ],
        Style::Doll => [
            [-1.0, -0.42], [-0.72, 0.28], [-0.30, 0.82], [0.18, 1.0], [0.66, 0.70], [1.0, 0.02],
            [0.76, -0.52], [0.40, -0.86], [-0.02, -0.96], [-0.45, -0.84], [-0.80, -0.64],
        ],
        Style::Furry => [
            [-1.0, -0.74], [-0.76, -0.02], [-0.34, 0.66], [0.20, 0.98], [0.70, 0.84], [1.0, 0.34],
            [0.88, -0.26], [0.54, -0.72], [0.06, -0.96], [-0.42, -0.98], [-0.80, -0.92],
        ],
    };
    round(&shape.map(|p| on_eye(f, p)), 12)
}
/// From the measures of the eye to the front of the face.
fn on_eye(f: &Face, [u, v]: [f64; 2]) -> DVec2 {
    let p = DVec2::new(u * f.eye_wide / 2.0, v * f.eye_tall / 2.0);
    DVec2::from_angle(f.eye_tilt.to_radians()).rotate(p) + DVec2::new(f.eye_apart / 2.0, f.eye_up)
}
fn other_side(l: &[DVec2]) -> Vec<DVec2> {
    l.iter().map(|p| DVec2::new(-p.x, p.y)).collect()
}

/// The upper lashes: a band above the eye that grows to the outer corner and ends in a tip.
fn lashes(f: &Face) -> Vec<DVec2> {
    let edge = eye(f);
    // From the inner corner over the top to a bit below the outer corner.
    let along: Vec<DVec2> = (2..=62).step_by(4).map(|i| edge[i]).collect();
    let n = along.len();
    let outer = grow(&edge, 1.0);
    let thick = match f.style { Style::Anime => 0.10, Style::Doll => 0.055, Style::Furry => 0.075 } * f.eye_wide * f.fine.lash;
    let high = (0..n).rev().map(|i| {
        let t = i as f64 / (n - 1) as f64;
        let k = 2 + 4 * i;
        let out = (outer[k] - edge[k]).normalize_or_zero();
        // Thickest before the outer corner, where it ends in a tip.
        edge[k] + out * thick * (0.15 + 0.95 * (1.6 * t).sin().powi(2) * t.sqrt()) + DVec2::new(1.0, 0.55) * f.eye_wide * 0.10 * f.fine.wing * t.powi(10)
    });
    along.iter().map(|p| *p + DVec2::ZERO).chain(high).collect()
}
fn brow(f: &Face) -> Vec<DVec2> {
    let k = f.eye_wide / 2.0;
    let l = match f.style {
        Style::Doll => [[-0.86, 0.00], [-0.12, 0.09], [0.48, 0.07], [1.10, -0.14], [0.52, 0.21], [-0.12, 0.27], [-0.86, 0.17]],
        _ => [[-0.78, 0.02], [-0.12, 0.14], [0.44, 0.13], [0.98, -0.06], [0.46, 0.22], [-0.12, 0.25], [-0.80, 0.14]],
    };
    let c = DVec2::new(f.eye_apart / 2.0 + f.fine.brow_out, f.eye_up + f.brow_up);
    let turn = DVec2::from_angle(f.fine.brow_tilt.to_radians());
    // The first three lie below, and the last three above them, the other way around.
    let l: [DVec2; 7] = std::array::from_fn(|i| {
        let [u, v] = l[i];
        let even = if i == 3 { v } else { (v + l[6 - i][1]) / 2.0 };
        c + turn.rotate(DVec2::new(u * f.fine.brow_wide, even + (v - even) * f.fine.brow_thick) * k)
    });
    round(&l, 8)
}
fn mouth(f: &Face) -> Vec<DVec2> {
    let (w, z, s, l) = (f.mouth_wide / 2.0, -f.mouth_at * f.chin, f.smile, f.lips);
    if l > 0.0 {
        let p = [[-1.0, 1.0, 0.0], [-0.62, 0.4, 0.95], [-0.24, 0.0, 1.75], [0.0, 0.0, 1.42], [0.24, 0.0, 1.75], [0.62, 0.4, 0.95], [1.0, 1.0, 0.0], [0.55, 0.4, -1.45], [0.0, 0.0, -2.05], [-0.55, 0.4, -1.45]];
        return round(&p.map(|[u, up, t]| DVec2::new(u * w, z + s * up + l * t)), 8);
    }
    let p = [[-1.0, 1.0, 0.0], [-0.5, 0.25, 0.6], [0.0, 0.0, 0.9], [0.5, 0.25, 0.6], [1.0, 1.0, 0.0], [0.5, 0.25, -0.7], [0.0, 0.0, -1.0], [-0.5, 0.25, -0.7]];
    round(&p.map(|[u, up, t]| DVec2::new(u * w, z + s * up + 0.9 * f.fine.line * t)), 8)
}

/// A smooth outline, this much larger all around. It runs either way.
fn grow(l: &[DVec2], by: f64) -> Vec<DVec2> {
    let n = l.len();
    let area: f64 = (0..n).map(|i| l[i].perp_dot(l[(i + 1) % n])).sum();
    (0..n).map(|i| l[i] - (l[(i + 1) % n] - l[(i + n - 1) % n]).normalize_or_zero().perp() * by * area.signum()).collect()
}
fn within(l: &[DVec2], p: DVec2) -> bool {
    let mut inside = false;
    for i in 0..l.len() {
        let (a, b) = (l[i], l[(i + 1) % l.len()]);
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            inside = !inside;
        }
    }
    inside
}

/// How thick an eye piece is, its color, and how far it lies on the seat around the opening.
const PIECE: f64 = 1.6;
const COLOR: f64 = 0.8;
const REST: f64 = 4.0;
/// The magnets that hold it, and where they are.
const SMALL: [f64; 2] = [5.0, 2.0];

/// Eyes whose seat has to lie this much deeper reach around the sides.
const WRAPPED: f64 = 14.0;

/// The flat seat of the eye piece behind the opening at the side where x is
/// positive. The piece is flat, so it prints with its colors on the bed.
pub struct Seat {
    at: DVec3,
    side: DVec3,
    up: DVec3,
    out: DVec3,
    /// How much deeper it had to go, because the skin falls away beside the eye.
    pub sunk: f64,
}
impl Seat {
    pub fn new(f: &Face, s: &Skin, normals: &[DVec3]) -> Self {
        let edge = grow(&eye(f), REST + 0.5);
        let near: Vec<usize> = (0..s.shown.len()).filter(|i| normals[*i].y < 0.0 && s.shown[*i].y < 0.0 && within(&edge, DVec2::new(s.shown[*i].x, s.shown[*i].z))).collect();
        let [a, b, _] = plane(&near.iter().map(|i| s.shown[*i]).collect::<Vec<_>>()).unwrap_or_default();
        let out = DVec3::new(a, -1.0, b).normalize();
        let side = DVec3::Z.cross(out).normalize();
        let c = on_eye(f, [0.0, 0.0]);
        let at = |deep: f64, sunk: f64| Self { sunk, at: DVec3::new(c.x, (deep - c.x * out.x - c.y * out.z) / out.y, c.y), side, up: out.cross(side), out };
        let deep = near.iter().map(|i| s.shown[*i].dot(out)).fold(f64::MAX, f64::min) - f.eye_deep;
        // The magnets reach farther out, where the skin may already fall away.
        let first = at(deep, 0.0);
        let mut spots = first.magnets(f);
        spots.push(first.flat(grow(&eye(f), SMALL[0] / 2.0 + 1.6)[60]));
        let r = SMALL[0] / 2.0 + 1.5;
        let low = (0..s.shown.len()).filter(|i| normals[*i].y < 0.0 && s.shown[*i].y < 0.0).map(|i| s.shown[i] - first.at)
            // Far behind lies the other side of the head, which does not count.
            .filter(|p| p.dot(out) > -40.0 && spots.iter().any(|m| m.distance(DVec2::new(p.dot(side), p.dot(first.up))) < r)).map(|p| p.dot(out)).fold(f64::MAX, f64::min);
        let sunk = (SMALL[1] + 1.0 - low).max(0.0);
        at(deep - sunk, sunk)
    }
    /// Where something drawn on the front of the face lies on the seat.
    fn flat(&self, p: DVec2) -> DVec2 {
        let d = DVec2::new(p.x - self.at.x, p.y - self.at.z);
        let v = DVec3::new(d.x, -(d.x * self.out.x + d.y * self.out.z) / self.out.y, d.y);
        DVec2::new(v.dot(self.side), v.dot(self.up))
    }
    fn place(&self, p: DVec3) -> DVec3 {
        self.at + self.side * p.x + self.up * p.y + self.out * p.z
    }
    /// An outline on the seat made solid, from and to a height above it.
    fn solid(&self, mut l: Vec<DVec2>, from: f64, to: f64, color: u8) -> Result<Manifold, String> {
        if (0..l.len()).map(|i| l[i].perp_dot(l[(i + 1) % l.len()])).sum::<f64>() < 0.0 {
            l.reverse();
        }
        let mut m = from_manifold(&slab(vec![l], from, to, color)?)?;
        m.positions.iter_mut().for_each(|p| *p = self.place(p.as_dvec3()).as_vec3());
        to_manifold(&m)
    }
    /// The middles of the magnets: at the inner corner, below the outer one, where the
    /// lashes do not reach, and below.
    fn magnets(&self, f: &Face) -> Vec<DVec2> {
        let edge = grow(&eye(f), SMALL[0] / 2.0 + 1.6);
        [0, 76, 96].map(|i| self.flat(edge[i])).to_vec()
    }
}
/// How far each corner of the eye lies behind the skin, and the way its piece faces, in
/// degrees to the side and up: inner corner, top, outer corner, bottom.
pub fn eye_depths(f: &Face) -> ([f64; 4], [f64; 2]) {
    let s = skin(f);
    let ns = normals(&s.shown, &s.tris);
    let seat = Seat::new(f, &s, &ns);
    let edge = eye(f);
    let end = |by: fn(&DVec2) -> f64| *edge.iter().max_by(|a, b| by(a).total_cmp(&by(b))).unwrap();
    let deep = [end(|p| -p.x), end(|p| p.y), end(|p| p.x), end(|p| -p.y)].map(|c| {
        let near = (0..s.shown.len()).filter(|i| ns[*i].y < 0.0 && s.shown[*i].y < 0.0).map(|i| s.shown[i]);
        let on = near.min_by(|a, b| DVec2::new(a.x, a.z).distance(c).total_cmp(&DVec2::new(b.x, b.z).distance(c))).unwrap();
        (on - seat.at).dot(seat.out)
    });
    (deep, [seat.out.x.atan2(-seat.out.y).to_degrees(), seat.out.z.asin().to_degrees()])
}
/// The same on the other side of the head.
fn mirrored(m: &Manifold) -> Result<Manifold, String> {
    let mut m = from_manifold(m)?;
    m.positions.iter_mut().for_each(|p| p.x = -p.x);
    m.tris.iter_mut().for_each(|t| t.swap(1, 2));
    to_manifold(&m)
}

/// What is drawn on an eye piece, in the measures of its seat.
struct Drawn {
    iris: Vec<DVec2>,
    /// The dark parts, which carry the holes.
    dark: Vec<Vec<DVec2>>,
    ring: Vec<DVec2>,
    /// The light comes from the same side in both eyes, so there is one list for each.
    shine: [Vec<Vec<DVec2>>; 2],
}
impl Drawn {
    fn new(f: &Face, seat: &Seat) -> Self {
        // Middle and half sizes of the iris, as seen from the front.
        let (c, r) = match f.style {
            Style::Anime => (DVec2::new(-0.06, 0.04), DVec2::new(0.34 * f.eye_wide, 0.56 * f.eye_tall)),
            Style::Doll => (DVec2::new(-0.03, 0.10), DVec2::splat(0.325 * f.eye_wide)),
            Style::Furry => (DVec2::new(0.0, 0.02), DVec2::new(0.36 * f.eye_wide, 0.50 * f.eye_tall)),
        };
        let (c, r) = (on_eye(f, [c.x, c.y]) + f.fine.iris_at, r * f.fine.iris);
        let oval = |c: DVec2, r: DVec2| -> Vec<DVec2> { (0..72).map(|i| c + DVec2::from_angle(i as f64 / 72.0 * std::f64::consts::TAU) * r).collect() };
        let flat = |l: Vec<DVec2>| -> Vec<DVec2> { l.into_iter().map(|p| seat.flat(p)).collect() };
        // The shadow of the lid: the upper part of the iris, with a round lower edge.
        let arc = |i: usize, n: usize| -> f64 { i as f64 / n as f64 };
        let from: f64 = -0.10;
        let mut cap: Vec<DVec2> = (0..=48).map(|i| from + (std::f64::consts::PI - 2.0 * from) * arc(i, 48)).map(|a| c + DVec2::from_angle(a) * r).collect();
        cap.extend((1..24).map(|i| -1.0 + 2.0 * arc(i, 24)).map(|u| c + DVec2::new(u * from.cos(), from.sin() + 0.24 * (1.0 - u * u)) * r));
        // A cat has a slit.
        let pupil = if f.style == Style::Furry { oval(c, DVec2::new(0.25 * f.fine.pupil, 0.80 * f.fine.pupil.min(1.15)) * r) } else { oval(c - DVec2::Y * 0.06 * r.y, DVec2::new(0.42, 0.46) * f.fine.pupil * r) };
        let shine = [1.0, -1.0].map(|way: f64| {
            vec![flat(oval(c + DVec2::new(-0.44 * way, 0.44) * r, DVec2::new(0.23, 0.21) * f.fine.shine * r)), flat(oval(c + DVec2::new(0.42 * way, -0.50) * r, DVec2::new(0.12, 0.11) * f.fine.shine * r))]
        });
        Self { iris: flat(oval(c, r * 0.93)), ring: flat(oval(c, r)), dark: vec![flat(cap), flat(pupil)], shine }
    }
}

/// The middles of the holes to see through, on the seat of one eye. They keep
/// inside the dark parts, where nobody notices them.
fn holes(f: &Face, seat: &Seat, drawn: &Drawn, other: bool) -> Vec<DVec2> {
    let open: Vec<DVec2> = eye(f).into_iter().map(|p| seat.flat(p)).collect();
    let step = DVec2::new(f.hole_step, f.hole_step * 0.75f64.sqrt());
    let n = (0.8 * f.eye_wide / step.y) as i32;
    let good = |p: &DVec2| {
        (0..12).map(|i| *p + DVec2::from_angle(i as f64 / 12.0 * std::f64::consts::TAU) * (f.hole / 2.0 + 0.45)).all(|q| {
            within(&open, q) && drawn.dark.iter().any(|d| within(d, q)) && !drawn.shine[other as usize].iter().any(|d| within(d, q))
        })
    };
    let row = |j: i32| (-n..=n).map(move |i| DVec2::new(i as f64 + 0.5 * (j & 1) as f64, j as f64) * step);
    (-n..=n).flat_map(row).filter(good).collect()
}

/// The middle of each hole in both eye pieces, and the way it runs to the front.
pub fn peepholes(f: &Face) -> Vec<(DVec3, DVec3)> {
    let s = skin(f);
    let seat = Seat::new(f, &s, &normals(&s.shown, &s.tris));
    let drawn = Drawn::new(f, &seat);
    let across = DVec3::new(-1.0, 1.0, 1.0);
    let of = |other: bool, turn: DVec3| -> Vec<(DVec3, DVec3)> { holes(f, &seat, &drawn, other).into_iter().map(|p| (seat.place(p.extend(-PIECE / 2.0)) * turn, seat.out * turn)).collect() };
    [of(false, DVec3::ONE), of(true, across)].concat()
}

pub struct Built {
    pub parts: Vec<(&'static str, TriMesh)>,
    /// Which piece of the front each of them is let into, when that is cut.
    pub into: Vec<usize>,
    /// The rod of the hinge, to the back and up.
    pub axis: DVec2,
    /// Where the front of the eye piece looks to at the side where x is positive.
    pub seat_out: DVec3,
    /// Around the outside where that is most.
    pub around: f64,
    /// All openings for air but the one for the neck.
    pub air: Vec<Air>,
    /// How long and wide the opening of a shell without a seam is, and how much room it leaves
    /// around the head that goes through.
    pub way_in: Option<[f64; 3]>,
    /// How many places have a peg, when it is cut for the bed.
    pub pegs: usize,
    /// The pins below the ears of an animal, from end to end.
    pub pins: Vec<(DVec3, DVec3)>,
}

impl Built {
    /// How far around the thickest upright neck is that the closed head leaves room for,
    /// measured on the finished halves.
    pub fn neck_room(&self) -> f64 {
        // The lower edge is never above this, however wide the opening is.
        const LOW: f64 = -15.0;
        let mut low = vec![];
        for (_, m) in self.parts.iter().filter(|p| p.0 == "Front" || p.0 == "Back") {
            for t in &m.tris {
                let [a, b, c] = t.map(|i| m.positions[i as usize].as_dvec3());
                if a.z.min(b.z).min(c.z) > LOW {
                    continue;
                }
                // Along the edges too, as cut faces have long ones.
                for (a, b) in [(a, b), (b, c), (c, a)] {
                    let n = (a.distance(b) / 1.5).ceil().max(1.0) as usize;
                    low.extend((0..n).map(|i| a.lerp(b, i as f64 / n as f64)).filter(|p| p.z < LOW));
                }
            }
        }
        // The neck ends where the edge is, so what is well above the edge there does not count.
        let strip = |p: &DVec3| (p.y / 4.0).round() as i64;
        let mut edge = std::collections::HashMap::new();
        for p in &low {
            let e = edge.entry(strip(p)).or_insert(f64::MAX);
            *e = p.z.min(*e);
        }
        low.retain(|p| p.z < edge[&strip(p)] + 6.0);
        let r = (0..=20).map(|c| 2.0 * c as f64 - 5.0).map(|c| low.iter().map(|p| p.x.hypot(p.y - c)).fold(f64::MAX, f64::min)).fold(0.0, f64::max);
        r * std::f64::consts::TAU
    }
}

/// How much higher the lower edge has to be along the head, so that the neck has room.
/// Only as much as is needed, in one even curve.
fn for_neck(f: &Face, inside: &[Vec3], line: &Line) -> Line {
    let r = f.neck / std::f64::consts::TAU + 1.0;
    let low: Vec<DVec3> = inside.iter().map(|p| p.as_dvec3()).filter(|p| p.z < -0.35 * f.chin && p.z > line.at(p.y)).collect();
    const STEP: f64 = 2.0;
    let (from, n) = (-f.front, ((f.front + f.back) / STEP) as usize);
    // The neck may stand anywhere from below the ears to a little behind them.
    let need = |c: f64| {
        let mut up = vec![0.0f64; n + 1];
        for p in low.iter().filter(|p| p.x * p.x + (p.y - c).powi(2) < r * r) {
            let i = ((p.y - from) / STEP).round().clamp(0.0, n as f64) as usize;
            up[i] = up[i].max(p.z - line.at(p.y));
        }
        up
    };
    let most = |up: &[f64]| up.iter().copied().fold(0.0, f64::max);
    let up = (0..=15).map(|i| need(2.0 * i as f64)).min_by(|a, b| most(a).total_cmp(&most(b))).unwrap();
    let most_up = most(&up);
    // The jaw line rises over as long a way as it can, and the back stays level.
    let start = -0.72 * f.front;
    let rise = |y: f64, long: f64| most_up * ease((y - start) / long);
    let y = |i: usize| from + STEP * i as f64;
    let enough = |long: f64| up.iter().enumerate().all(|(i, u)| *u <= rise(y(i) - STEP / 2.0, long) + 0.05);
    let long = (0..=60).map(|i| 140.0 - 2.0 * i as f64).find(|l| enough(*l)).unwrap_or(20.0);
    Line::new(&(0..=n).map(|i| [y(i), rise(y(i), long)]).collect::<Vec<_>>())
}

/// The parts, where they are when worn.
pub fn build(f: &Face, colors: [u8; 6]) -> Result<Built, String> {
    build_for(f, &Wearer::default(), colors)
}
/// The same with a wearer whose head the pegs of a cut head keep clear of. Halves that
/// are cut come as several parts with the same name.
pub fn build_for(f: &Face, w: &Wearer, colors: [u8; 6]) -> Result<Built, String> {
    let [skin_color, dark, white, iris, lips, brows] = colors;
    let s = skin(f);
    let (np, ns) = (normals(&s.plain, &s.tris), normals(&s.shown, &s.tris));
    let outside = solid(&s.shown, &s.tris, skin_color)?;
    let inside = solid(&moved(&s.plain, &np, -f.wall), &s.tris, skin_color)?;
    let layer = |out: f64, deep: f64, color: u8| -> Result<Manifold, String> {
        Ok(solid(&moved(&s.shown, &ns, out), &s.tris, color)?.difference(&solid(&moved(&s.shown, &ns, -deep), &s.tris, color)?))
    };
    let both = |l: Vec<DVec2>, color: u8| -> Result<Manifold, String> { Ok(through(other_side(&l), 0.0, color)?.union(&through(l, 0.0, color)?)) };

    let mut shell = outside.difference(&inside);
    // Open below, along the line of the jaw: from behind the chin up to the ears.
    let jaw: Vec<[f64; 2]> = Outline::of(f).jaw.iter().map(|[v, h]| [-reach(f, *h, *v), h * (f.crown + f.chin) - f.chin]).collect();
    let line = Line::new(&jaw);
    let (from, to) = (jaw[0][0], jaw[jaw.len() - 1][0]);
    let higher = for_neck(f, &from_manifold(&inside)?.positions, &line);
    let most = f.cover == Cover::Most;
    let rims = from_manifold(&inside)?.positions;
    let edge = |y: f64, k: f64| {
        let z = line.at(y) + higher.at(y);
        let up = |to: f64, from: f64, long: f64| z + (to * f.chin - z).max(0.0) * ease((y - from) / long);
        match f.cover {
            Cover::Full => z,
            // It ends below the ears, and leaves no corner behind them.
            Cover::Half => up(-0.36, 6.0, 26.0),
            // And here below the back of the head, or nobody could get into it.
            Cover::Most => up(-0.24 + 0.16 * k, 24.0 - 42.0 * k, 46.0),
        }
    };
    // As much more open as the head needs to come in.
    let mut ways: Vec<(f64, [f64; 3])> = vec![];
    if most {
        for k in (0..=8).map(|k| k as f64 / 8.0) {
            ways.push((k, work::way_in(w, &rims, &|y| edge(y, k))));
            if ways[ways.len() - 1].1[2] >= 0.0 {
                break;
            }
        }
    }
    let way = ways.into_iter().max_by(|a, b| a.1[2].total_cmp(&b.1[2]));
    let line = |y: f64| edge(y, way.map_or(0.0, |w| w.0));
    let mut below: Vec<DVec2> = (0..=160).map(|i| from + (to - from) * (i as f64 / 160.0).powf(1.4)).map(|y| DVec2::new(y, line(y))).collect();
    below.extend([DVec2::new(to, -2.0 * f.chin), DVec2::new(from, -2.0 * f.chin)]);
    below.reverse();
    let hole = bar(below, true, -300.0, 300.0, skin_color)?;
    // Below the chin the cut meets the wall at a flat angle. What would be a sharp lip goes.
    let raised = |by: f64| hole.translate(0.0, 0.0, by);
    let mut lip = from_manifold(&inside.intersection(&raised(1.25)).difference(&raised(1.2)).intersection(&bar(vec![DVec2::new(-300.0, -300.0), DVec2::new(-0.35 * f.front, -300.0), DVec2::new(-0.35 * f.front, 300.0), DVec2::new(-300.0, 300.0)], true, -300.0, 300.0, skin_color)?))?;
    lip.positions.iter_mut().filter(|p| (p.z as f64) < line(p.y as f64) + 1.225).for_each(|p| p.z -= 3.0);
    shell = shell.difference(&hole).difference(&to_manifold(&lip)?);
    let mut airs = vec![];
    let mut ear_points: Vec<DVec3> = vec![];
    if f.ears > 0.0 && f.style != Style::Furry {
        let ear = ears(f, &s, &np, skin_color)?;
        ear_points = from_manifold(&ear)?.positions.iter().map(|p| lean(p.as_dvec3(), 1.0)).collect();
        shell = shell.union(&ear.difference(&inside));
    }
    // Each eye is open. Behind it is a flat seat that the eye piece lies on.
    let seat = Seat::new(f, &s, &ns);
    let magnets = seat.magnets(f);
    let flat = |l: Vec<DVec2>| -> Vec<DVec2> { l.into_iter().map(|p| seat.flat(p)).collect() };
    let rest = flat(grow(&eye(f), REST));
    let disk = |c: &DVec2, r: f64, from: f64, to: f64, color: u8| seat.solid(circle(*c, r), from, to, color);
    let mut rim = seat.solid(rest.clone(), 0.0, 60.0, skin_color)?;
    for c in &magnets {
        rim = rim.union(&disk(c, SMALL[0] / 2.0 + 1.5, 0.0, 60.0, skin_color)?);
    }
    let mut pockets = disk(&magnets[0], SMALL[0] / 2.0 + 0.1, -1.0, SMALL[1] + 0.2, skin_color)?;
    for c in &magnets[1..] {
        pockets = pockets.union(&disk(c, SMALL[0] / 2.0 + 0.1, -1.0, SMALL[1] + 0.2, skin_color)?);
    }
    let rim = rim.intersection(&outside);
    // Where the wall bends back behind the seat, the piece gets a flat bed. The seat
    // lies deep enough that the skin before it stays.
    let mut bed = seat.solid(flat(grow(&eye(f), REST + 0.4)), -8.0, 0.0, skin_color)?;
    for c in &magnets {
        bed = bed.union(&disk(c, SMALL[0] / 2.0 + 1.9, -8.0, 0.0, skin_color)?);
    }
    pockets = pockets.union(&bed);
    shell = shell.union(&rim).union(&mirrored(&rim)?);
    shell = shell.difference(&both(eye(f), skin_color)?).difference(&pockets).difference(&mirrored(&pockets)?);

    // The eye pieces: dark through and through where the holes are, so that no
    // light color dazzles from inside.
    let drawn = Drawn::new(f, &seat);
    let piece = |other: bool| -> Result<[Manifold; 3], String> {
        let mut plate = seat.solid(rest.clone(), -PIECE, 0.0, white)?;
        let thick = SMALL[1] + 0.2 + 0.6;
        for c in &magnets {
            plate = plate.union(&disk(c, SMALL[0] / 2.0 + 1.5, -thick, 0.0, white)?);
        }
        for c in &magnets {
            plate = plate.difference(&disk(c, SMALL[0] / 2.0 + 0.1, -thick - 1.0, -0.6, white)?);
        }
        // These reach past the front, so that no two faces are cut where they lie on each other.
        let on = |l: &Vec<DVec2>, deep: f64, color: u8| seat.solid(l.clone(), -deep, 1.0, color);
        let shines = &drawn.shine[other as usize];
        let shine = on(&shines[0], COLOR, white)?.union(&on(&shines[1], COLOR, white)?);
        let deep = on(&drawn.dark[0], PIECE + 2.0, dark)?.union(&on(&drawn.dark[1], PIECE + 2.0, dark)?);
        let ring = on(&drawn.ring, COLOR, dark)?;
        let inner = on(&drawn.iris, COLOR + 0.5, iris)?;
        let mut black = plate.intersection(&ring.difference(&inner).union(&deep)).difference(&shine);
        let tint = plate.intersection(&ring.intersection(&inner)).difference(&deep).difference(&shine);
        let list = holes(f, &seat, &drawn, other);
        if !list.is_empty() {
            let l: Loops = list.iter().map(|c| (0..12).map(|i| *c + DVec2::from_angle(i as f64 / 12.0 * std::f64::consts::TAU) * f.hole / 2.0).collect()).collect();
            let mut m = from_manifold(&slab(l, -PIECE - 3.0, 2.0, dark)?)?;
            m.positions.iter_mut().for_each(|p| *p = seat.place(p.as_dvec3()).as_vec3());
            black = black.difference(&to_manifold(&m)?);
        }
        // What is left is white: the plate, and the shine on top of the dark.
        let colored = ring.union(&deep).difference(&shine);
        Ok([plate.difference(&colored), black, tint])
    };
    let (one, two) = (piece(false)?, piece(true)?);
    let [base, black, blue] = [0, 1, 2].map(|i| mirrored(&two[i]).map(|m| one[i].union(&m)));
    let (base, black, blue) = (base?, black?, blue?);

    let lines = layer(1.4, 1.0, dark)?.intersection(&both(lashes(f), dark)?);
    let lines = lines.difference(&both(eye(f), dark)?);
    let brow = layer(0.6, 1.0, brows)?.intersection(&both(brow(f), brows)?).difference(&lines);
    let mouth = layer(if f.lips > 0.0 { 0.15 } else { 0.4 }, 0.9, lips)?.intersection(&through(mouth(f), 0.55 * f.front, lips)?);
    let (lines, brow, mouth) = if f.style == Style::Furry {
        // The mouth is open, for air: above it follows the pads, below it is one bow.
        let (w, z) = (f.mouth_wide / 2.0, -f.mouth_at * f.chin);
        let edge = |i: i32, way: f64| {
            let u = i as f64 / 24.0;
            let x = u * w;
            let up = if way > 0.0 { Details::mouth_up(f, x, 0.60) } else { f.smile * (0.12 + 0.88 * u.powi(2)) };
            DVec2::new(x, z + up + way * f.mouth_open / 2.0 * (1.0 - u * u).max(0.0).powf(0.7))
        };
        let open: Vec<DVec2> = (-24..24).map(|i| edge(i, -1.0)).chain((-23..=24).rev().map(|i| edge(i, 1.0))).collect();
        airs.push(Air { at: DVec3::new(0.0, -f.front, z), area: area(&open), place: Place::Mouth });
        shell = shell.difference(&through(open, 0.45 * f.front, skin_color)?);
        // Whiskers go into three holes on each side.
        for [x, up] in [[0.44, 7.0], [0.62, 11.5], [0.78, 7.5]] {
            let c = DVec2::new(x * f.muzzle_wide, z + f.mouth_open / 2.0 + up * f.size());
            shell = shell.difference(&both(circle(c, 1.0), skin_color)?);
        }
        let nose = layer(0.5, 1.0, lips)?.intersection(&through(leather(f), 0.55 * f.front, lips)?);
        shell = shell.difference(&lines).difference(&nose);
        (lines, Manifold::empty(), nose)
    } else {
        shell = shell.difference(&lines).difference(&brow).difference(&mouth);
        let mouth = if f.parted {
            // Between the lips, where it is dark anyway. A mouth that is only a line is open as a whole.
            let gap = parted(f);
            airs.push(Air { at: DVec3::new(0.0, -f.front, -f.mouth_at * f.chin), area: area(&gap), place: Place::Mouth });
            let gap = through(gap, 0.45 * f.front, skin_color)?;
            shell = shell.difference(&gap);
            if f.lips > 0.0 { mouth.difference(&gap) } else { Manifold::empty() }
        } else {
            mouth
        };
        (lines, brow, mouth)
    };
    for side in [1.0, -1.0] {
        let n = holes(f, &seat, &drawn, side < 0.0).len() as f64;
        airs.push(Air { at: seat.at * DVec3::new(side, 1.0, 1.0), area: n * std::f64::consts::PI * f.hole * f.hole / 4.0, place: Place::Eyes });
    }

    // The ears of an animal stand on top. They are printed on their own and put on with pins.
    let mut on_top = Manifold::empty();
    let mut rods = vec![];
    if f.ears > 0.0 && f.style == Style::Furry {
        for (ear, pins, holes) in cat_ears(f, &s, skin_color)? {
            for one in pins.decompose() {
                // Through the middle of the first and the last ring of corners.
                let m = from_manifold(&one)?;
                let (low, high) = m.positions.iter().map(|p| p.z as f64).fold((f64::MAX, f64::MIN), |(a, b), z| (a.min(z), b.max(z)));
                let ring = |z: f64| {
                    let l: Vec<DVec3> = m.positions.iter().map(|p| p.as_dvec3()).filter(|p| (p.z - z).abs() < 3.0).collect();
                    l.iter().sum::<DVec3>() / l.len().max(1) as f64
                };
                rods.push((ring(low), ring(high)));
            }
            on_top = on_top.union(&ear.difference(&outside)).union(&pins.intersection(&outside.union(&ear)).difference(&inside));
            shell = shell.difference(&holes);
        }
    }

    // Front and back. It is all turned until the seam is upright, and back after.
    let turned = |m: &Manifold, way: f64| m.rotate(way * LEAN, 0.0, 0.0);
    let upright = |l: &[DVec3]| -> Vec<DVec3> { l.iter().map(|p| lean(*p, 1.0)).collect() };
    let su = Skin { plain: upright(&s.plain), shown: upright(&s.shown), tris: s.tris.clone() };
    let up_normals = upright(&np);
    // Where the seam meets the lower edge. What holds the magnets has to stay above it.
    let edge = (0..=120).map(|i| lean(DVec3::new(0.0, i as f64, line(i as f64)), 1.0)).min_by(|a, b| (a.y - f.seam).abs().total_cmp(&(b.y - f.seam).abs())).map_or(-f.chin, |p| p.z);
    let (inside_up, outside_up) = (turned(&inside, 1.0), turned(&outside, 1.0));
    let sh = work::Shell { f, s: &su, np: &up_normals, inside: &inside_up, outside: &outside_up, edge, color: skin_color };

    // What holes and pegs keep away from.
    let mut busy: work::Busy = work::posts(f, &su.plain, &up_normals, edge)?.iter().flat_map(|p| [1.0, -1.0].map(|x| (p.middle * DVec3::new(x, 1.0, 1.0), p.r + 13.0))).collect();
    let eyes = eye(f);
    let c = eyes.iter().sum::<DVec2>() / eyes.len() as f64;
    let mut front_ends: Vec<DVec3> = vec![];
    for x in [1.0, -1.0] {
        busy.push((lean(seat.at * DVec3::new(x, 1.0, 1.0), 1.0), eyes.iter().map(|p| p.distance(c)).fold(0.0, f64::max) + REST + 2.0));
        // From below the eye piece to above the brow.
        let around = grow(&eyes, REST + SMALL[0] + 4.0);
        front_ends.extend(s.shown.iter().filter(|p| p.y < 0.0 && p.x * x > 0.0 && within(&around, DVec2::new(p.x.abs(), p.z))).map(|p| lean(*p, 1.0)));
    }
    let hinge = rod(f, &su);
    if f.cover == Cover::Full && f.opens == Opens::Hinge {
        busy.extend((-2..=2).map(|i| (DVec3::new(11.0 * i as f64, hinge.x, hinge.y), 26.0)));
    }
    let foot = lean(cat_foot(f, &s)?, 1.0);
    let cat = f.style == Style::Furry && f.ears > 0.0;
    if cat {
        busy.extend([1.0, -1.0].map(|x| (foot * DVec3::new(x, 1.0, 1.0), 48.0 * f.ears * f.size())));
    }

    // Where it is cut for the bed. It is settled first, so that nothing else gets in the way.
    let halves: &[bool] = match f.cover { Cover::Full => &[true, false], _ => &[true] };
    let span = |l: &mut dyn Iterator<Item = f64>| l.fold([f64::MAX, f64::MIN], |[a, b], v| [a.min(v), b.max(v)]);
    let eyes_high = span(&mut front_ends.iter().map(|p| p.z));
    let eyes_wide = span(&mut front_ends.iter().map(|p| p.x.abs()));
    let brow_top = lean(DVec3::new(0.0, -0.9 * f.front, self::brow(f).iter().map(|p| p.y).fold(f.eye_up + f.brow_up + 0.16 * f.eye_wide, f64::max) + 3.0), 1.0).z.max(eyes_high[1]);
    let hair = lean(DVec3::new(0.0, -0.9 * f.front, work::hairline(f, 0.0)), 1.0).z + 3.0;
    let ear = lean(DVec3::new(0.0, EAR.x, EAR.y + f.fine.ear_up), 1.0).z;
    let has_front = |front: bool| front || f.cover == Cover::Most;
    let held: Vec<(DVec3, f64)> = work::posts(f, &su.plain, &up_normals, edge)?.iter().map(|p| (p.middle, p.r + 9.0)).collect();
    let plans: Vec<_> = halves.iter().map(|front| {
        let bed = f.bed?;
        let mut points: Vec<DVec3> = s.shown.iter().filter(|p| p.z > line(p.y)).map(|p| lean(*p, 1.0)).filter(|p| f.cover == Cover::Most || (p.y < f.seam) == *front).collect();
        if has_front(*front) && f.ears > 0.0 && !cat {
            points.extend(&ear_points);
        }
        if f.cover == Cover::Full && f.opens == Opens::Hinge {
            points.extend([-25.0, 25.0].into_iter().flat_map(|x| [-1.0, 1.0].map(|y| DVec3::new(x, hinge.x + BARREL * y, hinge.y + BARREL))));
        }
        // What reaches past the seam.
        let past = match (f.closing, front) { _ if f.cover != Cover::Full => 0.0, (Closing::Latches, false) => -17.0, (Closing::Screws, true) => 15.0, (_, true) => 4.5, _ => 0.0 };
        points.extend(held.iter().flat_map(|(p, _)| [-1.0, 1.0].map(|x| DVec3::new(p.x * x, f.seam + past, p.z))));
        let cost = |axis: usize, at: f64, r: &work::Region| -> Option<f64> {
            if axis == 1 {
                // Between front and back there is a seam already, but for a shell without one.
                // Right behind the ears hair covers it.
                let ears = f.ears > 0.0 && (EAR.x - 26.0 * f.ears..f.seam).contains(&at) && r.near_z(ear);
                return (f.cover == Cover::Most && !ears && at > -0.45 * f.front && !(cat && (at - foot.y).abs() < 40.0 * f.ears * f.size() && r.near_z(foot.z))).then_some(if at >= f.seam { 5.0 } else { 90.0 });
            }
            if axis == 0 {
                if held.iter().any(|(p, d)| (at.abs() - p.x).abs() < *d && r.near_z(p.z)) || cat && (at.abs() - foot.x).abs() < 46.0 * f.ears * f.size() && r.near_z(foot.z) {
                    return None;
                }
                let hinged = f.cover == Cover::Full && f.opens == Opens::Hinge && at.abs() < 34.0 && r.near_z(hinge.y);
                if hinged || f.cover == Cover::Half && at.abs() < f.band / 2.0 + 14.0 && r.near_z(f.crown) {
                    return None;
                }
                if !has_front(*front) {
                    return Some(10.0);
                }
                // On the face it cuts nose and mouth, or an eye, unless it is all above.
                if r.above(hair) { return Some(5.0) }
                (at.abs() < eyes_wide[0] - 4.0 || at.abs() > eyes_wide[1] + 4.0 || r.above(eyes_high[1])).then_some(if r.above(brow_top) { 60.0 } else { 250.0 })
            } else {
                let pole = f.cover == Cover::Full && f.opens == Opens::Hinge && at > hinge.y - 34.0;
                if pole || held.iter().any(|(p, d)| (at - p.z).abs() < *d) || cat && has_front(*front) && at > foot.z - 34.0 * f.ears * f.size() {
                    return None;
                }
                if f.cover == Cover::Half && at > ear + 32.0 * f.ears && at < ear + 32.0 * f.ears + f.band + 24.0 || f.cover == Cover::Half && at > f.crown - 14.0 {
                    return None;
                }
                if !has_front(*front) {
                    return Some(0.0);
                }
                if at > eyes_high[0] - 3.0 && at < eyes_high[1] + 3.0 {
                    return None;
                }
                let ears = if f.ears > 0.0 && !cat && (at - ear).abs() < 33.0 * f.ears { 80.0 } else { 0.0 };
                Some(ears + if at > hair { 0.0 } else if at > brow_top { 40.0 } else { 220.0 })
            }
        };
        // What fits as it is stays whole. Pieces get more room, for what is added to them.
        let whole = lie(&points, bed - DVec3::splat(1.5)).1 == 0.0;
        Some(if whole { (vec![], vec![]) } else { work::plan(&points, bed - DVec3::splat(6.0), &cost) })
    }).collect();

    // Air, bands and the wig line go into the shell while it is one.
    if f.wig != Wig::None && !cat {
        let (on, off) = work::wig(f, &s, &ns, &outside, skin_color)?;
        shell = shell.union(&Manifold::batch_union(&on)).difference(&Manifold::batch_union(&off));
    }
    if f.vents {
        let keep = |p: DVec3| {
            let half = usize::from(p.y > f.seam && halves.len() > 1);
            (f.cover == Cover::Most || (p.y - f.seam).abs() > 12.0)
                && busy.iter().all(|(c, r)| c.distance(p) > r - 4.0)
                && plans[half.min(plans.len() - 1)].as_ref().is_none_or(|(cuts, _)| !work::beside_cut(cuts, p, 13.0))
                && (f.cover != Cover::Half || p.y < f.seam - 20.0)
        };
        let (list, cut) = work::vents(f, &s, &ns, &line, &keep, skin_color)?;
        // The numbers inside the pieces keep away from the holes.
        busy.extend(list.iter().map(|a| (lean(a.at, 1.0), 5.0)));
        airs.extend(list);
        if let Some(cut) = cut {
            shell = shell.difference(&cut);
        }
    }

    let whole = turned(&shell, 1.0);
    let (front, back) = if most { (whole, Manifold::empty()) } else { whole.split_by_plane([0.0, -1.0, 0.0], -f.seam) };
    let halves = match f.cover {
        Cover::Full => work::join(&sh, [front, back])?.to_vec(),
        Cover::Most => vec![front],
        Cover::Half => vec![work::bands(&sh, front)?],
    };
    let sits = if f.bed.is_some() { seated(f, w).0 } else { DVec2::ZERO };
    let square = w.square().unwrap_or(2.4);
    let free = |p: DVec3| w.outside(square, lean(p, -1.0) - DVec3::new(0.0, sits.x, sits.y));
    let mut pegs = vec![];
    let mut skins: Vec<(&'static str, u8, usize, Manifold)> = vec![];
    // The parts of the front, and which piece of it is the first in each.
    let mut fronts: Vec<(usize, &work::Region)> = vec![];
    for (i, half) in halves.into_iter().enumerate() {
        // Where cuts graze each other, specks without any volume can be left.
        let mut all = half.decompose();
        all.retain(|p| p.volume() > 5.0);
        if all.len() != 1 {
            return Err("The head would come apart with these settings. Change the last one back, or make the opening for the neck smaller.".into());
        }
        let half = all.remove(0);
        let pieces = match &plans[i] {
            Some((cuts, regions)) if !cuts.is_empty() => {
                let (pieces, more) = work::cut(&sh, half, ['F', 'B'][i], (cuts, regions), &busy, &free)?;
                pegs.extend(more);
                if i == 0 {
                    fronts = regions.iter().enumerate().filter_map(|(r, region)| Some((pieces.iter().position(|p| p.0 == r)?, region))).collect();
                }
                pieces.into_iter().map(|p| p.1).collect()
            }
            _ => vec![half],
        };
        skins.extend(pieces.iter().map(|p| (["Front", "Back"][i], skin_color, 0, turned(p, -1.0))));
    }
    let mut parts = Vec::new();
    let count = pegs.len();
    let pegs = turned(&Manifold::batch_union(&pegs), -1.0);
    let mut all = skins;
    // What is let into the front is cut with it.
    for (name, color, m) in [("Lashes", dark, lines), ("Brows", brows, brow), (if f.style == Style::Furry { "Nose" } else { "Mouth" }, lips, mouth)] {
        if fronts.len() < 2 {
            all.push((name, color, 0, m));
            continue;
        }
        let up = turned(&m, 1.0);
        for (piece, region) in &fronts {
            let m = region.of(&up);
            if m.volume() > 0.05 {
                all.push((name, color, *piece, turned(&m, -1.0)));
            }
        }
    }
    all.extend([("Eyes", white, 0, base), ("Eye darks", dark, 0, black), ("Iris", iris, 0, blue), ("Ears", skin_color, 0, on_top), ("Pegs", skin_color, 0, pegs)]);
    let mut into = vec![];
    for (name, color, piece, m) in all {
        if m.is_empty() {
            continue;
        }
        let mut mesh = from_manifold(&m)?;
        // New faces of a cut have no color yet.
        mesh.colors.fill(rgba(color));
        parts.push((name, mesh));
        into.push(piece);
    }
    Ok(Built { parts, into, axis: axis(f, &s), seat_out: seat.out, around: around(&s), air: airs, way_in: way.map(|w| w.1), pegs: count, pins: rods })
}

fn area(l: &[DVec2]) -> f64 {
    (0..l.len()).map(|i| l[i].perp_dot(l[(i + 1) % l.len()])).sum::<f64>().abs() / 2.0
}
/// The opening between the lips.
fn parted(f: &Face) -> Vec<DVec2> {
    let (w, z) = (f.mouth_wide / 2.0, -f.mouth_at * f.chin);
    let (long, high) = if f.lips > 0.0 { (0.66, 0.34 * f.lips) } else { (0.95, 1.25 * f.fine.line.max(1.0)) };
    let edge = |i: i32, way: f64| {
        let u = i as f64 / 16.0;
        DVec2::new(u * long * w, z + f.smile * (u * long).powi(2) + way * high * (1.0 - u * u).max(0.0).sqrt())
    };
    (-16..16).map(|i| edge(i, -1.0)).chain((-15..=16).rev().map(|i| edge(i, 1.0))).collect()
}

/// The middle of the ears, to the back and up.
pub const EAR: DVec2 = DVec2::new(4.0, -39.0);

/// How far the seam leans back toward the neck.
const LEAN: f64 = 8.0;
/// Turned about the point between the eyes, so that the leaning seam is upright, or back.
fn lean(p: DVec3, way: f64) -> DVec3 {
    let q = DVec2::from_angle((way * LEAN).to_radians()).rotate(DVec2::new(p.y, p.z));
    DVec3::new(p.x, q.x, q.y)
}

/// Plain ears that lie along the side of the head, wherever that leans or turns.
fn ears(f: &Face, s: &Skin, np: &[DVec3], color: u8) -> Result<Manifold, String> {
    let (ways, tris) = ball(40);
    let size = f.ears * DVec3::new(8.5, 18.5, 30.0);
    let at = DVec2::new(EAR.x, EAR.y + f.fine.ear_up);
    let (off, back_by) = (0.20 + f.fine.ear_out.to_radians().tan(), 0.16 + f.fine.ear_lean.to_radians().tan());
    // The plane that touches the skin where the ear is.
    let under: Vec<usize> = (0..s.plain.len()).filter(|i| s.plain[*i].x > 0.0 && ((s.plain[*i].y - at.x) / size.y).hypot((s.plain[*i].z - at.y) / size.z) < 0.9).collect();
    if under.is_empty() {
        return Err("The head has no place for its ears.".into());
    }
    let out = under.iter().map(|i| np[*i]).sum::<DVec3>().normalize();
    let far = under.iter().map(|i| s.plain[*i].dot(out)).fold(f64::MIN, f64::max);
    let up = (DVec3::Z - out * out.z).normalize();
    let back = up.cross(out);
    let back = if back.y < 0.0 { -back } else { back };
    let middle = DVec3::new((far - at.x * out.y - at.y * out.z) / out.x, at.x, at.y);
    let place = |way: &DVec3, side: f64| {
        let (a, b) = (way.y, way.z);
        let r = a.hypot(b);
        // A raised edge around a hollow, which is deepest before the middle, with a fold in it.
        let relief = if way.x > 0.0 { 0.34 * bump(r - 0.80, 0.16) + 0.16 * bump(r - 0.46, 0.13) * (0.5 + 0.5 * b) - 0.95 * bump((a + 0.16).hypot(0.75 * (b + 0.16)), 0.42) } else { 0.0 };
        let p = DVec3::new(way.x + relief * way.x.max(0.0).sqrt(), a, b) * size;
        // Standing off a little at the rear edge, leaning back at the top, and narrower below.
        let p = DVec3::new(p.x + off * p.y, p.y + back_by * p.z, p.z);
        let p = if b < 0.0 { DVec3::new(p.x, p.y * (1.0 + b * 0.30), p.z) } else { p };
        let p = middle + out * (p.x + 2.0) + back * p.y + up * p.z;
        DVec3::new(p.x * side, p.y, p.z)
    };
    let one = |side: f64| -> Result<Manifold, String> {
        let mut points: Vec<DVec3> = ways.iter().map(|w| place(w, side)).collect();
        // Large ones move forward, so that the seam passes behind them.
        let last = points.iter().map(|p| lean(*p, 1.0).y).fold(f64::MIN, f64::max);
        let by = (last - f.seam + 1.5).max(0.0) / LEAN.to_radians().cos();
        points.iter_mut().for_each(|p| p.y -= by);
        let tris: Vec<[u32; 3]> = tris.iter().map(|t| if side > 0.0 { *t } else { [t[0], t[2], t[1]] }).collect();
        solid(&points, &tris, color)
    };
    Ok(one(1.0)?.union(&one(-1.0)?))
}

/// Where the ears of an animal stand, at the side where x is positive.
fn cat_foot(f: &Face, s: &Skin) -> Result<DVec3, String> {
    let spot = DVec2::new(0.55 * f.fine.ear_apart * f.half, -0.06 * f.front);
    let far = |p: &DVec3| DVec2::new(p.x, p.y).distance_squared(spot);
    s.plain.iter().filter(|p| p.z > 0.4 * f.crown).min_by(|a, b| far(a).total_cmp(&far(b))).copied().ok_or("The head has no top.".into())
}

/// Pointed ears for the top of the head, each with its pins and the holes for them.
/// They reach into the head, where the skin cuts them off.
fn cat_ears(f: &Face, s: &Skin, color: u8) -> Result<Vec<(Manifold, Manifold, Manifold)>, String> {
    let k = f.ears * f.size();
    let (wide, tall, deep) = (41.0 * k, 78.0 * k, 4.0 * k);
    let foot = cat_foot(f, s)?;
    // Leaning out, and opening to the front and a little to the side.
    let (lean, turn) = ((20.0 + f.fine.ear_lean).to_radians(), (24.0 + f.fine.ear_out).to_radians());
    let up = DVec3::new(lean.sin(), 0.0, lean.cos());
    let ahead = DVec3::new(turn.sin(), -turn.cos(), 0.0);
    let ahead = (ahead - up * ahead.dot(up)).normalize();
    let side = ahead.cross(up);
    // Curved like a bowl, deepest in the middle.
    let bowl = |u: f64, w: f64| -0.72 * w * (1.0 - u * u);
    let from = -0.36;
    let place = |u: f64, w: f64, v: f64, t: f64| foot + side * (u * w) + ahead * (bowl(u, w) + 0.36 * wide + v) + up * (t * tall);
    let (ways, tris) = ball(48);
    let points: Vec<DVec3> = ways.iter().map(|way| {
        let r = way.x.hypot(way.y).max(1e-9);
        let t = from + (1.0 - from) * (way.z.clamp(-1.0, 1.0).asin() / std::f64::consts::PI + 0.5);
        let x = t.max(0.0);
        // Straight sides that bend in to a soft tip.
        let close = if way.z < 0.0 { (r * 4.0).min(1.0) } else { 1.0 };
        let w = wide * (1.0 - x.powf(1.35)).max(0.0).powf(0.80) * close;
        let d = deep * (1.0 - 0.2 * x) * (r * 2.5).min(1.0);
        // A rim around the hollow in front, which starts above the pins.
        let (u, v) = (way.x / r, way.y / r);
        // The edges are blunt, so that they print.
        let v = v.signum() * v.abs().sqrt();
        let v = if v > 0.0 { v - 0.75 * ease((0.90 - u.abs()) / 0.22) * ease((0.92 - x) / 0.30) * ease((x - 0.14) / 0.40) } else { v };
        place(u, w, d * v, t)
    }).collect();
    let ear = solid(&points, &tris, color)?;
    let ear = if ear.volume() > 0.0 { ear } else { solid(&points, &tris.iter().map(|t| [t[0], t[2], t[1]]).collect::<Vec<_>>(), color)? };
    // Large ones that stand close together do not grow into each other.
    let ear = ear.trim_by_plane([1.0, 0.0, 0.0], 0.3);
    let pin = |r: f64, long: f64| -> Result<Manifold, String> {
        let l: Loops = [-0.45, 0.45].iter().map(|u| {
            let c = DVec2::new(u * wide, bowl(*u, 0.98 * wide) + 0.36 * wide);
            (0..32).map(|i| c + DVec2::from_angle(i as f64 / 32.0 * std::f64::consts::TAU) * r).collect()
        }).collect();
        let mut m = from_manifold(&slab(l, -26.0 * k, long * k, color)?)?;
        m.positions.iter_mut().for_each(|p| *p = (foot + side * p.x as f64 + ahead * p.y as f64 + up * p.z as f64).as_vec3());
        // The three directions may be left-handed.
        if side.cross(ahead).dot(up) < 0.0 {
            m.tris.iter_mut().for_each(|t| t.swap(1, 2));
        }
        to_manifold(&m)
    };
    let (pins, holes) = (pin(2.0, 10.0)?, pin(2.2, 14.0)?);
    let other = (mirrored(&ear)?, mirrored(&pins)?, mirrored(&holes)?);
    Ok(vec![(ear, pins, holes), other])
}

/// A straight bar along x or y with this outline, given across it.
fn bar(outline: Vec<DVec2>, along_x: bool, from: f64, to: f64, color: u8) -> Result<Manifold, String> {
    let mut m = from_manifold(&slab(vec![outline], from, to, color)?)?;
    // Both only turn it, so it stays closed the right way around.
    m.positions.iter_mut().for_each(|p| *p = if along_x { Vec3::new(p.z, p.x, p.y) } else { Vec3::new(p.y, p.z, p.x) });
    to_manifold(&m)
}
fn circle(c: DVec2, r: f64) -> Vec<DVec2> {
    (0..48).map(|i| c + DVec2::from_angle(i as f64 / 48.0 * std::f64::consts::TAU) * r).collect()
}
fn hull(mut p: Vec<DVec2>) -> Vec<DVec2> {
    p.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    let half = |list: &mut dyn Iterator<Item = DVec2>| {
        let mut h: Vec<DVec2> = vec![];
        for q in list {
            while h.len() > 1 && (h[h.len() - 1] - h[h.len() - 2]).perp_dot(q - h[h.len() - 1]) <= 0.0 {
                h.pop();
            }
            h.push(q);
        }
        h.pop();
        h
    };
    let low = half(&mut p.iter().copied());
    let high = half(&mut p.iter().rev().copied());
    [low, high].concat()
}

/// The rod of the hinge, the magnets, and how loosely they sit.
const ROD: f64 = 4.0;
const BARREL: f64 = 5.5;
const KNUCKLES: usize = 5;
const HINGE: f64 = 50.0;
const MAGNET: [f64; 2] = [8.0, 3.0];

/// Where the rod runs, to the back and up: across the crown, just above the seam.
pub fn axis(f: &Face, s: &Skin) -> DVec2 {
    let upright = Skin { plain: vec![], shown: s.shown.iter().map(|p| lean(*p, 1.0)).collect(), tris: vec![] };
    let at = rod(f, &upright);
    let p = lean(DVec3::new(0.0, at.x, at.y), -1.0);
    DVec2::new(p.y, p.z)
}
/// The same while the seam is upright.
fn rod(f: &Face, s: &Skin) -> DVec2 {
    let top = s.shown.iter().filter(|p| (p.y - f.seam).abs() < 5.0 && p.x.abs() < 7.0).map(|p| p.z).fold(0.0, f64::max);
    DVec2::new(f.seam, top + 2.5)
}

/// This many pegs, standing in rows on the bed.
pub fn pegs_on_bed(n: usize) -> Result<TriMesh, String> {
    let l: Loops = (0..n).map(|i| circle(DVec2::new((i % 10) as f64 * 9.0 - 9.0 * (n.min(10) - 1) as f64 / 2.0, 4.0 + (i / 10) as f64 * 9.0), work::PEG[0] / 2.0)).collect();
    slab(l, 0.0, work::PEG[1], 0).and_then(|m| from_manifold(&m))
}

/// How long a tape is around the outside, at the height where that is most.
fn around(s: &Skin) -> f64 {
    (0..20).map(|i| -40.0 + 6.0 * i as f64).map(|z| {
        let l = hull(s.shown.iter().filter(|p| (p.z - z).abs() < 2.0).map(|p| DVec2::new(p.x, p.y)).collect());
        (0..l.len()).map(|i| l[i].distance(l[(i + 1) % l.len()])).sum()
    }).fold(0.0, f64::max)
}

/// How much the halves share when the back is swung open this far, in mm3.
pub fn clash(front: &TriMesh, back: &TriMesh, at: DVec2, degrees: f64) -> Result<f64, String> {
    let turn = DVec2::from_angle(degrees.to_radians());
    let mut b = back.clone();
    b.positions.iter_mut().for_each(|p| {
        let q = at + turn.rotate(DVec2::new(p.y as f64, p.z as f64) - at);
        *p = Vec3::new(p.x, q.x as f32, q.y as f32);
    });
    Ok(to_manifold(front)?.intersection(&to_manifold(&b)?).volume())
}

/// Points in small boxes, to find the nearest one without looking at all of them.
struct Near {
    points: Vec<(DVec3, DVec3)>,
    boxes: Vec<(DVec3, DVec3, std::ops::Range<usize>)>,
}
impl Near {
    fn new(points: &[DVec3], normals: &[DVec3]) -> Self {
        let mut all: Vec<([i32; 3], (DVec3, DVec3))> = points.iter().zip(normals).map(|(p, n)| ((*p / 10.0).floor().as_ivec3().to_array(), (*p, *n))).collect();
        all.sort_by_key(|p| p.0);
        let mut boxes = vec![];
        for same in all.chunk_by(|a, b| a.0 == b.0) {
            let from = boxes.last().map_or(0, |b: &(DVec3, DVec3, std::ops::Range<usize>)| b.2.end);
            let (low, high) = same.iter().fold((DVec3::MAX, DVec3::MIN), |(a, b), p| (a.min(p.1.0), b.max(p.1.0)));
            boxes.push((low, high, from..from + same.len()));
        }
        Self { points: all.into_iter().map(|p| p.1).collect(), boxes }
    }
    /// The nearest point and which way is out there.
    fn to(&self, at: DVec3) -> (DVec3, DVec3) {
        let far: Vec<f64> = self.boxes.iter().map(|b| at.distance_squared(at.clamp(b.0, b.1))).collect();
        let first = (0..far.len()).min_by(|a, b| far[*a].total_cmp(&far[*b])).unwrap();
        let mut best = (f64::MAX, 0);
        let look = |i: usize, best: &mut (f64, usize)| {
            for k in self.boxes[i].2.clone() {
                let d = self.points[k].0.distance_squared(at);
                if d < best.0 {
                    *best = (d, k);
                }
            }
        };
        look(first, &mut best);
        for i in 0..far.len() {
            if far[i] < best.0 && i != first {
                look(i, &mut best);
            }
        }
        self.points[best.1]
    }
}

/// Where the head sits in the mask, to the back and up, and the room at each
/// place, less what is needed there. Below zero it does not fit. The mask keeps
/// its shape, and the head sits where the tightest place has the most room, so
/// what is left over goes to the forehead and the mouth.
pub fn seated(f: &Face, w: &Wearer) -> (DVec2, Vec<(&'static str, f64)>) {
    seated_in(f, w, FINE)
}
fn seated_in(f: &Face, w: &Wearer, fine: usize) -> (DVec2, Vec<(&'static str, f64)>) {
    let s = skin_of(f, fine);
    let np = normals(&s.plain, &s.tris);
    let inner = Near::new(&moved(&s.plain, &np, -f.wall), &np);
    let seat = Seat::new(f, &s, &normals(&s.shown, &s.tris));
    let places = w.places();
    // The inner side of what holds the magnets and pegs.
    let upright = |l: &[DVec3]| -> Vec<DVec3> { l.iter().map(|p| lean(*p, 1.0)).collect() };
    let square = w.square().unwrap_or(2.4);
    let hard: Vec<DVec3> = work::posts(f, &upright(&s.plain), &upright(&np), -f.chin).unwrap_or_default().iter().flat_map(|p| {
        let (c, r) = (p.middle, p.r);
        [-60.0f64, -30.0, 0.0, 30.0, 60.0].into_iter().flat_map(move |a| [-work::POST, 0.0, work::POST].map(|y| {
            let (sin, cos) = a.to_radians().sin_cos();
            lean(DVec3::new(c.x - r * cos, f.seam + y, c.z + r * sin), -1.0)
        }))
    }).collect();
    // The eye pieces need to stay clear of lashes or glasses.
    let (before, need) = if w.glasses { (27.0, 2.0) } else { (0.0, 14.0) };
    let rooms = |by: DVec2| -> Vec<(&'static str, f64)> {
        let by = DVec3::new(0.0, by.x, by.y);
        let mut list: Vec<(&'static str, f64)> = places.iter().map(|(name, at, more)| {
            let at = *at + by;
            let (p, out) = inner.to(at);
            let room = (p - at).dot(out).signum() * p.distance(at);
            // Where the shell ends, the head may stand out to the back.
            let open = match f.cover { Cover::Full => false, Cover::Most => *name == "the back of the head" && at.z < 0.0, Cover::Half => lean(at, 1.0).y > f.seam };
            (*name, room - w.room - more + if open { 15.0 } else { 0.0 })
        }).collect();
        list.extend(hard.iter().map(|p| ("the magnets", w.outside(square, *p - by) - 2.0)));
        list.push(("the eyes", (seat.at - (w.eye() + by - DVec3::Y * before)).dot(seat.out) - PIECE - need));
        list
    };
    let least = |by: DVec2| rooms(by).iter().map(|r| r.1).fold(f64::MAX, f64::min);
    // From the usual place and from the best two of a few others, as one alone may end on a ridge.
    let mut starts: Vec<(DVec2, f64)> = (0..25).map(|i| DVec2::new(2.0 + 6.0 * (i % 5) as f64, -12.0 + 6.0 * (i / 5) as f64)).map(|b| (b, least(b))).collect();
    starts.sort_by(|a, b| b.1.total_cmp(&a.1));
    starts.truncate(2);
    starts.push((DVec2::new(10.0, 0.0), least(DVec2::new(10.0, 0.0))));
    for (at, room) in &mut starts {
        for step in [8.0, 4.0, 2.0, 1.0, 0.5] {
            loop {
                let around = [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0], [1.0, 1.0], [-1.0, -1.0], [1.0, -1.0], [-1.0, 1.0]].map(|d| *at + DVec2::from_array(d) * step);
                let next = around.into_iter().map(|b| (b, least(b))).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
                if next.1 <= *room + 1e-6 {
                    break;
                }
                (*at, *room) = next;
            }
        }
    }
    let best = starts.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap().0;
    (best, rooms(best))
}
pub fn spare(f: &Face, w: &Wearer) -> Vec<(&'static str, f64)> {
    seated(f, w).1
}

/// The same face, as much larger as the head needs. Eyes, nose and mouth keep
/// their share of it, the wall and the hardware their size.
pub fn fitted(f: &Face, w: &Wearer) -> (Face, f64) {
    let larger = |k: f64| {
        let fine = Fine { iris_at: f.fine.iris_at * k, brow_out: f.fine.brow_out * k, ear_up: f.fine.ear_up * k, ..f.fine.clone() };
        // The ears of a cat grow with the head by themselves.
        let ears = if f.style == Style::Furry { f.ears } else { f.ears * k };
        Face {
            half: f.half * k, front: f.front * k, back: f.back * k, crown: f.crown * k, chin: f.chin * k, profile: f.profile * k,
            nose_up: f.nose_up * k, nose_wide: f.nose_wide * k, brow_up: f.brow_up * k, wings: f.wings * k, lids: f.lids * k, lips: f.lips * k,
            muzzle_wide: f.muzzle_wide * k, mouth_open: f.mouth_open * k, seam: f.seam * k,
            eye_apart: f.eye_apart * k, eye_wide: f.eye_wide * k, eye_tall: f.eye_tall * k, eye_up: f.eye_up * k,
            mouth_wide: f.mouth_wide * k, smile: f.smile * k, ears, fine, neck: w.neck, ..f.clone()
        }
    };
    let fits = |k: f64, fine: usize| seated_in(&larger(k), w, fine).1.iter().all(|(_, r)| *r >= 0.0);
    if fits(1.0, FINE) {
        return (larger(1.0), 1.0);
    }
    // First roughly, on a coarse skin, then as much more as it really takes.
    let (mut low, mut high) = (1.0, 1.6);
    for _ in 0..8 {
        let mid = (low + high) / 2.0;
        if fits(mid, FINE / 2) { high = mid } else { low = mid }
    }
    while high < 1.8 && !fits(high, FINE) {
        high += 0.002;
    }
    (larger(high), high)
}
