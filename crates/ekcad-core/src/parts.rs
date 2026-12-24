//! Turns a mechanism into pieces to print: gears with teeth, bars with holes,
//! pins, caps and spacers, and the base that holds them.
//!
//! At every joint the parts lie on top of each other like on a shaft. The
//! lowest one carries the pin, those above turn on it, and the topmost has a
//! recess for whatever keeps them there. Nothing sticks out of the planes, so
//! what the motion says about touching stays true, and everything can be put
//! together from the base up.

use crate::color::rgba;
use crate::geom::{Placement, from_manifold, to_manifold};
use crate::mechanism::*;
use crate::mesh::{Aabb, TriMesh};
use crate::motion::Motion;
use crate::planar::{Loops, area, loops_of, section, triangles};
use crate::teeth::Teeth;
use glam::{DQuat, DVec2, DVec3, Vec3};
use manifold3d::Manifold;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::f64::consts::{PI, TAU};

/// How wide the bed is that flat pieces are laid out on.
const BED: f64 = 256.0;

/// A part where a joint goes through it.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    /// None for the base itself.
    pub link: Option<u32>,
    /// -1 for the base.
    pub level: i32,
    pub low: f64,
    pub high: f64,
    /// The piece it belongs to.
    pub group: Piece,
    /// The joint slides along it.
    pub slot: bool,
    /// How much material there is around the joint.
    pub room: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Note {
    pub part: Option<PartRef>,
    pub text: String,
}

pub struct Built {
    pub piece: Piece,
    pub mesh: TriMesh,
    /// Where it belongs when put together, in the starting position.
    pub origin: DVec2,
    /// Printed as one with others that have the same number.
    pub cluster: usize,
    pub support: bool,
    /// Prints better upside down.
    pub flip: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub pieces: Vec<Piece>,
    /// The parts of the 2D design they come from.
    pub members: Vec<PartRef>,
    pub names: Vec<String>,
    pub size: [f64; 3],
    /// Parts of it hang in the air while it is printed.
    pub support: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Screw {
    pub size: f64,
    pub length: f64,
    pub count: usize,
}

#[derive(Default)]
pub struct Parts {
    pub built: Vec<Built>,
    pub notes: Vec<Note>,
    pub screws: Vec<Screw>,
}

impl std::fmt::Debug for Parts {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Parts({})", self.built.len())
    }
}

/// What holds a joint together.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hold {
    Pin,
    Snap,
    InPlace,
    Screw,
    /// A shaft from elsewhere.
    Shaft(Bore),
}

struct Stack {
    joint: u32,
    at: DVec2,
    layers: Vec<Layer>,
    /// How many of the lowest layers are one piece with the pin.
    run: usize,
    hold: Hold,
    /// The radius of the pin, of the holes around it, and of its head.
    pin: f64,
    hole: f64,
    head: f64,
    /// The two ends of the slot, or twice the joint.
    slot: [DVec2; 2],
}

impl Mechanism {
    /// The parts that a joint goes through, from the lowest up.
    pub fn layers(&self, j: &Joint) -> Vec<Layer> {
        let group = |l: &Link| if self.grounded(l) { Piece::Base } else { Piece::Link(l.id) };
        let mut out: Vec<Layer> = Vec::new();
        let add = |out: &mut Vec<Layer>, l: &Link, plane: u32, own: &Own, room: f64, slot: bool| {
            let (low, high) = self.slab(plane, own);
            let level = self.level(plane) as i32;
            match out.iter_mut().find(|o| o.link == Some(l.id) && o.level == level) {
                Some(o) => (o.high, o.room) = (o.high.max(high), o.room.max(room)),
                None => out.push(Layer { link: Some(l.id), level, low, high, group: group(l), slot, room }),
            }
        };
        for l in self.links.iter().filter(|l| l.joints.contains(&j.id)) {
            if self.has_bar(l) {
                add(&mut out, l, l.plane, &l.own, self.width(l) / 2.0, false);
            }
            for g in self.own_gears(l.id) {
                let middle = l.joints[0] == j.id;
                let room = match g.kind {
                    GearKind::Wheel if middle => self.radius(g) - 1.25 * self.module(g),
                    GearKind::Wheel if self.carried_by(l, j.id).is_some_and(|c| c.id == g.id) => self.width(l) / 2.0,
                    GearKind::Rack => self.width(l) / 2.0,
                    _ => continue,
                };
                add(&mut out, l, g.plane, &g.own, room, false);
            }
        }
        if out.is_empty() {
            return out;
        }
        if let Some(l) = self.rail_link(j) {
            add(&mut out, l, l.plane, &l.own, self.width(l) / 2.0, true);
        }
        let slides = matches!(j.rail, Some(Rail::Ground(_)));
        if j.fixed || slides {
            out.push(Layer { link: None, level: -1, low: -self.settings.base, high: 0.0, group: Piece::Base, slot: slides && !j.fixed, room: self.settings.bar * 0.75 });
        }
        out.sort_by_key(|l| (l.level, l.slot, l.link));
        out
    }

    /// Where one part goes on between two planes: the ends of the solid piece
    /// around the joint, as places in the list of layers.
    pub fn necks(&self, j: &Joint) -> Vec<(Layer, Layer)> {
        let l = self.layers(j);
        l.windows(2).filter(|w| w[0].group == w[1].group && !w[0].slot && !w[1].slot && w[0].level != w[1].level).map(|w| (w[0].clone(), w[1].clone())).collect()
    }

    fn stack(&self, j: &Joint, slot: [DVec2; 2]) -> Option<Stack> {
        let layers = self.layers(j);
        let groups: HashSet<Piece> = layers.iter().map(|l| l.group).collect();
        let bore = self.links.iter().filter(|l| l.joints.first() == Some(&j.id)).find_map(|l| l.bore);
        if groups.len() < 2 && bore.is_none() {
            return None;
        }
        let style = self.style(&j.own);
        let slides = layers[0].slot;
        let hold = match (bore, style.joint) {
            (Some(b), _) => Hold::Shaft(b),
            (_, JointKind::Snap) => Hold::Snap,
            (_, JointKind::InPlace) => Hold::InPlace,
            // A screw needs something to hold on to.
            (_, JointKind::Screw) if !slides => Hold::Screw,
            _ => Hold::Pin,
        };
        let pin = bore.map_or(self.pin(j.id), |b| b.size) / 2.0;
        let hole = pin + style.play;
        let room = layers.iter().map(|l| l.room).fold(f64::MAX, f64::min);
        let head = match hold {
            Hold::Screw => pin * 1.9,
            _ => (pin + 1f64.max(pin * 0.35)).min(room - style.play - 0.8).max(pin + 0.2),
        };
        let run = if slides || bore.is_some() { 0 } else { layers.iter().take_while(|l| l.group == layers[0].group).count() };
        Some(Stack { joint: j.id, at: j.at, layers, run, hold, pin, hole, head, slot })
    }

    /// All pieces there will be, without working out their shapes.
    pub fn pieces(&self) -> Vec<Piece> {
        let mut out: Vec<Piece> = Vec::new();
        let based = self.joints.iter().any(|j| j.fixed || matches!(j.rail, Some(Rail::Ground(_))));
        out.extend(based.then_some(Piece::Base));
        out.extend(self.links.iter().filter(|l| !self.grounded(l)).map(|l| Piece::Link(l.id)));
        for j in &self.joints {
            let Some(s) = self.stack(j, [j.at; 2]) else { continue };
            if s.run == 0 && !matches!(s.hold, Hold::Shaft(_)) {
                out.push(Piece::Pin(j.id));
            }
            if s.hold == Hold::Pin {
                out.push(Piece::Cap(j.id));
            }
            out.extend(self.spacers(&s).into_iter().map(|(k, ..)| Piece::Spacer(j.id, k)));
        }
        out
    }

