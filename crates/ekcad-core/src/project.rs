//! Edges of bodies brought straight onto the plane of a sketch, from any
//! height and angle. They stay what they are where that is possible: lines,
//! circles and arcs. A tilted circle becomes an ellipse.

use crate::design::BodyId;
use crate::follow::{End, Follow, Key, tidy};
use crate::geom::{EdgeRef, Part, Placement, Rim};
use crate::outline::fit;
use crate::sketch::{Form, Id, Link, Sketch, is_built_in};
use glam::{DVec2, DVec3, Vec3};
use std::collections::{HashMap, HashSet};
use std::f64::consts::TAU;

/// What an edge looks like on the plane.
#[derive(Clone, Debug, PartialEq)]
pub enum Cast {
    /// A straight edge seen end on.
    Dot(DVec2),
    Line { a: DVec2, b: DVec2, /** Between its outermost places, and not from start to finish. */ widest: bool },
    Circle { center: DVec2, radius: f64 },
    /// Counterclockwise. `turned` says that the edge runs the other way.
    Arc { center: DVec2, a: DVec2, b: DVec2, turned: bool },
    /// Closed if it ends where it starts.
    Path(Vec<DVec2>),
}

/// Ellipses are drawn with this many points for a full turn.
const ROUND: f64 = 96.0;
/// Closer than this counts as the same place.
const SAME: f64 = 1e-3;

/// How high the centre of an arc is above the line between its ends.
fn height(a: DVec2, b: DVec2, center: DVec2) -> f64 {
    (b - a).perp_dot(center - a) / a.distance(b)
}

/// Between the outermost of some places, if they are in one line.
fn widest(all: &[DVec2]) -> Option<Cast> {
    let far = |p: DVec2| all.iter().copied().max_by(|a, b| a.distance(p).total_cmp(&b.distance(p)));
    let a = far(*all.first()?)?;
    let b = far(a)?;
    if a.distance(b) < SAME {
        return Some(Cast::Dot(tidy(((a + b) / 2.0).extend(0.0))));
    }
    let way = (b - a).normalize();
    if !all.iter().all(|p| way.perp_dot(*p - a).abs() < SAME) {
        return None;
    }
    let (a, b) = (tidy(a.extend(0.0)), tidy(b.extend(0.0)));
    // Always in the same order, whichever end was found first.
    let (a, b) = if (a.x, a.y) < (b.x, b.y) { (a, b) } else { (b, a) };
    Some(Cast::Line { a, b, widest: true })
}

/// The circle that all places are on: its middle, axis and radius.
fn ring(p: &[DVec3], closed: bool) -> Option<(DVec3, DVec3, f64)> {
    let n = if closed { p.len() - 1 } else { p.len() };
    if n < 3 {
        return None;
    }
    let (a, q, r) = if closed { (p[0], p[n / 3], p[2 * n / 3]) } else { (p[0], p[n / 2], p[n - 1]) };
    let (u, v) = (q - a, r - a);
    let up = u.cross(v);
    let axis = up.try_normalize()?;
    let center = a + (up.cross(u) * v.length_squared() + v.cross(up) * u.length_squared()) / (2.0 * up.length_squared());
    let radius = center.distance(a);
    // Drawn edges are rounded to about seven digits.
    let size = p.iter().map(|p| p.abs().max_element()).fold(0.0, f64::max);
    let slack = SAME + size * 2e-6;
    let on = |q: &DVec3| (q.distance(center) - radius).abs() < slack && (*q - center).dot(axis).abs() < slack;
    p.iter().all(on).then_some((center, axis, radius))
}

/// Brings an edge onto the plane that `to` leads to.
pub fn cast(points: &[Vec3], to: &Placement) -> Option<Cast> {
    onto(points.iter().map(|p| to.point(p.as_dvec3())).collect(), to, 1e4)
}

/// The same for exact points, which are not rounded.
pub fn cast_exact(points: &[DVec3], to: &Placement) -> Option<Cast> {
    onto(points.iter().map(|p| to.point(*p)).collect(), to, 1e10)
}

