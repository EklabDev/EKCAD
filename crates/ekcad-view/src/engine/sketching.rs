//! Drawing on a plane: tools, snapping, dragging, and how a sketch looks.

use super::*;
use ekcad_core::design::On;
use ekcad_core::edit::{Snap, Spot};
use ekcad_core::follow::{Trace, traces};
use ekcad_core::formula::{Names, evaluate};
use ekcad_core::outline::{Outline, fit, segs};
use ekcad_core::sketch::{Form, Id, Link, ORIGIN, Sketch, X_AXIS, Y_AXIS, is_built_in};
use ekcad_core::solve::{Freedom, freedom, solve};
use glam::DVec2;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Pen {
    #[default]
    Select,
    Line,
    Rectangle,
    RectangleAround,
    Circle,
    Arc,
    Polygon,
    Slot,
    Spline,
    Text,
    Point,
    Dimension,
    Trim,
    Extend,
    Round,
    Offset,
    /// Draws along with the pointer.
    Freehand,
    /// A curve pulled toward its points.
    Control,
    AddPoint,
    Mirror,
    Ring,
    Rows,
    Paste,
    /// Brings edges of bodies onto the plane.
    Project,
}

/// Tools that first ask what to work on.
fn picks(tool: Pen) -> bool {
    matches!(tool, Pen::Mirror | Pen::Ring | Pen::Rows)
}

/// Sizes that tools use until told otherwise.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub radius: String,
    pub distance: String,
    pub sides: usize,
    pub text: String,
    pub font: String,
    pub size: f64,
    /// How far a freehand curve may be from the stroke, in screen points.
    pub smooth: f64,
    pub count: usize,
    pub angle: String,
    pub count2: usize,
    pub gap: String,
    pub gap2: String,
    /// Edges are brought in as helper lines.
    pub helper: bool,
}
impl Default for Settings {
    fn default() -> Self {
        let text = |t: &str| t.to_string();
        Self {
            radius: text("3"),
            distance: text("2"),
            sides: 6,
            text: text("Text"),
            font: text("Arial"),
            size: 10.0,
            smooth: 3.0,
            count: 6,
            angle: text("360"),
            count2: 1,
            gap: text("10"),
            gap2: text("10"),
            helper: false,
        }
    }
}

/// Text shown over the view, at a position in screen points.
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Label {
    id: Id,
    kind: &'static str,
    text: String,
    x: i32,
    y: i32,
    picked: bool,
    driven: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SketchState {
    step: StepId,
    name: String,
    tool: Pen,
    settings: Settings,
    /// In how many ways things can still move.
    left: usize,
    areas: usize,
    picked: usize,
    /// How many picked things follow a body.
    linked: usize,
    /// Constraints that fit what is picked.
    options: Vec<&'static str>,
    /// Whether all picked curves are construction lines. Null without curves.
    construction: Option<bool>,
    /// The dimension being typed in, and its formula.
    editing: Option<(Id, String)>,
    labels: Vec<Label>,
    hint: &'static str,
    /// What a typed number would set right now.
    value: Option<&'static str>,
    /// Everything to work on has been picked, for tools that ask for it.
    chosen: bool,
    can_paste: bool,
    symmetry: Mirrors,
    /// Width and opacity of the picture to draw over.
    picture: Option<(f64, f64)>,
    /// The length of the one picked line, to give the picture its size by.
    picked_length: Option<f64>,
}

/// The symmetry of the open sketch.
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Mirrors {
    x: bool,
    y: bool,
    /// Mirror lines other than the axes.
    others: usize,
    turns: u32,
    /// Turned around a picked point instead of the origin.
    own_center: bool,
    /// Whether the picked lines, or the picked point, could be used for it.
    can_line: bool,
    can_center: bool,
}

pub(super) struct Sketching {
    pub step: StepId,
    pub plane: Placement,
    pub sketch: Sketch,
    camera: Camera,
    /// What a click would bring in, for that tool.
    pub aim: Option<super::projecting::Aimed>,
    /// Curves that follow a body.
    linked: HashSet<Id>,
    undo: Vec<Sketch>,
    redo: Vec<Sketch>,
    pub tool: Pen,
    settings: Settings,
    /// Places clicked so far for the thing being drawn.
    spots: Vec<Spot>,
    spot: Spot,
    /// Level or upright compared to the previous place.
    align: Option<bool>,
    at: DVec2,
    picked: Vec<Id>,
    hot: Option<Id>,
    editing: Option<Id>,
    freedom: Freedom,
    outline: Outline,
    /// Edges of bodies in this plane, to snap to.
    traces: Vec<Trace>,
    drag: Option<Pull>,
    /// Where a selection box was started.
    boxing: Option<DVec2>,
    /// The freehand stroke so far.
    stroke: Vec<DVec2>,
    chosen: bool,
    /// What is being pasted, and the place in it that sticks to the pointer.
    paste: Option<(Sketch, DVec2)>,
    last_click: Option<(Instant, Vec2)>,
}

struct Pull {
    id: Id,
    from: DVec2,
    start: Vec2,
    moved: bool,
    before: Sketch,
}

const FREE: Rgba = [120, 178, 255, 255];
const SETTLED: Rgba = [236, 238, 242, 255];
const HELPER: Rgba = [150, 156, 170, 255];
pub(super) const HOT: Rgba = [255, 196, 140, 255];
/// Stays with a body.
const LINKED: Rgba = [196, 160, 255, 255];
const SIZE_COLOR: Rgba = [140, 190, 150, 255];

/// Thick lines and dots that always face the viewer.
pub(super) struct Ink<'a> {
    pub camera: &'a Camera,
    pub size: Vec2,
    pub plane: Placement,
    pub out: &'a mut Vec<GpuVertex>,
}

impl Ink<'_> {
    pub fn world(&self, p: DVec2) -> Vec3 {
        self.plane.point(DVec3::new(p.x, p.y, 0.0)).as_vec3()
    }
    fn quad(&mut self, c: [Vec3; 4], color: Rgba) {
        for i in [0, 1, 2, 0, 2, 3] {
            self.out.push(GpuVertex { position: c[i], normal: Vec3::Z, color });
        }
    }
    pub fn stroke(&mut self, a: Vec3, b: Vec3, width: f32, color: Rgba) {
        let eye = self.camera.eye();
        let side = |p: Vec3| (b - a).cross(eye - p).normalize_or_zero() * (width / 2.0 * self.camera.mm_per_point(p, self.size));
        let (s, t) = (side(a), side(b));
        self.quad([a - s, b - t, b + t, a + s], color);
    }
    pub fn path(&mut self, points: &[Vec3], width: f32, color: Rgba) {
        points.windows(2).for_each(|w| self.stroke(w[0], w[1], width, color));
    }
    pub fn dot(&mut self, p: Vec3, size: f32, color: Rgba) {
        let mm = self.camera.mm_per_point(p, self.size) * size / 2.0;
        let right = self.camera.slide(Vec2::X, 1.0, 1.0).normalize() * mm;
        let up = self.camera.slide(Vec2::NEG_Y, 1.0, 1.0).normalize() * mm;
        self.quad([p - right - up, p + right - up, p + right + up, p - right + up], color);
    }
    pub fn dashes(&mut self, points: &[Vec3], width: f32, color: Rgba) {
        let mut on = 0f32;
        for w in points.windows(2) {
            let mm = self.camera.mm_per_point(w[0], self.size);
            let length = w[0].distance(w[1]) / mm;
            // Dashes run on across the short pieces of a curve.
            let mut t = 0.0;
            while t < length && length < 1e5 {
                let phase = on % 10.0;
                let step = f32::max(if phase < 6.0 { 6.0 - phase } else { 10.0 - phase }, 0.01).min((length - t).max(0.01));
                if phase < 6.0 {
                    self.stroke(w[0].lerp(w[1], t / length), w[0].lerp(w[1], (t + step) / length), width, color);
                }
                (t, on) = (t + step, on + step);
            }
        }
    }

    pub fn curve(&mut self, s: &Sketch, id: Id, width: f32, color: Rgba) {
        if is_built_in(id) {
            let far = if id == X_AXIS { DVec2::X } else { DVec2::Y } * 400.0;
            return self.stroke(self.world(-far), self.world(far), width, color);
        }
        for g in segs(s, id) {
            let points: Vec<Vec3> = g.flat().into_iter().map(|p| self.world(p)).collect();
            if s.curves.get(id).is_some_and(|c| c.construction) {
                self.dashes(&points, width, color);
            } else {
                self.path(&points, width, color);
            }
        }
    }
}

/// How far a place is from a curve.
pub(super) fn distance(s: &Sketch, id: Id, p: DVec2) -> (f64, DVec2) {
    match id {
        X_AXIS => (p.y.abs(), DVec2::new(p.x, 0.0)),
        Y_AXIS => (p.x.abs(), DVec2::new(0.0, p.y)),
        _ => segs(s, id)
            .iter()
            .map(|g| g.nearest(p).1)
            .map(|q| (q.distance(p), q))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap_or((f64::MAX, p)),
    }
}

/// How many places each tool needs. Splines go on until told to stop.
fn needs(tool: Pen) -> usize {
    match tool {
        Pen::Text | Pen::Point => 1,
        Pen::Arc | Pen::Slot => 3,
        Pen::Spline | Pen::Control => usize::MAX,
        _ => 2,
    }
}

/// Draws something, and repeats what is new the way the symmetry asks for.
fn grown<T>(s: &mut Sketch, draw: impl FnOnce(&mut Sketch) -> Result<T, String>) -> Result<T, String> {
    let old: HashSet<Id> = s.curves.iter().map(|c| c.0).collect();
    let value = draw(s)?;
    if s.symmetry.is_on() {
        let new: Vec<Id> = s.curves.iter().map(|c| c.0).filter(|c| !old.contains(c)).collect();
        s.symmetrize(&new)?;
    }
    Ok(value)
}

/// The nearest place on the line through two points.
fn foot(a: DVec2, b: DVec2, p: DVec2) -> DVec2 {
    let d = (b - a).normalize_or(DVec2::X);
    a + d * (p - a).dot(d)
}