    /// Free planes between two different pieces: a number, and from where to where.
    fn spacers(&self, s: &Stack) -> Vec<(u32, f64, f64)> {
        let mut out = Vec::new();
        for (i, w) in s.layers.windows(2).enumerate() {
            let shoulder = i + 1 == s.run;
            if w[0].group == w[1].group || w[1].level - w[0].level < 2 || shoulder {
                continue;
            }
            let gap = |level: i32| self.planes[level as usize].gap;
            let low = w[0].high + if s.hold == Hold::InPlace { gap(w[0].level + 1) } else { 0.0 };
            let high = w[1].low - gap(w[1].level);
            if high - low > 0.3 {
                out.push((i as u32, low, high));
            }
        }
        out
    }

    /// Keeps the place of every piece among the results of the step. Returns
    /// the ones that are new, and those that are free now.
    pub fn fit_slots(&mut self) -> (Vec<usize>, Vec<usize>) {
        // Without anything to make, one empty place stays for later.
        if self.slots.is_empty() {
            self.slots.push(None);
        }
        let want = self.pieces();
        let (mut new, mut gone) = (vec![], vec![]);
        for s in self.slots.iter_mut() {
            if s.is_some_and(|p| !want.contains(&p)) {
                *s = None;
            }
        }
        for p in want {
            if self.slots.contains(&Some(p)) {
                continue;
            }
            let i = self.slots.iter().position(|s| s.is_none()).unwrap_or(self.slots.len());
            if i == self.slots.len() {
                self.slots.push(None);
            }
            self.slots[i] = Some(p);
            new.push(i);
        }
        gone.clear();
        gone.extend((0..self.slots.len()).filter(|i| self.slots[*i].is_none()));
        (new, gone)
    }

    pub fn piece_name(&self, p: Piece) -> String {
        let joint = |id: u32| self.joint(id).map_or("?", |j| &j.name);
        match p {
            Piece::Base => "Base".into(),
            Piece::Link(id) => {
                let gear = self.own_gears(id).next().filter(|_| self.link(id).is_none_or(|l| !self.has_bar(l)));
                gear.map(|g| g.name.clone()).or(self.link(id).map(|l| l.name.clone())).unwrap_or_default()
            }
            Piece::Pin(j) => format!("Pin {}", joint(j)),
            Piece::Cap(j) => format!("Cap {}", joint(j)),
            Piece::Spacer(j, _) => format!("Spacer {}", joint(j)),
        }
    }

    /// The parts of the 2D design that are in a piece.
    pub fn members(&self, p: Piece) -> Vec<PartRef> {
        let of = |l: &Link| self.own_gears(l.id).map(|g| PartRef::Gear(g.id)).chain([PartRef::Link(l.id)]).collect::<Vec<_>>();
        match p {
            Piece::Base => self.links.iter().filter(|l| self.grounded(l)).flat_map(of).collect(),
            Piece::Link(id) => self.link(id).map_or(vec![], of),
            Piece::Pin(j) | Piece::Cap(j) | Piece::Spacer(j, _) => vec![PartRef::Pin(j)],
        }
    }

    pub fn piece_origin(&self, p: Piece) -> DVec2 {
        match p {
            Piece::Base => DVec2::ZERO,
            Piece::Link(id) => self.origin(PartRef::Link(id)),
            Piece::Pin(j) | Piece::Cap(j) | Piece::Spacer(j, _) => self.origin(PartRef::Pin(j)),
        }
    }
}

// ---- Simple bodies ----

/// A body from outlines at rising heights. All have the same number of points.
pub(crate) fn loft(slices: &[(f64, Loops)], color: u8) -> Result<Manifold, String> {
    let rings: Vec<Vec<DVec3>> = slices.iter().map(|(z, loops)| loops.iter().flatten().map(|p| p.extend(*z)).collect()).collect();
    let sizes: Vec<usize> = slices[0].1.iter().map(|l| l.len()).collect();
    skin(&rings, &sizes, &triangles(&slices[0].1), &triangles(&slices[slices.len() - 1].1), color)
}

/// A body from rings of points on top of each other. Each ring has loops of
/// these sizes. The triangles close the lowest and the highest ring.
pub(crate) fn skin(rings: &[Vec<DVec3>], sizes: &[usize], low: &[[u32; 3]], high: &[[u32; 3]], color: u8) -> Result<Manifold, String> {
    let n = rings[0].len();
    let mut m = TriMesh { positions: rings.iter().flatten().map(|p| p.as_vec3()).collect(), ..Default::default() };
    let top = (n * (rings.len() - 1)) as u32;
    m.tris.extend(low.iter().map(|t| [t[0], t[2], t[1]]));
    m.tris.extend(high.iter().map(|t| t.map(|i| i + top)));
    for s in 0..rings.len() - 1 {
        let mut first = s * n;
        for len in sizes {
            for i in 0..*len {
                let [a, b] = [first + i, first + (i + 1) % len].map(|i| i as u32);
                let (c, d) = (a + n as u32, b + n as u32);
                m.tris.extend([[a, b, d], [a, d, c]]);
            }
            first += len;
        }
    }
    m.colors = vec![rgba(color); m.positions.len()];
    to_manifold(&m)
}

pub(crate) fn slab(loops: Loops, low: f64, high: f64, color: u8) -> Result<Manifold, String> {
    loft(&[(low, loops.clone()), (high, loops)], color)
}

/// The outline around two points that are this wide apart, or a circle.
fn stadium([a, b]: [DVec2; 2], r: f64) -> Vec<DVec2> {
    if a.distance(b) < 1e-6 {
        return circle(a, r);
    }
    let n = 24;
    let start = (b - a).to_angle() - PI / 2.0;
    let end = |c: DVec2, from: f64| (0..=n).map(move |i| c + DVec2::from_angle(from + PI * i as f64 / n as f64) * r);
    end(b, start).chain(end(a, start + PI)).collect()
}

/// A round or slot-shaped body whose radius changes with the height.
pub(crate) fn turned(ends: [DVec2; 2], profile: &[(f64, f64)], color: u8) -> Result<Manifold, String> {
    // The number of points depends on the radius, so the widest one decides.
    let widest = profile.iter().map(|p| p.1).fold(0.0, f64::max);
    let base = stadium(ends, widest);
    let at = |r: f64| -> Vec<DVec2> {
        let n = base.len();
        base.iter()
            .enumerate()
            .map(|(i, p)| {
                let c = if ends[0].distance(ends[1]) < 1e-6 || i >= n / 2 { ends[0] } else { ends[1] };
                c + (*p - c) * (r.max(0.01) / widest)
            })
            .collect()
    };
    loft(&profile.iter().map(|(z, r)| (*z, vec![at(*r)])).collect::<Vec<_>>(), color)
}

/// Heights, and how far the outline is drawn in there.
fn rims(low: f64, high: f64, kind: EdgeStyle, size: f64) -> Vec<(f64, f64)> {
    let e = size.min((high - low) * 0.4);
    if kind == EdgeStyle::Sharp || e < 0.05 {
        return vec![(low, 0.0), (high, 0.0)];
    }
    let steps = if kind == EdgeStyle::Round { 4 } else { 1 };
    let bow = |i: usize| {
        let a = PI / 2.0 * i as f64 / steps as f64;
        if kind == EdgeStyle::Round { (e * (1.0 - a.cos()), e * (1.0 - a.sin())) } else { (e * i as f64, e * (1.0 - i as f64)) }
    };
    let up: Vec<_> = (0..=steps).map(bow).collect();
    up.iter().map(|(z, i)| (low + z, *i)).chain(up.iter().rev().map(|(z, i)| (high - z, *i))).collect()
}

/// A body without dents around some points, with its edges broken.
fn rounded(points: &[DVec2], r: f64, rims: &[(f64, f64)], color: u8) -> Result<Manifold, String> {
    // The outline of the full size, drawn in along its own corners.
    let shape: Vec<(DVec2, DVec2)> = {
        let circles: Vec<(DVec2, DVec2)> = points.iter().flat_map(|c| circle(DVec2::ZERO, r).into_iter().map(move |d| (*c, d / r))).collect();
        let outline = hull(&circles.iter().map(|(c, d)| *c + *d * r).collect::<Vec<_>>());
        outline.iter().map(|p| *circles.iter().min_by(|a, b| (a.0 + a.1 * r).distance_squared(*p).total_cmp(&(b.0 + b.1 * r).distance_squared(*p))).unwrap()).collect()
    };
    loft(&rims.iter().map(|(z, i)| (*z, vec![shape.iter().map(|(c, d)| *c + *d * (r - i).max(0.05)).collect()])).collect::<Vec<_>>(), color)
}

