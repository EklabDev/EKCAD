//! Moves a mechanism: finds where everything is at every moment, what blocks
//! it, what touches what, and planes on which nothing touches.

use crate::mechanism::*;
use crate::solve::cholesky;
use glam::DVec2;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::f64::consts::{PI, TAU};

/// Where everything is. In the order of the joints and links of the mechanism;
/// angles are measured from the starting position.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pose {
    pub joints: Vec<DVec2>,
    pub angles: Vec<f64>,
}

/// Why it cannot go on.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Blocked {
    pub at: f64,
    pub message: String,
    pub joints: Vec<u32>,
    pub links: Vec<u32>,
}

/// Two parts that touch, and during which times.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub a: PartRef,
    pub b: PartRef,
    pub times: Vec<[f64; 2]>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Motion {
    pub times: Vec<f64>,
    pub poses: Vec<Pose>,
    /// Whether it is back at the start after the last pose.
    pub repeats: bool,
    pub blocked: Option<Blocked>,
    /// Joints and links that nothing drives or holds.
    pub loose: Vec<u32>,
    /// Gears that do not stay at the right distance.
    pub apart: Vec<Mesh>,
    /// Turns per minute of every link while its motors run at full speed.
    pub rpm: Vec<f64>,
    /// Millimetres per second of every joint, likewise.
    pub speed: Vec<f64>,
    pub hits: Vec<Hit>,
}

const MOST_POSES: usize = 3600;

impl Motion {
    /// How long until it starts over.
    pub fn end(&self) -> f64 {
        self.times.last().copied().unwrap_or(0.0)
    }

    /// The moment within the computed motion for any time. What is blocked or
    /// never repeats goes back and forth.
    pub fn fold(&self, t: f64) -> f64 {
        let end = self.end();
        if end <= 0.0 {
            return 0.0;
        }
        if self.repeats {
            return t.rem_euclid(end);
        }
        let t = t.rem_euclid(2.0 * end);
        t.min(2.0 * end - t)
    }

    pub fn pose(&self, t: f64) -> Pose {
        let (Some(first), Some(last)) = (self.poses.first(), self.poses.last()) else { return Pose::default() };
        let at = self.fold(t);
        let i = self.times.partition_point(|x| *x <= at).clamp(1, self.times.len().max(2) - 1);
        let (Some(b), a) = (self.poses.get(i), &self.poses[i - 1]) else { return first.clone() };
        let f = ((at - self.times[i - 1]) / (self.times[i] - self.times[i - 1])).clamp(0.0, 1.0);
        // Wheels keep turning from one round to the next.
        let rounds = if self.repeats { (t / self.end()).floor() } else { 0.0 };
        Pose {
            joints: a.joints.iter().zip(&b.joints).map(|(p, q)| p.lerp(*q, f)).collect(),
            angles: (0..a.angles.len())
                .map(|k| a.angles[k] + (b.angles[k] - a.angles[k]) * f + rounds * (last.angles[k] - first.angles[k]))
                .collect(),
        }
    }

    pub fn path(&self, joint: usize) -> Vec<DVec2> {
        self.poses.iter().map(|p| p.joints[joint]).collect()
    }

    /// Everything that touches something at this moment.
    pub fn touching(&self, t: f64) -> HashSet<PartRef> {
        let at = self.fold(t);
        let now = self.hits.iter().filter(|h| h.times.iter().any(|r| r[0] - 1e-9 <= at && at <= r[1] + 1e-9));
        now.flat_map(|h| [h.a, h.b]).collect()
    }
}

// ---- The rules ----

#[derive(Clone, Copy, PartialEq)]
enum Source {
    Bar(u32, u32),
    Rail(u32),
    Teeth(u32, u32),
    Motor(u32),
    Pull,
}

struct Row {
    r: f64,
    g: Vec<(usize, f64)>,
    from: Source,
}

/// Holds a point of a link, or a joint, to a place.
#[derive(Clone, Copy, Debug)]
pub enum Grip {
    Joint(u32),
    /// A place on a link in the starting position.
    Link(u32, DVec2),
}

struct System<'a> {
    m: &'a Mechanism,
    /// Unknowns: x and y of joints, and the angle of links times `size`.
    joints: Vec<Option<usize>>,
    links: Vec<Option<usize>>,
    n: usize,
    size: f64,
    joint_at: HashMap<u32, usize>,
    link_at: HashMap<u32, usize>,
}

fn near(a: f64, to: f64) -> f64 {
    a + ((to - a) / TAU).round() * TAU
}

impl<'a> System<'a> {
    fn new(m: &'a Mechanism) -> Self {
        let mut n = 0;
        let mut take = |k: usize| {
            n += k;
            n - k
        };
        let used: HashSet<u32> = m.links.iter().flat_map(|l| l.joints.iter().copied()).collect();
        let joints = m.joints.iter().map(|j| (!j.fixed && used.contains(&j.id)).then(|| take(2))).collect();
        let links = m.links.iter().map(|l| (!l.locked).then(|| take(1))).collect();
        let size = m.bounds().map_or(10.0, |[a, b]| (b - a).max_element() / 2.0).max(1.0);
        let joint_at = m.joints.iter().enumerate().map(|(i, j)| (j.id, i)).collect();
        let link_at = m.links.iter().enumerate().map(|(i, l)| (l.id, i)).collect();
        Self { m, joints, links, n, size, joint_at, link_at }
    }

    fn start(&self) -> Pose {
        Pose { joints: self.m.joints.iter().map(|j| j.at).collect(), angles: vec![0.0; self.m.links.len()] }
    }

