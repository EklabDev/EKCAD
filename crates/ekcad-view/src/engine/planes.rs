//! Work planes from the timeline, and the steps that lay out copies.

use super::sketching::Ink;
use super::*;
use ekcad_core::design::{Copies, Hinge, Side, WorkPlane};
use ekcad_core::eval::{axis_of, work_plane};
use ekcad_core::formula::evaluate;
use ekcad_core::geom::EdgeRef;

/// Half the side of a plane as it is drawn.
const HALF: f64 = 40.0;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaneRow {
    id: StepId,
    name: String,
    hidden: bool,
}

/// What Copy put aside.
pub(super) struct Clip {
    /// Complete, for any design.
    whole: Design,
    /// Without what it shares with the design it came from.
    part: Design,
    ids: Vec<BodyId>,
    family: u64,
    pasted: u32,
}

/// The planes every design has.
pub(super) fn base_plane(name: &str) -> Option<Placement> {
    let rot = match name {
        "bed" => DQuat::IDENTITY,
        "front" => DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
        "side" => DQuat::from_mat3(&glam::DMat3::from_cols(DVec3::Y, DVec3::Z, DVec3::X)),
        _ => return None,
    };
    Some(Placement { rot, ..Default::default() })
}

pub(super) fn copies_name(op: &Op) -> &'static str {
    match op {
        Op::Copies { how: Copies::Mirror { .. }, .. } => "Mirror",
        Op::Copies { how: Copies::Circle { .. }, .. } => "Circular pattern",
        Op::Copies { how: Copies::Path { .. }, .. } => "Pattern along a path",
        _ => "Rectangular pattern",
    }
}

pub(super) fn set_copies(how: &mut Copies, field: &str, value: String) {
    let place = match (how, field) {
        (Copies::Mirror { offset, .. }, "offset") => offset,
        (Copies::Circle { x, .. }, "x") => x,
        (Copies::Circle { y, .. }, "y") => y,
        (Copies::Circle { count, .. } | Copies::Row { count, .. } | Copies::Path { count, .. }, "count") => count,
        (Copies::Circle { angle, .. }, "angle") => angle,
        (Copies::Row { gap, .. }, "gap") => gap,
        (Copies::Row { count2, .. }, "count2") => count2,
        (Copies::Row { gap2, .. }, "gap2") => gap2,
        _ => return,
    };
    *place = value;
}

fn number(v: f64) -> String {
    format!("{}", (v * 1000.0).round() / 1000.0 + 0.0)
}

impl Engine {
    /// Where a plane is now.
    pub(super) fn plane_of(&self, on: &On) -> Option<Placement> {
        match on {
            On::Plane(p) => Some(*p),
            On::Work { plane, last } => Some(self.shown.planes.get(plane).copied().unwrap_or(*last)),
            On::Face { body, face, right, last } => {
                Some(self.item(*body).and_then(|i| plane_on(&i.part, face, *right, &i.place)).unwrap_or(*last))
            }
        }
    }

    /// Where the plane of every step is, to keep it when the plane is deleted.
    pub(super) fn plane_spots(&self) -> HashMap<StepId, Placement> {
        self.design.steps.iter().filter_map(|s| Some((s.id, self.plane_of(s.op.on()?)?))).collect()
    }

    pub(super) fn named_plane(&self, name: &str) -> Option<On> {
        if let Some(p) = base_plane(name) {
            return Some(On::Plane(p));
        }
        let plane = name.strip_prefix("plane:")?.parse().ok()?;
        Some(On::Work { plane, last: *self.shown.planes.get(&plane)? })
    }

    pub(super) fn use_plane(&mut self, step: StepId) {
        if matches!(self.design.step(step).map(|s| &s.op), Some(Op::Plane { .. })) {
            self.plane_step = Some(step);
            if let Some(p) = self.shown.planes.get(&step) {
                self.plane = *p;
            }
        }
    }

