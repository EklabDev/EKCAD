//! Signs, name plates and badges: flat artwork on a base plate. The artwork is
//! split into segments, each with its own height, colour and edge.

use crate::color;
use crate::design::StepId;
use crate::feature::Drawing;
use crate::font;
use crate::geom::{Combine, Part, Placed, Placement, combine};
use crate::import::{Import, areas, track};
use crate::mesh::TriMesh;
use crate::planar::{Loops, Plan, area, bounds, grow, inside, loops_of, section, split, tidy, triangles};
use cadrum::Solid;
use glam::{DAffine2, DVec2, DVec3, Vec3};
use manifold3d::CrossSection;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Sign {
    pub next: u32,
    /// From back to front.
    pub art: Vec<Art>,
    pub plate: Plate,
    /// Saved heights.
    pub levels: Vec<Level>,
    /// Segments that differ from the artwork they belong to.
    pub looks: Vec<(Spot, Look)>,
    pub mounts: Vec<Mount>,
    /// The height of one printed layer.
    pub layer: f64,
    /// Heights are rounded to whole layers.
    pub snap: bool,
    /// The thinnest line that can be printed.
    pub line: f64,
    /// Every layer has one colour, so tall segments change colour on the way up.
    pub bands: bool,
    pub inlay: Option<Inlay>,
}

impl Default for Sign {
    fn default() -> Self {
        Self {
            next: 1,
            art: vec![],
            plate: Plate::default(),
            levels: vec![],
            looks: vec![],
            mounts: vec![],
            layer: 0.2,
            snap: true,
            line: 0.4,
            bands: false,
            inlay: None,
        }
    }
}

