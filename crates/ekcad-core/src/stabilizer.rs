//! Stabilizers for long keys: two housings with a slider each, the wire that
//! joins them, and a guide to bend that wire.

use crate::font;
use crate::geom::{Part, from_manifold};
use crate::keycap::{CROSS, stabilizer};
use crate::kit::block;
use crate::object::{Given, Maker, Preset, Setting};
use crate::parts::{loft, skin, slab};
use crate::planar::{Loops, area, bounds, loops_of, section, triangles};
use glam::{DVec2, DVec3};
use manifold3d::Manifold;
use std::f64::consts::{FRAC_PI_2, SQRT_2, TAU};

type Made = Result<Manifold, String>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Mount {
    Plate,
    Screws,
    Clips,
}

/// What a printer, a plate and a board ask for, in mm.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Fit {
    pub room: f64,
    pub cross: f64,
    pub clip: f64,
    pub wire: f64,
    pub wire_room: f64,
    pub snap: f64,
    pub plate: f64,
    pub board: f64,
}
impl Default for Fit {
    fn default() -> Self {
        Self { room: 0.2, cross: 1.1, clip: 0.25, wire: 1.6, wire_room: 0.1, snap: 0.15, plate: 1.5, board: 1.6 }
    }
}

// ---- Sizes ----

/// Where the wire turns, across the key and above the board.
const AXIS: DVec2 = DVec2::new(-7.94, 1.6);
/// From there to the end of its legs, and how steep they are at rest.
const LEG: f64 = 11.3;
const REST: f64 = 33.0;
/// How round the wire is bent, at its middle. The guide has the same for any wire on its inside.
const BEND: f64 = 1.55;
const INSIDE: f64 = 1.0;
/// Half of what a housing and its shaft take up along the key.
const OUTER: f64 = 3.25;
const SHAFT: f64 = 2.4;
/// Half the shaft across the key, and half the opening on top that holds the slider.
const DEEP: f64 = 4.2;
const MOUTH: f64 = 3.0;
/// Where that opening starts, and the top of every housing.
const STEP: f64 = 6.0;
const TOP: f64 = 7.0;
/// The slider at rest: its foot, the top of its skirt, and where the cap sits.
const FOOT: f64 = 4.3;
const SKIRT: f64 = 5.4;
const SHOULDER: f64 = 11.3;
const CROSS_HIGH: f64 = 3.6;
/// Broken edges, because a first layer spreads.
const BED: f64 = 0.3;
/// Holes for an M2 screw that cuts its own thread, as the case has them.
const SCREW: f64 = 1.8;
const SCREW_DEEP: f64 = 3.6;
/// Where the board has its holes, and how wide they are.
const BIG: [f64; 2] = [-8.255, 4.0];
const SMALL: [f64; 2] = [6.985, 3.05];
/// Half the slit in the pin that goes into the small one.
const SLIT: f64 = 0.5;
/// How far bodies go into each other that become one, and past what they cut.
const INTO: f64 = 0.01;

impl Fit {
    fn half_wire(&self) -> f64 {
        self.wire / 2.0
    }
    /// Half the space that a housing has for the wire.
    fn groove(&self) -> f64 {
        self.half_wire() + 0.1
    }
    /// Half the slot that a leg goes through.
    fn slot(&self) -> f64 {
        self.half_wire() + 0.35
    }
    /// How high the front edge is that the wire snaps past, below its middle on a board.
    fn nose(&self) -> f64 {
        AXIS.y - self.groove() - 0.1 + SQRT_2 * (self.wire / 2.0 - self.snap)
    }
}

// ---- Simple shapes ----

fn cube(a: [f64; 3], b: [f64; 3], color: u8) -> Made {
    slab(block(DVec2::new(a[0], a[1]), DVec2::new(b[0], b[1])), a[2], b[2], color)
}
/// An outline across the key, as y and z, made thick along the key.
fn along(x: [f64; 2], outline: &[(f64, f64)], color: u8) -> Made {
    let mut l: Vec<DVec2> = outline.iter().map(|p| DVec2::from(*p)).collect();
    if area(&l) < 0.0 {
        l.reverse();
    }
    let rings = x.map(|x| l.iter().map(|p| DVec3::new(x, p.x, p.y)).collect());
    let ends = triangles(&vec![l.clone()]);
    skin(&rings, &[l.len()], &ends, &ends, color)
}
fn circle(at: DVec2, r: f64, sides: usize) -> Vec<DVec2> {
    (0..sides).map(|i| at + DVec2::from_angle(i as f64 * TAU / sides as f64) * r).collect()
}
fn post(y: f64, r: f64, z: [f64; 2], color: u8) -> Made {
    slab(vec![circle(DVec2::new(0.0, y), r, 48)], z[0], z[1], color)
}
/// A body around the middle: heights, each with half its size there.
fn stack(slices: &[(f64, DVec2)], color: u8) -> Made {
    loft(&slices.iter().map(|(z, h)| (*z, block(-*h, *h))).collect::<Vec<_>>(), color)
}
fn joined(list: &[Manifold]) -> Manifold {
    Manifold::batch_union(list)
}
fn checked(m: Manifold) -> Made {
    m.status().map_err(|e| format!("These shapes could not be combined: {e}"))?;
    Ok(m)
}

/// A wire along a flat path. Each point has the direction the wire runs in there.
fn tube(path: &[(DVec2, DVec2)], r: f64, color: u8) -> Made {
    const SIDES: usize = 24;
    let ring = |(p, way): &(DVec2, DVec2)| -> Vec<DVec3> {
        let side = way.perp().extend(0.0);
        circle(DVec2::ZERO, r, SIDES).iter().map(|c| p.extend(0.0) + side * c.x + DVec3::Z * c.y).collect()
    };
    let rings: Vec<_> = path.iter().map(ring).collect();
    let ends = triangles(&vec![circle(DVec2::ZERO, r, SIDES)]);
    skin(&rings, &[SIDES], &ends, &ends, color)
}
/// Part of a path: a bend to the left around a point, between two directions in degrees.
fn bend(center: DVec2, r: f64, [from, to]: [f64; 2]) -> impl Iterator<Item = (DVec2, DVec2)> {
    (0..=8).map(move |i| {
        let out = DVec2::from_angle((from + (to - from) * i as f64 / 8.0).to_radians());
        (center + out * r, out.perp())
    })
}
/// Both legs and the bar between them, with its middle at 0.
fn finished(half: f64, r: f64) -> Vec<(DVec2, DVec2)> {
    let mut path = vec![(DVec2::new(-half, LEG), DVec2::NEG_Y)];
    path.extend(bend(DVec2::new(r - half, r), r, [180.0, 270.0]));
    path.extend(bend(DVec2::new(half - r, r), r, [270.0, 360.0]));
    path.push((DVec2::new(half, LEG), DVec2::Y));
    path
}

