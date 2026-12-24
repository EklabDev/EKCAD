//! Library shapes, each described by a few dimensions in millimetres.
//! Every shape stands on its origin: centred in x and y, with its base at z = 0.

use cadrum::{DVec3, Edge, Solid};
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Box,
    Cylinder,
    Sphere,
    Cone,
    Torus,
    Wedge,
    Pyramid,
    Prism,
    Tube,
    Text,
}

impl Kind {
    pub const ALL: [Self; 10] = [
        Self::Box, Self::Cylinder, Self::Sphere, Self::Cone, Self::Torus,
        Self::Wedge, Self::Pyramid, Self::Prism, Self::Tube, Self::Text,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Box => "Box",
            Self::Cylinder => "Cylinder",
            Self::Sphere => "Sphere",
            Self::Cone => "Cone",
            Self::Torus => "Torus",
            Self::Wedge => "Wedge",
            Self::Pyramid => "Pyramid",
            Self::Prism => "Prism",
            Self::Tube => "Tube",
            Self::Text => "Text",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    pub kind: Kind,
    /// Width, or the outside diameter of round shapes.
    pub width: f64,
    pub depth: f64,
    pub height: f64,
    /// The one extra dimension some shapes have; see `fields`.
    pub detail: f64,
    pub text: String,
    pub font: String,
}

/// Fonts listed first for text, because they print well. All ship with macOS.
pub const FONTS: [&str; 5] = ["Arial Bold", "Arial Rounded Bold", "Verdana Bold", "Georgia Bold", "Impact"];

impl Shape {
    pub fn new(kind: Kind) -> Self {
        let (width, depth, height, detail) = match kind {
            Kind::Box => (20.0, 20.0, 20.0, 0.0),
            Kind::Cylinder => (20.0, 20.0, 20.0, 0.0),
            Kind::Sphere => (20.0, 20.0, 20.0, 0.0),
            Kind::Cone => (20.0, 20.0, 20.0, 0.0),
            Kind::Torus => (24.0, 24.0, 6.0, 6.0),
            Kind::Wedge | Kind::Pyramid => (20.0, 20.0, 20.0, 0.0),
            Kind::Prism => (20.0, 20.0, 20.0, 6.0),
            Kind::Tube => (20.0, 20.0, 20.0, 3.0),
            Kind::Text => (0.0, 0.0, 3.0, 12.0),
        };
        let text = if kind == Kind::Text { "Text" } else { "" };
        Self { kind, width, depth, height, detail, text: text.into(), font: FONTS[0].into() }
    }

    /// The dimensions this shape has: (field, label).
    pub fn fields(&self) -> &'static [(&'static str, &'static str)] {
        match self.kind {
            Kind::Box => &[("width", "Width"), ("depth", "Depth"), ("height", "Height"), ("detail", "Corner radius")],
            Kind::Wedge | Kind::Pyramid => &[("width", "Width"), ("depth", "Depth"), ("height", "Height")],
            Kind::Cylinder => &[("width", "Diameter"), ("height", "Height")],
            Kind::Sphere => &[("width", "Diameter")],
            Kind::Cone => &[("width", "Base diameter"), ("detail", "Top diameter"), ("height", "Height")],
            Kind::Torus => &[("width", "Outside diameter"), ("detail", "Ring thickness")],
            Kind::Prism => &[("width", "Diameter"), ("detail", "Sides"), ("height", "Height")],
            Kind::Tube => &[("width", "Outside diameter"), ("detail", "Wall"), ("height", "Height")],
            Kind::Text => &[("detail", "Letter size"), ("height", "Thickness")],
        }
    }

    pub fn get(&self, field: &str) -> Option<f64> {
        Some(match field {
            "width" => self.width,
            "depth" => self.depth,
            "height" => self.height,
            "detail" => self.detail,
            _ => return None,
        })
    }

    pub fn set(&mut self, field: &str, value: f64) {
        match field {
            "width" => self.width = value,
            "depth" => self.depth = value,
            "height" => self.height = value,
            "detail" => self.detail = value,
            _ => {}
        }
    }

    /// Applies a stretch from the resize handles, one factor per axis.
    pub fn stretch(&mut self, by: [f64; 3]) {
        // Round shapes have one size across, so follow whichever way was pulled.
        let across = if (by[0] - 1.0).abs() > (by[1] - 1.0).abs() { by[0] } else { by[1] };
        match self.kind {
            Kind::Box | Kind::Wedge | Kind::Pyramid => {
                self.width *= by[0];
                self.depth *= by[1];
                self.height *= by[2];
            }
            Kind::Sphere => self.width *= if across == 1.0 { by[2] } else { across },
            Kind::Torus => {
                self.width *= across;
                self.detail *= by[2];
            }
            Kind::Text => {
                self.detail *= across;
                self.height *= by[2];
            }
            Kind::Cone => {
                self.width *= across;
                self.detail *= across;
                self.height *= by[2];
            }
            Kind::Cylinder | Kind::Prism | Kind::Tube => {
                self.width *= across;
                self.height *= by[2];
            }
        }
    }

