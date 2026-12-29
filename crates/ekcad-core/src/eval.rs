//! Works out the bodies of a design. Results are remembered, so an edit only
//! rebuilds what depends on it. A step that fails keeps its last good result.

use crate::design::{BodyId, Copies, Design, Hinge, On, Op, Side, Step, StepId, WorkPlane};
use crate::feature::{self, Drawing, Join};
use crate::formula::{Names, evaluate};
use crate::follow::Follow;
use crate::geom::{Combine, FaceRef, Part, Placed, Placement, combine, split};
use crate::mesh::{Aabb, SculptMesh};
use crate::remesh::{remesh, voxel_for_triangles};
use crate::outline::Outline;
use crate::sign;
use crate::sketch::Sketch;
use crate::solve::{Freedom, freedom, solve};
use crate::transfer::transfer;
use glam::{DMat3, DQuat, DVec3, Vec3};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

#[derive(Clone)]
pub struct Body {
    pub id: BodyId,
    pub part: Arc<Part>,
    /// Where it is in the world.
    pub place: Placement,
    /// The share of `place` that comes from the body it was made from.
    pub base: Placement,
    pub hole: bool,
    /// Used up by a later step, so not part of the finished design.
    pub used: bool,
}

impl Body {
    pub fn placed(&self) -> Placed {
        Placed { part: self.part.clone(), place: self.place }
    }
}

/// What one step made.
#[derive(Clone)]
pub struct Made {
    /// Fingerprint of everything that went into it.
    pub key: u64,
    pub parts: Vec<Arc<Part>>,
    pub base: Placement,
    /// Where each part is within `base`. Empty if they are all at its origin.
    pub spots: Vec<Placement>,
    pub note: Option<String>,
    /// The flat layout, if it is a sign.
    pub sign: Option<Arc<sign::Layout>>,
    /// What there is to know about a track.
    pub track: Option<Arc<TrackFacts>>,
    pub case: Option<Arc<crate::case::Facts>>,
    pub head: Option<Arc<crate::heads::Facts>>,
    pub map: Option<Arc<crate::maps::Facts>>,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackFacts {
    pub notes: Vec<crate::track::Note>,
    pub rows: Vec<crate::rails::Row>,
}

#[derive(Clone, Default)]
pub struct Evaluated {
    pub bodies: Vec<Body>,
    pub sketches: HashMap<StepId, Arc<Drawing>>,
    pub planes: HashMap<StepId, Placement>,
    pub signs: HashMap<StepId, Arc<sign::Layout>>,
    pub tracks: HashMap<StepId, Arc<TrackFacts>>,
    pub cases: HashMap<StepId, Arc<crate::case::Facts>>,
    pub heads: HashMap<StepId, Arc<crate::heads::Facts>>,
    pub maps: HashMap<StepId, Arc<crate::maps::Facts>>,
    /// Steps that failed, and why. Their last good result is still in use.
    pub problems: HashMap<StepId, String>,
    /// Things worth knowing that did not stop a step.
    pub notes: HashMap<StepId, String>,
}

impl Evaluated {
    pub fn body(&self, id: BodyId) -> Option<&Body> {
        self.bodies.iter().find(|b| b.id == id)
    }
}

#[derive(Default)]
pub struct Evaluator {
    cache: HashMap<u64, Made>,
    /// The heads in it, the newest last. Each one takes tens of megabytes.
    heads: Vec<u64>,
    /// The same for molecules, which can be as large.
    molecules: Vec<u64>,
    /// The last good result of each step, for when it fails.
    pub last: HashMap<StepId, Made>,
    /// The newest good state of each sketch.
    drawings: HashMap<StepId, Arc<Drawing>>,
    /// Where the plane of each step was last found.
    planes: HashMap<StepId, Placement>,
}

/// Undo often returns to earlier shapes, so keep more than the current design needs.
const KEEP: usize = 400;
/// How many heads are kept that are not in the design any more. Their shapes are kept elsewhere
/// too, so going back to one is quick.
const KEEP_HEADS: usize = 3;
/// The same for molecules. An older one is built again.
const KEEP_MOLECULES: usize = 5;

impl Evaluator {
    pub fn with(last: HashMap<StepId, Made>) -> Self {
        Self { cache: last.values().filter(|m| !m.parts.is_empty()).map(|m| (m.key, m.clone())).collect(), last, ..Default::default() }
    }

    pub fn run(&mut self, design: &Design) -> Evaluated {
        self.run_until(design, &|_, _| false).expect("nothing stops it")
    }