fn all(list: Vec<Manifold>) -> Manifold {
    match list.len() {
        1 => list.into_iter().next().unwrap(),
        _ => Manifold::batch_union(&list),
    }
}

// ---- Building ----

#[derive(Default)]
struct Work {
    add: Vec<Manifold>,
    cut: Vec<Manifold>,
    /// Added after the holes are cut, as pins are.
    last: Vec<Manifold>,
}

struct Builder<'a> {
    m: &'a Mechanism,
    work: HashMap<Piece, Work>,
    notes: Vec<Note>,
    /// Which way the teeth of each gear lean.
    hands: HashMap<u32, f64>,
    /// Joints whose screw has little to cut into, and how much.
    weak: Vec<(u32, f64)>,
}

/// Works out all pieces. `motion` tells how far joints slide in their slots.
pub fn build(m: &Mechanism, motion: &Motion, stop: &dyn Fn() -> bool) -> Result<Parts, String> {
    let mut b = Builder { m, work: HashMap::new(), notes: vec![], hands: hands(m), weak: vec![] };
    let slots = b.slots(motion);
    let stacks: Vec<Stack> = m.joints.iter().filter_map(|j| m.stack(j, slots.get(&j.id).copied().unwrap_or([j.at; 2]))).collect();
    b.base(&slots)?;
    for l in &m.links {
        if stop() {
            return Ok(Parts::default());
        }
        b.link(l, &slots, &stacks)?;
    }
    let mut screws: Vec<Screw> = Vec::new();
    for j in &m.joints {
        b.necks(j)?;
    }
    for s in &stacks {
        b.joint(s, &mut screws)?;
    }
    b.check(&stacks);
    screws.sort_by(|a, b| a.size.total_cmp(&b.size).then(a.length.total_cmp(&b.length)));

    let order = m.pieces();
    // Joints that are printed in place tie their pieces together.
    let mut cluster: Vec<usize> = (0..order.len()).collect();
    for s in stacks.iter().filter(|s| s.hold == Hold::InPlace) {
        let of = |p: &Piece| matches!(p, Piece::Pin(j) | Piece::Cap(j) | Piece::Spacer(j, _) if *j == s.joint) || s.layers.iter().any(|l| l.group == *p);
        let own: Vec<usize> = (0..order.len()).filter(|i| of(&order[*i])).map(|i| cluster[i]).collect();
        let to = own.iter().copied().min().unwrap_or(0);
        cluster.iter_mut().filter(|c| own.contains(c)).for_each(|c| *c = to);
    }
    let mut built = Vec::new();
    for (i, piece) in order.into_iter().enumerate() {
        if stop() {
            return Ok(Parts::default());
        }
        let Some(w) = b.work.remove(&piece).filter(|w| !w.add.is_empty()) else { continue };
        let mut body = all(w.add);
        if !w.cut.is_empty() {
            body = body.difference(&all(w.cut));
        }
        if !w.last.is_empty() {
            body = body.union(&all(w.last));
        }
        let origin = m.piece_origin(piece);
        let mut mesh = from_manifold(&body.translate(-origin.x, -origin.y, 0.0))?;
        clean(&mut mesh);
        let alone = cluster.iter().filter(|c| **c == cluster[i]).count() == 1;
        let (up, down) = (hanging(&mesh, 1.0), hanging(&mesh, -1.0));
        let flip = alone && piece != Piece::Base && up > MUCH && down < up * 0.8;
        built.push(Built { piece, mesh, origin, cluster: cluster[i], support: (if flip { down } else { up }) > MUCH, flip });
    }
    if stacks.iter().any(|s| s.hold == Hold::InPlace) {
        b.note(None, "Parts that are printed in place overlap, so the upper ones need support from the slicer.".into());
    }
    if m.gears.iter().any(|g| g.kind == GearKind::Ring && m.style(&g.own).tooth == Tooth::Herringbone) && m.joints.iter().any(|j| m.style(&j.own).joint != JointKind::InPlace) {
        b.note(None, "Herringbone teeth inside a ring cannot be put together afterwards. Use helical teeth, or print the joints in place.".into());
    }
    let notes = b.notes;
    Ok(Parts { built, notes, screws })
}

/// Drops points that no triangle uses.
pub(crate) fn clean(m: &mut TriMesh) {
    let mut to = vec![u32::MAX; m.positions.len()];
    let (mut positions, mut colors) = (vec![], vec![]);
    for i in m.tris.iter_mut().flatten() {
        let old = *i as usize;
        if to[old] == u32::MAX {
            to[old] = positions.len() as u32;
            positions.push(m.positions[old]);
            colors.push(m.colors[old]);
        }
        *i = to[old];
    }
    (m.rest, m.positions, m.colors) = (positions.clone(), positions, colors);
}

/// More than this in the air needs support, in square millimetres.
const MUCH: f32 = 40.0;

/// How much of it faces down without lying on the bed, or if `up` is -1, when
/// it is printed upside down.
fn hanging(m: &TriMesh, up: f32) -> f32 {
    let b = m.bounds();
    let low = (b.min.z * up).min(b.max.z * up);
    m.tris
        .iter()
        .map(|t| t.map(|i| m.positions[i as usize]))
        .filter(|[a, b, c]| (a.z + b.z + c.z) / 3.0 * up > low + 0.3)
        .map(|[a, b, c]| (b - a).cross(c - a))
        .filter(|n| n.normalize_or_zero().z * up < -0.8)
        .map(|n| n.length() / 2.0)
        .sum()
}

/// Gears that mesh lean the way they would turn if all rolled on together.
fn hands(m: &Mechanism) -> HashMap<u32, f64> {
    let mut out: HashMap<u32, f64> = HashMap::new();
    for root in m.gears.iter().filter(|g| g.kind == GearKind::Wheel).chain(&m.gears) {
        if out.contains_key(&root.id) {
            continue;
        }
        out.insert(root.id, 1.0);
        let mut open = vec![root.id];
        while let Some(a) = open.pop() {
            for id in m.train(a) {
                if !m.meshed(a, id) || out.contains_key(&id) {
                    continue;
                }
                let (x, y) = (m.gear(a).unwrap(), m.gear(id).unwrap());
                let by = match (x.kind, y.kind) {
                    (GearKind::Rack, _) => rolls(m, x),
                    (_, GearKind::Rack) => rolls(m, y),
                    (GearKind::Wheel, GearKind::Wheel) => -1.0,
                    _ => 1.0,
                };
                out.insert(id, out[&a] * by);
                open.push(id);
            }
        }
    }
    out
}

/// Whether a rack moves along its own direction when its wheel turns to the left.
fn rolls(m: &Mechanism, rack: &Gear) -> f64 {
    let along = m.rack_line(rack).map_or(DVec2::X, |l| l.1);
    if m.rack_down(rack).perp().dot(along) < 0.0 { -1.0 } else { 1.0 }
}

