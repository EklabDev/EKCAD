//! Flat drawings: points, curves between them, and the rules that hold them in
//! place. Turning a drawing into areas happens in `outline`.

use crate::follow::Follow;
use crate::formula::{Names, evaluate};
use glam::DVec2;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub type Id = u32;

/// A short list that is looked up by number. Numbers are never reused.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Table<T>(pub Vec<(Id, T)>);

impl<T> Default for Table<T> {
    fn default() -> Self {
        Self(vec![])
    }
}
impl<T> Table<T> {
    pub fn get(&self, id: Id) -> Option<&T> {
        self.0.iter().find(|e| e.0 == id).map(|e| &e.1)
    }
    pub fn get_mut(&mut self, id: Id) -> Option<&mut T> {
        self.0.iter_mut().find(|e| e.0 == id).map(|e| &mut e.1)
    }
    pub fn remove(&mut self, id: Id) {
        self.0.retain(|e| e.0 != id);
    }
    pub fn iter(&self) -> impl Iterator<Item = (Id, &T)> {
        self.0.iter().map(|e| (e.0, &e.1))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Form {
    Line { a: Id, b: Id },
    Circle { center: Id, radius: f64 },
    /// Counterclockwise from `a` to `b`.
    Arc { center: Id, a: Id, b: Id },
    /// A smooth curve through its points.
    Spline { through: Vec<Id>, closed: bool },
    /// A smooth curve drawn toward its points. Only open ends are on it.
    Control { points: Vec<Id>, closed: bool },
    /// Letters centred on a point. The size is the height of a capital.
    Text { at: Id, text: String, font: String, size: f64 },
    /// An edge of a body that is neither straight nor round here. Its ends are
    /// points, and without them it is closed.
    Cast { ends: Vec<Id>, path: Vec<DVec2> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    pub form: Form,
    /// Only helps to place other things, and never bounds an area.
    pub construction: bool,
}

/// What a rule says. Numbers are points (p) or curves (c), in the order shown.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "of", rename_all = "camelCase")]
pub enum Link {
    /// p, p
    Coincident(Id, Id),
    /// p, c
    On(Id, Id),
    /// p, p
    Horizontal(Id, Id),
    /// p, p
    Vertical(Id, Id),
    /// Two lines.
    Parallel(Id, Id),
    /// Two lines.
    Perpendicular(Id, Id),
    /// Two curves, at least one of them round.
    Tangent(Id, Id),
    /// Two lines, or two round curves.
    Equal(Id, Id),
    /// Two round curves.
    Concentric(Id, Id),
    /// p, p, and the line between them.
    Symmetric(Id, Id, Id),
    /// p in the middle of a line.
    Midpoint(Id, Id),
    /// p stays where it is.
    Fixed(Id, DVec2),
    /// The radius of a circle, or how high the centre of an arc is above the
    /// line between its ends.
    Held(Id, f64),
    /// The second p is the first turned around the third, by an angle.
    Turned(Id, Id, Id, f64),
    /// The second p is this far from the first.
    Shifted(Id, Id, DVec2),

    // The rest are dimensions.
    /// p, p
    Distance(Id, Id),
    /// p, p, measured along x.
    Across(Id, Id),
    /// p, p, measured along y.
    Up(Id, Id),
    /// p and a line.
    ToLine(Id, Id),
    /// Two lines. `true` measures from the far end of the second one.
    Angle(Id, Id, bool),
    Radius(Id),
    Diameter(Id),
    /// Two parallel lines, or two round curves around the same centre.
    Gap(Id, Id),
}

impl Link {
    pub fn points(&self) -> Vec<Id> {
        use Link::*;
        match *self {
            Coincident(p, q) | Horizontal(p, q) | Vertical(p, q) | Symmetric(p, q, _) | Distance(p, q) | Across(p, q) | Up(p, q) => {
                vec![p, q]
            }
            Shifted(p, q, _) => vec![p, q],
            Turned(p, q, m, _) => vec![p, q, m],
            On(p, _) | Midpoint(p, _) | Fixed(p, _) | ToLine(p, _) => vec![p],
            _ => vec![],
        }
    }
    pub fn curves(&self) -> Vec<Id> {
        use Link::*;
        match *self {
            Parallel(c, d) | Perpendicular(c, d) | Tangent(c, d) | Equal(c, d) | Concentric(c, d) | Angle(c, d, _) | Gap(c, d) => {
                vec![c, d]
            }
            On(_, c) | Symmetric(_, _, c) | Midpoint(_, c) | ToLine(_, c) | Radius(c) | Diameter(c) | Held(c, _) => vec![c],
            _ => vec![],
        }
    }
    /// The same rule about other points and curves.
    pub(crate) fn mapped(self, m: impl Fn(Id) -> Id) -> Self {
        use Link::*;
        match self {
            Coincident(p, q) => Coincident(m(p), m(q)),
            On(p, c) => On(m(p), m(c)),
            Horizontal(p, q) => Horizontal(m(p), m(q)),
            Vertical(p, q) => Vertical(m(p), m(q)),
            Parallel(c, d) => Parallel(m(c), m(d)),
            Perpendicular(c, d) => Perpendicular(m(c), m(d)),
            Tangent(c, d) => Tangent(m(c), m(d)),
            Equal(c, d) => Equal(m(c), m(d)),
            Concentric(c, d) => Concentric(m(c), m(d)),
            Symmetric(p, q, l) => Symmetric(m(p), m(q), m(l)),
            Midpoint(p, c) => Midpoint(m(p), m(c)),
            Fixed(p, at) => Fixed(m(p), at),
            Held(c, v) => Held(m(c), v),
            Turned(p, q, o, by) => Turned(m(p), m(q), m(o), by),
            Shifted(p, q, by) => Shifted(m(p), m(q), by),
            Distance(p, q) => Distance(m(p), m(q)),
            Across(p, q) => Across(m(p), m(q)),
            Up(p, q) => Up(m(p), m(q)),
            ToLine(p, c) => ToLine(m(p), m(c)),
            Angle(c, d, flip) => Angle(m(c), m(d), flip),
            Radius(c) => Radius(m(c)),
            Diameter(c) => Diameter(m(c)),
            Gap(c, d) => Gap(m(c), m(d)),
        }
    }
    /// The same rule with one point swapped for another.
    pub(crate) fn with_point(self, old: Id, new: Id) -> Self {
        use Link::*;
        let s = |p: Id| if p == old { new } else { p };
        match self {
            Coincident(p, q) => Coincident(s(p), s(q)),
            Horizontal(p, q) => Horizontal(s(p), s(q)),
            Vertical(p, q) => Vertical(s(p), s(q)),
            Symmetric(p, q, l) => Symmetric(s(p), s(q), l),
            Distance(p, q) => Distance(s(p), s(q)),
            Shifted(p, q, by) => Shifted(s(p), s(q), by),
            Turned(p, q, m, by) => Turned(s(p), s(q), s(m), by),
            Across(p, q) => Across(s(p), s(q)),
            Up(p, q) => Up(s(p), s(q)),
            On(p, c) => On(s(p), c),
            Midpoint(p, c) => Midpoint(s(p), c),
            Fixed(p, at) => Fixed(s(p), at),
            ToLine(p, c) => ToLine(s(p), c),
            other => other,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub link: Link,
    /// Present for dimensions only.
    pub size: Option<Size>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub formula: String,
    /// Only shows what the size is, because other rules already decide it.
    pub driven: bool,
    /// Follows another dimension, so it is not shown.
    pub hidden: bool,
    /// Where its label is, measured from the middle of what it measures.
    pub label: DVec2,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sketch {
    pub(crate) next: Id,
    pub points: Table<DVec2>,
    pub curves: Table<Curve>,
    pub rules: Table<Rule>,
    /// What holds things to a body, by the number of a `Fixed` or `Held` rule,
    /// or of a projected path.
    #[serde(default)]
    pub follows: Table<Follow>,
    /// Whatever is drawn is repeated like this.
    #[serde(default)]
    pub symmetry: Symmetry,
    /// A photo or drawing to draw over. The file is kept with the step.
    #[serde(default)]
    pub picture: Option<Picture>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    /// Its middle.
    pub at: DVec2,
    pub width: f64,
    /// Height divided by width.
    pub ratio: f64,
    /// From 0 to 1.
    pub opacity: f64,
    /// Which file it is.
    pub stamp: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Symmetry {
    /// Lines to mirror across.
    pub lines: Vec<Id>,
    /// How many times it fits into a full turn. 1 means it is not turned.
    pub turns: u32,
    /// The point to turn around.
    pub center: Id,
}
impl Default for Symmetry {
    fn default() -> Self {
        Self { lines: vec![], turns: 1, center: ORIGIN }
    }
}
impl Symmetry {
    pub fn is_on(&self) -> bool {
        self.turns > 1 || !self.lines.is_empty()
    }
}

pub const ORIGIN: Id = 1;
const X_END: Id = 2;
const Y_END: Id = 3;
pub const X_AXIS: Id = 4;
pub const Y_AXIS: Id = 5;
const FIRST: Id = 10;
/// Points closer together than this count as one.
pub const TOUCH: f64 = 1e-5;

/// Things made by the drawing itself, which cannot be moved or deleted.
pub fn is_built_in(id: Id) -> bool {
    id < FIRST
}

impl Default for Sketch {
    fn default() -> Self {
        let axis = |b| Curve { form: Form::Line { a: ORIGIN, b }, construction: true };
        Self {
            next: FIRST,
            points: Table(vec![(ORIGIN, DVec2::ZERO), (X_END, DVec2::X), (Y_END, DVec2::Y)]),
            curves: Table(vec![(X_AXIS, axis(X_END)), (Y_AXIS, axis(Y_END))]),
            rules: Table::default(),
            follows: Table::default(),
            symmetry: Symmetry::default(),
            picture: None,
        }
    }
}

impl Form {
    pub fn points(&self) -> Vec<Id> {
        match self {
            Form::Line { a, b } => vec![*a, *b],
            Form::Circle { center, .. } => vec![*center],
            Form::Arc { center, a, b } => vec![*center, *a, *b],
            Form::Spline { through: list, .. } | Form::Control { points: list, .. } => list.clone(),
            Form::Text { at, .. } => vec![*at],
            Form::Cast { ends, .. } => ends.clone(),
        }
    }
    fn swap(&mut self, old: Id, new: Id) {
        let list: Vec<&mut Id> = match self {
            Form::Line { a, b } => vec![a, b],
            Form::Circle { center, .. } => vec![center],
            Form::Arc { center, a, b } => vec![center, a, b],
            Form::Spline { through: list, .. } | Form::Control { points: list, .. } => list.iter_mut().collect(),
            Form::Text { at, .. } => vec![at],
            Form::Cast { ends, .. } => ends.iter_mut().collect(),
        };
        list.into_iter().filter(|p| **p == old).for_each(|p| *p = new);
    }
    /// Gives the form other points, in the order of `points`.
    pub(crate) fn set_points(&mut self, new: &[Id]) {
        match self {
            Form::Line { a, b } => (*a, *b) = (new[0], new[1]),
            Form::Circle { center, .. } => *center = new[0],
            Form::Arc { center, a, b } => (*center, *a, *b) = (new[0], new[1], new[2]),
            Form::Spline { through: list, .. } | Form::Control { points: list, .. } => *list = new.to_vec(),
            Form::Text { at, .. } => *at = new[0],
            Form::Cast { ends, .. } => *ends = new.to_vec(),
        }
    }
    pub fn is_line(&self) -> bool {
        matches!(self, Form::Line { .. })
    }
    pub fn is_round(&self) -> bool {
        matches!(self, Form::Circle { .. } | Form::Arc { .. })
    }
}

impl Sketch {
    pub(crate) fn rule_number(&mut self) -> Id {
        self.number()
    }
    fn number(&mut self) -> Id {
        self.next += 1;
        self.next - 1
    }
    /// Panics on unknown points, which would be a programming error.
    pub fn at(&self, p: Id) -> DVec2 {
        *self.points.get(p).expect("points are removed together with what uses them")
    }
    pub fn form(&self, c: Id) -> &Form {
        &self.curves.get(c).expect("curves are removed together with what uses them").form
    }
    pub fn point(&mut self, at: DVec2) -> Id {
        let id = self.number();
        self.points.0.push((id, at));
        id
    }
    pub fn curve(&mut self, form: Form) -> Id {
        let id = self.number();
        self.curves.0.push((id, Curve { form, construction: false }));
        id
    }
    pub fn line(&mut self, a: Id, b: Id) -> Id {
        self.curve(Form::Line { a, b })
    }
    pub fn rule(&mut self, link: Link) -> Id {
        let id = self.number();
        self.rules.0.push((id, Rule { link, size: None }));
        id
    }
    pub fn dimension(&mut self, link: Link, formula: impl Into<String>, label: DVec2) -> Id {
        let id = self.number();
        let size = Size { formula: formula.into(), driven: false, hidden: false, label };
        self.rules.0.push((id, Rule { link, size: Some(size) }));
        id
    }
    pub fn is_empty(&self) -> bool {
        self.picture.is_none() && self.curves.0.iter().all(|c| is_built_in(c.0)) && self.points.0.iter().all(|p| is_built_in(p.0))
    }

    /// The start and end of a line, or the ends of an arc.
    pub fn ends(&self, c: Id) -> Option<(Id, Id)> {
        match self.form(c) {
            Form::Line { a, b } | Form::Arc { a, b, .. } => Some((*a, *b)),
            Form::Spline { through: list, closed: false } | Form::Control { points: list, closed: false } => {
                Some((list[0], *list.last()?))
            }
            Form::Cast { ends, .. } if ends.len() == 2 => Some((ends[0], ends[1])),
            _ => None,
        }
    }
    pub fn round(&self, c: Id) -> Option<(DVec2, f64)> {
        match self.form(c) {
            Form::Circle { center, radius } => Some((self.at(*center), *radius)),
            Form::Arc { center, a, .. } => Some((self.at(*center), self.at(*center).distance(self.at(*a)))),
            _ => None,
        }
    }
    pub fn center(&self, c: Id) -> Option<Id> {
        match self.form(c) {
            Form::Circle { center, .. } | Form::Arc { center, .. } => Some(*center),
            _ => None,
        }
    }
    pub fn uses(&self, p: Id) -> usize {
        self.curves.iter().filter(|(_, c)| c.form.points().contains(&p)).count()
    }
    /// Whether two points are kept together by a rule or are the same.
    pub fn joined(&self, p: Id, q: Id) -> bool {
        p == q || self.rules.iter().any(|(_, r)| r.link == Link::Coincident(p, q) || r.link == Link::Coincident(q, p))
    }
    /// The ends at which two curves meet, one for each.
    pub fn shared_end(&self, c: Id, d: Id) -> Option<(Id, Id)> {
        let (c, d) = (self.ends(c)?, self.ends(d)?);
        [(c.0, d.0), (c.0, d.1), (c.1, d.0), (c.1, d.1)].into_iter().find(|(p, q)| self.joined(*p, *q))
    }

    // ---- Changing ----

    /// Deletes points, curves and rules, and whatever cannot exist without them.
    pub fn delete(&mut self, ids: &[Id]) {
        let gone = |id: Id| ids.contains(&id) && !is_built_in(id);
        let edges = self.keys_of(ids);
        let mut loose: Vec<Id> = Vec::new();
        self.curves.0.retain_mut(|(id, c)| {
            let mut out = gone(*id);
            if let Form::Spline { through, closed } | Form::Control { points: through, closed } = &mut c.form {
                // A spline can lose a point and go on.
                through.retain(|p| !gone(*p));
                out |= through.len() < if *closed { 3 } else { 2 };
            } else {
                out |= c.form.points().into_iter().any(gone);
            }
            if out {
                loose.extend(c.form.points());
            }
            !out
        });
        self.points.0.retain(|p| !gone(p.0));
        loose.retain(|p| !is_built_in(*p) && self.uses(*p) == 0);
        self.points.0.retain(|p| !loose.contains(&p.0));
        self.rules.0.retain(|(id, _)| !gone(*id));
        self.tidy();
        self.forget(edges);
    }

    /// Drops rules about things that no longer exist, or that say nothing.
    pub fn tidy(&mut self) {
        let points: Vec<Id> = self.points.iter().map(|p| p.0).collect();
        let curves: Vec<Id> = self.curves.iter().map(|c| c.0).collect();
        let ends: Vec<(Id, Id)> =
            self.curves.iter().filter_map(|(c, _)| self.ends(c).map(|e| [(c, e.0), (c, e.1)])).flatten().collect();
        self.rules.0.retain(|(_, r)| {
            let (p, c) = (r.link.points(), r.link.curves());
            let twice = |l: &[Id]| l.len() > 1 && l[0] == l[1];
            // A curve always passes through its own ends.
            let own = matches!(r.link, Link::On(p, c) if ends.contains(&(c, p)));
            !own && p.iter().all(|p| points.contains(p)) && c.iter().all(|c| curves.contains(c)) && !twice(&p) && !twice(&c)
        });
        self.follows.0.retain(|f| self.rules.0.iter().any(|r| r.0 == f.0) || curves.contains(&f.0));
        self.symmetry.lines.retain(|l| curves.contains(l));
        if !points.contains(&self.symmetry.center) {
            self.symmetry.center = ORIGIN;
        }
    }

    /// Makes one point of two. `keep` survives.
    pub fn merge(&mut self, keep: Id, lose: Id) {
        if keep == lose || is_built_in(lose) {
            return;
        }
        for (_, c) in &mut self.curves.0 {
            c.form.swap(lose, keep);
        }
        for (_, r) in &mut self.rules.0 {
            r.link = r.link.with_point(lose, keep);
        }
        self.points.remove(lose);
        if self.symmetry.center == lose {
            self.symmetry.center = keep;
        }
        // Lines without length have nothing left to show.
        let flat: Vec<Id> = self
            .curves
            .iter()
            .filter(|(_, c)| matches!(c.form, Form::Line { a, b } | Form::Arc { a, b, .. } if a == b))
            .map(|c| c.0)
            .collect();
        self.delete(&flat);
        self.tidy();
    }

    // ---- Dimensions ----

    /// Every name a formula in this sketch can use.
    pub fn names(&self, parameters: &Names) -> Names {
        let own = self.rules.iter().filter_map(|(id, r)| {
            let s = r.size.as_ref()?;
            Some((format!("d{id}"), if s.driven { format!("{:?}", self.measure(&r.link)) } else { s.formula.clone() }))
        });
        parameters.iter().cloned().chain(own).collect()
    }

    /// The wanted value of every dimension that decides something.
    pub fn values(&self, parameters: &Names) -> Result<HashMap<Id, f64>, String> {
        let names = self.names(parameters);
        let mut out = HashMap::new();
        for (id, r) in self.rules.iter() {
            if let Some(s) = r.size.as_ref().filter(|s| !s.driven) {
                let v = evaluate(&s.formula, &names)?;
                let positive = matches!(r.link, Link::Radius(_) | Link::Diameter(_) | Link::Distance(..));
                if v < 0.0 || positive && v < 1e-6 {
                    return Err(format!("The dimension {} must be more than 0.", s.formula));
                }
                out.insert(id, v);
            }
        }
        Ok(out)
    }

    /// The present value of a dimension.
    pub fn measure(&self, link: &Link) -> f64 {
        let line = |c: Id| self.ends(c).map_or((DVec2::ZERO, DVec2::X), |(a, b)| (self.at(a), (self.at(b) - self.at(a)).normalize_or(DVec2::X)));
        match *link {
            Link::Distance(p, q) => self.at(p).distance(self.at(q)),
            Link::Across(p, q) => (self.at(p).x - self.at(q).x).abs(),
            Link::Up(p, q) => (self.at(p).y - self.at(q).y).abs(),
            Link::ToLine(p, l) => {
                let (a, d) = line(l);
                d.perp_dot(self.at(p) - a).abs()
            }
            Link::Angle(l, m, flip) => {
                let (d, e) = (line(l).1, line(m).1 * if flip { -1.0 } else { 1.0 });
                d.perp_dot(e).atan2(d.dot(e)).abs().to_degrees()
            }
            Link::Radius(c) => self.round(c).map_or(0.0, |r| r.1),
            Link::Diameter(c) => self.round(c).map_or(0.0, |r| r.1 * 2.0),
            Link::Gap(c, d) => match (self.round(c), self.round(d)) {
                (Some(a), Some(b)) => (a.1 - b.1).abs(),
                _ => {
                    let ((a, d), (b, _)) = (line(c), line(d));
                    d.perp_dot(b - a).abs()
                }
            },
            _ => 0.0,
        }
    }
}
