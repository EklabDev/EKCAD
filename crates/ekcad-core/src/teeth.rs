//! Outlines of gear teeth. A straight-sided cutter rolls around the wheel, as a
//! gear hob does. What it leaves standing has true involute sides, and wheels
//! with few teeth get the undercut they need to turn.

use crate::planar::{loops_of, section};
use glam::DVec2;
use manifold3d::{CrossSection, OpType};
use std::f64::consts::{PI, TAU};

#[derive(Clone, Copy, Debug)]
pub struct Teeth {
    pub count: u32,
    pub module: f64,
    /// Pressure angle in radians.
    pub pressure: f64,
    /// How far teeth reach out of the pitch circle, and gaps into it.
    pub out: f64,
    pub into: f64,
    /// How much thinner each tooth is, measured along the pitch circle.
    pub thin: f64,
}

impl Teeth {
    pub fn radius(&self) -> f64 {
        self.module * self.count as f64 / 2.0
    }

    /// One gap, around the direction to the right, from below to above.
    fn gap(&self) -> Vec<DVec2> {
        const STEPS: i32 = 48;
        let (r, tan) = (self.radius(), self.pressure.tan());
        let tip = r + self.out;
        let low = -self.into.min(r * 0.9);
        let high = self.out + self.module;
        let half = PI * self.module / 4.0 + self.thin / 2.0;
        let wide = |x: f64| (half + x * tan).max(0.02 * self.module);
        let cutter = [(low, -wide(low)), (high, -wide(high)), (high, wide(high)), (low, wide(low))];
        let far = ((tip * tip - (r + low).powi(2)).max(0.0).sqrt() + wide(low)) / r;
        let cuts: Vec<CrossSection> = (-STEPS..=STEPS)
            .map(|i| {
                let turn = far * i as f64 / STEPS as f64;
                let back = DVec2::from_angle(-turn);
                section(&vec![cutter.iter().map(|(x, y)| back.rotate(DVec2::new(r + x, r * turn + y))).collect()])
            })
            .collect();
        let all = loops_of(&CrossSection::batch_boolean(&cuts, OpType::Add));
        let Some(l) = all.into_iter().max_by(|a, b| crate::planar::area(a).total_cmp(&crate::planar::area(b))) else { return vec![] };
        thin_out(&trim(&l, tip, PI / self.count as f64), 0.005)
    }

    /// The whole wheel, counterclockwise, with a tooth to the right.
    pub fn outline(&self) -> Vec<DVec2> {
        let gap = self.gap();
        if gap.is_empty() {
            return crate::mechanism::circle(DVec2::ZERO, self.radius());
        }
        around(&gap, self.count)
    }

    /// How wide a tooth is at its tip.
    pub fn land(&self) -> f64 {
        let gap = self.gap();
        if gap.is_empty() {
            return 0.0;
        }
        let open = gap[gap.len() - 1].to_angle() - gap[0].to_angle();
        (TAU / self.count as f64 - open).max(0.0) * gap[0].length()
    }

    /// Fewer teeth than this get narrow at the foot.
    pub fn undercut_below(&self) -> u32 {
        (2.0 * self.into.min(self.module) / self.module / self.pressure.sin().powi(2)).ceil() as u32
    }
}

/// A whole wheel from one of its gaps, counterclockwise, with a tooth to the right.
pub(crate) fn around(gap: &[DVec2], count: u32) -> Vec<DVec2> {
    let pitch = TAU / count as f64;
    let start = gap[gap.len() - 1].to_angle();
    let land = (pitch + gap[0].to_angle()) - start;
    let tip = gap[0].length();
    let mut out = Vec::with_capacity(count as usize * (gap.len() + 3));
    for k in 0..count {
        let turn = DVec2::from_angle(pitch * (k as f64 + 0.5));
        let pointed = land * tip < 1e-3;
        // Neighbouring gaps of a pointed tooth share its tip.
        out.extend(gap[pointed as usize..].iter().map(|p| turn.rotate(*p)));
        if !pointed {
            out.extend((1..4).map(|i| turn.rotate(DVec2::from_angle(start + land * i as f64 / 4.0) * tip)));
        }
    }
    out
}