/// `steps` is how many places a millimetre has.
fn onto(p: Vec<DVec3>, to: &Placement, steps: f64) -> Option<Cast> {
    let near = |v: f64| (v * steps).round() / steps;
    let tidy = |p: DVec3| DVec2::new(near(p.x), near(p.y));
    let (first, last) = (*p.first()?, *p.last()?);
    if p.len() < 2 {
        return None;
    }
    let closed = p.len() > 3 && first.distance(last) < 1e-5 * to.scale.max(1.0);
    if let Some(d) = (last - first).try_normalize().filter(|_| !closed)
        && p.iter().all(|q| (*q - first).reject_from(d).length() < SAME)
    {
        let (a, b) = (tidy(first), tidy(last));
        return Some(if a.distance(b) < SAME { Cast::Dot(a) } else { Cast::Line { a, b, widest: false } });
    }
    if let Some((center, axis, radius)) = ring(&p, closed) {
        let x = (first - center).normalize();
        let y = axis.cross(x);
        // From the start around to the end, the way the edge goes.
        let sweep = if closed {
            TAU
        } else {
            let turn = |q: DVec3| (q - center).dot(y).atan2((q - center).dot(x)).rem_euclid(TAU);
            turn(last)
        };
        let flat = (1.0 - axis.z * axis.z).max(0.0).sqrt() * radius < 5.0 * SAME;
        if flat && closed {
            return Some(Cast::Circle { center: tidy(center), radius: near(radius) });
        }
        if flat {
            let (a, b, turned) = if axis.z > 0.0 { (first, last, false) } else { (last, first, true) };
            return Some(Cast::Arc { center: center.truncate(), a: tidy(a), b: tidy(b), turned });
        }
        let steps = ((sweep / TAU * ROUND).ceil() as usize).max(12);
        let at = |t: f64| (center + (x * t.cos() + y * t.sin()) * radius).truncate();
        if axis.z.abs() * radius < SAME {
            // Seen from its side. The outermost places may be between two steps.
            let way = DVec3::Z.cross(axis).normalize();
            let top = way.dot(y).atan2(way.dot(x)).rem_euclid(TAU);
            let tops = [top, (top + TAU / 2.0).rem_euclid(TAU)].into_iter().filter(|t| *t <= sweep);
            let all: Vec<DVec2> = tops.chain([0.0, sweep]).map(at).collect();
            return widest(&all);
        }
        let mut path: Vec<DVec2> = (0..=steps).map(|i| at(sweep * i as f64 / steps as f64)).collect();
        path[0] = tidy(first);
        path[steps] = if closed { path[0] } else { tidy(last) };
        return Some(Cast::Path(path));
    }
    let mut path: Vec<DVec2> = p.iter().map(|p| p.truncate()).collect();
    if let Some(line) = widest(&path) {
        return Some(line);
    }
    let n = path.len();
    path[0] = tidy(first);
    path[n - 1] = if closed { path[0] } else { tidy(last) };
    path.dedup_by(|a, b| a.distance(*b) < 1e-6);
    (path.len() > 2).then_some(Cast::Path(path))
}

/// Where something that follows an edge has to be now.
#[derive(Clone, Debug, PartialEq)]
pub enum Now {
    At(DVec2),
    Size(f64),
    Path(Vec<DVec2>),
}

impl Cast {
    /// `back` says that the edge was found again the other way around.
    pub(crate) fn now(&self, end: End, back: bool) -> Option<Now> {
        Some(match (self, end) {
            (Self::Circle { center, .. }, End::Hub) => Now::At(*center),
            (Self::Circle { radius, .. }, End::Radius) => Now::Size(*radius),
            (Self::Arc { center, a, b, .. }, End::Height) => Now::Size(height(*a, *b, *center)),
            (Self::Line { a, widest: true, .. }, End::Low) => Now::At(*a),
            (Self::Line { b, widest: true, .. }, End::High) => Now::At(*b),
            (Self::Path(l), End::Whole) => Now::Path(if back { l.iter().rev().copied().collect() } else { l.clone() }),
            _ => return None,
        })
    }

    /// For showing it before it is drawn.
    pub fn line(&self) -> Vec<DVec2> {
        let around = |c: DVec2, r: f64, from: f64, sweep: f64| (0..=64).map(|i| c + DVec2::from_angle(from + sweep * i as f64 / 64.0) * r).collect();
        match self {
            Self::Dot(p) => vec![*p],
            Self::Line { a, b, .. } => vec![*a, *b],
            Self::Circle { center, radius } => around(*center, *radius, 0.0, TAU),
            Self::Arc { center, a, b, .. } => {
                let (from, to) = ((*a - *center).to_angle(), (*b - *center).to_angle());
                around(*center, a.distance(*center), from, (to - from).rem_euclid(TAU))
            }
            Self::Path(l) => l.clone(),
        }
    }
}