    fn step(&self, p: &Pose, d: &[f64], by: f64) -> Pose {
        let mut out = p.clone();
        for (at, i) in out.joints.iter_mut().zip(&self.joints) {
            if let Some(i) = i {
                *at += DVec2::new(d[*i], d[i + 1]) * by;
            }
        }
        for (a, i) in out.angles.iter_mut().zip(&self.links) {
            if let Some(i) = i {
                *a += d[*i] / self.size * by;
            }
        }
        out
    }

    /// How far off every rule is, and how that changes. `t` of None lets go of
    /// the motors.
    fn rows(&self, p: &Pose, t: Option<f64>, pull: Option<(Grip, DVec2, f64)>) -> Vec<Row> {
        let m = self.m;
        let mut out: Vec<Row> = Vec::new();
        let s = self.size;
        let joint = |id: u32| self.joint_at[&id];
        let point = |g: &mut Vec<(usize, f64)>, j: usize, by: DVec2| {
            if let Some(i) = self.joints[j] {
                g.extend([(i, by.x), (i + 1, by.y)]);
            }
        };
        let angle = |g: &mut Vec<(usize, f64)>, l: usize, by: f64| {
            if let Some(i) = self.links[l] {
                g.push((i, by / s));
            }
        };
        for (li, l) in m.links.iter().enumerate() {
            let c = joint(l.joints[0]);
            let turn = DVec2::from_angle(p.angles[li]);
            for id in &l.joints[1..] {
                let j = joint(*id);
                let arm = turn.rotate(m.joints[j].at - m.joints[c].at);
                let off = p.joints[j] - p.joints[c] - arm;
                for (axis, r, slope) in [(DVec2::X, off.x, -arm.perp().x), (DVec2::Y, off.y, -arm.perp().y)] {
                    let mut g = vec![];
                    point(&mut g, j, axis);
                    point(&mut g, c, -axis);
                    angle(&mut g, li, slope);
                    out.push(Row { r, g, from: Source::Bar(l.id, *id) });
                }
            }
        }
        for (i, j) in m.joints.iter().enumerate() {
            let from = Source::Rail(j.id);
            match j.rail {
                Some(Rail::Ground(a)) if !j.fixed => {
                    let normal = DVec2::from_angle(a.to_radians()).perp();
                    let mut g = vec![];
                    point(&mut g, i, normal);
                    out.push(Row { r: normal.dot(p.joints[i] - j.at), g, from });
                }
                Some(Rail::Between(a, b)) => {
                    let (a, b) = (joint(a), joint(b));
                    let long = m.joints[a].at.distance(m.joints[b].at).max(1e-6);
                    let off = |a: DVec2, b: DVec2, c: DVec2| (b - a).perp_dot(c - a) / long;
                    let (pa, pb, pc) = (p.joints[a], p.joints[b], p.joints[i]);
                    let (db, dc) = (-(pc - pa).perp() / long, (pb - pa).perp() / long);
                    let mut g = vec![];
                    point(&mut g, i, dc);
                    point(&mut g, b, db);
                    point(&mut g, a, -db - dc);
                    out.push(Row { r: off(pa, pb, pc) - off(m.joints[a].at, m.joints[b].at, j.at), g, from });
                }
                _ => {}
            }
        }
        for t in &m.meshes {
            let (Some(a), Some(b)) = (m.gear(t.0), m.gear(t.1)) else { continue };
            // The ring or rack comes first.
            let (a, b) = if b.kind != GearKind::Wheel { (b, a) } else { (a, b) };
            let (la, lb) = (self.link_at[&a.link], self.link_at[&b.link]);
            let (ca, cb) = (joint(m.links[la].joints[0]), joint(m.links[lb].joints[0]));
            let (ta, tb) = (p.angles[la], p.angles[lb]);
            let (ra, rb) = (m.radius(a), m.radius(b));
            let from = Source::Teeth(a.id, b.id);
            let mut g = vec![];
            if a.kind == GearKind::Rack {
                let Some((_, along)) = m.rack_line(a) else { continue };
                let start = m.joints[cb].at - m.joints[ca].at;
                let side = if along.perp_dot(start) < 0.0 { -rb } else { rb };
                let dir = DVec2::from_angle(ta).rotate(along);
                let d = p.joints[cb] - p.joints[ca];
                let r = d.dot(dir) - start.dot(along) + side * (tb - ta);
                point(&mut g, cb, dir);
                point(&mut g, ca, -dir);
                angle(&mut g, lb, side);
                angle(&mut g, la, d.dot(dir.perp()) - side);
                out.push(Row { r, g, from });
                continue;
            }
            let start = m.joints[cb].at - m.joints[ca].at;
            let d = p.joints[cb] - p.joints[ca];
            // How far the line between the centres has turned. The angles of
            // the wheels tell how many times it went round.
            let sign = if a.kind == GearKind::Ring { -1.0 } else { 1.0 };
            let turned = d.to_angle() - start.to_angle();
            let guess = (ra * ta + sign * rb * tb) / (ra + sign * rb);
            let line = near(turned, guess);
            let sum = ra + sign * rb;
            let slope = -d.perp() / d.length_squared().max(1e-9) * sum;
            angle(&mut g, la, ra);
            angle(&mut g, lb, sign * rb);
            point(&mut g, cb, slope);
            point(&mut g, ca, -slope);
            out.push(Row { r: ra * ta + sign * rb * tb - sum * line, g, from });
        }
        if let Some(t) = t {
            for d in &m.drives {
                let mut g = vec![];
                let r = match d.on {
                    DriveOn::Turn(l) => {
                        let Some(l) = self.link_at.get(&l) else { continue };
                        angle(&mut g, *l, s);
                        (p.angles[*l] - d.travel(t)) * s
                    }
                    DriveOn::Slide(j) => {
                        let Some(i) = self.joint_at.get(&j) else { continue };
                        let Some(Rail::Ground(a)) = m.joints[*i].rail else { continue };
                        let dir = DVec2::from_angle(a.to_radians());
                        point(&mut g, *i, dir);
                        dir.dot(p.joints[*i] - m.joints[*i].at) - d.travel(t)
                    }
                };
                out.push(Row { r, g, from: Source::Motor(d.id) });
            }
        }
        if let Some((grip, to, w)) = pull {
            let (at, j, turn) = match grip {
                Grip::Joint(id) => (p.joints[joint(id)], joint(id), None),
                Grip::Link(id, at) => {
                    let l = self.link_at[&id];
                    let c = joint(m.links[l].joints[0]);
                    let arm = DVec2::from_angle(p.angles[l]).rotate(at - m.joints[c].at);
                    (p.joints[c] + arm, c, Some((l, arm.perp())))
                }
            };
            for axis in [DVec2::X, DVec2::Y] {
                let mut g = vec![];
                point(&mut g, j, axis * w);
                if let Some((l, slope)) = turn {
                    angle(&mut g, l, slope.dot(axis) * w);
                }
                out.push(Row { r: (at - to).dot(axis) * w, g, from: Source::Pull });
            }
        }
        out
    }