    /// Whether pulling sideways changes width and depth together.
    pub fn is_round(&self) -> bool {
        !matches!(self.kind, Kind::Box | Kind::Wedge | Kind::Pyramid)
    }

    pub fn build(&self) -> Result<Vec<Solid>, String> {
        let Self { width: w, depth: d, height: h, detail, .. } = *self;
        for (field, label) in self.fields() {
            let v = self.get(field).unwrap();
            let may_be_zero = matches!((self.kind, *field), (Kind::Box | Kind::Cone, "detail"));
            if !v.is_finite() || v < 0.0 || (v == 0.0 && !may_be_zero) {
                return Err(format!("{label} must be more than 0."));
            }
            if v > 10_000.0 {
                return Err(format!("{label} is too large. The limit is 10,000 mm."));
            }
        }
        let up = DVec3::Z * h;
        let r = w / 2.0;
        let fail = |e: cadrum::Error| format!("{} could not be built: {e}", self.kind.name());
        let half = DVec3::new(w / 2.0, d / 2.0, 0.0);
        let one = match self.kind {
            Kind::Box => {
                let cube = Solid::cube(-half, half + up);
                if detail == 0.0 {
                    cube
                } else if detail * 2.0 >= w.min(d) {
                    return Err(format!("A {detail} mm corner radius does not fit. It must be under {} mm.", w.min(d) / 2.0));
                } else {
                    let upright = cube.iter_edge().filter(|e| (e.start_point().z - e.end_point().z).abs() > h * 0.5);
                    cube.fillet_edges(detail, upright).map_err(fail)?
                }
            }
            Kind::Cylinder => Solid::cylinder(r, up),
            Kind::Sphere => Solid::sphere(r).translate(DVec3::Z * r),
            Kind::Cone if (detail - w).abs() < 1e-9 => Solid::cylinder(r, up),
            Kind::Cone => Solid::cone(r, detail / 2.0, up),
            Kind::Torus if detail * 2.0 >= w => {
                return Err(format!("The ring is too thick. It must be under {} mm.", w / 2.0));
            }
            Kind::Torus => Solid::torus(r - detail / 2.0, detail / 2.0, DVec3::Z).translate(DVec3::Z * detail / 2.0),
            Kind::Wedge => ridge([DVec3::new(-r, 0.0, 0.0), DVec3::new(r, 0.0, 0.0), DVec3::new(-r, 0.0, h)], DVec3::Y * d)
                .map_err(fail)?,
            Kind::Pyramid => {
                let a = ridge([DVec3::new(-r, 0.0, 0.0), DVec3::new(r, 0.0, 0.0), up], DVec3::Y * d * 1.5).map_err(fail)?;
                let b = ridge([DVec3::new(0.0, -d / 2.0, 0.0), DVec3::new(0.0, d / 2.0, 0.0), up], DVec3::X * w * 1.5)
                    .map_err(fail)?;
                (&a * &b).build().map_err(fail)?
            }
            Kind::Prism => {
                let n = detail.round() as usize;
                if !(3..=100).contains(&n) {
                    return Err("A prism needs 3 to 100 sides.".into());
                }
                let points: Vec<_> = (0..n)
                    .map(|i| {
                        let (s, c) = (TAU * (i as f64 + 0.5) / n as f64).sin_cos();
                        DVec3::new(c * r, s * r, 0.0)
                    })
                    .collect();
                Solid::extrude(&Edge::polygon(&points).map_err(fail)?, up).map_err(fail)?
            }
            Kind::Tube if detail * 2.0 >= w => {
                return Err(format!("The wall is too thick. It must be under {} mm.", w / 2.0));
            }
            Kind::Tube => {
                let bore = Solid::cylinder(r - detail, up * 1.5).translate(-up * 0.25);
                (&Solid::cylinder(r, up) - &bore).build().map_err(fail)?
            }
            Kind::Text => return letters(&self.text, &self.font, detail, h),
        };
        Ok(vec![one])
    }
}

/// A flat outline extruded evenly to both sides.
fn ridge(points: [DVec3; 3], along: DVec3) -> Result<Solid, cadrum::Error> {
    let points = points.map(|p| p - along / 2.0);
    Solid::extrude(&Edge::polygon(&points)?, along)
}

pub type Outline = Vec<[f64; 2]>;