    /// Asks before every step, with its number and how many there are, whether
    /// to stop. What was finished by then is remembered.
    pub fn run_until(&mut self, design: &Design, stop: &dyn Fn(usize, usize) -> bool) -> Option<Evaluated> {
        let mut out = Evaluated::default();
        let mut keys: HashMap<StepId, u64> = HashMap::new();
        let count = design.active().len();
        for (n, step) in design.active().iter().enumerate().filter(|(_, s)| s.alive()) {
            if stop(n, count) {
                return None;
            }
            if let Op::Sketch { on, sketch, .. } = &step.op {
                let drawing = self.draw(step.id, on, sketch, &design.parameters, &mut out);
                keys.insert(step.id, drawing.key);
                out.sketches.insert(step.id, drawing);
                continue;
            }
            if let Op::Voronoi { source, cells, .. } = &step.op {
                if let Some(drawing) = self.pattern(step.id, source.as_ref(), cells, &design.parameters, &mut out) {
                    keys.insert(step.id, drawing.key);
                    out.sketches.insert(step.id, drawing);
                }
                continue;
            }
            if let Op::Plane { plane, .. } = &step.op {
                let base = self.spot(step.id, &plane.on, &mut out);
                let values = step.op.formulas().into_iter().map(|f| evaluate(f, &design.parameters)).collect::<Result<Vec<_>, _>>();
                let spot = match values.and_then(|v| work_plane(plane, &base, &v, &out.bodies)) {
                    Ok(p) => p,
                    Err(e) => {
                        out.problems.insert(step.id, e);
                        base
                    }
                };
                out.planes.insert(step.id, spot);
                continue;
            }
            if step.suppressed {
                // The body it would have changed goes on in its place.
                let before = step.op.passes().and_then(|id| out.bodies.iter_mut().find(|b| b.id == id));
                if let (Some(b), Some(o)) = (before, step.outs.first().filter(|o| !o.removed)) {
                    b.used = true;
                    let body = Body { id: BodyId(step.id, 0), place: o.place.then(&b.place), base: b.place, hole: o.hole, used: false, part: b.part.clone() };
                    keys.get(&b.id.0).copied().map(|k| keys.insert(step.id, k));
                    out.bodies.push(body);
                }
                continue;
            }
            let mut inputs = Vec::new();
            let mut missing = false;
            for id in step.inputs() {
                match out.bodies.iter().find(|b| b.id == id) {
                    Some(b) => inputs.push(b.clone()),
                    // Suppressing one member of a group just leaves it out.
                    None => missing |= !matches!(step.op, Op::Combine { .. }),
                }
            }
            let base = match &step.op {
                Op::Sculpt { .. } | Op::ByColor { .. } | Op::Pieces { .. } => inputs.first().map_or(Placement::default(), |b| b.place),
                // New solids are drawn in the coordinates of their first sketch.
                Op::Feature { form, join: Join::New, .. } => {
                    form.profiles().first().and_then(|p| out.sketches.get(&p.sketch)).map_or(Placement::default(), |d| d.plane)
                }
                op if op.passes().is_some() => inputs.first().map_or(Placement::default(), |b| b.place),
                _ => Placement::default(),
            };
            let values: Result<Vec<f64>, String> =
                step.op.formulas().into_iter().map(|f| evaluate(f, &design.parameters)).collect();
            let (values, unclear) = match values {
                Ok(v) => (v, None),
                Err(e) => (vec![], Some(e)),
            };
            // Copies are laid out in the world, so where the plane or edge is matters.
            let layout = match &step.op {
                Op::Copies { how, .. } if !missing && unclear.is_none() => {
                    let plane = self.spot(step.id, how.on(), &mut out);
                    layout(how, &plane, &values, &out.bodies, &out.sketches).map(Some)
                }
                _ => Ok(None),
            };
            let (layout, unclear) = match layout {
                Ok(l) => (l, unclear),
                Err(e) => (None, Some(e)),
            };
            let mut key = fingerprint(step, &inputs, &keys, &values, &out.sketches);
            if let Some(l) = &layout {
                let mut h = DefaultHasher::new();
                (key, serde_json::to_string(l).unwrap()).hash(&mut h);
                key = h.finish();
            }
            if let Op::Object { object } = &step.op
                && object.is_lit()
            {
                let mut h = DefaultHasher::new();
                let light: Vec<_> = crate::color::complete(&design.filaments).into_iter().map(|f| (f.color, f.light.map(f64::to_bits))).collect();
                (key, light).hash(&mut h);
                key = h.finish();
            }
            let made = if missing {
                Err("The body this step needs is missing or turned off.".to_string())
            } else if let Some(e) = unclear {
                Err(e)
            } else if let Some(m) = self.cache.get(&key) {
                Ok(Made { base, ..m.clone() })
            } else if let Op::Sign { sign } = &step.op {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| make_sign(step, sign, &out.sketches)))
                    .unwrap_or_else(|_| Err("This sign failed inside the geometry code.".into()))
                    .map(|m| Made { key, base, ..m })
            } else if let Op::Mechanism { mechanism } = &step.op {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| make_mechanism(step, mechanism)))
                    .unwrap_or_else(|_| Err("This mechanism failed inside the geometry code.".into()))
                    .map(|m| Made { key, base, ..m })
            } else if let Op::Track { track } = &step.op {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| make_track(step, track, &out.sketches)))
                    .unwrap_or_else(|_| Err("This track failed inside the geometry code.".into()))
                    .map(|m| Made { key, base, ..m })
            } else if let Op::Pair { pair } = &step.op {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| make_pair(step, pair)))
                    .unwrap_or_else(|_| Err("These gears failed inside the geometry code.".into()))
                    .map(|m| Made { key, base, ..m })
            } else if let Op::Object { object } = &step.op {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| make_object(step, object, &values, &design.filaments)))
                    .unwrap_or_else(|_| Err(format!("This {} failed inside the geometry code.", object.name().to_lowercase())))
                    .map(|m| Made { key, base, ..m })
            } else if let Op::Case { case } = &step.op {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| make_case(step, case, &values, design, &out.sketches)))
                    .unwrap_or_else(|_| Err("This case failed inside the geometry code.".into()))
                    .map(|m| Made { key, base, ..m })
            } else if let Op::Head { head } = &step.op {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| make_head(step, head, &values)))
                    .unwrap_or_else(|_| Err("This head failed inside the geometry code.".into()))
                    .map(|m| Made { key, base, ..m })
            } else if let Op::Map { map } = &step.op {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| make_map(step, map, &values)))
                    .unwrap_or_else(|_| Err("This map failed inside the geometry code.".into()))
                    .map(|m| Made { key, base, ..m })
            } else if let Op::Keys { keys } = &step.op {
                make_keys(step, keys, &values).map(|m| Made { key, base, ..m })
            } else {
                // The kernel may fail hard on odd input. Never take the app down with it.
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| make(step, &inputs, &values, &out.sketches, layout.as_ref())))
                    .unwrap_or_else(|_| Err("This step failed inside the geometry code.".into()))
                    .map(|(parts, note)| Made { key, parts, base, spots: layout.as_ref().map_or(vec![], |l| l.spots(step, &inputs)), note, sign: None, track: None, case: None, head: None, map: None })
            };
            let made = match made {
                Ok(mut m) => {
                    // Turning a pair only moves it, so its shapes are kept.
                    if let Op::Pair { pair } = &step.op {
                        m.spots = pair.spots().into();
                    }
                    self.cache.insert(key, m.clone());
                    if m.head.is_some() {
                        self.heads.retain(|k| *k != key);
                        self.heads.push(key);
                    }
                    if matches!(&step.op, Op::Object { object } if object.maker == crate::molecule::MAKER) {
                        self.molecules.retain(|k| *k != key);
                        self.molecules.push(key);
                    }
                    self.last.insert(step.id, m.clone());
                    m
                }
                Err(e) => {
                    out.problems.insert(step.id, e);
                    // From a file there are only the settings of the last good head.
                    let from = self.last.get(&step.id).filter(|m| m.parts.is_empty()).and_then(|m| m.head.as_ref()?.from.clone());
                    if let Some((head, values)) = from {
                        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| make_head(step, &head, &values))) {
                            Ok(Ok(m)) => self.last.insert(step.id, Made { base, ..m }),
                            _ => self.last.remove(&step.id),
                        };
                    }
                    match self.last.get(&step.id) {
                        Some(m) => m.clone(),
                        None => continue,
                    }
                }
            };
            if let Some(n) = &made.note {
                out.notes.insert(step.id, n.clone());
            }
            if let Some(s) = &made.sign {
                out.signs.insert(step.id, s.clone());
            }
            if let Some(t) = &made.track {
                out.tracks.insert(step.id, t.clone());
            }
            if let Some(c) = &made.case {
                out.cases.insert(step.id, c.clone());
            }
            if let Some(h) = &made.head {
                out.heads.insert(step.id, h.clone());
            }
            if let Some(m) = &made.map {
                out.maps.insert(step.id, m.clone());
            }
            keys.insert(step.id, made.key);
            for id in step.inputs() {
                out.bodies.iter_mut().filter(|b| b.id == id).for_each(|b| b.used = true);
            }
            for (i, part) in made.parts.iter().enumerate() {
                let Some(o) = step.outs.get(i).filter(|o| !o.removed) else { continue };
                // A case keeps a place for every piece it could have, and a
                // picture one for colors that are not in it.
                if matches!(step.op, Op::Case { .. } | Op::Head { .. } | Op::Map { .. } | Op::Object { .. }) && part.vertices.is_empty() {
                    continue;
                }
                let base = made.spots.get(i).map_or(made.base, |s| made.base.then(s));
                out.bodies.push(Body {
                    id: BodyId(step.id, i as u8),
                    part: part.clone(),
                    place: o.place.then(&base),
                    base,
                    hole: o.hole,
                    used: false,
                });
            }
        }
        self.drawings.retain(|id, _| design.step(*id).is_some());
        self.planes.retain(|id, _| design.step(*id).is_some());
        // What a deleted step made last is not in use, though it is still known.
        let used: Vec<u64> = design.steps.iter().filter_map(|s| self.last.get(&s.id)).map(|m| m.key).collect();
        for (list, most) in [(&mut self.heads, KEEP_HEADS), (&mut self.molecules, KEEP_MOLECULES)] {
            let old: Vec<u64> = list.iter().copied().filter(|k| !used.contains(k)).collect();
            for k in &old[..old.len().saturating_sub(most)] {
                self.cache.remove(k);
                self.last.retain(|_, m| m.key != *k);
                list.retain(|l| l != k);
            }
        }
        let current: Vec<u64> = self.last.values().map(|m| m.key).collect();
        if self.cache.len() > KEEP {
            self.cache.retain(|k, _| current.contains(k));
        }
        Some(out)
    }

    /// Where the plane that a step is on is now.
    fn spot(&mut self, id: StepId, on: &On, out: &mut Evaluated) -> Placement {
        let (found, last, gone) = match on {
            On::Plane(p) => return *p,
            On::Face { body, face, right, last } => {
                let found = out.bodies.iter().find(|b| b.id == *body).and_then(|b| plane_on(&b.part, face, *right, &b.place));
                (found, last, "The face this is on is gone.")
            }
            On::Work { plane, last } => (out.planes.get(plane).copied(), last, "The plane this is on is turned off."),
        };
        match found {
            Some(p) => {
                self.planes.insert(id, p);
                p
            }
            None => {
                out.problems.insert(id, gone.into());
                self.planes.get(&id).copied().unwrap_or(*last)
            }
        }
    }

    /// Fills a face or areas with cells. If that fails, the last good state stays.
    fn pattern(&mut self, id: StepId, source: Option<&crate::voronoi::Source>, cells: &crate::voronoi::Cells, names: &Names, out: &mut Evaluated) -> Option<Arc<Drawing>> {
        use crate::voronoi::{self, Settings, Source};
        let old = self.drawings.get(&id).cloned();
        let mut find = || -> Result<(Vec<crate::outline::Loops>, Placement, f64), String> {
            match source {
                None => Err("Pick a flat face or a closed area of a sketch.".into()),
                Some(Source::Face { body, face, right, last, .. }) => {
                    let b = out.bodies.iter().find(|b| b.id == *body).ok_or("The body this is on is missing or turned off.")?;
                    let plane = plane_on(&b.part, face, *right, &b.place);
                    self.planes.insert(id, plane.or(self.planes.get(&id).copied()).unwrap_or(*last));
                    let plane = plane.ok_or("The face this is on is gone.")?;
                    Ok((voronoi::face_areas(&b.part, face, &b.place, &plane)?, plane, sink_of(b, face)))
                }
                Some(Source::Kept { areas, .. }) if areas.is_empty() => Err("The face this was on is gone. Edit it and pick another one.".into()),
                Some(Source::Kept { areas, plane }) => {
                    self.planes.insert(id, *plane);
                    Ok((areas.clone(), *plane, 0.0))
                }
                Some(Source::Areas { of }) => {
                    // It may have been on a face before.
                    self.planes.remove(&id);
                    let d = out.sketches.get(&of.sketch).ok_or("The sketch this uses is missing or turned off.")?;
                    Ok((feature::loops(of, d)?, d.plane, d.sink))
                }
            }
        };
        let found = find();
        // Where it is does not depend on whether the cells can be made.
        let plane = found.as_ref().ok().map(|f| f.1).or(self.planes.get(&id).copied()).or(old.as_ref().map(|d| d.plane));
        let made = found.and_then(|(areas, plane, sink)| {
            let values = cells.formulas().into_iter().map(|f| evaluate(f, names)).collect::<Result<Vec<_>, _>>()?;
            let settings = Settings::new(&values)?;
            let mut h = DefaultHasher::new();
            (RECIPE, "voronoi", sink.to_bits(), settings.even, settings.variation).hash(&mut h);
            [settings.size, settings.bars, settings.edge, settings.round].map(f64::to_bits).hash(&mut h);
            for l in areas.iter().flat_map(|a| std::iter::once(&a.outer).chain(&a.holes)) {
                l.len().hash(&mut h);
                l.iter().flat_map(|g| g.flat()).for_each(|p| p.to_array().map(f64::to_bits).hash(&mut h));
            }
            let key = h.finish();
            let outline = match old.as_ref().filter(|d| d.key == key) {
                Some(d) if d.plane == plane => return Ok(d.clone()),
                Some(d) => d.outline.clone(),
                None => std::panic::catch_unwind(|| voronoi::build(&areas, &settings).map(|p| Arc::new(Outline::given(p.bars, p.cells, areas.clone()))))
                    .unwrap_or_else(|_| Err("This pattern failed inside the geometry code.".into()))?,
            };
            Ok(Arc::new(Drawing { sketch: Sketch::default(), plane, outline, freedom: Freedom::default(), key, sink }))
        });
        match made {
            Ok(d) => {
                self.drawings.insert(id, d.clone());
                Some(d)
            }
            Err(e) => {
                out.problems.insert(id, e);
                let d = old?;
                let plane = plane.unwrap_or(d.plane);
                Some(Arc::new(Drawing { sketch: Sketch::default(), plane, outline: d.outline.clone(), freedom: Freedom::default(), key: d.key, sink: d.sink }))
            }
        }
    }

    /// Solves a sketch and finds its areas. If that fails, the last good state stays.
    fn draw(&mut self, id: StepId, on: &On, sketch: &Sketch, names: &Names, out: &mut Evaluated) -> Arc<Drawing> {
        let plane = self.spot(id, on, out);
        let mut moved = sketch.clone();
        let find = |f: &Follow| out.bodies.iter().find(|b| b.id == f.body).and_then(|b| f.find(&b.part, &b.place, &plane));
        if !moved.catch_up(find) {
            out.problems.insert(id, "An edge that this sketch follows is gone or has another shape now.".into());
        }
        let sketch = &moved;
        let values = sketch.values(names);
        let mut h = DefaultHasher::new();
        serde_json::to_string(sketch).unwrap().hash(&mut h);
        if let Ok(v) = &values {
            let mut v: Vec<_> = v.iter().map(|(id, v)| (*id, v.to_bits())).collect();
            v.sort();
            v.hash(&mut h);
        }
        let sink = match on {
            On::Face { body, face, .. } => out.bodies.iter().find(|b| b.id == *body).map_or(0.0, |b| sink_of(b, face)),
            _ => 0.0,
        };
        if sink > 0.0 {
            sink.to_bits().hash(&mut h);
        }
        let key = h.finish();
        let old = self.drawings.get(&id);
        if let Some(d) = old.filter(|d| d.key == key && values.is_ok()) {
            if d.plane == plane {
                return d.clone();
            }
            let moved = Drawing { sketch: d.sketch.clone(), plane, outline: d.outline.clone(), freedom: d.freedom.clone(), key, sink };
            let moved = Arc::new(moved);
            self.drawings.insert(id, moved.clone());
            return moved;
        }
        let mut solved = sketch.clone();
        let result = values.and_then(|v| {
            solve(&mut solved, &v, &[]).map_err(|_| "The dimensions of this sketch contradict each other.".to_string())?;
            Ok(freedom(&solved, &v))
        });
        match result {
            Ok(freedom) => {
                let outline = Arc::new(Outline::new(&solved));
                let drawing = Arc::new(Drawing { sketch: solved, plane, outline, freedom, key, sink });
                self.drawings.insert(id, drawing.clone());
                drawing
            }
            Err(e) => {
                out.problems.insert(id, e);
                match old {
                    Some(d) => Arc::new(Drawing {
                        sketch: d.sketch.clone(),
                        plane,
                        outline: d.outline.clone(),
                        freedom: d.freedom.clone(),
                        key: d.key,
                        sink,
                    }),
                    None => {
                        let outline = Arc::new(Outline::new(sketch));
                        Arc::new(Drawing { sketch: sketch.clone(), plane, outline, freedom: Freedom::default(), key: !key, sink })
                    }
                }
            }
        }
    }
}