impl Builder<'_> {
    fn note(&mut self, part: Option<PartRef>, text: String) {
        self.notes.push(Note { part, text });
    }

    fn on(&mut self, p: Piece) -> &mut Work {
        self.work.entry(p).or_default()
    }

    /// How far every sliding joint goes, with a little room.
    fn slots(&mut self, motion: &Motion) -> HashMap<u32, [DVec2; 2]> {
        let m = self.m;
        let mut out = HashMap::new();
        for (i, j) in m.joints.iter().enumerate().filter(|(_, j)| !j.fixed) {
            let range = |s: &mut dyn Iterator<Item = f64>| s.fold([0f64, 0.0], |r, v| [r[0].min(v), r[1].max(v)]);
            let (dir, mut far) = match j.rail {
                None => continue,
                Some(Rail::Ground(deg)) => {
                    let dir = DVec2::from_angle(deg.to_radians());
                    (dir, range(&mut motion.poses.iter().map(|p| (p.joints[i] - j.at).dot(dir))))
                }
                Some(Rail::Between(a, b)) => {
                    let at = |id: u32| m.joints.iter().position(|j| j.id == id);
                    let (Some(ia), Some(ib)) = (at(a), at(b)) else { continue };
                    let dir = (m.joints[ib].at - m.joints[ia].at).normalize_or(DVec2::X);
                    let start = (j.at - m.joints[ia].at).dot(dir);
                    let along = |p: &crate::motion::Pose| (p.joints[i] - p.joints[ia]).dot((p.joints[ib] - p.joints[ia]).normalize_or(DVec2::X)) - start;
                    let far = range(&mut motion.poses.iter().map(along));
                    let length = m.joints[ia].at.distance(m.joints[ib].at);
                    if start + far[0] < -0.01 || start + far[1] > length + 0.01 {
                        self.note(Some(PartRef::Pin(j.id)), format!("{} slides past the end of the bar it is on, so that bar becomes longer. Touching is not checked there.", j.name));
                    }
                    (dir, far)
                }
            };
            if far[1] - far[0] < 0.01 {
                let guess = m.settings.bar * 1.5;
                far = [-guess, guess];
                self.note(Some(PartRef::Pin(j.id)), format!("Nothing moves {} yet, so the length of its slot is a guess.", j.name));
            }
            out.insert(j.id, [j.at + dir * (far[0] - 0.2), j.at + dir * (far[1] + 0.2)]);
        }
        out
    }

    fn base(&mut self, slots: &HashMap<u32, [DVec2; 2]>) -> Result<(), String> {
        let m = self.m;
        let mut points: Vec<DVec2> = Vec::new();
        for j in &m.joints {
            match j.rail {
                _ if j.fixed => points.push(j.at),
                Some(Rail::Ground(_)) => points.extend(slots.get(&j.id).copied().unwrap_or([j.at; 2])),
                _ => {}
            }
        }
        if points.is_empty() {
            return Ok(());
        }
        let r = m.settings.bar * 0.75;
        for l in m.links.iter().filter(|l| m.grounded(l)) {
            for g in m.own_gears(l.id).filter(|g| g.kind == GearKind::Ring) {
                points.extend(circle(m.origin(PartRef::Gear(g.id)), (m.rim(g) - r).max(0.1)));
            }
        }
        let s = &m.settings.style;
        let color = s.color.unwrap_or(0);
        let body = rounded(&points, r, &rims(-m.settings.base, 0.0, s.edge, s.edge_size.min(r * 0.5)), color)?;
        self.on(Piece::Base).add.push(body);
        Ok(())
    }

    fn group(&self, l: &Link) -> Piece {
        if self.m.grounded(l) { Piece::Base } else { Piece::Link(l.id) }
    }

    fn link(&mut self, l: &Link, slots: &HashMap<u32, [DVec2; 2]>, stacks: &[Stack]) -> Result<(), String> {
        let m = self.m;
        let to = self.group(l);
        if m.has_bar(l) {
            let (add, cut) = self.bar(l, slots, stacks)?;
            let w = self.on(to);
            w.add.extend(add);
            w.cut.extend(cut);
        }
        for g in m.own_gears(l.id) {
            let (add, cut) = match g.kind {
                GearKind::Wheel => self.wheel(l, g, stacks)?,
                GearKind::Ring => (self.ring(l, g)?, vec![]),
                GearKind::Rack => (self.rack(g)?, vec![]),
            };
            let w = self.on(to);
            w.add.extend(add);
            w.cut.extend(cut);
        }
        // Where a bar lies on a gear of the same part, the space between is filled.
        for g in m.own_gears(l.id).filter(|g| g.kind == GearKind::Wheel && m.has_bar(l)) {
            let (a, b) = (m.slab(l.plane, &l.own), m.slab(g.plane, &g.own));
            if m.level(l.plane).abs_diff(m.level(g.plane)) != 1 {
                continue;
            }
            let c = m.origin(PartRef::Gear(g.id));
            let bar = section(&vec![hull(&l.joints.iter().flat_map(|j| circle(m.joint(*j).unwrap().at, m.width(l) / 2.0 - 0.8)).collect::<Vec<_>>())]);
            let both = loops_of(&bar.intersection(&section(&vec![circle(c, m.radius(g) - 1.25 * m.module(g) - 0.8)])));
            // Pads and hub only: the rest may be cut out.
            if !both.is_empty() && m.style(&l.own).bar_style == BarStyle::Solid && m.style(&g.own).wheel == WheelStyle::Solid {
                let (low, high) = if a.0 < b.0 { (a.1, b.0) } else { (b.1, a.0) };
                let fill = slab(both, low - 0.1, high + 0.1, m.color(&g.own, g.color))?;
                self.on(to).add.push(fill);
            }
        }
        Ok(())
    }

    /// How much room the largest hole leaves at a joint of a part.
    fn wall(&self, l: &Link, plane: u32, stacks: &[Stack]) -> f64 {
        let level = self.m.level(plane) as i32;
        let own = |s: &&Stack| s.layers.iter().any(|a| a.link == Some(l.id) && a.level == level);
        stacks.iter().filter(own).map(|s| self.m.width(l) / 2.0 - (s.head + s.hole - s.pin)).fold(f64::MAX, f64::min)
    }

    fn bar(&mut self, l: &Link, slots: &HashMap<u32, [DVec2; 2]>, stacks: &[Stack]) -> Result<(Vec<Manifold>, Vec<Manifold>), String> {
        let m = self.m;
        let s = m.style(&l.own);
        let color = m.color(&l.own, l.color);
        let r = m.width(l) / 2.0;
        let (low, high) = m.slab(l.plane, &l.own);
        let edge = s.edge_size.min(r * 0.4).min((self.wall(l, l.plane, stacks) * 0.6).max(0.0));
        let rims = rims(low, high, s.edge, edge);
        let at: Vec<DVec2> = l.joints.iter().map(|j| m.joint(*j).unwrap().at).collect();
        // Joints that slide along this bar.
        let rails: Vec<[DVec2; 2]> = m.joints.iter().filter(|j| m.rail_link(j).is_some_and(|o| o.id == l.id)).filter_map(|j| slots.get(&j.id)).copied().collect();
        let mut points = at.clone();
        points.extend(rails.iter().flatten());
        let outer = hull(&points);
        let (mut add, mut cut) = (vec![], vec![]);
        let straight = outer.len() < 3;
        let style = if rails.is_empty() { s.bar_style } else { BarStyle::Solid };
        if style == BarStyle::Solid || straight && style == BarStyle::Open {
            add.push(rounded(&points, r, &rims, color)?);
            if style == BarStyle::Open {
                // A slot between each two neighbours.
                let mut row = at.clone();
                let dir = (outer[outer.len() - 1] - outer[0]).normalize_or(DVec2::X);
                row.sort_by(|a, b| a.dot(dir).total_cmp(&b.dot(dir)));
                for w in row.windows(2) {
                    let half = r * 0.4;
                    let d = (w[1] - w[0]).normalize_or(DVec2::X) * (r + half + 0.4);
                    if w[0].distance(w[1]) > 2.0 * d.length() + half {
                        cut.push(slab(vec![stadium([w[0] + d, w[1] - d], half)], low - 1.0, high + 1.0, color)?);
                    }
                }
            }
        } else {
            for p in &at {
                add.push(rounded(&[*p], r, &rims, color)?);
            }
            let thin = if style == BarStyle::Narrow { r * 0.6 } else { r * 0.8 };
            let mut ribs: Vec<[DVec2; 2]> = (0..if straight { 1 } else { outer.len() }).map(|i| [outer[i], outer[(i + 1) % outer.len()]]).collect();
            // Joints inside are tied to the two closest corners.
            for p in at.iter().filter(|p| !straight && !outer.iter().any(|q| q.distance(**p) < 1e-6)) {
                let mut near = outer.clone();
                near.sort_by(|a, b| a.distance(*p).total_cmp(&b.distance(*p)));
                ribs.extend(near[..2].iter().map(|q| [*p, *q]));
            }
            for [a, b] in ribs {
                add.push(rounded(&[a, b], thin, &rims, color)?);
            }
        }
        if s.texture != Texture::Smooth && style == BarStyle::Solid {
            let mut free = section(&vec![hull(&points.iter().flat_map(|p| circle(*p, (r - edge - 0.8).max(0.1))).collect::<Vec<_>>())]);
            for p in &at {
                free = free.difference(&section(&vec![circle(*p, r + 0.4)]));
            }
            for l in &rails {
                free = free.difference(&section(&vec![stadium(*l, r)]));
            }
            let along = (outer[outer.len() - 1] - outer[0]).normalize_or(DVec2::X);
            cut.extend(grooves(&free, along, s.texture, high, color)?);
        }
        Ok((add, cut))
    }

    fn teeth(&self, g: &Gear) -> Teeth {
        let m = self.m;
        let s = m.style(&g.own);
        let module = m.module(g);
        let ring = g.kind == GearKind::Ring;
        let (out, into) = if ring { (1.25 * module, module) } else { (module, 1.25 * module) };
        let thin = s.backlash / 2.0 * if ring { -1.0 } else { 1.0 };
        Teeth { count: g.teeth, module, pressure: s.pressure.to_radians(), out, into, thin }
    }

    /// Heights, and how far teeth have moved along the pitch line there.
    fn lean(&self, g: &Gear, low: f64, high: f64) -> Vec<(f64, f64)> {
        let m = self.m;
        let s = m.style(&g.own);
        if s.tooth == Tooth::Spur || s.helix == 0.0 {
            return vec![(low, 0.0), (high, 0.0)];
        }
        // Measured from the middle of the plane, which all gears on it share.
        let (a, b) = m.heights()[m.level(g.plane)];
        let middle = (a + b) / 2.0;
        let tan = s.helix.to_radians().tan() * self.hands.get(&g.id).copied().unwrap_or(1.0);
        let at = |z: f64| tan * if s.tooth == Tooth::Herringbone { (z - middle).abs() } else { z - middle };
        let turn = tan.abs() * (high - low) / m.radius(g).min(30.0 * m.module(g));
        let n = ((turn / 0.035).ceil() as usize).clamp(2, 40);
        let mut z: Vec<f64> = (0..=n).map(|i| low + (high - low) * i as f64 / n as f64).collect();
        if s.tooth == Tooth::Herringbone && middle > low + 0.01 && middle < high - 0.01 {
            z.push(middle);
            z.sort_by(f64::total_cmp);
            z.dedup_by(|a, b| (*a - *b).abs() < 0.005);
        }
        z.into_iter().map(|z| (z, at(z))).collect()
    }

    fn wheel(&mut self, l: &Link, g: &Gear, stacks: &[Stack]) -> Result<(Vec<Manifold>, Vec<Manifold>), String> {
        let m = self.m;
        let s = m.style(&g.own);
        let color = m.color(&g.own, g.color);
        let (low, high) = m.slab(g.plane, &g.own);
        let c = m.origin(PartRef::Gear(g.id));
        let r = m.radius(g);
        let teeth = self.teeth(g);
        let outline = teeth.outline();
        let name = &g.name;
        let few = teeth.undercut_below();
        if g.teeth < few {
            self.note(Some(PartRef::Gear(g.id)), format!("{name} has {} teeth. Below {few}, teeth are narrow at the foot. They run well, but break sooner.", g.teeth));
        }
        let thick = PI * teeth.module / 2.0 - teeth.thin;
        if thick < 0.8 || teeth.land() < 0.3 {
            self.note(Some(PartRef::Gear(g.id)), format!("The teeth of {name} are too fine for a 0.4 mm nozzle. Use a larger tooth size, or less backlash."));
        }
        let mut slices = Vec::new();
        for (z, by) in self.lean(g, low, high) {
            let turn = DVec2::from_angle(g.angle + by / r);
            slices.push((z, vec![outline.iter().map(|p| c + turn.rotate(*p)).collect::<Vec<_>>()]));
        }
        let mut body = loft(&slices, color)?;
        let foot = r - 1.25 * teeth.module;
        let edge = s.edge_size.min(0.6 * teeth.module);
        if s.edge != EdgeStyle::Sharp && edge > 0.05 {
            let tip = r + teeth.module + 0.02;
            let profile: Vec<(f64, f64)> = rims(low, high, s.edge, edge).into_iter().map(|(z, i)| (z, tip - i)).collect();
            body = body.intersection(&turned([c; 2], &profile, color)?);
        }

        // What can be left out between the hub and the rim.
        let level = m.level(g.plane) as i32;
        let head = |j: u32| stacks.iter().find(|s| s.joint == j && s.layers.iter().any(|a| a.link == Some(l.id) && a.level == level)).map_or(0.0, |s| s.head + s.hole - s.pin);
        let hub = (head(l.joints[0]) + 1.6).max(m.width(l) / 2.0).max(m.collar(l.joints[0]) + 0.4);
        let rim = foot - (0.9 * teeth.module).max(1.8);
        let mut cut = vec![];
        let pads: Vec<DVec2> = l.joints[1..].iter().filter(|j| m.carried_by(l, **j).is_some_and(|o| o.id == g.id)).map(|j| m.joint(*j).unwrap().at).collect();
        let mut solid = section(&vec![circle(c, hub)]);
        for (p, j) in pads.iter().zip(&l.joints[1..]) {
            solid = solid.union(&section(&vec![circle(*p, (head(*j) + 1.6).max(m.width(l) / 2.0))]));
        }
        // A bar of this part on the next plane rests on the wheel.
        let mut free = section(&vec![circle(c, rim.max(0.1))]).difference(&solid);
        if rim - hub > 3.0 && s.wheel != WheelStyle::Solid {
            let count = if s.wheel == WheelStyle::Holes { if r > 40.0 { 6 } else { 4 } } else { 5 };
            let at = |i: usize, half: f64| DVec2::from_angle(g.angle + TAU * (i as f64 + half) / count as f64);
            let mut open = manifold3d::CrossSection::empty();
            if s.wheel == WheelStyle::Holes {
                let far = (rim + hub) / 2.0;
                let hole = ((rim - hub) / 2.0).min(far * (PI / count as f64).sin() - 1.0);
                for i in 0..count {
                    open = open.union(&section(&vec![circle(c + at(i, 0.5) * far, hole.max(0.1))]));
                }
                open = open.intersection(&free);
            } else {
                let wide = (m.width(l) * 0.4).max(2.0) / 2.0;
                open = free.difference(&manifold3d::CrossSection::empty());
                for i in 0..count {
                    open = open.difference(&section(&vec![stadium([c, c + at(i, 0.0) * r], wide)]));
                }
                for p in &pads {
                    open = open.difference(&section(&vec![stadium([c, *p], wide)]));
                }
                open = open.intersection(&free);
            }
            // Round corners, and nothing too small to matter.
            let open = crate::planar::grow(&crate::planar::grow(&open, -0.8, false), 0.8, false).simplify(0.01);
            free = free.difference(&crate::planar::grow(&open, 0.8, false));
            for hole in loops_of(&open).into_iter().filter(|l| area(l) > 2.0) {
                cut.push(slab(vec![hole], low - 1.0, high + 1.0, color)?);
            }
        }
        if s.texture != Texture::Smooth {
            let inner = free.intersection(&section(&vec![circle(c, (rim + 0.6).max(0.1))]));
            cut.extend(grooves(&inner, DVec2::from_angle(g.angle), s.texture, high, color)?);
        }
        if !cut.is_empty() {
            body = body.difference(&all(cut));
        }
        // Cut here already, so that a bar of the same part above it stays whole.
        Ok((vec![body], vec![]))
    }

    fn ring(&mut self, l: &Link, g: &Gear) -> Result<Vec<Manifold>, String> {
        let m = self.m;
        let s = m.style(&g.own);
        let color = m.color(&g.own, g.color);
        let (low, high) = m.slab(g.plane, &g.own);
        let c = m.origin(PartRef::Gear(g.id));
        let (r, rim) = (m.radius(g), m.rim(g));
        let teeth = self.teeth(g);
        let outline = teeth.outline();
        for w in m.gears.iter().filter(|w| m.meshed(w.id, g.id)) {
            if g.teeth < w.teeth + 8 {
                self.note(Some(PartRef::Gear(g.id)), format!("{} and {} have almost the same number of teeth, so their tips may touch. A difference of 8 or more is safe.", g.name, w.name));
            }
        }
        // A space of the ring is a tooth of the wheel that would fit in it.
        let half = PI / g.teeth as f64;
        let mut slices = Vec::new();
        for (z, by) in self.lean(g, low, high) {
            let turn = DVec2::from_angle(g.angle + half + by / r);
            slices.push((z, vec![outline.iter().map(|p| c + turn.rotate(*p)).collect::<Vec<_>>()]));
        }
        // A little longer than the ring at both ends, without turning on.
        let (a, b) = (slices[0].1.clone(), slices[slices.len() - 1].1.clone());
        slices.insert(0, (low - 0.05, a));
        slices.push((high + 0.05, b));
        let edge = s.edge_size.min((rim - r - 1.25 * teeth.module) * 0.4);
        let body = turned([c; 2], &rims(low, high, s.edge, edge).into_iter().map(|(z, i)| (z, rim - i)).collect::<Vec<_>>(), color)?;
        let mut out = vec![body.difference(&loft(&slices, color)?)];
        if m.grounded(l) {
            // It stands on the base.
            let wall = turned([c; 2], &[(-m.settings.base * 0.5, rim - edge), (low + edge + 0.1, rim - edge)], color)?;
            let inside = turned([c; 2], &[(-m.settings.base, r + 1.25 * teeth.module + 0.2), (low + 1.0, r + 1.25 * teeth.module + 0.2)], color)?;
            out.push(wall.difference(&inside));
        } else {
            self.note(Some(PartRef::Gear(g.id)), format!("Nothing holds {} on its plane. Hold it still, or it can fall out.", g.name));
        }
        Ok(out)
    }

    fn rack(&mut self, g: &Gear) -> Result<Vec<Manifold>, String> {
        let m = self.m;
        let color = m.color(&g.own, g.color);
        let (low, high) = m.slab(g.plane, &g.own);
        let Some(([a, b], (on, along))) = m.rack_ends(g).zip(m.rack_line(g)) else { return Ok(vec![]) };
        let t = self.teeth(g);
        let up = -m.rack_down(g);
        let half = a.distance(b) / 2.0;
        let middle = (a + b) / 2.0;
        let pitch = PI * t.module;
        let deep = m.rack_rise(g) + self.m.link(g.link).map_or(4.0, |l| m.width(l) / 2.0);
        let lean = self.lean(g, low, high);
        let most = lean.iter().map(|l| l.1.abs()).fold(0.0, f64::max);
        let first = (on - middle).dot(along) + pitch * g.angle / TAU;
        let (foot, tip) = (pitch / 4.0 - t.thin / 2.0 + t.into * t.pressure.tan(), pitch / 4.0 - t.thin / 2.0 - t.out * t.pressure.tan());
        let count = (half / pitch).ceil() as i64 + 1;
        let start = (first / pitch).round();
        let teeth: Vec<f64> = (-count..=count).map(|k| first + (k as f64 - start) * pitch).filter(|x| x.abs() + most + foot < half + 0.01).collect();
        let slices = lean.iter().map(|(z, by)| {
            let mut l: Vec<DVec2> = vec![DVec2::new(half, -t.into), DVec2::new(half, -deep), DVec2::new(-half, -deep), DVec2::new(-half, -t.into)];
            for x in &teeth {
                let x = x + by;
                l.extend([(x - foot, -t.into), (x - tip, t.out), (x + tip, t.out), (x + foot, -t.into)].map(|(x, y)| DVec2::new(x, y)));
            }
            let mut l: Vec<DVec2> = l.into_iter().map(|p| middle + along * p.x + up * p.y).collect();
            if area(&l) < 0.0 {
                l.reverse();
            }
            (*z, vec![l])
        });
        Ok(vec![loft(&slices.collect::<Vec<_>>(), color)?])
    }

    /// Joins the planes of one piece around a joint.
    fn necks(&mut self, j: &Joint) -> Result<(), String> {
        let m = self.m;
        for (a, b) in m.necks(j) {
            let color = a.link.or(b.link).and_then(|l| m.link(l)).map_or(0, |l| {
                m.own_gears(l.id).next().map_or(m.color(&l.own, l.color), |g| m.color(&g.own, g.color))
            });
            let r = m.collar(j.id);
            let body = turned([j.at; 2], &[(a.high - 0.2, r), (b.low + 0.2, r)], color)?;
            self.on(a.group).add.push(body);
        }
        Ok(())
    }

    fn joint(&mut self, s: &Stack, screws: &mut Vec<Screw>) -> Result<(), String> {
        let m = self.m;
        let own = m.joint(s.joint).unwrap().own;
        let style = m.style(&own);
        let c = [s.at; 2];
        let color_of = |l: &Layer| match l.link.and_then(|l| m.link(l)) {
            None => m.settings.style.color.unwrap_or(0),
            Some(k) => {
                let bar = m.has_bar(k) && m.level(k.plane) as i32 == l.level;
                let g = m.own_gears(k.id).find(|g| m.level(g.plane) as i32 == l.level);
                g.filter(|_| !bar).map_or(m.color(&k.own, k.color), |g| m.color(&g.own, g.color))
            }
        };
        let loose = m.color(&own, 7);
        let n = s.layers.len();
        let top = s.layers[n - 1].clone();
        let wide = |l: &Layer| if l.slot { s.slot } else { c };
        let c0 = color_of(&s.layers[0]);

        // Holes.
        for (i, l) in s.layers.iter().enumerate().skip(s.run) {
            let color = color_of(l);
            // On through the solid part up to the next plane of the same piece.
            let high = s.layers.get(i + 1).filter(|u| u.group == l.group).map_or(l.high + 0.3, |u| u.low + 0.1);
            let hole = match s.hold {
                Hold::Shaft(b) => {
                    let bored = l.link.and_then(|k| m.link(k)).filter(|k| k.joints[0] == s.joint).and_then(|k| k.bore);
                    match bored {
                        Some(b) => slab(vec![shaft(s.at, b, style.fit)], l.low - 0.3, high, color)?,
                        None => turned(wide(l), &[(l.low - 0.3, b.size / 2.0 + style.play + 0.1), (high, b.size / 2.0 + style.play + 0.1)], color)?,
                    }
                }
                _ => turned(wide(l), &[(l.low - 0.3, s.hole), (high, s.hole)], color)?,
            };
            self.on(l.group).cut.push(hole);
        }
        for (k, low, high) in m.spacers(s) {
            let r = m.collar(s.joint);
            let ring = turned(c, &[(low, r), (high, r)], loose)?.difference(&turned(c, &[(low - 1.0, s.hole), (high + 1.0, s.hole)], loose)?);
            self.on(Piece::Spacer(s.joint, k)).add.push(ring);
        }
        if let Hold::Shaft(_) = s.hold {
            return Ok(());
        }

        // The pin, from where it starts to where the parts above it begin.
        let start = if s.run > 0 { s.layers[s.run - 1].clone() } else { s.layers[0].clone() };
        let shoulder = s.layers.get(s.run).filter(|u| s.run > 0 && u.level - start.level > 1).map(|u| u.low - m.planes[u.level as usize].gap);
        let deep = ((top.high - top.low) * 0.4).clamp(0.6, 2.0).min((top.high - top.low) * 0.6);
        let ledge = top.high - deep;
        let cone = s.head - s.pin;
        let home = if s.run > 0 { start.group } else { Piece::Pin(s.joint) };
        let color = if s.run > 0 { c0 } else { loose };
        let mut pin: Vec<(f64, f64)> = if s.run > 0 {
            vec![(start.high - (start.high - start.low) * 0.5, s.pin)]
        } else {
            // Loose pins have a cone below, which slides along under the slot.
            let l = &s.layers[0];
            let cut = turned(s.slot, &[(l.low - 0.3, s.head + style.play), (l.low, s.head + style.play), (l.low + cone + 0.1, s.pin + style.play)], c0)?;
            self.on(l.group).cut.push(cut);
            vec![(l.low + 0.05, s.head), (l.low + 0.05 + cone, s.pin)]
        };
        if let Some(z) = shoulder {
            let r = m.collar(s.joint);
            let body = turned(c, &[(start.high - 0.3, r), (z, r)], color)?;
            if s.hold == Hold::Screw { self.on(home).add.push(body) } else { self.on(home).last.push(body) }
        }
        let recess = |b: &mut Self, r: f64| -> Result<(), String> {
            let cut = turned(wide(&top), &[(ledge, r), (top.high + 0.3, r)], color_of(&top))?;
            b.on(top.group).cut.push(cut);
            Ok(())
        };
        match s.hold {
            Hold::Pin => {
                let neck = s.pin * 0.7;
                pin.extend([(ledge + 0.15, s.pin), (ledge + 0.151, neck), (top.high - 0.1, neck)]);
                recess(self, s.head + style.play)?;
                let (low, high) = (ledge + 0.2, top.high - 0.05);
                let cap = turned(c, &[(low, s.head), (high, s.head)], loose)?;
                let hole = neck + style.fit;
                let cap = cap.difference(&turned(c, &[(low - 1.0, hole), (high + 1.0, hole)], loose)?);
                self.on(Piece::Cap(s.joint)).add.push(cap);
            }
            Hold::Snap => {
                let hook = s.hole + 0.35;
                pin.extend([(ledge + 0.15, s.pin), (ledge + 0.151, hook), (ledge + 0.3, hook), (top.high - 0.05, (s.pin - 0.4).max(0.5))]);
                recess(self, hook + style.play + 0.1)?;
            }
            Hold::InPlace => {
                let gap = style.play;
                let cone = cone.min((top.high - top.low) * 0.6);
                pin.extend([(top.high - 0.05 - cone, s.pin), (top.high - 0.05, s.pin + cone)]);
                let cut = turned(wide(&top), &[(top.high - 0.05 - cone, s.pin + gap), (top.high - 0.05, s.pin + cone + gap), (top.high + 0.3, s.pin + cone + gap)], color_of(&top))?;
                self.on(top.group).cut.push(cut);
            }
            Hold::Screw => {
                // It cuts its own thread in the lowest part.
                let pilot = s.pin * 0.84;
                let low = s.layers[0].low;
                let hole = turned(c, &[(low - 0.3, pilot), (shoulder.unwrap_or(start.high) + 0.3, pilot)], c0)?;
                self.on(home).cut.push(hole);
                let head = s.pin * 1.9;
                let cone = (head - s.pin).min((top.high - top.low) * 0.7);
                let cut = turned(wide(&top), &[(top.high - cone, head - cone + style.play), (top.high, head + style.play), (top.high + 0.3, head + style.play)], color_of(&top))?;
                self.on(top.group).cut.push(cut);
                let room = top.high - low;
                const LENGTHS: [f64; 17] = [4.0, 5.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0, 18.0, 20.0, 25.0, 30.0, 35.0, 40.0, 45.0, 50.0, 60.0];
                let length = LENGTHS.iter().copied().filter(|l| *l <= room + 0.01).fold(LENGTHS[0], f64::max);
                let grip = length - (top.high - shoulder.unwrap_or(start.high));
                if grip < s.pin * 1.5 {
                    self.weak.push((s.joint, grip.max(0.0)));
                }
                match screws.iter_mut().find(|o| o.size == s.pin * 2.0 && o.length == length) {
                    Some(o) => o.count += 1,
                    None => screws.push(Screw { size: s.pin * 2.0, length, count: 1 }),
                }
                return Ok(());
            }
            Hold::Shaft(_) => unreachable!(),
        }
        let mut body = turned(c, &pin, color)?;
        if s.hold == Hold::Snap {
            // Split, so that the hooks can move together.
            let low = (top.high - s.pin * 5.0).max(pin[0].0.max(start.high) + 0.3);
            let half = (s.hole + 0.35 - s.pin).max(0.2) + 0.25;
            let far = s.pin * 3.0;
            let l = vec![DVec2::new(-half, -far), DVec2::new(half, -far), DVec2::new(half, far), DVec2::new(-half, far)];
            body = body.difference(&slab(vec![l.into_iter().map(|p| s.at + p).collect()], low, top.high + 1.0, color)?);
        }
        let w = self.on(home);
        if s.run > 0 { w.last.push(body) } else { w.add.push(body) }
        Ok(())
    }

    /// Things that will not work as they are.
    fn check(&mut self, stacks: &[Stack]) {
        let m = self.m;
        // The same trouble at several joints is told once.
        let mut tight: Vec<(&Joint, f64)> = Vec::new();
        let mut thin: Vec<&Joint> = Vec::new();
        let mut sticky: Vec<&Joint> = Vec::new();
        let mut sliding: Vec<&Joint> = Vec::new();
        for s in stacks {
            let joint = m.joint(s.joint).unwrap();
            let style = m.style(&joint.own);
            let top = &s.layers[s.layers.len() - 1];
            let need = match s.hold {
                Hold::Pin | Hold::InPlace => s.pin + 0.6 + style.play * if s.hold == Hold::Pin { 2.0 } else { 1.0 } + 0.8,
                Hold::Snap => s.hole + 0.45 + style.play + 0.8,
                Hold::Screw => s.pin * 1.9 + style.play + 0.4,
                Hold::Shaft(b) => b.size / 2.0 * 1.16 + 1.2,
            };
            let least = s.layers.iter().map(|l| l.room).fold(f64::MAX, f64::min);
            if least < need - 1e-6 {
                tight.push((joint, need));
            }
            if !matches!(s.hold, Hold::Shaft(_)) && top.high - top.low < 1.99 {
                thin.push(joint);
            }
            if s.hold == Hold::InPlace && style.play < 0.25 {
                sticky.push(joint);
            }
            if s.hold == Hold::Pin && style.joint == JointKind::Screw {
                sliding.push(joint);
            }
        }
        let first = |l: &[&Joint]| l.first().map(|j| PartRef::Pin(j.id));
        if !tight.is_empty() {
            let need = tight.iter().map(|t| t.1).fold(0.0, f64::max);
            let l: Vec<&Joint> = tight.iter().map(|t| t.0).collect();
            self.note(first(&l), format!("There is too little room around {}. Make the parts there at least {:.1} mm wide, or the pins thinner.", names(&l), (need * 20.0 - 1e-6).ceil() / 10.0));
        }
        if !thin.is_empty() {
            self.note(first(&thin), format!("The top part at {} is thinner than 2 mm, which leaves little to hold on to.", names(&thin)));
        }
        if !sticky.is_empty() {
            self.note(first(&sticky), format!("Printed in place, {} may stick together. Use at least 0.25 mm of play.", names(&sticky)));
        }
        if !sliding.is_empty() {
            self.note(first(&sliding), format!("A screw cannot slide in a slot, so there is a printed pin at {}.", names(&sliding)));
        }
        if !self.weak.is_empty() {
            let l: Vec<&Joint> = self.weak.iter().filter_map(|w| m.joint(w.0)).collect();
            let least = self.weak.iter().map(|w| w.1).fold(f64::MAX, f64::min);
            self.note(first(&l), format!("The screws at {} hold on to only {:.1} mm. Make the lowest part there thicker.", names(&l), least));
        }
        for l in &m.links {
            let mut planes: Vec<i32> = Vec::new();
            if m.has_bar(l) {
                planes.push(m.level(l.plane) as i32);
            }
            planes.extend(m.own_gears(l.id).map(|g| m.level(g.plane) as i32));
            if m.grounded(l) {
                planes.push(-1);
            }
            planes.sort();
            planes.dedup();
            // Follow what is joined, starting from the lowest plane.
            let necks: Vec<(i32, i32)> = l.joints.iter().filter_map(|j| m.joint(*j)).flat_map(|j| m.necks(j)).filter(|(a, b)| [a, b].iter().all(|o| o.link == Some(l.id) || m.grounded(l))).map(|(a, b)| (a.level, b.level)).collect();
            let mut held = vec![planes[0]];
            let ring = m.own_gears(l.id).any(|g| g.kind == GearKind::Ring) && m.grounded(l);
            let mut i = 0;
            while i < held.len() {
                let a = held[i];
                held.extend(necks.iter().filter_map(|(x, y)| if *x == a { Some(*y) } else if *y == a { Some(*x) } else { None }).filter(|o| !held.contains(o)).collect::<HashSet<_>>());
                i += 1;
            }
            if !ring && planes.iter().any(|p| !held.contains(p)) {
                self.note(Some(PartRef::Link(l.id)), format!("{} is on planes that nothing joins, because another part is between them. Press Arrange, or put its parts on neighboring planes.", l.name));
            }
        }
    }
}

