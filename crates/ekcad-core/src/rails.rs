//! Turns a track into parts to print: track with rails, connectors that fit
//! together, supports, switches, a ground plate and a car.
//!
//! Every part is made in the coordinates of its own beginning. Equal parts are
//! then equal wherever they are, and are only made once.

use crate::color::rgba;
use crate::geom::{Part, Placement, from_manifold, to_manifold};
use crate::mesh::{Aabb, TriMesh};
use crate::parts::{clean, skin, turned};
use crate::planar::{Loops, area, bounds, grow, loops_of, section, triangles};
use crate::shape;
use crate::track::*;
use glam::{DMat3, DQuat, DVec2, DVec3, Vec3};
use manifold3d::Manifold;
use rayon::prelude::*;
use serde::Serialize;
use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex};

/// Track lower than this needs no support.
pub const LOWEST: f64 = 6.0;
/// Room that is left free at the edge of the bed.
const EDGE: f64 = 8.0;

fn circle(c: DVec2, r: f64) -> Vec<DVec2> {
    let n = ((r.max(0.3) * 40.0).sqrt() * 2.0).ceil().clamp(16.0, 96.0) as usize;
    (0..n).map(|i| c + DVec2::from_angle(TAU * i as f64 / n as f64) * r).collect()
}

fn rect(a: [f64; 2], b: [f64; 2]) -> Vec<DVec2> {
    vec![DVec2::new(a[0], b[0]), DVec2::new(a[1], b[0]), DVec2::new(a[1], b[1]), DVec2::new(a[0], b[1])]
}

fn shifted(l: &Loops, x: f64) -> Loops {
    l.iter().map(|l| l.iter().map(|p| *p + DVec2::X * x).collect()).collect()
}

// ---- Bodies along a track ----

/// A body with this outline along the track. The outline is measured to the
/// left and up from the middle of the underside.
fn sweep(spots: &[Spot], loops: &Loops, color: u8) -> Result<Manifold, String> {
    let rings: Vec<Vec<DVec3>> = spots.iter().map(|s| loops.iter().flatten().map(|p| s.at(p.x, p.y)).collect()).collect();
    let sizes: Vec<usize> = loops.iter().map(|l| l.len()).collect();
    let caps = triangles(loops);
    skin(&rings, &sizes, &caps, &caps, color)
}

/// A body on the underside of a spot: an outline measured along and to the
/// left, from one height to another.
fn prism(at: &Spot, loops: &Loops, low: f64, high: f64, color: u8) -> Result<Manifold, String> {
    let ring = |z: f64| loops.iter().flatten().map(|p| at.p + at.t * p.x + at.left() * p.y + at.u * z).collect();
    let sizes: Vec<usize> = loops.iter().map(|l| l.len()).collect();
    let caps = triangles(loops);
    skin(&[ring(low), ring(high)], &sizes, &caps, &caps, color)
}

fn join(list: Vec<Manifold>) -> Manifold {
    if list.len() == 1 { list.into_iter().next().unwrap() } else { Manifold::batch_union(&list) }
}

// ---- Cross sections ----

struct Shape {
    /// What runs along the track.
    along: Vec<(Loops, u8)>,
    /// What wheels need free. Other track may not stand in it.
    clear: Vec<Loops>,
    /// Cut out everywhere, as grooves are.
    always: bool,
    tie: Option<(Loops, u8)>,
    /// Fills the ends, so that connectors have something to hold on to.
    block: Option<Loops>,
    /// The part of the outline that lies in a support, and what must stay
    /// free above the support.
    seat: Loops,
    seat_half: f64,
}

/// How high the bed is where connectors are.
fn deck(f: &Fields) -> f64 {
    if f.section == Section::Wooden { (f.height * 0.6).max(2.4) } else { f.height }
}

/// The middle of round rails.
fn rail_middle(f: &Fields) -> f64 {
    f.height + f.rail.max(f.gauge * 0.22)
}

/// The underside of flat-bottom rails, and of the sleepers.
fn sleepers(f: &Fields) -> [f64; 2] {
    if f.ballast { [f.height - 0.3, f.height + (f.height * 0.35).max(1.0)] } else { [0.0, f.height] }
}

/// Where wheels run.
fn running(f: &Fields) -> f64 {
    match f.section {
        Section::Tube => rail_middle(f) + f.rail / 2.0,
        Section::Box => rail_middle(f) + f.rail * 0.4,
        Section::Wooden => f.height + 0.8,
        Section::Flat => sleepers(f)[1] - 0.2 + f.rail,
        Section::Grooved => floor(f),
        Section::Road | Section::Own => f.height,
        Section::Marble => floor(f),
    }
}

/// The bottom of the grooves or of the channel.
fn floor(f: &Fields) -> f64 {
    match f.section {
        Section::Grooved if f.groove > 0.0 => (f.height - f.groove).max(0.8),
        Section::Grooved => f.height - (f.rail * 0.55).min(f.height * 0.5),
        Section::Marble => f.height * 0.6,
        _ => f.height,
    }
}

/// The highest point of the track.
pub fn top(f: &Fields) -> f64 {
    match f.section {
        Section::Grooved | Section::Own => f.height,
        Section::Road | Section::Marble => f.height + f.rail,
        _ => running(f),
    }
}

/// How wide a rail head is.
fn head(f: &Fields) -> f64 {
    match f.section {
        Section::Tube => f.rail,
        Section::Box => f.rail * 1.2,
        Section::Wooden => f.rail * 1.4,
        _ => (f.rail * 0.45).max(0.9),
    }
}

/// How far the middle of a rail is from the middle of its lane.
fn rail_side(f: &Fields) -> f64 {
    if f.section == Section::Flat { (f.gauge + head(f)) / 2.0 } else { f.gauge / 2.0 }
}

/// The room between the rims of the wheels and the rails, on each side.
pub fn rim_room(f: &Fields) -> f64 {
    // Track that leans needs more, since the car is stiff and the track is not.
    if f.section == Section::Flat { 0.7 } else { 1.4f64.min(f.gauge * 0.1) }
}

/// Half of what wheels need to one side. Only for sections with a way to steer.
fn free_half(f: &Fields) -> f64 {
    match f.section {
        Section::Road => f.width / 2.0 - WALL,
        Section::Marble => f.gauge / 2.0,
        _ => f.gauge / 2.0 + f.rail / 2.0,
    }
}

const WALL: f64 = 2.0;

fn cross_section(f: &Fields, own: &Option<Loops>) -> Result<Shape, String> {
    let [bed, rails, ties] = f.colors;
    let lanes = f.lanes_at();
    let (h, r, g, w) = (f.height, f.rail, f.gauge, f.width);
    let half = f.half();
    let slab = |low: f64, high: f64| vec![rect([-half, half], [low, high])];
    let each = |l: &Loops| -> Loops { lanes.iter().flat_map(|x| shifted(l, *x)).collect() };
    let mut s = Shape { along: vec![], clear: vec![], always: false, tie: None, block: None, seat: vec![rect([-half - f.play.max(0.2), half + f.play.max(0.2)], [-0.15, h + 40.0])], seat_half: half };
    // Between the lanes, only sleepers hold everything together.
    let web = |y: f64| -> Loops {
        let foot = h * 0.4;
        let one = |x: f64| vec![DVec2::new(x - foot, h * 0.6), DVec2::new(x + foot, h * 0.6), DVec2::new(x + g / 2.0, y), DVec2::new(x - g / 2.0, y)];
        lanes.iter().map(|x| one(*x)).collect()
    };
    let slots = |low: f64, high: f64, wide: f64| -> Vec<Loops> {
        let edge = rail_side(f) - head(f) / 2.0;
        [1.0, -1.0].iter().map(|k| each(&vec![rect(if *k > 0.0 { [edge - wide, edge] } else { [-edge, wide - edge] }, [low, high])])).collect()
    };
    match f.section {
        Section::Tube | Section::Box => {
            let y = rail_middle(f);
            let tube = f.section == Section::Tube;
            let spine = if tube {
                // Flat below, so that it can be printed lying down.
                (0..8).map(|i| DVec2::new(0.0, h / 2.0) + DVec2::from_angle(PI / 8.0 + PI / 4.0 * i as f64) * (h / 2.0 / (PI / 8.0).cos())).collect()
            } else {
                rect([-g * 0.25, g * 0.25], [0.0, h])
            };
            s.along.push((each(&vec![spine.clone()]), bed));
            for k in [-1.0, 1.0] {
                let c = DVec2::new(k * g / 2.0, y);
                let l = if tube { circle(c, r / 2.0) } else { rect([c.x - r * 0.6, c.x + r * 0.6], [y - r * 0.4, y + r * 0.4]) };
                s.along.push((each(&vec![l]), rails));
            }
            s.tie = Some((web(y), ties));
            s.block = Some(slab(0.0, h));
            s.clear = slots(y - r / 2.0 - 0.8, y + r, r.max(2.0).max(3.2));
            let grown = loops_of(&grow(&section(&each(&vec![spine])), f.play.max(0.2), true));
            let over = rect([-half - 20.0, half + 20.0], [h * 0.5, h + 60.0]);
            s.seat = loops_of(&section(&grown).union(&section(&vec![over])));
            s.seat_half = half - w / 2.0 + if tube { h / 2.0 } else { g * 0.25 };
        }
        Section::Wooden => {
            let low = (h * 0.35).max(1.2);
            let beam = head(f);
            for k in [-1.0, 1.0] {
                let x = k * g / 2.0;
                s.along.push((each(&vec![rect([x - beam / 2.0, x + beam / 2.0], [low - 0.4, h])]), bed));
                s.along.push((each(&vec![rect([x - beam * 0.35, x + beam * 0.35], [h - 0.4, h + 0.8])]), rails));
            }
            s.tie = Some((slab(0.0, low), ties));
            s.block = Some(slab(0.0, deck(f)));
            s.clear = slots(low + 0.4, h + 3.0, 3.2);
        }
        Section::Flat => {
            let [low, high] = sleepers(f);
            let foot = high - 0.2;
            if f.ballast {
                let slope = (h * 0.6).min(w * 0.12);
                s.along.push((vec![vec![DVec2::new(-half, 0.0), DVec2::new(half, 0.0), DVec2::new(half - slope, h), DVec2::new(slope - half, h)]], bed));
            } else {
                s.block = Some(slab(0.0, h));
            }
            let (a, b, c) = (head(f) / 2.0, (r * 0.4).max(0.8), (r * 0.11).max(0.42));
            // Foot, web and head of a rail.
            let right = [(b, 0.0), (b, r * 0.18), (c, r * 0.32), (c, r * 0.62), (a, r * 0.76), (a, r)];
            let rail: Vec<DVec2> = right.iter().map(|p| DVec2::new(p.0, p.1)).chain(right.iter().rev().map(|p| DVec2::new(-p.0, p.1))).collect();
            for k in [-1.0, 1.0] {
                let l = rail.iter().map(|p| *p + DVec2::new(k * rail_side(f), foot)).collect();
                s.along.push((each(&vec![l]), rails));
            }
            let inset = if f.ballast { w * 0.1 } else { 0.0 };
            s.tie = Some((vec![rect([inset - half, half - inset], [low, high])], ties));
            s.clear = slots(foot + r * 0.3, foot + r + 1.0, (g * 0.08).max(2.2));
        }
        Section::Grooved => {
            s.along.push((slab(0.0, h), bed));
            s.clear = [-1.0, 1.0].iter().map(|k| each(&vec![rect([k * g / 2.0 - r / 2.0, k * g / 2.0 + r / 2.0], [floor(f), h + 1.0])])).collect();
            s.always = true;
        }
        Section::Road => {
            let mut l = slab(0.0, h);
            l[0].truncate(2);
            l[0].extend([
                DVec2::new(half, h + r),
                DVec2::new(half - WALL, h + r),
                DVec2::new(half - WALL, h),
                DVec2::new(WALL - half, h),
                DVec2::new(WALL - half, h + r),
                DVec2::new(-half, h + r),
            ]);
            s.along.push((l, bed));
            for p in lanes.windows(2) {
                let x = (p[0] + p[1]) / 2.0;
                s.along.push((vec![rect([x - 0.8, x + 0.8], [h - 0.4, h + 0.2])], rails));
            }
            s.clear = vec![vec![rect([WALL - half, half - WALL], [h, h + r + 1.0])]];
        }
        Section::Marble => {
            s.along.push((slab(0.0, h + r), bed));
            let c = DVec2::new(0.0, floor(f) + g / 2.0);
            let mut l: Vec<DVec2> = (0..=24).map(|i| c + DVec2::from_angle(-PI + PI * i as f64 / 24.0) * g / 2.0).collect();
            let up = (h + r + 1.0).max(c.y + 0.5);
            l.extend([DVec2::new(g / 2.0, up), DVec2::new(-g / 2.0, up)]);
            s.clear = vec![each(&vec![l])];
            s.always = true;
        }
        Section::Own => {
            let own = own.as_ref().ok_or("Choose a sketch for the cross section.")?;
            s.along.push((each(own), bed));
            s.block = Some(slab(0.0, h));
        }
    }
    Ok(s)
}