/// Adds what a tool draws between some places. Returns the last point of a line.
fn draw(s: &mut Sketch, tool: Pen, spots: &[Spot], align: Option<bool>, set: &Settings) -> Result<Option<Id>, String> {
    let small = |a: DVec2, b: DVec2| a.distance(b) < 1e-3;
    if spots.len() > 1 && small(spots[0].at, spots[1].at) {
        return Err("These two places are the same.".into());
    }
    match (tool, spots.len()) {
        (Pen::Point, 1) => _ = s.place(spots[0]),
        (Pen::Text, 1) => {
            let at = s.place(spots[0]);
            s.curve(Form::Text { at, text: set.text.clone(), font: set.font.clone(), size: set.size });
        }
        (Pen::Line, 2) | (Pen::Arc | Pen::Slot, 2) => {
            let (a, b) = (s.place(spots[0]), s.place(spots[1]));
            s.line(a, b);
            match align {
                Some(true) => _ = s.rule(Link::Horizontal(a, b)),
                Some(false) => _ = s.rule(Link::Vertical(a, b)),
                None => {}
            }
            return Ok(Some(b));
        }
        (Pen::Rectangle | Pen::RectangleAround, 2) => {
            let d = spots[1].at - spots[0].at;
            if d.x.abs() < 1e-3 || d.y.abs() < 1e-3 {
                return Err("A rectangle needs a width and a height.".into());
            }
            let (a, b) = (s.place(spots[0]), s.place(spots[1]));
            if tool == Pen::Rectangle { s.rectangle(a, b) } else { s.rectangle_around(a, b) };
        }
        (Pen::Circle, 2) => {
            let center = s.place(spots[0]);
            let c = s.curve(Form::Circle { center, radius: spots[0].at.distance(spots[1].at) });
            if let Snap::Point(p) = spots[1].snap {
                s.rule(Link::On(p, c));
            }
        }
        (Pen::Polygon, 2) => {
            let (a, b) = (s.place(spots[0]), s.place(spots[1]));
            s.polygon(a, b, set.sides.clamp(3, 60));
        }
        (Pen::Arc, 3) => {
            let (a, b) = (s.place(spots[0]), s.place(spots[1]));
            s.arc_through(a, b, spots[2].at).ok_or("The three places are in one line.")?;
        }
        (Pen::Slot, 3) => {
            let (a, b) = (s.place(spots[0]), s.place(spots[1]));
            let d = (s.at(b) - s.at(a)).normalize_or(DVec2::X);
            let radius = d.perp_dot(spots[2].at - s.at(a)).abs();
            if radius < 0.01 {
                return Err("A slot needs a width.".into());
            }
            s.slot(a, b, radius);
        }
        (Pen::Spline | Pen::Control | Pen::Freehand, 2..) => {
            let last = spots.len() - 1;
            let closed = last > 2 && small(spots[0].at, spots[last].at);
            let list = if closed { &spots[..last] } else { spots };
            let mut through: Vec<Id> = Vec::new();
            for p in list {
                let id = s.place(*p);
                if !through.contains(&id) {
                    through.push(id);
                }
            }
            s.curve(if tool == Pen::Control { Form::Control { points: through, closed } } else { Form::Spline { through, closed } });
        }
        _ => {}
    }
    Ok(None)
}

impl Sketching {
    pub fn new(step: StepId, plane: Placement, sketch: Sketch, camera: Camera, traces: Vec<Trace>) -> Self {
        let spot = Spot { at: DVec2::ZERO, snap: Snap::Free };
        let outline = Outline::new(&sketch);
        Self {
            step,
            plane,
            sketch,
            camera,
            aim: None,
            linked: HashSet::new(),
            undo: vec![],
            redo: vec![],
            tool: Pen::Select,
            settings: Settings::default(),
            spots: vec![],
            spot,
            align: None,
            at: DVec2::ZERO,
            picked: vec![],
            hot: None,
            editing: None,
            freedom: Freedom::default(),
            outline,
            traces,
            drag: None,
            boxing: None,
            stroke: vec![],
            chosen: false,
            paste: None,
            last_click: None,
        }
    }

    /// Works out what follows from the drawing after it has changed.
    fn update(&mut self, names: &Names) {
        if let Ok(v) = self.sketch.values(names) {
            self.freedom = freedom(&self.sketch, &v);
        }
        self.outline = Outline::new(&self.sketch);
        let s = &self.sketch;
        self.linked = s.curves.iter().map(|c| c.0).filter(|c| s.is_linked(*c)).collect();
        let there = |id: &Id| s.points.get(*id).is_some() || s.curves.get(*id).is_some() || s.rules.get(*id).is_some();
        self.picked.retain(there);
        self.hot = self.hot.filter(there);
        self.editing = self.editing.filter(there);
    }

    /// What is under the pointer: a point before a curve, and the axes last.
    fn under(&self, mm: f64) -> Option<Id> {
        let point = self
            .sketch
            .points
            .iter()
            .filter(|(id, _)| *id == ORIGIN || !is_built_in(*id))
            .map(|(id, p)| (p.distance(self.at), id))
            .filter(|p| p.0 < 8.0 * mm)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let curve = || {
            self.sketch
                .curves
                .iter()
                .map(|(id, _)| (distance(&self.sketch, id, self.at).0 + if is_built_in(id) { 3.0 * mm } else { 0.0 }, id))
                .filter(|c| c.0 < 7.0 * mm)
                .min_by(|a, b| a.0.total_cmp(&b.0))
        };
        point.or_else(curve).map(|p| p.1)
    }

    /// Where a click would put a point.
    fn snap(&mut self, mm: f64, grid: f64) {
        let at = self.at;
        self.align = None;
        let round = |v: f64| if grid > 0.0 { (v / grid).round() * grid } else { v };
        self.spot = Spot { at: DVec2::new(round(at.x), round(at.y)), snap: Snap::Free };
        let near = |p: DVec2, by: f64| p.distance(at) < by * mm;
        let points = self.sketch.points.iter().filter(|(id, _)| *id == ORIGIN || !is_built_in(*id));
        if let Some((id, p)) = points.filter(|(_, p)| near(**p, 9.0)).min_by(|a, b| a.1.distance(at).total_cmp(&b.1.distance(at))) {
            self.spot = Spot { at: *p, snap: Snap::Point(id) };
            return;
        }
        if let Some(first) = self.spots.first().filter(|s| self.spots.len() > 2 && near(s.at, 9.0)) {
            self.spot = *first;
            return;
        }
        let ends = self.traces.iter().enumerate().flat_map(|(i, t)| t.places.iter().map(move |(end, p)| (Snap::End(i, *end), *p)));
        if let Some((snap, p)) = ends.filter(|(_, p)| near(*p, 9.0)).min_by(|a, b| a.1.distance(at).total_cmp(&b.1.distance(at))) {
            self.spot = Spot { at: p, snap };
            return;
        }
        // The third place of an arc or a slot only sets a size.
        if matches!((self.tool, self.spots.len()), (Pen::Arc | Pen::Slot, 2)) || self.tool == Pen::Circle && self.spots.len() == 1 {
            return;
        }
        let mut best = 7.0 * mm;
        let even = self.spot.at;
        for (id, c) in self.sketch.curves.iter().filter(|(_, c)| c.form.is_line() || c.form.is_round()) {
            if let Some((a, b)) = self.sketch.ends(id).filter(|_| c.form.is_line() && !is_built_in(id)) {
                let m = (self.sketch.at(a) + self.sketch.at(b)) / 2.0;
                if near(m, 9.0) {
                    self.spot = Spot { at: m, snap: Snap::Middle(id) };
                    return;
                }
            }
            let (d, q) = distance(&self.sketch, id, at);
            if d < best {
                best = d;
                // Along a line, keep to the grid.
                let q = match self.sketch.ends(id).filter(|_| c.form.is_line()) {
                    Some((a, b)) => foot(self.sketch.at(a), self.sketch.at(b), even),
                    None => q,
                };
                self.spot = Spot { at: q, snap: Snap::On(id) };
            }
        }
        for (i, t) in self.traces.iter().enumerate() {
            let Some(q) = t.foot(at) else { continue };
            let m = (t.places[0].1 + t.places[1].1) / 2.0;
            if near(m, 9.0) {
                self.spot = Spot { at: m, snap: Snap::EdgeMiddle(i) };
                return;
            }
            // Something in the drawing at the same place goes first.
            if q.distance(at) < best - 0.5 * mm {
                best = q.distance(at);
                self.spot = Spot { at: t.foot(even).unwrap_or(q), snap: Snap::Edge(i) };
            }
        }
        if let (Pen::Line, Some(last), Snap::Free) = (self.tool, self.spots.last(), self.spot.snap) {
            if (at.y - last.at.y).abs() < 6.0 * mm {
                self.spot.at.y = last.at.y;
                self.align = Some(true);
            } else if (at.x - last.at.x).abs() < 6.0 * mm {
                self.spot.at.x = last.at.x;
                self.align = Some(false);
            }
        }
    }

    /// The drawing with what a click would add, and the number new things start at.
    fn preview(&self, names: &Names) -> Option<Sketch> {
        let mut s = self.sketch.clone();
        match self.tool {
            Pen::Offset => {
                let distance = evaluate(&self.settings.distance, names).ok()?;
                let curve = self.nearest_curve()?;
                grown(&mut s, |s| s.offset(curve, distance, &self.settings.distance, self.at)).ok()?;
            }
            Pen::Mirror | Pen::Ring | Pen::Rows => self.repeat(&mut s, names).ok()?,
            Pen::Paste => {
                let (cutting, anchor) = self.paste.as_ref()?;
                grown(&mut s, |s| Ok(s.paste(cutting, self.spot.at - *anchor))).ok()?;
            }
            _ => {
                let mut spots = self.spots.clone();
                spots.push(self.spot);
                let spots = s.land(&self.traces, &spots);
                grown(&mut s, |s| draw(s, self.tool, &spots, self.align, &self.settings)).ok()?;
            }
        }
        Some(s)
    }

    /// Draws the mirror image or the pattern that the tool is set to.
    fn repeat(&self, s: &mut Sketch, names: &Names) -> Result<(), String> {
        let set = &self.settings;
        let all = s.names(names);
        let size = |t: &String| evaluate(t, &all);
        let picked = &self.picked;
        match self.tool {
            Pen::Mirror => {
                let line = self.hot.filter(|c| s.curves.get(*c).is_some_and(|c| c.form.is_line())).ok_or("Click a straight line to mirror across.")?;
                s.mirror(picked, line)?;
            }
            Pen::Ring => {
                let angle = size(&set.angle)?.to_radians();
                let center = s.land(&self.traces, &[self.spot])[0];
                let center = s.place(center);
                s.ring(picked, center, set.count, angle)?;
            }
            Pen::Rows => {
                s.rows(picked, [set.count, set.count2], [DVec2::new(size(&set.gap)?, 0.0), DVec2::new(0.0, size(&set.gap2)?)])?;
            }
            _ => {}
        }
        Ok(())
    }

    /// Any curve that can be bent, close to the pointer.
    fn free_curve(&self, mm: f64) -> Option<Id> {
        let list = self.sketch.curves.iter().filter(|(id, c)| !is_built_in(*id) && !c.form.is_round() && !matches!(c.form, Form::Text { .. } | Form::Cast { .. }));
        let near = list.map(|(id, _)| (distance(&self.sketch, id, self.at).0, id)).min_by(|a, b| a.0.total_cmp(&b.0))?;
        (near.0 < 9.0 * mm).then_some(near.1)
    }