/// How far something has to start inside a face that is made of triangles.
fn sink_of(b: &Body, face: &FaceRef) -> f64 {
    let patch = face.mark.as_ref().and_then(|m| b.part.patch(m, face.normal));
    patch.map_or(0.0, |p| (p.off * b.place.scale).min(1.0) + 0.002)
}

/// Where a sketch on a face is. The body's own origin decides where on the
/// face, so the sketch stays put when the face grows.
pub fn plane_on(part: &Part, face: &FaceRef, right: DVec3, place: &Placement) -> Option<Placement> {
    let (p, n) = part.face_plane(face)?;
    let x = right - n * right.dot(n);
    let x = x.try_normalize().unwrap_or_else(|| n.any_orthonormal_vector());
    let rot = DQuat::from_mat3(&DMat3::from_cols(x, n.cross(x), n)).normalize();
    let at = place.then(&Placement { pos: n * p.dot(n), rot, scale: 1.0 });
    Some(Placement { scale: 1.0, ..at })
}

/// The line through a straight edge, or the middle line of a round one, in the world.
pub fn axis_of(side: &Side, bodies: &[Body]) -> Option<(DVec3, DVec3)> {
    let body = bodies.iter().find(|b| b.id == side.body)?;
    let (p, d) = body.part.rim(&side.edge)?.axis()?;
    Some((body.place.point(p), body.place.rot * d))
}

