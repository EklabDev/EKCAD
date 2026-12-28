//! Drawing tools: everything that changes a sketch in one go. A change either
//! works completely or leaves the sketch as it was.

use crate::follow::End;
use crate::formula::Names;
use crate::outline::{Seg, chain, crossings, offset, segs};
use crate::sketch::{Form, Id, Link, Sketch, TOUCH, is_built_in};
use crate::solve::{freedom, same_sides, solve};
use glam::DVec2;
use std::collections::HashMap;

/// A place for a new point, and what it should stick to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub at: DVec2,
    pub snap: Snap,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Snap {
    Free,
    Point(Id),
    On(Id),
    Middle(Id),
    /// These are about edges of bodies, by their number in a list of traces.
    /// `Sketch::land` turns them into one of the above.
    End(usize, End),
    Edge(usize),
    EdgeMiddle(usize),
}

const CONFLICT: &str = "This contradicts the other constraints or dimensions.";

impl Sketch {
    /// Runs a change, makes the sketch obey its rules again, and takes the
    /// change back if either fails.
    pub fn attempt<T>(&mut self, names: &Names, change: impl FnOnce(&mut Self) -> Result<T, String>) -> Result<T, String> {
        let old = self.clone();
        let result = change(self).and_then(|v| self.settle(old.next, names).map(|()| v));
        if result.is_err() {
            *self = old;
        }
        result
    }

    /// Solves, then drops new rules that say nothing new. New dimensions that
    /// decide nothing stay, but only show their size.
    fn settle(&mut self, new: Id, names: &Names) -> Result<(), String> {
        self.tidy();
        let values = self.values(names)?;
        solve(self, &values, &[]).map_err(|_| CONFLICT)?;
        let extra: Vec<Id> = freedom(self, &values).extra.into_iter().filter(|r| *r >= new).collect();
        self.rules.0.retain_mut(|(id, r)| match &mut r.size {
            Some(size) if extra.contains(id) => {
                size.driven = true;
                !size.hidden
            }
            _ => !extra.contains(id),
        });
        self.follows.0.retain(|f| self.rules.0.iter().any(|r| r.0 == f.0) || self.curves.0.iter().any(|c| c.0 == f.0));
        Ok(())
    }

    pub fn place(&mut self, s: Spot) -> Id {
        if let Snap::Point(p) = s.snap {
            return p;
        }
        let p = self.point(s.at);
        match s.snap {
            Snap::On(c) => _ = self.rule(Link::On(p, c)),
            Snap::Middle(c) => _ = self.rule(Link::Midpoint(p, c)),
            _ => {}
        }
        p
    }

    // ---- Shapes ----

    /// A rectangle between two opposite corners.
    pub fn rectangle(&mut self, p: Id, q: Id) -> [Id; 4] {
        let (a, b) = (self.at(p), self.at(q));
        let r = self.point(DVec2::new(b.x, a.y));
        let s = self.point(DVec2::new(a.x, b.y));
        let lines = [self.line(p, r), self.line(r, q), self.line(q, s), self.line(s, p)];
        self.rule(Link::Horizontal(p, r));
        self.rule(Link::Vertical(r, q));
        self.rule(Link::Horizontal(q, s));
        self.rule(Link::Vertical(s, p));
        lines
    }

    /// A rectangle around a middle point.
    pub fn rectangle_around(&mut self, middle: Id, q: Id) -> [Id; 4] {
        let p = self.point(self.at(middle) * 2.0 - self.at(q));
        let lines = self.rectangle(p, q);
        let diagonal = self.line(p, q);
        self.curves.get_mut(diagonal).unwrap().construction = true;
        self.rule(Link::Midpoint(middle, diagonal));
        lines
    }

    /// Equal sides around a construction circle.
    pub fn polygon(&mut self, center: Id, corner: Id, sides: usize) -> Vec<Id> {
        let (m, first) = (self.at(center), self.at(corner));
        let circle = self.curve(Form::Circle { center, radius: m.distance(first) });
        self.curves.get_mut(circle).unwrap().construction = true;
        let mut corners = vec![corner];
        for i in 1..sides {
            let turn = DVec2::from_angle(std::f64::consts::TAU * i as f64 / sides as f64);
            corners.push(self.point(m + turn.rotate(first - m)));
        }
        corners.iter().for_each(|p| _ = self.rule(Link::On(*p, circle)));
        let lines: Vec<Id> = (0..sides).map(|i| self.line(corners[i], corners[(i + 1) % sides])).collect();
        lines.windows(2).for_each(|w| _ = self.rule(Link::Equal(w[0], w[1])));
        lines
    }

