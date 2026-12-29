//! Reading drawings from other programs: SVG and DXF. Everything comes out in
//! millimetres with y pointing up.

use crate::font::bezier;
use crate::outline::{Outline, Seg, chain, fit};
use crate::planar::{Loops, bounds, inside, tidy};
use crate::sketch::{Form, Id, Sketch};
use glam::{DAffine2, DVec2};
use std::collections::HashMap;
use std::path::Path;
use usvg::tiny_skia_path::{PathSegment, Path as Trace};

/// One shape, with its colour and the area it paints.
pub struct Item {
    pub color: [u8; 3],
    pub loops: Loops,
}

#[derive(Default)]
pub struct Import {
    /// From back to front.
    pub items: Vec<Item>,
    /// The lines themselves, for sketches.
    pub lines: Vec<Vec<Seg>>,
    /// What was left out.
    pub notes: Vec<String>,
}

/// More points than this make every edit slow.
const MOST_POINTS: usize = 150_000;
/// More curves than this make a sketch slow.
const MOST_CURVES: usize = 1500;

pub fn read(path: &Path) -> Result<Import, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let data = std::fs::read(path).map_err(|e| format!("{name} could not be opened: {e}"))?;
    let kind = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let mut all = match kind.as_str() {
        "svg" | "svgz" => svg(&data),
        "dxf" => dxf(&String::from_utf8_lossy(&data)),
        _ => Err("only SVG and DXF drawings can be read.".into()),
    }
    .map_err(|e| format!("{name} could not be read: {e}"))?;
    if all.lines.is_empty() && all.items.is_empty() {
        return Err(format!("{name} has nothing in it that can be used."));
    }
    // The middle of the drawing goes to the origin.
    let ends: Vec<DVec2> = all.lines.iter().flatten().flat_map(|s| s.flat()).chain(all.items.iter().flat_map(|i| i.loops.iter().flatten().copied())).collect();
    if !ends.iter().all(|p| p.is_finite() && p.abs().max_element() < 1e6) {
        return Err(format!("{name} has positions that are too far out."));
    }
    if let Some([lo, hi]) = bounds(&ends) {
        let by = -(lo + hi) / 2.0;
        all.lines.iter_mut().flatten().for_each(|s| *s = moved(s, by));
        all.items.iter_mut().flat_map(|i| i.loops.iter_mut().flatten()).for_each(|p| *p += by);
    }
    if all.items.iter().flat_map(|i| &i.loops).map(|l| l.len()).sum::<usize>() > MOST_POINTS {
        return Err(format!("{name} has too much detail. Simplify it in a drawing program first."));
    }
    Ok(all)
}

fn moved(s: &Seg, by: DVec2) -> Seg {
    match s {
        Seg::Line { a, b } => Seg::Line { a: *a + by, b: *b + by },
        Seg::Arc { center, radius, from, sweep, a, b } => {
            Seg::Arc { center: *center + by, radius: *radius, from: *from, sweep: *sweep, a: *a + by, b: *b + by }
        }
        Seg::Path(p) => Seg::Path(p.iter().map(|p| *p + by).collect()),
    }
}

// ---- SVG ----

fn svg(data: &[u8]) -> Result<Import, String> {
    let fonts = usvg::FontdbResolver::system();
    let resolvers = usvg::Resolvers { font: &fonts, ..Default::default() };
    let tree = usvg::Tree::from_data(data, &usvg::Options::default(), &resolvers).map_err(|e| e.to_string())?;
    let mut out = Import::default();
    group(tree.root(), &mut out);
    out.notes.sort();
    out.notes.dedup();
    Ok(out)
}

fn group(g: &usvg::Group, out: &mut Import) {
    let mut note = |t: &str| out.notes.push(t.into());
    if g.clip_path().is_some() || g.mask().is_some() {
        note("Clipping and masks are left out, so some shapes may be larger than they look.");
    }
    if !g.filters().is_empty() {
        note("Effects such as shadows and blur are left out.");
    }
    for n in g.children() {
        match n {
            usvg::Node::Group(g) => group(g, out),
            usvg::Node::Path(p) => path(p, out),
            usvg::Node::Text(t) => group(t.flattened(), out),
            usvg::Node::Image(_) => out.notes.push("Pictures inside the drawing are left out.".into()),
        }
    }
}