/// Where a plane made from `base` is, for an offset and an angle in degrees.
pub fn work_plane(plane: &WorkPlane, base: &Placement, v: &[f64], bodies: &[Body]) -> Result<Placement, String> {
    let (offset, angle) = (v[0], v[1].to_radians());
    let mut start = *base;
    let axis = match &plane.hinge {
        Hinge::X => base.rot * DVec3::X,
        Hinge::Y => base.rot * DVec3::Y,
        Hinge::Edge(side) => {
            let (p, d) = axis_of(side, bodies).ok_or("The edge this plane goes through is gone.")?;
            // As close to the first plane's direction as a plane through the edge can be.
            let n = base.rot * DVec3::Z;
            let n = (n - d * n.dot(d)).try_normalize().unwrap_or_else(|| d.any_orthonormal_vector());
            start = Placement { pos: p, rot: DQuat::from_mat3(&DMat3::from_cols(d, n.cross(d), n)).normalize(), scale: 1.0 };
            d
        }
    };
    let rot = (DQuat::from_axis_angle(axis, angle) * start.rot).normalize();
    Ok(Placement { pos: start.pos + rot * DVec3::Z * offset, rot, scale: 1.0 })
}

/// Where copies go, in the world.
#[derive(serde::Serialize)]
enum Layout {
    Mirror(DVec3, DVec3),
    Moves(Vec<Placement>),
}

impl Layout {
    /// The copies' places as seen from the first body.
    fn spots(&self, step: &Step, inputs: &[Body]) -> Vec<Placement> {
        match (self, &step.op) {
            (Layout::Moves(m), Op::Copies { join: false, .. }) => {
                let place = inputs[0].place;
                m.iter().map(|m| place.inverse().then(&m.then(&place))).collect()
            }
            _ => vec![],
        }
    }
}

fn layout(how: &Copies, plane: &Placement, v: &[f64], bodies: &[Body], sketches: &HashMap<StepId, Arc<Drawing>>) -> Result<Layout, String> {
    let n = how.count(v)?;
    let (x, y, z) = (plane.rot * DVec3::X, plane.rot * DVec3::Y, plane.rot * DVec3::Z);
    Ok(match how {
        Copies::Mirror { .. } => Layout::Mirror(plane.pos + z * v[0], z),
        Copies::Circle { edge, .. } => {
            let (center, axis) = match edge {
                Some(side) => axis_of(side, bodies).ok_or("The edge the copies go around is gone.")?,
                None => (plane.point(DVec3::new(v[0], v[1], 0.0)), z),
            };
            let angle = v[3];
            // A full turn ends where it starts, so the last copy stops one short.
            let step = if (angle.abs() - 360.0).abs() < 1e-9 { angle / n as f64 } else { angle / (n - 1) as f64 };
            Layout::Moves(
                (0..n)
                    .map(|i| {
                        let rot = DQuat::from_axis_angle(axis, (step * i as f64).to_radians());
                        Placement { pos: center - rot * center, rot, scale: 1.0 }
                    })
                    .collect(),
            )
        }
        Copies::Path { sketch, curves, turn, .. } => {
            let sketch = sketch.filter(|_| !curves.is_empty()).ok_or("Pick a line of a sketch to follow.")?;
            let d = sketches.get(&sketch).ok_or("The sketch with the path is missing or turned off.")?;
            Layout::Moves(along_path(d, curves, n, *turn)?)
        }
        Copies::Row { .. } => {
            let across = v[0].round() as usize;
            Layout::Moves((0..n).map(|i| Placement::at(x * v[1] * (i % across) as f64 + y * v[3] * (i / across) as f64)).collect())
        }
    })
}