/// An edge of a body to bring into a sketch.
#[derive(Clone)]
pub struct Source {
    pub body: BodyId,
    pub edge: EdgeRef,
    pub rim: Rim,
}

impl Source {
    fn end(&self, end: End) -> Follow {
        Follow { body: self.body, edge: self.edge.clone(), end }
    }
}

/// Curves that were let go are not exactly where the edge was.
const SPLINE: f64 = 0.02;

impl Sketch {
    /// What is already drawn where an edge would go. What follows a body comes first.
    pub fn drawn_as(&self, c: &Cast) -> Option<Id> {
        let all = self.all_drawn_as(c);
        all.iter().copied().find(|id| self.is_linked(*id)).or(all.first().copied())
    }

    fn all_drawn_as(&self, c: &Cast) -> Vec<Id> {
        let same = |a: DVec2, b: DVec2| a.distance(b) < SAME;
        if let Cast::Dot(p) = c {
            return self.points.iter().filter(|(id, q)| !is_built_in(*id) && same(*p, **q)).map(|p| p.0).collect();
        }
        let is = |f: &Form| match (f, c) {
            (Form::Line { a: p, b: q }, Cast::Line { a, b, .. }) => {
                let (p, q) = (self.at(*p), self.at(*q));
                same(p, *a) && same(q, *b) || same(p, *b) && same(q, *a)
            }
            (Form::Circle { center: m, radius: r }, Cast::Circle { center, radius }) => same(self.at(*m), *center) && (r - radius).abs() < SAME,
            (Form::Arc { center: m, a: p, b: q }, Cast::Arc { center, a, b, .. }) => same(self.at(*m), *center) && same(self.at(*p), *a) && same(self.at(*q), *b),
            (Form::Cast { path, .. }, Cast::Path(l)) => {
                let n = l.len();
                path.len() == n && (path.iter().zip(l).all(|(a, b)| same(*a, *b)) || path.iter().zip(l.iter().rev()).all(|(a, b)| same(*a, *b)))
            }
            // One that was let go.
            (Form::Spline { through, closed }, Cast::Path(l)) => {
                let on = |p: DVec2| l.windows(2).any(|w| p.distance(w[0] + (w[1] - w[0]) * ((p - w[0]).dot(w[1] - w[0]) / (w[1] - w[0]).length_squared().max(1e-18)).clamp(0.0, 1.0)) < SPLINE);
                let (first, last) = (l[0], l[l.len() - 1]);
                let ends = [through[0], through[through.len() - 1]].map(|p| self.at(p));
                let reach = *closed || same(ends[0], first) && same(ends[1], last) || same(ends[0], last) && same(ends[1], first);
                // It also has to go all the way around.
                let round: f64 = l.windows(2).map(|w| w[0].distance(w[1])).sum();
                let near = l.iter().all(|p| through.iter().any(|q| self.at(*q).distance(*p) < round / 4.0));
                *closed == (first == last) && reach && near && through.iter().all(|p| on(self.at(*p)))
            }
            _ => false,
        };
        self.curves.iter().filter(|k| !is_built_in(k.0) && is(&k.1.form)).map(|k| k.0).collect()
    }

    /// The edges of bodies that decide a point or a curve.
    fn edges_of(&self, id: Id) -> Vec<&Follow> {
        let at = |p: Id| {
            let own: Vec<Id> = self.rules.iter().filter(|(_, r)| matches!(r.link, Link::Fixed(q, _) if q == p)).map(|r| r.0).collect();
            self.follows.iter().filter(|f| own.contains(&f.0)).map(|f| f.1).collect::<Vec<_>>()
        };
        match self.curves.get(id).map(|c| &c.form) {
            None => at(id),
            Some(Form::Line { a, b }) => {
                let there: HashSet<Key> = at(*b).iter().map(|f| f.key()).collect();
                at(*a).into_iter().filter(|f| there.contains(&f.key())).collect()
            }
            Some(_) => {
                let held = |rule: Id| matches!(self.rules.get(rule).map(|r| r.link), Some(Link::Held(c, _)) if c == id);
                self.follows.iter().filter(|(f, _)| *f == id || held(*f)).map(|f| f.1).collect()
            }
        }
    }