/// "A", "A and B", or "A, B and C".
fn names(l: &[&Joint]) -> String {
    let all: Vec<&str> = l.iter().map(|j| j.name.as_str()).collect();
    match all.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => all.concat(),
    }
}

pub(crate) fn shaft(c: DVec2, b: Bore, fit: f64) -> Vec<DVec2> {
    let r = b.size / 2.0 + fit;
    match b.shape {
        BoreShape::Round => circle(c, r),
        BoreShape::Hex => (0..6).map(|i| c + DVec2::from_angle(TAU * (i as f64 + 0.5) / 6.0) * r / (PI / 6.0).cos()).collect(),
        BoreShape::D => {
            let flat = b.size / 2.0 - (b.size * 0.1).clamp(0.3, 1.0) + fit;
            let half = (flat / r).acos();
            let n = 48;
            (0..=n).map(|i| c + DVec2::from_angle(half + (TAU - 2.0 * half) * i as f64 / n as f64) * r).collect()
        }
        BoreShape::Key => {
            // A square key, half of it in the wheel.
            let half = b.size * 0.125 + fit;
            let far = b.size / 2.0 + b.size * 0.125 + fit;
            let a = (half / r).asin();
            let n = 48;
            let mut l: Vec<DVec2> = (0..=n).map(|i| c + DVec2::from_angle(a + (TAU - 2.0 * a) * i as f64 / n as f64) * r).collect();
            l.extend([c + DVec2::new(far, -half), c + DVec2::new(far, half)]);
            l
        }
    }
}