/// Movements that spread `n` bodies evenly along lines of a sketch. The first stays.
fn along_path(d: &Drawing, curves: &[crate::sketch::Id], n: usize, turn: bool) -> Result<Vec<Placement>, String> {
    use crate::outline::{chain, segs};
    if curves.iter().any(|c| d.sketch.curves.get(*c).is_none()) {
        return Err("Part of the path is gone. Pick the path again.".into());
    }
    let pieces = curves.iter().flat_map(|c| segs(&d.sketch, *c).into_iter().map(|g| (*c, g))).collect();
    let line = chain(pieces).ok_or("The path must be one connected line.")?;
    // Close together, so that distances along curves are right.
    let mut points: Vec<glam::DVec2> = Vec::new();
    for (_, g) in &line {
        points.extend((0..=200).map(|i| g.point(i as f64 / 200.0)));
    }
    points.dedup_by(|a, b| a.distance(*b) < 1e-9);
    let mut far = vec![0.0];
    points.windows(2).for_each(|w| far.push(far[far.len() - 1] + w[0].distance(w[1])));
    let total = far[far.len() - 1];
    if total < 1e-6 {
        return Err("The path has no length.".into());
    }
    let closed = points[0].distance(points[points.len() - 1]) < 1e-4;
    let step = total / if closed { n } else { n - 1 } as f64;
    let at = |s: f64| {
        let i = far.partition_point(|f| *f <= s).clamp(1, far.len() - 1);
        let t = ((s - far[i - 1]) / (far[i] - far[i - 1])).clamp(0.0, 1.0);
        (points[i - 1].lerp(points[i], t), (points[i] - points[i - 1]).to_angle())
    };
    let (first, facing) = at(0.0);
    let world = |p: glam::DVec2| d.plane.point(DVec3::new(p.x, p.y, 0.0));
    let from = world(first);
    Ok((0..n)
        .map(|i| {
            let (p, angle) = at(step * i as f64);
            let rot = if turn { DQuat::from_axis_angle(d.plane.rot * DVec3::Z, angle - facing) } else { DQuat::IDENTITY };
            Placement { pos: world(p) - rot * from, rot, scale: 1.0 }
        })
        .collect())
}

/// Raise this when the same step starts giving a different shape, so that files
/// saved by older versions are rebuilt instead of showing their old result.
const RECIPE: u32 = 9;

/// Changes whenever a step's own geometry would. Moving the result does not
/// count, but moving something it was made from does.
fn fingerprint(
    step: &Step,
    inputs: &[Body],
    keys: &HashMap<StepId, u64>,
    values: &[f64],
    sketches: &HashMap<StepId, Arc<Drawing>>,
) -> u64 {
    let mut h = DefaultHasher::new();
    RECIPE.hash(&mut h);
    match &step.op {
        Op::Pair { pair } => serde_json::to_string(&Op::Pair { pair: pair.shape() }),
        // Only the result counts here, not where it came from.
        Op::Scad { script } => Ok(format!("scad {}", script.mesh)),
        // Pictures to make it like change nothing about it.
        Op::Head { head } if !head.sheets.is_empty() => serde_json::to_string(&Op::Head { head: crate::heads::Head { sheets: vec![], ..head.clone() } }),
        op => serde_json::to_string(op),
    }
    .unwrap()
    .hash(&mut h);
    for o in &step.outs {
        serde_json::to_string(&(&o.color, &o.faces)).unwrap().hash(&mut h);
    }
    values.iter().for_each(|v| v.to_bits().hash(&mut h));
    // Counters repeat after undo, so only the sculpt itself tells which one it is.
    if let Some(layer) = &step.layer {
        layer.0.fingerprint().hash(&mut h);
    }
    if matches!(step.op, Op::Feature { .. } | Op::Sign { .. } | Op::Track { .. } | Op::Case { .. }) {
        let mut needs: Vec<StepId> = step.needs().into_iter().collect();
        needs.sort();
        // One sketch on its own can move without changing the solid.
        let alone = inputs.is_empty() && needs.len() == 1 || matches!(step.op, Op::Sign { .. } | Op::Track { .. } | Op::Case { .. });
        for n in needs {
            keys.get(&n).hash(&mut h);
            if let Some(d) = sketches.get(&n).filter(|_| !alone) {
                serde_json::to_string(&d.plane).unwrap().hash(&mut h);
            }
        }
    }
    for b in inputs {
        (keys.get(&b.id.0), b.id.1, b.hole).hash(&mut h);
        if matches!(step.op, Op::Edges { .. } | Op::Shell { .. } | Op::ByColor { .. }) {
            b.place.scale.to_bits().hash(&mut h);
        } else if !matches!(step.op, Op::Sculpt { .. } | Op::Stretch { .. } | Op::ByColor { .. } | Op::Pieces { .. }) {
            serde_json::to_string(&b.place).unwrap().hash(&mut h);
        }
    }
    h.finish()
}

/// Fingerprint of what a sculpt was made on, to tell whether that has changed.
pub fn source_of(input: &Body) -> u64 {
    let mut h = DefaultHasher::new();
    let p = &input.part;
    (p.vertices.len(), p.tris.len()).hash(&mut h);
    for v in [p.bounds.min, p.bounds.max].iter().chain(p.vertices.iter().map(|v| &v.position)) {
        v.to_array().map(f32::to_bits).hash(&mut h);
    }
    p.vertices.iter().for_each(|v| v.color.hash(&mut h));
    if let crate::geom::Geom::Sculpt(m) = &p.geom {
        m.positions.iter().step_by(97).for_each(|v| v.to_array().map(f32::to_bits).hash(&mut h));
    }
    h.finish()
}

type Result2 = Result<(Vec<Arc<Part>>, Option<String>), String>;

fn make(step: &Step, inputs: &[Body], values: &[f64], sketches: &HashMap<StepId, Arc<Drawing>>, layout: Option<&Layout>) -> Result2 {
    if let (Op::Copies { join, .. }, Some(layout)) = (&step.op, layout) {
        return copies(step, &inputs[0], *join, layout);
    }
    make_new(step, inputs, values, sketches).map(|(parts, note)| (parts.into_iter().map(Arc::new).collect(), note))
}

fn make_sign(step: &Step, sign: &sign::Sign, sketches: &HashMap<StepId, Arc<Drawing>>) -> Result<Made, String> {
    let (layout, bodies, spots) = sign::build(sign, sketches)?;
    let paint = |(i, m): (usize, crate::mesh::TriMesh)| {
        let o: Option<&crate::design::Out> = step.outs.get(i);
        Part::mesh(m, o.and_then(|o| o.color)).map(Arc::new)
    };
    let parts = bodies.into_iter().enumerate().map(paint).collect::<Result<_, _>>()?;
    let note = Some(layout.warnings.join(" ")).filter(|n| !n.is_empty());
    Ok(Made { key: 0, parts, base: Placement::default(), spots, note, sign: Some(Arc::new(layout)), track: None, case: None, head: None, map: None })
}

