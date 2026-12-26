//! One keycap. Sizes along the board are in units: 1 is an ordinary key.
//!
//! The profiles follow published sizes where there are any. SA has a base of
//! 0.725 inch, a top of 0.5 inch and rows at 13, 7, 0 and -7 degrees. For the
//! others only some heights are published, so their rows are close, not exact.

use crate::geom::Part;
use crate::kit::{Body, Bowl, Exact, Fine, Ring, block};
use crate::planar::{Loops, bounds, loops_of, section};
use glam::{DAffine3, DMat3, DVec2, DVec3};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Between the middles of two ordinary keys.
pub const PITCH: f64 = 19.05;

/// From the back of the keyboard to the front.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Row {
    Function,
    Number,
    Top,
    #[default]
    Home,
    Bottom,
    Space,
}
impl Row {
    pub const ALL: [Row; 6] = [Row::Function, Row::Number, Row::Top, Row::Home, Row::Bottom, Row::Space];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Outline {
    #[default]
    Plain,
    /// 1.25 wide and 2 deep, with a back half that is 1.5 wide.
    IsoEnter,
    /// 1.75 wide, with a low step at the right.
    Stepped,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Dish {
    #[default]
    Cylinder,
    Sphere,
    Flat,
    /// Outward, as on a spacebar.
    Arched,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Homing {
    #[default]
    None,
    Bar,
    Dot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StemKind {
    Mx,
    Box,
    Choc,
    Alps,
    None,
}

/// The shape of a cap that is one unit wide.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Form {
    pub base: DVec2,
    pub top: DVec2,
    /// Of the middle of the top, before the dish.
    pub height: f64,
    /// In degrees, toward the person typing.
    pub tilt: f64,
    /// How far the top lies to the back.
    pub skew: f64,
    pub corner: f64,
    pub top_corner: f64,
    pub dish: Dish,
    pub depth: f64,
}

pub const PROFILES: [(&str, &str); 8] =
    [("cherry", "Cherry"), ("sa", "SA"), ("oem", "OEM"), ("dsa", "DSA"), ("dcs", "DCS"), ("xda", "XDA"), ("asa", "ASA"), ("mt3", "MT3")];

/// The shape of a profile in a row.
pub fn form(profile: &str, row: Row) -> Form {
    use Dish::{Cylinder, Sphere};
    type Rows = [(f64, f64); 6];
    let flat = |h: f64| -> Rows { [(h, 0.0); 6] };
    // Height and tilt, from the function row to the space row.
    let (base, top, skew, corner, top_corner, dish, depth, rows): (f64, [f64; 2], f64, f64, f64, Dish, f64, Rows) = match profile {
        "sa" => (18.415, [12.7, 12.7], 0.0, 0.8, 2.5, Sphere, 0.85, [(14.9, 13.0), (14.9, 13.0), (12.9, 7.0), (12.5, 0.0), (12.9, -7.0), (12.5, 0.0)]),
        "oem" => (18.05, [12.4, 14.2], 1.75, 0.8, 1.5, Cylinder, 1.0, [(11.3, 3.0), (11.3, 3.0), (9.5, -1.0), (8.9, -6.0), (9.2, -9.0), (9.2, -9.0)]),
        "dsa" => (18.415, [12.7, 12.7], 0.0, 0.8, 2.5, Sphere, 1.0, flat(7.6)),
        "dcs" => (18.16, [11.94, 14.15], 1.75, 0.8, 1.5, Cylinder, 1.0, [(9.4, 6.0), (8.6, 1.0), (7.5, -3.0), (6.3, -7.0), (6.3, -14.0), (6.3, -14.0)]),
        "xda" => (18.1, [14.0, 14.0], 0.0, 0.8, 3.0, Sphere, 0.5, flat(9.1)),
        "asa" => (18.1, [12.5, 13.0], 0.8, 0.8, 2.0, Sphere, 0.8, [(11.8, 6.0), (11.8, 6.0), (10.2, 3.0), (9.6, 0.0), (10.0, -5.0), (10.0, -5.0)]),
        "mt3" => (18.35, [13.0, 13.0], 0.5, 0.8, 2.0, Sphere, 1.7, [(14.6, 12.5), (14.6, 12.5), (12.0, 6.0), (11.0, -3.0), (11.2, -10.0), (11.2, -10.0)]),
        _ => (18.16, [11.85, 14.64], 1.75, 0.8, 1.5, Cylinder, 0.65, [(9.75, 0.0), (9.75, 0.0), (7.5, -2.5), (6.6, -5.0), (6.9, -11.0), (6.9, -11.0)]),
    };
    let (height, tilt) = rows[row as usize];
    Form { base: DVec2::splat(base), top: top.into(), height, tilt, skew, corner, top_corner, dish, depth }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stem {
    pub kind: StemKind,
    /// How much wider the opening is than the switch's stem, or how much
    /// thinner the prongs are.
    pub room: f64,
    /// How far above the rim it starts.
    pub up: f64,
    /// Where stabilizer stems stand, left and right of the middle.
    pub sides: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mark {
    /// A second color, level with the surface.
    Color,
    Engraved,
    Raised,
}

/// Something written on a cap, with its middle at 0 and in mm.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ink {
    #[serde(with = "crate::sign::packed")]
    pub loops: Loops,
    pub front: bool,
}

/// All that decides what a cap looks like.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cap {
    pub form: Form,
    /// In units.
    pub size: DVec2,
    pub pitch: DVec2,
    pub outline: Outline,
    pub wall: f64,
    pub thick: f64,
    pub stem: Stem,
    pub homing: Homing,
    pub mark: Mark,
    pub deep: f64,
    pub inks: Vec<Ink>,
    pub color: u8,
    pub ink: u8,
    /// The stem is a body of its own.
    pub apart: bool,
    pub exact: bool,
}

/// The cap, and the stem if it is apart.
pub type Made = (Arc<Part>, Option<Arc<Part>>);

/// Shape of the cross that a switch's stem needs, without any room: how long
/// and how thick the arm along x is, then the same for the one along y.
pub(crate) const CROSS: [f64; 4] = [4.1, 1.31, 4.1, 1.17];
/// How far a switch's stem reaches in.
pub(crate) const CROSS_DEEP: f64 = 4.0;
/// The two prongs for a Choc switch, and how far each is from the middle.
pub(crate) const PRONG: [f64; 2] = [1.2, 3.0];
pub(crate) const PRONG_AT: f64 = 2.85;
pub(crate) const ALPS: [f64; 2] = [4.45, 2.25];

/// Where a keyboard has its stabilizers, for a key this many units long.
pub fn stabilizer(units: f64) -> Option<f64> {
    let known = [(8.0, 66.675), (7.0, 57.15), (6.5, 52.4), (6.25, 50.0), (6.0, 47.6), (5.5, 42.9), (4.5, 34.7), (4.0, 28.6), (3.0, 19.05), (2.0, 11.938)];
    known.iter().find(|k| units >= k.0 - 1e-6).map(|k| k.1)
}

impl Cap {
    /// The outline at the rim or on top, with straight corners, counterclockwise.
    fn corners(&self, size: DVec2) -> Vec<DVec2> {
        let gap = (DVec2::splat(PITCH) - size) / 2.0;
        // Each corner goes inward along both of its sides.
        let units: Vec<[f64; 4]> = match self.outline {
            Outline::IsoEnter => {
                vec![[-0.625, -1.0, 1.0, 1.0], [0.625, -1.0, -1.0, 1.0], [0.625, 1.0, -1.0, -1.0], [-0.875, 1.0, 1.0, -1.0], [-0.875, 0.0, 1.0, 1.0], [-0.625, 0.0, 1.0, 1.0]]
            }
            _ => {
                let h = self.size / 2.0;
                vec![[-h.x, -h.y, 1.0, 1.0], [h.x, -h.y, -1.0, 1.0], [h.x, h.y, -1.0, -1.0], [-h.x, h.y, 1.0, -1.0]]
            }
        };
        units.iter().map(|[x, y, a, b]| DVec2::new(*x, *y) * self.pitch + DVec2::new(*a, *b) * gap).collect()
    }

    pub(crate) fn rim(&self) -> Vec<DVec2> {
        self.corners(self.form.base)
    }

    /// The top plane.
    fn frame(&self) -> DAffine3 {
        DAffine3::from_translation(DVec3::new(0.0, self.form.skew, self.form.height)) * DAffine3::from_rotation_x(self.form.tilt.to_radians())
    }

    /// The walls at a height as seen from the top plane, this far inside.
    /// Without a height it is the rim.
    fn ring(&self, z: Option<f64>, inside: f64) -> Result<Ring, String> {
        let f = &self.form;
        let t = z.map_or(0.0, |z| 1.0 + z / f.height);
        let size = f.base.lerp(f.top, t) - DVec2::splat(2.0 * inside);
        let points = self.corners(size);
        let n = points.len();
        let shortest = (0..n).map(|i| points[i].distance(points[(i + 1) % n])).fold(f64::MAX, f64::min);
        let corner = (f.corner + (f.top_corner - f.corner) * t - inside).max(0.15).min(shortest / 2.0 - 0.05);
        if size.min_element() < 1.0 || corner < 0.1 {
            return Err("This cap is too small for its walls and corners.".into());
        }
        let mut corners = vec![];
        for i in 0..n {
            let [before, p, after] = [points[(i + n - 1) % n], points[i], points[(i + 1) % n]];
            let (a, b) = (p - before, after - p);
            let (a, b) = (a.normalize() * corner, b.normalize() * corner);
            let center = p - a + b;
            corners.push([p - a, center + (p - center).normalize() * corner, p + b]);
        }
        let frame = match z {
            Some(z) => self.frame() * DAffine3::from_translation(DVec3::Z * z),
            None => DAffine3::IDENTITY,
        };
        Ok(Ring { corners, frame })
    }

    fn bowl(&self) -> (Bowl, DVec2) {
        let f = &self.form;
        let points = self.corners(f.top);
        let [low, high] = bounds(&points).unwrap();
        let (half, depth) = ((high - low) / 2.0, f.depth);
        let radius = |chord: f64| (chord * chord + depth * depth) / (2.0 * depth);
        let bowl = match f.dish {
            _ if depth < 0.01 => Bowl::Flat,
            Dish::Flat => Bowl::Flat,
            Dish::Cylinder => Bowl::Across { radius: radius(half.x), depth },
            Dish::Arched => Bowl::Arched { radius: radius(half.y) },
            Dish::Sphere => {
                // The corners stay as high as the plane.
                let least = half.min_element();
                Bowl::Round { radius: radius(least * 2f64.sqrt() - 0.41 * f.top_corner), depth, wide: half / least }
            }
        };
        (bowl, half + DVec2::splat(3.0))
    }

    /// The step of a stepped cap, and the high part.
    fn high_part(&self) -> Self {
        Self { size: DVec2::new(1.25, self.size.y), outline: Outline::Plain, ..self.clone() }
    }

    pub fn build(&self) -> Result<Made, String> {
        if self.exact { self.make::<Exact>() } else { self.make::<Fine>() }
    }

    fn make<B: Body>(&self) -> Result<Made, String> {
        let f = &self.form;
        let stepped = self.outline == Outline::Stepped;
        if self.wall * 2.0 + 4.0 > f.top.min_element() {
            return Err("The walls are too thick for this cap.".into());
        }
        let ceiling = -(if f.dish == Dish::Flat { 0.0 } else { f.depth } + self.thick);
        if f.height + ceiling - f.tilt.to_radians().sin().abs() * f.top.y / 2.0 < 1.0 {
            return Err("The cap is too low for how thick its top is.".into());
        }
        // The high part of a stepped cap stands at its left end. Its middle is
        // where the dish and the legend go.
        let left = if stepped { (1.25 - 1.75) / 2.0 * self.pitch.x } else { 0.0 };
        let shift = DAffine3::from_translation(DVec3::X * left);
        let high = if stepped { self.high_part() } else { self.clone() };
        let frame = shift * self.frame();
        let (bowl, reach) = high.bowl();
        let reach = if stepped { reach + DVec2::X * self.pitch.x } else { reach };
        let above = |down: f64, color: u8| B::above(&bowl, &(frame * DAffine3::from_translation(DVec3::NEG_Z * down)), reach, color);

        let walls = |z: f64, inside: f64| -> Result<B, String> {
            let mut low = self.ring(None, inside)?;
            // A cavity starts a little below the rim, so that it opens cleanly.
            if inside > 0.0 {
                low.frame = DAffine3::from_translation(DVec3::NEG_Z * 0.5);
            }
            let made = B::loft(&[low, self.ring(Some(z), inside)?], self.color)?;
            if !stepped {
                return Ok(made);
            }
            // What is above the step, to the right of the high part's wall.
            let floor = -0.42 * f.height - if inside > 0.0 { self.thick } else { 0.0 };
            let edge = |z: f64| {
                let size = f.base.lerp(f.top, 1.0 + z / f.height).x;
                (1.25 * self.pitch.x - PITCH + size) / 2.0 - inside
            };
            let side = vec![vec![DVec2::new(edge(floor), floor), DVec2::new(60.0, floor), DVec2::new(60.0, 20.0), DVec2::new(edge(20.0), 20.0)]];
            let across = frame * DAffine3::from_mat3(DMat3::from_cols(DVec3::X, DVec3::Z, DVec3::NEG_Y));
            made.cut(&B::prism(&side, &across, [-60.0, 60.0], self.color)?)
        };
        let outer = walls(1.2, 0.0)?.cut(&above(0.0, self.color)?)?;
        let space = walls(ceiling, self.wall)?;
        let mut shell = outer.cut(&space)?;
        let mut stem = None;
        if let Some(made) = self.stem::<B>(&outer, f.height + ceiling)? {
            if self.apart {
                stem = Some(made.cut(&shell)?);
            } else {
                shell = shell.add(&made)?;
                // Rebuilt here, so that nothing is left over in the opening.
                if let Some(hole) = self.stem_hole::<B>()? {
                    shell = shell.cut(&hole)?;
                }
            }
        }

        if self.homing != Homing::None {
            let at = DVec2::Y * (-f.top.y * 0.28);
            let shape = match self.homing {
                Homing::Dot => vec![(0..32).map(|i| DVec2::from_angle(i as f64 * std::f64::consts::TAU / 32.0) * 0.8).collect()],
                _ => loops_of(&crate::planar::grow(&section(&block(DVec2::new(-1.7, -0.1), DVec2::new(1.7, 0.1))), 0.4, false)),
            };
            let shape: Loops = shape.into_iter().map(|l| l.into_iter().map(|p| p + at).collect()).collect();
            let bump = B::prism(&shape, &frame, [-4.0, 6.0], self.color)?.both(&above(0.4, self.color)?)?.cut(&above(-0.5, self.color)?)?;
            shell = shell.add(&bump)?;
        }

        for ink in &self.inks {
            if ink.loops.is_empty() {
                continue;
            }
            let (sunk, raised) = if self.mark == Mark::Raised { (0.3, self.deep) } else { (self.deep, 0.0) };
            let area = if ink.front {
                // The front wall leans back.
                let y = |size: DVec2| self.corners(size).iter().map(|p| p.y).fold(f64::MAX, f64::min);
                let foot = DVec3::new(0.0, y(f.base), 0.0);
                let head = frame.transform_point3(DVec3::new(0.0, y(f.top), 0.0)) * DVec3::new(0.0, 1.0, 1.0);
                let up = (head - foot).normalize();
                let turn = DMat3::from_cols(DVec3::X, up, DVec3::X.cross(up));
                let wall = DAffine3::from_mat3_translation(turn, foot.midpoint(head) + DVec3::X * shift.translation.x);
                B::prism(&ink.loops, &wall, [-sunk, if raised > 0.0 { raised } else { 1.0 }], self.ink)?
            } else {
                let all = B::prism(&ink.loops, &frame, [-6.0, 8.0], self.ink)?.both(&above(sunk, self.ink)?)?;
                if raised > 0.0 { all.cut(&above(-raised, self.ink)?)? } else { all }
            };
            shell = match self.mark {
                Mark::Raised => shell.add(&area)?,
                Mark::Engraved => shell.cut(&area)?,
                Mark::Color => {
                    let inlay = area.both(&shell)?.tinted(self.ink);
                    if inlay.is_empty() { shell } else { shell.cut(&area)?.add(&inlay)? }
                }
            };
        }
        Ok((Arc::new(shell.part()?), stem.filter(|s| !s.is_empty()).map(|s| s.part().map(Arc::new)).transpose()?))
    }

    fn spots(&self) -> Vec<DVec2> {
        let mut at = vec![DVec2::ZERO];
        if let (Some(side), true) = (self.stem.sides, matches!(self.stem.kind, StemKind::Mx | StemKind::Box | StemKind::Choc)) {
            let along = if self.size.y > self.size.x { DVec2::Y } else { DVec2::X };
            at.extend([along * side, along * -side]);
        }
        at
    }

    /// Posts from the rim up into the top.
    fn stem<B: Body>(&self, outer: &B, inside: f64) -> Result<Option<B>, String> {
        let Stem { kind, room, up, .. } = self.stem;
        let high = self.form.height + 2.0;
        let rect = |at: DVec2, size: [f64; 2], low: f64| {
            let half = DVec2::from(size) / 2.0;
            B::prism(&block(at - half, at + half), &DAffine3::IDENTITY, [low, high], self.color)
        };
        if inside - up < if kind == StemKind::None { 0.0 } else { 2.5 } {
            return Err("There is no space for a stem. Make the cap higher, or its top thinner.".into());
        }
        let mut all: Option<B> = None;
        for at in self.spots() {
            let pieces = match kind {
                StemKind::None => return Ok(None),
                // Stabilizers and round switches only have space for a round post.
                StemKind::Mx if at == DVec2::ZERO => vec![rect(at, [7.0, 5.5], up)?],
                StemKind::Mx | StemKind::Box => vec![B::post(at, 2.75, [up, high], self.color)?],
                StemKind::Choc => {
                    let prong = PRONG.map(|v| v - room);
                    let mut both = vec![rect(at - DVec2::X * PRONG_AT, prong, up)?, rect(at + DVec2::X * PRONG_AT, prong, up)?];
                    if inside > up + 3.6 {
                        both.push(rect(at, [9.0, 4.5], up + 3.4)?);
                    }
                    both
                }
                StemKind::Alps => vec![rect(at, ALPS.map(|v| v - room), up)?],
            };
            for p in pieces {
                all = Some(match all {
                    Some(a) => a.add(&p)?,
                    None => p,
                });
            }
        }
        let Some(all) = all else { return Ok(None) };
        let mut all = all.both(outer)?;
        if let Some(hole) = self.stem_hole::<B>()? {
            all = all.cut(&hole)?;
        }
        Ok(Some(all))
    }

    fn stem_hole<B: Body>(&self) -> Result<Option<B>, String> {
        if !matches!(self.stem.kind, StemKind::Mx | StemKind::Box) {
            return Ok(None);
        }
        let (room, up) = (self.stem.room, self.stem.up);
        // It never comes nearer to the fingers than 0.8 mm.
        let most = self.form.height - self.form.depth - 0.8;
        let mut hole: Option<B> = None;
        for at in self.spots() {
            for arm in [DVec2::new(CROSS[0], CROSS[1]), DVec2::new(CROSS[3], CROSS[2])] {
                let half = (arm + room) / 2.0;
                let p = B::prism(&block(at - half, at + half), &DAffine3::IDENTITY, [-1.0, (up + CROSS_DEEP).min(most)], self.color)?;
                hole = Some(match hole {
                    Some(h) => h.add(&p)?,
                    None => p,
                });
            }
        }
        Ok(hole)
    }

    /// How much flat area there is to write on: on top or on the front.
    pub fn page(&self, front: bool) -> DVec2 {
        let cap = if self.outline == Outline::Stepped { self.high_part() } else { self.clone() };
        let f = &cap.form;
        let [low, high] = bounds(&cap.corners(f.top)).unwrap();
        let size = high - low;
        if front { DVec2::new(size.x - 1.0, f.height * 0.6) } else { size - DVec2::splat(2.2) }
    }

    /// The same cap is made only once.
    pub fn cached(&self) -> Result<Made, String> {
        static MADE: Mutex<Option<HashMap<String, Made>>> = Mutex::new(None);
        let lock = || MADE.lock().unwrap_or_else(|e| e.into_inner());
        let key = serde_json::to_string(self).map_err(|e| e.to_string())?;
        if let Some(made) = lock().get_or_insert_default().get(&key) {
            return Ok(made.clone());
        }
        let made = std::panic::catch_unwind(|| self.build()).unwrap_or_else(|_| Err("This cap failed inside the geometry code.".into()))?;
        let mut all = lock();
        let all = all.get_or_insert_default();
        if all.len() > 1000 {
            all.clear();
        }
        all.insert(key, made.clone());
        Ok(made)
    }
}
