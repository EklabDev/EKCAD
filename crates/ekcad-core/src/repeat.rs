//! Repeating parts of a sketch: mirror images, patterns, symmetry while drawing,
//! and copies that are pasted elsewhere.

use crate::formula::{Names, evaluate, rename};
use crate::outline::segs;
use crate::sketch::{Form, Id, Link, Sketch, Symmetry, Table, is_built_in};
use glam::DVec2;
use std::collections::HashMap;
use std::f64::consts::TAU;

/// Images closer than this to something that is there already are the same thing.
const SAME: f64 = 1e-4;

#[derive(Clone, Copy, Debug)]
pub enum How {
    /// Across a line.
    Mirror(Id),
    /// Around a point, by an angle.
    Turn(Id, f64),
    Shift(DVec2),
}

impl Sketch {
    fn image(&self, how: How, p: DVec2) -> DVec2 {
        match how {
            How::Mirror(line) => {
                let (a, b) = self.ends(line).map_or((DVec2::ZERO, DVec2::X), |(a, b)| (self.at(a), self.at(b)));
                let d = (b - a).normalize_or(DVec2::X);
                p - d.perp() * 2.0 * d.perp_dot(p - a)
            }
            How::Turn(center, angle) => {
                let c = self.at(center);
                c + DVec2::from_angle(angle).rotate(p - c)
            }
            How::Shift(by) => p + by,
        }
    }

    /// Draws curves once more somewhere else. The copies follow the originals.
    fn repeat(&mut self, curves: &[Id], how: How) -> Result<Vec<Id>, String> {
        let line = if let How::Mirror(l) = how { Some(l) } else { None };
        let mut twin: HashMap<Id, Id> = HashMap::new();
        let mut out = Vec::new();
        for &c in curves.iter().filter(|c| Some(**c) != line && !is_built_in(**c)) {
            let Some(old) = self.curves.get(c).cloned() else { continue };
            if matches!(old.form, Form::Text { .. }) && !matches!(how, How::Shift(_)) {
                return Err("Text can only be copied in rows. It cannot be mirrored or turned in a sketch.".into());
            }
            if matches!(old.form, Form::Cast { .. }) {
                return Err("This projected curve cannot be copied here. Unlink it from its body first.".into());
            }
            for p in old.form.points() {
                if twin.contains_key(&p) {
                    continue;
                }
                let (at, to) = (self.at(p), self.image(how, self.at(p)));
                if at.distance(to) < SAME {
                    // It is on the mirror line or in the centre, and stays there.
                    match how {
                        _ if is_built_in(p) => {}
                        How::Mirror(l) => _ = self.rule(Link::On(p, l)),
                        How::Turn(m, _) if m != p => _ = self.rule(Link::Coincident(p, m)),
                        _ => {}
                    }
                    twin.insert(p, p);
                    continue;
                }
                let there = self.points.iter().find(|(q, a)| *q != p && a.distance(to) < SAME && !is_built_in(*q)).map(|q| q.0);
                let new = there.unwrap_or_else(|| self.point(to));
                self.rule(match how {
                    How::Mirror(l) => Link::Symmetric(p, new, l),
                    How::Turn(m, by) => Link::Turned(p, new, m, by),
                    How::Shift(by) => Link::Shifted(p, new, by),
                });
                twin.insert(p, new);
            }
            let flip = line.is_some();
            let all = |list: &[Id]| list.iter().map(|p| twin[p]).collect::<Vec<Id>>();
            let form = match &old.form {
                Form::Line { a, b } => Form::Line { a: twin[a], b: twin[b] },
                Form::Circle { center, radius } => Form::Circle { center: twin[center], radius: *radius },
                // A mirror image turns the other way.
                Form::Arc { center, a, b } if flip => Form::Arc { center: twin[center], a: twin[b], b: twin[a] },
                Form::Arc { center, a, b } => Form::Arc { center: twin[center], a: twin[a], b: twin[b] },
                Form::Spline { through, closed } => Form::Spline { through: all(through), closed: *closed },
                Form::Control { points, closed } => Form::Control { points: all(points), closed: *closed },
                Form::Text { at, text, font, size } => Form::Text { at: twin[at], text: text.clone(), font: font.clone(), size: *size },
                Form::Cast { .. } => unreachable!(),
            };
            if self.curves.iter().any(|(_, c)| same(&c.form, &form)) {
                continue;
            }
            let new = self.curve(form);
            self.curves.get_mut(new).unwrap().construction = old.construction;
            if matches!(old.form, Form::Circle { .. }) {
                self.rule(Link::Equal(c, new));
            }
            out.push(new);
        }
        Ok(out)
    }