    /// Two half circles joined by straight sides.
    pub fn slot(&mut self, m: Id, n: Id, radius: f64) -> [Id; 4] {
        let (a, b) = (self.at(m), self.at(n));
        let side = (b - a).normalize_or(DVec2::X).perp() * radius;
        let p = [a + side, a - side, b - side, b + side].map(|p| self.point(p));
        let left = self.curve(Form::Arc { center: m, a: p[0], b: p[1] });
        let right = self.curve(Form::Arc { center: n, a: p[2], b: p[3] });
        let (low, high) = (self.line(p[1], p[2]), self.line(p[3], p[0]));
        for (l, r) in [(low, left), (low, right), (high, right), (high, left)] {
            self.rule(Link::Tangent(l, r));
        }
        self.rule(Link::Equal(left, right));
        [left, low, right, high]
    }

    /// An arc between two points through a third.
    pub fn arc_through(&mut self, a: Id, b: Id, via: DVec2) -> Option<Id> {
        let (p, q) = (self.at(a), self.at(b));
        let (u, v) = (q - p, via - p);
        let k = 2.0 * u.perp_dot(v);
        if k.abs() < 1e-6 * u.length() * v.length().max(1e-6) {
            return None;
        }
        let c = p + DVec2::new(v.y * u.length_squared() - u.y * v.length_squared(), u.x * v.length_squared() - v.x * u.length_squared()) / k;
        let center = self.point(c);
        // `via` on the right of the way from a to b means the arc turns left.
        Some(self.curve(if k < 0.0 { Form::Arc { center, a, b } } else { Form::Arc { center, a: b, b: a } }))
    }

    // ---- Changing curves ----

    fn others(&self, curve: Id) -> Vec<(Id, Seg)> {
        self.curves
            .iter()
            .filter(|(id, _)| *id != curve && !is_built_in(*id))
            .flat_map(|(id, _)| segs(self, id).into_iter().map(move |g| (id, g)))
            .collect()
    }

    /// A point where a curve meets another one: the other's own end if that is
    /// where they meet, or else a new point that stays on the other curve.
    fn meeting(&mut self, at: DVec2, other: Id) -> Id {
        if let Some((a, b)) = self.ends(other)
            && let Some(p) = [a, b].into_iter().find(|p| self.at(*p).distance(at) < TOUCH * 10.0)
        {
            return p;
        }
        let round = self.form(other).is_line() || self.form(other).is_round();
        self.place(Spot { at, snap: if round { Snap::On(other) } else { Snap::Free } })
    }

    /// Removes the part of a curve around a place, up to where others cross it.
    pub fn trim(&mut self, curve: Id, near: DVec2) -> Result<(), String> {
        self.keeping(&[curve], |s| s.cut_part(curve, near))
    }

    /// The helper that holds what is left of a curve that followed a body.
    fn helper_of(&self, curve: Id) -> Option<Id> {
        let (a, b) = self.curves.get(curve).filter(|c| !c.construction && !is_built_in(curve) && (c.form.is_line() || c.form.is_round())).and_then(|_| self.ends(curve))?;
        let line = self.form(curve).is_line();
        let on = |p: Id, k: Id| self.rules.iter().any(|(_, r)| r.link == Link::On(p, k));
        let fits = |k: Id| {
            let own = self.form(k).points();
            (on(a, k) || on(b, k)) && [a, b].iter().all(|p| own.contains(p) || on(*p, k))
        };
        self.curves.iter().filter(|(k, c)| *k != curve && c.construction && c.form.is_line() == line && self.is_linked(*k)).map(|c| c.0).find(|k| fits(*k))
    }