// ---- Connectors ----

/// The size that everything about a connector follows from.
fn scale(f: &Fields) -> f64 {
    let wide = if f.lanes > 1 { f.width.min(f.spacing) } else { f.width };
    // Between the grooves, where it can be as thick as the bed.
    let free = if f.section == Section::Grooved { f.gauge - f.rail } else { f64::MAX };
    (wide * 0.12).min(free * 0.3).clamp(1.4, 5.0)
}

fn pin_size(f: &Fields) -> f64 {
    (deck(f) * 0.5).clamp(1.6, 5.0)
}

/// How much track a connector takes up on the side it goes into.
pub fn connector_room(track: &Track, f: &Fields) -> f64 {
    let a = scale(f);
    let deep = match f.connector {
        Connector::None => return 0.0,
        Connector::Peg | Connector::Puzzle | Connector::Clip => tab_size(f).0,
        Connector::Pin => a * 3.0,
        Connector::Own => if track.tab.is_some() { f.width * 0.35 } else { 0.0 },
    };
    deep + f.play + 1.6
}

/// How far a connector sticks out, and half the widths of its head and neck.
fn tab_size(f: &Fields) -> (f64, f64, f64) {
    let a = scale(f);
    let (long, wide, neck) = match f.connector {
        Connector::Peg => (3.7, 1.5, 0.8),
        Connector::Puzzle => (2.2, 2.1, 1.2),
        _ => (4.0, 1.95, 1.6),
    };
    let own = |v: f64, usual: f64, k: f64| if v > 0.0 { v * k } else { usual * a };
    let wide = own(f.tab_wide, wide, 0.5);
    let neck = if f.tab_neck > 0.0 { f.tab_neck / 2.0 } else if f.tab_wide > 0.0 { wide * if f.connector == Connector::Clip { 0.82 } else { 0.55 } } else { neck * a };
    let long = own(f.tab_long, long, 1.0);
    // The round head of a peg has to be on its neck.
    (if f.connector == Connector::Peg { long.max(wide * 1.75) } else { long }, wide.max(neck), neck)
}

/// How thick a connector is.
fn tab_thick(f: &Fields) -> f64 {
    if f.tab_thick > 0.0 && !matches!(f.connector, Connector::Pin) { f.tab_thick.min(deck(f)) } else { deck(f) }
}

/// The outlines of a connector and of the hole for it, to look at.
pub fn outlines(f: &Fields, own: &Option<Loops>) -> Option<(Loops, Loops)> {
    f.check().ok()?;
    Some((tab(f, own).ok()?, socket(f, own).ok()?))
}

/// The cross section, to look at, with its colors.
pub fn section_of(f: &Fields, own: &Option<Loops>) -> Option<Vec<(Loops, u8)>> {
    f.check().ok()?;
    let sh = cross_section(f, own).ok()?;
    let mut all: Vec<(Loops, u8)> = sh.tie.into_iter().filter(|_| f.ties > 0.0).chain(sh.along).collect();
    if sh.always || f.section == Section::Road {
        let cut: Loops = sh.clear.into_iter().flatten().collect();
        for (l, _) in &mut all {
            *l = loops_of(&section(l).difference(&section(&cut)));
        }
    }
    Some(all)
}

/// The outline that sticks out, measured outwards and across.
fn tab(f: &Fields, own: &Option<Loops>) -> Result<Loops, String> {
    let a = scale(f);
    let (long, wide, neck) = tab_size(f);
    let v = DVec2::new;
    Ok(match f.connector {
        Connector::None | Connector::Pin => vec![],
        Connector::Peg => {
            let mid = long - wide;
            let stem = section(&vec![rect([-0.6, mid], [-neck, neck])]);
            loops_of(&stem.union(&section(&vec![circle(v(mid, 0.0), wide)])))
        }
        Connector::Puzzle => {
            // Without sharp corners, which would not go in.
            let soft = (a * 0.35).min(neck * 0.4).min(long * 0.2);
            let round = |wide: f64| {
                let l = vec![vec![v(-0.6, -neck), v(0.0, -neck), v(long, -wide), v(long, wide), v(0.0, neck), v(-0.6, neck)]];
                grow(&grow(&section(&l), -soft, true), soft, false)
            };
            // Rounding takes a little off its width, which is added first.
            let less = wide - loops_of(&round(wide)).iter().flatten().map(|p| p.y).fold(0.0, f64::max);
            let round = round(wide + less);
            loops_of(&round.union(&section(&vec![rect([-0.6, long * 0.23], [-neck, neck])])))
        }
        Connector::Clip => {
            // Two springy arms with a barb each.
            let (t, o, l, b) = ((a * 0.45).max(1.2).min(neck * 0.45), neck, long, (wide - neck).max(0.3));
            let arm = vec![v(-0.6, o - t), v(l, o - t), v(l, o - t * 0.4), v(l - l * 0.225, o + b), v(l - l * 0.3125, o), v(-0.6, o)];
            vec![arm.clone(), arm.iter().rev().map(|p| v(p.x, -p.y)).collect()]
        }
        Connector::Own => own.clone().ok_or("Choose a sketch for the connector.")?,
    })
}

/// The hole it goes into.
fn socket(f: &Fields, own: &Option<Loops>) -> Result<Loops, String> {
    let (long, _, neck) = tab_size(f);
    let shape = tab(f, own)?;
    let filled = match f.connector {
        // The arms bend inwards, so there is nothing between them.
        Connector::Clip => {
            let (o, l) = (neck, long);
            loops_of(&section(&shape).union(&section(&vec![rect([-0.6, l], [0.1 - o, o - 0.1])])))
        }
        _ => shape,
    };
    Ok(loops_of(&grow(&section(&filled), f.play, false)))
}

/// Where the pins are, across and up.
fn pin_spots(f: &Fields, lanes: &[f64]) -> Vec<DVec2> {
    let a = scale(f).max(pin_size(f) * 0.8);
    lanes.iter().flat_map(|x| [x - a * 1.3, x + a * 1.3]).map(|x| DVec2::new(x, deck(f) / 2.0)).collect()
}

fn outwards(s: &Spot, first: bool) -> Spot {
    if first { Spot { t: -s.t, ..*s } } else { *s }
}

struct Ends {
    add: Vec<Manifold>,
    cut: Vec<Manifold>,
}

/// How far to the left of the middle each lane is, and what it has there.
type Lanes = Vec<(f64, Gender)>;

fn none(l: &Lanes) -> bool {
    l.iter().all(|l| l.1 == Gender::None)
}

/// What an end of the track gets: `at` looks outwards, and lanes are measured
/// to its left.
fn end(f: &Fields, at: &Spot, lanes: &Lanes, own: &Option<Loops>, sh: &Shape, out: &mut Ends) -> Result<(), String> {
    if none(lanes) || f.connector == Connector::None {
        return Ok(());
    }
    let color = f.colors[0];
    let d = deck(f);
    if f.connector == Connector::Pin {
        let deep = scale(f) * 3.0;
        let back = [Spot { p: at.p - at.t * deep, ..*at }, Spot { p: at.p + at.t * 0.5, ..*at }];
        let there: Vec<f64> = lanes.iter().filter(|l| l.1 != Gender::None).map(|l| l.0).collect();
        let holes = pin_spots(f, &there).into_iter().map(|c| circle(c, pin_size(f) / 2.0 + f.play)).collect();
        out.cut.push(sweep(&back, &holes, color)?);
        return Ok(());
    }
    // Lies on the bed with the rest of the piece, and is no higher than it has to be.
    let thick = tab_thick(f);
    for (x, kind) in lanes.iter().copied().filter(|l| l.1 != Gender::None) {
        let on = Spot { p: at.p + at.left() * x, ..*at };
        if kind == Gender::Tab {
            let l = tab(f, own)?;
            let mut m = prism(&on, &l, 0.0, thick - 0.1, color)?;
            if sh.always {
                // Wheels run over it too.
                let far = bounds(l.iter().flatten()).map_or(0.0, |b| b[1].x) + 1.0;
                let run = [Spot { p: at.p - at.t, ..*at }, Spot { p: at.p + at.t * far, ..*at }];
                for c in &sh.clear {
                    m = m.difference(&sweep(&run, c, color)?);
                }
            }
            out.add.push(m);
        } else {
            // The same outline, as the other side would push it in.
            let l: Loops = socket(f, own)?.iter().map(|l| l.iter().map(|p| DVec2::new(-p.x, -p.y)).collect()).collect();
            out.cut.push(prism(&on, &l, -1.0, if thick < d { thick + 0.2 } else { d + 0.2 }, color)?);
        }
    }
    Ok(())
}

