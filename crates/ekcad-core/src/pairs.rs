//! Pairs of gears whose shafts are not parallel: bevel gears, and a worm with
//! its wheel.
//!
//! Both bevel gears are cut by the same flat gear rolling around them, so their
//! teeth fit each other at every ratio and angle. A worm wheel is cut by the
//! worm itself, one thin slice at a time.

use crate::geom::{Placement, from_manifold};
use crate::mechanism::{Bore, BoreShape};
use crate::mesh::TriMesh;
use crate::parts::{clean, shaft, skin, slab, turned};
use crate::planar::{area, loops_of, section, triangles};
use crate::teeth::{around, thin_out, trim};
use glam::{DMat3, DQuat, DVec2, DVec3};
use manifold3d::{CrossSection, Manifold, OpType};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::f64::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PairKind {
    Bevel,
    Worm,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Pair {
    pub kind: PairKind,
    pub module: f64,
    /// Teeth of the large gear, and of the small one or the starts of the worm.
    pub teeth: [u32; 2],
    /// Pressure angle in degrees.
    pub pressure: f64,
    pub backlash: f64,
    /// Bevel: the angle between the shafts, in degrees.
    pub angle: f64,
    /// Bevel: how long the teeth are.
    pub face: f64,
    /// Bevel: material behind the teeth.
    pub back: f64,
    /// Worm: its diameter in the middle of the thread.
    pub diameter: f64,
    pub length: f64,
    /// Worm: how thick the wheel is.
    pub thickness: f64,
    /// Worm: the thread goes the other way.
    pub left: bool,
    /// Holes for the shafts, and how much wider they are than the shafts.
    pub bores: [Option<Bore>; 2],
    pub fit: f64,
    /// How far the small gear or the worm is turned, in degrees.
    pub turn: f64,
    /// Next to each other for printing, instead of put together.
    pub flat: bool,
}

impl Default for Pair {
    fn default() -> Self {
        Self::new(PairKind::Bevel)
    }
}

/// What a pair is made into. Each body stands on its flat side, with its shaft
/// upright through the origin.
pub struct Made {
    pub bodies: [TriMesh; 2],
    pub notes: Vec<String>,
}

/// The shape of one bevel gear. Distances are from the point where the shafts
/// meet, along the shaft.
struct Cone {
    /// Angle of the pitch cone.
    half: f64,
    /// Along the pitch cone, to the far ends of the teeth.
    reach: f64,
    /// Angles of the tips and the feet of the teeth.
    tip: f64,
    root: f64,
    /// The near and the far end of the tips, as distance and radius.
    ends: [DVec2; 2],
    /// The same for the feet.
    feet: [DVec2; 2],
    back: f64,
}

const GAP: f64 = 4.0;

impl Pair {
    pub fn new(kind: PairKind) -> Self {
        let bore = Some(Bore { shape: BoreShape::Round, size: 5.0 });
        let worm = kind == PairKind::Worm;
        Self {
            kind,
            module: if worm { 1.5 } else { 2.0 },
            teeth: if worm { [30, 1] } else { [24, 16] },
            pressure: 20.0,
            backlash: 0.2,
            angle: 90.0,
            face: 8.0,
            back: 3.0,
            diameter: 16.0,
            length: 36.0,
            thickness: 8.0,
            left: false,
            bores: [bore; 2],
            fit: 0.1,
            turn: 0.0,
            flat: false,
        }
    }

    pub fn name(&self, i: usize) -> &'static str {
        match (self.kind, i) {
            (PairKind::Bevel, 0) => "Bevel gear 1",
            (PairKind::Bevel, _) => "Bevel gear 2",
            (PairKind::Worm, 0) => "Worm wheel",
            (PairKind::Worm, _) => "Worm",
        }
    }

    /// Without what only places the bodies.
    pub fn shape(&self) -> Self {
        Self { turn: 0.0, flat: false, ..*self }
    }

    fn pressure(&self) -> f64 {
        self.pressure.to_radians()
    }

    /// Radii at which the two roll on each other.
    fn radii(&self) -> [f64; 2] {
        match self.kind {
            PairKind::Bevel => self.teeth.map(|t| self.module * t as f64 / 2.0),
            PairKind::Worm => [self.module * self.teeth[0] as f64 / 2.0, self.diameter / 2.0],
        }
    }

    fn cones(&self) -> [Cone; 2] {
        let angle = self.angle.to_radians();
        let [r, s] = self.radii();
        let first = (angle.sin()).atan2(s / r + angle.cos());
        [(first, r), (angle - first, s)].map(|(half, r)| {
            let reach = r / half.sin();
            let (tip, root) = (half + (self.module / reach).atan(), half - (1.25 * self.module / reach).atan());
            let (sin, cos) = half.sin_cos();
            let at = |along: f64, out: f64| DVec2::new(along * cos - out * sin, along * sin + out * cos);
            let near = reach - self.face;
            let scale = near / reach;
            let ends = [at(near, self.module * scale), at(reach, self.module)];
            let feet = [at(near, -1.25 * self.module * scale), at(reach, -1.25 * self.module)];
            Cone { half, reach, tip, root, ends, feet, back: feet[1].x + self.back }
        })
    }

    /// Why this pair cannot be made.
    pub fn check(&self) -> Result<(), String> {
        let within = |v: f64, low: f64, high: f64, what: &str| {
            if v.is_finite() && (low..=high).contains(&v) { Ok(()) } else { Err(format!("{what} must be between {low} and {high}.")) }
        };
        within(self.module, 0.5, 10.0, "The tooth size")?;
        within(self.pressure, 14.5, 30.0, "The pressure angle")?;
        within(self.backlash, 0.0, self.module * 0.5, "The backlash")?;
        within(self.fit, 0.0, 1.0, "The room around the shafts")?;
        within(self.turn, -1e6, 1e6, "The turn")?;
        for b in self.bores.iter().flatten() {
            within(b.size, 1.0, 100.0, "The shaft diameter")?;
        }
        // Around a shaft, up to its widest point.
        let bore = |i: usize| self.bores[i].map_or(0.0, |b| shaft(DVec2::ZERO, b, self.fit).iter().map(|p| p.length()).fold(0.0, f64::max));
        const WALL: f64 = 1.0;
        match self.kind {
            PairKind::Bevel => {
                for t in self.teeth {
                    within(t as f64, 8.0, 150.0, "The number of teeth")?;
                }
                within(self.angle, 30.0, 150.0, "The angle between the shafts")?;
                within(self.back, 1.0, 50.0, "The back thickness")?;
                let cones = self.cones();
                if cones.iter().any(|c| c.half.to_degrees() > 82.0 || c.half <= 0.0) {
                    return Err("One of these gears would be flat. Use numbers of teeth that are closer together, or a smaller angle.".into());
                }
                let most = cones[0].reach * 0.5;
                if !(1.0..=most).contains(&self.face) {
                    return Err(format!("The tooth length must be between 1 and {:.1} mm, half of the way to the point where the shafts meet.", most));
                }
                for (i, c) in cones.iter().enumerate() {
                    if bore(i) + WALL > c.feet[0].y {
                        return Err(format!("The shaft is too thick for {}. Use a thinner shaft or shorter teeth.", self.name(i).to_lowercase()));
                    }
                }
            }
            PairKind::Worm => {
                within(self.teeth[0] as f64, 12.0, 150.0, "The number of teeth")?;
                within(self.teeth[1] as f64, 1.0, 6.0, "The number of threads")?;
                let least = (2.0 * (1.25 * self.module + bore(1) + WALL)).max(5.0 * self.module);
                if !(least..=200.0).contains(&self.diameter) {
                    return Err(format!("The worm diameter must be between {:.1} and 200 mm, so that its shaft and thread fit.", least));
                }
                let most = 1.6 * (self.diameter / 2.0 - self.module);
                if !(2.0..=most).contains(&self.thickness) {
                    return Err(format!("The wheel thickness must be between 2 and {most:.1} mm, because the wheel wraps around the worm."));
                }
                within(self.length, PI * self.module * 2.0, 300.0, "The worm length").map_err(|_| {
                    format!("The worm length must be between {:.1} and 300 mm.", PI * self.module * 2.0)
                })?;
                if bore(0) + WALL > self.radii()[0] - 1.25 * self.module {
                    return Err("The shaft is too thick for the worm wheel.".into());
                }
            }
        }
        Ok(())
    }

    /// The two bodies, each with its own color.
    pub fn build(&self, colors: [u8; 2]) -> Result<Made, String> {
        self.check()?;
        let mut notes = Vec::new();
        let (a, b) = match self.kind {
            PairKind::Bevel => {
                let cones = self.cones();
                rayon::join(|| self.bevel(&cones[0], 0, colors[0]), || self.bevel(&cones[1], 1, colors[1]))
            }
            PairKind::Worm => rayon::join(|| self.wheel(colors[0]), || self.worm(colors[1])),
        };
        let mut bodies = [TriMesh::default(), TriMesh::default()];
        for (i, made) in [a?, b?].into_iter().enumerate() {
            let (solid, land) = made;
            let mut mesh = from_manifold(&solid)?;
            clean(&mut mesh);
            if land < 0.6 {
                notes.push(format!("The teeth of {} are only {land:.1} mm wide at the tip. Larger teeth print better.", self.name(i).to_lowercase()));
            }
            bodies[i] = mesh;
        }
        notes.extend(self.advice());
        Ok(Made { bodies, notes })
    }

    fn advice(&self) -> Vec<String> {
        let mut out = Vec::new();
        let least = 2.0 / self.pressure().sin().powi(2);
        match self.kind {
            PairKind::Bevel => {
                for (i, c) in self.cones().iter().enumerate() {
                    if self.teeth[i] as f64 / c.half.cos() < least.floor() {
                        out.push(format!("{} has {} teeth, which makes them narrow at the foot. They run well, but break sooner.", self.name(i), self.teeth[i]));
                    }
                }
            }
            PairKind::Worm => {
                if (self.teeth[0] as f64) < least.floor() {
                    out.push(format!("The wheel has {} teeth, which makes them narrow at the foot. They run well, but break sooner.", self.teeth[0]));
                }
                out.push("The thread of the worm overhangs. Print the worm standing up, with support.".into());
            }
        }
        out
    }

    /// What to know when building something around the pair.
    pub fn facts(&self) -> Vec<(String, String)> {
        let mm = |v: f64| format!("{:.2} mm", v);
        let ratio = self.teeth[0] as f64 / self.teeth[1] as f64;
        let mut out = vec![("Ratio".into(), format!("{} : 1", (ratio * 100.0).round() / 100.0))];
        match self.kind {
            PairKind::Bevel => {
                let cones = self.cones();
                out.extend((0..2).map(|i| (format!("Back of gear {} to where the shafts meet", i + 1), mm(cones[i].back))));
            }
            PairKind::Worm => {
                let [r, s] = self.radii();
                out.push(("Between the shafts".into(), mm(r + s)));
                let lead = (self.teeth[1] as f64 * self.module / self.diameter).atan().to_degrees();
                out.push(("Can the wheel turn the worm?".into(), if lead < 6.0 { "Usually not" } else if lead < 15.0 { "Perhaps" } else { "Yes" }.into()));
            }
        }
        out
    }

    /// Where the bodies are, standing on the ground.
    pub fn spots(&self) -> [Placement; 2] {
        if self.flat {
            let wide = match self.kind {
                PairKind::Bevel => self.cones().map(|c| c.ends[1].y),
                PairKind::Worm => [self.rim(), self.diameter / 2.0 + self.module],
            };
            return [Placement::default(), Placement::at(DVec3::X * (wide[0] + wide[1] + GAP))];
        }
        let turn = self.turn.to_radians();
        let ratio = self.teeth[1] as f64 / self.teeth[0] as f64;
        let mut spots = match self.kind {
            PairKind::Bevel => {
                let cones = self.cones();
                let (sin, cos) = self.angle.to_radians().sin_cos();
                // In a frame whose z leads from the meeting point into the gear
                // and whose x leads to the other gear.
                let frames = [
                    DMat3::from_cols(DVec3::X, DVec3::NEG_Y, DVec3::NEG_Z),
                    DMat3::from_cols(DVec3::new(-cos, 0.0, -sin), DVec3::Y, DVec3::new(sin, 0.0, -cos)),
                ];
                // A gap of the first meets a tooth of the second.
                let turns = [PI / self.teeth[0] as f64 - turn * ratio, turn];
                std::array::from_fn(|i| {
                    let frame = Placement { rot: DQuat::from_mat3(&frames[i]) * DQuat::from_rotation_z(turns[i]), ..Default::default() };
                    frame.then(&Placement { pos: DVec3::Z * cones[i].back, rot: DQuat::from_rotation_x(PI), scale: 1.0 })
                })
            }
            PairKind::Worm => {
                let [r, s] = self.radii();
                let hand = if self.left { -1.0 } else { 1.0 };
                let axis = DQuat::from_mat3(&DMat3::from_cols(DVec3::NEG_X, DVec3::Z, DVec3::Y));
                let wheel = Placement {
                    pos: DVec3::NEG_Z * self.thickness / 2.0,
                    rot: DQuat::from_rotation_z(PI / self.teeth[0] as f64 - hand * turn * ratio),
                    scale: 1.0,
                };
                let worm = Placement { pos: DVec3::new(r + s, -self.length / 2.0, 0.0), rot: axis * DQuat::from_rotation_z(turn), scale: 1.0 };
                [wheel, worm]
            }
        };
        // Both stand on the ground, and turning does not lift them.
        let low = match self.kind {
            PairKind::Bevel => {
                let slope = (PI - self.angle.to_radians()).cos();
                let level = (1.0 - slope * slope).max(0.0).sqrt();
                let c = self.cones();
                let second = [c[1].ends[0], c[1].ends[1], DVec2::new(c[1].back, c[1].ends[1].y)];
                second.iter().map(|p| p.x * slope - p.y * level).fold(-c[0].back, f64::min)
            }
            PairKind::Worm => -(self.diameter / 2.0 + self.module).max(self.thickness / 2.0),
        };
        spots.iter_mut().for_each(|s| s.pos.z -= low);
        spots
    }

    // ---- Bevel gears ----

    /// The outline of a gear as seen from the meeting point: the angle from the
    /// shaft, times the reach, in every direction around it.
    fn cone_outline(&self, c: &Cone, count: u32) -> Result<(Vec<DVec2>, f64), String> {
        const STEPS: i32 = 64;
        let (r, alpha) = (c.reach, self.pressure());
        let (sin, cos) = c.half.sin_cos();
        let (on, up, side) = (DVec3::new(sin, 0.0, cos), DVec3::new(cos, 0.0, -sin), DVec3::Y);
        // One tooth of the flat gear. Its sides are planes through the meeting
        // point, which are straight lines in a central projection.
        let middle = r - self.face / 2.0;
        let half = PI * self.module / 4.0 / r + self.backlash / 4.0 / middle;
        let corner = |lift: f64, way: f64| {
            let line = on * half.cos() + side * half.sin() * way;
            let across = side * half.cos() * way - on * half.sin();
            let slope = up * alpha.cos() + across * alpha.sin();
            let far = (lift.sin() / alpha.cos()).clamp(-0.99, 0.99).asin();
            line * far.cos() + slope * far.sin()
        };
        let low = c.root - c.half;
        let high = c.tip - c.half + self.module / r;
        let tooth = [corner(low, -1.0), corner(high, -1.0), corner(high, 1.0), corner(low, 1.0)];
        // Beyond this it has left the part that both sides touch.
        let flat = c.half.tan();
        let far = ((2.0 * flat * 2.25 * self.module / r + (self.module / r).powi(2)).sqrt() + half).min(5.0 * self.module / r + 2.0 * half).min(1.0);
        let cuts: Vec<CrossSection> = (-STEPS..=STEPS)
            .filter_map(|i| {
                let roll = far * i as f64 / STEPS as f64;
                let turn = DQuat::from_rotation_z(-roll / sin) * DQuat::from_axis_angle(up, -roll);
                let points: Vec<DVec2> = tooth.iter().map(|p| turn * *p).map(|p| DVec2::new(p.dot(up), p.dot(side)) / p.dot(on).max(1e-3) * r).collect();
                tooth.iter().all(|p| (turn * *p).dot(on) > 0.2).then(|| section(&vec![points]))
            })
            .collect();
        let all = loops_of(&CrossSection::batch_boolean(&cuts, OpType::Add));
        let l = all.into_iter().max_by(|a, b| area(a).total_cmp(&area(b))).ok_or("The teeth could not be cut.")?;
        // From the projection to angles. Straight lines bend, so split them.
        let chart = |p: DVec2| {
            let d = (on * r + up * p.x + side * p.y).normalize();
            DVec2::from_angle(d.y.atan2(d.x)) * d.z.clamp(-1.0, 1.0).acos() * r
        };
        let n = l.len();
        let bent: Vec<DVec2> = (0..n)
            .flat_map(|i| {
                let (a, b) = (l[i], l[(i + 1) % n]);
                let parts = (a.distance(b) / (0.1 * self.module)).ceil().clamp(1.0, 60.0) as usize;
                (0..parts).map(move |k| a.lerp(b, k as f64 / parts as f64))
            })
            .map(chart)
            .collect();
        let gap = trim(&bent, c.tip * r, PI / count as f64);
        if gap.len() < 4 {
            return Err("The teeth could not be cut.".into());
        }
        let land = (TAU / count as f64 - (gap[gap.len() - 1].to_angle() - gap[0].to_angle())).max(0.0) * c.ends[0].y;
        Ok((around(&smooth(&thin_out(&gap, 0.004), 0.012 * self.module), count), land))
    }

    fn bevel(&self, c: &Cone, i: usize, color: u8) -> Result<(Manifold, f64), String> {
        let (outline, land) = self.cone_outline(c, self.teeth[i])?;
        let least = c.ends[0].x;
        if least < 0.5 || c.tip.to_degrees() > 88.0 {
            return Err("One of these gears would be flat. Use numbers of teeth that are closer together, or shorter teeth.".into());
        }
        // Everything between the meeting point and the outline, then only the
        // part that the gear needs. Whatever is inside it fits the other gear.
        let ray = |p: &DVec2| {
            let (angle, d) = (p.length() / c.reach, p.normalize_or_zero());
            (d * angle.sin()).extend(angle.cos())
        };
        let from = 0.8 * least / c.root.cos().max(0.05);
        let to = (c.back + 1.0) / c.tip.cos();
        let rings = [from, to].map(|k| outline.iter().map(|p| ray(p) * k).collect::<Vec<_>>());
        let caps = triangles(&vec![outline.clone()]);
        let teeth = skin(&rings, &[outline.len()], &caps, &caps, color)?;
        let [near, far] = c.ends;
        let still = [DVec2::ZERO; 2];
        let body = turned(still, &[(near.x, near.y), (far.x, far.y), (c.back, far.y)], color)?;
        // The front is hollow up to the feet of the teeth.
        let slope = (c.feet[0] - near) / (c.feet[0].x - near.x);
        let before = near - slope * 0.01;
        let mut cut = vec![turned(still, &[(before.x, before.y), (c.feet[0].x, c.feet[0].y)], color)?];
        if let Some(b) = self.bores[i] {
            cut.push(slab(vec![shaft(DVec2::ZERO, b, self.fit)], near.x - 1.0, c.back + 1.0, color)?);
        }
        let solid = body.intersection(&teeth).difference(&Manifold::batch_union(&cut));
        // Turned over, to stand on its back.
        Ok((solid.rotate(180.0, 0.0, 0.0).translate(0.0, 0.0, c.back), land))
    }

    // ---- Worm ----

    /// How far the thread goes along the worm in one turn, with its direction.
    fn lead(&self) -> f64 {
        PI * self.module * self.teeth[1] as f64 * if self.left { -1.0 } else { 1.0 }
    }

    /// Radius of the wheel beyond its middle, where it reaches furthest.
    fn rim(&self) -> f64 {
        self.reach_at(self.thickness / 2.0)
    }

    /// Radius of the wheel at a distance from its middle plane.
    fn reach_at(&self, s: f64) -> f64 {
        let [r, w] = self.radii();
        let throat = w - self.module;
        let wrapped = r + w - (throat * throat - s * s).max(0.0).sqrt();
        wrapped.min(r + 1.75 * self.module)
    }

    /// The outline of the wheel at a distance from its middle plane. It has the
    /// same number of points everywhere.
    fn slice(&self, s: f64) -> Result<(Vec<DVec2>, f64), String> {
        const STEPS: i32 = 48;
        const POINTS: usize = 24;
        let [r, w] = self.radii();
        let (m, tan) = (self.module, self.pressure().tan());
        let tip = self.reach_at(s);
        let shift = |y: f64| self.lead() / TAU * s.atan2(y);
        let deep = ((w + 1.25 * m).powi(2) - s * s).sqrt();
        let shallow = (r + w - tip - m).max(0.25 * w);
        let middle = shift((w * w - s * s).max(0.0).sqrt());
        // The thread, cut by this plane.
        let side = |way: f64| {
            (0..=12).map(move |i| {
                let y = shallow + (deep - shallow) * i as f64 / 12.0;
                let half = PI * m / 4.0 + self.backlash / 4.0 + (w - y.hypot(s)) * tan;
                DVec2::new(r + w - y, shift(y) - middle + half.max(0.02 * m) * way)
            })
        };
        // The wheel is on the left of the worm, so this runs clockwise.
        let thread: Vec<DVec2> = side(1.0).chain(side(-1.0).rev()).collect();
        let far = ((tip * tip - (r + w - deep).powi(2)).max(0.0).sqrt() + PI * m / 2.0) / r;
        let cuts: Vec<CrossSection> = (-STEPS..=STEPS)
            .map(|i| {
                let turn = far * i as f64 / STEPS as f64;
                let back = DVec2::from_angle(-turn);
                let mut l: Vec<DVec2> = thread.iter().map(|p| back.rotate(*p + DVec2::Y * r * turn)).collect();
                if area(&l) < 0.0 {
                    l.reverse();
                }
                section(&vec![l])
            })
            .collect();
        let all = loops_of(&CrossSection::batch_boolean(&cuts, OpType::Add));
        let l = all.into_iter().max_by(|a, b| area(a).total_cmp(&area(b))).ok_or("The wheel could not be cut.")?;
        let pitch = TAU / self.teeth[0] as f64;
        // Teeth never end in a point, so that every slice looks alike.
        let gap = trim(&l, tip, pitch / 2.0 - 0.01 / tip);
        if gap.len() < 4 {
            return Err("The wheel could not be cut.".into());
        }
        let land = (pitch - (gap[gap.len() - 1].to_angle() - gap[0].to_angle())) * tip;
        // The same points everywhere: along both sides down to the floor of the
        // gap, whose corners then line up from slice to slice.
        let floor = gap.iter().map(|p| p.length()).fold(f64::MAX, f64::min) + 0.03 * m;
        let level = |p: &DVec2| p.length() <= floor;
        let (first, last) = (gap.iter().position(level).unwrap().max(1), gap.iter().rposition(level).unwrap().min(gap.len() - 2));
        let mut even = spread(&gap[..=first], POINTS);
        even.pop();
        even.extend(spread(&gap[first..=last.max(first + 1)], 8));
        even.pop();
        even.extend(spread(&gap[last.max(first + 1)..], POINTS));
        let lean = DVec2::from_angle(middle / r);
        let start = even[even.len() - 1].to_angle();
        let mut out = Vec::new();
        for k in 0..self.teeth[0] {
            let turn = DVec2::from_angle(pitch * (k as f64 + 0.5)).rotate(lean);
            out.extend(even.iter().map(|p| turn.rotate(*p)));
            out.extend((1..4).map(|i| turn.rotate(DVec2::from_angle(start + land / tip * i as f64 / 4.0) * tip)));
        }
        Ok((out, land))
    }

    fn wheel(&self, color: u8) -> Result<(Manifold, f64), String> {
        const SLICES: usize = 20;
        let at = |i: usize| self.thickness * (i as f64 / SLICES as f64 - 0.5);
        let slices = (0..=SLICES).into_par_iter().map(|i| self.slice(at(i))).collect::<Result<Vec<_>, _>>()?;
        let land = slices.iter().map(|s| s.1).fold(f64::MAX, f64::min);
        let rings: Vec<Vec<DVec3>> = slices.iter().enumerate().map(|(i, s)| s.0.iter().map(|p| p.extend(at(i) + self.thickness / 2.0)).collect()).collect();
        let caps = [0, SLICES].map(|i| triangles(&vec![slices[i].0.clone()]));
        let solid = skin(&rings, &[rings[0].len()], &caps[0], &caps[1], color)?;
        let solid = match self.bores[0] {
            Some(b) => solid.difference(&slab(vec![shaft(DVec2::ZERO, b, self.fit)], -1.0, self.thickness + 1.0, color)?),
            None => solid,
        };
        Ok((solid, land))
    }

    fn worm(&self, color: u8) -> Result<(Manifold, f64), String> {
        let (m, w, tan) = (self.module, self.diameter / 2.0, self.pressure().tan());
        let (starts, lead) = (self.teeth[1], self.lead());
        let half = PI * m / 4.0 - self.backlash / 4.0;
        // Along the worm, half as wide as the thread is at its tip and its foot.
        let (tip, foot) = (half - m * tan, half + 1.25 * m * tan);
        let land = tip * 2.0;
        if tip <= 0.0 || foot >= PI * m / 2.0 {
            return Err("The thread does not fit. Use a smaller pressure angle or less backlash.".into());
        }
        // The same thread seen along the worm.
        let step = 5f64.to_radians();
        let per = TAU / lead.abs();
        let (tip, foot, next) = (tip * per, foot * per, PI / starts as f64);
        let mut stops: Vec<f64> = Vec::new();
        for (a, b) in [(-next, -foot), (-foot, -tip), (-tip, tip), (tip, foot), (foot, next)] {
            let n = ((b - a) / step).ceil().max(1.0) as usize;
            stops.extend((0..n).map(|i| a + (b - a) * i as f64 / n as f64));
        }
        let outline: Vec<DVec2> = (0..starts)
            .flat_map(|k| stops.iter().map(move |a| (k, *a)))
            .map(|(k, a)| {
                let r = w + ((half - a.abs() / per) / tan).clamp(-1.25 * m, m);
                DVec2::from_angle(a + TAU * k as f64 / starts as f64) * r
            })
            .collect();
        let turns = self.length / lead;
        let n = ((turns.abs() * TAU / step).ceil() as usize).max(8);
        let rings: Vec<Vec<DVec3>> = (0..=n)
            .map(|i| {
                let z = i as f64 / n as f64;
                let turn = DVec2::from_angle(turns * TAU * (z - 0.5));
                outline.iter().map(|p| turn.rotate(*p).extend(z * self.length)).collect()
            })
            .collect();
        let caps = [0, n].map(|i| triangles(&vec![rings[i].iter().map(|p| p.truncate()).collect()]));
        let thread = skin(&rings, &[outline.len()], &caps[0], &caps[1], color)?;
        // The thread fades out at both ends.
        let (inner, outer) = (w - 1.25 * m, w + m + 0.5);
        let fade = (outer - inner).min(self.length * 0.3);
        let still = [DVec2::ZERO; 2];
        let blank = turned(still, &[(0.0, inner), (fade, outer), (self.length - fade, outer), (self.length, inner)], color)?;
        let solid = thread.intersection(&blank);
        let solid = match self.bores[1] {
            Some(b) => solid.difference(&slab(vec![shaft(DVec2::ZERO, b, self.fit)], -1.0, self.length + 1.0, color)?),
            None => solid,
        };
        Ok((solid, land))
    }
}