    /// Changes the ends of curves. If one follows a body, a helper with its old
    /// ends goes on following, and holds what becomes of the curve.
    fn keeping<T>(&mut self, curves: &[Id], change: impl FnOnce(&mut Self) -> Result<T, String>) -> Result<T, String> {
        let linked: Vec<Id> = curves.iter().copied().filter(|c| !is_built_in(*c) && self.is_linked(*c) && (self.form(*c).is_line() || self.form(*c).is_round())).collect();
        let mut held = vec![];
        for c in curves.iter().copied().filter(|c| !linked.contains(c)) {
            // Changed before, so its helper is there already.
            if let Some(keep) = self.helper_of(c) {
                held.push((c, keep));
            }
        }
        for c in linked {
            let form = self.form(c).clone();
            let keep = self.curve(form);
            self.curves.get_mut(keep).unwrap().construction = true;
            for (_, r) in &mut self.rules.0 {
                if let Link::Held(of, _) = &mut r.link
                    && *of == c
                {
                    *of = keep;
                }
            }
            held.push((c, keep));
        }
        let first = self.next;
        let old: Vec<Id> = held.iter().flat_map(|(_, k)| self.form(*k).points()).collect();
        let value = change(self)?;
        for (c, keep) in held {
            // What is left of it, and the piece on the other side of a gap.
            let pieces: Vec<Id> = self.curves.iter().map(|k| k.0).filter(|k| *k == c || *k >= first && curves == [c]).collect();
            if pieces.is_empty() {
                if !self.rules.iter().any(|(_, r)| matches!(r.link, Link::On(_, k) if k == keep)) {
                    self.delete(&[keep]);
                }
                continue;
            }
            for p in pieces {
                let ends = self.ends(p).map(|(a, b)| vec![a, b]).unwrap_or_default();
                for e in ends {
                    if !old.contains(&e) && !is_built_in(e) && !self.rules.iter().any(|(_, r)| r.link == Link::On(e, keep)) {
                        self.rule(Link::On(e, keep));
                    }
                }
            }
        }
        Ok(value)
    }

    fn cut_part(&mut self, curve: Id, near: DVec2) -> Result<(), String> {
        let form = self.form(curve).clone();
        if !form.is_line() && !form.is_round() {
            return Err("Only lines, circles and arcs can be trimmed.".into());
        }
        let seg = segs(self, curve).remove(0);
        let mut cuts: Vec<(f64, DVec2, Id)> = Vec::new();
        for (id, g) in self.others(curve) {
            cuts.extend(crossings(&seg, &g).into_iter().map(|p| (seg.nearest(p).0, p, id)));
        }
        let whole = matches!(form, Form::Circle { .. });
        if !whole {
            cuts.retain(|c| c.1.distance(seg.start()) > TOUCH * 10.0 && c.1.distance(seg.end()) > TOUCH * 10.0);
        }
        cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
        cuts.dedup_by(|a, b| a.1.distance(b.1) < TOUCH * 10.0);
        let t = seg.nearest(near).0;
        let mut before = cuts.iter().rfind(|c| c.0 <= t).copied();
        let mut after = cuts.iter().find(|c| c.0 > t).copied();
        if whole {
            // Around a circle, the last cut also comes before the first.
            before = before.or(cuts.last().copied());
            after = after.or(cuts.first().copied());
        }
        let (Form::Line { .. } | Form::Arc { .. }) = form else {
            let (Some(b), Some(a), Some(center)) = (before, after, self.center(curve)) else {
                self.delete(&[curve]);
                return Ok(());
            };
            if cuts.len() < 2 {
                self.delete(&[curve]);
                return Ok(());
            }
            let (from, to) = (self.meeting(a.1, a.2), self.meeting(b.1, b.2));
            self.curves.get_mut(curve).unwrap().form = Form::Arc { center, a: from, b: to };
            return Ok(());
        };
        let (a, b) = self.ends(curve).unwrap();
        let with = |form: &Form, a: Id, b: Id| match form {
            Form::Arc { center, .. } => Form::Arc { center: *center, a, b },
            _ => Form::Line { a, b },
        };
        match (before, after) {
            (None, None) => self.delete(&[curve]),
            (Some(cut), None) => {
                let p = self.meeting(cut.1, cut.2);
                self.curves.get_mut(curve).unwrap().form = with(&form, a, p);
                self.shorten(curve, a, b, p);
            }
            (None, Some(cut)) => {
                let p = self.meeting(cut.1, cut.2);
                self.curves.get_mut(curve).unwrap().form = with(&form, p, b);
                self.shorten(curve, b, a, p);
            }
            (Some(first), Some(last)) => {
                let (p, q) = (self.meeting(first.1, first.2), self.meeting(last.1, last.2));
                self.curves.get_mut(curve).unwrap().form = with(&form, a, p);
                let rest = self.curve(with(&form, q, b));
                self.curves.get_mut(rest).unwrap().construction = self.curves.get(curve).unwrap().construction;
                self.turn(a, b, p);
                if form.is_line() {
                    self.rule(Link::On(q, curve));
                    self.rule(Link::On(b, curve));
                } else {
                    self.rule(Link::Equal(curve, rest));
                }
            }
        }
        Ok(())
    }

