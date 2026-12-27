//! What makes a head something to wear: how it opens and closes, air, bands, the
//! line for the wig, and the cuts that let it fit on the bed of a printer.
//!
//! All of it is worked out while the seam is upright, unless it says otherwise.

use super::*;

/// How much of the head there is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cover {
    /// All around, in two halves.
    Full,
    /// One shell that ends below the back of the head. It is pulled on from above.
    Most,
    /// Only the front half, held by bands.
    Half,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opens {
    Hinge,
    /// The back comes off as a whole.
    Lift,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closing {
    Magnets,
    Latches,
    Screws,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wig {
    None,
    /// Only the line where the hair begins.
    Line,
    /// The line, and shallow places for hook and loop.
    Tape,
    Sew,
    Magnets,
}

/// An opening for air: its middle, and how large it is in mm2.
#[derive(Clone, Copy, Debug)]
pub struct Air {
    pub at: DVec3,
    pub area: f64,
    pub place: Place,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Mouth,
    Eyes,
    Behind,
}
/// What the rules for toys that enclose a head ask for: this much in all, and
/// openings that are this far from each other.
pub const AIR: f64 = 1300.0;
pub const AIR_APART: f64 = 150.0;

// ---- Solids beside the skin ----

/// A solid from its outline and height, moved to its place. It comes out the
/// right way around, whichever way the three directions turn.
pub(super) fn prism(mut outline: Vec<DVec2>, from: f64, to: f64, color: u8, place: impl Fn(DVec3) -> DVec3) -> Result<Manifold, String> {
    if (0..outline.len()).map(|i| outline[i].perp_dot(outline[(i + 1) % outline.len()])).sum::<f64>() < 0.0 {
        outline.reverse();
    }
    let mut m = from_manifold(&slab(vec![outline], from, to, color)?)?;
    let o = place(DVec3::ZERO);
    let [x, y, z] = [DVec3::X, DVec3::Y, DVec3::Z].map(|a| place(a) - o);
    m.positions.iter_mut().for_each(|p| *p = place(p.as_dvec3()).as_vec3());
    if x.cross(y).dot(z) < 0.0 {
        m.tris.iter_mut().for_each(|t| t.swap(1, 2));
    }
    to_manifold(&m)
}
fn rect(low: [f64; 2], high: [f64; 2]) -> Vec<DVec2> {
    vec![DVec2::new(low[0], low[1]), DVec2::new(high[0], low[1]), DVec2::new(high[0], high[1]), DVec2::new(low[0], high[1])]
}

/// A place on the skin: how deep below it, how far along it, and the third way.
#[derive(Clone, Copy)]
struct Spot {
    at: DVec3,
    out: DVec3,
    along: DVec3,
    side: DVec3,
}
impl Spot {
    /// `along` need not lie in the skin. The way out is turned until it is square to it.
    fn new(at: DVec3, out: DVec3, along: DVec3) -> Self {
        let out = (out - along * out.dot(along)).normalize_or(DVec3::X);
        Self { at, out, along, side: along.cross(out) }
    }
    /// The other way around: the way out stays.
    fn flat(at: DVec3, out: DVec3, up: DVec3) -> Self {
        let along = (up - out * up.dot(out)).normalize_or(DVec3::X);
        Self { at, out, along, side: along.cross(out) }
    }
    fn on(&self, deep: f64, side: f64, along: f64) -> DVec3 {
        self.at - self.out * deep + self.side * side + self.along * along
    }
    /// From and to: how deep, how far to the side, and along.
    fn block(&self, deep: [f64; 2], side: [f64; 2], along: [f64; 2], color: u8) -> Result<Manifold, String> {
        prism(rect([deep[0], side[0]], [deep[1], side[1]]), along[0], along[1], color, |p| self.on(p.x, p.y, p.z))
    }
    /// An outline of side and along, going down into the skin.
    fn drill(&self, outline: Vec<DVec2>, deep: [f64; 2], color: u8) -> Result<Manifold, String> {
        prism(outline, deep[0], deep[1], color, |p| self.on(p.z, p.x, p.y))
    }
}
/// The same shape on the other side.
fn both_sides(m: Manifold) -> Result<[Manifold; 2], String> {
    let other = mirrored(&m)?;
    Ok([m, other])
}

// ---- What holds the halves together ----

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Hold {
    Magnet([f64; 2]),
    Peg,
    Latch,
    Screw,
}
/// What is beside the seam at one side: where it touches the skin, where its middle is,
/// and how thick it is.
pub(super) struct Post {
    pub skin: DVec3,
    out: DVec3,
    pub middle: DVec3,
    pub r: f64,
    hold: Hold,
}
/// How far they go along the seam to each side.
pub(super) const POST: f64 = 7.0;

/// Along the seam at one side: above, beside and below the ear, and on the crown
/// where there is no hinge. The upper ones are small, where the head leaves room.
pub(super) fn posts(f: &Face, plain: &[DVec3], np: &[DVec3], edge: f64) -> Result<Vec<Post>, String> {
    if f.cover != Cover::Full {
        return Ok(vec![]);
    }
    let low = match f.closing { Closing::Magnets => Hold::Magnet(MAGNET), Closing::Latches => Hold::Latch, Closing::Screws => Hold::Screw };
    let high = if f.closing == Closing::Magnets { Hold::Magnet(SMALL) } else { Hold::Peg };
    let half = if let Hold::Magnet(m) = low { m[0] / 2.0 } else { 6.0 };
    // To the side counts only on the crown.
    let mut list = vec![(None, 0.65 * f.crown, high), (None, 14.0, Hold::Peg), (None, (edge + half + 3.5).clamp(-52.0, 0.0), low)];
    if f.opens == Opens::Lift {
        list.push((Some(26.0), 1.2 * f.crown, if low == Hold::Magnet(MAGNET) { high } else { low }));
    }
    list.into_iter().map(|(x, z, hold)| {
        let near = plain.iter().zip(np).filter(|(p, _)| p.x > 0.0).min_by(|(a, _), (b, _)| {
            let far = |p: &DVec3| (p.y - f.seam).powi(2) + x.map_or((p.z - z).powi(2), |x: f64| (p.x - x).powi(2) + if p.z < 0.0 { 1e6 } else { 0.0 });
            far(a).total_cmp(&far(b))
        });
        let (p, n) = near.ok_or("The head has no sides.")?;
        let r = match hold { Hold::Magnet(m) if m[0] > 6.0 => m[0] / 2.0 + 2.0, Hold::Magnet(m) => m[0] / 2.0 + 1.2, Hold::Peg => 4.5, Hold::Latch => 3.5, Hold::Screw => 3.2 };
        Ok(Post { skin: *p, out: *n, middle: *p - *n * (f.wall + r - 0.8), r, hold })
    }).collect()
}

/// A latch: an arm on the back that bends while a small ramp passes a step in the front.
/// Pulled hard enough it lets go again, so nobody is locked in.
const ARM: [f64; 2] = [1.1, 2.9];
const CATCH: f64 = 0.8;
/// How far before the seam the ramp is highest.
const PEAK: f64 = 13.5;

/// The skin with the seam upright, and what else is needed to put things on it.
pub(super) struct Shell<'a> {
    pub f: &'a Face,
    pub s: &'a Skin,
    pub np: &'a [DVec3],
    pub inside: &'a Manifold,
    pub outside: &'a Manifold,
    /// Where the seam meets the lower edge.
    pub edge: f64,
    pub color: u8,
}

/// Gives the halves their hinge at the crown, and what holds them together at the sides.
pub(super) fn join(sh: &Shell, [front, back]: [Manifold; 2]) -> Result<[Manifold; 2], String> {
    let Shell { f, s, np, inside, outside, edge, color } = *sh;
    // What is put on and what is cut away, for the front and the back. All at once is much faster.
    let (mut on, mut off) = ([vec![], vec![]], [vec![], vec![]]);
    if f.opens == Opens::Hinge {
        let at = rod(f, s);
        let long = HINGE / KNUCKLES as f64;
        for i in 0..KNUCKLES {
            let from = -HINGE / 2.0 + i as f64 * long;
            let to_front = i % 2 == 0;
            let way = if to_front { -1.0 } else { 1.0 };
            // Only the barrel itself reaches past the seam.
            let foot = [DVec2::new(at.x + way * 22.0, at.y - 9.0), DVec2::new(at.x + way * 0.1, at.y - 9.0), DVec2::new(at.x + way * 0.1, at.y + BARREL * 0.99)];
            let web = hull(circle(at, BARREL).into_iter().filter(|p| (p.x - at.x) * way > 0.1).chain(foot).collect());
            let one = |l: Vec<DVec2>| bar(l, true, from + 0.2, from + long - 0.2, color);
            let leaf = one(web)?.union(&one(circle(at, BARREL))?).difference(inside);
            // The other half keeps clear of it, also while it opens.
            let clear = bar(circle(at, BARREL + 0.5), true, from - 0.2, from + long + 0.2, color)?;
            let own = if to_front { 0 } else { 1 };
            on[own].push(leaf);
            off[1 - own].push(clear);
        }
        let rod = bar(circle(at, ROD / 2.0 + 0.2), true, -HINGE, HINGE, color)?;
        off.iter_mut().for_each(|o| o.push(rod.clone()));
    }
    // The tongue of a screw lies on the inside of the other half.
    let deeper = || solid(&moved(&s.plain, np, -(f.wall + 0.3)), &s.tris, color);

    for Post { skin: p, out, middle: c, r, hold } in posts(f, &s.plain, np, edge)? {
        let c = DVec2::new(c.z, c.x);
        // A bar along y has its outline in height and side.
        let post = |r: f64, from: f64, to: f64| bar(circle(c, r), false, from, to, color);
        let toward = DVec2::new(p.z, p.x);
        let boss = |from: f64, to: f64| -> Result<Manifold, String> {
            Ok(bar(hull(circle(c, r).into_iter().chain(circle(toward, r * 0.8)).collect()), false, from, to, color)?.intersection(outside))
        };
        // Here `along` runs to the back, from the seam on.
        let spot = Spot::new(DVec3::new(p.x, f.seam, p.z), out, DVec3::Y);
        let w = f.wall;
        let (mut puts, mut cuts): ([Vec<Manifold>; 2], [Vec<Manifold>; 2]) = Default::default();
        match hold {
            Hold::Magnet([wide, thick]) => {
                puts[0].push(boss(f.seam - POST, f.seam)?);
                puts[1].push(boss(f.seam, f.seam + POST)?);
                let pocket = post(wide / 2.0 + 0.1, f.seam - thick - 0.2, f.seam + thick + 0.2)?;
                cuts.iter_mut().for_each(|o| o.push(pocket.clone()));
            }
            Hold::Peg => {
                puts[0].push(boss(f.seam - POST, f.seam)?);
                puts[1].push(boss(f.seam, f.seam + POST)?);
                puts[0].push(post(2.5, f.seam - 1.0, f.seam + 4.0)?);
                cuts[1].push(post(2.75, f.seam - 1.0, f.seam + 4.5)?);
            }
            Hold::Latch => {
                let (arm, throat) = (ARM.map(|d| w + d), w + ARM[1] + 0.3);
                puts[0].push(spot.block([-12.0, throat + CATCH + 2.2], [-7.6, 7.6], [-19.5, 0.0], color)?.intersection(outside));
                cuts[0].push(spot.block([w + 0.1, throat], [-5.7, 5.7], [-17.5, 1.0], color)?);
                cuts[0].push(spot.block([w + 0.1, throat + CATCH + 0.3], [-5.7, 5.7], [-17.5, 0.9 - PEAK], color)?);
                // Past the step it runs free again.
                cuts[0].push(spot.block([w + 0.1, throat + CATCH + 0.3], [-5.7, 5.7], [4.0 - PEAK, 1.0], color)?);
                puts[1].push(spot.block([-12.0, arm[1]], [-7.6, 7.6], [0.0, 6.0], color)?.intersection(outside));
                puts[1].push(spot.block(arm, [-5.0, 5.0], [-16.5, 1.0], color)?);
                let ramp = vec![DVec2::new(arm[1] - 0.5, -16.5), DVec2::new(arm[1], -16.5), DVec2::new(arm[1] + CATCH + 0.3, -PEAK - 0.5), DVec2::new(arm[1] + CATCH + 0.3, -PEAK), DVec2::new(arm[1], CATCH + 0.3 - PEAK), DVec2::new(arm[1] - 0.5, CATCH + 0.3 - PEAK)];
                puts[1].push(prism(ramp, -5.0, 5.0, color, |p| spot.on(p.x, p.z, p.y))?);
            }
            Hold::Screw => {
                let (thick, y) = (w + 5.3, 8.0);
                puts[0].push(spot.block([-12.0, thick], [-6.5, 6.5], [-9.0, 0.0], color)?.intersection(outside));
                puts[0].push(spot.block([-12.0, thick], [-6.5, 6.5], [-1.0, y + 6.5], color)?.intersection(&deeper()?));
                let ring = |r: f64, n: usize| -> Vec<DVec2> { (0..n).map(|i| DVec2::new(0.0, y) + DVec2::from_angle(i as f64 / n as f64 * std::f64::consts::TAU) * r).collect() };
                let hole = spot.drill(ring(1.7, 32), [-15.0, w + 12.0], color)?;
                let nut = spot.drill(ring(5.7 / 3f64.sqrt(), 6), [thick - 2.6, w + 12.0], color)?;
                // The head of the screw lies flat in the skin.
                let mut cone = from_manifold(&spot.drill(ring(1.0, 32), [-0.3, 1.5], color)?)?;
                for p in &mut cone.positions {
                    let v = p.as_dvec3() - spot.on(0.0, 0.0, y);
                    let deep = -v.dot(spot.out);
                    *p = (spot.on(deep, 0.0, y) + (v + spot.out * deep) * (3.2 - (deep + 0.3) * 0.84)).as_vec3();
                }
                let head = spot.drill(ring(3.2, 32), [-15.0, -0.25], color)?;
                cuts[0].extend([hole.clone(), nut]);
                cuts[1].extend([hole, to_manifold(&cone)?, head]);
            }
        }
        for i in [0, 1] {
            for m in std::mem::take(&mut puts[i]) { on[i].extend(both_sides(m)?) }
            for m in std::mem::take(&mut cuts[i]) { off[i].extend(both_sides(m)?) }
        }
    }
    let [a, b] = [0, 1].map(|i| Manifold::batch_union(&on[i]).difference(&Manifold::batch_union(&off[i])));
    Ok([front.difference(&Manifold::batch_union(&off[0])).union(&a), back.difference(&Manifold::batch_union(&off[1])).union(&b)])
}

// ---- Bands ----

/// A half face hangs in elastic bands: one around the back, from slots above the ears,
/// and one over the crown that keeps it from sliding down.
pub(super) fn bands(sh: &Shell, front: Manifold) -> Result<Manifold, String> {
    let Shell { f, s, np, outside, color, .. } = *sh;
    let long = f.band + 2.0;
    // Clear of the ear, which ends about here.
    let above = lean(DVec3::new(0.0, EAR.x, EAR.y + f.fine.ear_up + 32.0 * f.ears.max(0.8)), 1.0).z + long / 2.0 + 7.0;
    let y = f.seam - 11.0;
    let find = |far: &dyn Fn(&DVec3) -> f64| s.plain.iter().zip(np).filter(|(p, _)| p.z > -20.0 && p.x > -0.1).min_by(|(a, _), (b, _)| far(a).total_cmp(&far(b))).ok_or("The head has no sides.");
    let side = find(&|p| (p.y - y).powi(2) + (p.z - above).powi(2) + if p.x < 5.0 { 1e6 } else { 0.0 })?;
    let top = find(&|p| (p.y - y).powi(2) + p.x.powi(2) + if p.z < 20.0 { 1e6 } else { 0.0 })?;
    let mut shell = front;
    for (spot, twice) in [(Spot::flat(*side.0, *side.1, DVec3::Z), true), (Spot::flat(*top.0, *top.1, DVec3::X), false)] {
        // Thicker around the slot, as the band pulls there.
        let rim = spot.block([-12.0, f.wall + 1.8], [-6.0, 6.0], [-long / 2.0 - 5.0, long / 2.0 + 5.0], color)?.intersection(outside).trim_by_plane([0.0, -1.0, 0.0], -f.seam);
        let slot = spot.block([-15.0, f.wall + 15.0], [-1.75, 1.75], [-long / 2.0, long / 2.0], color)?;
        if twice {
            for (rim, slot) in both_sides(rim)?.into_iter().zip(both_sides(slot)?) {
                shell = shell.union(&rim).difference(&slot);
            }
        } else {
            shell = shell.union(&rim).difference(&slot);
        }
    }
    Ok(shell)
}

// ---- The wig ----

/// Where a line from inside meets the skin, and the way out there.
fn on_skin(s: &Skin, normals: &[DVec3], from: DVec3, way: DVec3) -> Option<(DVec3, DVec3)> {
    s.tris.par_iter().find_map_any(|t| {
        let [a, b, c] = t.map(|i| s.shown[i as usize]);
        let (u, v) = (b - a, c - a);
        let h = way.cross(v);
        let d = u.dot(h);
        if d.abs() < 1e-12 {
            return None;
        }
        let q = from - a;
        let x = q.dot(h) / d;
        let r = q.cross(u);
        let y = way.dot(r) / d;
        let far = v.dot(r) / d;
        (x >= 0.0 && y >= 0.0 && x + y <= 1.0 && far > 0.0).then(|| (from + way * far, t.iter().map(|i| normals[*i as usize]).sum::<DVec3>().normalize()))
    })
}
/// How high the hair begins, by how far to the side one looks, in degrees and as a share of the crown.
const HAIR: [[f64; 2]; 7] = [[0.0, 0.62], [20.0, 0.61], [38.0, 0.55], [52.0, 0.42], [62.0, 0.25], [70.0, 0.06], [76.0, -0.08]];
pub(super) fn hairline(f: &Face, degrees: f64) -> f64 {
    Line::new(&HAIR).at(degrees.abs()) * f.crown
}
/// The line where the wig begins, a groove across the forehead from ear to ear, and what holds the wig.
/// The seam still leans here. Gives what is put on and what is cut away.
pub(super) fn wig(f: &Face, s: &Skin, ns: &[DVec3], outside: &Manifold, color: u8) -> Result<(Vec<Manifold>, Vec<Manifold>), String> {
    const STEPS: usize = 76;
    let look = |a: f64, up: f64| on_skin(s, ns, DVec3::new(0.0, -6.0, hairline(f, a) + up), DVec3::new(a.to_radians().sin(), -a.to_radians().cos(), 0.0));
    let path: Vec<(DVec3, DVec3)> = (0..=2 * STEPS).filter_map(|i| look(i as f64 - STEPS as f64, 0.0)).collect();
    if path.len() < 20 {
        return Err("The line for the wig finds no place on this head.".into());
    }
    let n = path.len();
    let deep = (f.wall - 1.4).clamp(0.5, 0.9);
    const RING: usize = 12;
    let mut tube = TriMesh::default();
    let mut points = vec![];
    for (i, (p, out)) in path.iter().enumerate() {
        let along = (path[(i + 1).min(n - 1)].0 - path[i.saturating_sub(1)].0).normalize();
        let side = along.cross(*out).normalize();
        // Round below, and wide open above.
        points.extend((0..RING).map(|k| DVec2::from_angle(k as f64 / RING as f64 * std::f64::consts::TAU) * 1.2).map(|q| *p + *out * (q.y + 1.2 - deep) + side * q.x));
    }
    let ring = RING as u32;
    let mut tris = vec![];
    for i in 0..n as u32 - 1 {
        for k in 0..ring {
            let (a, b) = (i * ring + k, i * ring + (k + 1) % ring);
            tris.extend([[a, b, b + ring], [a, b + ring, a + ring]]);
        }
    }
    let last = (n as u32 - 1) * ring;
    for k in 1..ring - 1 {
        tris.extend([[0, k + 1, k], [last, last + k, last + k + 1]]);
    }
    std::mem::swap(&mut tube, &mut TriMesh::new(points.iter().map(|p| p.as_vec3()).collect(), tris, rgba(color)));
    let mut groove = to_manifold(&tube)?;
    if groove.volume() < 0.0 {
        tube.tris.iter_mut().for_each(|t| t.swap(1, 2));
        groove = to_manifold(&tube)?;
    }
    let (mut on, mut off) = (vec![], vec![groove]);
    // Behind the line, where the hair covers it.
    let behind = |a: f64, up: f64| look(a, up).map(|(p, out)| Spot::flat(p, out, DVec3::Z));
    match f.wig {
        Wig::Tape => {
            let layer = outside.difference(&solid(&moved(&s.shown, ns, -(f.wall - 1.6).clamp(0.4, 0.8)), &s.tris, color)?);
            // On the forehead it lies across, at the sides it stands.
            for (a, up, [w, h]) in [(0.0, 13.0, [15.0, 9.0]), (-64.0, 26.0, [9.0, 15.0]), (64.0, 26.0, [9.0, 15.0])] {
                if let Some(p) = behind(a, up) {
                    off.push(p.block([-15.0, 8.0], [-w, w], [-h, h], color)?.intersection(&layer));
                }
            }
        }
        Wig::Sew => {
            // Pairs of holes, for a stitch each.
            for a in (-3..=3).map(|i| i as f64 * 19.0) {
                for da in [-1.6, 1.6] {
                    if let Some(p) = behind(a + da, 6.0) {
                        off.push(p.drill(circle(DVec2::ZERO, 0.9), [-5.0, f.wall + 6.0], color)?);
                    }
                }
            }
        }
        Wig::Magnets => {
            for a in [-62.0, -34.0, 0.0, 34.0, 62.0] {
                if let Some(p) = behind(a, 10.0) {
                    // Put in from inside, with a thin skin before them.
                    let skin = 0.8;
                    on.push(p.drill(circle(DVec2::ZERO, SMALL[0] / 2.0 + 1.5), [f.wall - 1.0, (skin + SMALL[1] + 0.4).max(f.wall)], color)?);
                    off.push(p.drill(circle(DVec2::ZERO, SMALL[0] / 2.0 + 0.1), [skin, f.wall + 8.0], color)?);
                }
            }
        }
        Wig::None | Wig::Line => {}
    }
    Ok((on, off))
}

// ---- Cuts for the bed ----

/// A cut across one half: square to which way, where along it, and in which part of the half.
#[derive(Clone, Debug)]
pub(super) struct Cut {
    axis: usize,
    at: f64,
    within: Region,
}
/// A part of a half, from and to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Region {
    low: DVec3,
    high: DVec3,
}
const FAR: f64 = 1e3;
impl Region {
    const ALL: Self = Self { low: DVec3::splat(-FAR), high: DVec3::splat(FAR) };
    fn has(&self, p: DVec3) -> bool {
        p.cmpge(self.low).all() && p.cmple(self.high).all()
    }
    fn parts(&self, axis: usize, at: f64) -> [Self; 2] {
        let mut l = [*self; 2];
        (l[0].high[axis], l[1].low[axis]) = (at, at);
        l
    }
    /// What of a solid is in it.
    pub fn of(&self, m: &Manifold) -> Manifold {
        let mut m = m.clone();
        for i in 0..3 {
            let normal: [f64; 3] = std::array::from_fn(|k| if k == i { 1.0 } else { 0.0 });
            if self.low[i] > -FAR { m = m.trim_by_plane(normal, self.low[i]) }
            if self.high[i] < FAR { m = m.trim_by_plane(normal.map(|v| -v), -self.high[i]) }
        }
        m
    }
    pub fn near_z(&self, z: f64) -> bool {
        z > self.low.z - 30.0 && z < self.high.z + 30.0
    }
    pub fn above(&self, z: f64) -> bool {
        self.low.z >= z
    }
    /// How far inside of its borders a point is.
    fn deep(&self, p: DVec3) -> f64 {
        (p - self.low).min(self.high - p).min_element()
    }
}