/// Fine grooves in a top face.
fn grooves(on: &manifold3d::CrossSection, along: DVec2, kind: Texture, high: f64, color: u8) -> Result<Vec<Manifold>, String> {
    let all = loops_of(on);
    let Some([a, b]) = crate::planar::bounds(all.iter().flatten()) else { return Ok(vec![]) };
    let (c, far) = ((a + b) / 2.0, a.distance(b) / 2.0 + 2.0);
    let turns: &[f64] = if kind == Texture::Grid { &[45.0, -45.0] } else { &[45.0] };
    let mut lines = manifold3d::CrossSection::empty();
    for t in turns {
        let d = DVec2::from_angle(t.to_radians()).rotate(along);
        let n = (far / 2.4).ceil() as i32;
        let strips: Loops = (-n..=n)
            .map(|i| {
                let m = c + d.perp() * i as f64 * 2.4;
                let (l, w) = (d * far, d.perp() * 0.35);
                vec![m - l - w, m + l - w, m + l + w, m - l + w]
            })
            .collect();
        lines = lines.union(&section(&strips));
    }
    let cut = loops_of(&lines.intersection(on).simplify(0.005));
    if cut.is_empty() { Ok(vec![]) } else { Ok(vec![slab(cut, high - 0.3, high + 0.3, color)?]) }
}