    fn seen_planes(&self, but: StepId) -> impl Iterator<Item = (StepId, Placement)> {
        self.design
            .active()
            .iter()
            .filter(move |s| s.id != but && !s.suppressed && matches!(s.op, Op::Plane { hidden: false, .. }))
            .filter_map(|s| Some((s.id, *self.shown.planes.get(&s.id)?)))
    }

    /// The nearest plane under the pointer, and how far away it is.
    pub(super) fn plane_at(&self, at: Vec2, but: StepId) -> Option<(f64, StepId)> {
        let (eye, ray) = self.ray(at);
        self.seen_planes(but)
            .filter_map(|(id, p)| {
                let hit = meet(eye, ray, p.pos, p.rot * DVec3::Z)?;
                let on = p.inverse().point(hit).abs();
                (on.x < HALF && on.y < HALF).then(|| (hit.distance(eye), id))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// Planes that bodies can line up with, as marks in the work plane.
    pub(super) fn plane_marks(&self) -> Vec<handles::Marks> {
        let back = self.plane.inverse();
        let mark = |p: Placement| {
            let n = back.rot * (p.rot * DVec3::Z);
            let k = (0..3).find(|k| n[*k].abs() > 0.99999)?;
            let mut m = [[f64::NAN; 3]; 3];
            m[k] = [back.point(p.pos)[k]; 3];
            Some(m)
        };
        self.seen_planes(0).filter_map(|(_, p)| mark(p)).collect()
    }

    pub(super) fn plane_rows(&self) -> Vec<PlaneRow> {
        let row = |s: &ekcad_core::design::Step| match &s.op {
            Op::Plane { name, hidden, .. } if !s.suppressed => Some(PlaneRow { id: s.id, name: name.clone(), hidden: *hidden }),
            _ => None,
        };
        self.design.active().iter().filter_map(row).collect()
    }

    // ---- Copy and paste ----

    pub(super) fn copy(&mut self) -> bool {
        let ids = self.selection.clone();
        if ids.is_empty() {
            return false;
        }
        let place = |mut part: Design| {
            // A copy of a group's member leaves the group.
            for id in &ids {
                let outer = outer(&self.design, *id);
                if let Some(o) = part.out_mut(*id) {
                    o.place = outer.then(&o.place);
                }
            }
            part
        };
        let all = self.with_empty(&ids);
        let (whole, part) = (place(self.design.extract(&all)), place(self.design.extract_part(&all)));
        self.clip = Some(Clip { whole, part, ids, family: self.family, pasted: 0 });
        true
    }

    pub(super) fn paste(&mut self) {
        let Some(mut clip) = self.clip.take() else { return };
        clip.pasted += 1;
        let by = Placement::at(self.plane.rot * DVec3::new(10.0, 10.0, 0.0) * clip.pasted as f64);
        let same = clip.family == self.family && self.design.can_put_back(&clip.part);
        let (used, mut told) = (self.colors_shown(), None);
        self.change(|d, s| {
            let finished = |from: &Design| -> Vec<BodyId> {
                let used = |id: BodyId| from.user_of(id).is_some() || from.out(id).is_none_or(|o| o.removed);
                from.steps.iter().filter(|s| !s.suppressed).flat_map(|s| (0..s.outs.len()).map(|i| BodyId(s.id, i as u8))).filter(|id| !used(*id)).collect()
            };
            let from = if same { &clip.part } else { &clip.whole };
            let new = if same { d.put_back(from) } else { d.insert(from) };
            if !same {
                told = super::lighting::carry_inks(d, from, &new, used);
            }
            // Bodies that only came along because something refers to them stay out of it.
            *s = finished(from).into_iter().zip(new).filter(|(old, _)| clip.ids.contains(old)).map(|(_, new)| new).collect();
            for id in s {
                if let Some(o) = d.out_mut(*id) {
                    o.place = by.then(&o.place);
                }
            }
        });
        if told.is_some() {
            self.state.notice = told;
        }
        self.clip = Some(clip);
    }

    // ---- Making planes, mirrors and patterns ----

    pub(super) fn begin_layout(&mut self, kind: &str) {
        let bed = || On::Plane(Placement::default());
        let text = |s: &str| s.to_string();
        let (op, outs) = if kind == "plane" {
            let on = match self.plane_step {
                Some(plane) => On::Work { plane, last: self.plane },
                None => On::Plane(self.plane),
            };
            let taken = |n: &String| self.design.steps.iter().any(|s| matches!(&s.op, Op::Plane { name, .. } if name == n));
            let name = (1..).map(|i| format!("Plane {i}")).find(|n| !taken(n)).unwrap();
            let plane = WorkPlane { on, offset: text("20"), angle: text("0"), hinge: Hinge::X };
            (Op::Plane { name, hidden: false, plane }, vec![])
        } else {
            let list = self.targets_for(0);
            let [input] = self.selection[..] else {
                self.state.warning = Some(match self.selection.len() {
                    0 => "Select the body to copy first.".into(),
                    _ => "Select one body. To copy several together, group them first.".into(),
                });
                return;
            };
            if !list.contains(&input) {
                self.state.warning = Some("Ungroup this body before copying it, or select the whole group.".into());
                return;
            }
            let Some(b) = self.item(input).map(|i| i.bounds) else { return };
            let how = match kind {
                "mirror" => {
                    // Next to the body, unless it is all on one side already.
                    let offset = if b.min.x < -1e-3 && b.max.x > 1e-3 { b.max.x as f64 } else { 0.0 };
                    Copies::Mirror { on: On::Plane(base_plane("side").unwrap()), offset: number(offset) }
                }
                "circular" => {
                    Copies::Circle { on: bed(), x: text("0"), y: text("0"), edge: None, count: text("6"), angle: text("360") }
                }
                "path" => Copies::Path { on: bed(), sketch: None, curves: vec![], count: text("5"), turn: true },
                _ => {
                    let gap = |v: f32| number((v as f64 + 5.0).ceil());
                    Copies::Row { on: bed(), count: text("3"), gap: gap(b.size().x), count2: text("1"), gap2: gap(b.size().y) }
                }
            };
            let hole = self.design.out(input).is_some_and(|o| o.hole);
            (Op::Copies { input, how, join: false }, vec![Out { hole, ..Default::default() }])
        };
        let before = self.snapshot();
        let step = self.design.add(op, outs);
        self.open = Some(Open { step, new: true, before });
        self.selection.clear();
        self.touch();
    }

    pub(super) fn on_value(&self, on: &On) -> String {
        match on {
            On::Plane(p) => ["bed", "front", "side"].into_iter().find(|n| base_plane(n) == Some(*p)).unwrap_or("fixed").into(),
            On::Work { plane, .. } => format!("plane:{plane}"),
            On::Face { .. } => "face".into(),
        }
    }

    pub(super) fn on_options(&self, on: &On) -> Vec<(String, String)> {
        let open = self.open.as_ref().map_or(0, |o| o.step);
        let mut list: Vec<(String, String)> =
            [("bed", "Bed"), ("front", "Front"), ("side", "Right side")].map(|(v, n)| (v.into(), n.into())).into();
        let planes = self.plane_rows().into_iter().filter(|r| r.id != open);
        list.extend(planes.map(|r| (format!("plane:{}", r.id), r.name)));
        match on {
            On::Face { .. } => list.push(("face".into(), "The picked face".into())),
            _ if self.on_value(on) == "fixed" => list.push(("fixed".into(), "The work plane".into())),
            _ => {}
        }
        list
    }

    pub(super) fn choose(&mut self, field: &str, value: &str) {
        match field {
            "on" => {
                if let Some(on) = self.named_plane(value) {
                    self.set_on(on);
                }
            }
            "hinge" => self.shape(|op| {
                if let Op::Plane { plane, .. } = op {
                    match value {
                        "x" => plane.hinge = Hinge::X,
                        "y" => plane.hinge = Hinge::Y,
                        _ => {}
                    }
                }
            }),
            _ => {}
        }
    }

    fn set_on(&mut self, new: On) {
        self.shape(|op| {
            if let Op::Copies { how: Copies::Circle { edge, .. }, .. } = op {
                *edge = None;
            }
            if let (Op::Voronoi { source, .. }, On::Face { body, face, right, last }) = (&mut *op, &new) {
                *source = Some(ekcad_core::voronoi::Source::Face { body: *body, face: face.clone(), right: *right, last: *last, areas: vec![] });
            }
            if let Some(on) = op.on_mut() {
                *on = new;
            }
        });
    }

    pub(super) fn aim_layout(&self, op: &Op, at: Vec2) -> Option<Aim> {
        if let Op::Copies { how: Copies::Path { .. }, .. } = op {
            return self.curve_at(at, |_, c, _| !ekcad_core::sketch::is_built_in(c));
        }
        let edge = match op {
            Op::Plane { .. } => self.edge_at(at).filter(|a| self.line_of(*a).is_some_and(|l| l.1)),
            Op::Copies { how: Copies::Circle { .. }, .. } => self.edge_at(at).filter(|a| self.line_of(*a).is_some()),
            _ => None,
        };
        if edge.is_some() {
            return edge;
        }
        let step = self.open.as_ref().map_or(0, |o| o.step);
        let body = self.flat_at(op, at);
        let far = self.pick(at).map_or(f64::MAX, |p| p.1.distance(self.camera.eye().as_dvec3()));
        self.plane_at(at, step).filter(|p| body.is_none() || p.0 < far).map(|p| Aim::Plane(p.1)).or(body)
    }

    /// The flat face under the pointer, also on a body that is a mesh.
    pub(super) fn flat_at(&self, op: &Op, at: Vec2) -> Option<Aim> {
        let step = self.open.as_ref().map_or(0, |o| o.step);
        let spread = self.spread.as_ref().and_then(|s| self.item(s.body)).filter(|i| self.came_before(i, step, op.passes()));
        if spread.is_some() { Some(Aim::Spread) } else { self.face_at(at) }.filter(|a| {
            let Aim::Face(b, n) = a else { return true };
            self.item(*b).is_some_and(|i| i.part.faces[*n as usize].flat)
        })
    }

    /// The line an edge gives, and whether the edge is straight.
    fn line_of(&self, aim: Aim) -> Option<((DVec3, DVec3), bool)> {
        let Aim::Edge(body, n) = aim else { return None };
        let e = &self.item(body)?.part.edges[n as usize];
        let line = e.axis()?;
        Some((line, (e.points[0].as_dvec3() - line.0).cross(line.1).length() < 1e-3))
    }

    pub(super) fn press_layout(&mut self, aim: Aim) {
        match aim {
            Aim::Plane(plane) => {
                let Some(last) = self.shown.planes.get(&plane).copied() else { return };
                // A later plane cannot come first.
                let step = self.open.as_ref().map_or(0, |o| o.step);
                if self.design.steps.iter().take_while(|s| s.id != step).any(|s| s.id == plane) {
                    self.set_on(On::Work { plane, last });
                }
            }
            Aim::Face(body, n) => {
                let Some(i) = self.item(body) else { return };
                let (mark, normal) = (FaceRef::new(&i.part.faces, n), i.place.rot * i.part.faces[n as usize].normal.as_dvec3());
                let right = i.place.rot.inverse() * level(normal);
                if let Some(last) = plane_on(&i.part, &mark, right, &i.place) {
                    self.set_on(On::Face { body, face: mark, right, last });
                }
            }
            Aim::Spread => {
                if let Some((_, on)) = self.spread_on() {
                    self.set_on(on);
                }
                self.spread = None;
            }
            Aim::Edge(body, n) => {
                let Some(i) = self.item(body) else { return };
                let side = Side { body, edge: EdgeRef::new(&i.part.edges, n) };
                self.shape(|op| match op {
                    Op::Plane { plane, .. } => plane.hinge = Hinge::Edge(side),
                    Op::Copies { how: Copies::Circle { edge, .. }, .. } => *edge = Some(side),
                    _ => {}
                });
            }
            _ => {}
        }
    }

    fn value(&self, formula: &str) -> Option<f64> {
        evaluate(formula, &self.design.parameters).ok().filter(|v| v.abs() <= 10_000.0)
    }

    /// The plane that the open step makes or mirrors across, at offset 0.
    fn open_plane(&self) -> Option<(Placement, f64)> {
        match self.open_op()? {
            Op::Plane { plane, .. } => {
                let angle = self.value(&plane.angle)?;
                let start = work_plane(plane, &self.plane_of(&plane.on)?, &[0.0, angle], &self.shown.bodies).ok()?;
                Some((start, self.value(&plane.offset)?))
            }
            Op::Copies { input, how: Copies::Mirror { on, offset }, .. } => {
                let plane = self.plane_of(on)?;
                // Show the mirror next to the body, not around its own origin.
                let near = self.item(*input).map_or(plane.pos, |i| i.bounds.center().as_dvec3());
                let n = plane.rot * DVec3::Z;
                Some((Placement { pos: near - n * (near - plane.pos).dot(n), ..plane }, self.value(offset)?))
            }
            _ => None,
        }
    }

    pub(super) fn plane_arrow(&self) -> Option<(DVec3, DVec3, f64)> {
        self.open_plane().map(|(p, offset)| (p.pos, p.rot * DVec3::Z, offset))
    }

    /// Dragging the arrow. False if the open step has no offset.
    pub(super) fn set_offset(&mut self, length: f64) -> bool {
        if self.open_plane().is_none() {
            return false;
        }
        self.shape(|op| match op {
            Op::Plane { plane, .. } => plane.offset = number(length),
            Op::Copies { how: Copies::Mirror { offset, .. }, .. } => *offset = number(length),
            _ => {}
        });
        true
    }

    pub(super) fn draw_planes(&self, f: &mut Frame) {
        if self.sketching.is_some() || self.live.is_some() {
            return;
        }
        let open = self.open.as_ref().map_or(0, |o| o.step);
        let mut sheet = |p: &Placement, half: f64, fill: Rgba, edge: Rgba| {
            let c = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| p.point(DVec3::new(x, y, 0.0) * half).as_vec3());
            for i in [0, 1, 2, 0, 2, 3] {
                f.sheets.push(GpuVertex { position: c[i], normal: Vec3::Z, color: fill });
            }
            (0..4).for_each(|i| line(&mut f.lines, c[i], c[(i + 1) % 4], edge));
        };
        for (id, p) in self.seen_planes(open) {
            let hot = self.hot_plane == Some(id) || self.aim == Some(Aim::Plane(id));
            // The one being worked on is drawn as a grid already.
            if hot || self.plane_step != Some(id) {
                sheet(&p, HALF, if hot { [255, 150, 60, 90] } else { [96, 150, 230, 34] }, [130, 170, 235, 200]);
            }
        }
        if let Some((start, offset)) = self.open_plane() {
            let p = Placement { pos: start.point(DVec3::Z * offset), ..start };
            sheet(&p, HALF, [255, 150, 60, 60], ORANGE);
            // The two lines it can turn around.
            for (dir, color) in [(DVec3::X, [235, 86, 80, 255]), (DVec3::Y, [92, 196, 96, 255])] {
                line(&mut f.top_lines, p.point(dir * -HALF).as_vec3(), p.point(dir * HALF).as_vec3(), color);
            }
        }
        if let Some(Op::Copies { how: Copies::Circle { on, x, y, edge, .. }, .. }) = self.open_op() {
            let axis = match edge {
                Some(side) => axis_of(side, &self.shown.bodies),
                None => (|| {
                    let p = self.plane_of(on)?;
                    Some((p.point(DVec3::new(self.value(x)?, self.value(y)?, 0.0)), p.rot * DVec3::Z))
                })(),
            };
            if let Some((p, d)) = axis {
                let (camera, size) = (&self.camera, self.view_size());
                let mut ink = Ink { camera, size, plane: Placement::default(), out: &mut f.marks };
                ink.stroke((p - d * HALF).as_vec3(), (p + d * HALF).as_vec3(), 2.0, ORANGE);
            }
        }
    }
}