    /// Solves the linear rules for a small change.
    fn change(&self, rows: &[Row], target: impl Fn(&Row) -> f64, damp: f64) -> Option<Vec<f64>> {
        let n = self.n;
        let mut a = vec![0.0; n * n];
        let mut b = vec![0.0; n];
        for row in rows {
            let v = target(row);
            for (i, x) in &row.g {
                b[*i] += x * v;
                for (j, y) in &row.g {
                    a[i * n + j] += x * y;
                }
            }
        }
        (0..n).for_each(|i| a[i * n + i] += damp);
        cholesky(&mut a, b, n)
    }

    /// Moves from `p` to where all rules hold. Gives the closest it came if
    /// they cannot.
    fn settle(&self, p: &Pose, t: Option<f64>, pull: Option<(Grip, DVec2, f64)>) -> Result<Pose, Pose> {
        let cost = |rows: &[Row]| rows.iter().map(|r| r.r * r.r).sum::<f64>();
        let good = |rows: &[Row]| rows.iter().all(|r| r.r.abs() < 1e-8 * self.size);
        let mut p = p.clone();
        let mut rows = self.rows(&p, t, pull);
        let mut now = cost(&rows);
        let mut damp = 1e-9;
        for _ in 0..60 {
            if good(&rows) {
                return Ok(p);
            }
            if self.n == 0 {
                break;
            }
            let Some(d) = self.change(&rows, |r| -r.r, damp) else {
                damp *= 100.0;
                continue;
            };
            let far = d.iter().fold(0.0f64, |a, b| a.max(b.abs()));
            let next = self.step(&p, &d, (0.3 * self.size / far.max(1e-12)).min(1.0));
            let new = self.rows(&next, t, pull);
            let then = cost(&new);
            if then < now {
                let slow = then > now * 0.9999;
                (p, rows, now) = (next, new, then);
                damp = (damp * 0.1).max(1e-9);
                if slow && pull.is_some() {
                    break;
                }
            } else {
                damp *= 30.0;
                if damp > 1e6 {
                    break;
                }
            }
        }
        if good(&rows) { Ok(p) } else { Err(p) }
    }

    fn blame(&self, p: &Pose, t: f64) -> Blocked {
        let m = self.m;
        let mut rows = self.rows(p, Some(t), None);
        rows.sort_by(|a, b| b.r.abs().total_cmp(&a.r.abs()));
        let bad: Vec<&Row> = rows.iter().filter(|r| r.r.abs() > rows[0].r.abs() * 0.3).collect();
        let (mut joints, mut links) = (vec![], vec![]);
        let name = |j: u32| m.joint(j).map_or("", |j| j.name.as_str()).to_string();
        for r in &bad {
            match r.from {
                Source::Bar(l, j) => {
                    joints.push(j);
                    links.push(l);
                }
                Source::Rail(j) => joints.push(j),
                Source::Teeth(a, b) => links.extend([a, b].iter().filter_map(|g| m.gear(*g)).map(|g| g.link)),
                _ => {}
            }
        }
        let worst = rows.iter().find(|r| !matches!(r.from, Source::Motor(_) | Source::Pull) && r.r.abs() > 1e-6);
        let message = match worst.map(|r| r.from) {
            Some(Source::Bar(l, j)) => format!("{} cannot reach pivot {}.", m.part_name(PartRef::Link(l)), name(j)),
            Some(Source::Rail(j)) => format!("Pivot {} would have to leave its slot.", name(j)),
            Some(Source::Teeth(a, b)) => format!("The teeth of {} and {} hold each other.", m.part_name(PartRef::Gear(a)), m.part_name(PartRef::Gear(b))),
            _ => match m.drives.iter().map(|d| d.name.clone()).collect::<Vec<_>>().as_slice() {
                [one] => format!("{one} turns something that is held."),
                more => format!("{} work against each other.", more.join(" and ")),
            },
        };
        joints.sort();
        joints.dedup();
        links.sort();
        links.dedup();
        Blocked { at: t, message, joints, links }
    }