/// The pieces of a mechanism, put together or laid out for printing.
fn make_mechanism(step: &Step, m: &crate::mechanism::Mechanism) -> Result<Made, String> {
    let motion = crate::motion::run_all(m, &|| false);
    let built = crate::parts::build(m, &motion, &|| false)?;
    if built.built.is_empty() {
        return Err("Add some bars or gears first.".into());
    }
    let mut slots = m.slots.clone();
    if slots.is_empty() {
        slots = m.pieces().into_iter().map(Some).collect();
    }
    // Slots that are free get a stand-in, which no body shows.
    let empty = Arc::new(Part::sculpt(Arc::new(crate::mesh::SculptMesh::new(Default::default()))));
    let mut parts = vec![empty; slots.len()];
    let mut spots = vec![Placement::default(); slots.len()];
    for (b, place) in built.built.iter().zip(built.places(m)) {
        let Some(i) = slots.iter().position(|s| *s == Some(b.piece)) else { continue };
        let part = Part::mesh(b.mesh.clone(), None)?;
        parts[i] = Arc::new(match step.outs.get(i) {
            Some(o) if o.color.is_some() || !o.faces.is_empty() => part.painted(o.color, &o.faces)?,
            _ => part,
        });
        spots[i] = place;
    }
    let mut note: Vec<String> = Vec::new();
    if let Some(b) = &motion.blocked {
        note.push(b.message.clone());
    }
    if !motion.hits.is_empty() {
        note.push("Some parts touch while it runs.".into());
    }
    note.extend(built.notes.into_iter().map(|n| n.text));
    let more = note.len().saturating_sub(3);
    note.truncate(3);
    if more > 0 {
        note.push(format!("{more} more under Parts."));
    }
    Ok(Made { key: 0, parts, base: Placement::default(), spots, note: Some(note.join(" ")).filter(|n| !n.is_empty()), sign: None, track: None, case: None, head: None, map: None })
}

/// All areas of a sketch together, as plain outlines.
fn drawn(sketches: &HashMap<StepId, Arc<Drawing>>, id: Option<StepId>) -> Option<crate::planar::Loops> {
    let o = &sketches.get(&id?)?.outline;
    let all = o.drawn();
    let flat = |l: &[crate::outline::Seg]| {
        let mut p: Vec<glam::DVec2> = l.iter().flat_map(|s| s.flat()).collect();
        p.dedup_by(|a, b| a.distance(*b) < 1e-6);
        if p.len() > 1 && p[0].distance(p[p.len() - 1]) < 1e-6 {
            p.pop();
        }
        p
    };
    let loops: crate::planar::Loops = o.loops(&all).iter().flat_map(|l| [flat(&l.outer)].into_iter().chain(l.holes.iter().map(|h| flat(h)))).collect();
    (!loops.is_empty()).then_some(loops)
}

/// The parts of a track, in place or laid out for printing.
fn make_track(step: &Step, t: &crate::track::Track, sketches: &HashMap<StepId, Arc<Drawing>>) -> Result<Made, String> {
    let built = crate::rails::build(t, drawn(sketches, t.profile), drawn(sketches, t.tab))?;
    let places = built.places(t);
    let mut slots = t.slots.clone();
    if slots.is_empty() {
        slots = built.built.iter().map(|b| Some(b.slot)).collect();
    }
    // Slots that are free get a stand-in, which no body shows.
    let empty = Arc::new(Part::sculpt(Arc::new(crate::mesh::SculptMesh::new(Default::default()))));
    let mut parts = vec![empty; slots.len()];
    let mut spots = vec![Placement::default(); slots.len()];
    for (b, place) in built.built.iter().zip(places) {
        let Some(i) = slots.iter().position(|s| *s == Some(b.slot)) else { continue };
        parts[i] = match step.outs.get(i) {
            Some(o) if o.color.is_some() || !o.faces.is_empty() => Arc::new(b.part.copy().painted(o.color, &o.faces)?),
            _ => b.part.clone(),
        };
        spots[i] = place;
    }
    let mut note: Vec<String> = built.notes.iter().map(|n| match n.piece.and_then(|id| t.piece(id)) {
        Some(p) => format!("{} ({}): {}", t.name(p), p.id, n.text),
        None => n.text.clone(),
    }).collect();
    let more = note.len().saturating_sub(3);
    note.truncate(3);
    if more > 0 {
        note.push(format!("{more} more in Track mode."));
    }
    let facts = TrackFacts { notes: built.notes, rows: built.rows };
    Ok(Made { key: 0, parts, base: Placement::default(), spots, note: Some(note.join(" ")).filter(|n| !n.is_empty()), sign: None, track: Some(Arc::new(facts)), case: None, head: None, map: None })
}

fn make_pair(step: &Step, pair: &crate::pairs::Pair) -> Result<Made, String> {
    let color = |i: usize| step.outs.get(i).and_then(|o| o.color).unwrap_or(0);
    let made = pair.build([color(0), color(1)])?;
    let parts = made.bodies.into_iter().enumerate().map(|(i, m)| {
        let part = Part::mesh(m, None)?;
        let faces = step.outs.get(i).map_or(&[][..], |o| &o.faces);
        Ok(Arc::new(if faces.is_empty() { part } else { part.painted(None, faces)? }))
    });
    let note = Some(made.notes.join(" ")).filter(|n| !n.is_empty());
    Ok(Made { key: 0, parts: parts.collect::<Result<_, String>>()?, base: Placement::default(), spots: vec![], note, sign: None, track: None, case: None, head: None, map: None })
}

fn make_object(step: &Step, object: &crate::object::Object, values: &[f64], filaments: &[crate::color::Filament]) -> Result<Made, String> {
    let given = object.given(values, step.file.as_ref().map(|f| f.0.as_slice()))?.with(filaments);
    let (parts, notes) = (given.maker.build)(&given)?;
    let parts = parts.into_iter().enumerate().map(|(i, p)| match step.outs.get(i) {
        // It stays round.
        Some(o) if object.maker == crate::molecule::MAKER => Ok(Arc::new(if let Some(c) = o.color { p.recolored(c) } else { p })),
        Some(o) => p.painted(o.color, &o.faces).map(Arc::new),
        None => Ok(Arc::new(p)),
    });
    let note = Some(notes.join(" ")).filter(|n| !n.is_empty());
    Ok(Made { key: 0, parts: parts.collect::<Result<_, String>>()?, base: Placement::default(), spots: vec![], note, sign: None, track: None, case: None, head: None, map: None })
}