// ---- The parts ----

/// One side, around its stem. z = 0 is the top of the board, and the wire is at -y.
pub(crate) fn housing(m: Mount, f: &Fit, color: u8) -> Made {
    if m == Mount::Plate { in_plate(f, color) } else { on_board(m, f, color) }
}

/// What is cut from both kinds of housings: the shaft for the slider, and space for the leg.
fn shaft(low: f64, f: &Fit, color: u8) -> Result<Vec<Manifold>, String> {
    let s = f.slot();
    let (mouth, deep) = (DVec2::new(SHAFT, MOUTH), DVec2::new(SHAFT, DEEP));
    let rim = stack(&[(TOP - BED, mouth), (TOP, mouth + BED)], color)?;
    Ok(vec![
        cube([-SHAFT, -DEEP, -1.0], [SHAFT, DEEP, STEP], color)?,
        cube([-SHAFT, -MOUTH, -1.0], [SHAFT, MOUTH, TOP + 1.0], color)?,
        stack(&[(low, deep + BED), (low + BED, deep)], color)?,
        // Over the leg the ring on top is thin already.
        rim.difference(&cube([-s, -DEEP, STEP], [s, 0.0, TOP + 1.0], color)?),
        along([-s, s], &[(-4.21, 5.5), (-4.21, 5.85), (-2.99, 6.55), (-2.99, 5.5)], color)?,
    ])
}

/// Goes into the plate from below, and is printed on its foot.
fn in_plate(f: &Fit, color: u8) -> Made {
    let yz = |half: f64, l: &[(f64, f64)]| along([-half, half], l, color);
    let (y, z, g, s) = (AXIS.x, AXIS.y, f.groove(), f.slot());
    let foot = 5.0 - f.plate - 0.1;
    let lip = 2.0 * z - f.nose();
    // The roof above the wire is where y + z is this.
    let roof = y + z + SQRT_2 * f.half_wire() + 0.1;
    let (front, back, floor) = (y - g, y + g, z - g);
    let body = joined(&[
        yz(OUTER, &[(-9.7, 0.1), (6.5, 0.1), (6.5, foot), (5.35, foot), (5.35, TOP), (-6.45, TOP), (-6.45, foot), (-9.7, foot)])?,
        yz(OUTER, &[(-6.4, 4.95), (-7.0, 5.6), (-7.0, 6.1), (-6.4, 6.7)])?,
    ]);
    // The spring at the back moves in a slot, whose lower edge must not catch the slider.
    let spring = joined(&[cube([-1.6, 4.0, 1.0], [1.6, 8.0, 8.0], color)?, yz(1.6, &[(4.19, 0.49), (4.7, 1.0), (4.7, 1.01), (4.19, 1.01)])?]);
    let mut cuts = shaft(0.1, f, color)?;
    cuts.extend([
        yz(5.0, &[(back, floor), (back, roof - back), (roof - foot, foot), (roof - foot, 4.2), (-10.5, 4.2), (-10.5, lip), (front, lip), (front, floor)])?,
        // More space where the wire is bent.
        yz(1.8, &[(back + 0.2, floor), (back + 0.2, roof - back), (roof - foot + 0.2, foot), (front + 0.2, foot), (front + 0.2, floor)])?,
        relief(f, color)?,
        yz(s, &[(-10.5, floor), (-10.5, foot + 0.2), (-7.9, foot + 0.2), (-7.9, 3.1), (-4.1, 5.85), (-4.1, floor)])?,
        spring.difference(&cube([-3.0, 2.9, STEP], [3.0, 4.5, TOP], color)?),
    ]);
    let out = 5.7 + f.clip;
    let tongue = yz(1.2, &[(4.7, 0.5), (5.5, 0.5), (5.5, 5.0), (out, 5.45), (out, 5.6), (5.5, 6.4), (4.7, 6.4)])?;
    checked(body.difference(&joined(&cuts)).union(&tongue))
}

fn relief(f: &Fit, color: u8) -> Made {
    let (back, g) = (AXIS.x + f.groove(), f.groove());
    cube([-1.8, back - INTO, AXIS.y - g], [1.8, back + 0.2, AXIS.y + g], color)
}