    /// Joints and links that can still move while the motors stand still.
    fn loose(&self, p: &Pose, t: f64) -> Vec<u32> {
        let mut basis: Vec<Vec<f64>> = Vec::new();
        for row in self.rows(p, Some(t), None) {
            let mut v = vec![0.0; self.n];
            row.g.iter().for_each(|(i, g)| v[*i] += g);
            let size = v.iter().map(|a| a * a).sum::<f64>().sqrt();
            for _ in 0..2 {
                for b in &basis {
                    let dot: f64 = b.iter().zip(&v).map(|(a, b)| a * b).sum();
                    v.iter_mut().zip(b).for_each(|(v, b)| *v -= dot * b);
                }
            }
            let rest = v.iter().map(|a| a * a).sum::<f64>().sqrt();
            if rest > size.max(1e-9) * 1e-5 {
                v.iter_mut().for_each(|a| *a /= rest);
                basis.push(v);
            }
        }
        let tied = |i: usize| basis.iter().map(|b| b[i] * b[i]).sum::<f64>() > 1.0 - 1e-5;
        let joints = self.m.joints.iter().zip(&self.joints).filter(|(_, i)| i.is_some_and(|i| !tied(i) || !tied(i + 1))).map(|(j, _)| j.id);
        joints.chain(self.m.links.iter().zip(&self.links).filter(|(_, i)| i.is_some_and(|i| !tied(i))).map(|(l, _)| l.id)).collect()
    }
}

/// Pulls a point somewhere while all parts keep their shape. Motors let go.
pub fn pull(m: &Mechanism, from: &Pose, grip: Grip, to: DVec2) -> Pose {
    let s = System::new(m);
    let known = match grip {
        Grip::Joint(id) => s.joint_at.contains_key(&id),
        Grip::Link(id, _) => s.link_at.contains_key(&id),
    };
    if s.n == 0 || !known {
        return from.clone();
    }
    let near = match s.settle(from, None, Some((grip, to, 0.02))) {
        Ok(p) | Err(p) => p,
    };
    s.settle(&near, None, None).unwrap_or_else(|_| from.clone())
}

/// Makes a pose the starting position.
pub fn adopt(m: &mut Mechanism, p: &Pose) {
    for (j, at) in m.joints.iter_mut().zip(&p.joints) {
        j.at = *at;
    }
    let turned: HashMap<u32, f64> = m.links.iter().map(|l| l.id).zip(p.angles.iter().copied()).collect();
    for g in &mut m.gears {
        g.angle += turned.get(&g.link).copied().unwrap_or(0.0);
    }
    // Slots turn with nothing, but the line of a slot goes through its joint already.
    m.align();
}