/// The outlines of each letter, centred on the origin.
pub fn outlines(text: &str, font: &str, size: f64) -> Result<Vec<Vec<Outline>>, String> {
    if text.trim().is_empty() {
        return Err("Type some text first.".into());
    }
    let (data, index) = crate::font::load(font)?;
    let face = ttf_parser::Face::parse(&data, index).map_err(|e| format!("The font {font} cannot be read: {e}"))?;
    // Letter size means the height of a capital, as you would measure it.
    let capital = face.capital_height().filter(|h| *h > 0).unwrap_or(face.ascender()) as f64;
    let scale = size / capital;

    let mut outlines = Vec::new();
    let mut width = 0.0f64;
    for (row, line) in text.lines().enumerate() {
        let mut x = 0.0;
        for c in line.chars() {
            let glyph = face.glyph_index(c).ok_or_else(|| format!("{font} has no letter \"{c}\"."))?;
            let mut pen = Pen { x, y: -(row as f64) * capital * 1.5, ..Default::default() };
            face.outline_glyph(glyph, &mut pen);
            outlines.push(pen.done);
            x += face.glyph_hor_advance(glyph).unwrap_or(0) as f64;
        }
        width = width.max(x);
    }
    let rows = text.lines().count() as f64;
    let shift = [width / 2.0, capital / 2.0 - (rows - 1.0) * capital * 0.75];
    for p in outlines.iter_mut().flatten().flatten() {
        *p = [(p[0] - shift[0]) * scale, (p[1] - shift[1]) * scale];
    }
    Ok(outlines)
}

fn letters(text: &str, font: &str, size: f64, thickness: f64) -> Result<Vec<Solid>, String> {
    let place = |p: &[f64; 2]| DVec3::new(p[0], p[1], 0.0);
    let fail = |e: cadrum::Error| format!("The text could not be built: {e}");

    let mut solids = Vec::new();
    for loops in outlines(text, font, size)? {
        // A loop inside an odd number of others is a hole, like the middle of an O.
        let depth: Vec<usize> = loops
            .iter()
            .enumerate()
            .map(|(i, l)| loops.iter().enumerate().filter(|(j, o)| *j != i && inside(l[0], o)).count())
            .collect();
        for (i, outer) in loops.iter().enumerate().filter(|(i, _)| depth[*i] % 2 == 0) {
            let mut edges = Edge::polygon(&outer.iter().map(place).collect::<Vec<_>>()).map_err(fail)?;
            for (j, hole) in loops.iter().enumerate() {
                if depth[j] == depth[i] + 1 && inside(hole[0], outer) {
                    edges.extend(Edge::polygon(&hole.iter().map(place).collect::<Vec<_>>()).map_err(fail)?);
                }
            }
            solids.push(Solid::extrude(&edges, DVec3::Z * thickness).map_err(fail)?);
        }
    }
    if solids.is_empty() { Err("Type some text first.".into()) } else { Ok(solids) }
}

fn inside(p: [f64; 2], outline: &Outline) -> bool {
    let mut odd = false;
    for (i, a) in outline.iter().enumerate() {
        let b = outline[(i + 1) % outline.len()];
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            odd = !odd;
        }
    }
    odd
}

/// Collects a letter's outlines, turning curves into short straight lines.
#[derive(Default)]
struct Pen {
    x: f64,
    y: f64,
    at: [f64; 2],
    current: Outline,
    done: Vec<Outline>,
}

impl Pen {
    const STEPS: usize = 6;
    fn push(&mut self, p: [f64; 2]) {
        if self.current.last().is_none_or(|q| (q[0] - p[0]).hypot(q[1] - p[1]) > 1e-6) {
            self.current.push(p);
        }
        self.at = p;
    }
    fn point(&self, x: f32, y: f32) -> [f64; 2] {
        [x as f64 + self.x, y as f64 + self.y]
    }
}

impl ttf_parser::OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = self.point(x, y);
        self.push(p);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.move_to(x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (a, b, c) = (self.at, self.point(x1, y1), self.point(x, y));
        for i in 1..=Self::STEPS {
            let t = i as f64 / Self::STEPS as f64;
            let s = 1.0 - t;
            self.push([0, 1].map(|k| s * s * a[k] + 2.0 * s * t * b[k] + t * t * c[k]));
        }
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (a, b, c, d) = (self.at, self.point(x1, y1), self.point(x2, y2), self.point(x, y));
        for i in 1..=Self::STEPS {
            let t = i as f64 / Self::STEPS as f64;
            let s = 1.0 - t;
            self.push([0, 1].map(|k| {
                s * s * s * a[k] + 3.0 * s * s * t * b[k] + 3.0 * s * t * t * c[k] + t * t * t * d[k]
            }));
        }
    }
    fn close(&mut self) {
        let mut l = std::mem::take(&mut self.current);
        if l.len() > 1 && (l[0][0] - l[l.len() - 1][0]).hypot(l[0][1] - l[l.len() - 1][1]) < 1e-6 {
            l.pop();
        }
        if l.len() > 2 {
            self.done.push(l);
        }
    }
}