/// Stands on the board and is printed on its top.
fn on_board(m: Mount, f: &Fit, color: u8) -> Made {
    let yz = |half: f64, l: &[(f64, f64)]| along([-half, half], l, color);
    let (y, z, g, t) = (AXIS.x, AXIS.y, f.groove(), f.board);
    let (front, back, nose) = (y - g, y + g, f.nose());
    // Where the sloped seat of the wire meets the board.
    let seat = y - z + SQRT_2 * f.half_wire() + 0.1;
    let body = yz(OUTER, &[(-9.9, 0.0), (-9.9, 2.6), (-5.5, TOP), (5.5, TOP), (8.8, 3.7), (8.8, 0.0)])?;
    let mut cuts = shaft(0.0, f, color)?;
    cuts.extend([
        yz(5.0, &[(-10.5, -1.0), (-10.5, nose), (front, nose), (front, z + g), (back, z + g), (back, -1.0)])?,
        relief(f, color)?,
        yz(f.slot(), &[(-10.5, 0.7), (-10.5, 3.1), (-7.9, 3.1), (-4.1, 5.85), (-4.1, 0.7)])?,
    ]);
    if m == Mount::Screws {
        cuts.push(post(SMALL[0], SCREW / 2.0, [-1.0, SCREW_DEEP], color)?);
    } else {
        cuts.push(cube([-2.0, 5.3, -1.0], [2.0, 9.5, 2.5], color)?);
    }
    let mut all = vec![body.difference(&joined(&cuts))];
    for x in [[1.4, OUTER], [-OUTER, -1.4]] {
        all.push(along(x, &[(back + INTO, back + INTO - seat), (seat, 0.0), (back + INTO, 0.0)], color)?);
    }

    // The seat goes on through the large hole and hooks under the board.
    all.push(yz(1.6, &[(seat + 0.7, 0.7), (seat, 0.0), (seat - INTO, -INTO), (-6.6, -INTO), (-6.6, 0.7)])?);
    let low = -t - 0.1;
    let peg = post(BIG[0], 1.85, [low, INTO], color)?.intersection(&yz(1.6, &[(seat, INTO), (-10.0, low), (-6.45, low), (-6.45, INTO)])?);
    let hook = yz(1.2, &[(-10.0, low + INTO), (-10.75, low), (-10.75, low - 0.4), (-10.15, low - 1.0), (-9.0, low - 1.0), (-7.6, low + INTO)])?;
    let behind = yz(3.0, &[(-6.0, -0.4), (-6.0, -4.0), (-9.2, -4.0), (-9.2, low - 1.1), (-7.6, low), (-6.45, -0.4)])?;
    all.push(peg.union(&hook).difference(&behind));

    if m == Mount::Clips {
        // Its halves bend towards each other. They get no smaller across the key,
        // so their barbs only reach to the sides.
        for side in [-1.0, 1.0] {
            let ring = |out: f64, r: f64| vec![circle(DVec2::new(side * out, SMALL[0]), r, 48)];
            let pin = loft(&[(low - 1.0, ring(0.0, 1.25)), (low - 0.25, ring(f.clip, 1.5)), (low + 0.05, ring(0.0, 1.45)), (2.5 + INTO, ring(0.0, 1.45))], color)?;
            let half = [side * SLIT, side * 3.0];
            all.push(pin.intersection(&cube([half[0].min(half[1]), SMALL[0] - 1.36, -9.0], [half[0].max(half[1]), SMALL[0] + 1.36, 3.0], color)?));
        }
    }
    checked(joined(&all))
}

/// At rest, in the same frame.
pub(crate) fn slider(f: &Fit, color: u8) -> Made {
    sliding(f, 0, color)
}
/// With this many marks in its back, to tell one from another.
fn sliding(f: &Fit, marks: usize, color: u8) -> Made {
    let skirt = DVec2::new(SHAFT - f.room, DEEP - f.room);
    let body = DVec2::new(SHAFT - f.room, MOUTH - f.room);
    let (long, thin) = ((CROSS[0] - 0.15) / 2.0, f.cross / 2.0);
    let high = [SHOULDER - INTO, SHOULDER + CROSS_HIGH];
    let all = joined(&[
        stack(&[(FOOT, skirt - BED), (FOOT + BED, skirt), (SKIRT, skirt)], color)?,
        stack(&[(FOOT + BED, body), (SHOULDER, body)], color)?,
        stack(&high.map(|z| (z, DVec2::new(long, thin))), color)?,
        stack(&high.map(|z| (z, DVec2::new(thin, long))), color)?,
    ]);
    // The leg lies between two edges, a little apart so that it has the same room at any angle.
    let (steep, half) = (REST.to_radians(), f.half_wire() + f.wire_room / 2.0);
    let (at, slope) = (0.29, 40f64.to_radians().tan());
    let low = AXIS.y + (at - AXIS.x) * steep.tan() - half / steep.cos();
    let up = AXIS.y + (-at - AXIS.x) * steep.tan() + half / steep.cos();
    let w = f.half_wire() + 0.2;
    let window = [(5.0, low), (at, low), (at - 3.0, low - 3.0 * slope), (-5.0, low - 3.0 * slope), (-5.0, up), (-at, up), (1.9 - at, up + 1.9 * slope), (5.0, up + 1.9 * slope)];
    let mut cuts = vec![along([-w, w], &window, color)?];
    for i in 0..marks {
        let x = (i as f64 - (marks as f64 - 1.0) / 2.0) * 1.2;
        cuts.push(cube([x - 0.3, body.y - 0.4, 9.5], [x + 0.3, body.y + 1.0, SHOULDER + 1.0], color)?);
    }
    checked(all.difference(&joined(&cuts)))
}

/// Around the middle of the key, at rest.
pub(crate) fn wire(half: f64, f: &Fit, color: u8) -> Made {
    lying(half, f, REST, color)
}
/// With its legs this steep.
fn lying(half: f64, f: &Fit, steep: f64, color: u8) -> Made {
    checked(tube(&finished(half, BEND), f.half_wire(), color)?.rotate(steep, 0.0, 0.0).translate(0.0, AXIS.x, AXIS.y))
}

/// The bend of the guide at the middle of the wire, and from its start to the end of a leg.
fn bends(f: &Fit) -> (f64, f64) {
    let r = INSIDE + f.half_wire();
    (r, LEG - r + r * FRAC_PI_2)
}
/// The straight wire to cut for one key.
pub(crate) fn cut_length(half: f64, f: &Fit) -> f64 {
    let (r, tail) = bends(f);
    2.0 * (half - r + tail)
}

/// The least and the most room around a slider that can be set.
const ROOM: [f64; 2] = [0.05, 0.5];
/// The room of the sliders in the test of the fit, the tightest first.
fn tries(room: f64) -> [f64; 3] {
    [-0.07, 0.0, 0.07].map(|more| (room + more).clamp(ROOM[0], ROOM[1]))
}

/// How high the guide is, and where its grooves have their floor.
const GUIDE: f64 = 6.0;
const FLOOR: f64 = GUIDE - 2.0;