const MM: f64 = 25.4 / 96.0;

/// Each line of a path: its pieces, and whether it is closed.
fn pieces(p: &Trace, t: &DAffine2) -> Vec<(Vec<Seg>, bool)> {
    let at = |p: usvg::tiny_skia_path::Point| t.transform_point2(DVec2::new(p.x as f64, p.y as f64));
    let mut out: Vec<(Vec<Seg>, bool)> = Vec::new();
    let (mut start, mut last) = (DVec2::ZERO, DVec2::ZERO);
    let line = |out: &mut Vec<(Vec<Seg>, bool)>, a: DVec2, b: DVec2| {
        if a.distance(b) > 1e-6 {
            out.last_mut().unwrap().0.push(Seg::Line { a, b });
        }
    };
    let curve = |out: &mut Vec<(Vec<Seg>, bool)>, c: [DVec2; 4]| {
        if c[0].distance(c[3]) + c[0].distance(c[1]) > 1e-6 {
            out.last_mut().unwrap().0.push(Seg::Path(std::iter::once(c[0]).chain(bezier(c)).collect()));
        }
    };
    for s in p.segments() {
        if out.is_empty() || out.last().unwrap().1 && !matches!(s, PathSegment::MoveTo(_)) {
            out.push((vec![], false));
        }
        match s {
            PathSegment::MoveTo(p) => {
                out.push((vec![], false));
                (start, last) = (at(p), at(p));
            }
            PathSegment::LineTo(p) => {
                line(&mut out, last, at(p));
                last = at(p);
            }
            PathSegment::QuadTo(b, c) => {
                let (b, c) = (at(b), at(c));
                curve(&mut out, [last, last + (b - last) * 2.0 / 3.0, c + (b - c) * 2.0 / 3.0, c]);
                last = c;
            }
            PathSegment::CubicTo(b, c, d) => {
                curve(&mut out, [last, at(b), at(c), at(d)]);
                last = at(d);
            }
            PathSegment::Close => {
                line(&mut out, last, start);
                last = start;
                out.last_mut().unwrap().1 = true;
            }
        }
    }
    out.retain(|p| !p.0.is_empty());
    out
}

fn flat(pieces: &[(Vec<Seg>, bool)]) -> Loops {
    pieces
        .iter()
        .map(|(p, _)| {
            let mut l: Vec<DVec2> = p.iter().flat_map(|s| s.flat()).collect();
            l.dedup_by(|a, b| a.distance(*b) < 1e-6);
            if l.len() > 1 && l[0].distance(l[l.len() - 1]) < 1e-6 {
                l.pop();
            }
            l
        })
        .collect()
}