/// Follows a mechanism until it is back at the start. `stop` ends it early.
pub fn run(m: &Mechanism, stop: &dyn Fn() -> bool) -> Motion {
    let s = System::new(m);
    let start = s.start();
    let still = |loose| Motion {
        times: vec![0.0],
        poses: vec![start.clone()],
        loose,
        rpm: vec![0.0; m.links.len()],
        speed: vec![0.0; m.joints.len()],
        ..Default::default()
    };
    let drives: Vec<&Drive> = m.drives.iter().filter(|d| d.rpm.abs() > 1e-6).collect();
    let Some(first) = drives.first() else { return still(s.loose(&start, 0.0)) };

    // Two motors on one round must both be back at the start.
    let round = 60.0 / first.rpm.abs();
    let whole = (1..=240).find(|n| {
        drives.iter().all(|d| {
            let turns = round * *n as f64 * d.rpm.abs() / 60.0;
            (turns - turns.round()).abs() < 1e-6 && turns > 0.5
        })
    });
    let swings = drives.iter().any(|d| d.swing != 0.0);
    // At most three degrees of any motor at a time.
    let most = drives.iter().map(|d| {
        let turn = if let DriveOn::Turn(_) = d.on { (d.swing.to_radians() / 2.0).abs() } else { (d.swing / 2.0).abs() / s.size };
        d.rpm.abs() * turn.max(1.0)
    });
    let mut parts = (120.0 * most.fold(0.0, f64::max) / first.rpm.abs()).ceil().clamp(24.0, 2000.0) as usize;

    let swung = |l: usize| m.links[l].joints.len() > 1;
    let far = |a: &Pose, b: &Pose| {
        let joints = a.joints.iter().zip(&b.joints).map(|(p, q)| p.distance(*q)).fold(0.0, f64::max);
        let angles = (0..a.angles.len()).filter(|l| swung(*l)).map(|l| (a.angles[l] - near(b.angles[l], a.angles[l])).abs() * s.size);
        angles.fold(joints, f64::max)
    };
    let mut out = still(vec![]);
    'again: loop {
        let dt = round / parts as f64;
        (out.times, out.poses, out.blocked, out.repeats) = (vec![0.0], vec![start.clone()], None, false);
        let mut left = false;
        while out.poses.len() < MOST_POSES {
            if stop() {
                return out;
            }
            let i = out.poses.len();
            let t = i as f64 * dt;
            let here = &out.poses[i - 1];
            let ahead = |by: f64| match i {
                1 => here.clone(),
                _ => {
                    let before = &out.poses[i - 2];
                    Pose {
                        joints: here.joints.iter().zip(&before.joints).map(|(a, b)| *a + (*a - *b) * by).collect(),
                        angles: here.angles.iter().zip(&before.angles).map(|(a, b)| a + (a - b) * by).collect(),
                    }
                }
            };
            let jumped = |p: &Pose| {
                p.joints.iter().zip(&here.joints).any(|(a, b)| a.distance(*b) > 0.35 * s.size)
                    || (0..p.angles.len()).any(|l| swung(l) && (p.angles[l] - here.angles[l]).abs() > 0.2)
            };
            let next = match s.settle(&ahead(1.0), Some(t), None) {
                Ok(p) if !jumped(&p) => p,
                failed => {
                    if failed.is_ok() && parts < 1900 && MOST_POSES > parts * 2 {
                        parts *= 2;
                        continue 'again;
                    }
                    // Goes as close to the end as it can.
                    let (mut good, mut bad) = (0.0, 1.0);
                    let mut last = None;
                    let mut closest = failed.unwrap_or_else(|p| p);
                    for _ in 0..12 {
                        let mid = (good + bad) / 2.0;
                        match s.settle(&ahead(mid), Some(t - dt + mid * dt), None) {
                            Ok(p) if !jumped(&p) => {
                                good = mid;
                                last = Some(p);
                            }
                            Ok(_) => bad = mid,
                            Err(p) => {
                                bad = mid;
                                closest = p;
                            }
                        }
                    }
                    let mut why = s.blame(&closest, t - dt + bad * dt);
                    why.at = t - dt + good * dt;
                    out.blocked = Some(why);
                    if let Some(p) = last {
                        out.times.push(t - dt + good * dt);
                        out.poses.push(p);
                    }
                    break;
                }
            };
            let gap = far(&next, &start);
            let step = far(&next, here);
            left |= gap > s.size * 0.02 && gap > step * 1.5;
            out.times.push(t);
            out.poses.push(next);
            let last = out.poses.last().unwrap();
            // Back after whole rounds of all motors?
            if whole.is_some_and(|n| i % (n * parts) == 0) && gap < 1e-5 * s.size {
                out.repeats = true;
                break;
            }
            // Or sooner, when gears make it faster or slower than the motor.
            if !swings && left && drives.len() == 1 && i > 3 && gap < step * 1.2 {
                let flat = |p: &Pose, q: &Pose| -> Vec<DVec2> { p.joints.iter().zip(&q.joints).map(|(a, b)| *a - *b).collect() };
                let v = flat(last, &out.poses[i - 1]);
                let onward = v.iter().zip(&flat(&out.poses[1], &start)).map(|(a, b)| a.dot(*b)).sum::<f64>() > 0.0;
                let (mut at, mut p) = (t, last.clone());
                for _ in 0..4 {
                    let w = flat(&start, &p);
                    let by = v.iter().zip(&w).map(|(a, b)| a.dot(*b)).sum::<f64>() / v.iter().map(|a| a.length_squared()).sum::<f64>().max(1e-12);
                    at += by.clamp(-1.5, 1.5) * dt;
                    match s.settle(&p, Some(at), None) {
                        Ok(q) => p = q,
                        Err(_) => break,
                    }
                }
                if onward && far(&p, &start) < 1e-5 * s.size && at > dt {
                    while out.times.last().is_some_and(|t| *t > at - dt * 1e-3) {
                        out.times.pop();
                        out.poses.pop();
                    }
                    out.times.push(at);
                    out.poses.push(p);
                    out.repeats = true;
                    break;
                }
            }
        }
        break;
    }

    // Away from the start, which is often a special position.
    let k = (out.poses.len() / 7).min(out.poses.len() - 1);
    if out.blocked.is_none() || k > 0 {
        out.loose = s.loose(&out.poses[k], out.times[k]);
    }
    let rate = |r: &Row| match r.from {
        Source::Motor(id) => {
            let d = m.drives.iter().find(|d| d.id == id).unwrap();
            let full = d.rpm / 60.0 * TAU;
            match d.on {
                DriveOn::Turn(_) => full * s.size,
                DriveOn::Slide(_) => full * d.swing / 2.0,
            }
        }
        _ => 0.0,
    };
    if s.n > 0
        && let Some(v) = s.change(&s.rows(&out.poses[k], Some(out.times[k]), None), rate, 1e-9)
    {
        out.rpm = s.links.iter().map(|i| i.map_or(0.0, |i| v[i] / s.size / TAU * 60.0)).collect();
        out.speed = s.joints.iter().map(|i| i.map_or(0.0, |i| DVec2::new(v[i], v[i + 1]).length())).collect();
    }
    out.apart = m
        .meshes
        .iter()
        .filter(|t| {
            let (Some(a), Some(b)) = (m.gear(t.0), m.gear(t.1)) else { return false };
            let Some(want) = m.reach(a, b) else { return true };
            let (ca, cb) = (s.joint_at[&m.center(a).unwrap()], s.joint_at[&m.center(b).unwrap()]);
            out.poses.iter().any(|p| {
                let line = |g: &Gear, on: usize, wheel: DVec2| {
                    let dir = m.rack_line(g).map_or(DVec2::X, |l| l.1);
                    DVec2::from_angle(p.angles[s.link_at[&g.link]]).rotate(dir).perp_dot(wheel - p.joints[on]).abs()
                };
                let have = match (a.kind, b.kind) {
                    (GearKind::Rack, _) => line(a, ca, p.joints[cb]),
                    (_, GearKind::Rack) => line(b, cb, p.joints[ca]),
                    _ => p.joints[ca].distance(p.joints[cb]),
                };
                (have - want).abs() > 0.1 * m.module(a)
            })
        })
        .copied()
        .collect();
    out
}

// ---- What touches ----

/// The outline of a part: rounded, without dents, or a ring.
enum Shape {
    Round(Vec<DVec2>, f64),
    Ring(f64, f64),
}

struct Body {
    part: PartRef,
    /// The link it moves with. None for pins, which stay with their joint.
    link: Option<usize>,
    origin: usize,
    shape: Shape,
    reach: f64,
    low: i32,
    high: i32,
}