/// For these keys: how long in units, and half the way between their stems. Lies on z = 0.
/// The bar of a wire lies along x, with one leg at 0 and the other in the slot for the key.
pub(crate) fn guide(spans: &[(f64, f64)], f: &Fit, color: u8) -> Made {
    let mut slots: Vec<(f64, f64)> = vec![];
    let mut sorted = spans.to_vec();
    sorted.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.total_cmp(&b.0)));
    for (units, half) in sorted {
        // Keys of several lengths have the same wire. The shortest gives the number.
        if slots.last().is_none_or(|s| 2.0 * half - s.1 > 0.1) {
            slots.push((units, 2.0 * half));
        }
    }
    let last = slots.last().ok_or("There is no wire to bend.")?.1;
    let (r, tail) = bends(f);
    let g = f.half_wire() + 0.1;
    let (stop, end) = (r - tail, last + 6.0);
    let groove = |l: &[(f64, f64)]| slab(vec![l.iter().map(|p| DVec2::from(*p)).collect()], FLOOR, GUIDE + 1.0, color);
    let mut cuts = vec![
        // The straight wire lies here, from the stop out through the other end.
        cube([stop, -g, FLOOR], [end + 1.0, g, GUIDE + 1.0], color)?,
        // Space to swing the leg around, further than it stays bent. A wall stays at the stop.
        groove(&[(stop, -g), (r, -g), (r, r), (r + 2.2, r + 2.6), (5.2, 20.0), (-20.0, 20.0), (-20.0, g + 0.2), (stop, g + 0.2)])?,
        // The screw that the wire is bent around.
        slab(vec![circle(DVec2::splat(r), SCREW / 2.0, 48)], FLOOR - 3.5, GUIDE + 1.0, color)?,
    ];
    for (_, at) in &slots {
        cuts.push(cube([at - g, -g, FLOOR], [at + g, 20.0, GUIDE + 1.0], color)?);
        // Round, for the inside of the bend.
        let (x, r) = (at - g, 1.2);
        let round = (0..=8).map(|i| DVec2::from_angle(-FRAC_PI_2 * i as f64 / 8.0) * r + DVec2::new(x - r, g + r)).map(|p| (p.x, p.y));
        let corner: Vec<_> = [(x - r, g - 0.1), (x + 0.1, g - 0.1), (x + 0.1, g + r)].into_iter().chain(round).collect();
        cuts.push(groove(&corner)?);
    }
    let mut all = vec![cube([stop - 3.0, -5.0, 0.0], [end, 15.0, GUIDE], color)?.difference(&joined(&cuts))];
    // Its number stands behind each slot, along it.
    for (i, (units, at)) in slots.iter().enumerate() {
        let from = at + g;
        let to = slots.get(i + 1).map_or(end, |s| s.1 - g);
        let size = (to - from - 0.7).min(3.2);
        let loops = number(*units, size)?;
        let Some([low, high]) = bounds(loops.iter().flatten()) else { continue };
        let by = DVec2::new(from + (to - from).min(size + 1.4) / 2.0, (g + 1.2 + 15.0) / 2.0) - (low + high) / 2.0;
        let loops = loops.into_iter().map(|l| l.into_iter().map(|p| p + by).collect()).collect();
        all.push(slab(loops, GUIDE - 0.4, GUIDE + 0.4, color)?);
    }
    checked(joined(&all))
}
/// Digits that are read from the right.
fn number(units: f64, size: f64) -> Result<Loops, String> {
    let lines = font::lines(&plain(units), "Arial Bold", size, 0.0)?;
    let loops = lines.iter().flat_map(|l| &l.0).flat_map(|g| g.loops.iter().map(move |l| l.iter().map(|p| (*p + DVec2::X * g.x).perp()).collect())).collect();
    Ok(loops_of(&section(&loops)))
}

/// Between things that are printed together.
const GAP: f64 = 4.0;

/// Housings and as many sliders in rows on z = 0, as they are printed.
pub(crate) fn flat(count: usize, m: Mount, housing: &Manifold, slider: &Manifold) -> [Manifold; 2] {
    let housing = if m == Mount::Plate { housing.clone() } else { housing.rotate(180.0, 0.0, 0.0) };
    let housings = rows(&vec![housing; count], 0.0);
    let sliders = rows(&vec![slider.clone(); count], spread(&housings)[1].y + GAP);
    [housings, sliders]
}
/// The smallest and the largest corner of a body.
fn spread(m: &Manifold) -> [DVec3; 2] {
    m.bounding_box().map_or([DVec3::ZERO; 2], |b| [b.min().into(), b.max().into()])
}
/// The same body several times on z = 0, from x = 0 and this y on.
fn rows(list: &[Manifold], y: f64) -> Manifold {
    const ACROSS: usize = 8;
    let Some([low, high]) = list.first().map(spread) else { return Manifold::empty() };
    let step = high - low + GAP;
    let at = |(i, m): (usize, &Manifold)| m.translate((i % ACROSS) as f64 * step.x - low.x, y + (i / ACROSS) as f64 * step.y - low.y, -low.z);
    joined(&list.iter().enumerate().map(at).collect::<Vec<_>>())
}

// ---- The maker ----

const HOUSINGS: &str = "Housings";
const SLIDERS: &str = "Sliders";
const WIRES: &str = "Wires";
const GUIDES: &str = "Bending guide";
const PLATE: &str = "Piece of a plate";
const BOARD: &str = "Piece of a board";

pub fn maker() -> Maker {
    let (keys, fit, wire, print, color) = ("Keys", "Fit", "Wire", "Printing", "Colors");
    Maker {
        key: "stabilizer",
        name: "Stabilizers",
        about: "Holders that keep long keys level, with a guide to bend their wire",
        place: "keyboard",
        settings: vec![
            Setting::text(keys, "keys", "Long keys, in units, with spaces between", "2 2.25 2.25 2.75 6.25", 80),
            Setting::choice(keys, "mount", "Held", &[("plate", "Clipped into the plate"), ("screws", "On the board, with screws"), ("clips", "On the board, with clips")]),
            Setting::length(keys, "plate", "Plate where it clips in", "1.5", [1.2, 1.6]).when("mount", &["plate"]),
            Setting::length(keys, "board", "Thickness of the board", "1.6", [1.0, 2.0]).when("mount", &["screws", "clips"]),
            Setting::length(fit, "room", "Room around the slider", "0.2", ROOM),
            Setting::length(fit, "cross", "Thickness of the cross", "1.1", [0.9, 1.3]),
            Setting::length(fit, "clip", "How far the clips reach", "0.25", [0.0, 0.5]).when("mount", &["plate", "clips"]),
            Setting::length(wire, "wire", "Thickness of the wire", "1.6", [1.4, 1.8]),
            Setting::length(wire, "wireRoom", "Room around the wire in the slider", "0.1", [0.0, 0.3]),
            Setting::length(wire, "snap", "How firmly the wire snaps in", "0.15", [0.0, 0.4]),
            Setting::choice(print, "show", "Show it", &[("print", "Side by side, for printing"), ("together", "Put together"), ("test", "A test of the fit")]),
            Setting::color(color, "color", "Housings", 0, &[HOUSINGS, PLATE, BOARD]),
            Setting::color(color, "sliders", "Sliders", 5, &[SLIDERS]),
            Setting::color(color, "guide", "Bending guide and wires", 1, &[GUIDES, WIRES]),
        ],
        presets: vec![
            Preset::new("Filament printer", &[("room", "0.2".into()), ("wireRoom", "0.1".into()), ("snap", "0.15".into()), ("clip", "0.25".into())]),
            Preset::new("Resin printer", &[("room", "0.1".into()), ("wireRoom", "0.05".into()), ("snap", "0.1".into()), ("clip", "0.2".into())]),
        ],
        pieces: |g| match g.text("show") {
            "together" => vec![HOUSINGS, SLIDERS, WIRES],
            "test" => vec![HOUSINGS, if mount(g) == Mount::Plate { PLATE } else { BOARD }, SLIDERS, GUIDES],
            _ => vec![HOUSINGS, SLIDERS, GUIDES],
        },
        build,
    }
}