fn path(p: &usvg::Path, out: &mut Import) {
    if !p.is_visible() {
        return;
    }
    let t = p.abs_transform();
    // SVG measures down the page, so turn it over.
    let t = DAffine2::from_cols_array(&[t.sx, t.ky, t.kx, t.sy, t.tx, t.ty].map(|v| v as f64));
    let t = DAffine2::from_scale(DVec2::new(MM, -MM)) * t;
    let lines = pieces(p.data(), &t);
    let mut paint = |p: &usvg::Paint| match p {
        usvg::Paint::Color(c) => [c.red, c.green, c.blue],
        other => {
            out.notes.push("Color gradients and patterns become one plain color.".into());
            let stops = match other {
                usvg::Paint::LinearGradient(g) => g.stops(),
                usvg::Paint::RadialGradient(g) => g.stops(),
                _ => return [128; 3],
            };
            let n = stops.len().max(1) as u32;
            let sum = |f: fn(usvg::Color) -> u8| (stops.iter().map(|s| f(s.color()) as u32).sum::<u32>() / n) as u8;
            [sum(|c| c.red), sum(|c| c.green), sum(|c| c.blue)]
        }
    };
    let mut parts = Vec::new();
    if let Some(f) = p.fill().filter(|f| f.opacity().get() > 0.0) {
        parts.push(Item { color: paint(f.paint()), loops: tidy(&flat(&lines), f.rule() == usvg::FillRule::EvenOdd) });
    }
    if let Some(s) = p.stroke().filter(|s| s.opacity().get() > 0.0) {
        let color = paint(s.paint());
        // Fine enough steps for the size it has in the end.
        let big = (t.matrix2.determinant().abs().sqrt() * 20.0) as f32;
        let stroke = s.to_tiny_skia();
        let dashed = stroke.dash.as_ref().and_then(|d| p.data().dash(d, big));
        if let Some(wide) = dashed.as_ref().unwrap_or(p.data()).stroke(&stroke, big.max(1.0)) {
            parts.push(Item { color, loops: tidy(&flat(&pieces(&wide, &t)), false) });
        }
    }
    if p.paint_order() == usvg::PaintOrder::StrokeAndFill {
        parts.reverse();
    }
    if !parts.is_empty() {
        out.lines.extend(lines.into_iter().map(|l| l.0));
    }
    out.items.extend(parts.into_iter().filter(|i| !i.loops.is_empty()));
}

// ---- DXF ----

type Pair<'a> = (i32, &'a str);

/// One entity: its kind, and its values in order.
struct Entity<'a> {
    kind: &'a str,
    values: &'a [Pair<'a>],
}

impl Entity<'_> {
    fn number(&self, code: i32) -> Option<f64> {
        self.values.iter().find(|v| v.0 == code).and_then(|v| v.1.parse().ok())
    }
    fn get(&self, code: i32) -> f64 {
        self.number(code).unwrap_or(0.0)
    }
    fn text(&self, code: i32) -> &str {
        self.values.iter().find(|v| v.0 == code).map_or("", |v| v.1)
    }
    fn point(&self, code: i32) -> DVec2 {
        DVec2::new(self.get(code), self.get(code + 10))
    }
    /// All points given with this code, each with the bulge that follows it.
    fn points(&self, code: i32) -> Vec<(DVec2, f64)> {
        let mut out: Vec<(DVec2, f64)> = Vec::new();
        for (c, v) in self.values {
            let v = v.parse().unwrap_or(0.0);
            match *c {
                c if c == code => out.push((DVec2::new(v, 0.0), 0.0)),
                c if c == code + 10 => _ = out.last_mut().map(|p| p.0.y = v),
                42 => _ = out.last_mut().map(|p| p.1 = v),
                _ => {}
            }
        }
        out
    }
}