/// Cutting in steps leaves tiny stairs at the foot of the teeth. Their two ends
/// become one point in the middle.
fn smooth(l: &[DVec2], tiny: f64) -> Vec<DVec2> {
    let mut out: Vec<DVec2> = vec![l[0]];
    for (i, p) in l.iter().enumerate().skip(1) {
        let last = out.len() - 1;
        if last > 0 && i < l.len() - 1 && p.distance(out[last]) < tiny {
            out[last] = (out[last] + *p) / 2.0;
        } else {
            out.push(*p);
        }
    }
    thin_out(&out, 0.004)
}

/// This many steps of equal length along a line, with both of its ends.
fn spread(l: &[DVec2], steps: usize) -> Vec<DVec2> {
    let mut along = vec![0.0];
    for w in l.windows(2) {
        along.push(along[along.len() - 1] + w[0].distance(w[1]));
    }
    let all = along[along.len() - 1];
    let mut at = 0;
    (0..=steps)
        .map(|i| {
            let want = all * i as f64 / steps as f64;
            while at + 2 < l.len() && along[at + 1] < want {
                at += 1;
            }
            let part = along[at + 1] - along[at];
            l[at].lerp(l[at + 1], if part > 1e-12 { ((want - along[at]) / part).clamp(0.0, 1.0) } else { 0.0 })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outlines_have_no_specks() {
        let p = Pair::new(PairKind::Bevel);
        for (i, c) in p.cones().iter().enumerate() {
            let (l, _) = p.cone_outline(c, p.teeth[i]).unwrap();
            let one = &l[..l.len() / p.teeth[i] as usize];
            let sharp = one.windows(3).filter(|w| (w[1] - w[0]).angle_to(w[2] - w[1]).abs().to_degrees() > 30.0).count();
            // The corners of the tip, and at most one at each side of the foot.
            assert!(sharp <= 4, "gear {i} has {sharp} sharp corners per tooth");
        }
    }
}