    /// Draws a mirror image that follows the original.
    pub fn mirror(&mut self, curves: &[Id], line: Id) -> Result<Vec<Id>, String> {
        if !self.curves.get(line).is_some_and(|c| c.form.is_line()) {
            return Err("Pick a line to mirror across.".into());
        }
        let out = self.repeat(curves, How::Mirror(line))?;
        if out.is_empty() { Err("Pick the curves to mirror first. What is already symmetric is not drawn again.".into()) } else { Ok(out) }
    }

    /// Draws `count` of something in all, spread over an angle around a point.
    pub fn ring(&mut self, curves: &[Id], center: Id, count: usize, angle: f64) -> Result<Vec<Id>, String> {
        if !(2..=100).contains(&count) {
            return Err("The number must be from 2 to 100.".into());
        }
        // A full turn ends where it starts, so the last one stops one short.
        let step = if (angle.abs() - TAU).abs() < 1e-9 { angle / count as f64 } else { angle / (count - 1) as f64 };
        let mut out = Vec::new();
        for i in 1..count {
            out.extend(self.repeat(curves, How::Turn(center, step * i as f64))?);
        }
        Ok(out)
    }

    /// Draws something in rows: `count[0]` along `by[0]`, `count[1]` along `by[1]`.
    pub fn rows(&mut self, curves: &[Id], count: [usize; 2], by: [DVec2; 2]) -> Result<Vec<Id>, String> {
        if count[0] == 0 || count[1] == 0 || !(2..=100).contains(&(count[0].min(1000) * count[1].min(1000))) {
            return Err("There must be from 2 to 100 in all.".into());
        }
        let mut out = Vec::new();
        for (i, j) in (0..count[1]).flat_map(|j| (0..count[0]).map(move |i| (i, j))).skip(1) {
            out.extend(self.repeat(curves, How::Shift(by[0] * i as f64 + by[1] * j as f64))?);
        }
        Ok(out)
    }

    // ---- Symmetry ----

    /// Repeats curves the way the sketch's symmetry asks for. Returns the new ones.
    pub fn symmetrize(&mut self, curves: &[Id]) -> Result<Vec<Id>, String> {
        let Symmetry { lines, turns, center } = self.symmetry.clone();
        let plain = |c: &Id| !lines.contains(c) && self.curves.get(*c).is_some_and(|c| !matches!(c.form, Form::Text { .. } | Form::Cast { .. }));
        let first: Vec<Id> = curves.iter().copied().filter(plain).collect();
        let mut all = first.clone();
        for i in 1..turns {
            all.extend(self.repeat(&first, How::Turn(center, TAU * i as f64 / turns as f64))?);
        }
        for l in lines {
            all.extend(self.repeat(&all.clone(), How::Mirror(l))?);
        }
        Ok(all.split_off(first.len()))
    }

    /// Ties a new point to the points at its images.
    fn link_images(&mut self, point: Id) {
        let Symmetry { lines, turns, center } = self.symmetry.clone();
        let mut set = vec![point];
        let mut hows: Vec<(usize, How)> =
            (1..turns).map(|i| (1, How::Turn(center, TAU * i as f64 / turns as f64))).collect();
        hows.extend(lines.iter().map(|l| (usize::MAX, How::Mirror(*l))));
        for (many, how) in hows {
            for p in set.clone().into_iter().take(many) {
                let to = self.image(how, self.at(p));
                let Some(q) = self.points.iter().find(|(q, a)| *q != p && a.distance(to) < SAME && !is_built_in(*q)).map(|q| q.0) else { continue };
                self.rule(match how {
                    How::Mirror(l) => Link::Symmetric(p, q, l),
                    How::Turn(m, by) => Link::Turned(p, q, m, by),
                    How::Shift(by) => Link::Shifted(p, q, by),
                });
                if !set.contains(&q) {
                    set.push(q);
                }
            }
        }
    }