    /// What was drawn from just this edge, and not from another one that looks the same here.
    fn drawn_from(&self, part: &Part, from: &Source, c: &Cast) -> Option<Id> {
        let of = |f: &&Follow| f.body == from.body && part.rim(&f.edge).is_some_and(|r| r.points == from.rim.points);
        self.all_drawn_as(c).into_iter().find(|id| self.edges_of(*id).iter().any(of))
    }

    /// What a second click on an edge or a face takes out again: nothing if it
    /// was not brought in yet, and an empty list if it has to stay for others.
    pub fn brought(&self, part: &Part, from: &[Source], to: &Placement) -> Option<Vec<Id>> {
        if let [one] = from
            && let Some(c @ Cast::Dot(_)) = cast(&one.rim.points, to)
        {
            return self.drawn_from(part, one, &c).map(|p| if self.uses(p) == 0 { vec![p] } else { vec![] });
        }
        let mut list = vec![];
        for s in from {
            match cast(&s.rim.points, to) {
                None | Some(Cast::Dot(_)) => {}
                Some(c) => list.push((self.drawn_from(part, s, &c)?, s.edge.find(&part.edges).filter(|_| s.edge.on.is_none()))),
            }
        }
        if list.is_empty() {
            return None;
        }
        if from.len() > 1 {
            // An edge between two faces stays if the other face is drawn as well.
            let own: Vec<usize> = list.iter().filter_map(|l| l.1).collect();
            let body = from[0].body;
            let mut known: HashMap<usize, bool> = HashMap::new();
            let mut whole = |g: usize| {
                *known.entry(g).or_insert_with(|| {
                    let sides = part.sides[g].iter().filter(|e| !part.edges[**e as usize].seam);
                    let mut flat = sides.filter_map(|e| Some((*e, cast(&part.edges[*e as usize].points, to).filter(|c| !matches!(c, Cast::Dot(_)))?))).peekable();
                    flat.peek().is_some()
                        && flat.all(|(e, c)| {
                            let s = Source { body, edge: EdgeRef::new(&part.edges, e), rim: part.edges[e as usize].clone() };
                            self.drawn_from(part, &s, &c).is_some()
                        })
                })
            };
            let others: Vec<(usize, &Vec<u32>)> = part.sides.iter().enumerate().filter(|(_, s)| !own.iter().all(|e| s.contains(&(*e as u32)))).collect();
            list.retain(|(_, e)| e.is_none_or(|e| !others.iter().any(|(g, s)| s.contains(&(e as u32)) && whole(*g))));
        }
        Some(list.into_iter().map(|l| l.0).collect())
    }

    /// Shared corners stop listening to edges that no curve shows any more.
    pub(crate) fn forget(&mut self, edges: Vec<Key>) {
        if edges.is_empty() {
            return;
        }
        let shown: HashSet<Key> = self.curves.iter().filter(|c| !is_built_in(c.0)).flat_map(|c| self.edges_of(c.0)).map(|f| f.key()).collect();
        let gone: HashSet<Key> = edges.into_iter().filter(|e| !shown.contains(e)).collect();
        let stays: HashSet<Id> = self.follows.iter().filter(|f| !gone.contains(&f.1.key())).map(|f| f.0).collect();
        self.follows.0.retain(|(id, f)| !stays.contains(id) || !gone.contains(&f.key()));
    }

    pub(crate) fn keys_of(&self, ids: &[Id]) -> Vec<Key> {
        if self.follows.0.is_empty() {
            return vec![];
        }
        ids.iter().filter(|id| !is_built_in(**id)).flat_map(|id| self.edges_of(*id)).map(|f| f.key()).collect()
    }

    /// A point that stays on a place of an edge.
    fn hold(&mut self, part: &Part, from: &Source, end: End, at: DVec2) -> Id {
        // Edges that meet in a corner of the body share the point.
        let corner = |rim: &Rim, end: End| match end {
            End::Start => rim.points.first().copied(),
            End::Finish => rim.points.last().copied(),
            _ => None,
        };
        let own = corner(&from.rim, end);
        let there = self.follows.iter().filter(|(_, f)| own.is_some() && f.body == from.body).find_map(|(rule, f)| {
            let Link::Fixed(p, to) = self.rules.get(rule)?.link else { return None };
            if to.distance(at) > SAME {
                return None;
            }
            let rim = part.rim(&f.edge)?;
            let end = f.end.on(&rim, &f.edge);
            corner(&rim, end)?.distance(own?).lt(&1e-4).then_some(p)
        });
        let p = there.unwrap_or_else(|| self.point(at));
        self.tie(p, at, from.end(end));
        p
    }