    /// Turns the freehand stroke into a smooth curve.
    fn finish_stroke(&mut self, mm: f64, names: &Names) -> Result<(), String> {
        let mut stroke = std::mem::take(&mut self.stroke);
        let (Some(first), end) = (self.spots.first().copied(), self.spot) else { return Ok(()) };
        self.stop();
        let length: f64 = stroke.windows(2).map(|w| w[0].distance(w[1])).sum();
        if length < 8.0 * mm {
            return Ok(());
        }
        let closed = self.at.distance(first.at) < 18.0 * mm && length > 60.0 * mm;
        if closed {
            // The end runs over the start, which would leave a kink.
            while stroke.len() > 8 && stroke[stroke.len() - 1].distance(first.at) < 14.0 * mm {
                stroke.pop();
            }
        }
        let few = fit(&stroke, self.settings.smooth.clamp(0.2, 50.0) * mm, closed);
        let mut spots: Vec<Spot> = few.into_iter().map(|at| Spot { at, snap: Snap::Free }).collect();
        spots[0] = first;
        if closed {
            spots.push(first);
        } else if end.snap != Snap::Free {
            *spots.last_mut().unwrap() = end;
        }
        let (traces, set) = (self.traces.clone(), self.settings.clone());
        self.edit(names, |s| {
            let spots = s.land(&traces, &spots);
            grown(s, |s| draw(s, Pen::Freehand, &spots, None, &set))
        })?;
        Ok(())
    }

    fn nearest_curve(&self) -> Option<Id> {
        let list = self.sketch.curves.iter().filter(|(id, c)| !is_built_in(*id) && (c.form.is_line() || c.form.is_round()));
        list.map(|(id, _)| (distance(&self.sketch, id, self.at).0, id)).min_by(|a, b| a.0.total_cmp(&b.0)).map(|c| c.1)
    }

    /// Changes the drawing and remembers how it was.
    fn edit<T>(&mut self, names: &Names, change: impl FnOnce(&mut Sketch) -> Result<T, String>) -> Result<T, String> {
        let before = self.sketch.clone();
        let value = self.sketch.attempt(names, change)?;
        if self.sketch != before {
            self.undo.push(before);
            self.redo.clear();
            self.update(names);
        }
        Ok(value)
    }

    fn stop(&mut self) {
        self.spots.clear();
        self.align = None;
    }

    /// Takes the places clicked so far and draws with them.
    fn complete(&mut self, names: &Names) -> Result<(), String> {
        let (tool, spots, align, set) = (self.tool, self.spots.clone(), self.align, self.settings.clone());
        let ends = matches!(spots.last().map(|s| s.snap), Some(Snap::Point(_)));
        self.stop();
        let traces = std::mem::take(&mut self.traces);
        let first = self.edit(names, |s| {
            let spots = s.land(&traces, &spots);
            grown(s, |s| draw(s, tool, &spots, align, &set))
        });
        self.traces = traces;
        let last = match first {
            Ok(last) => last,
            Err(e) => {
                // Without the extra constraints from snapping it may still work.
                let loose: Vec<Spot> =
                    spots.iter().map(|s| Spot { snap: if matches!(s.snap, Snap::Point(_)) { s.snap } else { Snap::Free }, ..*s }).collect();
                self.edit(names, |s| grown(s, |s| draw(s, tool, &loose, None, &set))).map_err(|_| e)?
            }
        };
        // Lines go on from where the last one ended, until they close.
        if let Some(p) = last.filter(|_| tool == Pen::Line && !ends) {
            self.spots = vec![Spot { at: self.sketch.at(p), snap: Snap::Point(p) }];
        }
        Ok(())
    }

    /// Finishes the thing being drawn with a typed size.
    fn typed(&mut self, text: &str, names: &Names) -> Result<(), String> {
        let all = self.sketch.names(names);
        let value = |t: &str| evaluate(t, &all).and_then(|v| if v > 0.0 { Ok(v) } else { Err("The size must be more than 0.".into()) });
        let Some(first) = self.spots.first().copied() else { return Ok(()) };
        let last = self.spots[self.spots.len() - 1];
        let way = (self.at - last.at).normalize_or(DVec2::X);
        let (tool, set, align) = (self.tool, self.settings.clone(), self.align);
        let mut spots = self.spots.clone();
        let traces = self.traces.clone();
        let free = |at| Spot { at, snap: Snap::Free };
        let newest = |s: &Sketch, round: bool| {
            s.curves.iter().filter(|(_, c)| if round { c.form.is_round() } else { c.form.is_line() }).map(|c| c.0).last().unwrap()
        };
        match (tool, spots.len()) {
            (Pen::Line, 1) | (Pen::Slot, 1) => {
                let way = match align {
                    Some(true) => DVec2::new(way.x.signum(), 0.0),
                    Some(false) => DVec2::new(0.0, way.y.signum()),
                    None => way,
                };
                let end = free(last.at + way * value(text)?);
                if tool == Pen::Slot {
                    self.spots.push(end);
                    return Ok(());
                }
                spots.push(end);
                let p = self.edit(names, |s| grown(s, |s| {
                    let spots = s.land(&traces, &spots);
                    let p = draw(s, tool, &spots, align, &set)?;
                    let (a, b) = s.ends(newest(s, false)).unwrap();
                    s.dimension(Link::Distance(a, b), text, DVec2::ZERO);
                    Ok(p)
                }))?;
                self.stop();
                if let Some(p) = p {
                    self.spots = vec![Spot { at: self.sketch.at(p), snap: Snap::Point(p) }];
                }
            }
            (Pen::Rectangle | Pen::RectangleAround, 1) => {
                let d = self.spot.at - first.at;
                let mut parts = text.splitn(2, [',', ';']);
                let (w, h) = (parts.next().unwrap_or("").trim(), parts.next().map(str::trim));
                let half = if tool == Pen::RectangleAround { 0.5 } else { 1.0 };
                let sign = |v: f64| if v < 0.0 { -1.0 } else { 1.0 };
                let x = value(w)? * half * sign(d.x);
                let y = match h {
                    Some(h) => value(h)? * half * sign(d.y),
                    None => d.y,
                };
                spots.push(free(first.at + DVec2::new(x, y)));
                self.edit(names, |s| grown(s, |s| {
                    let from: Vec<Id> = s.curves.iter().map(|c| c.0).collect();
                    let spots = s.land(&traces, &spots);
                    draw(s, tool, &spots, None, &set)?;
                    let lines: Vec<Id> = s.curves.iter().map(|c| c.0).filter(|c| !from.contains(c)).collect();
                    for (line, text) in [(lines[0], Some(w)), (lines[1], h)] {
                        if let Some(text) = text {
                            let (a, b) = s.ends(line).unwrap();
                            s.dimension(Link::Distance(a, b), text, DVec2::ZERO);
                        }
                    }
                    Ok(())
                }))?;
                self.stop();
            }
            (Pen::Circle | Pen::Polygon, 1) => {
                spots.push(free(first.at + way * value(text)? / 2.0));
                self.edit(names, |s| grown(s, |s| {
                    let spots = s.land(&traces, &spots);
                    draw(s, tool, &spots, None, &set)?;
                    let c = newest(s, true);
                    s.dimension(Link::Diameter(c), text, DVec2::ZERO);
                    Ok(())
                }))?;
                self.stop();
            }
            (Pen::Slot, 2) => {
                let d = (spots[1].at - spots[0].at).normalize_or(DVec2::X);
                spots.push(free(spots[0].at + d.perp() * value(text)? / 2.0));
                self.edit(names, |s| grown(s, |s| {
                    let spots = s.land(&traces, &spots);
                    draw(s, tool, &spots, None, &set)?;
                    let c = newest(s, true);
                    s.dimension(Link::Radius(c), format!("({text}) / 2"), DVec2::ZERO);
                    Ok(())
                }))?;
                self.stop();
            }
            _ => {}
        }
        Ok(())
    }