/// Separate pieces that are pressed into pockets of the plate.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Inlay {
    pub clearance: f64,
    pub depth: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Level {
    pub id: u32,
    pub name: String,
    pub height: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Art {
    pub id: u32,
    pub name: String,
    pub source: Source,
    pub at: DVec2,
    /// In degrees.
    pub turn: f64,
    pub scale: f64,
    /// What segments look like unless they say otherwise.
    pub look: Look,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Source {
    Text(Lettering),
    Basic(Basic),
    Sketch { step: StepId },
    Import(Imported),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Lettering {
    pub text: String,
    pub font: String,
    /// The height of a capital.
    pub size: f64,
    /// Extra space between letters.
    pub spacing: f64,
    /// From one line to the next, in letter heights.
    pub leading: f64,
    /// 0 for left, 1 for centred, 2 for right.
    pub align: u8,
    /// How far the line bends around, in degrees. Positive arches up.
    pub bend: f64,
    /// A sketch whose line the letters follow instead.
    pub along: Option<StepId>,
}

impl Default for Lettering {
    fn default() -> Self {
        Self { text: "Text".into(), font: "Arial Bold".into(), size: 12.0, spacing: 0.0, leading: 1.5, align: 1, bend: 0.0, along: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BasicKind {
    Rectangle,
    Ellipse,
    Polygon,
    Star,
    Heart,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Basic {
    pub kind: BasicKind,
    pub width: f64,
    pub height: f64,
    /// Corner radius of a rectangle.
    pub corner: f64,
    /// Sides of a polygon, points of a star.
    pub sides: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Imported {
    pub areas: Arc<Vec<Paint>>,
    /// The picture it was traced from, to do that again with other settings.
    pub picture: Option<Picture>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    pub path: PathBuf,
    pub colors: usize,
    pub backdrop: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Paint {
    pub color: u8,
    #[serde(with = "packed")]
    pub loops: Loops,
}

/// Outlines as text: a start and then steps, in 1/10,000 mm.
pub(crate) mod packed {
    use super::Loops;
    use glam::DVec2;
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

    const UNIT: f64 = 1e4;
    pub fn serialize<S: Serializer>(loops: &Loops, s: S) -> Result<S::Ok, S::Error> {
        let line = |l: &Vec<DVec2>| {
            let mut out = String::new();
            let mut last = [0i64; 2];
            for p in l {
                let q = [(p.x * UNIT).round() as i64, (p.y * UNIT).round() as i64];
                out += &format!("{} {} ", q[0] - last[0], q[1] - last[1]);
                last = q;
            }
            out
        };
        loops.iter().map(line).collect::<Vec<_>>().serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Loops, D::Error> {
        let lines = Vec::<String>::deserialize(d)?;
        let read = |l: String| {
            let steps: Vec<i64> = l.split_whitespace().map(|n| n.parse().map_err(Error::custom)).collect::<Result<_, D::Error>>()?;
            let mut at = [0i64; 2];
            Ok(steps
                .chunks_exact(2)
                .map(|s| {
                    at = [at[0].wrapping_add(s[0]), at[1].wrapping_add(s[1])];
                    DVec2::new(at[0] as f64, at[1] as f64) / UNIT
                })
                .collect())
        };
        lines.into_iter().map(read).collect()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub height: Option<Height>,
    pub color: Option<u8>,
    pub edge: Option<Edge>,
}

/// A height above the top of the plate. Negative ones go into it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Height {
    Mm(f64),
    /// One of the saved heights.
    Level(u32),
    /// Cut all the way through.
    Through,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Edge {
    #[default]
    Square,
    Chamfer(f64),
    Round(f64),
}

impl Edge {
    fn size(&self) -> f64 {
        match self {
            Edge::Square => 0.0,
            Edge::Chamfer(s) | Edge::Round(s) => *s,
        }
    }
}

/// Names a segment: the artwork (0 for the plate), which of its shapes, and
/// which part of what is left of that shape, largest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Spot(pub u32, pub u32, pub u32);

pub const PLATE: Spot = Spot(0, 0, 0);
/// Shapes of artwork 0.
const FACE: u32 = 0;
const BORDER: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlateKind {
    None,
    Rectangle,
    Rounded,
    Circle,
    /// Follows the artwork.
    Outline,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Plate {
    pub kind: PlateKind,
    /// Sized to go around the artwork instead of by width and height.
    pub fit: bool,
    pub margin: f64,
    pub width: f64,
    pub height: f64,
    pub corner: f64,
    pub thickness: f64,
    pub color: u8,
    pub edge: Edge,
    /// Width of the raised border. 0 for none.
    pub border: f64,
    pub border_height: f64,
    pub border_color: u8,
    pub border_edge: Edge,
}

impl Default for Plate {
    fn default() -> Self {
        Self {
            kind: PlateKind::Rounded,
            fit: true,
            margin: 5.0,
            width: 80.0,
            height: 40.0,
            corner: 4.0,
            thickness: 2.0,
            color: 6,
            edge: Edge::Square,
            border: 0.0,
            border_height: 1.0,
            border_color: 7,
            border_edge: Edge::Square,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mount {
    pub id: u32,
    pub kind: MountKind,
    pub at: DVec2,
    /// The screw, the magnet, or the hole of the ring.
    pub size: f64,
    /// The screw's head, or how deep a magnet goes.
    pub more: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MountKind {
    Screw,
    /// Hangs on a screw head, from behind.
    Keyhole,
    /// A pocket in the back.
    Magnet,
    /// A loop for a key ring.
    Ring,
}

/// A segment as it is in the end.
#[derive(Clone, Debug)]
pub struct Segment {
    pub spot: Spot,
    pub loops: Loops,
    pub area: f64,
    /// A place well inside it.
    pub center: DVec2,
    pub look: Look,
    pub color: u8,
    /// Where its top is, from the bottom of the plate.
    pub top: f64,
    /// Its height above the plate.
    pub raise: f64,
}

/// Where a piece of artwork was put, and the corners of it before that.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Pose {
    pub art: u32,
    pub corners: [DVec2; 2],
    pub at: DVec2,
    pub turn: f64,
    pub scale: f64,
}

/// A sign, worked out flat.
#[derive(Clone, Debug, Default)]
pub struct Layout {
    /// Different for every layout that is made.
    pub stamp: u64,
    pub segments: Vec<Segment>,
    /// Places that are too thin to print.
    pub thin: Vec<Loops>,
    pub poses: Vec<Pose>,
    pub bounds: [DVec2; 2],
    /// The top of the plate.
    pub plate: f64,
    pub warnings: Vec<String>,
    /// Layers that need more than one colour, and changes of filament.
    pub mixed: usize,
    pub changes: usize,
}

impl Layout {
    pub fn find(&self, p: DVec2) -> Option<&Segment> {
        // Later ones are never above earlier ones: segments do not overlap.
        self.segments.iter().find(|s| inside(p, &s.loops))
    }
}

pub type Drawings = HashMap<StepId, Arc<Drawing>>;

impl Art {
    fn place(&self) -> DAffine2 {
        DAffine2::from_scale_angle_translation(DVec2::splat(self.scale), self.turn.to_radians(), self.at)
    }
}

impl Source {
    /// Sketches that this is made from.
    pub fn sketch(&mut self) -> Option<&mut StepId> {
        match self {
            Source::Sketch { step } => Some(step),
            Source::Text(t) => t.along.as_mut(),
            _ => None,
        }
    }

    /// The shapes from back to front, around the origin, with their colour if
    /// they have one of their own.
    fn shapes(&self, d: &Drawings) -> Result<Vec<(Loops, Option<u8>)>, String> {
        let find = |step: &StepId| d.get(step).ok_or("The sketch this uses is turned off or gone.");
        Ok(match self {
            Source::Text(t) => {
                let track = match &t.along {
                    Some(s) => Some(track(&find(s)?.sketch).ok_or("The sketch has no line for the letters to follow.")?),
                    None => None,
                };
                t.shapes(track)?.into_iter().map(|l| (l, None)).collect()
            }
            Source::Basic(b) => vec![(b.shape()?, None)],
            Source::Sketch { step } => areas(&find(step)?.outline).into_iter().map(|l| (l, None)).collect(),
            Source::Import(i) => i.areas.iter().map(|p| (p.loops.clone(), Some(p.color))).collect(),
        })
    }
}

impl Lettering {
    fn shapes(&self, track: Option<Vec<DVec2>>) -> Result<Vec<Loops>, String> {
        let lines = font::lines(&self.text, &self.font, self.size, self.spacing)?;
        let n = lines.len();
        let step = self.size * self.leading;
        let widest = lines.iter().map(|l| l.1).fold(0.0, f64::max);
        let mut out = Vec::new();
        for (row, (glyphs, wide)) in lines.into_iter().enumerate() {
            // Heights are measured from the middle of all lines.
            let base = (n - 1) as f64 * step / 2.0 - row as f64 * step - self.size / 2.0;
            let start = match self.align {
                0 => -widest / 2.0,
                2 => widest / 2.0 - wide,
                _ => -wide / 2.0,
            };
            for g in glyphs {
                let x = start + g.x;
                // Where the letter stands, and which way the line runs there.
                let (at, way) = match &track {
                    Some(t) => {
                        let (at, way) = along(t, x);
                        // Letters stand on the line, further lines below it.
                        (at + way.perp() * (-(row as f64) * step), way)
                    }
                    None if self.bend.abs() > 0.5 => {
                        let turn = self.bend.clamp(-360.0, 360.0).to_radians();
                        let r = widest.max(1e-3) / turn;
                        let a = -x / r;
                        let way = DVec2::from_angle(a);
                        (DVec2::new(0.0, -r) + way.perp() * (r + base), way)
                    }
                    None => (DVec2::new(x, base), DVec2::X),
                };
                let put = |p: &DVec2| at + way * p.x + way.perp() * p.y;
                out.push(g.loops.iter().map(|l| l.iter().map(put).collect()).collect());
            }
        }
        Ok(out)
    }
}

/// The place this far from the middle of a line, and the direction there.
fn along(t: &[DVec2], x: f64) -> (DVec2, DVec2) {
    // Read from left to right.
    let mut t = t.to_vec();
    if t[0].x > t[t.len() - 1].x {
        t.reverse();
    }
    let long: f64 = t.windows(2).map(|w| w[0].distance(w[1])).sum();
    let mut left = long / 2.0 + x;
    for (i, w) in t.windows(2).enumerate() {
        let d = w[0].distance(w[1]);
        if left <= d || i + 2 == t.len() {
            let way = (w[1] - w[0]).normalize_or(DVec2::X);
            return (w[0] + way * left, way);
        }
        left -= d;
    }
    (t[0], DVec2::X)
}

impl Basic {
    fn shape(&self) -> Result<Loops, String> {
        let (w, h) = (self.width, self.height);
        if !(w > 0.0 && h > 0.0 && w <= 2000.0 && h <= 2000.0) {
            return Err("The width and height must be between 0 and 2,000 mm.".into());
        }
        let ring = |n: usize, f: &dyn Fn(f64) -> DVec2| vec![(0..n).map(|i| f(i as f64 / n as f64)).collect::<Vec<DVec2>>()];
        let turn = |t: f64| DVec2::from_angle((t + 0.25) * std::f64::consts::TAU);
        let fill = |l: Loops| {
            // Exactly as wide and high as asked for.
            let [lo, hi] = bounds(l.iter().flatten()).unwrap();
            let by = DVec2::new(w, h) / (hi - lo);
            l.into_iter().map(|l| l.into_iter().map(|p| (p - (lo + hi) / 2.0) * by).collect()).collect::<Loops>()
        };
        let n = self.sides.clamp(3, 60) as usize;
        Ok(match self.kind {
            BasicKind::Rectangle => rounded(w, h, self.corner),
            BasicKind::Ellipse => ring(round_steps(w.max(h) / 2.0), &|t| turn(t) * DVec2::new(w, h) / 2.0),
            BasicKind::Polygon => fill(ring(n, &turn)),
            BasicKind::Star => fill(ring(n * 2, &|t| turn(t) * if (t * n as f64 * 2.0).round() as usize % 2 == 0 { 1.0 } else { 0.45 })),
            BasicKind::Heart => fill(ring(120, &|t| {
                let a = t * std::f64::consts::TAU;
                DVec2::new(-16.0 * a.sin().powi(3), 13.0 * a.cos() - 5.0 * (2.0 * a).cos() - 2.0 * (3.0 * a).cos() - (4.0 * a).cos())
            })),
        })
    }
}

/// How many sides a circle needs to be true to 0.01 mm.
fn round_steps(r: f64) -> usize {
    let n = (std::f64::consts::PI / (0.01 / r.max(0.02)).min(0.5).sqrt() / std::f64::consts::SQRT_2).ceil() as usize;
    (n.clamp(16, 400)).next_multiple_of(4)
}

pub(crate) fn rounded(w: f64, h: f64, corner: f64) -> Loops {
    let r = corner.clamp(0.0, w.min(h) / 2.0);
    if r < 1e-3 {
        return vec![[(-w, -h), (w, -h), (w, h), (-w, h)].map(|(x, y)| DVec2::new(x, y) / 2.0).to_vec()];
    }
    let n = round_steps(r) / 4;
    let mut out = Vec::new();
    for (k, (x, y)) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)].into_iter().enumerate() {
        let c = DVec2::new((w / 2.0 - r) * x, (h / 2.0 - r) * y);
        out.extend((0..=n).map(|i| c + DVec2::from_angle((k as f64 + i as f64 / n as f64) * std::f64::consts::FRAC_PI_2) * r));
    }
    out.dedup_by(|a, b| a.distance(*b) < 1e-6);
    vec![out]
}

pub(crate) fn circle(at: DVec2, r: f64) -> Loops {
    let n = round_steps(r);
    vec![(0..n).map(|i| at + DVec2::from_angle(i as f64 / n as f64 * std::f64::consts::TAU) * r).collect()]
}

/// Turns what was read from a file into artwork. Colours that differ in the
/// file stay different here as long as there are enough filament colours.
pub fn imported(import: Import, picture: Option<Picture>, filaments: &[color::Filament]) -> Imported {
    let all = color::complete(filaments);
    let any = all.iter().any(|f| f.loaded);
    // Only what is in the printer, unless nothing is.
    let usable: Vec<u8> = (0..all.len() as u8).filter(|p| !any || all[*p as usize].loaded).collect();
    let mut sizes: Vec<([u8; 3], f64)> = Vec::new();
    for i in &import.items {
        let big: f64 = i.loops.iter().map(|l| area(l)).sum();
        match sizes.iter_mut().find(|s| s.0 == i.color) {
            Some(s) => s.1 += big,
            None => sizes.push((i.color, big)),
        }
    }
    sizes.sort_by(|a, b| b.1.total_cmp(&a.1));
    let gap = |a: [u8; 3], b: [u8; 3]| (0..3).map(|k| (a[k] as i32 - b[k] as i32).pow(2)).sum::<i32>();
    let mut chosen: Vec<([u8; 3], u8)> = Vec::new();
    for (c, _) in sizes {
        // Nearly the same colour gets the same filament.
        let same = chosen.iter().find(|o| gap(o.0, c) < 1600).map(|o| o.1);
        let near = |p: &u8| gap(all[*p as usize].color, c);
        let free = usable.iter().copied().filter(|p| chosen.iter().all(|o| o.1 != *p)).min_by_key(near);
        let nearest = usable.iter().copied().min_by_key(near).unwrap_or(0);
        chosen.push((c, same.or(free).unwrap_or(nearest)));
    }
    let find = |c: [u8; 3]| chosen.iter().find(|o| o.0 == c).map_or(0, |o| o.1);
    let areas = import.items.into_iter().map(|i| Paint { color: find(i.color), loops: i.loops }).collect();
    Imported { areas: Arc::new(areas), picture }
}

impl Sign {
    pub fn number(&mut self) -> u32 {
        self.next += 1;
        self.next - 1
    }

    fn mm(&self, h: Height) -> Option<f64> {
        match h {
            Height::Mm(v) => Some(v),
            Height::Level(id) => Some(self.levels.iter().find(|l| l.id == id).map_or(1.0, |l| l.height)),
            Height::Through => None,
        }
    }

    /// A height as it will be printed.
    fn printed(&self, mm: f64) -> f64 {
        if !self.snap || self.layer <= 0.0 {
            return (mm * 1000.0).round() / 1000.0;
        }
        let n = (mm / self.layer).round();
        // Something that is raised at all gets at least one layer.
        let n = if n == 0.0 && mm != 0.0 { mm.signum() } else { n };
        (n * self.layer * 1000.0).round() / 1000.0
    }

    /// The look of a segment before any changes of its own.
    fn usual(&self, spot: Spot, own: Option<u8>) -> Look {
        let p = &self.plate;
        match (spot.0, spot.1) {
            (0, BORDER) => Look { height: Some(Height::Mm(p.border_height)), color: Some(p.border_color), edge: Some(p.border_edge) },
            (0, _) => Look { height: Some(Height::Mm(0.0)), color: Some(p.color), edge: Some(if spot == PLATE { p.edge } else { Edge::Square }) },
            (art, _) => {
                let look = self.art.iter().find(|a| a.id == art).map(|a| a.look).unwrap_or_default();
                Look { color: look.color.or(own), ..look }
            }
        }
    }

    pub fn look(&self, spot: Spot) -> Look {
        self.looks.iter().find(|l| l.0 == spot).map(|l| l.1).unwrap_or_default()
    }

    /// Changes one segment. The plate and its border keep their own settings.
    pub fn set_look(&mut self, spot: Spot, change: impl Fn(&mut Look)) {
        if spot == PLATE || spot.0 == 0 && spot.1 == BORDER {
            let mut look = Look::default();
            change(&mut look);
            let p = &mut self.plate;
            let (c, e) = if spot == PLATE { (&mut p.color, &mut p.edge) } else { (&mut p.border_color, &mut p.border_edge) };
            *c = look.color.unwrap_or(*c);
            *e = look.edge.unwrap_or(*e);
            if let (BORDER, Some(Height::Mm(h))) = (spot.1, look.height) {
                p.border_height = h;
            }
            return;
        }
        let mut look = self.look(spot);
        change(&mut look);
        self.looks.retain(|l| l.0 != spot);
        if look != Look::default() {
            self.looks.push((spot, look));
        }
    }

    /// Removes a piece of artwork and everything remembered about it.
    pub fn remove_art(&mut self, id: u32) {
        self.art.retain(|a| a.id != id);
        self.looks.retain(|l| l.0.0 != id);
    }

    /// The outline of the plate, before anything is on it.
    fn plate_shape(&self, art: &[Loops]) -> Result<Loops, String> {
        let p = &self.plate;
        let ends = bounds(art.iter().flatten().flatten());
        let margin = p.margin.max(0.0);
        let (middle, size) = match ends.filter(|_| p.fit) {
            Some([lo, hi]) => ((lo + hi) / 2.0, hi - lo + margin * 2.0),
            None => (DVec2::ZERO, DVec2::new(p.width, p.height)),
        };
        if p.kind != PlateKind::None && !(size.min_element() > 0.0 && size.max_element() <= 2000.0) {
            return Err("The plate must be between 0 and 2,000 mm wide and high.".into());
        }
        let moved = |l: Loops| -> Loops { l.into_iter().map(|l| l.into_iter().map(|p| p + middle).collect()).collect() };
        let plate = match p.kind {
            PlateKind::None => vec![],
            PlateKind::Rectangle => moved(rounded(size.x, size.y, 0.0)),
            PlateKind::Rounded => moved(rounded(size.x, size.y, p.corner)),
            PlateKind::Circle => {
                // Around the corners of the artwork, or as wide as it was set.
                let r = match ends.filter(|_| p.fit) {
                    Some(_) => art.iter().flatten().flatten().map(|q| q.distance(middle)).fold(0.0, f64::max) + margin,
                    None => p.width / 2.0,
                };
                circle(middle, r)
            }
            PlateKind::Outline => {
                let all = CrossSection::batch_union(&art.iter().map(section).collect::<Vec<_>>());
                // Holes are filled, so only the outsides stay.
                let outside: Loops = loops_of(&grow(&all, margin.max(0.1), false)).into_iter().filter(|l| area(l) > 0.0).collect();
                if outside.is_empty() { rounded(p.width, p.height, 0.0) } else { tidy(&outside, false) }
            }
        };
        // A key ring loop is part of the plate.
        let rings: Vec<CrossSection> =
            self.mounts.iter().filter(|m| m.kind == MountKind::Ring).map(|m| section(&circle(m.at, m.size / 2.0 + m.more.max(0.8)))).collect();
        if rings.is_empty() {
            return Ok(plate);
        }
        Ok(loops_of(&rings.into_iter().fold(section(&plate), |a, b| a.union(&b))))
    }
}

/// Part of the sign that is built as one: the same height, colour and edge.
#[derive(Clone, Copy, PartialEq)]
struct Column {
    top: i64,
    color: u8,
    edge: Edge,
    /// Stands on the plate.
    on: bool,
    /// The flat of the plate itself, where only the outside gets an edge.
    face: bool,
    /// Part of the artwork, not of the plate or its border.
    art: bool,
}

fn micro(mm: f64) -> i64 {
    (mm * 1000.0).round() as i64
}

type Made = (Layout, Vec<TriMesh>, Vec<Placement>);

/// Works out a sign: the flat layout, and one or two bodies with their places.
pub fn build(sign: &Sign, drawings: &Drawings) -> Result<Made, String> {
    static STAMP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let mut out = Layout { stamp: STAMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed), ..Default::default() };
    if !(sign.layer > 0.0 && sign.layer <= 2.0 && sign.line > 0.0 && sign.line <= 5.0) {
        return Err("The layer height must be between 0 and 2 mm, and the line width between 0 and 5 mm.".into());
    }
    if !(sign.plate.thickness > 0.0 && sign.plate.thickness <= 200.0) {
        return Err("The plate must be between 0 and 200 mm thick.".into());
    }
    // Everything as flat areas, from back to front.
    let mut shapes: Vec<Loops> = Vec::new();
    let mut names: Vec<(u32, u32, Option<u8>)> = Vec::new();
    for a in &sign.art {
        if !(a.scale > 0.0 && a.scale <= 1000.0 && a.at.is_finite() && a.turn.is_finite()) {
            return Err(format!("{} has a size or position that cannot be used.", a.name));
        }
        let own = a.source.shapes(drawings).map_err(|e| format!("{}: {e}", a.name))?;
        let corners = bounds(own.iter().flat_map(|s| s.0.iter().flatten())).unwrap_or_default();
        out.poses.push(Pose { art: a.id, corners, at: a.at, turn: a.turn, scale: a.scale });
        let t = a.place();
        for (n, (loops, color)) in own.into_iter().enumerate().filter(|s| !s.1.0.is_empty()) {
            shapes.push(loops.into_iter().map(|l| l.into_iter().map(|p| t.transform_point2(p)).collect()).collect());
            names.push((a.id, n as u32, color));
        }
    }
    let plate = sign.plate_shape(&shapes)?;
    let has_plate = !plate.is_empty();
    if !has_plate && shapes.is_empty() {
        return Err("Add some text, a shape or a drawing first.".into());
    }
    let border = if sign.plate.border > 0.0 && has_plate {
        let whole = section(&plate);
        loops_of(&whole.difference(&grow(&whole, -sign.plate.border, true)))
    } else {
        vec![]
    };
    shapes.splice(0..0, [plate.clone(), border]);
    names.splice(0..0, [(0, FACE, None), (0, BORDER, None)]);
    let plan = split(&shapes);
    let thick = if has_plate { sign.printed(sign.plate.thickness).max(if sign.snap { sign.layer } else { 0.01 }) } else { 0.0 };
    out.plate = thick;

    // Name the segments, largest part of each shape first.
    let mut order: Vec<usize> = (0..plan.cells.len()).collect();
    order.sort_by(|a, b| plan.cells[*b].area.total_cmp(&plan.cells[*a].area));
    let mut count: HashMap<usize, u32> = HashMap::new();
    let mut columns: Vec<Column> = Vec::new();
    let mut of_cell: Vec<Option<usize>> = vec![None; plan.cells.len()];
    let plate_box = bounds(plate.iter().flatten()).unwrap_or_default();
    for c in order {
        let cell = &plan.cells[c];
        let (art, shape, own) = names[cell.label];
        let part = count.entry(cell.label).or_default();
        let spot = Spot(art, shape, *part);
        *part += 1;
        let usual = sign.usual(spot, own);
        let set = sign.look(spot);
        let look = Look { height: set.height.or(usual.height), color: set.color.or(usual.color), edge: set.edge.or(usual.edge) };
        let loops = plan.loops(c);
        let center = middle(&loops);
        let on = has_plate && center.cmpge(plate_box[0]).all() && center.cmple(plate_box[1]).all() && inside(center, &plate);
        let height = look.height.unwrap_or(Height::Mm(1.0));
        let raise = sign.mm(height).map(|h| sign.printed(h));
        let top = raise.map_or(0.0, |r| (thick + r).max(0.0));
        let color = look.color.unwrap_or(if has_plate { 7 } else { 1 });
        out.segments.push(Segment { spot, area: cell.area, center, look: set, color, top, raise: top - thick, loops });
        if top <= 0.0 {
            continue;
        }
        let column = Column { top: micro(top), color, edge: look.edge.unwrap_or_default(), on, face: art == 0 && shape == FACE, art: art != 0 };
        let n = columns.iter().position(|o| *o == column).unwrap_or_else(|| {
            columns.push(column);
            columns.len() - 1
        });
        of_cell[c] = Some(n);
    }
    if columns.is_empty() {
        return Err("Everything is cut through. Give something a height.".into());
    }
    let joined = plan.relabel(|c| of_cell[c]);
    out.bounds = bounds(shapes.iter().flatten().flatten()).unwrap_or_default();
    thin_places(sign, &joined, &columns, &mut out);
    let bands = bands(sign, &joined, &columns, &mut out);

    let mut bodies = Vec::new();
    let mut places = vec![Placement::default()];
    let mut skipped = 0;
    let base = |c: &Column| -> Vec<(i64, u8)> {
        // Colours from the bottom up, each to a height.
        let mut list = if c.on { vec![(micro(thick).min(c.top), sign.plate.color)] } else { vec![] };
        if sign.bands {
            list.extend(bands.iter().copied().filter(|b| b.0 < c.top && b.0 > micro(thick)));
        }
        list.push((c.top, c.color));
        list
    };
    match sign.inlay.filter(|_| has_plate) {
        None => bodies.push(solid(&joined, &|n| columns[n], &base, &mut skipped)),
        Some(i) => {
            if !(i.clearance >= 0.0 && i.clearance < 2.0 && i.depth > 0.0) {
                return Err("The gap around an inlay must be under 2 mm, and the pocket deeper than 0.".into());
            }
            let depth = micro(sign.printed(i.depth)).min(micro(thick) - micro(sign.layer));
            if depth <= 0 {
                return Err("The plate is too thin for pockets. Make it thicker.".into());
            }
            let loose = |c: &Column| c.art && c.on && c.top >= micro(thick);
            let floor = micro(thick) - depth;
            let pocket = |n: usize| if loose(&columns[n]) { Column { top: floor, color: sign.plate.color, edge: Edge::Square, art: false, ..columns[n] } } else { columns[n] };
            bodies.push(solid(&joined, &pocket, &base, &mut skipped));
            // The pieces, a little smaller than their pockets, next to the plate.
            let (mut pieces, mut of) = (Vec::new(), Vec::new());
            let mut lost = 0;
            for (c, cell) in joined.cells.iter().enumerate().filter(|c| loose(&columns[c.1.label])) {
                let small = grow(&section(&joined.loops(c)), -i.clearance, true);
                let list: Vec<Loops> = small.decompose().iter().map(loops_of).filter(|l| l.iter().map(|l| area(l)).sum::<f64>() > 0.05).collect();
                lost += list.is_empty() as usize;
                for l in list {
                    pieces.push(l);
                    of.push(Column { top: columns[cell.label].top - floor, on: false, ..columns[cell.label] });
                }
            }
            if lost > 0 {
                out.warnings.push(format!("{lost} inlay pieces are too thin for this gap and were left out."));
            }
            if pieces.is_empty() {
                return Err("There is nothing to inlay. Raise some artwork, or make it level with the plate.".into());
            }
            let plain = |c: &Column| vec![(c.top, c.color)];
            bodies.push(solid(&split(&pieces), &|n| of[n], &plain, &mut skipped));
            places.push(Placement::at(DVec3::X * (out.bounds[1].x - out.bounds[0].x + 5.0)));
        }
    }
    if skipped > 0 {
        out.warnings.push(format!("{skipped} {} too narrow for the chosen edge and got a smaller one or none.", if skipped == 1 { "segment is" } else { "segments are" }));
    }
    if !sign.mounts.is_empty() {
        bodies[0] = mounted(sign, &mut out, std::mem::take(&mut bodies[0]))?;
    }
    if !has_plate {
        let loose = joined.relabel(|_| Some(0)).cells.len();
        if loose > 1 {
            out.warnings.push(format!("Without a plate this is {loose} loose pieces."));
        }
    }
    Ok((out, bodies, places))
}

/// A place well inside an area.
fn middle(loops: &Loops) -> DVec2 {
    let all: Vec<DVec2> = loops.iter().flatten().copied().collect();
    let Some([lo, hi]) = bounds(&all) else { return DVec2::ZERO };
    // Along a few level lines, the middle of the widest stretch.
    let mut best = (0.0, all[0]);
    for k in 1..12 {
        let y = lo.y + (hi.y - lo.y) * (k as f64 / 12.0 + 0.0007);
        let mut x: Vec<f64> = loops
            .iter()
            .flat_map(|l| (0..l.len()).map(|i| (l[i], l[(i + 1) % l.len()])))
            .filter(|(a, b)| (a.y > y) != (b.y > y))
            .map(|(a, b)| a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y))
            .collect();
        x.sort_by(f64::total_cmp);
        for w in x.chunks_exact(2) {
            // Near the middle counts for more, so marks do not sit at the rim.
            let score = (w[1] - w[0]) * (1.5 - (k as f64 / 12.0 - 0.5).abs());
            if score > best.0 {
                best = (score, DVec2::new((w[0] + w[1]) / 2.0, y));
            }
        }
    }
    best.1
}

/// Finds strokes and gaps that are narrower than a printed line.
fn thin_places(sign: &Sign, plan: &Plan, columns: &[Column], out: &mut Layout) {
    let (w, mut strokes, mut gaps) = (sign.line, 0, 0);
    let look = |s: &CrossSection, thin: &mut Vec<Loops>| {
        // Whatever does not come back after shrinking and growing is too thin.
        let back = grow(&grow(s, -w / 2.0 + 0.005, false), w / 2.0 + 0.005, false);
        let left: Vec<Loops> = s.difference(&back).decompose().iter().filter(|p| p.area() > w * w).map(loops_of).collect();
        let n = left.len();
        thin.extend(left);
        n
    };
    // Colours at the same height print side by side, so each has to be wide enough.
    for (c, cell) in plan.cells.iter().enumerate() {
        let n = look(&section(&plan.loops(c)), &mut out.thin);
        if columns[cell.label].face { gaps += n } else { strokes += n }
    }
    // Slots between things that stand on the bed.
    let whole = CrossSection::batch_union(&(0..plan.cells.len()).map(|c| section(&plan.loops(c))).collect::<Vec<_>>());
    gaps += look(&grow(&whole, 3.0, true).difference(&whole), &mut out.thin);
    let mut say = |n: usize, what: &str| {
        if n > 0 {
            out.warnings.push(format!("{n} {what}{} narrower than {w} mm and may not print.", if n == 1 { " is" } else { "s are" }));
        }
    };
    say(strokes, "stroke");
    say(gaps, "gap");
}

/// The colour of each height, and how often the filament has to change.
fn bands(sign: &Sign, plan: &Plan, columns: &[Column], out: &mut Layout) -> Vec<(i64, u8)> {
    let thick = micro(out.plate);
    let mut sizes: BTreeMap<i64, HashMap<u8, f64>> = BTreeMap::new();
    for c in &plan.cells {
        let k = &columns[c.label];
        if k.top > thick {
            *sizes.entry(k.top).or_default().entry(k.color).or_default() += c.area;
        }
    }
    let list: Vec<(i64, u8)> =
        sizes.iter().map(|(z, s)| (*z, s.iter().max_by(|a, b| a.1.total_cmp(b.1).then(b.0.cmp(a.0))).map_or(0, |b| *b.0))).collect();
    // Which colours each layer needs.
    let layer = micro(sign.layer).max(1);
    let highest = columns.iter().map(|c| c.top).max().unwrap_or(0);
    let mut last: Option<u8> = None;
    for n in 0..(highest + layer - 1) / layer {
        let at = n * layer + layer / 2;
        let mut now: BTreeSet<u8> = BTreeSet::new();
        for c in columns.iter().filter(|c| c.top > at) {
            // Paint on a surface goes a few layers deep, whatever is below it.
            let skin = c.top - at <= layer * 4 && !(sign.bands && c.top > thick);
            now.insert(if skin || !c.on && !sign.bands {
                c.color
            } else if c.on && at < thick {
                sign.plate.color
            } else if sign.bands {
                list.iter().find(|b| b.0 > at).filter(|b| b.0 < c.top).map_or(c.color, |b| b.1)
            } else {
                c.color
            });
        }
        out.mixed += (now.len() > 1) as usize;
        // Going on with the colour that is loaded saves one change.
        out.changes += now.len() - last.is_some_and(|l| now.contains(&l)) as usize - (last.is_none() && !now.is_empty()) as usize;
        last = match last {
            Some(l) if now.len() == 1 && now.contains(&l) => Some(l),
            l => now.iter().rev().find(|c| Some(**c) != l).copied().or(l),
        };
    }
    if out.mixed > 0 {
        let more = if sign.bands { "Give segments with different colors different heights." } else { "Give each color its own height, or turn on One color per layer." };
        out.warnings.push(format!(
            "{} {} more than one color, which takes about {} filament changes. {more}",
            out.mixed,
            if out.mixed == 1 { "layer holds" } else { "layers hold" },
            out.changes
        ));
    }
    list
}

/// Collects triangles whose corners are shared where position and colour agree.
#[derive(Default)]
struct Builder {
    ids: HashMap<([u32; 3], u8), u32>,
    mesh: TriMesh,
}

impl Builder {
    fn point(&mut self, p: DVec2, z: i64, c: u8) -> u32 {
        let v = Vec3::new(p.x as f32, p.y as f32, (z as f64 / 1000.0) as f32) + 0.0;
        *self.ids.entry((v.to_array().map(f32::to_bits), c)).or_insert_with(|| {
            self.mesh.positions.push(v);
            self.mesh.colors.push(color::rgba(c));
            self.mesh.positions.len() as u32 - 1
        })
    }
    fn tri(&mut self, t: [u32; 3]) {
        if t[0] != t[1] && t[1] != t[2] && t[2] != t[0] {
            self.mesh.tris.push(t);
        }
    }
    /// A flat or sloping surface. `z` gives the height of each loop.
    fn cap(&mut self, loops: &Loops, z: &[i64], c: u8, up: bool) {
        let points: Vec<(DVec2, i64)> = loops.iter().zip(z).flat_map(|(l, z)| l.iter().map(move |p| (*p, *z))).collect();
        for t in triangles(loops) {
            let [a, b, d] = t.map(|i| self.point(points[i as usize].0, points[i as usize].1, c));
            self.tri(if up { [a, b, d] } else { [a, d, b] });
        }
    }
}

/// The steps of an edge from its foot: how far in, and how far down from the top.
fn profile(e: Edge, size: f64) -> Vec<(f64, f64)> {
    match e {
        Edge::Square => vec![],
        Edge::Chamfer(_) => vec![(0.0, size), (size, 0.0)],
        Edge::Round(_) => {
            const N: usize = 6;
            (0..=N)
                .map(|i| {
                    let (s, c) = (i as f64 / N as f64 * std::f64::consts::FRAC_PI_2).sin_cos();
                    (size * (1.0 - c), size * (1.0 - s))
                })
                .collect()
        }
    }
}

/// Builds the cells of a plan up to their heights as one closed body.
fn solid(plan: &Plan, column: &dyn Fn(usize) -> Column, colors: &dyn Fn(&Column) -> Vec<(i64, u8)>, skipped: &mut usize) -> TriMesh {
    let mut b = Builder::default();
    let lowest = plan.cells.iter().map(|c| column(c.label)).filter(|c| c.face).map(|c| c.top).min().unwrap_or(0);
    // The height of each cell along its border, and the surface on top of it.
    let mut rims = Vec::new();
    for (n, cell) in plan.cells.iter().enumerate() {
        let c = column(cell.label);
        let loops = plan.loops(n);
        // An edge only takes away what stands out.
        let above = if c.face || c.top <= lowest { c.top } else { c.top - lowest };
        let mut size = c.edge.size().min(above as f64 / 1000.0 - if c.face || lowest == 0 { 0.1 } else { 0.0 });
        let wanted = c.edge != Edge::Square && c.edge.size() > 0.0 && (c.face || c.top > lowest);
        let mut steps: Vec<(Loops, i64)> = Vec::new();
        if wanted {
            // Only the outside of the plate, not the rims of holes in it.
            let edged: Loops = if c.face { vec![loops[0].clone()] } else { loops.clone() };
            let whole = section(&edged);
            let full = size;
            while size >= 0.05 {
                let list: Vec<(Loops, i64)> = profile(c.edge, size)
                    .into_iter()
                    .map(|(by, down)| (if by == 0.0 { edged.clone() } else { loops_of(&grow(&whole, -by, true)) }, c.top - micro(down)))
                    .collect();
                let last = &list[list.len() - 1].0;
                let holes_fit = !c.face || loops[1..].iter().flatten().all(|p| inside(*p, last));
                if list.iter().all(|l| l.0.len() == edged.len()) && holes_fit {
                    steps = list;
                    break;
                }
                if c.face {
                    break;
                }
                size /= 2.0;
            }
            *skipped += (steps.is_empty() || size < full) as usize;
        }
        let paint = colors(&c);
        let own = c.color;
        if steps.is_empty() {
            b.cap(&loops, &vec![c.top; loops.len()], own, true);
            rims.push((c.top, paint.clone()));
        } else {
            for w in steps.windows(2) {
                // The ring between two outlines, with the inner one as a hole.
                let (outer, inner) = (&w[0], &w[1]);
                let ring: Loops = outer.0.iter().cloned().chain(inner.0.iter().map(|l| l.iter().rev().copied().collect())).collect();
                let z: Vec<i64> = outer.0.iter().map(|_| outer.1).chain(inner.0.iter().map(|_| inner.1)).collect();
                b.cap(&ring, &z, own, true);
            }
            let mut last = steps[steps.len() - 1].0.clone();
            if c.face {
                last.extend(loops[1..].iter().cloned());
            }
            b.cap(&last, &vec![c.top; last.len()], own, true);
            rims.push((steps[0].1, paint.clone()));
        }
        b.cap(&loops, &vec![0; loops.len()], paint[0].1, false);
    }
    // With an edge on the plate, the rims of its holes stay at the full height.
    let mut full: HashMap<(u32, u32), i64> = HashMap::new();
    for (n, cell) in plan.cells.iter().enumerate() {
        let c = column(cell.label);
        if c.face && rims[n].0 < c.top {
            for l in &cell.loops[1..] {
                (0..l.len()).for_each(|i| _ = full.insert((l[i], l[(i + 1) % l.len()]), c.top));
            }
        }
    }
    let height = |p: u32, q: u32| plan.left.get(&(p, q)).map_or(0, |&n| full.get(&(p, q)).copied().unwrap_or(rims[n].0));
    // Walls go from the lower to the higher of two neighbours.
    let mut walls: Vec<(u32, u32, i64, i64, usize)> = Vec::new();
    let mut marks: HashMap<u32, BTreeSet<i64>> = HashMap::new();
    let mut sides: Vec<(&(u32, u32), &usize)> = plan.left.iter().collect();
    sides.sort_unstable();
    for (&(p, q), &n) in sides {
        let (high, low) = (height(p, q), height(q, p));
        if high <= low {
            continue;
        }
        walls.push((p, q, low, high, n));
        for v in [p, q] {
            let m = marks.entry(v).or_default();
            m.extend([low, high]);
            m.extend(rims[n].1.iter().map(|b| b.0).filter(|z| *z > low && *z < high));
        }
    }
    for (p, q, low, high, n) in walls {
        let mut from = low;
        for &(to, c) in &rims[n].1 {
            let to = to.min(high);
            if to <= from {
                continue;
            }
            let side = |v: u32| -> Vec<i64> { marks[&v].range(from..=to).copied().collect() };
            let (l, r) = (side(p), side(q));
            let (a, d) = (plan.points[p as usize], plan.points[q as usize]);
            let (mut i, mut j) = (0, 0);
            while i + 1 < l.len() || j + 1 < r.len() {
                let (x, y) = (b.point(a, l[i], c), b.point(d, r[j], c));
                if j + 1 < r.len() && (i + 1 == l.len() || r[j + 1] <= l[i + 1]) {
                    let z = b.point(d, r[j + 1], c);
                    b.tri([x, y, z]);
                    j += 1;
                } else {
                    let z = b.point(a, l[i + 1], c);
                    b.tri([x, y, z]);
                    i += 1;
                }
            }
            from = to;
        }
    }
    b.mesh.rest = b.mesh.positions.clone();
    b.mesh
}

/// Cuts screw holes, keyholes and pockets.
fn mounted(sign: &Sign, out: &mut Layout, mesh: TriMesh) -> Result<TriMesh, String> {
    let plain = |solids: Vec<Solid>| -> Result<(Placed, bool), String> {
        Ok((Placed { part: Arc::new(Part::solid(solids, None, &[])?), place: Placement::default() }, true))
    };
    let highest = out.segments.iter().map(|s| s.top).fold(out.plate, f64::max);
    let mut list = vec![(Placed { part: Arc::new(Part::mesh(mesh, None)?), place: Placement::default() }, false)];
    for m in &sign.mounts {
        let at = m.at.extend(0.0);
        if !(m.size > 0.0 && m.size <= 200.0 && m.more >= 0.0 && m.more <= 200.0 && m.at.is_finite()) {
            return Err("A mounting hole needs a size above 0.".into());
        }
        let r = m.size / 2.0;
        let rod = |r: f64, from: f64, to: f64, at: DVec3| Solid::cylinder(r, DVec3::Z * (to - from)).translate(at + DVec3::Z * from);
        let slab = |r: f64, long: f64, from: f64, to: f64| Solid::cube(at + DVec3::new(-r, 0.0, from), at + DVec3::new(r, long, to));
        let top = out.find(m.at).map_or(out.plate, |s| s.top);
        // Pockets in the back must not show on the front.
        let mut shallow = |depth: f64, what: &str| -> f64 {
            let most = top - (sign.layer * 2.0).max(0.4);
            if depth > most {
                out.warnings.push(format!("{what} would come through the front, so it was made {:.1} mm deep.", most.max(0.0)));
            }
            depth.min(most)
        };
        match m.kind {
            MountKind::Ring => list.push(plain(vec![rod(r, -1.0, highest + 1.0, at)])?),
            MountKind::Screw => {
                list.push(plain(vec![rod(r, -1.0, highest + 1.0, at)])?);
                let head = m.more / 2.0;
                if head > r {
                    // A sunk head: a cone that is as wide as the head at the surface.
                    let deep = (head - r).min(top * 0.8);
                    let lift = 0.01;
                    list.push(plain(vec![Solid::cone(head - deep, head + lift, DVec3::Z * (deep + lift)).translate(at + DVec3::Z * (top - deep))])?);
                    if highest > top {
                        list.push(plain(vec![rod(head, top, highest + 1.0, at)])?);
                    }
                }
            }
            MountKind::Magnet => {
                let depth = shallow(m.more, "A magnet pocket");
                if depth > 0.0 {
                    list.push(plain(vec![rod(r, -1.0, depth, at)])?);
                }
            }
            MountKind::Keyhole => {
                // The head goes in at the bottom and the shaft slides up the slot.
                let head = m.more.max(m.size * 1.5) / 2.0;
                let depth = shallow(3.0, "A keyhole");
                let lip = (depth / 2.0).min(1.2);
                if depth - lip < 0.4 {
                    return Err("The plate is too thin for a keyhole. It should be at least 3 mm.".into());
                }
                let up = head * 2.4;
                let end = at + DVec3::Y * up;
                for s in [rod(head, -1.0, depth, at), slab(r, up, -1.0, depth), rod(r, -1.0, depth, end), slab(head, up, lip, depth), rod(head, lip, depth, end)] {
                    list.push(plain(vec![s])?);
                }
            }
        }
    }
    let made = combine(Combine::Subtract, &list).map_err(|e| format!("The mounting holes could not be cut: {e}"))?;
    made.trimesh()
}