/// The part of a cut that is inside the wheel, from below to above. `half` is
/// half the angle from one gap to the next.
pub(crate) fn trim(l: &[DVec2], tip: f64, half: f64) -> Vec<DVec2> {
    // The part of its border inside the wheel, without the rest.
    let n = l.len();
    let inside = |i: usize| l[i % n].length() < tip;
    let Some(first) = (0..n).find(|&i| !inside(i) && inside(i + 1)) else { return vec![] };
    let cross = |a: DVec2, b: DVec2| {
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..40 {
            let mid = (lo + hi) / 2.0;
            if (a.lerp(b, mid).length() < tip) == (a.length() < tip) { lo = mid } else { hi = mid }
        }
        a.lerp(b, hi)
    };
    let mut run = vec![cross(l[first % n], l[(first + 1) % n])];
    let mut i = first + 1;
    while inside(i) && i < first + n {
        run.push(l[i % n]);
        i += 1;
    }
    run.push(cross(l[(i - 1) % n], l[i % n]));
    if run[0].y > run[run.len() - 1].y {
        run.reverse();
    }
    // Gaps that meet before the tip leave a pointed tooth.
    let over = |p: &DVec2| p.to_angle().abs() > half;
    while run.len() > 3 && over(&run[0]) && over(&run[1]) {
        run.remove(0);
    }
    while run.len() > 3 && over(&run[run.len() - 1]) && over(&run[run.len() - 2]) {
        run.pop();
    }
    let n = run.len();
    for (end, next) in [(0, 1), (n - 1, n - 2)] {
        if over(&run[end]) {
            let ray = DVec2::from_angle(half * run[end].y.signum());
            let (a, b) = (ray.perp_dot(run[end]), ray.perp_dot(run[next]));
            run[end] = run[end].lerp(run[next], a / (a - b));
        }
    }
    run
}

/// Drops points that are this close to the line between those that stay.
pub(crate) fn thin_out(run: &[DVec2], near: f64) -> Vec<DVec2> {
    if run.len() < 3 {
        return run.to_vec();
    }
    let (a, b) = (run[0], run[run.len() - 1]);
    let d = (b - a).normalize_or(DVec2::X);
    let off = |p: &DVec2| if a.distance(b) < 1e-9 { p.distance(a) } else { d.perp_dot(*p - a).abs() };
    let (i, far) = run.iter().map(off).enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
    if far < near {
        return vec![a, b];
    }
    let mut out = thin_out(&run[..=i], near);
    out.pop();
    out.extend(thin_out(&run[i..], near));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Distance of a point from the involute through the pitch point of the
    /// upper side of the tooth to the right.
    fn off(t: &Teeth, p: DVec2) -> f64 {
        let (r, a) = (t.radius(), t.pressure);
        let base = r * a.cos();
        let inv = |x: f64| x.tan() - x;
        let half = (PI * t.module / 2.0 - t.thin) / 2.0 / r;
        let x = (base / p.length()).min(1.0).acos();
        ((half + inv(a) - inv(x)) - p.to_angle()) * p.length()
    }

    #[test]
    fn sides_are_involutes() {
        for (count, module) in [(12, 1.5), (20, 2.0), (32, 1.5), (48, 2.0), (120, 1.0)] {
            let t = Teeth { count, module, pressure: 20f64.to_radians(), out: module, into: 1.25 * module, thin: 0.1 };
            let start = std::time::Instant::now();
            let l = t.outline();
            let took = start.elapsed();
            let base = t.radius() * t.pressure.cos();
            let half = PI / count as f64;
            // Above the pitch circle no wheel is undercut.
            // Checked along the edges, not only at their ends.
            let n = l.len();
            let all = (0..n).flat_map(|i| (0..8).map(move |k| (i, k as f64 / 8.0))).map(|(i, k)| l[i].lerp(l[(i + 1) % n], k));
            let side: Vec<f64> = all.filter(|p| p.y > 0.0 && p.to_angle() < half && p.length() > t.radius().max(base) && p.length() < t.radius() + module - 0.01).map(|p| off(&t, p).abs()).collect();
            let worst = side.iter().copied().fold(0.0, f64::max);
            eprintln!("{count} teeth: {} points in {took:?}, side off by {worst:.5}, land {:.2}", l.len(), t.land());
            assert!(side.len() > 8 && worst < 0.008);
            assert!(crate::planar::area(&l) > 0.0);
        }
    }
}