// ---- What comes out ----

impl Built {
    /// Its box, the way it is printed.
    fn lying(&self) -> Aabb {
        let b = self.mesh.bounds();
        let (min, max) = (b.min, b.max);
        if self.flip { Aabb { min: Vec3::new(min.x, -max.y, -max.z), max: Vec3::new(max.x, -min.y, -min.z) } } else { b }
    }
}

impl Parts {
    /// Where each piece goes: put together, or next to each other on the bed.
    pub fn places(&self, m: &Mechanism) -> Vec<Placement> {
        let lift = m.settings.base;
        if !m.flat {
            return self.built.iter().map(|b| Placement::at(b.origin.extend(lift))).collect();
        }
        let mut groups: Vec<(usize, Aabb)> = Vec::new();
        for b in &self.built {
            let o = b.origin.extend(0.0).as_vec3();
            let own = b.lying();
            let own = Aabb { min: own.min + o, max: own.max + o };
            match groups.iter_mut().find(|g| g.0 == b.cluster) {
                Some(g) => g.1 = g.1.union(own),
                None => groups.push((b.cluster, own)),
            }
        }
        // Rows of falling depth, as wide as the bed or as the widest piece.
        groups.sort_by(|a, b| b.1.size().y.total_cmp(&a.1.size().y));
        const GAP: f32 = 4.0;
        let area: f32 = groups.iter().map(|g| (g.1.size().x + GAP) * (g.1.size().y + GAP)).sum();
        let widest = groups.iter().map(|g| g.1.size().x).fold(0.0, f32::max);
        let wide = (area.sqrt() * 1.2).min(BED as f32 - 6.0).max(widest);
        let (mut at, mut row) = (Vec3::ZERO, 0f32);
        let mut to: HashMap<usize, Vec3> = HashMap::new();
        for (id, b) in &groups {
            let size = b.size();
            if at.x > 0.0 && at.x + size.x > wide {
                at = Vec3::new(0.0, at.y + row + GAP, 0.0);
                row = 0.0;
            }
            to.insert(*id, at - b.min);
            at.x += size.x + GAP;
            row = row.max(size.y);
        }
        let middle = Vec3::new(wide, at.y + row, 0.0) / 2.0;
        let turn = |flip: bool| if flip { DQuat::from_rotation_x(PI) } else { DQuat::IDENTITY };
        self.built.iter().map(|b| Placement { rot: turn(b.flip), ..Placement::at(b.origin.extend(0.0) + (to[&b.cluster] - middle).as_dvec3()) }).collect()
    }