fn mount(g: &Given) -> Mount {
    match g.text("mount") {
        "screws" => Mount::Screws,
        "clips" => Mount::Clips,
        _ => Mount::Plate,
    }
}

/// Lengths in units, with half the way between the stems of each.
fn long_keys(text: &str) -> Result<Vec<(f64, f64)>, String> {
    let one = |x: &str| {
        let units = x.parse::<f64>().ok().filter(|u| *u > 0.0 && *u <= 10.0);
        let units = units.ok_or_else(|| format!("“{x}” is not the length of a key. Write numbers with spaces between, such as 2 2.25 6.25."))?;
        Ok((units, stabilizer(units).ok_or_else(|| format!("A key of {} units needs no stabilizer. They start at 2 units.", plain(units)))?))
    };
    let keys = text.split_whitespace().map(one).collect::<Result<Vec<_>, String>>()?;
    match keys.len() {
        0 => Err("Write the length of at least one key.".into()),
        1..=12 => Ok(keys),
        _ => Err("At most 12 keys at once.".into()),
    }
}

/// A number without zeros at its end.
fn plain(v: f64) -> String {
    format!("{}", (v * 1000.0).round() / 1000.0)
}

/// The wires to cut, the shortest first: "4 × 44.9 mm, 1 × 121.1 mm".
pub(crate) fn wires(halves: &[f64], f: &Fit) -> String {
    let mut all: Vec<String> = vec![];
    let mut sorted = halves.to_vec();
    sorted.sort_by(f64::total_cmp);
    for same in sorted.chunk_by(|a, b| (a - b).abs() < 0.05) {
        all.push(format!("{} × {:.1} mm", same.len(), cut_length(same[0], f)));
    }
    all.join(", ")
}
/// How long the screws are that hold a housing on a board this thick. With a
/// washer they never reach the end of their hole.
pub(crate) fn screw_long(board: f64) -> f64 {
    (board + 0.3 + SCREW_DEEP - 0.1 + 1e-6).floor()
}

/// A flat piece with the holes for one housing, to try it.
fn sample(m: Mount, f: &Fit, color: u8) -> Made {
    let (x, y) = (11.0, [-13.5, 12.5]);
    let all = |thick: f64| cube([-x, y[0], 0.0], [x, y[1], thick], color);
    let hole = |a: [f64; 2], b: [f64; 2]| cube([a[0], a[1], -1.0], [b[0], b[1], 9.0], color);
    let (body, holes) = if m == Mount::Plate {
        // The same holes as in the plate of a case.
        (all(f.plate)?, [hole([-3.375, -6.6], [3.375, 5.7])?, hole([-1.65, -8.0], [1.65, 0.0])?, hole([0.0, -0.51], [4.2, 2.45])?].to_vec())
    } else {
        (all(f.board)?, [BIG, SMALL].map(|[y, wide]| post(y, wide / 2.0, [-1.0, 9.0], color)).into_iter().collect::<Result<_, _>>()?)
    };
    checked(body.difference(&joined(&holes)))
}