/// How a piece may lie: standing, on its head, on one of its open sides, or on a side.
fn turns() -> [DQuat; 6] {
    let x = |a: f64| DQuat::from_rotation_x(a.to_radians());
    let y = |a: f64| DQuat::from_rotation_y(a.to_radians());
    [DQuat::IDENTITY, x(180.0), x(-90.0), x(90.0), y(90.0), y(-90.0)]
}
/// The way to lay these points on the bed, and by how much they are too large. A little
/// room stays around them.
pub fn lie(points: &[DVec3], bed: DVec3) -> (DQuat, f64) {
    let bed = bed - DVec3::new(6.0, 6.0, 2.0);
    let mut best = (DQuat::IDENTITY, f64::MAX);
    for turn in turns() {
        let p: Vec<DVec3> = points.iter().map(|p| turn * *p).collect();
        let (low, high) = p.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.z), b.max(p.z)));
        let tall = (high - low - bed.z).max(0.0);
        if tall >= best.1 {
            continue;
        }
        let l = hull(p.iter().map(|p| p.truncate()).collect());
        for a in 0..18 {
            let q = DVec2::from_angle((a as f64 * 5.0).to_radians());
            let (a, b) = l.iter().map(|p| q.rotate(*p)).fold((DVec2::MAX, DVec2::MIN), |(a, b), p| (a.min(p), b.max(p)));
            let over = (b - a - bed.truncate()).max(DVec2::ZERO);
            let far = tall + over.x + over.y;
            if far + 1e-6 < best.1 {
                best = (DQuat::from_rotation_z(q.to_angle()) * turn, far);
            }
            if far == 0.0 {
                return best;
            }
        }
    }
    best
}