    /// Level and upright rules about a line follow its new end.
    fn turn(&mut self, stays: Id, old: Id, new: Id) {
        for (_, r) in &mut self.rules.0 {
            if matches!(r.link, Link::Horizontal(p, q) | Link::Vertical(p, q) if (p, q) == (stays, old) || (q, p) == (stays, old)) {
                r.link = r.link.with_point(old, new);
            }
        }
    }

    /// A curve that ended at `old` now ends at `new`.
    fn shorten(&mut self, curve: Id, stays: Id, old: Id, new: Id) {
        self.turn(stays, old, new);
        if self.uses(old) == 0 && !is_built_in(old) {
            self.points.remove(old);
            self.tidy();
        } else {
            self.rule(Link::On(old, curve));
        }
    }

    /// Lengthens the nearer end of a line or arc up to the next curve.
    pub fn extend(&mut self, curve: Id, near: DVec2) -> Result<(), String> {
        self.keeping(&[curve], |s| s.lengthen(curve, near))
    }

    fn lengthen(&mut self, curve: Id, near: DVec2) -> Result<(), String> {
        let form = self.form(curve).clone();
        let Some((a, b)) = self.ends(curve).filter(|_| form.is_line() || form.is_round()) else {
            return Err("Only lines and arcs can be extended.".into());
        };
        let (pa, pb) = (self.at(a), self.at(b));
        let at_end = near.distance(pb) < near.distance(pa);
        let (end, far) = if at_end { (b, a) } else { (a, b) };
        let from = self.at(end);
        let way = match &form {
            Form::Line { .. } => Seg::Line { a: from, b: from + (from - self.at(far)).normalize_or(DVec2::X) * 1e4 },
            _ => Seg::arc(self.at(self.center(curve).unwrap()), from, self.at(far), at_end),
        };
        let mut best: Option<(f64, DVec2, Id)> = None;
        for (id, g) in self.others(curve) {
            for p in crossings(&way, &g) {
                let t = way.nearest(p).0;
                if p.distance(from) > TOUCH * 10.0 && p.distance(self.at(far)) > TOUCH * 10.0 && best.is_none_or(|b| t < b.0) {
                    best = Some((t, p, id));
                }
            }
        }
        let (_, at, other) = best.ok_or("There is nothing in this direction to extend to.")?;
        let p = self.meeting(at, other);
        self.curves.get_mut(curve).unwrap().form = match form {
            Form::Arc { center, .. } if at_end => Form::Arc { center, a, b: p },
            Form::Arc { center, .. } => Form::Arc { center, a: p, b },
            _ if at_end => Form::Line { a, b: p },
            _ => Form::Line { a: p, b },
        };
        self.shorten(curve, far, end, p);
        Ok(())
    }

    /// Rounds the corner where two lines meet.
    pub fn round_corner(&mut self, corner: Id, radius: f64, formula: &str) -> Result<Id, String> {
        let all: Vec<Id> = self.curves.iter().filter(|(_, c)| c.form.points().contains(&corner)).map(|c| c.0).collect();
        // Helpers may end there as well.
        let real: Vec<Id> = all.iter().copied().filter(|c| !self.curves.get(*c).unwrap().construction).collect();
        let list = if real.len() == 2 { real } else { all };
        self.keeping(&list, |s| s.bend(&list, corner, radius, formula))
    }