// ---- Which parts there are ----

type Make = Box<dyn Fn() -> Result<Manifold, String> + Send + Sync>;

struct Job {
    slot: Slot,
    place: Placement,
    key: u64,
    make: Make,
    /// Which way it lies on the bed, as places to look from.
    lay: Vec<DQuat>,
}

/// Something printable, and where it belongs.
pub struct Built {
    pub slot: Slot,
    pub part: Arc<Part>,
    pub place: Placement,
    lay: Vec<DQuat>,
}

impl Built {
    /// The same shape once more, for moving it.
    pub fn same(&self) -> Self {
        Self { slot: self.slot, part: self.part.clone(), place: self.place, lay: self.lay.clone() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub name: String,
    pub count: usize,
    pub size: [f64; 3],
    pub slots: Vec<Slot>,
}

#[derive(Default)]
pub struct Parts {
    pub built: Vec<Built>,
    pub notes: Vec<Note>,
    pub rows: Vec<Row>,
}

impl std::fmt::Debug for Parts {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Parts({})", self.built.len())
    }
}

/// A sum of everything a part is made from. Equal parts have equal sums.
struct Sum(DefaultHasher);

impl Sum {
    fn new(what: &str) -> Self {
        let mut h = DefaultHasher::new();
        what.hash(&mut h);
        Self(h)
    }
    fn num(mut self, v: f64) -> Self {
        ((v * 500.0).round() as i64).hash(&mut self.0);
        self
    }
    fn text(mut self, v: &str) -> Self {
        v.hash(&mut self.0);
        self
    }
    fn spots(mut self, l: &[Spot]) -> Self {
        l.len().hash(&mut self.0);
        for s in l {
            for v in [s.p, s.t * 100.0, s.u * 100.0] {
                v.to_array().iter().for_each(|v| ((v * 200.0).round() as i64).hash(&mut self.0));
            }
        }
        self
    }
    fn loops(mut self, l: &Option<Loops>) -> Self {
        for p in l.iter().flatten().flatten() {
            self = self.num(p.x).num(p.y);
        }
        self
    }
    fn done(self) -> u64 {
        self.0.finish()
    }
}

fn frame(s: &Spot) -> Placement {
    Placement { pos: s.p, rot: DQuat::from_mat3(&DMat3::from_cols(s.t, s.left(), s.u)).normalize(), scale: 1.0 }
}

fn seen_from(home: &Placement, l: &[Spot]) -> Vec<Spot> {
    let back = home.inverse();
    l.iter().map(|s| Spot { p: back.point(s.p), t: back.rot * s.t, u: back.rot * s.u, s: s.s }).collect()
}

/// Whether track between two places fits on the bed, with connectors.
fn fits(r: &Route, from: f64, to: f64, half: f64, more: f64, bed: f64) -> bool {
    let n = (((to - from) / 6.0).ceil() as usize).max(2);
    let spots: Vec<Spot> = (0..=n).map(|i| r.spot(from + (to - from) * i as f64 / n as f64)).collect();
    let mid = spots[n / 2];
    let x = (spots[n].p - spots[0].p).reject_from(mid.u).normalize_or(mid.t);
    let y = mid.u.cross(x);
    [(x, more), (y, 0.0), (mid.u, 0.0)].iter().all(|(d, e)| {
        let edge = |s: &Spot| s.p.dot(*d);
        let side = |s: &Spot| s.left().dot(*d).abs() * half + s.u.dot(*d).abs() * 6.0;
        let low = spots.iter().map(|s| edge(s) - side(s)).fold(f64::MAX, f64::min);
        let high = spots.iter().map(|s| edge(s) + side(s)).fold(f64::MIN, f64::max);
        high - low + e <= bed - EDGE
    })
}

/// A part of one of the ways of a piece.
type Bit = (usize, f64, f64);

/// The parts a piece is printed as: which bits of its ways each one has.
fn cuts(track: &Track, s: &Solid) -> Vec<Vec<Bit>> {
    let [r] = &s.routes[..] else { return vec![s.routes.iter().enumerate().map(|(i, r)| (i, 0.0, r.length())).collect()] };
    let l = r.length();
    let half = s.fields.half();
    let room = connector_room(track, &s.fields);
    let shortest = (room * 2.0 + 4.0).max(10.0);
    // Between two places in as few parts as the bed allows.
    let share = |from: f64, to: f64, least: usize| -> Vec<Vec<Bit>> {
        let most = (((to - from) / shortest) as usize).clamp(least, MOST);
        let at = |k: usize, n: usize| from + (to - from) * k as f64 / n as f64;
        // Fitting is no question of more or fewer parts alone, but nearly so.
        let good = |n: usize| (0..n).all(|k| fits(r, at(k, n), at(k + 1, n), half, room, track.bed));
        let n = (least..=most).find(|n| good(*n)).unwrap_or(most);
        (0..n).map(|k| vec![(0, at(k, n), at(k + 1, n))]).collect()
    };
    if r.ends.is_none_or(|e| e[0] != e[1]) {
        return share(0.0, l, if s.ports.is_empty() { 2 } else { 1 });
    }
    // It comes back to where it began. One part has both of its ends, up to
    // where they are well apart.
    if fits(r, 0.0, l, half, room, track.bed) {
        return vec![vec![(0, 0.0, l)]];
    }
    let apart = 2.0 * half + 3.0;
    let steps = 200;
    let far = |k: usize| l / 2.0 * k as f64 / steps as f64;
    let at = (0..steps).map(far).find(|k| r.spot(*k).p.distance(r.spot(l - k).p) >= apart).unwrap_or(l / 4.0) + 2.0;
    if l - 2.0 * at < shortest {
        return vec![vec![(0, 0.0, l)]];
    }
    let mut out = vec![vec![(0, 0.0, at), (0, l - at, l)]];
    out.extend(share(at, l - at, 1));
    out
}

/// Where the parts of a piece meet, from its beginning.
fn seams(track: &Track, s: &Solid) -> Vec<f64> {
    if s.routes.len() != 1 {
        return vec![];
    }
    let l = s.routes[0].length();
    let mut all: Vec<f64> = cuts(track, s).iter().flatten().map(|b| b.1).filter(|v| *v > 0.0 && *v < l).collect();
    if s.ports.is_empty() {
        all.push(0.0);
    }
    all.sort_by(f64::total_cmp);
    all.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    all
}

/// The names of everything there is to print, without making it.
pub fn slots(track: &Track) -> Vec<Slot> {
    if track.check().is_err() {
        // Keep what there was until the mistake is gone.
        return track.slots.iter().flatten().copied().collect();
    }
    let solved = track.solve();
    let (posts, _) = track.posts(&solved);
    let mut out = Vec::new();
    for (p, s) in track.pieces.iter().zip(&solved.pieces) {
        if s.routes.is_empty() && !matches!(p.kind, Kind::Own { .. }) {
            continue;
        }
        out.extend((0..cuts(track, s).len()).map(|n| Slot::Piece(p.id, n as u16)));
        if matches!(p.kind, Kind::Junction { .. }) {
            out.extend((!vanes(p, s).0.is_empty()).then_some(Slot::Switch(p.id)));
        } else {
            out.extend((0..vanes(p, s).0.len()).map(|n| Slot::Blade(p.id, n as u16)));
        }
        if matches!(p.kind, Kind::Turntable { .. }) {
            out.push(Slot::Disc(p.id));
        }
    }
    if out.is_empty() {
        return out;
    }
    if has_pins(&solved, track) {
        out.push(Slot::Pins);
    }
    if track.vehicle.on && solved.pieces.iter().any(|p| !p.routes.is_empty()) {
        out.push(Slot::Vehicle);
    }
    if track.supports.plate > 0.0 {
        out.extend((0..tiles(track, &solved, &posts).len()).map(|n| Slot::Plate(n as u16)));
    }
    out.extend(posts.iter().map(|p| Slot::Support(p.piece, p.index as u16)));
    out
}

fn has_pins(solved: &Solved, track: &Track) -> bool {
    solved.pieces.iter().any(|p| p.fields.connector == Connector::Pin && !seams(track, p).is_empty())
        || solved.joints.iter().any(|(a, _)| solved.piece(a.0).is_some_and(|p| p.fields.connector == Connector::Pin))
}

/// Shapes that were made before. The view and the timeline share them.
static MADE: Mutex<Vec<(u64, Arc<Part>)>> = Mutex::new(Vec::new());
const KEEP: usize = 1500;

fn known(key: u64) -> Option<Arc<Part>> {
    MADE.lock().unwrap_or_else(|e| e.into_inner()).iter().rev().find(|m| m.0 == key).map(|m| m.1.clone())
}

/// Makes everything. Sketches are given as outlines.
pub fn build(track: &Track, profile: Option<Loops>, tab: Option<Loops>) -> Result<Parts, String> {
    track.check()?;
    let solved = track.solve();
    let mut notes = track.advice(&solved);
    let (posts, more) = track.posts(&solved);
    notes.extend(more);
    let profile = profile.map(|l| settled(&l));
    let tab = tab.map(|l| crate::planar::tidy(&l, false));
    let needs = |c: &dyn Fn(&Fields) -> bool| solved.pieces.iter().any(|p| c(&p.fields));
    if needs(&|f| f.section == Section::Own) && profile.is_none() {
        return Err("Choose a sketch for the cross section.".into());
    }
    if needs(&|f| f.connector == Connector::Own) && tab.is_none() {
        return Err("Choose a sketch for the connector.".into());
    }
    let mut jobs: Vec<Job> = Vec::new();
    for (p, s) in track.pieces.iter().zip(&solved.pieces) {
        jobs.extend(piece_jobs(track, p, s, &profile, &tab, &mut notes)?);
    }
    if jobs.is_empty() {
        return Err("Add a piece of track first.".into());
    }
    jobs.extend(pins_job(track, &solved));
    jobs.extend(vehicle_job(track, &solved));
    if track.supports.plate > 0.0 {
        jobs.extend(plate_jobs(track, &solved, &posts));
    }
    jobs.extend(posts.iter().map(|p| post_job(track, &solved, p, &profile)));
    if jobs.len() > MOST {
        notes.insert(0, Note { piece: None, text: format!("This track has {} parts, and only the first {MOST} are made. Leave out supports or sleepers, or use two tracks.", jobs.len()) });
        jobs.truncate(MOST);
    }
    // Each different shape once.
    let mut todo: Vec<&Job> = Vec::new();
    for j in &jobs {
        if known(j.key).is_none() && !todo.iter().any(|t| t.key == j.key) {
            todo.push(j);
        }
    }
    let made: Vec<(u64, Result<Arc<Part>, String>)> = todo
        .par_iter()
        .map(|j| {
            let make = || -> Result<Arc<Part>, String> {
                let mut mesh = from_manifold(&(j.make)()?)?;
                clean(&mut mesh);
                if mesh.tris.is_empty() {
                    return Err("nothing is left of it".into());
                }
                Part::mesh(mesh, None).map(Arc::new)
            };
            (j.key, make().map_err(|e| format!("{}: {e}", track.slot_name(j.slot))))
        })
        .collect();
    let mut fresh = HashMap::new();
    for (key, part) in made {
        fresh.insert(key, part?);
    }
    let mut built = Vec::new();
    for j in jobs {
        let part = fresh.get(&j.key).cloned().or_else(|| known(j.key)).ok_or("A part went missing. Try again.")?;
        built.push(Built { slot: j.slot, part, place: j.place, lay: j.lay });
    }
    {
        let mut all = MADE.lock().unwrap_or_else(|e| e.into_inner());
        all.extend(fresh);
        let extra = all.len().saturating_sub(KEEP);
        all.drain(..extra);
    }
    let rows = rows(track, &built);
    Ok(Parts { built, notes, rows })
}

/// A drawn cross section: standing on the ground, in the middle.
fn settled(l: &Loops) -> Loops {
    let l = crate::planar::tidy(l, false);
    // To the left is positive here, and to the right in a sketch.
    l.iter().map(|l| l.iter().rev().map(|p| DVec2::new(-p.x, p.y)).collect()).collect()
}

fn piece_jobs(track: &Track, p: &Piece, s: &Solid, profile: &Option<Loops>, tab: &Option<Loops>, notes: &mut Vec<Note>) -> Result<Vec<Job>, String> {
    let f = s.fields.clone();
    let mut out = Vec::new();
    let base = |what: &str| {
        let sum = Sum::new(what).text(&serde_json::to_string(&f).unwrap());
        sum.loops(if f.section == Section::Own { profile } else { &None }).loops(if f.connector == Connector::Own { tab } else { &None })
    };
    if let Kind::Own { shape } = &p.kind {
        let own = track.shape(shape).ok_or("A shape is missing.")?.clone();
        let kinds: Vec<Lanes> = s.ends.iter().map(|g| vec![(0.0, *g)]).collect();
        let key = base("own").text(&own.mesh).text(&format!("{:?}{:?}", own.ports, kinds)).done();
        let (f, tab) = (f.clone(), tab.clone());
        let place = Placement { pos: s.at, rot: DQuat::from_rotation_z(s.yaw.to_radians()), scale: 1.0 };
        let make: Make = Box::new(move || own_piece(&f, &own, &kinds, &tab));
        return Ok(vec![Job { slot: Slot::Piece(p.id, 0), place, key, make, lay: vec![DQuat::IDENTITY] }]);
    }
    if s.routes.is_empty() {
        return Ok(out);
    }
    let (blades, more) = vanes(p, s);
    notes.extend(more.into_iter().map(|text| Note { piece: Some(p.id), text }));
    let parts = cuts(track, s);
    let n = parts.len();
    let room = connector_room(track, &f);
    if n > 1 && parts.iter().flatten().any(|b| b.2 - b.1 < room + 2.0) {
        notes.push(Note { piece: Some(p.id), text: "It does not fit on the bed, and cannot be split further.".into() });
    }
    if s.routes.len() > 1 && s.routes.iter().any(|r| !fits(r, 0.0, r.length(), f.half(), room, track.bed)) {
        notes.push(Note { piece: Some(p.id), text: "It is too large for the bed. Pieces where tracks meet cannot be split, so make it shorter.".into() });
    }
    for (k, bits) in parts.iter().enumerate() {
        let all = |b: &Bit| b.1 <= 0.0 && b.2 >= s.routes[b.0].length();
        let whole: Vec<Vec<Spot>> = bits.iter().map(|b| if all(b) { s.routes[b.0].spots.clone() } else { s.routes[b.0].part(b.1, b.2) }).collect();
        let home = frame(&whole[0][0]);
        let local: Vec<Vec<Spot>> = whole.iter().map(|r| seen_from(&home, r)).collect();
        // Each end once, looking outwards.
        let mut ends: Vec<(Spot, Lanes)> = Vec::new();
        for (b, w) in bits.iter().zip(&local) {
            let r = &s.routes[b.0];
            // Looking outwards, the left is on the other side where the track begins.
            let there = |e: usize, begins: bool| -> Lanes {
                let side = if s.begins.get(e) == Some(&begins) { 1.0 } else { -1.0 } * if begins { -1.0 } else { 1.0 };
                s.genders(e).into_iter().map(|(x, g)| (x * side, g)).collect()
            };
            let all = |g: Gender| -> Lanes { f.lanes_at().into_iter().map(|x| (x, g)).collect() };
            let first = if b.1 > 0.0 { all(Gender::Socket) } else { r.ends.map_or(all(Gender::Socket), |e| there(e[0], true)) };
            let last = if b.2 < r.length() { all(Gender::Tab) } else { r.ends.map_or(all(Gender::Tab), |e| there(e[1], false)) };
            for (q, g) in [(outwards(&w[0], true), first), (w[w.len() - 1], last)] {
                if !ends.iter().any(|e| e.0.p.distance(q.p) < 1e-6 && e.0.t.dot(q.t) > 0.999) {
                    ends.push((q, g));
                }
            }
        }
        // Measured from where the bit begins, so that equal parts are equal wherever they are.
        let ties: Vec<Vec<[f64; 2]>> = bits.iter().map(|b| tie_places(s.routes[b.0].length(), &f, [b.1, b.2]).into_iter().map(|t| t.map(|v| v - b.1)).collect()).collect();
        let number = (n > 1 && track.numbers).then(|| format!("{}.{}", p.id, k + 1));
        let extra = match &p.kind {
            Kind::Station { sides, platform, .. } => Extra::Platform(*sides, *platform, track.vehicle),
            Kind::Buffer { .. } => Extra::Buffer(track.vehicle.height),
            Kind::Turntable { length, .. } => {
                let d = length.mm(track.unit) / 2.0;
                Extra::Pit(d, disc(track, &f, d))
            }
            _ => Extra::None,
        };
        let stops: Vec<usize> = match track.courses(p, &f) {
            Some((all, _)) => all.iter().enumerate().filter(|c| c.1.buffer).map(|c| c.0).collect(),
            None => vec![],
        };
        let mut sum = base("track").text(&format!("{number:?}{extra:?}{stops:?}{}{:?}", track.vehicle.height, ends.iter().map(|e| &e.1).collect::<Vec<_>>()));
        for r in &local {
            sum = sum.spots(r);
        }
        for t in ties.iter().flatten() {
            sum = sum.num(t[0]).num(t[1]);
        }
        let blades: Vec<Blade> = if k == 0 { blades.clone() } else { vec![] };
        for b in &blades {
            sum = sum.num(b.pivot.x).num(b.pivot.y).num(b.long).num(b.angles[0]).num(b.angles[1]);
        }
        let mid = local[0][local[0].len() / 2];
        let up = frame(&mid).rot.inverse();
        let mut lay = vec![up];
        if bits.len() == 1 {
            lay.extend([1.0, -1.0].map(|k| DQuat::from_rotation_x(FRAC_PI_2 * k) * up));
        }
        let run = Run { fields: f.clone(), routes: local, ends, ties, number, extra, stops, high: track.vehicle.height, blades, shape: Whole::Track, profile: profile.clone(), tab: tab.clone() };
        out.push(Job { slot: Slot::Piece(p.id, k as u16), place: home, key: sum.done(), make: Box::new(move || run.build()), lay });
    }
    for (i, b) in blades.into_iter().enumerate() {
        let sum = Sum::new("switch").text(&serde_json::to_string(&f).unwrap()).num(b.long).num(b.tip).num(b.low).num(b.high);
        let home = frame(&s.routes[0].spots[0]);
        // Set for the first way out.
        let place = home.then(&Placement { pos: DVec3::new(b.pivot.x, b.pivot.y, b.low + 0.3), rot: DQuat::from_rotation_z(b.angles[0]), scale: 1.0 });
        let slot = if matches!(p.kind, Kind::Junction { .. }) { Slot::Switch(p.id) } else { Slot::Blade(p.id, i as u16) };
        out.push(Job { slot, place, key: sum.done(), make: Box::new(move || b.blade()), lay: vec![DQuat::from_rotation_x(PI)] });
    }
    if let Kind::Turntable { length, ways, facing } = &p.kind {
        let d = length.mm(track.unit) / 2.0;
        let r = disc(track, &f, d);
        // The track on it runs from one side to the other, through the middle.
        let spot = |x: f64, s: f64| Spot { p: DVec3::X * x, t: DVec3::X, u: DVec3::Z, s };
        let route = vec![spot(-r - 2.0, 0.0), spot(r + 2.0, 2.0 * r + 4.0)];
        let ties = vec![tie_places(2.0 * r + 4.0, &f, [0.0, 2.0 * r + 4.0])];
        let turned = if *facing == 0 { 0.0 } else { ways.get(facing - 1).copied().unwrap_or(0.0) };
        let place = frame(&s.routes[0].spots[0]).then(&Placement { pos: DVec3::X * d, rot: DQuat::from_rotation_z(turned.to_radians()), scale: 1.0 });
        let key = base("disc").num(r).num(track.vehicle.width).done();
        let run = Run {
            fields: f.clone(),
            routes: vec![route],
            ends: vec![],
            ties,
            number: None,
            extra: Extra::None,
            stops: vec![],
            high: 0.0,
            blades: vec![],
            shape: Whole::Disc(r, track.vehicle.width / 2.0),
            profile: profile.clone(),
            tab: None,
        };
        out.push(Job { slot: Slot::Disc(p.id), place, key, make: Box::new(move || run.build()), lay: vec![DQuat::IDENTITY] });
    }
    Ok(out)
}

/// Where sleepers go, from the start of the piece. Those at a joint are shared.
fn tie_places(l: f64, f: &Fields, [from, to]: [f64; 2]) -> Vec<[f64; 2]> {
    if f.ties <= 0.0 || !matches!(f.section, Section::Tube | Section::Box | Section::Wooden | Section::Flat) {
        return vec![];
    }
    let n = (l / f.ties.max(f.tie_width + 0.5)).round().max(1.0);
    let gap = l / n;
    (0..n as usize)
        .map(|i| (i as f64 + 0.5) * gap)
        .map(|c| [(c - f.tie_width / 2.0).max(from), (c + f.tie_width / 2.0).min(to)])
        .filter(|t| t[1] - t[0] > 0.4)
        .collect()
}

#[derive(Clone, Copy, Debug)]
enum Extra {
    None,
    Platform(Sides, f64, Vehicle),
    Buffer(f64),
    /// The hollow of a turntable: how far away its middle is, and the size of
    /// the disc that goes into it.
    Pit(f64, f64),
}

#[derive(Clone, Copy, Debug)]
enum Whole {
    Track,
    /// Cut round, with a knob beside a car that is this wide.
    Disc(f64, f64),
}

/// Room around the disc of a turntable.
pub const DISC_GAP: f64 = 0.4;

/// How large the disc of a turntable is. The connectors need room beside it.
pub fn disc(track: &Track, f: &Fields, half: f64) -> f64 {
    half - connector_room(track, f) - 2.0 - DISC_GAP
}

/// How thick the floor below the disc is.
fn pit(f: &Fields) -> f64 {
    (deck(f) * 0.3).max(1.2)
}

/// A part of the track itself.
struct Run {
    fields: Fields,
    routes: Vec<Vec<Spot>>,
    ends: Vec<(Spot, Lanes)>,
    ties: Vec<Vec<[f64; 2]>>,
    number: Option<String>,
    extra: Extra,
    /// Ways that end at a buffer stop, for a car this high.
    stops: Vec<usize>,
    high: f64,
    blades: Vec<Blade>,
    shape: Whole,
    profile: Option<Loops>,
    tab: Option<Loops>,
}

impl Run {
    fn build(&self) -> Result<Manifold, String> {
        let f = &self.fields;
        let sh = cross_section(f, &self.profile)?;
        let color = f.colors[0];
        let many = self.routes.len() > 1 || matches!(self.extra, Extra::Pit(..)) || matches!(self.shape, Whole::Disc(..));
        let (mut add, mut cut) = (vec![], vec![]);
        let mut ways: Vec<Route> = Vec::new();
        for r in &self.routes {
            let start = r[0].s;
            ways.push(Route { ends: None, spots: r.iter().map(|q| Spot { s: q.s - start, ..*q }).collect() });
        }
        for (i, r) in self.routes.iter().enumerate() {
            for (l, c) in &sh.along {
                // Each outline on its own, since they may overlap.
                for one in separate(l) {
                    add.push(sweep(r, &one, *c)?);
                }
            }
            if sh.always || many {
                for c in &sh.clear {
                    for one in separate(c) {
                        cut.push(sweep(&longer(r), &one, color)?);
                    }
                }
            }
            if let Some((l, c)) = &sh.tie {
                for [a, b] in &self.ties[i] {
                    // Where two ways are still one, so are their sleepers.
                    let here = ways[i].spot((a + b) / 2.0);
                    let near = |w: &Route| {
                        let n = (w.length() / 3.0).ceil().max(1.0) as usize;
                        let q = (0..=n).map(|j| w.spot(w.length() * j as f64 / n as f64)).min_by(|p, q| p.p.distance(here.p).total_cmp(&q.p.distance(here.p))).unwrap();
                        let off = q.p - here.p;
                        off.dot(here.left()).abs() < (f.width - f.gauge) * 0.35 && off.length() < f.width && q.t.dot(here.t).abs() > 0.95
                    };
                    if ways[..i].iter().any(near) {
                        continue;
                    }
                    for one in separate(l) {
                        add.push(sweep(&ways[i].part(*a, *b), &one, *c)?);
                    }
                }
            }
            if let Extra::Platform(sides, wide, v) = self.extra {
                let near = f.half().max(f.lanes_at()[0] + v.width / 2.0 + 1.2);
                let high = running(f) + v.height * 0.3;
                for k in [1.0, -1.0].into_iter().filter(|k| sides == Sides::Both || (sides == Sides::Left) == (*k > 0.0)) {
                    let mut l = vec![
                        DVec2::new(f.half() - 1.5, 0.0),
                        DVec2::new(near + wide, 0.0),
                        DVec2::new(near + wide, high),
                        DVec2::new(near, high),
                        DVec2::new(near, deck(f).min(3.0)),
                        DVec2::new(f.half() - 1.5, deck(f).min(3.0)),
                    ];
                    if near - f.half() < 0.01 {
                        l = rect([f.half() - 0.5, near + wide], [0.0, high]);
                    }
                    if k < 0.0 {
                        l = l.iter().rev().map(|p| DVec2::new(-p.x, p.y)).collect();
                    }
                    add.push(sweep(r, &vec![l], color)?);
                }
            }
        }
        let last = if let Extra::Buffer(high) = self.extra { Some((0, high)) } else { None };
        for (i, high) in last.into_iter().chain(self.stops.iter().map(|i| (*i, self.high))) {
            let w = &ways[i];
            let l = w.length();
            let up = running(f) + high * 0.45;
            for x in f.lanes_at() {
                let wide = f.gauge * 0.5 + 2.0;
                add.push(sweep(&w.part(l - 5.0f64.min(l * 0.4), l), &vec![rect([x - wide, x + wide], [0.0, up])], color)?);
                add.push(sweep(&w.part(l - 7.0f64.min(l * 0.5), l - 1.0), &vec![rect([x - wide, x + wide], [up - high * 0.2, up])], f.colors[1])?);
            }
        }
        let flat = Spot { p: DVec3::ZERO, t: DVec3::X, u: DVec3::Z, s: 0.0 };
        let round = |x: f64, r: f64, low: f64, high: f64| prism(&flat, &vec![circle(DVec2::new(x, 0.0), r)], low, high, color);
        if let Extra::Pit(x, r) = self.extra {
            add.push(round(x, r + DISC_GAP + 2.0, 0.0, deck(f))?);
            cut.push(round(x, r + DISC_GAP, pit(f), f.height + f.rail + f.gauge + 50.0)?);
        }
        if let Whole::Disc(r, car) = self.shape {
            add.push(round(0.0, r, 0.0, deck(f))?);
            // A knob to turn it by, where no car comes.
            let side = f.half().max(f.lanes_at()[0] + car) + 5.5;
            if side + 5.0 < r {
                add.push(prism(&flat, &vec![circle(DVec2::new(0.0, side), 4.0)], 0.5, deck(f) + 9.0, f.colors[1])?);
            }
        }
        // Blocks at the ends, then the connectors in or on them.
        let mut ends = Ends { add: vec![], cut: vec![] };
        for (at, kind) in &self.ends {
            if !none(kind)
                && f.connector != Connector::None
                && let Some(b) = &sh.block
            {
                let (w, first) = ways.iter().flat_map(|w| [(w, true), (w, false)]).min_by(|a, b| {
                    let far = |x: &(&Route, bool)| if x.1 { x.0.spots[0].p } else { x.0.spots[x.0.spots.len() - 1].p }.distance(at.p);
                    far(a).total_cmp(&far(b))
                }).unwrap();
                let hollow = kind.iter().any(|k| k.1 == Gender::Socket) || f.connector == Connector::Pin;
                let deep = if hollow { room_of(f, &self.tab) } else { scale(f).max(2.0) };
                let l = w.length();
                let deep = deep.min(l);
                add.push(sweep(&if first { w.part(0.0, deep) } else { w.part(l - deep, l) }, b, color)?);
            }
            end(f, at, kind, &self.tab, &sh, &mut ends)?;
        }
        for b in &self.blades {
            cut.push(b.space(color)?);
        }
        if let Some(n) = &self.number {
            cut.extend(engraved(&ways[0], f, n, color)?);
        }
        let mut all = join(add);
        cut.extend(ends.cut);
        if !cut.is_empty() {
            all = all.difference(&join(cut));
        }
        if !ends.add.is_empty() {
            ends.add.insert(0, all);
            all = join(ends.add);
        }
        if let Whole::Disc(r, _) = self.shape {
            all = all.intersection(&round(0.0, r, pit(f) + 0.1, 1000.0)?);
        }
        Ok(all)
    }
}

fn room_of(f: &Fields, own: &Option<Loops>) -> f64 {
    match (f.connector, own) {
        (Connector::Own, Some(l)) => bounds(l.iter().flatten()).map_or(0.0, |b| b[1].x) + f.play + 1.6,
        _ => connector_room(&Track::default(), f),
    }
}

/// Outer outlines on their own, each with its holes.
fn separate(l: &Loops) -> Vec<Loops> {
    if l.len() == 1 {
        return vec![l.clone()];
    }
    let mut out: Vec<Loops> = l.iter().filter(|l| area(l) > 0.0).map(|l| vec![l.clone()]).collect();
    for h in l.iter().filter(|l| area(l) <= 0.0) {
        if let Some(o) = out.iter_mut().find(|o| crate::planar::inside(h[0], &vec![o[0].clone()])) {
            o.push(h.clone());
        }
    }
    out
}

/// A little further at both ends, so that cuts go all the way through.
fn longer(r: &[Spot]) -> Vec<Spot> {
    let mut r = r.to_vec();
    let n = r.len() - 1;
    let (a, b) = (r[0].t * 0.5, r[n].t * 0.5);
    r.insert(0, Spot { p: r[0].p - a, ..r[0] });
    r.push(Spot { p: r[n + 1].p + b, ..r[n + 1] });
    r
}

/// The number of a part, cut into its underside.
fn engraved(w: &Route, f: &Fields, text: &str, color: u8) -> Result<Vec<Manifold>, String> {
    let wide = match f.section {
        Section::Tube | Section::Box | Section::Own => return Ok(vec![]),
        // Only sleepers are there otherwise.
        Section::Flat if !f.ballast => return Ok(vec![]),
        Section::Wooden => return Ok(vec![]),
        _ => f.half() * 2.0,
    };
    let size = (wide * 0.3).min(9.0);
    if size < 4.0 {
        return Ok(vec![]);
    }
    let letters: Loops = shape::outlines(text, "Arial", size)?.into_iter().flatten().map(|l| l.into_iter().map(DVec2::from_array).collect()).collect();
    let Some([a, b]) = bounds(letters.iter().flatten()) else { return Ok(vec![]) };
    if b.x - a.x > w.length() * 0.4 {
        return Ok(vec![]);
    }
    let mid = (a + b) / 2.0;
    // Mirrored, to be read from below.
    let l: Loops = letters.iter().map(|l| l.iter().map(|p| DVec2::new(p.x - mid.x, mid.y - p.y)).collect()).collect();
    let l = crate::planar::tidy(&l, true);
    let at = w.spot(w.length() / 2.0);
    Ok(vec![prism(&at, &l, -2.0, 0.4, color)?])
}

fn own_piece(f: &Fields, own: &OwnShape, kinds: &[Lanes], tab: &Option<Loops>) -> Result<Manifold, String> {
    let mesh = unpack(&own.mesh)?;
    let mut all = to_manifold(&mesh)?;
    let sh = Shape { along: vec![], clear: vec![], always: false, tie: None, block: None, seat: vec![], seat_half: 0.0 };
    let mut ends = Ends { add: vec![], cut: vec![] };
    for (p, k) in own.ports.iter().zip(kinds) {
        let t = DVec3::new(p.yaw.to_radians().cos(), p.yaw.to_radians().sin(), 0.0);
        end(f, &Spot { p: p.pos, t, u: DVec3::Z, s: 0.0 }, k, tab, &sh, &mut ends)?;
    }
    if !ends.cut.is_empty() {
        all = all.difference(&join(ends.cut));
    }
    if !ends.add.is_empty() {
        ends.add.insert(0, all);
        all = join(ends.add);
    }
    Ok(all)
}

// ---- Shapes made by the user ----

/// The most triangles a piece made from a body can have.
pub const HEAVY: usize = 150_000;

pub fn pack(m: &TriMesh) -> String {
    use std::fmt::Write;
    let mut out = format!("{} ", m.positions.len());
    let mut hex = |b: &[u8]| b.iter().for_each(|b| _ = write!(out, "{b:02x}"));
    m.positions.iter().for_each(|p| hex(bytemuck::bytes_of(p)));
    m.colors.iter().for_each(|c| hex(&[crate::color::nearest(*c)]));
    m.tris.iter().for_each(|t| hex(bytemuck::cast_slice(t)));
    out
}

pub fn unpack(s: &str) -> Result<TriMesh, String> {
    let read = || -> Option<TriMesh> {
        let (n, rest) = s.split_once(' ')?;
        let n: usize = n.parse().ok()?;
        let bytes: Vec<u8> = rest.as_bytes().chunks_exact(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect::<Option<_>>()?;
        let (points, rest) = bytes.split_at_checked(n.checked_mul(12)?)?;
        let (colors, tris) = rest.split_at_checked(n)?;
        let positions: Vec<Vec3> = points.chunks_exact(12).map(bytemuck::pod_read_unaligned).collect();
        let tris: Vec<[u32; 3]> = tris.chunks_exact(12).map(bytemuck::pod_read_unaligned).collect();
        if tris.iter().flatten().any(|i| *i as usize >= n) {
            return None;
        }
        Some(TriMesh { rest: positions.clone(), positions, colors: colors.iter().map(|c| rgba(*c)).collect(), tris, mask: vec![] })
    };
    read().ok_or("The shape of this piece is damaged.".into())
}

// ---- Switches ----

/// A blade that closes one way or the other. Measured from the start of the piece.
#[derive(Clone, Copy, Debug)]
struct Blade {
    pivot: DVec2,
    long: f64,
    /// Half the width at the tip.
    tip: f64,
    /// Its direction when the first way is open, and when the second is.
    angles: [f64; 2],
    low: f64,
    high: f64,
    play: f64,
}

const BOSS: f64 = 2.8;
const STEM: f64 = 1.7;

/// The switches of a piece, and what stands in the way of others.
fn vanes(p: &Piece, s: &Solid) -> (Vec<Blade>, Vec<String>) {
    let simple = match p.kind {
        Kind::Junction { switch: true, .. } => true,
        Kind::Form { switch: true, .. } | Kind::Ways { switch: true, .. } => false,
        _ => return (vec![], vec![]),
    };
    let f = &s.fields;
    if !matches!(f.section, Section::Grooved | Section::Road | Section::Marble) || f.lanes > 1 {
        return (vec![], vec!["A switch needs a single lane with grooves, walls or a channel.".into()]);
    }
    let low = floor(f);
    if low < 2.4 {
        return (vec![], vec![format!("The bed is too thin for a switch. It needs {:.1} mm more.", 2.4 - low)]);
    }
    let home = frame(&s.routes[0].spots[0]);
    let ways: Vec<Route> = s.routes.iter().map(|r| Route { ends: r.ends, spots: seen_from(&home, &r.spots) }).collect();
    let (mut out, mut notes): (Vec<Blade>, Vec<String>) = (vec![], vec![]);
    for end in 0..s.centers.len() {
        // Everything that leaves from this end. Some ways arrive there.
        let mut from: Vec<(usize, Route)> = Vec::new();
        for (i, w) in ways.iter().enumerate() {
            let Some(e) = w.ends else { continue };
            if e[0] == end {
                from.push((i, w.clone()));
            }
            if e[1] == end {
                let l = w.length();
                let spots = w.spots.iter().rev().map(|q| Spot { t: -q.t, s: l - q.s, ..*q }).collect();
                from.push((i, Route { ends: None, spots }));
            }
        }
        if from.len() < 2 {
            continue;
        }
        // From left to right, a little further on.
        let probe = from.iter().map(|w| w.1.length()).fold(f64::MAX, f64::min) * 0.7;
        let start = from[0].1.spots[0];
        from.sort_by(|a, b| {
            let side = |w: &Route| (w.spot(probe).p - start.p).dot(start.left());
            side(&b.1).total_cmp(&side(&a.1))
        });
        for pair in from.windows(2) {
            let (l, r) = (&pair[0], &pair[1]);
            let blade = match blade(f, [&l.1, &r.1], l.0 < r.0, simple, low) {
                Ok(b) => b,
                Err(e) => {
                    notes.push(e);
                    continue;
                }
            };
            // Neither other track nor another switch may be where it is.
            let c = free_half(f) + BOSS + 0.3;
            let others = ways.iter().enumerate().filter(|w| w.0 != l.0 && w.0 != r.0);
            let blocked = others.map(|w| w.1).any(|w| {
                let n = (w.length() / 2.0).ceil().max(1.0) as usize;
                (0..=n).any(|i| w.spot(w.length() * i as f64 / n as f64).p.truncate().distance(blade.pivot) < c)
            });
            let room = section(&blade.room());
            if blocked || out.iter().any(|o| room.intersection(&section(&o.room())).area() > 0.01) {
                notes.push("There is no room for one of its switches. A longer piece, a larger radius or more room between the tracks can help.".into());
            } else {
                out.push(blade);
            }
        }
    }
    notes.dedup();
    (out, notes)
}

/// The switch between two ways from the same place: the one on the left, and
/// the one on the right.
fn blade(f: &Fields, ways: [&Route; 2], left_first: bool, simple: bool, low: f64) -> Result<Blade, String> {
    let c = free_half(f);
    let end = ways[0].length().min(ways[1].length());
    let apart = |k: f64| ways[0].spot(k).p.distance(ways[1].spot(k).p);
    let need = 2.0 * (c + BOSS + 0.7);
    let steps = 400;
    let Some(at) = (0..=steps).map(|i| end * i as f64 / steps as f64).find(|k| apart(*k) >= need) else {
        return Err("There is no room for a switch. Make the junction longer, or its angle larger.".into());
    };
    let pivot = ((ways[0].spot(at).p + ways[1].spot(at).p) / 2.0).truncate();
    // Short enough to be straight along a curve.
    let radius = if simple { f.radius } else { (at * at / (2.0 * need)).min(f.radius) };
    let long = (6.4 * radius).sqrt().min(at * 0.6).max(8.0);
    let tip = 0.6;
    let edge = c + tip + 0.4;
    let along = |way: usize, side: f64| (ways[way].spot(at - long).at(side, 0.0).truncate() - pivot).to_angle();
    // Lies beside the way that is open.
    let (left, right) = (along(0, -edge), along(1, edge));
    let angles = if left_first { [left, right] } else { [right, left] };
    let high = if f.section == Section::Grooved { f.height } else { f.height + f.rail };
    Ok(Blade { pivot, long, tip, angles, low, high, play: f.play.max(0.2) })
}

/// Whether a piece has switches, and room for each of them.
pub fn steers(track: &Track, piece: u32) -> bool {
    let solved = track.solve();
    let (Some(p), Some(s)) = (track.piece(piece), solved.piece(piece)) else { return false };
    let (blades, notes) = vanes(p, s);
    !blades.is_empty() && notes.is_empty()
}

/// The directions of the switches of a piece when one way is open, and when
/// the other is.
pub fn swing(track: &Track, piece: u32) -> Vec<[f64; 2]> {
    let solved = track.solve();
    let (Some(p), Some(s)) = (track.piece(piece), solved.piece(piece)) else { return vec![] };
    vanes(p, s).0.iter().map(|b| b.angles).collect()
}

impl Blade {
    /// The room it needs to swing, measured from its pivot.
    fn swept(&self) -> Loops {
        let more = 0.6;
        let [a, b] = self.angles;
        let sweep = crate::track::between(a.to_degrees(), b.to_degrees()).to_radians();
        let (from, sweep) = if sweep < 0.0 { (b, -sweep) } else { (a, sweep) };
        let far = self.long + self.tip + more;
        let side = ((self.tip + more) / far).asin();
        let mut l = vec![DVec2::ZERO];
        // Beside the wide end first, then along the tip.
        l.extend((0..=16).map(|i| DVec2::from_angle(from - side + (sweep + 2.0 * side) * i as f64 / 16.0) * far));
        let mut room = section(&vec![l]).union(&section(&vec![circle(DVec2::ZERO, BOSS + more)]));
        for k in 0..=8 {
            room = room.union(&section(&self.outline(from + sweep * k as f64 / 8.0, more)));
        }
        loops_of(&room)
    }

    fn room(&self) -> Loops {
        self.swept().into_iter().map(|l| l.into_iter().map(|p| p + self.pivot).collect()).collect()
    }

    /// The same as a hole, with one for its stem.
    fn space(&self, color: u8) -> Result<Manifold, String> {
        let base = Spot { p: self.pivot.extend(0.0), t: DVec3::X, u: DVec3::Z, s: 0.0 };
        let hole = prism(&base, &vec![circle(DVec2::ZERO, STEM + self.play)], -1.0, self.low + 0.5, color)?;
        Ok(prism(&base, &self.swept(), self.low, self.high + 3.0, color)?.union(&hole))
    }

    fn outline(&self, angle: f64, more: f64) -> Loops {
        let d = DVec2::from_angle(angle);
        let (a, b) = (BOSS + more, self.tip + more);
        // The straight sides touch both ends.
        let lean = ((a - b) / self.long).asin();
        let end = |c: DVec2, r: f64, from: f64, sweep: f64| (0..=12).map(move |i| c + DVec2::from_angle(angle + from + sweep * i as f64 / 12.0) * r);
        let s = FRAC_PI_2 - lean;
        vec![end(d * self.long, b, -s, 2.0 * s).chain(end(DVec2::ZERO, a, s, TAU - 2.0 * s)).collect()]
    }

    /// Along x, with its underside at zero.
    fn blade(&self) -> Result<Manifold, String> {
        let base = Spot { p: DVec3::ZERO, t: DVec3::X, u: DVec3::Z, s: 0.0 };
        let top = self.high - self.low - 0.6;
        let stem = prism(&base, &vec![circle(DVec2::ZERO, STEM)], 0.5 - self.low, 0.5, 1)?;
        Ok(prism(&base, &self.outline(0.0, 0.0), 0.0, top, 1)?.union(&stem))
    }
}

// ---- Supports ----

/// How far feet go into the ground plate.
fn sunk(t: &Track) -> f64 {
    let p = t.supports.plate;
    if p > 0.0 { (p - 0.8).clamp(0.0, 1.2) } else { 0.0 }
}

/// Half of how long the head of a support is.
fn set_thick(s: &Supports) -> f64 {
    s.size.max(8.0) / 2.0
}

fn foot(t: &Track) -> f64 {
    t.supports.size * 0.9 + 3.0
}

fn post_job(track: &Track, solved: &Solved, p: &Post, profile: &Option<Loops>) -> Job {
    let s = solved.piece(p.piece).unwrap();
    let f = s.fields.clone();
    // The bit of track that lies in it.
    let way = s.routes.iter().min_by(|a, b| {
        let far = |r: &Route| r.spot(p.spot.s).p.distance(p.spot.p);
        far(a).total_cmp(&far(b))
    }).unwrap();
    let l = way.length();
    let mut under = way.part((p.spot.s - 14.0).max(0.0), (p.spot.s + 14.0).min(l));
    // Goes straight on if the piece ends there.
    let n = under.len() - 1;
    let (a, b) = (under[0], under[n]);
    under[0].p -= a.t * 15.0;
    under[n].p += b.t * 15.0;
    let yaw = p.spot.t.y.atan2(p.spot.t.x);
    let home = Placement { pos: DVec3::new(p.spot.p.x, p.spot.p.y, 0.0), rot: DQuat::from_rotation_z(yaw), scale: 1.0 };
    let under = seen_from(&home, &under);
    let spot = seen_from(&home, &[p.spot])[0];
    // The ends of parts have blocks that are wider than the spine.
    let near = seams(track, s).into_iter().chain([0.0, l]).any(|k| (p.spot.s - k).abs() < connector_room(track, &f) + set_thick(&track.supports) + 1.0);
    let wide = near && f.connector != Connector::None;
    let set = track.supports;
    let (sunk, foot, apart) = (sunk(track), foot(track), p.apart);
    let key = Sum::new("support").text(&serde_json::to_string(&(&f, &set)).unwrap()).spots(&under).spots(&[spot]).num(apart).num(sunk).num(wide as u8 as f64).done();
    let profile = profile.clone();
    Job { slot: Slot::Support(p.piece, p.index as u16), place: home, key, make: Box::new(move || post(&f, &set, &under, &spot, apart, sunk, foot, wide, &profile)), lay: vec![DQuat::IDENTITY] }
}

#[allow(clippy::too_many_arguments)]
fn post(f: &Fields, set: &Supports, under: &[Spot], spot: &Spot, apart: f64, sunk: f64, foot: f64, wide: bool, profile: &Option<Loops>) -> Result<Manifold, String> {
    let mut sh = cross_section(f, profile)?;
    if wide {
        (sh.seat, sh.seat_half) = (vec![rect([-f.half() - f.play.max(0.2), f.half() + f.play.max(0.2)], [-0.15, f.height + 40.0])], f.half());
    }
    let color = set.color;
    let r = set.size / 2.0;
    let half = sh.seat_half + f.play.max(0.2) + 2.0;
    let lip = (deck(f) * 0.4).min(3.0);
    let thick = set_thick(set);
    let across = |loops: &Loops| {
        // A plate across the track, as thick as the column.
        let ends = [Spot { p: spot.p - spot.t * thick, ..*spot }, Spot { p: spot.p + spot.t * thick, ..*spot }];
        sweep(&ends, loops, color)
    };
    let v = DVec2::new;
    let column = |x: f64, top: f64| turned([DVec2::new(0.0, x); 2], &[(-sunk, foot), (1.6, foot), (1.6 + (foot - r) * 0.7, r), (top.max(2.0 + (foot - r) * 0.7), r)], color);
    let mut all = Vec::new();
    // How far the lower side hangs down.
    let drop = spot.left().z.abs() * half;
    if apart == 0.0 {
        // Widens at 45 degrees, so that it prints without support.
        let deep = (half - r).max(0.0);
        all.push(across(&vec![vec![v(-half, lip), v(-half, -2.5), v(-r.min(half), -2.5 - deep), v(r.min(half), -2.5 - deep), v(half, -2.5), v(half, lip)]])?);
        all.push(column(0.0, spot.p.z - 1.0)?);
    } else {
        all.push(across(&vec![rect([-half, half], [-3.0, lip])])?);
        let high = spot.p.z - 2.5 - drop;
        let beam = Spot { p: DVec3::new(0.0, 0.0, 0.0), t: DVec3::X, u: DVec3::Z, s: 0.0 };
        all.push(prism(&beam, &vec![rect([-r, r], [-apart - r, apart + r])], high - 6.0, high, color)?);
        all.push(prism(&beam, &vec![rect([-r, r], [-half * 0.7, half * 0.7])], high - 1.0, spot.p.z, color)?);
        for k in [1.0, -1.0] {
            all.push(column(k * apart, high - 1.0)?);
        }
    }
    let far = 400.0;
    let ground = Spot { p: DVec3::ZERO, t: DVec3::X, u: DVec3::Z, s: 0.0 };
    let below = prism(&ground, &vec![rect([-far, far], [-far, far])], -far, -sunk, color)?;
    let mut cut = vec![below];
    for one in separate(&sh.seat) {
        cut.push(sweep(under, &one, color)?);
    }
    Ok(join(all).difference(&join(cut)))
}

// ---- The ground plate ----

/// The plate in tiles that fit the bed: low and high corners.
fn tiles(track: &Track, solved: &Solved, posts: &[Post]) -> Vec<[DVec2; 2]> {
    let mut points: Vec<DVec2> = Vec::new();
    for p in &solved.pieces {
        for q in p.routes.iter().flat_map(|r| &r.spots) {
            points.extend([q.at(p.fields.half(), 0.0).truncate(), q.at(-p.fields.half(), 0.0).truncate()]);
        }
    }
    for p in posts {
        let side = p.spot.left().truncate().normalize_or(DVec2::Y) * p.apart;
        points.extend([p.spot.p.truncate() + side, p.spot.p.truncate() - side]);
    }
    let Some([a, b]) = bounds(&points) else { return vec![] };
    let edge = DVec2::splat(foot(track) + 4.0);
    let (a, b) = (a - edge, b + edge);
    let n = ((b - a) / (track.bed - EDGE)).ceil().max(DVec2::ONE);
    let step = (b - a) / n;
    if n.x * n.y > 60.0 {
        return vec![];
    }
    (0..n.y as usize).flat_map(|y| (0..n.x as usize).map(move |x| DVec2::new(x as f64, y as f64))).map(|k| [a + step * k, a + step * (k + 1.0)]).collect()
}

fn plate_jobs(track: &Track, solved: &Solved, posts: &[Post]) -> Vec<Job> {
    let (thick, deep, r, color) = (track.supports.plate, sunk(track), foot(track) + 0.25, track.supports.color);
    let feet: Vec<DVec2> = posts
        .iter()
        .flat_map(|p| {
            let side = p.spot.left().truncate().normalize_or(DVec2::Y) * p.apart;
            [p.spot.p.truncate() + side, p.spot.p.truncate() - side]
        })
        .collect();
    tiles(track, solved, posts)
        .into_iter()
        .enumerate()
        .map(|(i, [a, b])| {
            let holes: Vec<DVec2> = feet.iter().filter(|p| p.cmpgt(a - r).all() && p.cmplt(b + r).all()).map(|p| *p - a).collect();
            let size = b - a;
            let mut sum = Sum::new("plate").num(size.x).num(size.y).num(thick).num(r).num(color as f64);
            for h in &holes {
                sum = sum.num(h.x).num(h.y);
            }
            let make: Make = Box::new(move || {
                let at = Spot { p: DVec3::ZERO, t: DVec3::X, u: DVec3::Z, s: 0.0 };
                let base = prism(&at, &vec![rect([0.0, size.x], [0.0, size.y])], 0.0, thick, color)?;
                if deep <= 0.0 || holes.is_empty() {
                    return Ok(base);
                }
                let cut = holes.iter().map(|h| prism(&at, &vec![circle(*h, r)], thick - deep, thick + 1.0, color)).collect::<Result<Vec<_>, _>>()?;
                Ok(base.difference(&join(cut)))
            });
            Job { slot: Slot::Plate(i as u16), place: Placement::at(a.extend(-thick)), key: sum.done(), make, lay: vec![DQuat::IDENTITY] }
        })
        .collect()
}

// ---- Pins and the car ----

fn pins_job(track: &Track, solved: &Solved) -> Option<Job> {
    let mut at: Vec<(Spot, Fields, Vec<f64>)> = Vec::new();
    for (a, _) in &solved.joints {
        let p = solved.piece(a.0)?;
        if p.fields.connector != Connector::Pin || p.ends[a.1] == Gender::None {
            continue;
        }
        let end = p.end(a.1);
        let r = p.routes.iter().find_map(|r| r.ends.filter(|e| e.contains(&end)).map(|e| (r, e[0] == end)));
        at.extend(r.map(|(r, first)| {
            let side = if first == p.first(a.1) { 1.0 } else { -1.0 };
            (r.spots[if first { 0 } else { r.spots.len() - 1 }], p.fields.clone(), vec![p.off(a.1) * side])
        }));
    }
    for p in solved.pieces.iter().filter(|p| p.fields.connector == Connector::Pin) {
        at.extend(seams(track, p).into_iter().map(|k| (p.routes[0].spot(k), p.fields.clone(), p.fields.lanes_at())));
    }
    if at.is_empty() {
        return None;
    }
    let mut sum = Sum::new("pins");
    for (s, f, x) in &at {
        sum = sum.spots(&[*s]).text(&serde_json::to_string(&(f, x)).unwrap());
    }
    let make: Make = Box::new(move || {
        let mut all = Vec::new();
        for (s, f, lanes) in &at {
            let deep = scale(f) * 3.0 - 0.5;
            let ends = [Spot { p: s.p - s.t * deep, ..*s }, Spot { p: s.p + s.t * deep, ..*s }];
            for c in pin_spots(f, lanes) {
                all.push(sweep(&ends, &vec![circle(c, pin_size(f) / 2.0)], f.colors[0])?);
            }
        }
        Ok(join(all))
    });
    Some(Job { slot: Slot::Pins, place: Placement::default(), key: sum.done(), make, lay: vec![DQuat::IDENTITY] })
}

fn vehicle_job(track: &Track, solved: &Solved) -> Option<Job> {
    let v = track.vehicle;
    let long = |p: &&Solid| p.routes.first().is_some_and(|r| r.length() > v.base);
    let p = solved.pieces.iter().find(long).or(solved.pieces.iter().find(|p| !p.routes.is_empty())).filter(|_| v.on)?;
    let r = &p.routes[0];
    // Where the track is straightest.
    let (l, near) = (r.length(), (v.length / 2.0 + 3.0).min(r.length() / 2.0));
    let bend = |s: f64| r.spot((s - v.base / 2.0).max(0.0)).t.angle_between(r.spot((s + v.base / 2.0).min(l)).t);
    let places = (0..=40).map(|i| near + (l - 2.0 * near) * i as f64 / 40.0);
    let at = r.spot(places.min_by(|a, b| (bend(*a) + a / l * 0.01).total_cmp(&(bend(*b) + b / l * 0.01))).unwrap_or(near));
    let f = p.fields.clone();
    let at = Spot { p: at.at(f.lanes_at()[0], 0.0), ..at };
    let key = Sum::new("car").text(&serde_json::to_string(&(&f, &v)).unwrap()).done();
    Some(Job { slot: Slot::Vehicle, place: frame(&at), key, make: Box::new(move || car(&f, &v)), lay: vec![DQuat::IDENTITY] })
}

/// A simple car that stands on the track. Its wheels do not turn.
fn car(f: &Fields, v: &Vehicle) -> Result<Manifold, String> {
    let on = Spot { p: DVec3::ZERO, t: DVec3::X, u: DVec3::Z, s: 0.0 };
    let run = running(f);
    if f.section == Section::Marble {
        let r = (v.width / 2.0).min(f.gauge / 2.0 - 0.3);
        let n = 32;
        let low = 0.12f64;
        let profile: Vec<(f64, f64)> = (0..=n).map(|i| -FRAC_PI_2 + low + (PI - 2.0 * low) * i as f64 / n as f64).map(|a| (run + r * (1.0 + a.sin()), r * a.cos())).collect();
        return turned([DVec2::ZERO; 2], &profile, v.color);
    }
    let rounded = |x: f64, y: f64, r: f64| {
        let r = r.min(x * 0.45).min(y * 0.45);
        loops_of(&grow(&section(&vec![rect([r - x, x - r], [r - y, y - r])]), r, false))
    };
    let sunk = if f.section == Section::Grooved { f.height - run } else { 0.0 };
    let wheel = (v.height * 0.2).max(1.6).max(sunk + 2.0);
    let low = run + wheel * 1.1;
    let high = run + v.height;
    let (x, y) = (v.length / 2.0, v.width / 2.0);
    let waist = low + (high - low) * 0.55;
    let mut all = vec![prism(&on, &rounded(x, y, y * 0.3), low, waist, v.color)?];
    all.push(prism(&on, &rounded(x * 0.6, y * 0.85, y * 0.3), waist - 0.2, high, v.color)?);
    let disc = |x: f64, r: f64, y: [f64; 2]| -> Result<Manifold, String> {
        // Around an axle that runs from side to side.
        let ends = y.map(|y| Spot { p: DVec3::new(x, y, run + wheel + 0.05), t: DVec3::Y, u: DVec3::Z, s: 0.0 });
        sweep(&ends, &vec![circle(DVec2::ZERO, r)], 0)
    };
    for x in [v.base / 2.0, -v.base / 2.0] {
        for k in [1.0, -1.0] {
            let span = |a: f64, b: f64| if k > 0.0 { [a, b] } else { [-b, -a] };
            let (inner, outer) = match f.section {
                Section::Grooved => (f.gauge / 2.0 - f.rail / 2.0 + 0.7, f.gauge / 2.0 + f.rail / 2.0 - 0.7),
                Section::Road => (y - (v.width * 0.18).max(1.5), y),
                Section::Own => (f.gauge / 2.0 - 1.5, f.gauge / 2.0 + 1.5),
                _ => (rail_side(f) - head(f) / 2.0 - 0.4, rail_side(f) + head(f) / 2.0 + 0.4),
            };
            let railed = matches!(f.section, Section::Tube | Section::Box | Section::Wooden | Section::Flat);
            all.push(disc(x, wheel, span(if railed { inner + 0.35 - rim_room(f) } else { inner }, outer))?);
            if railed {
                // The rim that keeps it on the rails.
                let rim = (f.rail * 0.25).clamp(0.5, 1.5);
                all.push(disc(x, wheel + rim, span(inner - rim_room(f) - 0.7, inner + 0.4 - rim_room(f)))?);
            }
        }
        // Holds the wheels, and reaches up into the body.
        let hold = (wheel * 0.6).min(wheel - sunk - 0.4);
        all.push(disc(x, hold, [-y.max(rail_side(f)) + 0.5, y.max(rail_side(f)) - 0.5])?);
        let inside = match f.section {
            Section::Grooved => f.gauge / 2.0 - f.rail / 2.0 - 1.0,
            _ => (rail_side(f) - head(f) / 2.0 - 1.6).min(y - 1.0),
        }
        .max(1.0);
        let bottom = run + wheel + 0.05;
        all.push(prism(&Spot { p: DVec3::X * x, ..on }, &vec![rect([-hold, hold], [-inside, inside])], bottom, low + 0.5, v.color)?);
    }
    Ok(join(all))
}

// ---- What comes out ----

/// The box of a part when it is turned like this.
fn box_of(part: &Part, by: DQuat) -> Aabb {
    let q = by.as_quat();
    Aabb::of(part.vertices.iter().map(|v| q * v.position))
}

/// How a part lies best on the bed: flat, and as small as it can be.
fn lying(b: &Built) -> (DQuat, Aabb) {
    let mut best: Option<(f32, DQuat, Aabb)> = None;
    for (i, l) in b.lay.iter().enumerate() {
        let size = box_of(&b.part, *l).size();
        // On its underside unless that would be a lot taller.
        let cost = size.z * if i == 0 { 1.0 } else { 2.5 };
        if best.as_ref().is_some_and(|b| b.0 <= cost) {
            continue;
        }
        let turned = (0..12).map(|k| DQuat::from_rotation_z(PI * k as f64 / 12.0) * *l).map(|q| (q, box_of(&b.part, q)));
        let small = turned.min_by(|a, b| {
            let area = |x: &(DQuat, Aabb)| x.1.size().x * x.1.size().y;
            area(a).total_cmp(&area(b))
        });
        if let Some((q, own)) = small {
            best = Some((cost, q, own));
        }
    }
    best.map(|b| (b.1, b.2)).unwrap_or((DQuat::IDENTITY, b.part.bounds))
}

impl Parts {
    /// Where each part goes: in the track, or next to each other on the bed.
    pub fn places(&self, track: &Track) -> Vec<Placement> {
        let up = DVec3::Z * track.supports.plate;
        if !track.flat {
            return self.built.iter().map(|b| Placement { pos: b.place.pos + up, ..b.place }).collect();
        }
        let laid: Vec<(DQuat, Aabb)> = self.built.par_iter().map(lying).collect();
        let mut order: Vec<usize> = (0..laid.len()).collect();
        order.sort_by(|a, b| laid[*b].1.size().y.total_cmp(&laid[*a].1.size().y));
        const GAP: f32 = 4.0;
        let wide = laid.iter().map(|l| l.1.size().x).fold(track.bed as f32 - EDGE as f32, f32::max);
        let (mut at, mut row) = (Vec3::ZERO, 0f32);
        let mut out = vec![Placement::default(); laid.len()];
        for i in order {
            let (rot, b) = laid[i];
            let size = b.size();
            if at.x > 0.0 && at.x + size.x > wide {
                at = Vec3::new(0.0, at.y + row + GAP, 0.0);
                row = 0.0;
            }
            out[i] = Placement { pos: (at - b.min).as_dvec3(), rot, scale: 1.0 };
            at.x += size.x + GAP;
            row = row.max(size.y);
        }
        out
    }
}

fn rows(track: &Track, built: &[Built]) -> Vec<Row> {
    let mut seen: HashMap<usize, ([f64; 3], f64)> = HashMap::new();
    let mut out: Vec<(Row, i64)> = Vec::new();
    for b in built {
        let id = Arc::as_ptr(&b.part) as usize;
        let (size, volume) = *seen.entry(id).or_insert_with(|| {
            let mut s = lying(b).1.size().to_array().map(|v| (v as f64 * 10.0).round() / 10.0);
            if s[0] < s[1] {
                s.swap(0, 1);
            }
            (s, b.part.volume())
        });
        let name = track.slot_name(b.slot);
        let volume = volume.round() as i64;
        let near = |r: &(Row, i64)| r.0.name == name && (r.1 - volume).abs() <= 2 && r.0.size.iter().zip(&size).all(|(a, b)| (a - b).abs() < 0.35);
        match out.iter_mut().find(|r| near(r)) {
            Some((r, _)) => {
                r.count += 1;
                r.slots.push(b.slot);
            }
            None => out.push((Row { name, count: 1, size, slots: vec![b.slot] }, volume)),
        }
    }
    out.into_iter().map(|r| r.0).collect()
}