fn bodies(m: &Mechanism) -> Vec<Body> {
    let joint_at: HashMap<u32, usize> = m.joints.iter().enumerate().map(|(i, j)| (j.id, i)).collect();
    let mut out = Vec::new();
    let mut add = |part, link, origin, shape: Shape, low, high| {
        let reach = match &shape {
            Shape::Round(p, r) => p.iter().map(|p| p.length()).fold(0.0, f64::max) + r,
            Shape::Ring(_, r) => *r,
        };
        out.push(Body { part, link, origin, shape, reach, low, high });
    };
    for (i, l) in m.links.iter().enumerate() {
        let origin = joint_at[&l.joints[0]];
        let local = |j: &u32| m.joints[joint_at[j]].at - m.joints[origin].at;
        if m.has_bar(l) {
            let level = m.level(l.plane) as i32;
            add(PartRef::Link(l.id), Some(i), origin, Shape::Round(hull(&l.joints.iter().map(local).collect::<Vec<_>>()), m.width(l) / 2.0), level, level);
        }
        for g in m.own_gears(l.id) {
            let (r, tip) = (m.radius(g), m.module(g));
            let level = m.level(g.plane) as i32;
            let shape = match g.kind {
                GearKind::Wheel => Shape::Round(vec![DVec2::ZERO], r + tip),
                GearKind::Ring => Shape::Ring(r - tip, m.rim(g)),
                GearKind::Rack => {
                    let Some([a, b]) = m.rack_ends(g) else { continue };
                    let zero = m.joints[origin].at;
                    let half = (m.width(l) + m.module(g)) / 2.0;
                    let down = m.rack_down(g) * half;
                    let along = (b - a).normalize_or_zero() * half;
                    Shape::Round(vec![a + down + along - zero, b + down - along - zero], half)
                }
            };
            // A ring that stands still goes down to the base.
            let low = if g.kind == GearKind::Ring && m.grounded(l) { 0 } else { level };
            add(PartRef::Gear(g.id), Some(i), origin, shape, low, level);
        }
    }
    for (i, j) in m.joints.iter().enumerate() {
        if let Some((low, high)) = m.pin_span(j) {
            add(PartRef::Pin(j.id), None, i, Shape::Round(vec![DVec2::ZERO], m.collar(j.id)), low, high);
        }
    }
    out
}

/// Parts that belong together, so touching is fine.
fn friends(m: &Mechanism, a: &Body, b: &Body) -> bool {
    let of = |p: PartRef| match p {
        PartRef::Link(id) => Some(id),
        PartRef::Gear(id) => m.gear(id).map(|g| g.link),
        PartRef::Pin(_) => None,
    };
    let round = |b: &Body| matches!(b.shape, Shape::Round(_, _)) && matches!(b.part, PartRef::Gear(_));
    match (a.part, b.part) {
        (PartRef::Pin(_), PartRef::Pin(_)) => false,
        (PartRef::Pin(j), other) | (other, PartRef::Pin(j)) => {
            let link = of(other).and_then(|l| m.link(l));
            let rides = m.joint(j).and_then(|j| m.rail_link(j)).is_some_and(|l| Some(l.id) == link.map(|l| l.id));
            link.is_some_and(|l| l.joints.contains(&j)) || rides
        }
        (PartRef::Gear(x), PartRef::Gear(y)) if m.meshed(x, y) => true,
        // Two wheels of one part would melt into each other.
        _ => of(a.part) == of(b.part) && !(round(a) && round(b)),
    }
}

fn placed(b: &Body, p: &Pose) -> Vec<DVec2> {
    let at = p.joints[b.origin];
    let turn = b.link.map_or(DVec2::X, |l| DVec2::from_angle(p.angles[l]));
    match &b.shape {
        Shape::Round(pts, _) => pts.iter().map(|q| at + turn.rotate(*q)).collect(),
        Shape::Ring(..) => vec![at],
    }
}

fn to_side(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let d = b - a;
    let t = ((p - a).dot(d) / d.length_squared().max(1e-18)).clamp(0.0, 1.0);
    p.distance(a + d * t)
}

fn sides(p: &[DVec2]) -> impl Iterator<Item = (DVec2, DVec2)> + '_ {
    let n = if p.len() == 2 { 1 } else { p.len() };
    (0..n).map(|i| (p[i], p[(i + 1) % p.len()]))
}

fn holds(shape: &[DVec2], p: DVec2) -> bool {
    shape.len() > 2 && sides(shape).all(|(a, b)| (b - a).perp_dot(p - a) >= 0.0)
}

/// How far two outlines without dents are apart.
fn distance(a: &[DVec2], b: &[DVec2]) -> f64 {
    if holds(a, b[0]) || holds(b, a[0]) {
        return 0.0;
    }
    let cross = |(a, b): (DVec2, DVec2), (c, d): (DVec2, DVec2)| {
        (b - a).perp_dot(c - a) * (b - a).perp_dot(d - a) < 0.0 && (d - c).perp_dot(a - c) * (d - c).perp_dot(b - c) < 0.0
    };
    let mut best = f64::MAX;
    for s in sides(a) {
        for t in sides(b) {
            if cross(s, t) {
                return 0.0;
            }
            best = best.min(to_side(s.0, t.0, t.1)).min(to_side(s.1, t.0, t.1)).min(to_side(t.0, s.0, s.1)).min(to_side(t.1, s.0, s.1));
        }
    }
    best
}

fn touch(a: &Body, pa: &[DVec2], b: &Body, pb: &[DVec2], space: f64) -> bool {
    match (&a.shape, &b.shape) {
        (Shape::Round(_, r), Shape::Round(_, s)) => distance(pa, pb) < r + s + space,
        (Shape::Ring(low, high), Shape::Round(_, r)) => {
            let farthest = pb.iter().map(|p| p.distance(pa[0])).fold(0.0, f64::max) + r;
            farthest > low - space && distance(pa, pb) - r < high + space
        }
        (Shape::Round(..), Shape::Ring(..)) => touch(b, pb, a, pa, space),
        (Shape::Ring(low, high), Shape::Ring(low2, high2)) => {
            let d = pa[0].distance(pb[0]);
            d < high + high2 + space && d + high2 > low - space && d + high > low2 - space
        }
    }
}