fn entities<'a>(pairs: &'a [Pair<'a>]) -> Vec<Entity<'a>> {
    let starts: Vec<usize> = (0..pairs.len()).filter(|&i| pairs[i].0 == 0).collect();
    starts
        .iter()
        .enumerate()
        .map(|(n, &i)| Entity { kind: pairs[i].1, values: &pairs[i + 1..starts.get(n + 1).copied().unwrap_or(pairs.len())] })
        .collect()
}

fn dxf(text: &str) -> Result<Import, String> {
    if text.starts_with("AutoCAD Binary DXF") {
        return Err("it is a binary DXF. Save it as a text DXF.".into());
    }
    let mut lines = text.lines().map(str::trim);
    let mut pairs: Vec<Pair> = Vec::new();
    while let (Some(code), Some(value)) = (lines.next(), lines.next()) {
        pairs.push((code.parse().map_err(|_| "it is not a DXF drawing.")?, value));
    }
    let unit = pairs.iter().position(|p| p.1 == "$INSUNITS").and_then(|i| pairs.get(i + 1)).map_or(0, |p| p.1.parse().unwrap_or(0));
    let scale = match unit {
        1 => 25.4,
        2 => 304.8,
        5 => 10.0,
        6 => 1000.0,
        _ => 1.0,
    };
    let all = entities(&pairs);
    let mut blocks: HashMap<&str, (DVec2, Vec<usize>)> = HashMap::new();
    let mut main = Vec::new();
    let (mut section, mut block) = ("", None);
    for (i, e) in all.iter().enumerate() {
        match (e.kind, section) {
            ("SECTION", _) => section = e.text(2),
            ("ENDSEC", _) => section = "",
            ("BLOCK", _) => {
                blocks.insert(e.text(2), (e.point(10), vec![]));
                block = Some(e.text(2));
            }
            ("ENDBLK", _) => block = None,
            (_, "BLOCKS") => _ = block.and_then(|b| blocks.get_mut(b)).map(|b| b.1.push(i)),
            (_, "ENTITIES") => main.push(i),
            _ => {}
        }
    }
    let mut out = Import::default();
    let mut read = Reader { all: &all, blocks: &blocks, found: vec![], left_out: HashMap::new() };
    read.list(&main, &DAffine2::from_scale(DVec2::splat(scale)), 0);
    if unit == 0 {
        out.notes.push("The file does not say which unit it uses. Millimeters were assumed.".into());
    }
    let mut kinds: Vec<_> = read.left_out.iter().map(|(k, n)| format!("{n} {}", k.to_lowercase())).collect();
    kinds.sort();
    if !kinds.is_empty() {
        out.notes.push(format!("Left out: {}.", kinds.join(", ")));
    }
    out.lines = joined(read.found);
    let mut s = Sketch::default();
    out.lines.iter().for_each(|l| add_line(&mut s, l));
    out.items = areas(&Outline::new(&s)).into_iter().map(|loops| Item { color: [214, 214, 208], loops }).collect();
    Ok(out)
}

struct Reader<'a> {
    all: &'a [Entity<'a>],
    blocks: &'a HashMap<&'a str, (DVec2, Vec<usize>)>,
    found: Vec<Vec<Seg>>,
    left_out: HashMap<&'a str, usize>,
}

impl<'a> Reader<'a> {
    fn list(&mut self, which: &[usize], t: &DAffine2, depth: usize) {
        let mut old: Option<(Vec<(DVec2, f64)>, bool)> = None;
        for &i in which {
            let e = &self.all[i];
            let closed = (e.get(70) as i64) & 1 == 1;
            // Mirrored copies of flat things are stored seen from behind.
            let t = if e.get(230) < -0.5 { *t * DAffine2::from_scale(DVec2::new(-1.0, 1.0)) } else { *t };
            let p = |v: DVec2| t.transform_point2(v);
            let turns = t.matrix2.determinant() > 0.0;
            let even = (t.x_axis.length() - t.y_axis.length()).abs() < 1e-9 * t.x_axis.length();
            let arc = |c: DVec2, r: f64, from: f64, sweep: f64| -> Seg {
                let at = |a: f64| c + DVec2::from_angle(a) * r;
                if !even {
                    let n = (sweep.abs() * 20.0).ceil().max(4.0) as usize;
                    return Seg::Path((0..=n).map(|i| p(at(from + sweep * i as f64 / n as f64))).collect());
                }
                if sweep.abs() > 6.2831 { Seg::circle(p(c), r * t.x_axis.length()) } else { Seg::arc(p(c), p(at(from)), p(at(from + sweep)), (sweep > 0.0) == turns) }
            };
            match e.kind {
                "LINE" => self.found.push(vec![Seg::Line { a: p(e.point(10)), b: p(e.point(11)) }]),
                "CIRCLE" => self.found.push(vec![arc(e.point(10), e.get(40), 0.0, 6.283185307)]),
                "ARC" => {
                    let (from, to) = (e.get(50).to_radians(), e.get(51).to_radians());
                    let sweep = (to - from).rem_euclid(std::f64::consts::TAU);
                    self.found.push(vec![arc(e.point(10), e.get(40), from, sweep)]);
                }
                "ELLIPSE" => {
                    let (c, major, ratio) = (e.point(10), e.point(11), e.get(40));
                    let (from, mut to) = (e.get(41), e.number(42).unwrap_or(std::f64::consts::TAU));
                    if to <= from {
                        to += std::f64::consts::TAU;
                    }
                    let n = 96;
                    let at = |i: usize| {
                        let (s, k) = (from + (to - from) * i as f64 / n as f64).sin_cos();
                        p(c + major * k + major.perp() * ratio * s)
                    };
                    self.found.push(vec![Seg::Path((0..=n).map(at).collect())]);
                }
                "LWPOLYLINE" => self.poly(&e.points(10), closed, &arc, &p),
                "POLYLINE" => old = Some((vec![], closed)),
                "VERTEX" => {
                    if let Some(o) = &mut old {
                        o.0.push((e.point(10), e.get(42)));
                    }
                }
                "SEQEND" => {
                    if let Some((points, closed)) = old.take() {
                        self.poly(&points, closed, &arc, &p);
                    }
                }
                "SPLINE" => {
                    let points: Vec<DVec2> = curve(e).into_iter().map(p).collect();
                    if points.len() > 1 {
                        self.found.push(vec![Seg::Path(points)]);
                    }
                }
                "INSERT" if depth < 8 => {
                    let Some((base, list)) = self.blocks.get(e.text(2)) else { continue };
                    let scale = DVec2::new(e.number(41).unwrap_or(1.0), e.number(42).unwrap_or(1.0));
                    let place = t
                        * DAffine2::from_scale_angle_translation(scale, e.get(50).to_radians(), e.point(10))
                        * DAffine2::from_translation(-*base);
                    self.list(list, &place, depth + 1);
                }
                "POINT" | "VIEWPORT" | "ATTRIB" => {}
                kind => *self.left_out.entry(kind).or_default() += 1,
            }
        }
    }