    /// Does something at a place of a curve, and at all its images.
    pub fn at_images(&mut self, curve: Id, at: DVec2, mut act: impl FnMut(&mut Self, Id, DVec2) -> Result<(), String>) -> Result<(), String> {
        let far = |s: &Self, c: Id, p: DVec2| segs(s, c).iter().map(|g| g.nearest(p).1.distance(p)).fold(f64::MAX, f64::min);
        let reach = far(self, curve, at) + 1e-3;
        let kind = std::mem::discriminant(self.form(curve));
        for (i, p) in self.places(at).into_iter().enumerate() {
            let c = if i == 0 {
                Some(curve)
            } else {
                let near = self.curves.iter().filter(|(c, k)| !is_built_in(*c) && std::mem::discriminant(&k.form) == kind);
                near.map(|c| (far(self, c.0, p), c.0)).filter(|c| c.0 < reach).min_by(|a, b| a.0.total_cmp(&b.0)).map(|c| c.1)
            };
            if let Some(c) = c {
                act(self, c, p)?;
            }
        }
        Ok(())
    }

    /// Rounds a corner and its images, all with one radius.
    pub fn round_corners(&mut self, corner: Id, radius: f64, formula: &str) -> Result<(), String> {
        let mut main = None;
        for p in self.with_images(&[corner]) {
            let arc = self.round_corner(p, radius, formula)?;
            let Some(size) = self.rules.iter().find(|r| r.1.link == Link::Radius(arc)).map(|r| r.0) else { continue };
            match main {
                None => main = Some(size),
                Some(main) => {
                    let s = self.rules.get_mut(size).unwrap().size.as_mut().unwrap();
                    (s.formula, s.hidden) = (format!("d{main}"), true);
                }
            }
        }
        Ok(())
    }

    /// Adds a point to a curve and its images.
    pub fn add_points(&mut self, curve: Id, at: DVec2) -> Result<(), String> {
        let mut first = None;
        self.at_images(curve, at, |s, c, p| {
            let new = s.add_point(c, p)?;
            first.get_or_insert(new);
            Ok(())
        })?;
        if let Some(p) = first {
            self.link_images(p);
        }
        Ok(())
    }

    /// A place and everywhere the symmetry repeats it, itself first.
    pub fn places(&self, p: DVec2) -> Vec<DVec2> {
        let s = &self.symmetry;
        let mut out = vec![p];
        out.extend((1..s.turns).map(|i| self.image(How::Turn(s.center, TAU * i as f64 / s.turns as f64), p)));
        for l in &s.lines {
            let more: Vec<DVec2> = out.iter().map(|p| self.image(How::Mirror(*l), *p)).collect();
            out.extend(more);
        }
        let mut seen: Vec<DVec2> = Vec::new();
        out.retain(|p| {
            let new = seen.iter().all(|q| q.distance(*p) > SAME);
            seen.push(*p);
            new
        });
        out
    }

    /// Points and curves together with their images.
    pub fn with_images(&self, ids: &[Id]) -> Vec<Id> {
        if !self.symmetry.is_on() {
            return ids.to_vec();
        }
        let mut out = ids.to_vec();
        for id in ids {
            if let Some(p) = self.points.get(*id) {
                let near = |q: DVec2| self.points.iter().find(|(i, a)| !is_built_in(*i) && a.distance(q) < SAME).map(|p| p.0);
                out.extend(self.places(*p).into_iter().skip(1).filter_map(near));
            } else if self.curves.get(*id).is_some() {
                // Three places along a curve tell where its images are.
                let Some(marks) = self.marks(*id) else { continue };
                let images: Vec<Vec<DVec2>> = marks.iter().map(|m| self.all_places(*m)).collect();
                for k in 1..images[0].len() {
                    let on = |c: &Id| {
                        let g = segs(self, *c);
                        images.iter().all(|m| g.iter().any(|g| g.nearest(m[k]).1.distance(m[k]) < 1e-3))
                    };
                    let kind = |c: &Id| std::mem::discriminant(self.form(*c)) == std::mem::discriminant(self.form(*id));
                    out.extend(self.curves.iter().map(|c| c.0).filter(|c| !is_built_in(*c) && kind(c) && on(c)));
                }
            }
        }
        let mut seen = Vec::new();
        out.retain(|i| !seen.contains(i) && { seen.push(*i); true });
        out
    }