/// What a cut has to keep away from: balls, with the seam upright.
pub(super) type Busy = Vec<(DVec3, f64)>;

/// The fewest cuts that let every piece of a half fit on the bed, as far from the face as possible.
/// `points` are those of the finished half. `cost` says how much a cut would hurt, or nothing if it cannot be there.
pub(super) fn plan(points: &[DVec3], bed: DVec3, cost: &(dyn Fn(usize, f64, &Region) -> Option<f64> + Sync)) -> (Vec<Cut>, Vec<Region>) {
    let step = (points.len() / 4000).max(1);
    let points: Vec<DVec3> = points.iter().step_by(step).copied().collect();
    let within = |r: &Region| -> Vec<DVec3> { points.iter().filter(|p| r.has(**p)).copied().collect() };
    let (mut cuts, mut done, mut open) = (vec![], vec![], vec![Region::ALL]);
    while let Some(r) = open.pop() {
        let mine = within(&r);
        let over = if mine.len() < 8 { 0.0 } else { lie(&mine, bed).1 };
        if over == 0.0 || cuts.len() + 1 >= 15 {
            done.push(r);
            continue;
        }
        let (low, high) = mine.iter().fold((DVec3::MAX, DVec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
        // Thin slices are no use.
        let tries: Vec<(usize, f64)> = (0..3).flat_map(|k| (0..).map(move |i| low[k] + 24.0 + 3.0 * i as f64).take_while(move |at| *at < high[k] - 24.0).map(move |at| (k, at))).collect();
        let best = tries.into_par_iter().filter_map(|(axis, at)| {
            let hurts = cost(axis, at, &r)?;
            let left: f64 = r.parts(axis, at).iter().map(|q| lie(&within(q), bed).1).sum();
            // Of those that are as good, the one nearer to the middle.
            let mid = (low[axis] + high[axis]) / 2.0;
            Some((left * 4.0 + hurts + if left > 0.0 { 400.0 } else { 0.0 } + 0.02 * (at - mid).abs(), left, axis, at))
        }).min_by(|a, b| a.0.total_cmp(&b.0));
        match best {
            Some((_, left, axis, at)) if left < 0.98 * over => {
                cuts.push(Cut { axis, at, within: r });
                // The upper or left one first, so that the numbers run in reading order.
                let [a, b] = r.parts(axis, at);
                open.extend(if axis == 0 { [b, a] } else { [a, b] });
            }
            _ => done.push(r),
        }
    }
    (cuts, done)
}

/// Loose pegs, printed on their own, so that both faces of a cut lie flat.
pub(super) const PEG: [f64; 2] = [4.0, 14.0];
const HOLDER: f64 = 3.6;

/// Whether a cut comes close to a point.
pub(super) fn beside_cut(cuts: &[Cut], p: DVec3, near: f64) -> bool {
    cuts.iter().any(|c| c.within.has(p) && (p[c.axis] - c.at).abs() < near)
}

/// Cuts one half into its pieces. Each has holes for the pegs, and a number inside.
/// With each piece comes the region it is from. `free` is how far a point is outside of the head of the wearer.
pub(super) fn cut(sh: &Shell, half: Manifold, letter: char, (cuts, regions): (&[Cut], &[Region]), busy: &Busy, free: &(dyn Fn(DVec3) -> f64 + Sync)) -> Result<(Vec<(usize, Manifold)>, Vec<Manifold>), String> {
    let Shell { f, s, np, outside, color, .. } = *sh;
    let front = letter == 'F';
    // Whether it belongs to this half, well away from the seam.
    let mine = |p: DVec3| if f.cover == Cover::Most { true } else if front { p.y < f.seam - 9.0 } else { p.y > f.seam + 9.0 };
    let (mut on, mut off, mut pegs) = (vec![], vec![], vec![]);
    let away = |p: DVec3, r: f64| busy.iter().all(|(c, b)| c.distance(p) > b + r);
    for c in cuts {
        let axis = DVec3::AXES[c.axis];
        let mut spots: Vec<(DVec3, DVec3, DVec3)> = s.plain.iter().zip(np).filter_map(|(p, n)| {
            let over = p.dot(axis) - c.at;
            let flat = *n - axis * n.dot(axis);
            let m = flat.length();
            // Where the skin runs along the cut there is nothing to hold a peg.
            if over.abs() > 2.0 || m < 0.55 || !mine(*p) || c.within.deep(*p) < 16.0 && !(c.within.deep(*p) > -1.0 && c.within == Region::ALL) {
                return None;
            }
            let on_cut = *p - axis * over;
            let mid = on_cut - flat / m * (f.wall / m + HOLDER - 0.8);
            let low = -PEG[1] / 2.0;
            let inner = mid - flat / m * HOLDER;
            let clear = [low, 0.0, -low].iter().all(|a| free(inner + axis * *a) > 1.0);
            // The edge below is somewhere else at each place.
            (clear && away(on_cut, 10.0) && p.z > sh.edge + 14.0).then_some((on_cut, mid, flat / m))
        }).collect();
        // As far from each other as they can be.
        let mut chosen: Vec<(DVec3, DVec3, DVec3)> = vec![];
        spots.sort_by(|a, b| a.0.x.total_cmp(&b.0.x).then(a.0.y.total_cmp(&b.0.y)));
        while chosen.len() < 5 && !spots.is_empty() {
            let far = |p: &DVec3| chosen.iter().map(|c| c.1.distance(*p)).fold(f64::MAX, f64::min);
            let next = if chosen.is_empty() { spots[0] } else { *spots.iter().max_by(|a, b| far(&a.1).total_cmp(&far(&b.1))).unwrap() };
            if far(&next.1) < 32.0 {
                break;
            }
            chosen.push(next);
        }
        for (skin, mid, _) in chosen {
            let flat = |p: DVec3| [DVec2::new(p.y, p.z), DVec2::new(p.z, p.x), p.truncate()][c.axis];
            let along = |l: Vec<DVec2>, from: f64, to: f64| if c.axis < 2 { bar(l, c.axis == 0, from, to, color) } else { slab(vec![l], from, to, color) };
            let long = PEG[1] / 2.0;
            let holder = hull(circle(flat(mid), HOLDER).into_iter().chain(circle(flat(skin), HOLDER * 0.8)).collect());
            on.push(along(holder, c.at - long - 1.6, c.at + long + 1.6)?.intersection(outside));
            off.push(along(circle(flat(mid), PEG[0] / 2.0 + 0.15), c.at - long - 0.5, c.at + long + 0.5)?);
            pegs.push(along(circle(flat(mid), PEG[0] / 2.0), c.at - long, c.at + long)?);
        }
    }
    let half = half.union(&Manifold::batch_union(&on)).difference(&Manifold::batch_union(&off));
    let mut pieces = vec![];
    for (i, r) in regions.iter().enumerate() {
        let mut lumps: Vec<Manifold> = r.of(&half).decompose().into_iter().filter(|p| p.volume() > 5.0).collect();
        lumps.sort_by(|a, b| b.volume().total_cmp(&a.volume()));
        pieces.extend(lumps.into_iter().map(|m| (i, m)));
    }
    if pieces.len() > 15 {
        return Err("The head would fall into too many pieces for this bed. Make the bed larger, or cut it yourself.".into());
    }
    if pieces.len() > 1 {
        for (i, (_, m)) in pieces.iter_mut().enumerate() {
            let b = m.bounding_box().ok_or("A piece of the head is empty.")?;
            let (low, high) = (DVec3::from(b.min()), DVec3::from(b.max()));
            let own = Region { low, high };
            // The place with the most room around it.
            let room = |p: &DVec3| own.deep(*p).min((p.y - f.seam).abs()).min(busy.iter().map(|(c, r)| c.distance(*p) - r).fold(f64::MAX, f64::min)).min(pegs_near(&off, *p));
            let best = s.plain.iter().zip(np).step_by(7).filter(|(p, _)| mine(**p) && own.has(**p) && regions.iter().any(|r| r.has(**p)) && p.z > sh.edge + 8.0).max_by(|(a, _), (b, _)| room(a).total_cmp(&room(b)));
            let Some((p, n)) = best else { continue };
            let up = if n.z.abs() > 0.8 { DVec3::Y } else { DVec3::Z };
            let up = (up - *n * up.dot(*n)).normalize();
            let right = n.cross(up);
            let place = |q: DVec3| *p - *n * (f.wall - 0.6 + q.z) + right * q.x + up * q.y;
            *m = m.difference(&Manifold::batch_union(&number(letter, i + 1).into_iter().map(|l| prism(l, 0.0, 6.0, color, place)).collect::<Result<Vec<_>, _>>()?));
        }
    }
    Ok((pieces, pegs))
}
fn pegs_near(off: &[Manifold], p: DVec3) -> f64 {
    off.iter().filter_map(|m| m.bounding_box()).map(|b| p.distance((DVec3::from(b.min()) + DVec3::from(b.max())) / 2.0) - 6.0).fold(f64::MAX, f64::min)
}

/// A letter and a number as bars, like on a pocket calculator. They need no font.
fn number(letter: char, n: usize) -> Vec<Vec<DVec2>> {
    const ON: [&str; 10] = ["abcdef", "bc", "abged", "abgcd", "fgbc", "afgcd", "afgedc", "abc", "abcdefg", "abfgcd"];
    let mut signs = vec![if letter == 'F' { "afge" } else { "fgcde" }];
    signs.extend(n.to_string().bytes().map(|b| ON[(b - b'0') as usize]));
    let (w, h, t) = (4.6, 9.0, 0.65);
    let start = -(signs.len() as f64 * 7.0 - 2.4) / 2.0;
    signs.iter().enumerate().flat_map(|(i, on)| {
        let x = start + 7.0 * i as f64;
        on.chars().map(move |c| {
            let (a, b) = match c {
                'a' => ([0.0, h], [w, h]),
                'b' => ([w, h / 2.0], [w, h]),
                'c' => ([w, 0.0], [w, h / 2.0]),
                'd' => ([0.0, 0.0], [w, 0.0]),
                'e' => ([0.0, 0.0], [0.0, h / 2.0]),
                'f' => ([0.0, h / 2.0], [0.0, h]),
                _ => ([0.0, h / 2.0], [w, h / 2.0]),
            };
            rect([x + a[0] - t, a[1] - t - h / 2.0], [x + b[0] + t, b[1] + t - h / 2.0])
        })
    }).collect()
}

// ---- Air ----

/// How wide the holes under the wig are, and from one to the next.
const VENT: [f64; 2] = [6.0, 11.0];

/// Two fields of holes where hair covers them: low at the back, and on the crown. The seam
/// leans here. `keep` says whether a hole may be at a place, by where that is once the seam is upright.
pub(super) fn vents(f: &Face, s: &Skin, ns: &[DVec3], line: &dyn Fn(f64) -> f64, keep: &dyn Fn(DVec3) -> bool, color: u8) -> Result<(Vec<Air>, Option<Manifold>), String> {
    let (mut list, mut loops): (Vec<Air>, [Loops; 2]) = (vec![], Default::default());
    let r = VENT[0] / 2.0;
    for (way, out) in [DVec3::Y, DVec3::Z].into_iter().enumerate() {
        if way == 0 && f.cover == Cover::Half {
            continue;
        }
        let flat = |p: DVec3| if way == 0 { DVec2::new(p.x, p.z) } else { DVec2::new(p.x, p.y) };
        // Low at the back, but not where the neck is, and high up on the crown.
        let mid = if way == 0 { let y = 0.7 * f.back; DVec2::new(0.0, line(y) + 14.0 + 1.5 * VENT[1]) } else { DVec2::new(0.0, -0.28 * f.front) };
        let skin: Vec<(DVec3, DVec3)> = s.shown.iter().zip(ns).filter(|(p, n)| n.dot(out) > 0.62 && flat(**p).distance(mid) < 80.0).map(|(p, n)| (*p, *n)).collect();
        let mut spots: Vec<(f64, DVec2, DVec3)> = vec![];
        for j in -6i32..=6 {
            for i in -6i32..=6 {
                let c = mid + DVec2::new(i as f64 + 0.5 * (j & 1) as f64, j as f64 * 0.75f64.sqrt()) * VENT[1];
                let Some((p, _)) = skin.iter().min_by(|a, b| flat(a.0).distance_squared(c).total_cmp(&flat(b.0).distance_squared(c))) else { continue };
                if flat(*p).distance(c) > 3.0 || p.z < line(p.y) + 11.0 || !keep(lean(*p, 1.0)) {
                    continue;
                }
                // Behind the line of the hair.
                if way == 1 && p.z < hairline(f, p.x.atan2(-p.y - 6.0).to_degrees()) + 16.0 {
                    continue;
                }
                let d = (c - mid) * DVec2::new(0.6, 1.0);
                spots.push((d.length(), c, *p));
            }
        }
        spots.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, c, at) in spots.into_iter().take(26) {
            loops[way].push(circle(c, r));
            list.push(Air { at, area: std::f64::consts::PI * r * r, place: Place::Behind });
        }
    }
    let mut all = vec![];
    for (way, l) in loops.into_iter().enumerate() {
        for l in l {
            all.push(if way == 0 { prism(l, 0.0, 400.0, color, |p| DVec3::new(p.x, p.z, p.y))? } else { slab(vec![l], 0.0, 400.0, color)? });
        }
    }
    Ok((list, (!all.is_empty()).then(|| Manifold::batch_union(&all))))
}

/// How much air gets in, in mm2, and how far the openings farthest from each other are apart.
pub fn air(list: &[Air]) -> (f64, f64) {
    let far = list.iter().flat_map(|a| list.iter().map(|b| a.at.distance(b.at))).fold(0.0, f64::max);
    (list.iter().map(|a| a.area).sum(), far)
}

/// How a shell without a seam lets the head in from below: how long and wide its opening is, and how
/// much room it leaves around the head at the tightest place.
pub(super) fn way_in(w: &Wearer, inside: &[Vec3], line: &dyn Fn(f64) -> f64) -> [f64; 3] {
    let rim: Vec<DVec3> = inside.iter().map(|p| p.as_dvec3()).filter(|p| (p.z - line(p.y)).abs() < 3.0).collect();
    let middle = || rim.iter().filter(|p| p.x.abs() < 8.0);
    let (Some(a), Some(b)) = (middle().min_by(|a, b| a.y.total_cmp(&b.y)), middle().max_by(|a, b| a.y.total_cmp(&b.y))) else { return [0.0, 0.0, -100.0] };
    // The head goes in between the chin and the back, crown first.
    let long = a.distance(*b);
    let way = (*b - *a) / long;
    // How wide it is, along the way from the chin to the back.
    let wide: Vec<(f64, f64)> = rim.iter().filter(|p| p.x > 8.0).map(|p| ((*p - *a).dot(way), p.x)).collect();
    let (half, deep) = (w.wide / 2.0, w.deep / 2.0);
    let room = |c: f64| wide.iter().map(|(t, x)| {
        let u = (t - c) / deep;
        if u.abs() >= 1.0 { f64::MAX } else { x - half * (1.0 - u * u).sqrt() }
    }).fold((c - deep).min(long - deep - c), f64::min);
    let most = (0..=60).map(|i| room(deep + (long - 2.0 * deep) * i as f64 / 60.0)).fold(f64::MIN, f64::max);
    [long, 2.0 * wide.iter().map(|w| w.1).fold(0.0, f64::max), if long < 2.0 * deep { (long - 2.0 * deep) / 2.0 } else { most }]
}