    fn poly(&mut self, points: &[(DVec2, f64)], closed: bool, arc: &dyn Fn(DVec2, f64, f64, f64) -> Seg, p: &dyn Fn(DVec2) -> DVec2) {
        let n = points.len();
        let mut out = Vec::new();
        for i in 0..if closed { n } else { n.saturating_sub(1) } {
            let ((a, bulge), (b, _)) = (points[i], points[(i + 1) % n]);
            if a.distance(b) < 1e-9 {
                continue;
            }
            if bulge.abs() < 1e-9 {
                out.push(Seg::Line { a: p(a), b: p(b) });
            } else {
                // The bulge is the tangent of a quarter of the angle turned.
                let sweep = 4.0 * bulge.atan();
                let center = (a + b) / 2.0 + (b - a).perp() * (1.0 - bulge * bulge) / (4.0 * bulge);
                out.push(arc(center, center.distance(a), (a - center).to_angle(), sweep));
            }
        }
        if !out.is_empty() {
            self.found.push(out);
        }
    }
}

/// Points along a spline given by control points and knots.
fn curve(e: &Entity) -> Vec<DVec2> {
    let points: Vec<DVec2> = e.points(10).into_iter().map(|p| p.0).collect();
    let all = |code: i32| -> Vec<f64> { e.values.iter().filter(|v| v.0 == code).filter_map(|v| v.1.parse().ok()).collect() };
    let (knots, mut weights, degree) = (all(40), all(41), e.get(71) as usize);
    if points.len() <= degree || degree == 0 || knots.len() != points.len() + degree + 1 {
        return e.points(11).into_iter().map(|p| p.0).collect();
    }
    weights.resize(points.len(), 1.0);
    let (from, to) = (knots[degree], knots[points.len()]);
    let n = (points.len() * 10).min(4000);
    (0..=n)
        .map(|i| {
            let u = from + (to - from) * i as f64 / n as f64;
            let k = (degree..points.len()).rev().find(|&k| knots[k] <= u && knots[k] < knots[k + 1]).unwrap_or(degree);
            let mut d: Vec<glam::DVec3> = (0..=degree).map(|j| (points[k + j - degree] * weights[k + j - degree]).extend(weights[k + j - degree])).collect();
            for r in 1..=degree {
                for j in (r..=degree).rev() {
                    let (a, b) = (knots[j + k - degree], knots[j + 1 + k - r]);
                    let t = if b > a { (u - a) / (b - a) } else { 0.0 };
                    d[j] = d[j - 1].lerp(d[j], t);
                }
            }
            d[degree].truncate() / d[degree].z
        })
        .collect()
}