    /// Like `places`, but always in the same order and with repeats.
    fn all_places(&self, p: DVec2) -> Vec<DVec2> {
        let s = &self.symmetry;
        let mut out = vec![p];
        out.extend((1..s.turns).map(|i| self.image(How::Turn(s.center, TAU * i as f64 / s.turns as f64), p)));
        for l in &s.lines {
            let more: Vec<DVec2> = out.iter().map(|p| self.image(How::Mirror(*l), *p)).collect();
            out.extend(more);
        }
        out
    }

    fn marks(&self, curve: Id) -> Option<[DVec2; 3]> {
        let g = segs(self, curve);
        let g = g.first()?;
        Some([0.13, 0.5, 0.81].map(|t| g.point(t)))
    }

    // ---- Freeform ----

    /// Adds a point to a curve: one more to pull on, or a new corner in a line.
    pub fn add_point(&mut self, curve: Id, near: DVec2) -> Result<Id, String> {
        let form = self.form(curve).clone();
        let g = segs(self, curve);
        let at = g.first().ok_or("There is nothing to add a point to.")?.nearest(near).1;
        let leg = |list: &[Id], closed: bool| {
            // The two neighbours whose straight connection passes closest.
            let n = if closed { list.len() } else { list.len() - 1 };
            let gap = |i: &usize| {
                let (a, b) = (self.at(list[*i]), self.at(list[(*i + 1) % list.len()]));
                a.distance(at) + b.distance(at) - a.distance(b)
            };
            (0..n).min_by(|i, j| gap(i).total_cmp(&gap(j))).unwrap_or(0) + 1
        };
        match form {
            Form::Spline { through, closed } => {
                let i = leg(&through, closed);
                let p = self.point(at);
                if let Form::Spline { through, .. } = &mut self.curves.get_mut(curve).unwrap().form {
                    through.insert(i, p);
                }
                Ok(p)
            }
            Form::Control { points, closed } => {
                let i = leg(&points, closed);
                let p = self.point(at);
                if let Form::Control { points, .. } = &mut self.curves.get_mut(curve).unwrap().form {
                    points.insert(i, p);
                }
                Ok(p)
            }
            Form::Line { a, b } if !is_built_in(curve) => {
                let p = self.point(at);
                self.curves.get_mut(curve).unwrap().form = Form::Line { a, b: p };
                let rest = self.line(p, b);
                self.curves.get_mut(rest).unwrap().construction = self.curves.get(curve).unwrap().construction;
                // Level or upright rules about the whole line would keep it straight.
                self.rules.0.retain(|(_, r)| !matches!(r.link, Link::Horizontal(p, q) | Link::Vertical(p, q) if (p, q) == (a, b) || (q, p) == (a, b)));
                Ok(p)
            }
            _ => Err("Points can be added to lines and free curves.".into()),
        }
    }

    // ---- Copy and paste ----