    fn bend(&mut self, list: &[Id], corner: Id, radius: f64, formula: &str) -> Result<Id, String> {
        let [l, m] = list[..] else { return Err("Pick a corner where exactly two lines meet.".into()) };
        let (Form::Line { .. }, Form::Line { .. }) = (self.form(l), self.form(m)) else {
            return Err("Only a corner between two straight lines can be rounded.".into());
        };
        let far = |s: &Self, c: Id| s.ends(c).map(|(a, b)| if a == corner { b } else { a }).unwrap();
        let (fl, fm) = (far(self, l), far(self, m));
        let p = self.at(corner);
        let (u, v) = (self.at(fl) - p, self.at(fm) - p);
        let half = u.angle_to(v).abs() / 2.0;
        if half < 0.01 || half > std::f64::consts::FRAC_PI_2 - 0.01 {
            return Err("These lines form no corner.".into());
        }
        let back = radius / half.tan();
        if !(radius > 0.0) || back > u.length().min(v.length()) - 1e-6 {
            return Err(format!("A radius of {formula} does not fit this corner."));
        }
        let (u, v) = (u.normalize(), v.normalize());
        let (a, b) = (self.point(p + u * back), self.point(p + v * back));
        let center = self.point(p + (u + v).normalize() * (radius / half.sin()));
        let left = (self.at(a) - self.at(center)).perp_dot(self.at(b) - self.at(center)) > 0.0;
        let arc = self.curve(if left { Form::Arc { center, a, b } } else { Form::Arc { center, a: b, b: a } });
        for (line, far, new) in [(l, fl, a), (m, fm, b)] {
            self.turn(far, corner, new);
            if let Form::Line { a, b } = &mut self.curves.get_mut(line).unwrap().form {
                *(if *a == corner { a } else { b }) = new;
            }
        }
        // Dimensions to the old corner keep working from where it was.
        if is_built_in(corner) || self.rules.iter().any(|(_, r)| r.link.points().contains(&corner)) {
            self.rule(Link::On(corner, l));
            self.rule(Link::On(corner, m));
        } else {
            self.points.remove(corner);
        }
        self.rule(Link::Tangent(l, arc));
        self.rule(Link::Tangent(m, arc));
        self.dimension(Link::Radius(arc), formula, DVec2::ZERO);
        Ok(arc)
    }

    /// The curves connected end to end with this one.
    pub fn connected(&self, curve: Id) -> Vec<Id> {
        let mut out = vec![curve];
        let mut i = 0;
        while i < out.len() {
            if let Some((a, b)) = self.ends(out[i]) {
                for p in [a, b] {
                    let next: Vec<Id> = self
                        .curves
                        .iter()
                        .filter(|(id, c)| *id != out[i] && !is_built_in(*id) && !c.construction && self.ends(*id).is_some_and(|e| e.0 == p || e.1 == p))
                        .map(|c| c.0)
                        .collect();
                    // Where three or more meet, there is no telling which one to follow.
                    if let [n] = next[..]
                        && !out.contains(&n)
                    {
                        out.push(n);
                    }
                }
            }
            i += 1;
        }
        out
    }

    /// Draws a copy of an outline at a distance, on the side of `toward`.
    pub fn offset(&mut self, curve: Id, distance: f64, formula: &str, toward: DVec2) -> Result<Vec<Id>, String> {
        if distance <= 0.0 {
            return Err("The distance must be more than 0.".into());
        }
        let list = self.connected(curve);
        if list.iter().any(|c| !self.form(*c).is_line() && !self.form(*c).is_round()) {
            return Err("Only outlines of lines, circles and arcs can be offset.".into());
        }
        let ordered = chain(list.iter().map(|c| (*c, segs(self, *c).remove(0))).collect()).ok_or("These lines are not connected.")?;
        let (from, ordered): (Vec<Id>, Vec<Seg>) = ordered.into_iter().unzip();
        let closed = ordered[0].start().distance(ordered[ordered.len() - 1].end()) < TOUCH * 10.0;
        let near = ordered.iter().map(|g| (g, g.nearest(toward))).min_by(|a, b| a.1.1.distance(toward).total_cmp(&b.1.1.distance(toward))).unwrap();
        let ahead = near.0.point((near.1.0 + 1e-4).min(1.0)) - near.0.point((near.1.0 - 1e-4).max(0.0));
        let left = ahead.perp_dot(toward - near.1.1) > 0.0;
        let moved = offset(&ordered, if left { distance } else { -distance }, closed)?;
        let n = moved.len();
        if let [Seg::Arc { center, radius, sweep, .. }] = &moved[..]
            && sweep.abs() > std::f64::consts::TAU - 1e-6
        {
            let center = self.center(from[0]).unwrap_or_else(|| self.point(*center));
            let new = self.curve(Form::Circle { center, radius: *radius });
            self.dimension(Link::Gap(from[0], new), formula, DVec2::ZERO);
            return Ok(vec![new]);
        }
        let mut corners: Vec<Id> = moved.iter().map(|g| self.point(g.start())).collect();
        corners.push(if closed { corners[0] } else { self.point(moved[n - 1].end()) });
        let mut new = Vec::new();
        for (i, g) in moved.iter().enumerate() {
            let (a, b) = (corners[i], corners[i + 1]);
            new.push(match g {
                Seg::Arc { sweep, .. } => {
                    let center = self.center(from[i]).unwrap();
                    self.curve(if *sweep > 0.0 { Form::Arc { center, a, b } } else { Form::Arc { center, a: b, b: a } })
                }
                _ => self.line(a, b),
            });
        }
        // Smooth joints first: they already decide the size of what follows.
        for i in 0..if closed { n } else { n - 1 } {
            let (g, h) = (&ordered[i], &ordered[(i + 1) % n]);
            let ways = (g.reversed().point(1e-5) - g.end(), h.point(1e-5) - h.start());
            let smooth = ways.0.normalize_or_zero().dot(ways.1.normalize_or_zero()) < -0.99999;
            if smooth && !(self.form(new[i]).is_line() && self.form(new[(i + 1) % n]).is_line()) {
                self.rule(Link::Tangent(new[i], new[(i + 1) % n]));
            }
        }
        let first = new.iter().position(|c| self.form(*c).is_line()).unwrap_or(0);
        for i in 0..n {
            if self.form(new[i]).is_line() {
                self.rule(Link::Parallel(from[i], new[i]));
            }
        }
        let main = self.dimension(Link::Gap(from[first], new[first]), formula, DVec2::ZERO);
        for i in (0..n).filter(|i| *i != first) {
            let follow = self.dimension(Link::Gap(from[i], new[i]), format!("d{main}"), DVec2::ZERO);
            self.rules.get_mut(follow).unwrap().size.as_mut().unwrap().hidden = true;
        }
        Ok(new)
    }

