//! Linkages and gears as simple lines and circles: pivots, rigid bars, wheels
//! that mesh, motors, and the planes everything sits on. `motion` moves it.

use crate::color::rgba;
use crate::mesh::GpuVertex;
use crate::planar::{Loops, area, loops_of, section, triangles};
use glam::{DVec2, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::f64::consts::{PI, TAU};

/// A point where parts are joined and can turn. All lengths follow from where
/// the joints are in the starting position.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Joint {
    pub id: u32,
    pub name: String,
    pub at: DVec2,
    /// Held by the base.
    pub fixed: bool,
    /// Draw the path it takes.
    pub trace: bool,
    /// Slides along a line instead of being free.
    pub rail: Option<Rail>,
    #[serde(default)]
    pub own: Own,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Rail {
    /// A slot in the base through the joint, in degrees from the right.
    Ground(f64),
    /// The line through two other joints.
    Between(u32, u32),
}

/// Something rigid. Wheels turn around its first joint.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub id: u32,
    pub name: String,
    pub joints: Vec<u32>,
    pub plane: u32,
    pub color: u8,
    /// Cannot turn.
    pub locked: bool,
    /// Sits on a shaft from elsewhere, such as that of a motor, with a hole of
    /// this shape around its first joint.
    #[serde(default)]
    pub bore: Option<Bore>,
    #[serde(default)]
    pub own: Own,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GearKind {
    #[default]
    Wheel,
    /// Teeth on the inside.
    Ring,
    /// Teeth along the line through the first two joints of its link.
    Rack,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gear {
    pub id: u32,
    pub name: String,
    pub link: u32,
    pub kind: GearKind,
    pub teeth: u32,
    pub plane: u32,
    pub color: u8,
    /// Turned by this much from having a tooth on the right, in radians. For a
    /// rack, a whole round is one tooth.
    #[serde(default)]
    pub angle: f64,
    #[serde(default)]
    pub own: Own,
}

/// Two gears whose teeth touch.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mesh(pub u32, pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DriveOn {
    /// Turns this link.
    Turn(u32),
    /// Pushes this joint along its slot in the base.
    Slide(u32),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    pub id: u32,
    pub name: String,
    pub on: DriveOn,
    /// Turns, or rounds back and forth, per minute. Below zero is clockwise.
    pub rpm: f64,
    /// Goes back and forth over this many degrees or millimetres. Zero turns
    /// all the way round.
    pub swing: f64,
    /// Where in its round it starts, in degrees.
    pub phase: f64,
}

impl Drive {
    /// How far it has gone from the start, in radians or millimetres.
    pub fn travel(&self, t: f64) -> f64 {
        let turned = self.rpm / 60.0 * TAU * t;
        if self.swing == 0.0 {
            return turned;
        }
        let size = if let DriveOn::Turn(_) = self.on { self.swing.to_radians() } else { self.swing };
        let start = self.phase.to_radians();
        size / 2.0 * (start.cos() - (start + turned).cos())
    }
}

/// A flat layer that parts sit on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Level {
    pub id: u32,
    pub name: String,
    pub thickness: f64,
    /// Free space below it.
    pub gap: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Tooth size: the pitch diameter of a wheel is this times its teeth.
    pub module: f64,
    /// How wide bars are.
    pub bar: f64,
    pub pin: f64,
    /// How thick the base below everything is.
    pub base: f64,
    /// Parts that come closer than this count as touching.
    pub clearance: f64,
    #[serde(flatten)]
    pub style: Make,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tooth {
    Spur,
    Helical,
    Herringbone,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BarStyle {
    Solid,
    /// Thin between its round ends.
    Narrow,
    /// Cut out in the middle.
    Open,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WheelStyle {
    Solid,
    Holes,
    Spokes,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JointKind {
    /// A printed pin with a cap that is pressed on.
    Pin,
    /// A metal screw that cuts into the lowest part.
    Screw,
    /// A printed pin with a split, hooked end.
    Snap,
    /// Printed as one, with gaps between the parts.
    InPlace,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EdgeStyle {
    Sharp,
    Chamfer,
    Round,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Texture {
    Smooth,
    Lines,
    Grid,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BoreShape {
    Round,
    D,
    Hex,
    Key,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bore {
    pub shape: BoreShape,
    /// The diameter, or the distance between the flats of a hexagon.
    pub size: f64,
}

/// How parts are made, for all that do not say otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Make {
    pub tooth: Tooth,
    /// Slant of helical teeth, in degrees.
    pub helix: f64,
    /// Pressure angle, in degrees.
    pub pressure: f64,
    /// Free space between the teeth of two gears.
    pub backlash: f64,
    pub bar_style: BarStyle,
    pub wheel: WheelStyle,
    pub joint: JointKind,
    /// Free space around a pin, on each side.
    pub play: f64,
    /// The same between a pin and its cap.
    pub fit: f64,
    pub edge: EdgeStyle,
    pub edge_size: f64,
    pub texture: Texture,
    /// One color for everything, instead of one for each part.
    pub color: Option<u8>,
}

impl Default for Make {
    fn default() -> Self {
        Self {
            tooth: Tooth::Spur,
            helix: 20.0,
            pressure: 20.0,
            backlash: 0.2,
            bar_style: BarStyle::Solid,
            wheel: WheelStyle::Holes,
            joint: JointKind::Pin,
            play: 0.2,
            fit: 0.05,
            edge: EdgeStyle::Chamfer,
            edge_size: 0.4,
            texture: Texture::Smooth,
            color: None,
        }
    }
}

macro_rules! own {
    ($($(#[$doc:meta])* $name:ident: $kind:ty),*) => {
        /// What one part does differently from the settings of the mechanism.
        #[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        pub struct Own {
            $($(#[$doc])* #[serde(skip_serializing_if = "Option::is_none")] pub $name: Option<$kind>,)*
        }
    };
}
own! {
    /// Shared by all gears that mesh, like the kind and slant of their teeth.
    module: f64,
    /// How wide a bar is.
    width: f64,
    pin: f64,
    /// At most that of the plane.
    thickness: f64,
    tooth: Tooth,
    helix: f64,
    pressure: f64,
    backlash: f64,
    bar_style: BarStyle,
    wheel: WheelStyle,
    joint: JointKind,
    play: f64,
    edge: EdgeStyle,
    edge_size: f64,
    texture: Texture,
    color: u8
}

impl Own {
    /// Takes over what gears that mesh must have in common.
    pub fn match_teeth(&mut self, o: &Own) {
        (self.module, self.tooth, self.helix, self.pressure) = (o.module, o.tooth, o.helix, o.pressure);
    }
    fn check(&self) -> Result<(), String> {
        let sizes = [(self.module, 0.05, 200.0, "tooth size"), (self.width, 0.05, 200.0, "width"), (self.pin, 0.05, 200.0, "pin diameter"), (self.thickness, 0.2, 200.0, "thickness")];
        for (v, low, high, name) in sizes {
            if v.is_some_and(|v| !(low..=high).contains(&v)) {
                return Err(format!("The {name} must be between {low} and {high} mm."));
            }
        }
        Make::default().with(self).check()
    }
}

impl Make {
    pub fn with(mut self, o: &Own) -> Self {
        macro_rules! take { ($($f:ident),*) => { $(if let Some(v) = o.$f { self.$f = v; })* } }
        take!(tooth, helix, pressure, backlash, bar_style, wheel, joint, play, edge, edge_size, texture);
        self.color = o.color.or(self.color);
        self
    }
    fn check(&self) -> Result<(), String> {
        let sizes = [
            (self.helix, 0.0, 45.0, "slant of the teeth", "degrees"),
            (self.pressure, 10.0, 35.0, "pressure angle", "degrees"),
            (self.backlash, 0.0, 3.0, "backlash", "mm"),
            (self.play, 0.0, 3.0, "play of the joints", "mm"),
            (self.fit, -0.5, 1.0, "cap fit", "mm"),
            (self.edge_size, 0.0, 10.0, "edge size", "mm"),
        ];
        match sizes.iter().find(|(v, low, high, ..)| !(low..=high).contains(&v)) {
            Some((_, low, high, name, unit)) => Err(format!("The {name} must be between {low} and {high} {unit}.")),
            None => Ok(()),
        }
    }
}

/// Something that is printed on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Piece {
    /// The base, with everything that cannot move.
    Base,
    Link(u32),
    /// A loose pin, for a joint that slides in a slot below everything else.
    Pin(u32),
    Cap(u32),
    /// Fills the free planes between two parts of a joint.
    Spacer(u32, u32),
}

impl Default for Settings {
    fn default() -> Self {
        Self { module: 2.0, bar: 8.0, pin: 4.0, base: 3.0, clearance: 0.3, style: Make::default() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mechanism {
    pub joints: Vec<Joint>,
    pub links: Vec<Link>,
    pub gears: Vec<Gear>,
    pub meshes: Vec<Mesh>,
    pub drives: Vec<Drive>,
    /// From the base up.
    pub planes: Vec<Level>,
    pub settings: Settings,
    pub next: u32,
    /// Which piece each body of the step is. Places of pieces that are gone
    /// stay free, so that the others keep theirs.
    #[serde(default)]
    pub slots: Vec<Option<Piece>>,
    /// Lay the pieces out flat, as they are printed.
    #[serde(default)]
    pub flat: bool,
}

/// Something with a size of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PartRef {
    Link(u32),
    Gear(u32),
    /// The pin through a joint.
    Pin(u32),
}

/// Where something new is attached: a joint that is there, or a place for a new one.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum End {
    Joint(u32),
    At(DVec2),
    /// A new one on this link, which it then belongs to.
    On(u32, DVec2),
}

pub const FEWEST_TEETH: u32 = 4;
pub const MOST_TEETH: u32 = 400;
const BAR_COLORS: [u8; 5] = [3, 4, 2, 1, 5];

impl Default for Mechanism {
    fn default() -> Self {
        let plane = Level { id: 1, name: "Plane 1".into(), thickness: 4.0, gap: 0.4 };
        Self {
            joints: vec![],
            links: vec![],
            gears: vec![],
            meshes: vec![],
            drives: vec![],
            planes: vec![plane],
            settings: Settings::default(),
            next: 2,
            slots: vec![],
            flat: false,
        }
    }
}

/// A, B, ... Z, AA, AB, ...
fn letters(mut n: usize) -> String {
    let mut out = vec![];
    loop {
        out.insert(0, b'A' + (n % 26) as u8);
        if n < 26 {
            return String::from_utf8(out).unwrap();
        }
        n = n / 26 - 1;
    }
}

fn free_name<'a>(names: impl Iterator<Item = &'a String> + Clone, make: impl Fn(usize) -> String) -> String {
    (0..).map(make).find(|n| !names.clone().any(|o| o == n)).unwrap()
}

// ---- Looking things up ----

impl Mechanism {
    pub fn joint(&self, id: u32) -> Option<&Joint> {
        self.joints.iter().find(|j| j.id == id)
    }
    pub fn joint_mut(&mut self, id: u32) -> Option<&mut Joint> {
        self.joints.iter_mut().find(|j| j.id == id)
    }
    pub fn link(&self, id: u32) -> Option<&Link> {
        self.links.iter().find(|l| l.id == id)
    }
    pub fn link_mut(&mut self, id: u32) -> Option<&mut Link> {
        self.links.iter_mut().find(|l| l.id == id)
    }
    pub fn gear(&self, id: u32) -> Option<&Gear> {
        self.gears.iter().find(|g| g.id == id)
    }
    fn at(&self, id: u32) -> DVec2 {
        self.joint(id).map_or(DVec2::ZERO, |j| j.at)
    }
    pub fn module(&self, g: &Gear) -> f64 {
        g.own.module.unwrap_or(self.settings.module)
    }
    pub fn width(&self, l: &Link) -> f64 {
        l.own.width.unwrap_or(self.settings.bar)
    }
    pub fn pin(&self, joint: u32) -> f64 {
        self.joint(joint).and_then(|j| j.own.pin).unwrap_or(self.settings.pin)
    }
    /// The radius of what holds parts apart where a pin passes free planes.
    pub fn collar(&self, joint: u32) -> f64 {
        let bore = self.links.iter().filter(|l| l.joints.first() == Some(&joint)).find_map(|l| l.bore);
        let play = self.joint(joint).map_or(self.settings.style.play, |j| self.style(&j.own).play);
        bore.map_or(self.pin(joint), |b| b.size.max(self.pin(joint))) / 2.0 + play + 1.0
    }
    pub fn style(&self, own: &Own) -> Make {
        self.settings.style.with(own)
    }
    pub fn color(&self, own: &Own, usual: u8) -> u8 {
        self.style(own).color.unwrap_or(usual)
    }
    /// Whether a link is one with the base.
    pub fn grounded(&self, l: &Link) -> bool {
        let fixed = l.joints.iter().filter(|j| self.joint(**j).is_some_and(|j| j.fixed)).count();
        fixed > 1 || l.locked && fixed == 1
    }
    /// The outer radius of a ring gear.
    pub fn rim(&self, g: &Gear) -> f64 {
        let l = self.link(g.link).map_or(self.settings.bar, |l| self.width(l));
        self.radius(g) + self.module(g) * 1.25 + l / 2.0
    }
    /// The pitch radius, or half the length of a rack.
    pub fn radius(&self, g: &Gear) -> f64 {
        let whole = self.module(g) * g.teeth as f64 / 2.0;
        if g.kind == GearKind::Rack { whole * PI } else { whole }
    }
    /// The joint a gear turns around.
    pub fn center(&self, g: &Gear) -> Option<u32> {
        self.link(g.link)?.joints.first().copied()
    }
    pub fn own_gears(&self, link: u32) -> impl Iterator<Item = &Gear> {
        self.gears.iter().filter(move |g| g.link == link)
    }
    pub fn level(&self, plane: u32) -> usize {
        self.planes.iter().position(|p| p.id == plane).unwrap_or(0)
    }
    /// The bottom and the top of every plane. The base ends at zero.
    pub fn heights(&self) -> Vec<(f64, f64)> {
        let mut z = 0.0;
        self.planes
            .iter()
            .map(|p| {
                let low = z + p.gap;
                z = low + p.thickness;
                (low, z)
            })
            .collect()
    }

    /// The bottom and the top of a part on a plane.
    pub fn slab(&self, plane: u32, own: &Own) -> (f64, f64) {
        let (low, high) = self.heights()[self.level(plane)];
        (low, own.thickness.map_or(high, |t| high.min(low + t)))
    }

    /// The wheel or rack of a link that a joint of it sits on.
    pub fn carried_by(&self, link: &Link, joint: u32) -> Option<&Gear> {
        let far = link.joints.first().map_or(0.0, |c| self.at(*c).distance(self.at(joint)));
        self.own_gears(link.id).find(|g| match g.kind {
            GearKind::Wheel => far + self.pin(joint) / 2.0 <= self.radius(g),
            GearKind::Rack => true,
            GearKind::Ring => false,
        })
    }

    /// Whether a link needs a bar of its own next to its gears.
    pub fn has_bar(&self, link: &Link) -> bool {
        link.joints.len() > 1 && link.joints.iter().any(|j| self.carried_by(link, *j).is_none())
    }

    /// The link that a joint slides along.
    pub fn rail_link(&self, j: &Joint) -> Option<&Link> {
        let Some(Rail::Between(a, b)) = j.rail else { return None };
        self.links.iter().find(|l| l.joints.contains(&a) && l.joints.contains(&b))
    }

    /// Everything a pin goes through, by the planes these are on, lowest first.
    /// The base counts as -1. None if there is nothing for it to hold.
    pub fn pin_span(&self, j: &Joint) -> Option<(i32, i32)> {
        let mut on: Vec<i32> = Vec::new();
        for l in self.links.iter().filter(|l| l.joints.contains(&j.id)) {
            if self.has_bar(l) {
                on.push(self.level(l.plane) as i32);
            }
            for g in self.own_gears(l.id) {
                let held = match g.kind {
                    GearKind::Wheel => l.joints[0] == j.id || self.carried_by(l, j.id).is_some_and(|c| c.id == g.id),
                    GearKind::Rack => true,
                    GearKind::Ring => false,
                };
                if held {
                    on.push(self.level(g.plane) as i32);
                }
            }
        }
        if on.is_empty() {
            return None;
        }
        on.extend(self.rail_link(j).map(|l| self.level(l.plane) as i32));
        if j.fixed || matches!(j.rail, Some(Rail::Ground(_))) {
            on.push(-1);
        }
        Some((*on.iter().min()?, *on.iter().max()?))
    }

    /// Finds out whether all numbers make sense, for anything typed in.
    pub fn check(&self) -> Result<(), String> {
        let s = &self.settings;
        let sizes = [(s.module, "tooth size"), (s.bar, "bar width"), (s.pin, "pin diameter"), (s.base, "base thickness")];
        for (v, name) in sizes {
            if !(0.05..=200.0).contains(&v) {
                return Err(format!("The {name} must be between 0.05 and 200 mm."));
            }
        }
        s.style.check()?;
        for o in self.joints.iter().map(|j| &j.own).chain(self.links.iter().map(|l| &l.own)).chain(self.gears.iter().map(|g| &g.own)) {
            o.check()?;
        }
        // A step can make 255 bodies.
        if self.pieces().len() > 250 {
            return Err("This would take more than 250 pieces. Split it into two mechanisms.".into());
        }
        if s.pin >= s.bar || self.links.iter().any(|l| self.has_bar(l) && l.joints.iter().any(|j| self.pin(*j) >= self.width(l))) {
            return Err("Bars must be wider than the pins that go through them.".into());
        }
        if self.links.iter().filter_map(|l| l.bore).any(|b| !(0.5..=100.0).contains(&b.size)) {
            return Err("A shaft must be between 0.5 and 100 mm thick.".into());
        }
        if !(0.0..=10.0).contains(&s.clearance) {
            return Err("The clearance must be between 0 and 10 mm.".into());
        }
        if self.planes.iter().any(|p| !(0.1..=200.0).contains(&p.thickness) || !(0.0..=200.0).contains(&p.gap)) {
            return Err("A plane must be 0.1 to 200 mm thick, with a gap of 0 to 200 mm.".into());
        }
        if self.gears.iter().any(|g| !(FEWEST_TEETH..=MOST_TEETH).contains(&g.teeth)) {
            return Err(format!("A gear has {FEWEST_TEETH} to {MOST_TEETH} teeth."));
        }
        if self.drives.iter().any(|d| !(d.rpm.abs() <= 1000.0 && d.swing.abs() <= 3600.0 && d.phase.is_finite())) {
            return Err("A motor turns at most 1000 times a minute and swings by at most 3600.".into());
        }
        if self.joints.iter().any(|j| !j.at.is_finite()) {
            return Err("That is not a position.".into());
        }
        Ok(())
    }

    pub fn part_name(&self, p: PartRef) -> String {
        match p {
            PartRef::Link(id) => self.link(id).map(|l| l.name.clone()),
            PartRef::Gear(id) => self.gear(id).map(|g| g.name.clone()),
            PartRef::Pin(id) => self.joint(id).map(|j| format!("the pin at {}", j.name)),
        }
        .unwrap_or_default()
    }

    pub fn meshed(&self, a: u32, b: u32) -> bool {
        self.meshes.iter().any(|m| *m == Mesh(a, b) || *m == Mesh(b, a))
    }

    /// How far apart two gears must be for their teeth to touch. For a rack this
    /// is the distance to its line. None if they can never mesh.
    pub fn reach(&self, a: &Gear, b: &Gear) -> Option<f64> {
        use GearKind::*;
        if (self.module(a) - self.module(b)).abs() > 1e-9 {
            return None;
        }
        let (r, s) = (self.radius(a), self.radius(b));
        match (a.kind, b.kind) {
            (Wheel, Wheel) => Some(r + s),
            (Ring, Wheel) => Some(r - s).filter(|d| *d > 0.0),
            (Wheel, Ring) => Some(s - r).filter(|d| *d > 0.0),
            (Rack, Wheel) => Some(s + self.rack_rise(a)),
            (Wheel, Rack) => Some(r + self.rack_rise(b)),
            _ => None,
        }
    }

    /// How far the teeth of a rack are above the line through its joints, so
    /// that pins there are clear of the gear.
    pub fn rack_rise(&self, g: &Gear) -> f64 {
        self.link(g.link).map_or(self.settings.bar, |l| self.width(l)) / 2.0 + self.module(g)
    }

    /// The line through the joints of a rack: a point on it, and its direction.
    pub fn rack_line(&self, g: &Gear) -> Option<(DVec2, DVec2)> {
        let l = self.link(g.link)?;
        let (a, b) = (self.at(*l.joints.first()?), self.at(*l.joints.get(1)?));
        Some((a, (b - a).try_normalize()?))
    }

    /// How far `b` would have to move for the two to mesh.
    pub fn gap(&self, a: &Gear, b: &Gear) -> Option<DVec2> {
        let want = self.reach(a, b)?;
        let (p, q) = (self.at(self.center(a)?), self.at(self.center(b)?));
        for (rack, wheel, side) in [(a, q, 1.0), (b, p, -1.0)] {
            if rack.kind == GearKind::Rack {
                let (on, along) = self.rack_line(rack)?;
                let off = along.perp_dot(wheel - on);
                let to = if off < 0.0 { -want } else { want };
                return Some(along.perp() * (to - off) * side);
            }
        }
        let dir = (q - p).try_normalize().unwrap_or(DVec2::X);
        Some(p + dir * want - q)
    }

    /// Gears connected through their teeth, including this one.
    pub fn train(&self, gear: u32) -> Vec<u32> {
        let mut out = vec![gear];
        let mut i = 0;
        while i < out.len() {
            for m in &self.meshes {
                let other = if m.0 == out[i] { m.1 } else if m.1 == out[i] { m.0 } else { continue };
                if !out.contains(&other) {
                    out.push(other);
                }
            }
            i += 1;
        }
        out
    }

    pub fn bounds(&self) -> Option<[DVec2; 2]> {
        let mut all: Vec<DVec2> = Vec::new();
        for j in &self.joints {
            let widest = self.links.iter().filter(|l| l.joints.contains(&j.id)).map(|l| self.width(l)).fold(self.settings.bar, f64::max);
            let r = DVec2::splat(widest / 2.0);
            all.extend([j.at - r, j.at + r]);
        }
        for g in self.gears.iter().filter(|g| g.kind != GearKind::Rack) {
            let (c, r) = (self.at(self.center(g).unwrap_or(0)), DVec2::splat(if g.kind == GearKind::Ring { self.rim(g) } else { self.radius(g) + self.module(g) }));
            all.extend([c - r, c + r]);
        }
        for g in self.gears.iter().filter(|g| g.kind == GearKind::Rack) {
            all.extend(self.rack_ends(g).into_iter().flatten());
        }
        crate::planar::bounds(&all)
    }

    /// The line where the teeth of a rack touch the gear, from end to end.
    pub fn rack_ends(&self, g: &Gear) -> Option<[DVec2; 2]> {
        let l = self.link(g.link)?;
        let (_, along) = self.rack_line(g)?;
        let middle = (self.at(l.joints[0]) + self.at(l.joints[1])) / 2.0 - self.rack_down(g) * self.rack_rise(g);
        Some([middle - along * self.radius(g), middle + along * self.radius(g)])
    }
}

// ---- Changing it ----

impl Mechanism {
    fn number(&mut self) -> u32 {
        self.next += 1;
        self.next - 1
    }

    pub fn add_joint(&mut self, at: DVec2, fixed: bool) -> u32 {
        let id = self.number();
        let name = free_name(self.joints.iter().map(|j| &j.name), letters);
        self.joints.push(Joint { id, name, at, fixed, trace: false, rail: None, own: Own::default() });
        id
    }

    pub fn end(&mut self, end: End, fixed: bool) -> u32 {
        match end {
            End::Joint(id) if self.joint(id).is_some() => id,
            End::Joint(_) => self.add_joint(DVec2::ZERO, fixed),
            End::At(at) => self.add_joint(at, fixed),
            End::On(link, at) => {
                let id = self.add_joint(at, false);
                self.link_mut(link).into_iter().for_each(|l| l.joints.push(id));
                id
            }
        }
    }

    fn new_link(&mut self, joints: Vec<u32>) -> u32 {
        let id = self.number();
        let name = free_name(self.links.iter().map(|l| &l.name), |n| format!("Bar {}", n + 1));
        let color = BAR_COLORS[self.links.len() % BAR_COLORS.len()];
        self.links.push(Link { id, name, joints, plane: self.planes[0].id, color, locked: false, bore: None, own: Own::default() });
        id
    }

    /// The lowest plane where nothing is attached to the same joints.
    fn free_plane(&mut self, link: u32) -> u32 {
        let own = self.link(link).map(|l| l.joints.clone()).unwrap_or_default();
        let mut taken: HashSet<u32> = HashSet::new();
        for l in self.links.iter().filter(|l| l.id != link && l.joints.iter().any(|j| own.contains(j))) {
            if self.has_bar(l) {
                taken.insert(l.plane);
            }
            taken.extend(self.own_gears(l.id).map(|g| g.plane));
        }
        taken.extend(self.own_gears(link).map(|g| g.plane));
        match self.planes.iter().find(|p| !taken.contains(&p.id)) {
            Some(p) => p.id,
            None => self.add_plane(),
        }
    }

    pub fn add_bar(&mut self, joints: Vec<u32>) -> Result<u32, String> {
        let mut seen = HashSet::new();
        if joints.len() < 2 || !joints.iter().all(|j| seen.insert(*j) && self.joint(*j).is_some()) {
            return Err("A bar goes from one pivot to another one.".into());
        }
        if joints.len() == 2 && self.links.iter().any(|l| joints.iter().all(|j| l.joints.contains(j))) {
            return Err("These two pivots are already on the same part.".into());
        }
        let id = self.new_link(joints);
        let plane = self.free_plane(id);
        self.link_mut(id).unwrap().plane = plane;
        Ok(id)
    }

    /// Adds a wheel around a joint, on a part that is there or on its own.
    pub fn add_gear(&mut self, center: u32, teeth: u32, kind: GearKind, link: Option<u32>) -> u32 {
        let own = link.filter(|l| self.link(*l).is_some_and(|l| l.joints.first() == Some(&center)));
        let link = own.unwrap_or_else(|| self.new_link(vec![center]));
        let id = self.number();
        let name = free_name(self.gears.iter().map(|g| &g.name), |n| format!("{} {}", if kind == GearKind::Rack { "Rack" } else { "Gear" }, n + 1));
        let color = [0, 5, 2, 3, 4][self.gears.len() % 5];
        if own.is_none() {
            self.link_mut(link).unwrap().name = name.clone();
        }
        let teeth = teeth.clamp(FEWEST_TEETH, MOST_TEETH);
        let gear = Gear { id, name, link, kind, teeth, plane: self.planes[0].id, color, angle: 0.0, own: Own::default() };
        self.gears.push(gear);
        let plane = self.shared_plane(id);
        self.gears.last_mut().unwrap().plane = plane;
        id
    }

    /// The lowest plane without another part around the same joint.
    fn shared_plane(&mut self, gear: u32) -> u32 {
        let g = self.gear(gear).unwrap().clone();
        let own = self.link(g.link).unwrap().clone();
        let mut taken = HashSet::new();
        for l in self.links.iter().filter(|l| l.joints.iter().any(|j| own.joints.contains(j))) {
            if self.has_bar(l) {
                taken.insert(l.plane);
            }
            taken.extend(self.own_gears(l.id).filter(|o| o.id != gear).map(|g| g.plane));
        }
        match self.planes.iter().find(|p| !taken.contains(&p.id)) {
            Some(p) => p.id,
            None => self.add_plane(),
        }
    }

    /// A rack under a wheel, sliding from left to right.
    pub fn add_rack(&mut self, pinion: u32, teeth: u32) -> Result<u32, String> {
        let g = self.gear(pinion).filter(|g| g.kind == GearKind::Wheel).cloned().ok_or("Select the gear that the rack goes with first.")?;
        let at = self.at(self.center(&g).unwrap()) - DVec2::Y * (self.radius(&g) + self.settings.bar / 2.0 + self.module(&g));
        let half = (self.module(&g) * teeth as f64 * PI / 2.0 - self.settings.bar).max(self.settings.bar) * 0.6;
        let ends = [-half, half].map(|x| self.add_joint(at + DVec2::X * x, false));
        for e in ends {
            self.joint_mut(e).unwrap().rail = Some(Rail::Ground(0.0));
        }
        let link = self.new_link(ends.to_vec());
        let id = self.add_gear(ends[0], teeth, GearKind::Rack, Some(link));
        let name = self.gear(id).unwrap().name.clone();
        self.link_mut(link).unwrap().name = name;
        self.mesh(pinion, id);
        Ok(id)
    }

    /// Lets two gears drive each other. They have to be on the same plane.
    pub fn mesh(&mut self, a: u32, b: u32) {
        if a == b || self.meshed(a, b) {
            return;
        }
        if let Some(plane) = self.gear(a).map(|g| g.plane) {
            self.set_gear_plane(b, plane);
        }
        self.share_teeth(a, b);
        self.meshes.push(Mesh(a, b));
        self.align();
    }

    /// Gives a gear, and all that mesh with it, the kind of teeth another has.
    pub fn share_teeth(&mut self, from: u32, to: u32) {
        let Some(own) = self.gear(from).map(|g| g.own) else { return };
        let all = self.train(to);
        self.gears.iter_mut().filter(|g| all.contains(&g.id)).for_each(|g| g.own.match_teeth(&own));
    }

    /// Gears that mesh move to another plane together.
    pub fn set_gear_plane(&mut self, gear: u32, plane: u32) {
        let all = self.train(gear);
        self.gears.iter_mut().filter(|g| all.contains(&g.id)).for_each(|g| g.plane = plane);
    }

    /// Moves joints. A gear that comes within `snap` of another one meshes with
    /// it, and one that is pulled further away lets go.
    pub fn place(&mut self, places: &[(u32, DVec2)], snap: f64) {
        for (id, at) in places {
            if let Some(j) = self.joint_mut(*id) {
                j.at = at.clamp(DVec2::splat(-5000.0), DVec2::splat(5000.0));
            }
        }
        let moved: Vec<u32> = places.iter().map(|p| p.0).collect();
        let goes = |m: &Self, g: &Gear| m.center(g).is_some_and(|c| moved.contains(&c));
        let own: Vec<Gear> = self.gears.iter().filter(|g| goes(self, g)).cloned().collect();
        for g in own {
            let others: Vec<Gear> = self.gears.iter().filter(|o| o.link != g.link && !goes(self, o) && self.center(o) != self.center(&g)).cloned().collect();
            let mut close: Vec<(f64, Gear)> = others.into_iter().filter_map(|o| Some((self.gap(&o, &g)?.length(), o))).collect();
            close.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (far, o) in &close {
                if self.meshed(g.id, o.id) && *far > snap.max(1e-6) {
                    self.meshes.retain(|m| *m != Mesh(g.id, o.id) && *m != Mesh(o.id, g.id));
                }
            }
            let touching: Vec<Gear> = close.into_iter().filter(|c| c.0 <= snap || self.meshed(g.id, c.1.id)).take(2).map(|c| c.1).collect();
            for o in &touching {
                self.mesh(o.id, g.id);
            }
            // Taking turns finds the spot that suits both.
            for _ in 0..60 {
                for o in &touching {
                    let by = self.gap(o, &g).unwrap_or_default();
                    moved.iter().for_each(|id| {
                        if let Some(j) = self.joint_mut(*id) {
                            j.at += by;
                        }
                    });
                }
            }
        }
        self.align();
    }

    /// After gears changed size: moves them so that they touch again. What has
    /// the most attached to it stays where it is.
    pub fn settle(&mut self, changed: Option<u32>) {
        let mut open: Vec<u32> = self.gears.iter().map(|g| g.id).collect();
        while let Some(&first) = open.first() {
            let train = self.train(first);
            open.retain(|g| !train.contains(g));
            let weight = |id: &u32| {
                let g = self.gear(*id).unwrap();
                let own = &self.link(g.link).unwrap().joints;
                let held = self.links.iter().filter(|l| l.id != g.link && l.joints.iter().any(|j| own.contains(j))).count();
                2 * held + (Some(*id) != changed) as usize
            };
            let root = *train.iter().rev().max_by_key(|id| weight(id)).unwrap();
            let mut done = vec![root];
            let mut stay: HashSet<u32> = self.link(self.gear(root).unwrap().link).unwrap().joints.iter().copied().collect();
            let mut i = 0;
            while i < done.len() {
                let a = self.gear(done[i]).unwrap().clone();
                for id in train.clone() {
                    if done.contains(&id) || !self.meshed(a.id, id) {
                        continue;
                    }
                    let b = self.gear(id).unwrap().clone();
                    let by = self.gap(&a, &b).unwrap_or_default();
                    let joints = self.link(b.link).unwrap().joints.clone();
                    if self.center(&b).is_some_and(|c| !stay.contains(&c)) {
                        for j in joints {
                            if stay.insert(j)
                                && let Some(j) = self.joint_mut(j)
                            {
                                j.at += by;
                            }
                        }
                    }
                    done.push(id);
                }
                i += 1;
            }
        }
        self.align();
    }

    /// Makes one rigid part of two that share a joint.
    pub fn fasten(&mut self, a: u32, b: u32) -> Result<(), String> {
        let (Some(x), Some(y)) = (self.link(a).cloned(), self.link(b).cloned()) else { return Err("Select two parts first.".into()) };
        if a == b || !x.joints.iter().any(|j| y.joints.contains(j)) {
            return Err("Only parts that share a pivot can be fastened together.".into());
        }
        let geared = |l: &Link| self.own_gears(l.id).next().is_some();
        // The part with gears decides the middle.
        let (keep, gone) = if geared(&y) && !geared(&x) { (y.clone(), x.clone()) } else { (x.clone(), y.clone()) };
        if geared(&x) && geared(&y) && x.joints[0] != y.joints[0] {
            return Err("These gears turn around different pivots, so they cannot be one part.".into());
        }
        if self.meshes.iter().any(|m| [m.0, m.1].iter().all(|g| self.gear(*g).is_some_and(|g| g.link == a || g.link == b))) {
            return Err("These gears drive each other, so they cannot be one part.".into());
        }
        let plane = if self.has_bar(&keep) { keep.plane } else { gone.plane };
        let l = self.link_mut(keep.id).unwrap();
        l.joints.extend(gone.joints.iter().filter(|j| !keep.joints.contains(j)));
        l.locked |= gone.locked;
        l.plane = plane;
        self.gears.iter_mut().filter(|g| g.link == gone.id).for_each(|g| g.link = keep.id);
        let driven = self.drives.iter().any(|d| d.on == DriveOn::Turn(keep.id));
        if driven {
            self.drives.retain(|d| d.on != DriveOn::Turn(gone.id));
        }
        self.drives.iter_mut().filter(|d| d.on == DriveOn::Turn(gone.id)).for_each(|d| d.on = DriveOn::Turn(keep.id));
        self.links.retain(|l| l.id != gone.id);
        Ok(())
    }

    /// Joins what is attached to one joint to another one.
    pub fn weld(&mut self, from: u32, to: u32) -> Result<(), String> {
        if from == to || self.joint(from).is_none() || self.joint(to).is_none() {
            return Ok(());
        }
        if self.links.iter().any(|l| l.joints.contains(&from) && l.joints.contains(&to)) {
            return Err("These two pivots are on the same part, so they cannot be joined.".into());
        }
        let old = self.joints.iter().position(|j| j.id == from).map(|i| self.joints.remove(i)).unwrap();
        for l in &mut self.links {
            l.joints.iter_mut().filter(|j| **j == from).for_each(|j| *j = to);
        }
        for j in &mut self.joints {
            if let Some(Rail::Between(a, b)) = &mut j.rail {
                [a, b].into_iter().filter(|e| **e == from).for_each(|e| *e = to);
            }
        }
        if let Some(j) = self.joint_mut(to) {
            j.fixed |= old.fixed;
            j.trace |= old.trace;
            j.rail = j.rail.or(old.rail);
        }
        self.drives.iter_mut().filter(|d| d.on == DriveOn::Slide(from)).for_each(|d| d.on = DriveOn::Slide(to));
        self.tidy();
        self.settle(None);
        Ok(())
    }

    /// Changes the distance between the two joints of a bar.
    pub fn set_length(&mut self, link: u32, length: f64) {
        let Some(&[a, b]) = self.link(link).and_then(|l| l.joints.get(..2)?.first_chunk::<2>()) else { return };
        let held = |m: &Self, j: u32| {
            let own = m.joint(j).is_some_and(|j| j.fixed || j.rail.is_some()) as usize;
            own * 100 + m.links.iter().filter(|l| l.joints.contains(&j)).count()
        };
        let (stay, go) = if held(self, a) >= held(self, b) { (a, b) } else { (b, a) };
        let dir = (self.at(go) - self.at(stay)).try_normalize().unwrap_or(DVec2::X);
        let to = self.at(stay) + dir * length.clamp(0.1, 5000.0);
        self.place(&[(go, to)], 1e-6);
    }

    pub fn remove(&mut self, joints: &[u32], links: &[u32], gears: &[u32]) {
        let mut touched: HashSet<u32> = HashSet::new();
        for l in self.links.iter().filter(|l| links.contains(&l.id) || self.own_gears(l.id).any(|g| gears.contains(&g.id))) {
            touched.extend(&l.joints);
        }
        self.gears.retain(|g| !gears.contains(&g.id) && !links.contains(&g.link));
        self.links.retain(|l| !links.contains(&l.id));
        for l in self.links.iter().filter(|l| l.joints.iter().any(|j| joints.contains(j))) {
            touched.extend(&l.joints);
        }
        // Wheels go with the joint they turn around.
        let gone: Vec<u32> = self.links.iter().filter(|l| l.joints.first().is_some_and(|j| joints.contains(j))).map(|l| l.id).collect();
        self.gears.retain(|g| !gone.contains(&g.link));
        self.links.iter_mut().for_each(|l| l.joints.retain(|j| !joints.contains(j)));
        self.joints.retain(|j| !joints.contains(&j.id));
        self.tidy();
        // Pivots that only the removed parts used go as well.
        let used: HashSet<u32> = self.links.iter().flat_map(|l| l.joints.iter().copied()).collect();
        self.joints.retain(|j| used.contains(&j.id) || !touched.contains(&j.id));
        self.tidy();
    }

    /// Drops everything that refers to something that is gone.
    pub fn tidy(&mut self) {
        let geared: HashSet<u32> = self.gears.iter().map(|g| g.link).collect();
        self.links.retain(|l| l.joints.len() > 1 || geared.contains(&l.id) && !l.joints.is_empty());
        let links: HashSet<u32> = self.links.iter().map(|l| l.id).collect();
        let racks: HashSet<u32> = self.links.iter().filter(|l| l.joints.len() > 1).map(|l| l.id).collect();
        self.gears.retain(|g| links.contains(&g.link) && (g.kind != GearKind::Rack || racks.contains(&g.link)));
        let gears: HashSet<u32> = self.gears.iter().map(|g| g.id).collect();
        self.meshes.retain(|m| gears.contains(&m.0) && gears.contains(&m.1));
        let joints: HashSet<u32> = self.joints.iter().map(|j| j.id).collect();
        for j in &mut self.joints {
            if matches!(j.rail, Some(Rail::Between(a, b)) if a == b || a == j.id || b == j.id || !joints.contains(&a) || !joints.contains(&b)) {
                j.rail = None;
            }
        }
        let slots: HashSet<u32> = self.joints.iter().filter(|j| matches!(j.rail, Some(Rail::Ground(_))) && !j.fixed).map(|j| j.id).collect();
        self.drives.retain(|d| match d.on {
            DriveOn::Turn(l) => links.contains(&l),
            DriveOn::Slide(j) => slots.contains(&j),
        });
        let first = self.planes[0].id;
        let planes: HashSet<u32> = self.planes.iter().map(|p| p.id).collect();
        self.links.iter_mut().map(|l| &mut l.plane).chain(self.gears.iter_mut().map(|g| &mut g.plane)).filter(|p| !planes.contains(p)).for_each(|p| *p = first);
    }

    pub fn add_drive(&mut self, on: DriveOn) -> Result<u32, String> {
        if self.drives.iter().any(|d| d.on == on) {
            return Err("This already has a motor.".into());
        }
        let ok = match on {
            DriveOn::Turn(l) => self.link(l).is_some_and(|l| l.joints.iter().any(|j| self.joint(*j).is_some_and(|j| j.fixed))),
            DriveOn::Slide(j) => self.joint(j).is_some_and(|j| !j.fixed && matches!(j.rail, Some(Rail::Ground(_)))),
        };
        if !ok {
            return Err("A motor needs a bar or gear on a fixed pivot, or a pivot in a slot of the base.".into());
        }
        if let DriveOn::Turn(l) = on {
            // It turns around the fixed pivot, so that one comes first.
            let fixed: HashSet<u32> = self.joints.iter().filter(|j| j.fixed).map(|j| j.id).collect();
            let geared = self.own_gears(l).next().is_some();
            if let Some(l) = self.link_mut(l).filter(|_| !geared)
                && let Some(i) = l.joints.iter().position(|j| fixed.contains(j))
            {
                l.joints.swap(0, i);
            }
        }
        let id = self.number();
        let name = free_name(self.drives.iter().map(|d| &d.name), |n| format!("Motor {}", n + 1));
        let swing = if let DriveOn::Slide(_) = on { 20.0 } else { 0.0 };
        self.drives.push(Drive { id, name, on, rpm: 10.0, swing, phase: 0.0 });
        Ok(id)
    }

    pub fn add_plane(&mut self) -> u32 {
        let id = self.number();
        let name = free_name(self.planes.iter().map(|p| &p.name), |n| format!("Plane {}", n + 1));
        let like = self.planes.last().unwrap();
        self.planes.push(Level { id, name, thickness: like.thickness, gap: like.gap });
        id
    }

    /// What was on a removed plane moves to the one below.
    pub fn remove_plane(&mut self, id: u32) {
        let at = self.level(id);
        if self.planes.len() < 2 || self.planes[at].id != id {
            return;
        }
        self.planes.remove(at);
        let to = self.planes[at.saturating_sub(1)].id;
        self.links.iter_mut().map(|l| &mut l.plane).chain(self.gears.iter_mut().map(|g| &mut g.plane)).filter(|p| **p == id).for_each(|p| *p = to);
    }

    pub fn scale(&mut self, by: f64) {
        let middle = self.bounds().map_or(DVec2::ZERO, |[a, b]| (a + b) / 2.0);
        self.joints.iter_mut().for_each(|j| j.at = middle + (j.at - middle) * by);
        self.settings.module *= by;
        self.gears.iter_mut().filter_map(|g| g.own.module.as_mut()).for_each(|m| *m *= by);
        self.drives.iter_mut().filter(|d| matches!(d.on, DriveOn::Slide(_))).for_each(|d| d.swing *= by);
    }

    /// Pairs of gears one after the other, each driven by the one before.
    pub fn add_train(&mut self, at: DVec2, stages: &[[u32; 2]]) {
        let start = self.add_joint(at, true);
        let mut last = self.add_gear(start, stages.first().map_or(12, |s| s[0]), GearKind::Wheel, None);
        let motor = self.gear(last).unwrap().link;
        for (i, [a, b]) in stages.iter().enumerate() {
            if i > 0 {
                // The next small gear sits on the same shaft as the last large one.
                let g = self.gear(last).unwrap().clone();
                last = self.add_gear(self.center(&g).unwrap(), *a, GearKind::Wheel, Some(g.link));
            }
            let g = self.gear(last).unwrap().clone();
            let far = (a + b) as f64 * self.settings.module / 2.0;
            let next = self.add_joint(self.at(self.center(&g).unwrap()) + DVec2::X * far, true);
            let id = self.add_gear(next, *b, GearKind::Wheel, None);
            self.mesh(last, id);
            last = id;
        }
        let _ = self.add_drive(DriveOn::Turn(motor));
    }

    /// Adds all of another mechanism, moved by `by`.
    /// Copies parts with all that sits on them, a little to the side. Returns the new pivots.
    pub fn duplicate(&mut self, joints: &[u32], links: &[u32], gears: &[u32], by: DVec2) -> Vec<u32> {
        let mut new = self.clone();
        let whole: HashSet<u32> = links.iter().copied().chain(self.gears.iter().filter(|g| gears.contains(&g.id)).map(|g| g.link)).collect();
        new.links.retain(|l| whole.contains(&l.id));
        let on: HashSet<u32> = joints.iter().copied().chain(new.links.iter().flat_map(|l| l.joints.clone())).collect();
        new.joints.retain(|j| on.contains(&j.id));
        new.joints.iter_mut().filter(|j| matches!(j.rail, Some(Rail::Between(a, b)) if !on.contains(&a) || !on.contains(&b))).for_each(|j| j.rail = None);
        new.gears.retain(|g| whole.contains(&g.link));
        let left: HashSet<u32> = new.gears.iter().map(|g| g.id).collect();
        new.meshes.retain(|m| left.contains(&m.0) && left.contains(&m.1));
        new.drives.retain(|d| match d.on {
            DriveOn::Turn(l) => whole.contains(&l),
            DriveOn::Slide(j) => on.contains(&j),
        });
        if new.joints.is_empty() { vec![] } else { self.insert(&new, by) }
    }

    pub fn insert(&mut self, other: &Mechanism, by: DVec2) -> Vec<u32> {
        let shift = self.next;
        let names: HashSet<String> = self.joints.iter().map(|j| j.name.clone()).chain(self.links.iter().map(|l| l.name.clone())).chain(self.gears.iter().map(|g| g.name.clone())).collect();
        let empty = self.joints.is_empty();
        let mut new = other.clone();
        if empty {
            self.settings = new.settings;
        } else if !new.gears.is_empty() {
            // All gears have teeth of the same size.
            new.scale(self.settings.module / new.settings.module);
        }
        new.joints.iter_mut().for_each(|j| {
            j.id += shift;
            j.at += by;
            if let Some(Rail::Between(a, b)) = &mut j.rail {
                (*a, *b) = (*a + shift, *b + shift);
            }
        });
        new.links.iter_mut().for_each(|l| {
            (l.id, l.plane) = (l.id + shift, l.plane + shift);
            l.joints.iter_mut().for_each(|j| *j += shift);
        });
        new.gears.iter_mut().for_each(|g| (g.id, g.link, g.plane) = (g.id + shift, g.link + shift, g.plane + shift));
        new.meshes.iter_mut().for_each(|m| (m.0, m.1) = (m.0 + shift, m.1 + shift));
        new.drives.iter_mut().for_each(|d| {
            d.id += shift;
            match &mut d.on {
                DriveOn::Turn(i) | DriveOn::Slide(i) => *i += shift,
            }
        });
        new.planes.iter_mut().for_each(|p| p.id += shift);
        self.next = shift + new.next;
        if empty {
            self.planes = new.planes;
        } else {
            // Planes are shared, from the lowest up.
            while self.planes.len() < new.planes.len() {
                self.add_plane();
            }
            let to: Vec<(u32, u32)> = new.planes.iter().zip(&self.planes).map(|(a, b)| (a.id, b.id)).collect();
            let map = |p: &mut u32| *p = to.iter().find(|t| t.0 == *p).map_or(*p, |t| t.1);
            new.links.iter_mut().for_each(|l| map(&mut l.plane));
            new.gears.iter_mut().for_each(|g| map(&mut g.plane));
        }
        let ids = new.joints.iter().map(|j| j.id).collect();
        for mut j in new.joints {
            if names.contains(&j.name) {
                j.name = free_name(self.joints.iter().map(|j| &j.name), letters);
            }
            self.joints.push(j);
        }
        for mut l in new.links {
            if names.contains(&l.name) {
                l.name = free_name(self.links.iter().map(|l| &l.name), |n| format!("Bar {}", n + 1));
            }
            self.links.push(l);
        }
        for mut g in new.gears {
            if names.contains(&g.name) {
                g.name = free_name(self.gears.iter().map(|g| &g.name), |n| format!("Gear {}", n + 1));
            }
            self.gears.push(g);
        }
        for mut d in new.drives {
            d.name = free_name(self.drives.iter().map(|d| &d.name), |n| format!("Motor {}", n + 1));
            self.drives.push(d);
        }
        self.meshes.extend(new.meshes);
        ids
    }
}

// ---- Ready-made ones ----

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Template {
    FourBar,
    SliderCrank,
    Scissor,
    Parallel,
    Jansen,
    Klann,
    /// A Jansen leg turned by a small gear.
    GearedLeg,
    RackPinion,
    Planetary { sun: u32, planet: u32, count: u32 },
}

/// Where two circles meet, on the left of the way from `a` to `b`.
fn meet(a: DVec2, r: f64, b: DVec2, s: f64) -> DVec2 {
    let d = b - a;
    let along = (r * r - s * s + d.length_squared()) / (2.0 * d.length());
    let up = (r * r - along * along).max(0.0).sqrt();
    a + d.normalize() * along + d.normalize().perp() * up
}

impl Template {
    pub fn build(&self) -> Result<Mechanism, String> {
        let mut m = Mechanism::default();
        let p = DVec2::new;
        match *self {
            Template::FourBar => {
                let (a, b) = (m.add_joint(p(-25.0, 0.0), true), m.add_joint(p(25.0, 0.0), true));
                let (c, d) = (m.add_joint(p(-25.0, 15.0), false), m.add_joint(p(15.0, 35.0), false));
                let crank = m.add_bar(vec![a, c])?;
                m.add_bar(vec![c, d])?;
                m.add_bar(vec![b, d])?;
                m.joint_mut(d).unwrap().trace = true;
                m.add_drive(DriveOn::Turn(crank))?;
            }
            Template::SliderCrank => {
                let a = m.add_joint(p(-30.0, 0.0), true);
                let (b, c) = (m.add_joint(p(-15.0, 0.0), false), m.add_joint(p(35.0, 0.0), false));
                m.joint_mut(c).unwrap().rail = Some(Rail::Ground(0.0));
                let crank = m.add_bar(vec![a, b])?;
                m.add_bar(vec![b, c])?;
                m.add_drive(DriveOn::Turn(crank))?;
            }
            Template::Scissor => {
                // Crossing bars of equal length; the lowest left one is held.
                let (w, h) = (40.0, 24.0);
                let at = |i: i32, right: bool| p(if right { w } else { 0.0 }, h * i as f64);
                let mut low = [m.add_joint(at(0, false), true), m.add_joint(at(0, true), false)];
                m.joint_mut(low[1]).unwrap().rail = Some(Rail::Ground(0.0));
                let slide = low[1];
                for i in 0..3 {
                    let middle = m.add_joint((at(i, false) + at(i + 1, true)) / 2.0, false);
                    let high = [m.add_joint(at(i + 1, false), false), m.add_joint(at(i + 1, true), false)];
                    m.add_bar(vec![low[0], middle, high[1]])?;
                    m.add_bar(vec![low[1], middle, high[0]])?;
                    low = high;
                }
                m.joint_mut(low[0]).unwrap().trace = true;
                let d = m.add_drive(DriveOn::Slide(slide))?;
                m.drives.iter_mut().filter(|o| o.id == d).for_each(|d| d.swing = -22.0);
            }
            Template::Parallel => {
                let (a, b) = (m.add_joint(p(-25.0, 0.0), true), m.add_joint(p(25.0, 0.0), true));
                let lean = p(12.0, 28.0);
                let (c, d) = (m.add_joint(p(-25.0, 0.0) + lean, false), m.add_joint(p(25.0, 0.0) + lean, false));
                let e = m.add_joint(p(45.0, 0.0) + lean, false);
                let arm = m.add_bar(vec![a, c])?;
                m.add_bar(vec![b, d])?;
                m.add_bar(vec![c, d, e])?;
                m.joint_mut(e).unwrap().trace = true;
                let d = m.add_drive(DriveOn::Turn(arm))?;
                m.drives.iter_mut().filter(|o| o.id == d).for_each(|d| d.swing = 70.0);
            }
            Template::Jansen => {
                let o = m.add_joint(DVec2::ZERO, true);
                let pin = jansen(&mut m, o)?;
                let crank = m.add_bar(vec![o, pin])?;
                m.add_drive(DriveOn::Turn(crank))?;
            }
            Template::GearedLeg => {
                m.settings.module = 1.5;
                let o = m.add_joint(DVec2::ZERO, true);
                let pin = jansen(&mut m, o)?;
                let wheel = m.add_gear(o, 32, GearKind::Wheel, None);
                let link = m.gear(wheel).unwrap().link;
                m.link_mut(link).unwrap().joints.push(pin);
                let shaft = m.add_joint(p(33.0, 0.0), true);
                let small = m.add_gear(shaft, 12, GearKind::Wheel, None);
                m.mesh(wheel, small);
                let link = m.gear(small).unwrap().link;
                let d = m.add_drive(DriveOn::Turn(link))?;
                m.drives.iter_mut().filter(|o| o.id == d).for_each(|d| d.rpm = -30.0);
            }
            Template::Klann => {
                // The example in US patent 6260862, 50 mm to the unit.
                let at = |x: f64, y: f64| p(x - 1.0, y - 0.75) * 50.0;
                let fixed = [(1.599, 0.750), (1.009, 0.574), (1.366, 1.366)].map(|(x, y)| m.add_joint(at(x, y), true));
                let [crank, elbow, knee, hip, foot] =
                    [(1.331, 0.750), (0.741, 0.750), (0.232, 0.866), (0.866, 1.500), (0.0, 0.0)].map(|(x, y)| m.add_joint(at(x, y), false));
                let drive = m.add_bar(vec![fixed[0], crank])?;
                m.add_bar(vec![crank, elbow, knee])?;
                m.add_bar(vec![fixed[1], elbow])?;
                m.add_bar(vec![fixed[2], hip])?;
                m.add_bar(vec![hip, knee, foot])?;
                m.joint_mut(foot).unwrap().trace = true;
                m.add_drive(DriveOn::Turn(drive))?;
            }
            Template::RackPinion => {
                let a = m.add_joint(DVec2::ZERO, true);
                let g = m.add_gear(a, 16, GearKind::Wheel, None);
                m.add_rack(g, 18)?;
                let link = m.gear(g).unwrap().link;
                let d = m.add_drive(DriveOn::Turn(link))?;
                m.drives.iter_mut().filter(|o| o.id == d).for_each(|d| d.swing = 200.0);
                m.drives.iter_mut().filter(|o| o.id == d).for_each(|d| d.phase = 90.0);
            }
            Template::Planetary { sun, planet, count } => {
                let range = FEWEST_TEETH..=MOST_TEETH / 4;
                if !range.contains(&sun) || !range.contains(&planet) || !(1..=12).contains(&count) {
                    return Err("Use 4 to 100 teeth, and 1 to 12 planets.".into());
                }
                let ring = sun + 2 * planet;
                if (sun + ring) % count != 0 {
                    return Err(format!(
                        "{count} planets cannot be spaced evenly here: sun and ring have {sun} + {ring} = {} teeth, which {count} does not divide.",
                        sun + ring
                    ));
                }
                // Neighbouring planets need room between the tips of their teeth.
                if count > 1 && (sun + planet) as f64 * (PI / count as f64).sin() < planet as f64 + 2.0 {
                    return Err(format!("{count} planets of {planet} teeth do not fit next to each other."));
                }
                let o = m.add_joint(DVec2::ZERO, true);
                let s = m.add_gear(o, sun, GearKind::Wheel, None);
                let r = m.add_gear(o, ring, GearKind::Ring, None);
                let held = m.gear(r).unwrap().link;
                m.link_mut(held).unwrap().locked = true;
                let far = (sun + planet) as f64 * m.settings.module / 2.0;
                let mut arms = vec![o];
                for i in 0..count {
                    let c = m.add_joint(DVec2::from_angle(TAU * i as f64 / count as f64) * far, false);
                    let g = m.add_gear(c, planet, GearKind::Wheel, None);
                    m.mesh(s, g);
                    m.mesh(r, g);
                    arms.push(c);
                }
                let carrier = m.add_bar(arms)?;
                m.link_mut(carrier).unwrap().name = "Carrier".into();
                let link = m.gear(s).unwrap().link;
                m.add_drive(DriveOn::Turn(link))?;
            }
        }
        crate::motion::arrange(&mut m);
        Ok(m)
    }
}

/// Everything of a Jansen leg but the crank. Returns the crank pin.
fn jansen(m: &mut Mechanism, _crank: u32) -> Result<u32, String> {
    let hold = DVec2::new(-38.0, -7.8);
    let pin = DVec2::new(15.0, 0.0);
    let top = meet(hold, 41.5, pin, 50.0);
    let low = meet(pin, 61.9, hold, 39.3);
    let left = meet(hold, 40.1, top, 55.8);
    let ankle = meet(low, 36.7, left, 39.4);
    let foot = meet(low, 49.0, ankle, 65.7);
    let b = m.add_joint(hold, true);
    let [c, d, e, f, g, h] = [pin, top, left, low, ankle, foot].map(|p| m.add_joint(p, false));
    m.add_bar(vec![c, d])?;
    m.add_bar(vec![c, f])?;
    m.add_bar(vec![b, d, e])?;
    m.add_bar(vec![b, f])?;
    m.add_bar(vec![e, g])?;
    m.add_bar(vec![f, g, h])?;
    m.joint_mut(h).unwrap().trace = true;
    Ok(c)
}

// ---- Finding tooth counts ----

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Ratio {
    /// Teeth of the driving and the driven gear, for each pair.
    pub stages: Vec<[u32; 2]>,
    pub ratio: f64,
}

/// Tooth counts that slow down `target` times, the closest first. Below one it
/// gets faster.
pub fn ratios(target: f64, least: u32, most: u32, stages: usize) -> Vec<Ratio> {
    let (least, most) = (least.clamp(FEWEST_TEETH, MOST_TEETH), most.clamp(FEWEST_TEETH, 200));
    if !(target.is_finite() && target > 0.0) || least > most {
        return vec![];
    }
    // The smallest pair for every ratio there is.
    let mut pairs: Vec<(f64, [u32; 2])> = Vec::new();
    let mut seen = HashSet::new();
    let gcd = |mut a: u32, mut b: u32| {
        while b > 0 {
            (a, b) = (b, a % b);
        }
        a
    };
    for a in least..=most {
        for b in least..=most {
            let d = gcd(a, b);
            if seen.insert((a / d, b / d)) {
                pairs.push((b as f64 / a as f64, [a, b]));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut found: Vec<Ratio> = Vec::new();
    if stages < 2 {
        found.extend(pairs.iter().map(|(r, p)| Ratio { stages: vec![*p], ratio: *r }));
    } else {
        for (r, p) in &pairs {
            let i = pairs.partition_point(|q| q.0 < target / r);
            for (s, q) in pairs[i.saturating_sub(1)..(i + 1).min(pairs.len())].iter().filter(|q| q.0 >= *r) {
                found.push(Ratio { stages: vec![*p, *q], ratio: r * s });
            }
        }
    }
    let off = |r: &Ratio| ((r.ratio / target).ln().abs() * 1e9).round() as i64;
    let size = |r: &Ratio| r.stages.iter().flatten().sum::<u32>();
    found.sort_by_key(|r| (off(r), size(r)));
    found.truncate(8);
    found
}

// ---- What it looks like in 3D ----

/// A part as a flat-sided body, around the first joint of its link in the
/// starting position. Pins stand around their joint.
pub struct Look {
    pub part: PartRef,
    pub vertices: Vec<GpuVertex>,
    pub indices: Vec<u32>,
    /// The outline from above, and how high it goes.
    pub loops: Loops,
    pub low: f64,
    pub high: f64,
}

pub(crate) fn circle(c: DVec2, r: f64) -> Vec<DVec2> {
    let n = ((r.sqrt() * 14.0) as usize).clamp(16, 160);
    (0..n).map(|i| c + DVec2::from_angle(TAU * i as f64 / n as f64) * r).collect()
}

/// The smallest shape without dents around some points.
pub(crate) fn hull(points: &[DVec2]) -> Vec<DVec2> {
    let mut p = points.to_vec();
    p.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let half = |p: &mut dyn Iterator<Item = &DVec2>| {
        let mut out: Vec<DVec2> = Vec::new();
        for q in p {
            while out.len() > 1 && (out[out.len() - 1] - out[out.len() - 2]).perp_dot(*q - out[out.len() - 1]) <= 0.0 {
                out.pop();
            }
            out.push(*q);
        }
        out.pop();
        out
    };
    let mut out = half(&mut p.iter());
    out.extend(half(&mut p.iter().rev()));
    out
}

fn solid(part: PartRef, loops: Loops, (low, high): (f64, f64), color: u8) -> Look {
    let color = rgba(color);
    let mut vertices = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    let v = |p: DVec2, z: f64, normal: Vec3| GpuVertex { position: p.extend(z).as_vec3(), normal, color };
    let flat = triangles(&loops);
    for (z, normal) in [(high, Vec3::Z), (low, Vec3::NEG_Z)] {
        let first = vertices.len() as u32;
        vertices.extend(loops.iter().flatten().map(|p| v(*p, z, normal)));
        for t in &flat {
            let t = if normal.z > 0.0 { *t } else { [t[0], t[2], t[1]] };
            indices.extend(t.map(|i| i + first));
        }
    }
    for l in &loops {
        let n = l.len();
        // Round sides look round, corners stay sharp.
        let side = |i: usize| (l[(i + 1) % n] - l[i % n]).normalize_or_zero();
        for i in 0..n {
            let here = side(i);
            let soft = |other: DVec2| if here.dot(other) > 0.8 { (here + other).normalize_or(here) } else { here };
            let [a, b] = [soft(side(i + n - 1)), soft(side(i + 1))].map(|d| Vec3::new(d.y as f32, -d.x as f32, 0.0));
            let (p, q) = (l[i], l[(i + 1) % n]);
            let first = vertices.len() as u32;
            vertices.extend([v(p, low, a), v(q, low, b), v(q, high, b), v(p, high, a)]);
            indices.extend([0, 1, 2, 0, 2, 3].map(|k| k + first));
        }
    }
    Look { part, vertices, indices, loops, low, high }
}

impl Mechanism {
    /// Every part in 3D, with gears as plain discs.
    pub fn looks(&self) -> Vec<Look> {
        let heights = self.heights();
        let mut out = Vec::new();
        for l in &self.links {
            let origin = self.at(l.joints[0]);
            if self.has_bar(l) {
                let round: Vec<DVec2> = l.joints.iter().flat_map(|j| circle(self.at(*j) - origin, self.width(l) / 2.0)).collect();
                out.push(solid(PartRef::Link(l.id), vec![hull(&round)], self.slab(l.plane, &l.own), self.color(&l.own, l.color)));
            }
            for g in self.own_gears(l.id) {
                let r = self.radius(g);
                let loops = match g.kind {
                    GearKind::Wheel => {
                        // Holes show that it turns.
                        let hub = self.settings.bar / 2.0;
                        let hole = (r - hub) / 2.0 - self.settings.bar / 4.0;
                        let mut disc = section(&vec![circle(DVec2::ZERO, r)]);
                        if hole > 1.0 {
                            let far = (r + hub) / 2.0;
                            let hole = hole.min(far * 0.6);
                            for i in 0..4 {
                                let c = DVec2::from_angle(TAU * (i as f64 + 0.5) / 4.0 + g.angle) * far;
                                // Not where a pin has to sit.
                                let pins = l.joints[1..].iter().map(|j| (self.at(*j) - origin).distance(c));
                                if pins.fold(f64::MAX, f64::min) > hole + self.settings.pin / 2.0 + 1.0 {
                                    disc = disc.difference(&section(&vec![circle(c, hole)]));
                                }
                            }
                        }
                        loops_of(&disc)
                    }
                    GearKind::Ring => {
                        let wide = self.rim(g);
                        let ring = section(&vec![circle(DVec2::ZERO, wide)]).difference(&section(&vec![circle(DVec2::ZERO, r)]));
                        loops_of(&ring)
                    }
                    GearKind::Rack => {
                        let Some([a, b]) = self.rack_ends(g) else { continue };
                        // The body lies on the side without the pinion.
                        let down = self.rack_down(g) * (self.rack_rise(g) + self.width(l) / 2.0);
                        let mut l = vec![a - origin, b - origin, b + down - origin, a + down - origin];
                        if area(&l) < 0.0 {
                            l.reverse();
                        }
                        vec![l]
                    }
                };
                out.push(solid(PartRef::Gear(g.id), loops, self.slab(g.plane, &g.own), self.color(&g.own, g.color)));
            }
        }
        for j in &self.joints {
            let Some((low, high)) = self.pin_span(j) else { continue };
            let bottom = if low < 0 { -self.settings.base } else { heights[low as usize].0 - 0.3 };
            out.push(solid(PartRef::Pin(j.id), vec![circle(DVec2::ZERO, self.pin(j.id) / 2.0)], (bottom, heights[high.max(0) as usize].1 + 0.6), 7));
        }
        out
    }

    /// Where the body of a part starts.
    pub fn origin(&self, part: PartRef) -> DVec2 {
        let first = |l: u32| self.link(l).and_then(|l| l.joints.first()).map_or(DVec2::ZERO, |j| self.at(*j));
        match part {
            PartRef::Link(id) => first(id),
            PartRef::Gear(id) => self.gear(id).map_or(DVec2::ZERO, |g| first(g.link)),
            PartRef::Pin(id) => self.at(id),
        }
    }

    /// The outline of the base: all fixed pivots and slots with some room around them.
    pub fn base(&self) -> Option<Look> {
        let r = self.settings.bar * 0.75;
        let mut round: Vec<DVec2> = Vec::new();
        for j in &self.joints {
            match j.rail {
                _ if j.fixed => round.extend(circle(j.at, r)),
                Some(Rail::Ground(_)) => round.extend(circle(j.at, r)),
                _ => {}
            }
        }
        (round.len() > 2).then(|| solid(PartRef::Pin(0), vec![hull(&round)], (-self.settings.base, 0.0), 0))
    }
}