    /// Makes the size of a round curve that of the edge.
    fn hold_size(&mut self, curve: Id, value: f64, f: Follow) {
        let old = self.rules.iter().find(|(_, r)| matches!(r.link, Link::Held(c, _) if c == curve)).map(|r| r.0);
        old.into_iter().for_each(|id| self.rules.remove(id));
        let rule = self.rule(Link::Held(curve, value));
        self.follows.0.push((rule, f));
    }

    /// Draws an edge of a body in the sketch, where it stays with the body.
    /// Returns the curve, or the point of an edge that is seen end on.
    pub fn project(&mut self, part: &Part, from: &Source, to: &Placement, helper: bool) -> Option<Id> {
        let c = cast(&from.rim.points, to)?;
        if let Some(there) = self.drawn_as(&c) {
            if let Some(k) = self.curves.get_mut(there) {
                k.construction &= helper;
            }
            if !self.is_linked(there) {
                self.link(there, from, &c);
            }
            return Some(there);
        }
        let new = match c {
            Cast::Dot(at) => return Some(self.hold(part, from, End::Start, at)),
            Cast::Line { a, b, widest } => {
                let ends = if widest { [End::Low, End::High] } else { [End::Start, End::Finish] };
                let (a, b) = (self.hold(part, from, ends[0], a), self.hold(part, from, ends[1], b));
                self.line(a, b)
            }
            Cast::Circle { center, radius } => {
                let center = self.hold(part, from, End::Hub, center);
                let id = self.curve(Form::Circle { center, radius });
                self.hold_size(id, radius, from.end(End::Radius));
                id
            }
            Cast::Arc { center, a, b, turned } => {
                let ends = if turned { [End::Finish, End::Start] } else { [End::Start, End::Finish] };
                let (p, q) = (self.hold(part, from, ends[0], a), self.hold(part, from, ends[1], b));
                let up = height(a, b, center);
                let center = self.point(over(a, b, up));
                let id = self.curve(Form::Arc { center, a: p, b: q });
                self.hold_size(id, up, from.end(End::Height));
                id
            }
            Cast::Path(path) => {
                let n = path.len();
                let ends = if path[0] == path[n - 1] {
                    vec![]
                } else {
                    vec![self.hold(part, from, End::Start, path[0]), self.hold(part, from, End::Finish, path[n - 1])]
                };
                let id = self.curve(Form::Cast { ends, path });
                self.follows.0.push((id, from.end(End::Whole)));
                id
            }
        };
        self.curves.get_mut(new).unwrap().construction = helper;
        Some(new)
    }

    /// Lets something that is already drawn there follow the edge from now on.
    fn link(&mut self, id: Id, from: &Source, c: &Cast) {
        let form = self.curves.get(id).map(|c| c.form.clone());
        if form.iter().flat_map(|f| f.points()).any(is_built_in) {
            return;
        }
        let near = |s: &Self, p: Id, at: DVec2| s.at(p).distance(at) < SAME;
        match (form, c) {
            (None, Cast::Dot(at)) => self.tie(id, *at, from.end(End::Start)),
            (Some(Form::Line { a: p, b: q }), Cast::Line { a, b, widest }) => {
                let ends = if *widest { [End::Low, End::High] } else { [End::Start, End::Finish] };
                let (p, q) = if near(self, p, *a) { (p, q) } else { (q, p) };
                self.tie(p, *a, from.end(ends[0]));
                self.tie(q, *b, from.end(ends[1]));
            }
            (Some(Form::Circle { center: p, .. }), Cast::Circle { center, radius }) => {
                self.tie(p, *center, from.end(End::Hub));
                self.hold_size(id, *radius, from.end(End::Radius));
            }
            (Some(Form::Arc { a: p, b: q, .. }), Cast::Arc { center, a, b, turned }) => {
                let ends = if *turned { [End::Finish, End::Start] } else { [End::Start, End::Finish] };
                self.tie(p, *a, from.end(ends[0]));
                self.tie(q, *b, from.end(ends[1]));
                self.hold_size(id, height(*a, *b, *center), from.end(End::Height));
            }
            (Some(Form::Cast { .. } | Form::Spline { .. }), Cast::Path(path)) => {
                let list = self.form(id).points();
                let ends = if path[0] == path[path.len() - 1] {
                    vec![]
                } else {
                    let (p, q) = (list[0], list[list.len() - 1]);
                    let (p, q) = if near(self, p, path[0]) { (p, q) } else { (q, p) };
                    self.tie(p, path[0], from.end(End::Start));
                    self.tie(q, path[path.len() - 1], from.end(End::Finish));
                    vec![p, q]
                };
                self.curves.get_mut(id).unwrap().form = Form::Cast { ends, path: path.clone() };
                self.follows.0.push((id, from.end(End::Whole)));
                let spare: Vec<Id> = list.into_iter().filter(|p| self.uses(*p) == 0).collect();
                self.delete(&spare);
            }
            _ => {}
        }
    }