fn make_case(step: &Step, case: &crate::case::Case, values: &[f64], design: &Design, sketches: &HashMap<StepId, Arc<Drawing>>) -> Result<Made, String> {
    let caps = match case.caps.and_then(|id| design.step(id)).filter(|s| s.alive()).map(|s| &s.op) {
        Some(Op::Keys { keys }) => {
            let values = keys.style.formulas().into_iter().map(|f| evaluate(f, &design.parameters)).collect::<Result<Vec<_>, _>>();
            // Caps that cannot be made say so in their own step.
            values.and_then(|v| crate::keyset::rims(keys, &v)).unwrap_or_default()
        }
        _ => vec![],
    };
    let outline = drawn(sketches, case.outline);
    if case.outline.is_some() && outline.is_none() {
        return Err("The sketch for the outside has no closed line.".into());
    }
    let made = crate::case::build(case, values, outline.as_ref(), &caps)?;
    let empty = Arc::new(Part::sculpt(Arc::new(SculptMesh::new(Default::default()))));
    let parts = made.parts.into_iter().enumerate().map(|(i, p)| match (p, step.outs.get(i)) {
        (None, _) => Ok(empty.clone()),
        (Some(p), Some(o)) if o.color.is_some() || !o.faces.is_empty() => p.copy().painted(o.color, &o.faces).map(Arc::new),
        (Some(p), _) => Ok(p),
    });
    let note = Some(made.notes.join(" ")).filter(|n| !n.is_empty());
    Ok(Made { key: 0, parts: parts.collect::<Result<_, String>>()?, base: Placement::default(), spots: made.spots, note, sign: None, track: None, case: Some(Arc::new(made.facts)), head: None, map: None })
}

fn make_head(step: &Step, head: &crate::heads::Head, values: &[f64]) -> Result<Made, String> {
    let made = crate::heads::build(head, values)?;
    let empty = Arc::new(Part::sculpt(Arc::new(SculptMesh::new(Default::default()))));
    let parts = made.parts.into_iter().enumerate().map(|(i, p)| match (p, step.outs.get(i).and_then(|o| o.color)) {
        (None, _) => empty.clone(),
        (Some(p), Some(c)) => Arc::new(p.recolored(c)),
        (Some(p), None) => p,
    });
    let note = Some(made.notes.join(" ")).filter(|n| !n.is_empty());
    Ok(Made { key: 0, parts: parts.collect(), base: Placement::default(), spots: made.spots, note, sign: None, track: None, case: None, head: Some(Arc::new(made.facts)), map: None })
}

fn make_map(step: &Step, map: &crate::maps::Map, values: &[f64]) -> Result<Made, String> {
    let made = crate::maps::build(map, values, step.file.as_ref().map(|f| &f.0[..]))?;
    let empty = Arc::new(Part::sculpt(Arc::new(SculptMesh::new(Default::default()))));
    let parts = made.parts.into_iter().enumerate().map(|(i, p)| match (p, step.outs.get(i).and_then(|o| o.color)) {
        (None, _) => empty.clone(),
        (Some(p), Some(c)) => Arc::new(p.recolored(c)),
        (Some(p), None) => Arc::new(p),
    });
    let note = Some(made.notes.join(" ")).filter(|n| !n.is_empty());
    Ok(Made { key: 0, parts: parts.collect(), base: Placement::default(), spots: vec![], note, sign: None, track: None, case: None, head: None, map: Some(Arc::new(made.facts)) })
}

fn make_keys(step: &Step, keys: &crate::keyset::KeySet, values: &[f64]) -> Result<Made, String> {
    let made = crate::keyset::build(keys, values)?;
    let parts = made.parts.into_iter().zip(&step.outs).map(|(p, o)| match (&p.geom, o.color.is_some() || !o.faces.is_empty()) {
        (_, false) => Ok(p),
        (crate::geom::Geom::Mesh(m), _) => Part::mesh(m.clone(), o.color).map(Arc::new),
        (crate::geom::Geom::Solid(s), _) => Part::solid(s.lock().unwrap().clone(), o.color, &o.faces).map(Arc::new),
        _ => Ok(p),
    });
    let note = Some(made.notes.join(" ")).filter(|n| !n.is_empty());
    Ok(Made { key: 0, parts: parts.collect::<Result<_, String>>()?, base: Placement::default(), spots: made.spots, note, sign: None, track: None, case: None, head: None, map: None })
}

fn copies(step: &Step, body: &Body, join: bool, layout: &Layout) -> Result2 {
    let home = body.place.inverse();
    let mut list: Vec<Placed> = match layout {
        Layout::Mirror(p, n) => {
            let other = body.part.mirrored(home.point(*p), home.rot * *n)?;
            [body.part.clone(), Arc::new(other)].map(|part| Placed { part, place: Placement::default() }).into()
        }
        Layout::Moves(m) => m.iter().map(|m| Placed { part: body.part.clone(), place: home.then(&m.then(&body.place)) }).collect(),
    };
    if join {
        let all: Vec<_> = list.drain(..).map(|p| (p, false)).collect();
        let o = &step.outs[0];
        return Ok((vec![Arc::new(combine(Combine::Group, &all)?.painted(o.color, &o.faces)?)], None));
    }
    let mut parts = Vec::new();
    for (i, p) in list.into_iter().enumerate() {
        // Copies share one shape unless they are painted differently.
        parts.push(match step.outs.get(i) {
            Some(o) if o.color.is_some() || !o.faces.is_empty() => Arc::new(p.part.copy().painted(o.color, &o.faces)?),
            _ => p.part,
        });
    }
    Ok((parts, None))
}