    /// Pieces of the same shape together, the largest first.
    pub fn list(&self, m: &Mechanism) -> Vec<Row> {
        let mut out: Vec<(Row, [i64; 5])> = Vec::new();
        for b in &self.built {
            let mut size = b.mesh.bounds().size();
            let outline = hull(&b.mesh.positions.iter().map(|p| p.truncate().as_dvec2()).collect::<Vec<_>>());
            // Along its length, whichever way it lies.
            let along = (0..outline.len()).map(|i| (outline[(i + 1) % outline.len()] - outline[i]).normalize_or(DVec2::X)).map(|d| {
                let far = |d: DVec2| outline.iter().map(|p| p.dot(d)).fold([f64::MAX, f64::MIN], |r, v| [r[0].min(v), r[1].max(v)]);
                let [x, y] = [far(d), far(d.perp())].map(|r| r[1] - r[0]);
                [x.max(y), x.min(y)]
            });
            if let Some([x, y]) = along.min_by(|a, b| (a[0] * a[1]).total_cmp(&(b[0] * b[1]))) {
                (size.x, size.y) = (x as f32, y as f32);
            }
            // Turned pieces are still the same, so compare what does not turn.
            let kind = match b.piece {
                Piece::Base => 0,
                Piece::Link(_) => 1,
                Piece::Pin(_) => 2,
                Piece::Cap(_) => 3,
                Piece::Spacer(..) => 4,
            };
            let reach = b.mesh.positions.iter().map(|p| p.truncate().length()).fold(0.0, f32::max);
            let key = [kind, (b.mesh.volume() * 4.0).round() as i64, (size.z * 50.0).round() as i64, (reach * 20.0).round() as i64, b.support as i64];
            let name = m.piece_name(b.piece);
            let own = m.members(b.piece);
            match out.iter_mut().find(|o| o.1 == key) {
                Some((r, _)) => {
                    r.pieces.push(b.piece);
                    r.names.push(name);
                    r.members.extend(own);
                }
                None => out.push((Row { pieces: vec![b.piece], members: own, names: vec![name], size: size.to_array().map(|v| (v as f64 * 10.0).round() / 10.0), support: b.support }, key)),
            }
        }
        out.sort_by_key(|o| (o.1[0], -o.1[1]));
        out.into_iter().map(|o| o.0).collect()
    }
}