    /// Whether a curve stays with an edge of a body.
    pub fn is_linked(&self, curve: Id) -> bool {
        let pinned = |p: Id| self.rules.iter().any(|(id, r)| matches!(r.link, Link::Fixed(q, _) if q == p) && self.is_following(id));
        match self.curves.get(curve).map(|c| &c.form) {
            Some(Form::Line { a, b }) => pinned(*a) && pinned(*b),
            Some(_) => self.follows.get(curve).is_some() || self.rules.iter().any(|(id, r)| matches!(r.link, Link::Held(c, _) if c == curve) && self.is_following(id)),
            None => pinned(curve),
        }
    }

    /// Lets go of the body. Things keep their shape, and can be changed then.
    pub fn unlink(&mut self, ids: &[Id]) {
        let own: Vec<Id> = ids.iter().copied().filter(|i| !is_built_in(*i) && self.is_linked(*i)).collect();
        let edges = self.keys_of(&own);
        let others: Vec<Id> = self.curves.iter().map(|c| c.0).filter(|c| !own.contains(c) && self.is_linked(*c)).flat_map(|c| self.form(c).points()).collect();
        let mut free: Vec<Id> = own.iter().filter(|i| self.points.get(**i).is_some()).copied().collect();
        free.extend(own.iter().filter_map(|c| self.curves.get(*c)).flat_map(|c| c.form.points()));
        // A corner stays with the body as long as something else there does.
        free.retain(|p| !others.contains(p));
        let gone: Vec<Id> = self
            .rules
            .iter()
            .filter(|(id, r)| self.is_following(*id) && matches!(r.link, Link::Fixed(p, _) if free.contains(&p)) || matches!(r.link, Link::Held(c, _) if own.contains(&c)))
            .map(|r| r.0)
            .collect();
        self.rules.0.retain(|r| !gone.contains(&r.0));
        self.follows.0.retain(|f| !gone.contains(&f.0) && !own.contains(&f.0));
        // Whole curves only, as a corner may still be needed by a side that was let go.
        let left: HashSet<Id> = self.follows.iter().filter(|f| !edges.contains(&f.1.key())).map(|f| f.0).collect();
        self.follows.0.retain(|(id, f)| !left.contains(id) || !edges.contains(&f.key()));
        own.into_iter().for_each(|c| self.loosen(c));
    }

    /// Lets go of a body that is about to be deleted.
    pub fn leave(&mut self, body: impl Fn(BodyId) -> bool) {
        let (gone, stay): (Vec<_>, Vec<_>) = std::mem::take(&mut self.follows.0).into_iter().partition(|f| body(f.1.body));
        self.follows.0 = stay;
        let free: HashSet<Id> = gone.iter().map(|f| f.0).filter(|id| !self.is_following(*id)).collect();
        self.rules.0.retain(|r| !free.contains(&r.0));
        free.into_iter().for_each(|c| self.loosen(c));
    }

    /// Makes a projected path a curve through points of its own.
    pub(crate) fn loosen(&mut self, curve: Id) {
        let Some(Form::Cast { ends, path }) = self.curves.get(curve).map(|c| c.form.clone()) else { return };
        let closed = ends.is_empty();
        let points = fit(if closed { &path[1..] } else { &path }, 0.005, closed);
        let last = points.len() - 1;
        let through = points
            .into_iter()
            .enumerate()
            .map(|(i, p)| match i {
                0 if !closed => ends[0],
                i if i == last && !closed => ends[1],
                _ => self.point(p),
            })
            .collect();
        self.curves.get_mut(curve).unwrap().form = Form::Spline { through, closed };
    }
}

/// The centre of an arc that is this high above the line between its ends.
pub(crate) fn over(a: DVec2, b: DVec2, up: f64) -> DVec2 {
    (a + b) / 2.0 + (b - a).perp().normalize_or_zero() * up
}