    /// Some of the points and curves on their own, with the rules among them.
    pub fn cutting(&self, picked: &[Id], names: &Names) -> Self {
        let names = self.names(names);
        let mut out = self.clone();
        let mut points: Vec<Id> = picked.iter().copied().filter(|p| self.points.get(*p).is_some()).collect();
        out.curves.0.retain(|(id, _)| is_built_in(*id) || picked.contains(id));
        points.extend(out.curves.iter().flat_map(|(_, c)| c.form.points()));
        out.points.0.retain(|(id, _)| is_built_in(*id) || points.contains(id));
        // Corners on the origin become points of their own.
        let fixed: Vec<Id> = out.curves.iter().filter(|c| !is_built_in(c.0)).flat_map(|(_, c)| c.form.points()).filter(|p| is_built_in(*p)).collect();
        for p in fixed {
            if out.curves.iter().any(|(id, c)| !is_built_in(id) && c.form.points().contains(&p)) {
                let new = out.point(out.at(p));
                for (_, c) in out.curves.0.iter_mut().filter(|c| !is_built_in(c.0)) {
                    let list: Vec<Id> = c.form.points().into_iter().map(|q| if q == p { new } else { q }).collect();
                    c.form.set_points(&list);
                }
                out.rules.0.iter_mut().for_each(|(_, r)| r.link = r.link.with_point(p, new));
            }
        }
        out.follows = Table::default();
        let paths: Vec<Id> = out.curves.iter().filter(|(_, c)| matches!(c.form, Form::Cast { .. })).map(|c| c.0).collect();
        paths.into_iter().for_each(|c| out.loosen(c));
        out.symmetry = Symmetry::default();
        out.rules.0.retain(|(_, r)| {
            let own = !r.link.points().iter().chain(&r.link.curves()).any(|i| is_built_in(*i));
            own && !matches!(r.link, Link::Fixed(..) | Link::Held(..)) && r.size.as_ref().is_none_or(|s| !s.driven)
        });
        out.tidy();
        // Sizes that came from elsewhere become plain numbers.
        let kept: Vec<(String, String)> = out.rules.iter().map(|r| (format!("d{}", r.0), "1".into())).collect();
        for (_, r) in &mut out.rules.0 {
            if let Some(size) = &mut r.size
                && evaluate(&size.formula, &kept).is_err()
                && let Ok(v) = evaluate(&size.formula, &names)
            {
                size.formula = format!("{}", (v * 1e6).round() / 1e6);
            }
        }
        out
    }

    /// Adds a cutting, moved by some distance. Returns its curves and lone points.
    pub fn paste(&mut self, cutting: &Self, by: DVec2) -> Vec<Id> {
        let mut new: HashMap<Id, Id> = HashMap::new();
        for (id, p) in cutting.points.iter() {
            new.insert(id, if is_built_in(id) { id } else { self.point(*p + by) });
        }
        let mut out = Vec::new();
        for (id, c) in cutting.curves.iter().filter(|c| !is_built_in(c.0)) {
            let mut form = c.form.clone();
            let list: Vec<Id> = form.points().iter().map(|p| new[p]).collect();
            form.set_points(&list);
            let n = self.curve(form);
            self.curves.get_mut(n).unwrap().construction = c.construction;
            new.insert(id, n);
            out.push(n);
        }
        let renamed: Vec<(Id, Id)> = cutting.rules.iter().map(|r| (r.0, self.rule_number())).collect();
        for ((_, r), (_, id)) in cutting.rules.iter().zip(&renamed) {
            let mut r = r.clone();
            r.link = r.link.mapped(|i| new.get(&i).copied().unwrap_or(i));
            if let Some(size) = &mut r.size {
                // In two rounds, so that no new name is taken for an old one.
                for (old, _) in &renamed {
                    size.formula = rename(&size.formula, &format!("d{old}"), &format!("paste_{old}"));
                }
                for (old, id) in &renamed {
                    size.formula = rename(&size.formula, &format!("paste_{old}"), &format!("d{id}"));
                }
            }
            self.rules.0.push((*id, r));
        }
        out.extend(cutting.points.iter().filter(|p| !is_built_in(p.0) && cutting.uses(p.0) == 0).map(|p| new[&p.0]));
        out
    }
}

/// Whether two forms draw the same curve.
fn same(a: &Form, b: &Form) -> bool {
    let turned = |p: &[Id], q: &[Id], closed: bool| {
        let n = p.len();
        n == q.len()
            && if closed {
                (0..n).any(|k| (0..n).all(|i| p[i] == q[(i + k) % n]) || (0..n).all(|i| p[i] == q[(k + n - i) % n]))
            } else {
                p == q || p.iter().eq(q.iter().rev())
            }
    };
    match (a, b) {
        (Form::Line { a, b }, Form::Line { a: p, b: q }) => (a, b) == (p, q) || (a, b) == (q, p),
        (Form::Circle { center, radius }, Form::Circle { center: m, radius: r }) => center == m && (radius - r).abs() < SAME,
        (Form::Spline { through: p, closed }, Form::Spline { through: q, closed: c }) => closed == c && turned(p, q, *closed),
        (Form::Control { points: p, closed }, Form::Control { points: q, closed: c }) => closed == c && turned(p, q, *closed),
        _ => a == b,
    }
}