    /// Moves points, and everything their rules drag along, as far as the rules
    /// allow. Sizes of picked circles are set by the caller.
    pub fn pull(&mut self, to: &[(Id, DVec2)], held: &[Id], values: &HashMap<Id, f64>) {
        let start: Vec<(Id, DVec2)> =
            to.iter().filter(|(p, _)| !is_built_in(*p)).filter_map(|(p, _)| Some((*p, *self.points.get(*p)?))).collect();
        // A long jump can end up in a mirrored solution, so then go in small steps.
        for steps in [1, 4, 16] {
            let old = self.clone();
            let whole = (1..=steps).all(|i| {
                let last = self.clone();
                for (p, from) in &start {
                    let end = to.iter().find(|t| t.0 == *p).unwrap().1;
                    *self.points.get_mut(*p).unwrap() = from.lerp(end, i as f64 / steps as f64);
                }
                let ok = solve(self, values, held).is_ok() && same_sides(self, &last);
                if !ok {
                    *self = last;
                }
                ok
            });
            if whole || steps == 16 {
                return;
            }
            *self = old;
        }
    }

    // ---- Constraints and dimensions ----

    /// The constraints that make sense for some picked points and curves, in
    /// the order they were picked.
    pub fn options(&self, picked: &[Id]) -> Vec<(&'static str, Vec<Link>)> {
        let points: Vec<Id> = picked.iter().copied().filter(|p| self.points.get(*p).is_some()).collect();
        let curves: Vec<Id> = picked.iter().copied().filter(|c| self.curves.get(*c).is_some()).collect();
        let lines: Vec<Id> = curves.iter().copied().filter(|c| self.form(*c).is_line()).collect();
        let rounds: Vec<Id> = curves.iter().copied().filter(|c| self.form(*c).is_round()).collect();
        let (p, c, l, r) = (points.len(), curves.len(), lines.len(), rounds.len());
        let pairs = |list: &[Id], make: fn(Id, Id) -> Link| list.windows(2).map(|w| make(w[0], w[1])).collect::<Vec<_>>();
        let mut out: Vec<(&'static str, Vec<Link>)> = Vec::new();
        for (key, make) in [("horizontal", Link::Horizontal as fn(Id, Id) -> Link), ("vertical", Link::Vertical)] {
            let free: Vec<Id> = lines.iter().copied().filter(|l| !is_built_in(*l)).collect();
            if l > 0 && l == c && p == 0 && free.len() == l {
                out.push((key, free.iter().map(|c| self.ends(*c).unwrap()).map(|(a, b)| make(a, b)).collect()));
            } else if p >= 2 && c == 0 {
                out.push((key, pairs(&points, make)));
            }
        }
        match (p, l, r) {
            (2, 0, 0) => out.push(("coincident", vec![Link::Coincident(points[0], points[1])])),
            (1, 1, 0) | (1, 0, 1) if c == 1 => out.push(("coincident", vec![Link::On(points[0], curves[0])])),
            (0, 2, 0) => {
                let (keep, turn) = if is_built_in(lines[1]) { (lines[1], lines[0]) } else { (lines[0], lines[1]) };
                let (a, b) = self.ends(turn).unwrap();
                out.push(("coincident", vec![Link::On(a, keep), Link::On(b, keep)]));
            }
            _ => {}
        }
        if p == 0 && l == c && l >= 2 {
            out.push(("parallel", pairs(&lines, Link::Parallel)));
            if l == 2 {
                out.push(("perpendicular", pairs(&lines, Link::Perpendicular)));
            }
        }
        if p == 0 && c == 2 && r >= 1 && l + r == 2 {
            out.push(("tangent", vec![Link::Tangent(curves[0], curves[1])]));
        }
        if p == 0 && c >= 2 && (l == c && !lines.iter().any(|l| is_built_in(*l)) || r == c) {
            out.push(("equal", pairs(&curves, Link::Equal)));
        }
        if p == 0 && r == c && r >= 2 {
            out.push(("concentric", pairs(&rounds, Link::Concentric)));
        } else if p == 1 && r == 1 && c == 1 {
            out.push(("concentric", vec![Link::Coincident(points[0], self.center(rounds[0]).unwrap())]));
        }
        if let Some(&axis) = lines.last() {
            if p == 2 && c == 1 {
                out.push(("symmetric", vec![Link::Symmetric(points[0], points[1], axis)]));
            } else if p == 0 && l == 3 && c == 3 {
                let ((a, b), (e, f)) = (self.ends(lines[0]).unwrap(), self.ends(lines[1]).unwrap());
                let (o, z) = self.ends(axis).unwrap();
                let (o, d) = (self.at(o), (self.at(z) - self.at(o)).normalize_or(DVec2::X));
                let image = self.at(a) - d.perp() * 2.0 * d.perp_dot(self.at(a) - o);
                let (e, f) = if image.distance(self.at(e)) <= image.distance(self.at(f)) { (e, f) } else { (f, e) };
                out.push(("symmetric", vec![Link::Symmetric(a, e, axis), Link::Symmetric(b, f, axis)]));
            } else if p == 0 && r == 2 && c == 3 {
                let (a, b) = (self.center(rounds[0]).unwrap(), self.center(rounds[1]).unwrap());
                out.push(("symmetric", vec![Link::Symmetric(a, b, axis), Link::Equal(rounds[0], rounds[1])]));
            }
        }
        if p == 1 && l == 1 && c == 1 && !is_built_in(lines[0]) {
            out.push(("midpoint", vec![Link::Midpoint(points[0], lines[0])]));
        }
        let mut fixed: Vec<Id> = points.clone();
        fixed.extend(curves.iter().flat_map(|c| self.form(*c).points()));
        fixed.retain(|p| !is_built_in(*p));
        fixed.sort();
        fixed.dedup();
        if !fixed.is_empty() {
            out.push(("fix", fixed.iter().map(|p| Link::Fixed(*p, self.at(*p))).collect()));
        }
        out
    }

    /// Adds constraints by the name `options` gives them.
    pub fn constrain(&mut self, key: &str, picked: &[Id], names: &Names) -> Result<(), String> {
        let links = self.options(picked).into_iter().find(|o| o.0 == key).ok_or("This constraint does not fit what is selected.")?.1;
        self.attempt(names, |s| {
            let new: Vec<Id> = links.iter().map(|l| s.rule(*l)).collect();
            // Constraints that already hold would be dropped again without a word.
            let values = s.values(names)?;
            let mut test = s.clone();
            if solve(&mut test, &values, &[]).is_ok() {
                let extra = freedom(&test, &values).extra;
                if new.iter().all(|n| extra.contains(n)) {
                    return Err("The other constraints already make sure of this.".into());
                }
            }
            Ok(())
        })
    }

    /// The dimension that fits some picked things, for a label at `at`.
    pub fn dimension_for(&self, picked: &[Id], at: DVec2) -> Option<Link> {
        let as_point = |id: Id| if self.points.get(id).is_some() { Some(id) } else { self.curves.get(id).and_then(|_| self.center(id)) };
        let as_line = |id: Id| self.curves.get(id).filter(|c| c.form.is_line()).map(|_| id);
        let span = |p: Id, q: Id| {
            let (a, b) = (self.at(p), self.at(q));
            let (lo, hi) = (a.min(b), a.max(b));
            let size = hi - lo;
            let (level, upright) = (size.y < 1e-6, size.x < 1e-6);
            // Beside the two points means their height, above or below their width.
            let within = |k: usize| at[k] >= lo[k] && at[k] <= hi[k];
            if level || upright || within(0) == within(1) {
                Link::Distance(p, q)
            } else if within(0) {
                Link::Across(p, q)
            } else {
                Link::Up(p, q)
            }
        };
        match *picked {
            [one] => {
                if let Some(l) = as_line(one).filter(|l| !is_built_in(*l)) {
                    let (a, b) = self.ends(l)?;
                    return Some(span(a, b));
                }
                match self.curves.get(one)?.form {
                    Form::Circle { .. } => Some(Link::Diameter(one)),
                    Form::Arc { .. } => Some(Link::Radius(one)),
                    _ => None,
                }
            }
            [a, b] => match (as_line(a), as_line(b)) {
                (Some(l), Some(m)) => {
                    let dir = |c: Id| self.ends(c).map(|(a, b)| (self.at(a), (self.at(b) - self.at(a)).normalize_or(DVec2::X))).unwrap();
                    let ((o, u), (q, v)) = (dir(l), dir(m));
                    let k = u.perp_dot(v);
                    if k.abs() < 1e-5 {
                        return Some(Link::Gap(l, m));
                    }
                    let corner = o + u * ((q - o).perp_dot(v) / k);
                    let c = at - corner;
                    let (s, t) = (c.perp_dot(v) / k, u.perp_dot(c) / k);
                    Some(Link::Angle(l, m, (s > 0.0) != (t > 0.0)))
                }
                (Some(l), None) => as_point(b).map(|p| Link::ToLine(p, l)),
                (None, Some(l)) => as_point(a).map(|p| Link::ToLine(p, l)),
                _ => {
                    let (p, q) = (as_point(a)?, as_point(b)?);
                    if p == q {
                        // Two circles around the same centre.
                        return (self.curves.get(a).is_some() && self.curves.get(b).is_some()).then_some(Link::Gap(a, b));
                    }
                    Some(span(p, q))
                }
            },
            _ => None,
        }
    }

    /// Adds a dimension with its present size.
    pub fn measure_new(&mut self, link: Link, label: DVec2, names: &Names) -> Result<Id, String> {
        let now = (self.measure(&link) * 1000.0).round() / 1000.0;
        if now == 0.0 && matches!(link, Link::Distance(..) | Link::Radius(_) | Link::Diameter(_)) {
            return Err("There is no distance to measure here.".into());
        }
        self.attempt(names, |s| Ok(s.dimension(link, format!("{now}"), label)))
    }

    /// Changes the size of a dimension.
    pub fn set_formula(&mut self, id: Id, formula: &str, names: &Names) -> Result<(), String> {
        let own = |s: &Self| s.rules.get(id).and_then(|r| r.size.clone());
        if own(self).is_none_or(|s| s.driven) {
            return Err("Other constraints already decide this size, so it only shows the result.".into());
        }
        self.attempt(names, |s| {
            s.rules.get_mut(id).and_then(|r| r.size.as_mut()).unwrap().formula = formula.trim().into();
            Ok(())
        })
    }

    /// After something was deleted, sizes that only followed may decide again.
    pub fn refresh_driven(&mut self, names: &Names) {
        let list: Vec<Id> = self.rules.iter().filter(|(_, r)| r.size.as_ref().is_some_and(|s| s.driven)).map(|r| r.0).collect();
        for id in list {
            let Some(link) = self.rules.get(id).map(|r| r.link) else { continue };
            let now = self.measure(&link);
            let mut test = self.clone();
            let size = test.rules.get_mut(id).unwrap().size.as_mut().unwrap();
            (size.driven, size.formula) = (false, format!("{}", (now * 1000.0).round() / 1000.0));
            let Ok(values) = test.values(names) else { continue };
            if solve(&mut test, &values, &[]).is_ok() && !freedom(&test, &values).extra.contains(&id) {
                *self = test;
            }
        }
    }
}