fn make_new(step: &Step, inputs: &[Body], values: &[f64], sketches: &HashMap<StepId, Arc<Drawing>>) -> Result<(Vec<Part>, Option<String>), String> {
    let out = &step.outs[0];
    let finish = |part: Part, i: usize| -> Result<Part, String> {
        part.painted(step.outs[i].color, &step.outs[i].faces)
    };
    match &step.op {
        Op::Shape { shape } => {
            Ok((vec![shape.part(out.color.unwrap_or(0), &out.faces)?], None))
        }
        Op::Combine { kind, inputs: _ } => {
            let list: Vec<_> = inputs.iter().map(|b| (b.placed(), b.hole)).collect();
            Ok((vec![finish(combine(*kind, &list)?, 0)?], None))
        }
        Op::Import { format, scale, .. } => {
            let file = step.file.as_ref().ok_or("The imported file is missing.")?;
            let (bodies, note) = crate::bring::read(&file.0, *format, *scale)?;
            let parts = bodies.into_iter().enumerate().map(|(i, b)| match step.outs.get(i) {
                Some(o) => b.part.painted(o.color, &o.faces),
                None => Ok(b.part),
            });
            Ok((parts.collect::<Result<_, _>>()?, note))
        }
        Op::Scad { .. } => {
            let file = step.file.as_ref().ok_or("This file has not made a shape yet.")?;
            let (mut bodies, note) = crate::bring::read(&file.0, crate::bring::Format::Stl, 1.0)?;
            Ok((vec![finish(bodies.remove(0).part, 0)?], note))
        }
        Op::Kept { .. } => {
            let layer = step.layer.as_ref().ok_or("The kept sculpt is missing.")?;
            Ok((vec![finish(Part::sculpt(layer.0.clone()), 0)?], None))
        }
        Op::ByColor { depth, colors, .. } => {
            let (parts, note) = crate::by_color::split(&inputs[0].part.trimesh()?, colors, *depth / inputs[0].place.scale)?;
            let parts = parts.into_iter().zip(colors).map(|(m, c)| match m {
                Some(m) => Part::mesh(m, Some(*c)),
                None => Ok(Part::sculpt(Arc::new(SculptMesh::new(Default::default())))),
            });
            Ok((parts.collect::<Result<_, _>>()?, note))
        }
        Op::Pieces { .. } => {
            let (parts, count) = crate::pieces::split(&inputs[0].part, step.outs.len())?;
            // The shape may have been changed since it was taken apart.
            let note = match (count, step.outs.len()) {
                (n, m) if n > m => Some(format!("There are {n} pieces now. The smallest ones are together in the last body.")),
                (n, m) if n < m => Some(format!("There are only {n} pieces left.")),
                _ => None,
            };
            let mut parts = parts.into_iter().enumerate().map(|(i, p)| finish(p, i)).collect::<Result<Vec<_>, _>>()?;
            parts.resize_with(step.outs.len(), || Part::sculpt(Arc::new(SculptMesh::new(Default::default()))));
            Ok((parts, note))
        }
        Op::Blocks { blocks } => {
            let (part, note) = crate::blocks::build(blocks)?;
            Ok((vec![step.outs[0].color.map_or_else(|| part.copy(), |c| part.recolored(c))], note))
        }
        Op::Sketch { .. } | Op::Voronoi { .. } | Op::Plane { .. } | Op::Copies { .. } | Op::Sign { .. } | Op::Mechanism { .. } | Op::Pair { .. } | Op::Track { .. } | Op::Object { .. } | Op::Keys { .. } | Op::Case { .. } | Op::Head { .. } | Op::Map { .. } => Err("This makes no body of its own.".into()),
        Op::Stretch { by, shift, .. } => Ok((vec![finish(inputs[0].part.stretched(*by, *shift)?, 0)?], None)),
        Op::Feature { form, join, .. } => {
            let plane = form.profiles().first().and_then(|p| sketches.get(&p.sketch)).map(|d| d.plane).unwrap_or_default();
            // Far enough to pass all of the body, wherever the sketch is.
            let reach = inputs.first().map_or(0.0, |b| {
                let far = |c: Vec3| c.as_dvec3().distance(plane.pos);
                corners(&world_bounds(&b.placed())).into_iter().map(far).fold(0.0, f64::max) + 1.0
            });
            if reach == 0.0 && matches!(form, feature::Form::Extrude { through: true, .. }) {
                return Err("There is no body to go through. Set a distance.".into());
            }
            let exact = inputs.first().is_none_or(|b| b.part.is_solid());
            let tool = feature::build(form, *join, values, sketches, reach, exact)?;
            let mesh = (exact && matches!(tool, feature::Tool::Fine(_))).then(|| feature::MANY.to_string());
            match inputs.first() {
                Some(body) => {
                    let (part, note) = feature::join(*join, &body.placed(), tool, &plane)?;
                    Ok((vec![finish(part, 0)?], note.or(mesh)))
                }
                None if *join != Join::New => Err("Pick the body this changes.".into()),
                None => Ok((vec![tool.part(out.color.unwrap_or(0), &out.faces)?], mesh)),
            }
        }
        Op::Edges { kind, edges, .. } => Ok((vec![finish(feature::finish(*kind, &inputs[0].placed(), edges, values[0])?, 0)?], None)),
        Op::Shell { faces, .. } => Ok((vec![finish(feature::shell(&inputs[0].placed(), faces, values[0])?, 0)?], None)),
        Op::Split { cut, .. } => {
            let (parts, pegged) = split(&inputs[0].placed(), cut)?;
            let parts = parts.into_iter().enumerate().map(|(i, p)| finish(p, i)).collect::<Result<_, _>>()?;
            Ok((parts, (!pegged).then(|| "There is no room for pegs on this cut.".into())))
        }
        Op::Sculpt { triangles, source, paused, .. } => {
            let input = &inputs[0];
            let layer = step.layer.as_ref().map(|l| &l.0);
            if let Some(layer) = layer
                && *source == source_of(input)
            {
                return Ok((vec![Part::sculpt(layer.clone())], None));
            }
            if let Some(layer) = layer.filter(|_| *paused) {
                return Ok((vec![Part::sculpt(layer.clone())], Some("The original has changed. Automatic remeshing is paused.".into())));
            }
            let base = input.part.trimesh()?;
            if let Some(keep) = &input.part.keep {
                // It has to fit, so it keeps its own mesh.
                let (mesh, report) = crate::guard::renew(&base, keep, *triangles, layer.map(|l| &**l));
                let mut part = Part::sculpt(Arc::new(mesh));
                let note = lost_note(&report);
                part.marks = report.spots;
                return Ok((vec![part], note));
            }
            let voxel = voxel_for_triangles(&base, *triangles);
            let fresh = remesh(&base, voxel).map_err(|e| e.to_string())?;
            // A remesh of a sculpt starts over from the shape it has now.
            let mut fresh = fresh;
            fresh.rest = fresh.positions.clone();
            // Paint on the original is this layer's starting colour, not its own paint.
            fresh.colors.iter_mut().for_each(|c| c[3] = 255);
            let Some(old) = layer else { return Ok((vec![Part::sculpt(Arc::new(SculptMesh::new(fresh)))], None)) };
            let (mesh, report) = transfer(fresh, old, voxel);
            let note = lost_note(&report);
            let mut part = Part::sculpt(Arc::new(SculptMesh::new(mesh)));
            part.marks = report.spots;
            Ok((vec![part], note))
        }
    }
}

fn lost_note(report: &crate::transfer::TransferReport) -> Option<String> {
    (report.lost > 0).then(|| {
        let share = 100.0 * report.lost as f32 / (report.lost + report.kept) as f32;
        format!("{} of the sculpting has no matching surface on the new shape.", if share < 1.0 { "Under 1%".into() } else { format!("{share:.0}%") })
    })
}

pub fn world_bounds(p: &Placed) -> Aabb {
    let m = p.place.matrix().as_affine3();
    if p.place.rot.is_near_identity() {
        let (a, b) = (m.transform_point3(p.part.bounds.min), m.transform_point3(p.part.bounds.max));
        return Aabb { min: a.min(b), max: a.max(b) };
    }
    if let crate::geom::Geom::Sculpt(s) = &p.part.geom {
        return Aabb::of(s.positions.iter().map(|v| m.transform_point3(*v)));
    }
    Aabb::of(p.part.vertices.iter().map(|v| m.transform_point3(v.position)))
}

/// The eight corners of a box.
pub fn corners(b: &Aabb) -> [Vec3; 8] {
    std::array::from_fn(|i| {
        Vec3::new(
            if i & 1 == 0 { b.min.x } else { b.max.x },
            if i & 2 == 0 { b.min.y } else { b.max.y },
            if i & 4 == 0 { b.min.z } else { b.max.z },
        )
    })
}