/// Puts loose pieces that meet end to end into one line each.
fn joined(found: Vec<Vec<Seg>>) -> Vec<Vec<Seg>> {
    let near = |a: DVec2, b: DVec2| a.distance(b) < 1e-3;
    let key = |p: DVec2| ((p.x * 100.0).round() as i64, (p.y * 100.0).round() as i64);
    let closed = |l: &Vec<Seg>| near(l[0].start(), l[l.len() - 1].end());
    let (mut out, open): (Vec<_>, Vec<_>) = found.into_iter().partition(closed);
    let mut ends: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, l) in open.iter().enumerate() {
        ends.entry(key(l[0].start())).or_default().push(i);
        ends.entry(key(l[l.len() - 1].end())).or_default().push(i);
    }
    let mut used = vec![false; open.len()];
    let back = |l: &[Seg]| -> Vec<Seg> { l.iter().rev().map(|s| s.reversed()).collect() };
    for i in 0..open.len() {
        if std::mem::replace(&mut used[i], true) {
            continue;
        }
        let mut line = open[i].clone();
        for _ in 0..2 {
            loop {
                let end = line[line.len() - 1].end();
                let (x, y) = key(end);
                // Only go on where exactly one other piece does.
                let next: Vec<usize> = (-1..=1)
                    .flat_map(|i| (-1..=1).map(move |j| (x + i, y + j)))
                    .filter_map(|k| ends.get(&k))
                    .flatten()
                    .copied()
                    .filter(|&j| !used[j] && (near(open[j][0].start(), end) || near(open[j][open[j].len() - 1].end(), end)))
                    .collect();
                let Some(&j) = next.first().filter(|j| next.iter().all(|k| k == *j)) else { break };
                used[j] = true;
                line.extend(if near(open[j][0].start(), end) { open[j].clone() } else { back(&open[j]) });
            }
            if closed(&line) {
                break;
            }
            line = back(&line);
        }
        out.push(line);
    }
    out
}

// ---- Into sketches and areas ----

/// Adds what was read to a sketch as real lines, arcs and curves.
pub fn add_to(s: &mut Sketch, import: &Import) -> Result<Vec<Id>, String> {
    let before: Vec<Id> = s.curves.iter().map(|c| c.0).collect();
    let mut new = s.clone();
    import.lines.iter().for_each(|l| add_line(&mut new, l));
    let added: Vec<Id> = new.curves.iter().map(|c| c.0).filter(|c| !before.contains(c)).collect();
    if added.len() > MOST_CURVES {
        return Err(format!("This drawing has {} curves. A sketch can take up to {MOST_CURVES}. Use Sign mode for it instead.", added.len()));
    }
    *s = new;
    Ok(added)
}

fn add_line(s: &mut Sketch, line: &[Seg]) {
    let line = smooth(line);
    let closed = line[0].start().distance(line[line.len() - 1].end()) < 1e-3;
    // A round or smooth line that closes on itself.
    if let [one] = &line[..]
        && closed
    {
        match one {
            Seg::Arc { center, radius, .. } => {
                let center = s.point(*center);
                s.curve(Form::Circle { center, radius: *radius });
            }
            Seg::Path(p) => {
                let through = fit(&p[..p.len() - 1], 0.01, true).into_iter().map(|p| s.point(p)).collect();
                s.curve(Form::Spline { through, closed: true });
            }
            Seg::Line { .. } => {}
        }
        return;
    }
    let first = s.point(line[0].start());
    let mut a = first;
    for (i, g) in line.iter().enumerate() {
        let b = if closed && i + 1 == line.len() { first } else { s.point(g.end()) };
        match g {
            Seg::Line { .. } => _ = s.line(a, b),
            Seg::Arc { center, sweep, .. } => {
                let center = s.point(*center);
                let (a, b) = if *sweep > 0.0 { (a, b) } else { (b, a) };
                s.curve(Form::Arc { center, a, b });
            }
            Seg::Path(p) => {
                let points = fit(p, 0.01, false);
                let middle: Vec<Id> = points[1..points.len() - 1].iter().map(|p| s.point(*p)).collect();
                let through = std::iter::once(a).chain(middle).chain([b]).collect();
                s.curve(Form::Spline { through, closed: false });
            }
        }
        a = b;
    }
}