    /// What a typed number means now.
    fn value(&self) -> Option<&'static str> {
        match (self.tool, self.spots.len()) {
            (Pen::Line, 1) => Some("Length"),
            (Pen::Slot, 1) => Some("Distance between centers"),
            (Pen::Slot, 2) => Some("Slot width"),
            (Pen::Rectangle | Pen::RectangleAround, 1) => Some("Width, height"),
            (Pen::Circle | Pen::Polygon, 1) => Some("Diameter"),
            _ => None,
        }
    }

    fn press(&mut self, at: Vec2, mm: f64, names: &Names) -> Result<(), String> {
        let again = self.last_click.is_some_and(|(t, p)| t.elapsed() < Duration::from_millis(350) && p.distance(at) < 4.0);
        self.last_click = Some((Instant::now(), at));
        self.editing = None;
        match self.tool {
            Pen::Select => match self.under(mm) {
                Some(id) => self.drag = Some(Pull { id, from: self.at, start: at, moved: false, before: self.sketch.clone() }),
                None => {
                    // Going for an edge of a body adds to what is picked.
                    if self.edge_under(mm).is_none() {
                        self.picked.clear();
                    }
                    self.boxing = Some(self.at);
                }
            },
            Pen::Dimension => {
                // Edges of bodies can be measured to as well.
                if self.picked.len() < 2
                    && self.under(mm).is_none()
                    && let Some(i) = self.edge_under(mm)
                {
                    let t = self.traces[i].clone();
                    self.edit(names, |s| Ok(s.trace(&t)))?;
                }
                let hit = self.under(mm).filter(|id| !self.picked.contains(id) && self.picked.len() < 2);
                if let Some(id) = hit {
                    self.picked.push(id);
                    if self.sketch.dimension_for(&self.picked, self.at).is_none() && self.picked.len() == 2 {
                        self.picked = vec![id];
                    }
                } else if let Some(link) = self.sketch.dimension_for(&self.picked, self.at) {
                    let label = self.at - middle(&self.sketch, &link);
                    let before = self.sketch.clone();
                    let id = self.sketch.measure_new(link, label, names)?;
                    self.undo.push(before);
                    self.redo.clear();
                    self.picked.clear();
                    self.update(names);
                    let driven = self.sketch.rules.get(id).and_then(|r| r.size.as_ref()).is_some_and(|s| s.driven);
                    self.editing = Some(id).filter(|_| !driven);
                } else {
                    self.picked.clear();
                }
            }
            tool if picks(tool) && !self.chosen => match self.under(mm) {
                Some(id) if is_built_in(id) && !self.picked.is_empty() => {
                    // Axes cannot be copied, so this must be the next step.
                    self.chosen = true;
                    self.hot = Some(id);
                    self.place_copies(names)?;
                }
                Some(id) if self.sketch.curves.get(id).is_some() => match self.picked.iter().position(|p| *p == id) {
                    Some(i) => _ = self.picked.remove(i),
                    None => self.picked.push(id),
                },
                _ => self.boxing = Some(self.at),
            },
            Pen::Mirror | Pen::Ring => self.place_copies(names)?,
            Pen::Rows => {}
            // The second click of a double-click would take it out again.
            Pen::Project if again => {}
            Pen::Project => self.bring_in(names)?,
            Pen::Paste => {
                if let Some((cutting, anchor)) = self.paste.take() {
                    let by = self.spot.at - anchor;
                    let new = self.edit(names, |s| grown(s, |s| Ok(s.paste(&cutting, by))))?;
                    self.picked = new;
                }
                self.tool = Pen::Select;
            }
            Pen::Freehand => {
                self.spots = vec![self.spot];
                self.stroke = vec![self.spot.at];
            }
            Pen::AddPoint => {
                let at = self.at;
                let id = self.free_curve(mm).ok_or("Click a line or a free curve.")?;
                self.edit(names, |s| s.add_points(id, at))?;
            }
            Pen::Trim | Pen::Extend => {
                let at = self.at;
                let Some(id) = self.under_curve(mm) else { return Ok(()) };
                let trim = self.tool == Pen::Trim;
                self.edit(names, |s| s.at_images(id, at, |s, id, at| if trim { s.trim(id, at) } else { s.extend(id, at) }))?;
            }
            Pen::Round => {
                let Some(p) = self.under(mm).filter(|p| self.sketch.points.get(*p).is_some()) else {
                    return Err("Click a corner where two lines meet.".into());
                };
                let formula = self.settings.radius.clone();
                let radius = evaluate(&formula, &self.sketch.names(names))?;
                self.edit(names, |s| s.round_corners(p, radius, &formula))?;
            }
            Pen::Offset => {
                let (formula, at) = (self.settings.distance.clone(), self.at);
                let distance = evaluate(&formula, &self.sketch.names(names))?;
                let curve = self.nearest_curve().ok_or("Draw something to offset first.")?;
                self.edit(names, |s| grown(s, |s| s.offset(curve, distance, &formula, at)))?;
            }
            Pen::Spline | Pen::Control if again || self.spots.len() > 2 && self.spot.at == self.spots[0].at => {
                if !again {
                    self.spots.push(self.spot);
                }
                self.complete(names)?;
            }
            Pen::Line if again => self.stop(),
            _ => {
                self.spots.push(self.spot);
                if self.spots.len() >= needs(self.tool) {
                    self.complete(names)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn projects(&self) -> bool {
        self.tool == Pen::Project
    }

    /// Draws the edges that are aimed at. If all of them are there, they go.
    fn bring_in(&mut self, names: &Names) -> Result<(), String> {
        let aim = self.aim.clone().ok_or("Click an edge or a face of a body that was made before this sketch.")?;
        if aim.too_many {
            return Err("This face has more than 500 edges. Click the ones you need.".into());
        }
        let helper = self.settings.helper;
        // What was a helper can still become a line.
        let plain = |id: &Id| self.sketch.curves.get(*id).is_none_or(|k| helper || !k.construction);
        let old = self.sketch.brought(&aim.part, &aim.sources, &aim.to).filter(|l| l.iter().all(plain));
        if let Some(list) = old.as_ref().filter(|l| !l.is_empty()) {
            return self.edit(names, |s| {
                s.delete(list);
                Ok(())
            });
        }
        let look = |s: &Sketch| {
            let linked = aim.casts.iter().filter(|c| s.drawn_as(c).is_some_and(|id| s.is_linked(id))).count();
            (s.curves.clone(), s.points.0.len(), linked)
        };
        let before = look(&self.sketch);
        if old.is_none() {
            self.edit(names, |s| {
                aim.sources.iter().for_each(|from| _ = s.project(&aim.part, from, &aim.to, helper));
                Ok(())
            })?;
        }
        let free = |c: &ekcad_core::project::Cast| c.line().len() > 1 && self.sketch.drawn_as(c).is_some_and(|id| !self.sketch.is_linked(id));
        if aim.casts.iter().any(free) {
            return Err("A line you drew is already there and is held by its own constraints, so it does not follow the body. Delete it and click again.".into());
        }
        if before == look(&self.sketch) {
            return Err("This is drawn already, and belongs to other edges as well. To take it out, select the lines and delete them.".into());
        }
        Ok(())
    }

    /// Finishes a mirror image or a pattern.
    fn place_copies(&mut self, names: &Names) -> Result<(), String> {
        if self.picked.is_empty() {
            return Err("Pick what to copy first.".into());
        }
        let mut new = self.sketch.clone();
        self.repeat(&mut new, names)?;
        self.edit(names, |s| {
            *s = new;
            Ok(())
        })?;
        (self.tool, self.chosen) = (Pen::Select, false);
        self.picked.clear();
        Ok(())
    }

    /// Picks every curve that is completely inside the box. Without a box it
    /// was a click, which picks an edge of a body.
    fn finish_box(&mut self, mm: f64, names: &Names) {
        let Some(from) = self.boxing.take() else { return };
        if from.distance(self.at) <= 3.0 * mm {
            if self.tool != Pen::Select {
                return;
            }
            if let Some(i) = self.edge_under(mm) {
                let t = self.traces[i].clone();
                let line = self.edit(names, |s| Ok(s.trace(&t)));
                self.picked.extend(line.ok().flatten());
            }
            return;
        }
        let (lo, hi) = (from.min(self.at), from.max(self.at));
        let inside = |id: Id| {
            segs(&self.sketch, id).iter().flat_map(|g| g.flat()).all(|p| p.cmpge(lo).all() && p.cmple(hi).all())
        };
        self.picked = self.sketch.curves.iter().map(|c| c.0).filter(|id| !is_built_in(*id) && inside(*id)).collect();
    }

    /// The ends of the only picked line.
    fn picked_line(&self) -> Option<(DVec2, DVec2)> {
        let [id] = self.picked[..] else { return None };
        self.sketch.curves.get(id).filter(|c| c.form.is_line())?;
        let (a, b) = self.sketch.ends(id)?;
        Some((self.sketch.at(a), self.sketch.at(b)))
    }

    pub(super) fn can_undo(&self) -> (bool, bool) {
        (!self.undo.is_empty() || !self.spots.is_empty(), !self.redo.is_empty())
    }

    pub(super) fn camera(&self) -> Camera {
        self.camera
    }

    /// The straight edge of a body under the pointer.
    fn edge_under(&self, mm: f64) -> Option<usize> {
        let far = |t: &Trace| t.foot(self.at).map(|q| q.distance(self.at));
        let near = self.traces.iter().enumerate().filter_map(|(i, t)| Some((far(t)?, i))).filter(|t| t.0 < 7.0 * mm);
        near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|t| t.1)
    }

    fn under_curve(&self, mm: f64) -> Option<Id> {
        let c = self.nearest_curve()?;
        (distance(&self.sketch, c, self.at).0 < 9.0 * mm).then_some(c)
    }

    fn drag(&mut self, at: Vec2, grid: f64, names: &Names) {
        let Some(mut d) = self.drag.take() else { return };
        d.moved |= (at - d.start).length() > 3.0;
        if d.moved && !is_built_in(d.id) {
            let by = self.at - d.from;
            let Ok(values) = self.sketch.values(names) else { return };
            // Dragging one of several picked things moves all of them.
            let together: Vec<Id> = if self.picked.len() > 1 && self.picked.contains(&d.id) { self.picked.clone() } else { vec![] };
            let mut points: Vec<Id> = together
                .iter()
                .flat_map(|id| d.before.curves.get(*id).map_or(vec![*id], |c| c.form.points()))
                .filter(|p| !is_built_in(*p) && d.before.points.get(*p).is_some())
                .collect();
            points.sort();
            points.dedup();
            if !points.is_empty() {
                let mut by = by;
                if grid > 0.0 {
                    let base = d.before.at(points[0]);
                    by = ((base + by) / grid).round() * grid - base;
                }
                let to: Vec<(Id, DVec2)> = points.iter().map(|p| (*p, d.before.at(*p) + by)).collect();
                self.sketch.pull(&to, &points, &values);
                self.update(names);
                self.drag = Some(d);
                return;
            }
            if let Some(p) = d.before.points.get(d.id) {
                let mut to = *p + by;
                if grid > 0.0 {
                    to = (to / grid).round() * grid;
                }
                self.sketch.pull(&[(d.id, to)], &[d.id], &values);
            } else if let Some(Form::Circle { center, .. }) = d.before.curves.get(d.id).map(|c| &c.form) {
                let mut new = self.sketch.clone();
                let wanted = new.at(*center).distance(self.at).max(0.01);
                if let Some(Form::Circle { radius, .. }) = new.curves.get_mut(d.id).map(|c| &mut c.form) {
                    *radius = if grid > 0.0 { (wanted / grid).round().max(1.0) * grid } else { wanted };
                }
                if solve(&mut new, &values, &[d.id]).is_ok() {
                    self.sketch = new;
                }
            } else if let Some(c) = d.before.curves.get(d.id) {
                let to: Vec<(Id, DVec2)> = c.form.points().into_iter().map(|p| (p, d.before.at(p) + by)).collect();
                let held: Vec<Id> = to.iter().map(|t| t.0).collect();
                self.sketch.pull(&to, &held, &values);
            }
            self.update(names);
        }
        self.drag = Some(d);
    }

    fn release(&mut self, mm: f64, names: &Names) -> bool {
        let Some(d) = self.drag.take() else { return false };
        if !d.moved {
            match self.picked.iter().position(|p| *p == d.id) {
                Some(i) => _ = self.picked.remove(i),
                None => self.picked.push(d.id),
            }
            return false;
        }
        // A point dropped onto another one joins it.
        if self.sketch.points.get(d.id).is_some() && !is_built_in(d.id) {
            let own = self.sketch.at(d.id);
            let near = |(id, p): &(Id, &DVec2)| *id != d.id && (*id == ORIGIN || !is_built_in(*id)) && p.distance(own) < 6.0 * mm;
            let other = self.sketch.points.iter().find(near).map(|p| p.0);
            if let Some(other) = other
                && !self.sketch.joined(d.id, other)
            {
                let _ = self.sketch.attempt(names, |s| {
                    s.merge(other, d.id);
                    Ok(())
                });
            }
        }
        self.undo.push(d.before);
        self.redo.clear();
        self.update(names);
        true
    }
}

// ---- Dimensions on screen ----

/// The two ends a straight dimension spans, and the direction it is measured in.
fn span(s: &Sketch, link: &Link) -> Option<(DVec2, DVec2, DVec2)> {
    let line = |c: Id| s.ends(c).map(|(a, b)| (s.at(a), (s.at(b) - s.at(a)).normalize_or(DVec2::X)));
    let foot = |p: DVec2, (o, d): (DVec2, DVec2)| o + d * (p - o).dot(d);
    Some(match *link {
        Link::Distance(p, q) => (s.at(p), s.at(q), (s.at(q) - s.at(p)).normalize_or(DVec2::X)),
        Link::Across(p, q) => (s.at(p), s.at(q), DVec2::X),
        Link::Up(p, q) => (s.at(p), s.at(q), DVec2::Y),
        Link::ToLine(p, l) => {
            let l = line(l)?;
            (s.at(p), foot(s.at(p), l), l.1.perp())
        }
        Link::Gap(c, d) if s.form(c).is_line() => {
            let ((a, b), other) = (s.ends(c)?, line(d)?);
            let m = (s.at(a) + s.at(b)) / 2.0;
            (m, foot(m, other), other.1.perp())
        }
        _ => return None,
    })
}

fn corner(s: &Sketch, l: Id, m: Id) -> Option<(DVec2, DVec2, DVec2)> {
    let line = |c: Id| s.ends(c).map(|(a, b)| (s.at(a), (s.at(b) - s.at(a)).normalize_or(DVec2::X)));
    let ((o, u), (q, v)) = (line(l)?, line(m)?);
    let k = u.perp_dot(v);
    (k.abs() > 1e-9).then(|| (o + u * ((q - o).perp_dot(v) / k), u, v))
}

/// The place a label is measured from.
fn middle(s: &Sketch, link: &Link) -> DVec2 {
    if let Some((a, b, _)) = span(s, link) {
        return (a + b) / 2.0;
    }
    match *link {
        Link::Angle(l, m, _) => corner(s, l, m).map_or(DVec2::ZERO, |c| c.0),
        Link::Radius(c) | Link::Diameter(c) | Link::Gap(c, _) => s.round(c).map_or(DVec2::ZERO, |r| r.0),
        _ => DVec2::ZERO,
    }
}

/// The lines of a dimension and the place of its label.
fn sizing(s: &Sketch, link: &Link, label: DVec2, mm: f64) -> (Vec<[DVec2; 2]>, DVec2) {
    let unset = label.length() < 1e-9;
    if let Some((a, b, d)) = span(s, link) {
        let n = d.perp();
        let m = (a + b) / 2.0;
        // Without a place of its own, a label goes to the outer side.
        let all = s.points.iter().filter(|p| !is_built_in(p.0));
        let (sum, count) = all.fold((DVec2::ZERO, 0.0), |(s, n), (_, p)| (s + *p, n + 1.0));
        let away = if n.dot(m - sum / f64::max(count, 1.0)) < 0.0 { -1.0 } else { 1.0 };
        let l = if unset { m + n * away * 22.0 * mm } else { m + label };
        let (p, q) = (a + n * (l - a).dot(n), b + n * (l - b).dot(n));
        let on = p + d * (l - p).dot(d);
        let mut lines = vec![[a, p], [b, q], [p, q]];
        if (on - p).dot(q - p) < 0.0 || on.distance(p) > q.distance(p) {
            lines.push([if on.distance(p) < on.distance(q) { p } else { q }, on]);
        }
        // Little arrows at both ends.
        let way = (q - p).normalize_or(d) * 7.0 * mm;
        for (end, w) in [(p, way), (q, -way)] {
            lines.extend([[end, end + w + w.perp() * 0.35], [end, end + w - w.perp() * 0.35]]);
        }
        return (lines, on);
    }
    match *link {
        Link::Angle(l, m, flip) => {
            let Some((c, u, v)) = corner(s, l, m) else { return (vec![], DVec2::ZERO) };
            let v = if flip { -v } else { v };
            let half = (u + v).normalize_or(u.perp());
            let at = if unset { c + half * 34.0 * mm } else { c + label };
            let (u, v) = if (at - c).dot(half) < 0.0 { (-u, -v) } else { (u, v) };
            let (r, turn) = (at.distance(c), u.angle_to(v));
            let p = |i: usize| c + DVec2::from_angle(turn * i as f64 / 24.0).rotate(u) * r;
            let mut lines: Vec<_> = (0..24).map(|i| [p(i), p(i + 1)]).collect();
            lines.extend([[c, p(0)], [c, p(24)]]);
            (lines, at)
        }
        Link::Radius(c) | Link::Diameter(c) | Link::Gap(c, _) => {
            let Some((m, r)) = s.round(c) else { return (vec![], DVec2::ZERO) };
            let at = if unset { m + DVec2::new(0.8, 0.6) * (r + 24.0 * mm) } else { m + label };
            let d = (at - m).normalize_or(DVec2::X);
            let from = match *link {
                Link::Diameter(_) => m - d * r,
                Link::Gap(_, o) => m + d * s.round(o).map_or(0.0, |o| o.1),
                _ => m,
            };
            (vec![[from, m + d * r], [m + d * r, at]], at)
        }
        _ => (vec![], DVec2::ZERO),
    }
}

fn show(v: f64) -> String {
    let t = format!("{v:.2}");
    t.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn size_text(s: &Sketch, id: Id, link: &Link) -> String {
    let v = show(s.measure(link));
    let named = s.rules.get(id).and_then(|r| r.size.as_ref()).filter(|z| z.formula.contains(|c: char| c.is_alphabetic()) && !z.driven);
    let mark = if named.is_some() { "ƒ " } else { "" };
    match link {
        Link::Radius(_) => format!("{mark}R {v}"),
        Link::Diameter(_) => format!("{mark}Ø {v}"),
        Link::Angle(..) => format!("{mark}{v}°"),
        _ => format!("{mark}{v}"),
    }
}

/// The sign of a constraint, and whether it is always shown.
fn sign(link: &Link) -> (&'static str, bool) {
    match link {
        Link::Horizontal(..) => ("H", true),
        Link::Vertical(..) => ("V", true),
        Link::Parallel(..) => ("∥", true),
        Link::Perpendicular(..) => ("⊥", true),
        Link::Tangent(..) => ("T", true),
        Link::Equal(..) => ("=", true),
        Link::Concentric(..) => ("◎", true),
        Link::Fixed(..) => ("⚓︎", true),
        Link::Held(..) => ("⌖", false),
        Link::Midpoint(..) => ("△", true),
        Link::Symmetric(..) => ("⋈", false),
        Link::Turned(..) => ("↻", false),
        Link::Shifted(..) => ("⇉", false),
        _ => ("•", false),
    }
}

impl Engine {
    fn names(&self) -> Names {
        self.design.parameters.clone()
    }

    /// Starts a new sketch and looks at it from the front.
    pub(super) fn start_sketch(&mut self, on: On, plane: Placement) {
        self.finish_open();
        self.state.mode = Mode::Select;
        self.state.warning = None;
        (self.hot_face, self.spread) = (None, None);
        self.selection.clear();
        let before = self.snapshot();
        let name = {
            let used = self.design.steps.iter().filter(|s| matches!(s.op, Op::Sketch { .. })).count();
            format!("Sketch {}", used + 1)
        };
        let step = self.design.add(Op::Sketch { name, hidden: false, on, sketch: Sketch::default() }, vec![]);
        self.open = Some(features::Open { step, new: true, before });
        self.touch();
        self.enter_sketch(step, plane);
    }

    pub(super) fn edit_sketch(&mut self, step: StepId) {
        self.finish_open();
        let Some(Op::Sketch { on, .. }) = self.design.step(step).map(|s| &s.op) else { return };
        let last = match on {
            On::Plane(p) | On::Face { last: p, .. } | On::Work { last: p, .. } => *p,
        };
        let plane = self.shown.sketches.get(&step).map_or(last, |d| d.plane);
        self.open_step(step);
        self.enter_sketch(step, plane);
    }

    fn enter_sketch(&mut self, step: StepId, plane: Placement) {
        let Some(Op::Sketch { sketch, .. }) = self.design.step(step).map(|s| &s.op) else { return };
        let mut sketch = sketch.clone();
        // Bring it up to date with parameters and bodies that changed meanwhile.
        self.catch_up(&mut sketch, &plane);
        let _ = sketch.attempt(&self.names(), |_| Ok(()));
        let traces = self.traces(step, &plane);
        let mut s = Sketching::new(step, plane, sketch, self.camera, traces);
        s.update(&self.names());
        self.sketching = Some(s);
        self.look_at_sketch();
    }

    /// Edges that earlier steps have in this plane.
    fn traces(&self, step: StepId, plane: &Placement) -> Vec<Trace> {
        let before: Vec<_> = self.design.active().iter().take_while(|s| s.id != step).filter(|s| s.alive()).collect();
        let there = |id: BodyId| {
            before.iter().any(|s| s.id == id.0)
                && !before.iter().any(|s| s.inputs().contains(&id))
                && self.design.out(id).is_some_and(|o| !o.hidden && !o.removed)
        };
        let bodies = self.shown.bodies.iter().filter(|b| there(b.id));
        let own = match self.design.step(step).map(|s| &s.op) {
            Some(Op::Sketch { on: On::Face { body, face, .. }, .. }) => Some((*body, face)),
            _ => None,
        };
        bodies.flat_map(|b| traces(b.id, &b.part, &b.place, plane, own.filter(|o| o.0 == b.id).map(|o| o.1))).collect()
    }

    fn catch_up(&self, sketch: &mut Sketch, plane: &Placement) {
        sketch.catch_up(|f| self.shown.body(f.body).and_then(|b| f.find(&b.part, &b.place, plane)));
    }

    /// Goes along when the bodies under an open sketch have changed.
    pub(super) fn follow_bodies(&mut self) {
        let Some(s) = &self.sketching else { return };
        let Some(plane) = self.shown.sketches.get(&s.step).map(|d| d.plane) else { return };
        let (step, mut new) = (s.step, s.sketch.clone());
        self.catch_up(&mut new, &plane);
        let (traces, names) = (self.traces(step, &plane), self.names());
        let Some(s) = &mut self.sketching else { return };
        (s.plane, s.traces) = (plane, traces);
        if new != s.sketch && s.drag.is_none() && new.attempt(&names, |_| Ok(())).is_ok() {
            s.sketch = new;
            s.update(&names);
            self.store_sketch();
        }
    }

    fn look_at_sketch(&mut self) {
        let Some(s) = &self.sketching else { return };
        let normal = (s.plane.rot * DVec3::Z).as_vec3();
        let points: Vec<DVec2> = s.sketch.points.iter().filter(|p| !is_built_in(p.0)).map(|p| *p.1).chain(s.traces.iter().flat_map(|t| t.places.iter().map(|p| p.1))).collect();
        let (lo, hi) = (
            points.iter().copied().fold(DVec2::ZERO, DVec2::min),
            points.iter().copied().fold(DVec2::ZERO, DVec2::max),
        );
        let m = (lo + hi) / 2.0;
        let right = (s.plane.rot * DVec3::X).as_vec3();
        self.camera.face(normal, right);
        self.camera.target = s.plane.point(DVec3::new(m.x, m.y, 0.0)).as_vec3();
        self.camera.distance = ((hi - lo).length().max(60.0) * 2.2) as f32;
    }

    /// Puts the drawing into the design, so that saving and rebuilding see it.
    fn store_sketch(&mut self) {
        let Some(s) = &self.sketching else { return };
        let (step, new, plane) = (s.step, s.sketch.clone(), s.plane);
        if let Some(Op::Sketch { sketch, on, .. }) = self.design.step_mut(step).map(|s| &mut s.op)
            && *sketch != new
        {
            *sketch = new;
            if let On::Face { last, .. } = on {
                *last = plane;
            }
            self.touch();
        }
    }

    /// Leaves the sketch. Its camera position comes back.
    pub(super) fn close_sketch(&mut self) {
        self.store_sketch();
        if let Some(s) = self.sketching.take() {
            self.camera = s.camera;
        }
    }

    pub(super) fn sketch_undo(&mut self, forward: bool) {
        let names = self.names();
        let Some(s) = &mut self.sketching else { return };
        if !s.spots.is_empty() && !forward {
            return s.stop();
        }
        let from = if forward { &mut s.redo } else { &mut s.undo };
        if let Some(old) = from.pop() {
            let now = std::mem::replace(&mut s.sketch, old);
            if forward { s.undo.push(now) } else { s.redo.push(now) }
            s.update(&names);
            self.store_sketch();
        }
    }

    pub(super) fn set_picture(&mut self, new: ekcad_core::sketch::Picture) -> Result<(), String> {
        let names = self.names();
        let s = self.sketching.as_mut().ok_or("Open a sketch first.")?;
        s.edit(&names, |k| {
            k.picture = Some(new);
            Ok(())
        })?;
        self.store_sketch();
        Ok(())
    }

    /// Commands that only make sense while drawing.
    /// Adds a drawing that was read from a file, and picks it.
    pub(super) fn drawing_read(&mut self, import: &ekcad_core::import::Import) -> Result<(), String> {
        let names = self.names();
        let s = self.sketching.as_mut().ok_or("The sketch was closed before the drawing was read.")?;
        s.stop();
        s.tool = Pen::Select;
        (s.aim, self.spread) = (None, None);
        let mut added = vec![];
        s.edit(&names, |k| {
            added = ekcad_core::import::add_to(k, import)?;
            Ok(())
        })?;
        s.picked = added;
        self.store_sketch();
        Ok(())
    }

    pub(super) fn draw_with(&mut self, action: Draw) {
        let names = self.names();
        self.state.warning = None;
        self.state.notice = None;
        let Some(s) = &mut self.sketching else { return };
        let result: Result<(), String> = match action {
            Draw::Tool { tool } => {
                s.stop();
                (s.chosen, s.paste, s.aim) = (false, None, None);
                self.spread = None;
                s.stroke.clear();
                if picks(tool) {
                    // What is picked already is what will be copied.
                    s.picked.retain(|c| !is_built_in(*c) && s.sketch.curves.get(*c).is_some());
                    s.chosen = !s.picked.is_empty();
                } else if tool == Pen::Dimension && s.sketch.dimension_for(&s.picked, s.at).is_none() || !matches!(tool, Pen::Select | Pen::Dimension) {
                    s.picked.clear();
                }
                s.tool = tool;
                s.editing = None;
                Ok(())
            }
            Draw::Settings { settings } => {
                s.settings = settings;
                Ok(())
            }
            Draw::Enter => {
                if matches!(s.tool, Pen::Spline | Pen::Control) && s.spots.len() > 1 {
                    s.complete(&names)
                } else if picks(s.tool) && !s.picked.is_empty() {
                    let rows = s.tool == Pen::Rows;
                    s.chosen = true;
                    if rows { s.place_copies(&names) } else { Ok(()) }
                } else {
                    s.stop();
                    Ok(())
                }
            }
            Draw::Escape => {
                if s.editing.is_some() {
                    s.editing = None;
                } else if !s.spots.is_empty() {
                    s.stop();
                } else if s.tool != Pen::Select {
                    (s.chosen, s.paste) = (false, None);
                    s.tool = Pen::Select;
                    (s.aim, self.spread) = (None, None);
                    s.picked.clear();
                } else {
                    s.picked.clear();
                }
                Ok(())
            }
            Draw::Value { text } => s.typed(&text, &names),
            Draw::Constrain { key } => {
                let picked = s.picked.clone();
                let before = s.sketch.clone();
                s.sketch.constrain(&key, &picked, &names).map(|()| {
                    s.undo.push(before);
                    s.redo.clear();
                    s.picked.clear();
                    s.update(&names);
                })
            }
            Draw::Delete => {
                let picked = s.sketch.with_images(&std::mem::take(&mut s.picked));
                let changed = s.edit(&names, |k| {
                    k.delete(&picked);
                    Ok(())
                });
                s.sketch.refresh_driven(&names);
                s.update(&names);
                changed
            }
            Draw::Construction => {
                let picked = s.sketch.with_images(&s.picked);
                s.edit(&names, |k| {
                    let list: Vec<Id> = picked.into_iter().filter(|id| !is_built_in(*id) && k.curves.get(*id).is_some()).collect();
                    let on = !list.iter().all(|id| k.curves.get(*id).unwrap().construction);
                    list.iter().for_each(|id| k.curves.get_mut(*id).unwrap().construction = on);
                    Ok(())
                })
            }
            Draw::Unlink => {
                let picked = s.picked.clone();
                s.edit(&names, |k| {
                    k.unlink(&picked);
                    Ok(())
                })
            }
            Draw::Pick { id } => {
                match s.picked.iter().position(|p| *p == id) {
                    Some(i) => _ = s.picked.remove(i),
                    None => {
                        // Constraints and curves are not picked together.
                        let rule = s.sketch.rules.get(id).is_some();
                        s.picked.retain(|p| s.sketch.rules.get(*p).is_some() == rule);
                        s.picked.push(id);
                    }
                }
                Ok(())
            }
            Draw::EditSize { id } => {
                s.editing = id;
                let driven = id.and_then(|id| s.sketch.rules.get(id)?.size.as_ref()).is_some_and(|z| z.driven);
                if driven {
                    s.editing = None;
                    Err("Other constraints already decide this size, so it only shows the result.".into())
                } else {
                    Ok(())
                }
            }
            Draw::SetSize { id, formula } => {
                let before = s.sketch.clone();
                s.sketch.set_formula(id, &formula, &names).map(|()| {
                    s.editing = None;
                    if s.sketch != before {
                        s.undo.push(before);
                        s.redo.clear();
                        s.update(&names);
                    }
                })
            }
            Draw::MoveLabel { id, by } => {
                let mm = self.camera.mm_per_point(s.plane.point(DVec3::new(s.at.x, s.at.y, 0.0)).as_vec3(), self.gpu.area().size.as_vec2() / self.scale);
                if let Some(r) = s.sketch.rules.get(id).cloned() {
                    let at = sizing(&s.sketch, &r.link, r.size.as_ref().map_or(DVec2::ZERO, |z| z.label), mm as f64).1;
                    let to = at + DVec2::new(by[0], -by[1]) * mm as f64 - middle(&s.sketch, &r.link);
                    s.sketch.rules.get_mut(id).unwrap().size.as_mut().map(|z| z.label = to);
                }
                Ok(())
            }
            Draw::Copy | Draw::Cut => {
                let list: Vec<Id> = s.picked.iter().copied().filter(|i| !is_built_in(*i) && s.sketch.rules.get(*i).is_none()).collect();
                if !list.is_empty() {
                    self.sketch_clip = Some(s.sketch.cutting(&list, &names));
                    if matches!(action, Draw::Cut) {
                        return self.draw_with(Draw::Delete);
                    }
                }
                Ok(())
            }
            Draw::Paste => {
                if let Some(cutting) = self.sketch_clip.clone() {
                    s.stop();
                    s.picked.clear();
                    s.tool = Pen::Paste;
                    // Hold it by the point closest to its middle.
                    let own: Vec<DVec2> = cutting.points.iter().filter(|p| !is_built_in(p.0)).map(|p| *p.1).collect();
                    let (lo, hi) = own.iter().fold((DVec2::MAX, DVec2::MIN), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
                    let far = |p: &DVec2| p.distance((lo + hi) / 2.0);
                    let anchor = own.iter().copied().min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or_default();
                    s.paste = Some((cutting, anchor));
                }
                Ok(())
            }
            Draw::Symmetry { x, y, turns } => s.edit(&names, |k| {
                for (axis, on) in [(X_AXIS, x), (Y_AXIS, y)] {
                    k.symmetry.lines.retain(|l| *l != axis);
                    if on {
                        k.symmetry.lines.push(axis);
                    }
                }
                k.symmetry.turns = turns.clamp(1, 60);
                Ok(())
            }),
            Draw::SymmetryLine => {
                let lines: Vec<Id> = s.picked.iter().copied().filter(|l| s.sketch.curves.get(*l).is_some_and(|c| c.form.is_line())).collect();
                s.picked.clear();
                s.edit(&names, |k| {
                    if lines.is_empty() {
                        k.symmetry.lines.retain(|l| is_built_in(*l));
                    }
                    for l in lines {
                        if !k.symmetry.lines.contains(&l) {
                            k.symmetry.lines.push(l);
                        }
                    }
                    Ok(())
                })
            }
            Draw::SymmetryCenter => {
                let point = s.picked.iter().copied().find(|p| s.sketch.points.get(*p).is_some()).unwrap_or(ORIGIN);
                s.picked.clear();
                s.edit(&names, |k| {
                    k.symmetry.center = point;
                    Ok(())
                })
            }
            Draw::Symmetrize => {
                let all: Vec<Id> = s.sketch.curves.iter().map(|c| c.0).filter(|c| !is_built_in(*c)).collect();
                s.edit(&names, |k| k.symmetrize(&all)).map(|_| ())
            }
            Draw::Look => {
                self.look_at_sketch();
                return;
            }
            Draw::Picture { path } => {
                let result = self.put_picture(&path);
                self.state.warning = result.err();
                return;
            }
            Draw::SetPicture { width, opacity, by } => s.edit(&names, |k| {
                if let Some(p) = &mut k.picture {
                    p.width = width.filter(|w| *w > 0.0 && w.is_finite()).unwrap_or(p.width).min(10_000.0);
                    p.opacity = opacity.unwrap_or(p.opacity).clamp(0.05, 1.0);
                    p.at += by.map_or(DVec2::ZERO, DVec2::from);
                }
                Ok(())
            }),
            Draw::Calibrate { length } => {
                let line = s.picked_line();
                s.edit(&names, |k| {
                    let (a, b) = line.ok_or("Draw a line over something in the picture, then pick it.")?;
                    let p = k.picture.as_mut().ok_or("There is no picture.")?;
                    let by = length / a.distance(b);
                    if !(by > 0.0 && by.is_finite() && (0.1..=10_000.0).contains(&(p.width * by))) {
                        return Err("Enter a length above 0 mm.".into());
                    }
                    // What is under the start of the line stays there.
                    p.at = a + (p.at - a) * by;
                    p.width *= by;
                    Ok(())
                })
            }
            Draw::RemovePicture => s.edit(&names, |k| {
                k.picture = None;
                Ok(())
            }),
            Draw::Import { path } => {
                self.state.busy = Some("Importing".into());
                self.job(Job::Import { path, picture: None, why: Importing::Sketch });
                return;
            }
        };
        if let Err(e) = result {
            self.state.warning = Some(e);
        }
        self.store_sketch();
    }

    /// Takes over a sketch whose formulas changed from outside.
    pub(super) fn reload_sketch(&mut self) {
        let names = self.names();
        let Some(step) = self.sketching.as_ref().map(|s| s.step) else { return };
        let Some(Op::Sketch { sketch, .. }) = self.design.step(step).map(|s| &s.op) else { return };
        let new = sketch.clone();
        if let Some(s) = &mut self.sketching {
            // Earlier states may use names that no longer exist.
            s.undo.clear();
            s.redo.clear();
            s.sketch = new;
            if let Err(e) = s.sketch.attempt(&names, |_| Ok(())) {
                self.state.warning = Some(e);
            }
            s.update(&names);
        }
        self.store_sketch();
    }

    fn on_plane(&self, plane: &Placement, at: Vec2) -> Option<DVec2> {
        let (eye, ray) = self.ray(at);
        Some(plane.inverse().point(meet(eye, ray, plane.pos, plane.rot * DVec3::Z)?).truncate())
    }

    /// Pointer events that belong to the drawing. False leaves them to the view.
    /// A right-click ends what is being drawn and picks what is there.
    pub(super) fn pick_drawn(&mut self, at: Vec2) {
        let Some(plane) = self.sketching.as_ref().map(|s| s.plane) else { return };
        let place = self.on_plane(&plane, at);
        let size = self.view_size();
        let Some(s) = &mut self.sketching else { return };
        s.at = place.unwrap_or(s.at);
        let mm = self.camera.mm_per_point(plane.point(DVec3::new(s.at.x, s.at.y, 0.0)).as_vec3(), size) as f64;
        if s.tool != Pen::Select {
            s.stop();
            (s.tool, s.editing, s.paste, s.aim) = (Pen::Select, None, None, None);
            self.spread = None;
            s.stroke.clear();
        }
        match s.under(mm) {
            Some(id) if s.picked.contains(&id) => {}
            Some(id) => s.picked = vec![id],
            None => s.picked.clear(),
        }
    }

    pub(super) fn sketch_point(&mut self, phase: Phase, at: Vec2, button: u8) -> bool {
        let names = self.names();
        let (grid, size) = (self.state.grid, self.view_size());
        if self.sketching.as_ref().is_some_and(|s| s.projects()) && phase != Phase::Up {
            self.find_aim(at);
        }
        let Some(plane) = self.sketching.as_ref().map(|s| s.plane) else { return false };
        let place = self.on_plane(&plane, at);
        let Some(s) = &mut self.sketching else { return false };
        if let Some(p) = place {
            s.at = p;
        }
        let mm = self.camera.mm_per_point(plane.point(DVec3::new(s.at.x, s.at.y, 0.0)).as_vec3(), size) as f64;
        match phase {
            Phase::Down if button == 0 => {
                self.state.warning = None;
                self.state.notice = None;
                s.snap(mm, grid);
                if let Err(e) = s.press(at, mm, &names) {
                    self.state.warning = Some(e);
                }
                s.snap(mm, grid);
                self.store_sketch();
                true
            }
            Phase::Move if s.drag.is_some() => {
                s.drag(at, grid, &names);
                if s.drag.as_ref().is_some_and(|d| d.moved && s.linked.contains(&d.id)) {
                    self.state.notice = Some("This follows a body. Unlink it to move it.".into());
                }
                true
            }
            Phase::Move if !s.stroke.is_empty() => {
                if s.stroke.last().is_some_and(|l| l.distance(s.at) > 1.5 * mm) {
                    s.stroke.push(s.at);
                }
                s.snap(mm, 0.0);
                true
            }
            Phase::Up if !s.stroke.is_empty() => {
                if let Err(e) = s.finish_stroke(mm, &names) {
                    self.state.warning = Some(e);
                }
                self.store_sketch();
                true
            }
            Phase::Move if s.boxing.is_some() => true,
            Phase::Up if s.boxing.is_some() => {
                s.finish_box(mm, &names);
                self.store_sketch();
                true
            }
            Phase::Up if s.drag.is_some() => {
                if s.release(mm, &names) {
                    self.store_sketch();
                }
                true
            }
            Phase::Leave => {
                (s.hot, s.aim) = (None, None);
                self.spread = None;
                true
            }
            _ => {
                s.snap(mm, grid);
                s.hot = match s.tool {
                    Pen::Select | Pen::Dimension | Pen::Round => s.under(mm),
                    tool if picks(tool) => s.under(mm).filter(|c| tool == Pen::Ring || s.sketch.curves.get(*c).is_some()),
                    Pen::AddPoint => s.free_curve(mm),
                    Pen::Trim | Pen::Extend => s.under_curve(mm),
                    Pen::Offset => s.nearest_curve(),
                    _ => None,
                };
                false
            }
        }
    }

    pub(super) fn sketch_state(&self) -> Option<SketchState> {
        let s = self.sketching.as_ref()?;
        let size = self.view_size();
        let screen = |p: DVec2| self.camera.project(s.plane.point(DVec3::new(p.x, p.y, 0.0)).as_vec3(), size);
        let mm = self.camera.mm_per_point(s.plane.pos.as_vec3(), size) as f64;
        let mut labels = Vec::new();
        let mut taken: HashMap<(i64, i64), i32> = HashMap::new();
        let mut put = |id: Id, kind, text: String, at: DVec2, driven: bool, stack: bool| {
            let Some(p) = screen(at).filter(|p| p.x > -50.0 && p.y > -50.0 && p.x < size.x + 50.0 && p.y < size.y + 50.0) else { return };
            // Several signs at the same place stand side by side.
            let n = taken.entry(((at.x * 100.0) as i64, (at.y * 100.0) as i64)).or_default();
            let shift = if stack { *n * 18 } else { 0 };
            *n += stack as i32;
            let picked = s.picked.contains(&id) || s.hot == Some(id);
            labels.push(Label { id, kind, text, x: p.x.round() as i32 + shift, y: p.y.round() as i32, picked, driven });
        };
        let sketch = &s.sketch;
        // Copies are always equal, so that sign says nothing new there.
        let copies: HashSet<(Id, Id)> = sketch
            .rules
            .iter()
            .filter_map(|(_, r)| match r.link {
                Link::Symmetric(p, q, _) | Link::Turned(p, q, ..) | Link::Shifted(p, q, _) => Some((p, q)),
                _ => None,
            })
            .collect();
        let copied = |c: Id, d: Id| {
            let (c, d) = (sketch.form(c).points(), sketch.form(d).points());
            c.iter().any(|p| d.iter().any(|q| copies.contains(&(*p, *q)) || copies.contains(&(*q, *p))))
        };
        for (id, r) in sketch.rules.iter() {
            if let Some(z) = r.size.as_ref() {
                if !z.hidden {
                    put(id, "size", size_text(sketch, id, &r.link), sizing(sketch, &r.link, z.label, mm).1, z.driven, false);
                }
                continue;
            }
            let (text, always) = if sketch.is_following(id) { ("⌖", false) } else { sign(&r.link) };
            let always = always && !matches!(r.link, Link::Equal(c, d) if copied(c, d));
            let about: Vec<Id> = r.link.points().into_iter().chain(r.link.curves()).collect();
            if !always && !about.iter().any(|a| s.picked.contains(a)) && !s.picked.contains(&id) {
                continue;
            }
            let curves = r.link.curves();
            let points = r.link.points();
            let mut places: Vec<DVec2> = Vec::new();
            if !points.is_empty() {
                places.push(points.iter().map(|p| sketch.at(*p)).sum::<DVec2>() / points.len() as f64);
            } else {
                places.extend(curves.iter().filter(|c| !is_built_in(**c)).filter_map(|c| segs(sketch, *c).first().map(|g| g.point(0.5))));
                places.truncate(if matches!(r.link, Link::Tangent(..)) { 1 } else { 2 });
            }
            for p in places {
                put(id, "rule", text.into(), p, false, true);
            }
        }
        if s.tool == Pen::Dimension
            && let Some(link) = sketch.dimension_for(&s.picked, s.at)
        {
            put(0, "hint", size_text(sketch, 0, &link), s.at, false, false);
        }
        if let (Some(first), Some(_)) = (s.spots.last(), s.value()) {
            let d = s.spot.at - first.at;
            let text = match (s.tool, s.spots.len()) {
                (Pen::Rectangle, _) => format!("{} × {}", show(d.x.abs()), show(d.y.abs())),
                (Pen::RectangleAround, _) => format!("{} × {}", show(d.x.abs() * 2.0), show(d.y.abs() * 2.0)),
                (Pen::Circle | Pen::Polygon, _) => format!("Ø {}", show(d.length() * 2.0)),
                (Pen::Slot, 2) => {
                    let way = (s.spots[1].at - s.spots[0].at).normalize_or(DVec2::X);
                    show(way.perp_dot(s.spot.at - s.spots[0].at).abs() * 2.0)
                }
                _ => format!("{}  {}°", show(d.length()), show(d.to_angle().to_degrees())),
            };
            put(0, "hint", text, s.spot.at, false, false);
        }
        // Signs make way for sizes. They are drawn a little to the lower right of their place.
        let sizes: Vec<(i32, i32)> = labels.iter().filter(|l| l.kind == "size").map(|l| (l.x, l.y)).collect();
        for l in labels.iter_mut().filter(|l| l.kind == "rule") {
            while sizes.iter().any(|s| (l.x + 14 - s.0).abs() < 30 && (l.y + 14 - s.1).abs() < 20) {
                l.x -= 10;
            }
        }
        let curves: Vec<bool> = s.picked.iter().filter(|c| !is_built_in(**c)).filter_map(|c| Some(sketch.curves.get(*c)?.construction)).collect();
        let hint = match (s.tool, s.spots.len()) {
            (Pen::Select, _) if s.picked.is_empty() => "Click points and curves to select them, or drag them. Then choose a constraint.",
            (Pen::Select, _) => "Click more to add to the selection, or empty space to clear it.",
            (Pen::Line, 0) => "Click where the line starts.",
            (Pen::Line, _) => "Click the next point, or type a length. Esc or a double-click ends the line.",
            (Pen::Rectangle, 0) => "Click the first corner.",
            (Pen::Rectangle, _) | (Pen::RectangleAround, 1) => "Click the opposite corner, or type width, height.",
            (Pen::RectangleAround | Pen::Circle | Pen::Polygon, 0) => "Click the center.",
            (Pen::Circle | Pen::Polygon, _) => "Click to set the size, or type a diameter.",
            (Pen::Arc, 0) => "Click where the arc starts.",
            (Pen::Arc, 1) => "Click where the arc ends.",
            (Pen::Arc, _) => "Click a point the arc passes through.",
            (Pen::Slot, 0) => "Click the center of the first end.",
            (Pen::Slot, 1) => "Click the center of the other end, or type the distance.",
            (Pen::Slot, _) => "Click to set the width, or type it.",
            (Pen::Spline, 0) => "Click the points the curve passes through.",
            (Pen::Spline, _) => "Keep clicking. Return or a double-click ends the curve, the first point closes it.",
            (Pen::Text, _) => "Click where the middle of the text goes.",
            (Pen::Point, _) => "Click to place a point.",
            (Pen::Dimension, _) if s.picked.is_empty() => "Click a curve or two things to measure between.",
            (Pen::Dimension, _) => "Click empty space to place the size, or a second thing to measure to.",
            (Pen::Trim, _) => "Click the part of a line you want gone.",
            (Pen::Extend, _) => "Click near the end of a line to lengthen it up to the next one.",
            (Pen::Round, _) => "Click a corner between two lines.",
            (Pen::Freehand, _) => "Press and draw. End near the start to close the curve.",
            (Pen::Control, 0) => "Click points that pull the curve toward them.",
            (Pen::Control, _) => "Keep clicking. Return or a double-click ends the curve, the first point closes it.",
            (Pen::AddPoint, _) => "Click a line or a free curve to add a point to pull on.",
            (Pen::Mirror, _) if s.chosen => "Click the line to mirror across. The axes work too.",
            (Pen::Ring, _) if s.chosen => "Click the point to go around.",
            (Pen::Rows, _) if s.chosen => "Set the numbers on the left, then press Return.",
            (Pen::Mirror | Pen::Ring | Pen::Rows, _) => "Click or box-select the curves to copy, then press Return.",
            (Pen::Paste, _) => "Click where it goes.",
            (Pen::Project, _) => "Click an edge or a face of a body. Click again to take it out.",
            (Pen::Offset, _) => "Move to the side you want, then click.",
            _ => "",
        };
        Some(SketchState {
            step: s.step,
            name: features::sketch_name(&self.design, s.step),
            tool: s.tool,
            settings: s.settings.clone(),
            left: s.freedom.left,
            areas: s.outline.regions.len(),
            picked: s.picked.len(),
            linked: s.picked.iter().filter(|c| sketch.is_linked(**c)).count(),
            options: sketch.options(&s.picked).into_iter().map(|o| o.0).collect(),
            construction: (!curves.is_empty()).then(|| curves.iter().all(|c| *c)),
            editing: s.editing.and_then(|id| Some((id, sketch.rules.get(id)?.size.as_ref()?.formula.clone()))),
            labels,
            hint,
            value: s.value(),
            chosen: s.chosen,
            can_paste: self.sketch_clip.is_some(),
            picture: s.sketch.picture.map(|p| (p.width, p.opacity)),
            picked_length: s.picked_line().map(|(a, b)| a.distance(b)),
            symmetry: {
                let y = &sketch.symmetry;
                Mirrors {
                    x: y.lines.contains(&X_AXIS),
                    y: y.lines.contains(&Y_AXIS),
                    others: y.lines.iter().filter(|l| !is_built_in(**l)).count(),
                    turns: y.turns,
                    own_center: y.center != ORIGIN,
                    can_line: s.picked.iter().any(|l| sketch.curves.get(*l).is_some_and(|c| c.form.is_line())),
                    can_center: s.picked.iter().any(|p| sketch.points.get(*p).is_some()),
                }
            },
        })
    }

    pub(super) fn draw_sketch(&self, f: &mut Frame) {
        let Some(s) = &self.sketching else { return };
        let size = self.view_size();
        let mm = self.camera.mm_per_point(s.plane.pos.as_vec3(), size) as f64;
        // A grid that stays readable at every zoom.
        let step = [1.0, 5.0, 10.0, 50.0].into_iter().find(|g| g / mm > 12.0).unwrap_or(100.0);
        let lifted = Placement { pos: s.plane.point(DVec3::Z * 0.05), ..s.plane };
        handles::grid(&mut f.lines, &lifted, 40, step, [110, 118, 132, 130], [90, 96, 106, 55]);
        for r in &s.outline.regions {
            for t in &r.fill {
                for p in t {
                    let position = s.plane.point(DVec3::new(p.x, p.y, 0.0)).as_vec3();
                    f.marks.push(GpuVertex { position, normal: Vec3::Z, color: [96, 150, 230, 46] });
                }
            }
        }
        let names = self.design.parameters.clone();
        let mut ink = Ink { camera: &self.camera, size, plane: s.plane, out: &mut f.marks };
        ink.curve(&s.sketch, X_AXIS, 1.2, [200, 84, 78, 170]);
        ink.curve(&s.sketch, Y_AXIS, 1.2, [92, 176, 96, 170]);
        // What everything drawn is repeated by.
        let y = &s.sketch.symmetry;
        const PINK: Rgba = [232, 120, 200, 200];
        for l in &y.lines {
            if let Some((a, b)) = s.sketch.ends(*l) {
                let (a, b) = (s.sketch.at(a), s.sketch.at(b));
                let d = (b - a).normalize_or(DVec2::X) * 200.0;
                let line = [ink.world((a + b) / 2.0 - d), ink.world((a + b) / 2.0 + d)];
                ink.dashes(&line, 1.6, PINK);
            }
        }
        if y.turns > 1 {
            let c = s.sketch.at(y.center);
            for i in 0..y.turns {
                let d = DVec2::from_angle(std::f64::consts::TAU * i as f64 / y.turns as f64);
                let ray = [ink.world(c), ink.world(c + d * 200.0)];
                ink.dashes(&ray, 1.0, [232, 120, 200, 110]);
            }
        }
        if s.stroke.len() > 1 {
            for k in 0..s.sketch.places(s.stroke[0]).len() {
                let path: Vec<Vec3> = s.stroke.iter().filter_map(|p| s.sketch.places(*p).get(k).map(|p| ink.world(*p))).collect();
                ink.path(&path, 1.8, ORANGE);
            }
        }
        let drawing = s.tool == Pen::Offset || s.tool == Pen::Paste || picks(s.tool) && s.chosen || !s.spots.is_empty() && s.stroke.is_empty();
        let new = if drawing { s.preview(&names) } else { None };
        if let Some(new) = &new {
            for (id, _) in new.curves.iter().filter(|(id, _)| s.sketch.curves.get(*id).is_none()) {
                ink.curve(new, id, 1.8, ORANGE);
            }
        }
        let k = &s.sketch;
        let settled = |id: Id| {
            let points = k.form(id).points().iter().all(|p| s.freedom.settled.contains(p));
            points && (!matches!(k.form(id), Form::Circle { .. }) || s.freedom.settled.contains(&id))
        };
        for (id, c) in k.curves.iter() {
            let picked = s.picked.contains(&id);
            if is_built_in(id) && !picked && s.hot != Some(id) {
                continue;
            }
            let color = match () {
                _ if picked => ORANGE,
                _ if s.hot == Some(id) => HOT,
                _ if c.construction => HELPER,
                _ if s.linked.contains(&id) => LINKED,
                _ if settled(id) => SETTLED,
                _ => FREE,
            };
            ink.curve(k, id, if picked { 2.8 } else { 1.8 }, color);
            if let Form::Control { points, closed } = &c.form {
                let mut legs: Vec<Vec3> = points.iter().map(|p| ink.world(k.at(*p))).collect();
                if *closed {
                    legs.push(legs[0]);
                }
                ink.dashes(&legs, 0.8, [150, 156, 170, 170]);
            }
        }
        for (id, p) in k.points.iter().filter(|(id, _)| *id == ORIGIN || !is_built_in(*id)) {
            let color = match () {
                _ if s.picked.contains(&id) => ORANGE,
                _ if s.hot == Some(id) => HOT,
                _ if s.freedom.settled.contains(&id) => SETTLED,
                _ => FREE,
            };
            let at = ink.world(*p);
            ink.dot(at, if s.picked.contains(&id) || s.hot == Some(id) { 8.0 } else { 5.5 }, color);
        }
        let show = |ink: &mut Ink, link: &Link, label: DVec2, color: Rgba| {
            for [a, b] in sizing(k, link, label, mm).0 {
                let (a, b) = (ink.world(a), ink.world(b));
                ink.stroke(a, b, 1.0, color);
            }
        };
        for (id, r) in k.rules.iter() {
            if let Some(z) = r.size.as_ref().filter(|z| !z.hidden) {
                let color = if s.picked.contains(&id) { ORANGE } else if z.driven { HELPER } else { SIZE_COLOR };
                show(&mut ink, &r.link, z.label, color);
            }
        }
        if s.tool == Pen::Dimension
            && let Some(link) = k.dimension_for(&s.picked, s.at)
        {
            show(&mut ink, &link, s.at - middle(k, &link), ORANGE);
        }
        if (s.tool == Pen::Dimension && s.picked.len() < 2 || s.tool == Pen::Select && s.boxing.is_none() && s.drag.is_none())
            && s.hot.is_none()
            && let Some(i) = s.edge_under(mm)
        {
            let ends = [s.traces[i].places[0].1, s.traces[i].places[1].1].map(|p| ink.world(p));
            ink.path(&ends, 2.8, HOT);
        }
        if let Some(from) = s.boxing {
            let c = [from, DVec2::new(s.at.x, from.y), s.at, DVec2::new(from.x, s.at.y), from].map(|p| ink.world(p));
            ink.path(&c, 1.2, ORANGE);
        }
        if !matches!(s.tool, Pen::Select | Pen::Dimension | Pen::Trim | Pen::Extend | Pen::Round | Pen::Offset | Pen::AddPoint | Pen::Mirror | Pen::Rows | Pen::Project)
            && (s.tool != Pen::Ring || s.chosen)
        {
            let at = ink.world(s.spot.at);
            ink.dot(at, if s.spot.snap == Snap::Free { 5.0 } else { 9.0 }, ORANGE);
        }
    }
}

/// What the interface can ask for while drawing.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Draw {
    Tool { tool: Pen },
    Settings { settings: Settings },
    Enter,
    Escape,
    /// A size typed while drawing.
    Value { text: String },
    Constrain { key: String },
    Delete,
    Construction,
    /// Lets the picked things go from the body they follow.
    Unlink,
    Pick { id: Id },
    EditSize { id: Option<Id> },
    SetSize { id: Id, formula: String },
    MoveLabel { id: Id, by: [f64; 2] },
    Copy,
    Cut,
    Paste,
    /// Mirrors everything drawn from now on across the axes, and turns it.
    Symmetry { x: bool, y: bool, turns: u32 },
    /// Adds the picked lines as mirrors. With nothing picked, only the axes stay.
    SymmetryLine,
    /// Turns around the picked point, or the origin.
    SymmetryCenter,
    /// Repeats what was drawn before.
    Symmetrize,
    /// Turns the view back to the drawing.
    Look,
    /// Adds an SVG or DXF drawing.
    Import { path: std::path::PathBuf },
    /// Puts a photo or drawing behind the sketch.
    Picture { path: std::path::PathBuf },
    SetPicture { width: Option<f64>, opacity: Option<f64>, by: Option<[f64; 2]> },
    /// The picked line is this long in reality: resizes the picture.
    Calibrate { length: f64 },
    RemovePicture,
}