fn build(g: &Given) -> Result<(Vec<Part>, Vec<String>), String> {
    let keys = long_keys(g.text("keys"))?;
    let m = mount(g);
    let start = Fit::default();
    // A setting that does not matter now is 0.
    let on = |key: &str, matters: bool, or: f64| if matters { g.number(key) } else { or };
    let f = Fit {
        room: g.number("room"),
        cross: g.number("cross"),
        clip: on("clip", m != Mount::Screws, start.clip),
        wire: g.number("wire"),
        wire_room: g.number("wireRoom"),
        snap: g.number("snap"),
        plate: on("plate", m == Mount::Plate, start.plate),
        board: on("board", m != Mount::Plate, start.board),
    };
    let [color, sliders, second] = ["color", "sliders", "guide"].map(|k| g.color(k));
    let holder = housing(m, &f, color)?;
    let bending = "To bend a wire, lay it into the guide against the stop. Turn in an M2 screw, 6 mm or longer, of hardened steel. Bend the end around it with pliers. Take the screw out, turn the wire over, lay the finished leg into the slot for the key, put the screw back and bend the other end. Wear eye protection.";
    let cut = |halves: &[f64]| format!("Cut the wires from {} mm spring steel: {}. Bought wires for the same keys fit too.", plain(f.wire), wires(halves, &f));
    let halves: Vec<f64> = keys.iter().map(|k| k.1).collect();

    let (bodies, notes) = match g.text("show") {
        "together" => {
            // One key behind the other, all as they are on a board.
            let row = |i: usize| ((keys.len() - 1) as f64 / 2.0 - i as f64) * 24.0;
            let both = |one: &Manifold| {
                let at = |(i, half): (usize, &f64)| [-half, *half].map(|x| one.translate(x, row(i), 0.0));
                joined(&halves.iter().enumerate().flat_map(at).collect::<Vec<_>>())
            };
            let bent = halves.iter().enumerate().map(|(i, half)| Ok(wire(*half, &f, second)?.translate(0.0, row(i), 0.0))).collect::<Result<Vec<_>, String>>()?;
            (vec![both(&holder), both(&slider(&f, sliders)?), joined(&bent)], vec![])
        }
        "test" => {
            let rooms = tries(f.room);
            let tries = rooms.iter().enumerate().map(|(i, room)| sliding(&Fit { room: *room, ..f }, i + 1, sliders)).collect::<Result<Vec<_>, _>>()?;
            let [one_groove, two, three] = rooms.map(plain);
            // The shortest wire is the hardest to bend.
            let short = *keys.iter().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
            let [one, _] = flat(1, m, &holder, &tries[0]);
            let list = vec![one, sample(m, &f, color)?, rows(&tries, 0.0), guide(&[short], &f, second)?];
            let notes = vec![
                format!("Try the slider with one groove first; it is the tightest. Take the first one that falls by itself, and set its room: {one_groove} mm for one groove, {two} mm for two, {three} mm for three. If the cross is loose in a cap, make it thicker."),
                cut(&[short.1]),
                bending.into(),
            ];
            (side_by_side(list), notes)
        }
        _ => {
            let [housings, slide] = flat(2 * keys.len(), m, &holder, &slider(&f, sliders)?);
            let list = vec![housings, slide, guide(&keys, &f, second)?];
            let mut notes = vec!["Print the fit test first. It shows which room your printer needs.".into(), cut(&halves), bending.into()];
            notes.push(match m {
                Mount::Plate => "Put slider and wire in first. Then push both housings into the plate from below, wire side first, before the board goes on.".into(),
                Mount::Screws => format!("Put slider and wire in first. Then hook the wire side into the large holes and fix the other side from below with M2 × {} screws and washers.", screw_long(f.board)),
                Mount::Clips => "Put slider and wire in first. Then hook the wire side into the large holes and press the other side in. Print them in a tough material; PLA may break.".into(),
            });
            if m != Mount::Plate {
                notes.push("A plate above them needs openings of 7.2 × 19.3 mm. A case made here has them.".into());
            }
            (side_by_side(list), notes)
        }
    };
    let parts = bodies.iter().map(|b| Part::mesh(from_manifold(&checked(b.clone())?)?, None)).collect::<Result<_, _>>()?;
    Ok((parts, notes))
}