/// Which of the given pairs touch, by pose. Reports each time to `found`.
fn sweep(m: &Mechanism, motion: &Motion, all: &[Body], pairs: &[(usize, usize)], stop: &dyn Fn() -> bool, mut found: impl FnMut(usize, usize)) {
    let space = m.settings.clearance;
    let mut open: Vec<usize> = (0..pairs.len()).collect();
    for (k, pose) in motion.poses.iter().enumerate() {
        if stop() {
            return;
        }
        let shapes: Vec<Vec<DVec2>> = all.iter().map(|b| placed(b, pose)).collect();
        open.retain(|&i| {
            let (a, b) = pairs[i];
            let close = pose.joints[all[a].origin].distance(pose.joints[all[b].origin]) < all[a].reach + all[b].reach + space;
            if close && touch(&all[a], &shapes[a], &all[b], &shapes[b], space) {
                found(i, k);
            }
            true
        });
    }
}

/// Everything that touches on the same plane, over the whole motion.
pub fn hits(m: &Mechanism, motion: &Motion, stop: &dyn Fn() -> bool) -> Vec<Hit> {
    let all = bodies(m);
    let mut pairs = Vec::new();
    for i in 0..all.len() {
        for j in i + 1..all.len() {
            if all[i].low <= all[j].high && all[j].low <= all[i].high && !friends(m, &all[i], &all[j]) {
                pairs.push((i, j));
            }
        }
    }
    let mut out: Vec<Option<(Hit, usize)>> = vec![None; pairs.len()];
    sweep(m, motion, &all, &pairs, stop, |i, k| {
        let t = motion.times[k];
        let (hit, last) = out[i].get_or_insert_with(|| (Hit { a: all[pairs[i].0].part, b: all[pairs[i].1].part, times: vec![] }, usize::MAX));
        match hit.times.last_mut() {
            Some(r) if *last + 1 == k => r[1] = t,
            _ => hit.times.push([t, t]),
        }
        *last = k;
    });
    out.into_iter().flatten().map(|h| h.0).collect()
}

pub fn run_all(m: &Mechanism, stop: &dyn Fn() -> bool) -> Motion {
    let mut motion = run(m, stop);
    motion.hits = hits(m, &motion, stop);
    motion
}

// ---- Finding planes ----

/// Spreads the parts over as few planes as possible so that nothing touches.
/// Returns how many pairs still do.
pub fn arrange(m: &mut Mechanism) -> usize {
    // What moves to another plane as one: a bar, or gears that mesh.
    let mut units: Vec<Vec<PartRef>> = Vec::new();
    let mut seen = HashSet::new();
    for l in m.links.iter().filter(|l| m.has_bar(l)) {
        units.push(vec![PartRef::Link(l.id)]);
    }
    for g in &m.gears {
        if !seen.contains(&g.id) {
            let train = m.train(g.id);
            seen.extend(train.iter().copied());
            units.push(train.into_iter().map(PartRef::Gear).collect());
        }
    }
    if units.is_empty() {
        return 0;
    }
    let never = || false;
    let motion = run(m, &never);
    let all = bodies(m);
    let unit_of: Vec<Option<usize>> = all.iter().map(|b| units.iter().position(|u| u.contains(&b.part))).collect();
    let mut pairs = Vec::new();
    for i in 0..all.len() {
        for j in i + 1..all.len() {
            let fixed = unit_of[i].is_some() && unit_of[i] == unit_of[j];
            if !fixed && !friends(m, &all[i], &all[j]) {
                pairs.push((i, j));
            }
        }
    }
    // What would touch if it were on the same plane.
    let mut would = vec![false; pairs.len()];
    sweep(m, &motion, &all, &pairs, &never, |i, _| would[i] = true);
    let bad: Vec<(usize, usize)> = pairs.iter().zip(&would).filter(|(_, w)| **w).map(|(p, _)| *p).collect();
    // The units that each pin goes through.
    let pins: HashMap<usize, (Vec<usize>, bool)> = all
        .iter()
        .enumerate()
        .filter_map(|(i, b)| {
            let PartRef::Pin(id) = b.part else { return None };
            let mut on: Vec<usize> = Vec::new();
            for (k, u) in units.iter().enumerate() {
                for p in u {
                    let held = match *p {
                        PartRef::Link(l) => m.link(l).is_some_and(|l| l.joints.contains(&id)) || m.joint(id).and_then(|j| m.rail_link(j)).is_some_and(|r| r.id == l),
                        PartRef::Gear(g) => {
                            let g = m.gear(g).unwrap();
                            let l = m.link(g.link).unwrap();
                            g.kind != GearKind::Ring && (l.joints[0] == id || l.joints.contains(&id) && m.carried_by(l, id).is_some_and(|c| c.id == g.id))
                        }
                        PartRef::Pin(_) => false,
                    };
                    if held && !on.contains(&k) {
                        on.push(k);
                    }
                }
            }
            Some((i, (on, b.low < 0)))
        })
        .collect();
    let cost = |at: &[i32]| {
        let span = |i: usize| match unit_of[i] {
            Some(u) => (at[u], at[u]),
            None => {
                let (on, base) = &pins[&i];
                let low = on.iter().map(|u| at[*u]).min().unwrap_or(0);
                (if *base { -1 } else { low }, on.iter().map(|u| at[*u]).max().unwrap_or(0))
            }
        };
        let touching = bad.iter().filter(|(a, b)| {
            let (a, b) = (span(*a), span(*b));
            a.0 <= b.1 && b.0 <= a.1
        });
        let long: i32 = pins.keys().map(|i| span(*i)).map(|(a, b)| b - a).sum();
        touching.count() as i32 * 10_000 + at.iter().max().unwrap() * 100 + long
    };
    let squeeze = |at: &mut Vec<i32>| {
        let mut used: Vec<i32> = at.clone();
        used.sort();
        used.dedup();
        at.iter_mut().for_each(|a| *a = used.iter().position(|u| u == a).unwrap() as i32);
    };
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut dice = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let n = units.len();
    let mut best: Option<(i32, Vec<i32>)> = None;
    for _ in 0..12 {
        let mut at: Vec<i32> = (0..n).map(|_| dice(n) as i32).collect();
        squeeze(&mut at);
        let mut now = cost(&at);
        for k in 0..2500 {
            let mut next = at.clone();
            let u = dice(n);
            let top = *at.iter().max().unwrap();
            match dice(3) {
                0 => next[u] = dice(top as usize + 2) as i32,
                1 => {
                    // On a new plane between two others.
                    let to = dice(top as usize + 2) as i32;
                    next.iter_mut().filter(|a| **a >= to).for_each(|a| *a += 1);
                    next[u] = to;
                }
                _ => next.swap(u, dice(n)),
            }
            squeeze(&mut next);
            let then = cost(&next);
            // Worse steps are taken early on, to get out of dead ends.
            if then <= now || dice(2500) > k + 1500 && then < now + 10_500 {
                (at, now) = (next, then);
            }
            if best.as_ref().is_none_or(|b| now < b.0) {
                best = Some((now, at.clone()));
            }
        }
    }
    let (_, at) = best.unwrap();
    let count = *at.iter().max().unwrap() as usize + 1;
    while m.planes.len() < count {
        m.add_plane();
    }
    m.planes.truncate(count);
    for (u, to) in units.iter().zip(&at) {
        let plane = m.planes[*to as usize].id;
        for p in u {
            match *p {
                PartRef::Link(id) => m.link_mut(id).unwrap().plane = plane,
                PartRef::Gear(id) => m.gears.iter_mut().filter(|g| g.id == id).for_each(|g| g.plane = plane),
                PartRef::Pin(_) => {}
            }
        }
    }
    m.tidy();
    hits(m, &motion, &never).len()
}