/// Joins curves that run on smoothly, and finds the arcs among them.
fn smooth(line: &[Seg]) -> Vec<Seg> {
    let mut out: Vec<Seg> = Vec::new();
    for g in line {
        if let (Some(Seg::Path(p)), Seg::Path(q)) = (out.last_mut(), g) {
            let (d, e) = (p[p.len() - 1] - p[p.len() - 2], q[1] - q[0]);
            if d.angle_to(e).abs() < 0.12 {
                p.extend(&q[1..]);
                continue;
            }
        }
        out.push(g.clone());
    }
    out.into_iter().map(|g| if let Seg::Path(p) = &g { round(p).unwrap_or(g) } else { g }).collect()
}

fn round(p: &[DVec2]) -> Option<Seg> {
    let n = p.len();
    if n < 4 {
        return None;
    }
    let (a, z) = (p[0], p[n - 1]);
    let closed = a.distance(z) < 1e-3;
    let (b, c) = if closed { (p[n / 3], p[2 * n / 3]) } else { (p[n / 2], z) };
    let (u, v) = (b - a, c - a);
    let k = 2.0 * u.perp_dot(v);
    if k.abs() < 1e-9 {
        return None;
    }
    let center = a + DVec2::new(v.y * u.length_squared() - u.y * v.length_squared(), u.x * v.length_squared() - v.x * u.length_squared()) / k;
    let r = center.distance(a);
    if r > 1e4 || p.iter().any(|q| (q.distance(center) - r).abs() > 0.01f64.max(r * 5e-4)) {
        return None;
    }
    Some(if closed { Seg::circle(center, r) } else { Seg::arc(center, a, z, k > 0.0) })
}

/// The areas of a sketch that count as painted. Something inside a closed line
/// is painted, a hole in it is not, an island in the hole is again.
pub fn areas(o: &Outline) -> Vec<Loops> {
    let all: Vec<Loops> = o.drawn().into_iter()
        .map(|r| {
            let l = o.loops(&[r]);
            l.iter()
                .flat_map(|l| std::iter::once(&l.outer).chain(&l.holes))
                .map(|w| w.iter().flat_map(|s| { let mut p = s.flat(); p.pop(); p }).collect())
                .collect()
        })
        .collect();
    let around = |p: DVec2| all.iter().filter(|l| l.first().is_some_and(|l| inside(p, &vec![l.clone()]))).count();
    let painted: Vec<bool> = o.regions.iter().map(|r| r.ink.is_some() || around(r.point) % 2 == 1).collect();
    all.into_iter().zip(painted).filter(|a| a.1).map(|a| a.0).collect()
}

/// The longest line of a sketch that does not branch, for letters to follow.
pub fn track(s: &Sketch) -> Option<Vec<DVec2>> {
    let mut left: Vec<Id> = s.curves.iter().filter(|(_, c)| !c.construction && !matches!(c.form, Form::Text { .. })).map(|c| c.0).collect();
    let mut best: Option<(f64, Vec<DVec2>)> = None;
    while let Some(&first) = left.first() {
        let run = s.connected(first);
        let own: Vec<(Id, Seg)> = run.iter().flat_map(|c| crate::outline::segs(s, *c).into_iter().map(|g| (*c, g))).collect();
        left.retain(|c| *c != first && !run.contains(c));
        let Some(line) = chain(own) else { continue };
        let mut points: Vec<DVec2> = line.iter().flat_map(|g| g.1.flat()).collect();
        points.dedup_by(|a, b| a.distance(*b) < 1e-6);
        let long = points.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>();
        if points.len() > 1 && best.as_ref().is_none_or(|b| long > b.0) {
            best = Some((long, points));
        }
    }
    best.map(|b| b.1)
}