/// From the front to the back, with their middles in one line and all of it around 0.
fn side_by_side(list: Vec<Manifold>) -> Vec<Manifold> {
    let sizes: Vec<_> = list.iter().map(spread).collect();
    let deep: f64 = sizes.iter().map(|[a, b]| b.y - a.y + GAP).sum::<f64>() - GAP;
    let mut y = -deep / 2.0;
    list.iter().zip(sizes).map(|(m, [low, high])| {
        let to = m.translate(-(low.x + high.x) / 2.0, y - low.y, -low.z);
        y += high.y - low.y + GAP;
        to
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyset::{Key, KeySet, cap};

    const MOUNTS: [Mount; 3] = [Mount::Plate, Mount::Screws, Mount::Clips];
    const HALF: f64 = 11.938;

    /// How steep the legs are when the slider is this far down.
    fn steep(down: f64) -> f64 {
        ((-AXIS.x * REST.to_radians().tan() - down) / -AXIS.x).atan().to_degrees()
    }
    fn pressed(f: &Fit, down: f64) -> [Manifold; 2] {
        [slider(f, 0).unwrap().translate(HALF, 0.0, -down), lying(HALF, f, steep(down), 0).unwrap()]
    }
    fn free(what: &str, a: &Manifold, b: &Manifold) {
        let v = a.intersection(b).volume();
        assert!(v < 0.02, "{what} share {v} mm3");
    }
    /// Nothing touches anything it should not at these heights.
    fn moves(m: Mount, f: &Fit, heights: &[f64]) {
        let hold = housing(m, f, 0).unwrap().translate(HALF, 0.0, 0.0);
        let board = sample(if m == Mount::Plate { Mount::Screws } else { m }, f, 0).unwrap().translate(HALF, 0.0, -f.board);
        let what = format!("{m:?} {f:?}");
        free(&format!("{what} housing and board"), &hold, &board);
        let plate = (m == Mount::Plate).then(|| sample(m, f, 0).unwrap().translate(HALF, 0.0, 5.0 - f.plate));
        if let Some(p) = &plate {
            free(&format!("{what} housing and plate"), &hold, p);
        }
        for down in heights {
            let [slide, bent] = pressed(f, *down);
            free(&format!("{what} at {down}: housing and slider"), &hold, &slide);
            free(&format!("{what} at {down}: housing and wire"), &hold, &bent);
            free(&format!("{what} at {down}: slider and wire"), &slide, &bent);
            free(&format!("{what} at {down}: board and slider"), &board, &slide);
            free(&format!("{what} at {down}: board and wire"), &board, &bent);
            if let Some(p) = &plate {
                free(&format!("{what} at {down}: plate and wire"), p, &bent);
            }
        }
    }

    #[test]
    fn sliders_and_wires_move_freely() {
        let start = Fit::default();
        for m in MOUNTS {
            moves(m, &start, &[-0.5, 0.0, 1.0, 2.0, 3.0, 4.0, 4.2]);
            let limits = [
                Fit { room: 0.05, ..start }, Fit { room: 0.5, ..start }, Fit { cross: 0.9, ..start }, Fit { cross: 1.3, ..start },
                Fit { clip: 0.0, ..start }, Fit { clip: 0.5, ..start }, Fit { wire: 1.4, ..start }, Fit { wire: 1.8, ..start },
                Fit { wire_room: 0.0, ..start }, Fit { wire_room: 0.3, ..start }, Fit { snap: 0.0, ..start }, Fit { snap: 0.4, ..start },
                Fit { plate: 1.2, ..start }, Fit { plate: 1.6, ..start }, Fit { board: 1.0, ..start }, Fit { board: 2.0, ..start },
                Fit { room: 0.05, wire: 1.8, wire_room: 0.0, snap: 0.0, clip: 0.0, plate: 1.6, board: 1.0, ..start },
            ];
            limits.iter().for_each(|f| moves(m, f, &[-0.5, 0.0, 2.0, 4.0]));
        }
        // Pressed too far it meets the board, so touching is found.
        let [slide, _] = pressed(&start, 4.5);
        assert!(slide.intersection(&sample(Mount::Screws, &start, 0).unwrap().translate(HALF, 0.0, -1.6)).volume() > 0.5);
    }

    #[test]
    fn housings_and_sliders_are_one_part_each() {
        let start = Fit::default();
        for f in [start, Fit { room: 0.5, wire: 1.8, clip: 0.5, board: 2.0, plate: 1.6, ..start }, Fit { wire: 1.4, clip: 0.0, board: 1.0, plate: 1.2, ..start }] {
            for m in MOUNTS {
                let h = housing(m, &f, 0).unwrap();
                assert_eq!(h.decompose().len(), 1, "{m:?} {f:?}");
                assert!((spread(&h)[1].z - TOP).abs() < 1e-5);
                assert!(from_manifold(&h).unwrap().is_watertight());
            }
            for marks in 0..=3 {
                assert_eq!(sliding(&f, marks, 0).unwrap().decompose().len(), 1);
            }
        }
    }

    /// The pin is pressed through its hole, with its halves bent towards each other.
    #[test]
    fn a_pin_goes_through_its_hole() {
        for clip in [0.0, 0.25, 0.5] {
            for board in [1.0, 1.6, 2.0] {
                let f = Fit { clip, board, ..Fit::default() };
                let all = housing(Mount::Clips, &f, 0).unwrap();
                let hole = post(SMALL[0], SMALL[1] / 2.0, [-9.0, 1.0], 0).unwrap();
                for side in [-1.0, 1.0f64] {
                    let half = [0.0, side * 4.0];
                    let own = cube([half[0].min(half[1]), 5.0, -9.0], [half[0].max(half[1]), 9.0, -0.01], 0).unwrap();
                    let pin = all.intersection(&own);
                    assert!(pin.volume() > 2.0);
                    let outside = pin.translate(-side * clip, 0.0, 0.0).difference(&hole).volume();
                    assert!(outside < 1e-4, "clip {clip}, board {board}: {outside} mm3 do not go through");
                    // They do not meet, and behind the board they reach out as far as asked.
                    let [low, high] = spread(&pin);
                    assert!(low.x.abs().min(high.x.abs()) >= clip - 1e-4);
                    assert!((low.x.abs().max(high.x.abs()) - 1.5 - clip).abs() < 1e-4);
                    // Across the key a barb is no wider than its pin, so it can go in tilted.
                    assert!(high.y - low.y < 2.73, "{}", high.y - low.y);
                }
            }
        }
    }

    #[test]
    fn a_wire_has_the_room_that_was_asked_for() {
        for f in [Fit::default(), Fit { snap: 0.0, ..Fit::default() }, Fit { snap: 0.4, wire: 1.8, ..Fit::default() }, Fit { wire: 1.4, ..Fit::default() }] {
            for m in MOUNTS {
                // A cut across the wire beside its bend.
                let cut = housing(m, &f, 0).unwrap().translate(-2.5, 0.0, 0.0).rotate(0.0, 90.0, 0.0).slice_at_z(0.0);
                let loops: Loops = cut.iter().map(|l| l.iter().map(|p| DVec2::new(p[1], p[0])).collect()).collect();
                let sides: Vec<[DVec2; 2]> = loops.iter().flat_map(|l| (0..l.len()).map(move |i| [l[i], l[(i + 1) % l.len()]])).collect();
                let edge = DVec2::new(AXIS.x - f.groove(), if m == Mount::Plate { 2.0 * AXIS.y - f.nose() } else { f.nose() });
                assert!(loops.iter().flatten().any(|p| p.distance(edge) < 1e-3), "{m:?}: no edge at {edge}");
                // From there to the slope that is behind the wire or above it.
                let slope = |[a, b]: &&[DVec2; 2]| ((*b - *a).x.abs() - (*b - *a).y.abs()).abs() < 1e-3 && a.x.min(b.x) > edge.x + 0.1 && a.distance(AXIS) < 3.0;
                let far = |[a, b]: &[DVec2; 2]| edge.distance(*a + (*b - *a) * ((edge - *a).dot(*b - *a) / (*b - *a).length_squared()).clamp(0.0, 1.0));
                let gap = sides.iter().filter(slope).map(far).fold(f64::MAX, f64::min);
                assert!((gap - (f.wire - f.snap)).abs() < 0.01, "{m:?} {f:?}: {gap}");
            }
        }
    }

    /// The slider goes into caps that are made here, also into tall ones, whose
    /// cross is not turned although their stabilizer is.
    #[test]
    fn sliders_go_into_caps() {
        let set = KeySet::default();
        let v: Vec<f64> = set.style.formulas().iter().map(|f| f.parse().unwrap()).collect();
        let g = set.style.given(&v, None).unwrap();
        for size in [DVec2::new(2.0, 1.0), DVec2::new(1.0, 2.0), DVec2::new(6.25, 1.0)] {
            let key = Key { size, ..Default::default() };
            let made = cap(&g, &key, &mut vec![]).unwrap().build().unwrap().0;
            let part = crate::geom::to_manifold(&made.trimesh().unwrap()).unwrap();
            let half = stabilizer(size.max_element()).unwrap();
            // Its rim is where its stem ends, 6.4 above the plate.
            let seat = 11.4;
            assert!(spread(&part)[0].z.abs() < 1e-4);
            for x in [-half, half] {
                let put = |f: &Fit, up: f64| {
                    let s = slider(f, 0).unwrap().translate(x, 0.0, up - seat);
                    if size.y > size.x { s.rotate(0.0, 0.0, 90.0) } else { s }
                };
                let one = put(&Fit::default(), 0.0);
                free(&format!("cap of {size} and slider"), &part, &one);
                assert!(spread(&one)[1].z > 3.0);
                // It is held from all sides, and has nowhere to go up.
                assert!(put(&Fit { cross: 1.5, ..Default::default() }, 0.0).intersection(&part).volume() > 0.5);
                assert!(put(&Fit::default(), 1.0).intersection(&part).volume() > 0.5);
            }
        }
    }

    /// Faces in the air that are flatter than 45 degrees, and where they are.
    fn hanging(m: &Manifold) -> (f64, Vec<[f32; 3]>) {
        let mesh = from_manifold(m).unwrap();
        let low = mesh.bounds().min.z;
        let (mut sum, mut at) = (0.0, vec![]);
        for t in &mesh.tris {
            let [a, b, c] = t.map(|i| mesh.positions[i as usize]);
            let n = (b - a).cross(c - a);
            if n.normalize_or_zero().z < -0.72 && (a.z + b.z + c.z) / 3.0 > low + 0.01 {
                sum += n.length() as f64 / 2.0;
                at.push(((a + b + c) / 3.0).to_array());
            }
        }
        (sum, at)
    }
    /// In square millimetres: the step in the shaft and the roof over the leg,
    /// for a board also the start of the hook, and in a slider the roof over the leg.
    const HANGING: [f64; 4] = [22.0, 18.5, 18.5, 15.5];
    #[test]
    fn only_short_bridges_hang() {
        let start = Fit::default();
        for f in [start, Fit { room: 0.05, wire: 1.8, ..start }] {
            for m in MOUNTS {
                let (much, at) = hanging(&flat(1, m, &housing(m, &f, 0).unwrap(), &slider(&f, 0).unwrap())[0]);
                let most = HANGING[MOUNTS.iter().position(|x| *x == m).unwrap()];
                assert!(much < most, "{m:?}: {much} at {at:?}");
            }
            let (much, at) = hanging(&slider(&f, 0).unwrap());
            assert!(much < HANGING[3], "slider: {much} at {at:?}");
            let (much, at) = hanging(&guide(&[(2.0, HALF), (6.25, 50.0)], &f, 0).unwrap());
            assert!(much < 0.01, "guide: {much} at {at:?}");
        }
    }

    #[test]
    fn wires_are_cut_to_the_right_length() {
        let f = Fit::default();
        for (units, long) in [(2.0, 44.9), (3.0, 59.2), (6.0, 116.3), (6.25, 121.1), (6.5, 125.9), (7.0, 135.4), (8.0, 154.4)] {
            let l = cut_length(stabilizer(units).unwrap(), &f);
            assert!((l - long).abs() < 0.1, "{units}: {l}");
        }
        assert_eq!(wires(&[50.0, HALF, HALF], &f), "2 × 44.9 mm, 1 × 121.1 mm");
        assert_eq!([1.0, 1.6, 2.0].map(screw_long), [4.0, 5.0, 5.0]);
        // As much wire as there is in a bent one.
        let v = tube(&finished(50.0, bends(&f).0), 0.8, 0).unwrap().volume() / tube(&[(DVec2::ZERO, DVec2::X), (DVec2::X, DVec2::X)], 0.8, 0).unwrap().volume();
        assert!((v - 121.1).abs() < 0.2, "{v}");
    }

    #[test]
    fn every_wire_can_be_bent_in_the_guide() {
        let known = [2.0, 3.0, 4.0, 4.5, 5.5, 6.0, 6.25, 6.5, 7.0, 8.0].map(|u| (u, stabilizer(u).unwrap()));
        let several = [(2.0, HALF), (2.25, HALF), (3.0, 19.05), (6.25, 50.0), (7.0, 57.15)];
        let sets: Vec<Vec<(f64, f64)>> = known.iter().map(|k| vec![*k]).chain([known.to_vec(), several.to_vec()]).collect();
        for w in [1.4, 1.6, 1.8] {
            let f = Fit { wire: w, ..Default::default() };
            let ((r, tail), thin) = (bends(&f), w / 2.0);
            for spans in &sets {
                let guide = guide(spans, &f, 0).unwrap();
                assert_eq!(guide.decompose().len(), 1);
                assert!(spread(&guide)[0].z.abs() < 1e-5);
                let up = FLOOR + thin + 0.01;
                for (_, half) in spans {
                    let span = 2.0 * half;
                    let end = r - tail;
                    let put = |path: &[(DVec2, DVec2)]| tube(path, thin, 0).unwrap().translate(0.0, 0.0, up);
                    let line = |a: f64, b: f64| [(DVec2::new(a, 0.0), DVec2::X), (DVec2::new(b, 0.0), DVec2::X)];
                    let straight = put(&line(end, end + cut_length(*half, &f)));
                    free("guide and straight wire", &guide, &straight);
                    // Pushed on, it meets the stop.
                    assert!(guide.intersection(&straight.translate(-0.5, 0.0, 0.0)).volume() > 0.35 * 3.14 * thin * thin);
                    // The first end goes around the screw, a little too far.
                    for turned in [10.0, 45.0, 90.0, 105.0] {
                        let mut path: Vec<_> = bend(DVec2::splat(r), r, [270.0 - turned, 270.0]).collect();
                        let (from, way) = path[0];
                        path.insert(0, (from - way * (tail - r * f64::to_radians(turned)), way));
                        path.push((DVec2::new(span - r + tail, 0.0), DVec2::X));
                        free(&format!("guide and wire at {turned}"), &guide, &put(&path));
                    }
                    // Then the finished leg lies in its slot, and the other end is bent.
                    let mut path = line(end, span - r).to_vec();
                    path.pop();
                    path.extend(bend(DVec2::new(span - r, r), r, [270.0, 360.0]));
                    path.push((DVec2::new(span, LEG), DVec2::Y));
                    free("guide and half finished wire", &guide, &put(&path));
                    let done = put(&finished(*half, r)).translate(*half, 0.0, 0.0);
                    free("guide and finished wire", &guide, &done);
                    // It only fits its own slot.
                    assert!(guide.intersection(&done.translate(0.6, 0.0, 0.0)).volume() > 0.5);
                }
            }
        }
        assert!(guide(&[], &Fit::default(), 0).is_err());
    }

    #[test]
    fn many_lie_apart_on_the_bed() {
        let f = Fit::default();
        for m in MOUNTS {
            for all in flat(24, m, &housing(m, &f, 0).unwrap(), &slider(&f, 0).unwrap()) {
                assert_eq!(all.decompose().len(), 24);
                assert!(spread(&all)[0].z.abs() < 1e-5);
                assert!(spread(&all)[1].x < 100.0);
            }
        }
    }
}