// ---- Teeth ----

impl Mechanism {
    /// Away from the pinion of a rack.
    pub fn rack_down(&self, g: &Gear) -> DVec2 {
        let Some((on, along)) = self.rack_line(g) else { return DVec2::NEG_Y };
        let up = along.perp();
        let wheel = self.train(g.id).get(1).and_then(|w| self.gear(*w)).and_then(|w| self.center(w)).and_then(|c| self.joint(c));
        if wheel.is_none_or(|w| up.dot(w.at - on) > 0.0) { -up } else { up }
    }

    /// How far the teeth of two gears are from fitting, in parts of a tooth.
    pub fn misfit(&self, a: &Gear, b: &Gear) -> f64 {
        let (a, b) = if b.kind != GearKind::Wheel { (b, a) } else { (a, b) };
        let at = |g: &Gear| self.center(g).and_then(|c| self.joint(c)).map_or(DVec2::ZERO, |j| j.at);
        let teeth = |g: &Gear, dir: f64| (dir - g.angle) / TAU * g.teeth as f64;
        let off = if a.kind == GearKind::Rack {
            let Some((on, along)) = self.rack_line(a) else { return 0.0 };
            let left = along.perp_dot(at(b) - on) > 0.0;
            let u = (at(b) - on).dot(along) / (PI * self.module(a)) - a.angle / TAU;
            let v = teeth(b, if left { -along.perp() } else { along.perp() }.to_angle());
            if left { u - v } else { u + v }
        } else {
            let line = (at(b) - at(a)).to_angle();
            if a.kind == GearKind::Ring { teeth(a, line) - teeth(b, line) } else { teeth(a, line) + teeth(b, line + PI) }
        } - 0.5;
        off - off.round()
    }

    /// Turns gears by less than a tooth so that teeth meet gaps.
    pub fn align(&mut self) {
        let mut done: HashSet<u32> = HashSet::new();
        for root in self.gears.iter().map(|g| g.id).collect::<Vec<_>>() {
            if !done.insert(root) {
                continue;
            }
            let mut order = vec![root];
            let mut i = 0;
            while i < order.len() {
                let a = order[i];
                for id in self.train(a) {
                    if !self.meshed(a, id) || !done.insert(id) {
                        continue;
                    }
                    let (x, y) = (self.gear(a).unwrap(), self.gear(id).unwrap());
                    let off = self.misfit(x, y);
                    let unit = if y.kind == GearKind::Rack { TAU } else { TAU / y.teeth as f64 };
                    // Try both ways: which one closes the gap depends on the kind.
                    let start = y.angle;
                    let mut best = (off.abs(), start);
                    for by in [off * unit, -off * unit] {
                        let y = self.gears.iter_mut().find(|g| g.id == id).unwrap();
                        y.angle = start + by;
                        let now = self.misfit(self.gear(a).unwrap(), self.gear(id).unwrap()).abs();
                        if now < best.0 {
                            best = (now, start + by);
                        }
                    }
                    self.gears.iter_mut().find(|g| g.id == id).unwrap().angle = best.1;
                    order.push(id);
                }
                i += 1;
            }
        }
    }
}
