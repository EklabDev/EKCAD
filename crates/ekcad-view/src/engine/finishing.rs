//! Sculpting tools beyond the brush, bringing shapes in, taking colours apart,
//! measuring, lining up, looking inside, and checks before printing.

use super::*;
use crate::worker::Brought;
use ekcad_core::brush::{edit_mask, mask_area, paint_area};
use ekcad_core::design::{FileBytes, stamp};
use ekcad_core::simplify::refine;
use glam::{Affine3A, DVec2, Mat4};

/// What a press on the open sculpt does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Touch {
    Brush,
    /// Paints a whole area: up to its edges, or as far as its colour goes.
    Bucket { edges: bool },
    /// Protects a whole area up to its edges. Shift frees it.
    Hold,
    /// Takes the colour under the pointer.
    Pick,
}

impl Touch {
    pub fn of(tool: &str) -> Self {
        match tool {
            "paintFace" => Self::Bucket { edges: true },
            "paintColor" => Self::Bucket { edges: false },
            "maskFace" => Self::Hold,
            "pick" => Self::Pick,
            _ => Self::Brush,
        }
    }
}

/// How the view is cut open, along an axis of the scene.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    pub axis: usize,
    /// Null for the middle of everything.
    pub at: Option<f64>,
    pub flip: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SectionState {
    pub axis: usize,
    pub at: f64,
    pub flip: bool,
    pub range: [f64; 2],
}

/// The results of measuring, as label and value.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Measured {
    pub rows: Vec<(String, Amount)>,
    pub spots: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Amount {
    Mm(f64),
    Degrees(f64),
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SculptInfo {
    step: StepId,
    paused: bool,
    /// The original has changed since it was last sculpted.
    behind: bool,
    /// There is an earlier version that can be brought back.
    earlier: bool,
    /// Places where detail got lost.
    lost: usize,
}

/// Something that was clicked while measuring.
#[derive(Clone, Copy, Debug)]
pub(super) struct Spot {
    point: DVec3,
    kind: Kinds,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kinds {
    Point,
    Line { dir: DVec3, length: f64 },
    Round { normal: DVec3, radius: f64, length: f64 },
    Curve { length: f64 },
    Flat { normal: DVec3 },
}

impl Kinds {
    fn normal(self) -> Option<DVec3> {
        match self {
            Self::Flat { normal } | Self::Round { normal, .. } => Some(normal),
            _ => None,
        }
    }
}

/// The picture behind a sketch, on the graphics card.
pub(super) struct Backdrop {
    stamp: u64,
    pub opacity: u8,
    pub model: Model,
}

/// Dots along the longer side of such a picture.
pub(super) const DOTS: u32 = 512;
/// Sculpting never adds triangles beyond this.
const MOST: usize = 5_000_000;

impl Engine {
    /// Stopping is not a problem to warn about.
    pub(super) fn failed(&mut self, e: String) {
        if e == STOPPED { self.state.notice = Some(e) } else { self.state.warning = Some(e) }
    }

    pub(super) fn progress(&self) -> Option<f32> {
        use std::sync::atomic::Ordering::Relaxed;
        let of = self.control.of.load(Relaxed);
        (of > 1 && self.shown_rev != self.rev).then(|| self.control.at.load(Relaxed) as f32 / of as f32)
    }

    // ---- Sculpting ----

    pub(super) fn touch_sculpt(&mut self, hit: Hit, shift: bool) {
        let images = self.images();
        let Some(live) = &mut self.live else { return };
        let mut tris = vec![hit.tri];
        for i in images.iter().skip(1) {
            // The same place on the other side, if the surface comes near it.
            let (p, n) = (i.point(hit.point), i.direction(hit.normal));
            let near = live.mesh.raycast(p + n * 0.5, -n).filter(|h| h.distance < 1.5);
            tris.extend(near.map(|h| h.tri));
        }
        match self.touch {
            Touch::Pick => {
                let v = live.mesh.tris[hit.tri as usize].map(|i| i as usize);
                let nearest = v.into_iter().min_by(|a, b| {
                    let far = |v: usize| live.mesh.positions[v].distance_squared(hit.point);
                    far(*a).total_cmp(&far(*b))
                });
                self.paint = nearest.map_or(0, |v| ekcad_core::color::nearest(live.mesh.colors[v]));
                self.brush.color = rgba(self.paint);
                return;
            }
            Touch::Bucket { edges } => {
                live.mesh.begin_stroke();
                paint_area(&mut live.mesh, &tris, rgba(self.paint), edges);
            }
            Touch::Hold => {
                live.mesh.begin_stroke();
                mask_area(&mut live.mesh, &tris, !shift);
            }
            Touch::Brush => {}
        }
        self.finish_stroke();
    }

    pub(super) fn edit_mask(&mut self, edit: MaskEdit) {
        self.finish_stroke();
        if let Some(live) = &mut self.live {
            live.mesh.begin_stroke();
            edit_mask(&mut live.mesh, edit, rgba(self.paint));
            self.finish_stroke();
        }
    }

    /// Swaps the open mesh for another one, and hands back the old one.
    pub(super) fn replace_live(&mut self, mut mesh: SculptMesh) -> SculptMesh {
        let Some(live) = &mut self.live else { return mesh };
        mesh.take_dirty();
        live.drawn = self.gpu.model(&mesh.gpu_vertices(0..mesh.positions.len()), mesh.tris.as_flattened());
        live.changed = true;
        std::mem::replace(&mut live.mesh, mesh)
    }

    /// Cuts long edges where the last stroke went. Gives what undo needs for
    /// the stroke, whether or not anything was cut.
    pub(super) fn add_detail(&mut self, mut step: UndoStep) -> Entry {
        let mut spots = std::mem::take(&mut self.stroked);
        let Some(live) = self.live.as_mut().filter(|_| self.detail && !spots.is_empty()) else { return Entry::Stroke(step) };
        if self.brush.tool == Tool::Grab
            && let Some(end) = self.cursor
        {
            // What was pulled out lies between the start and the end.
            let start = spots[0];
            spots.extend((1..=16).map(|i| start.lerp(end.point, i as f32 / 16.0)));
        }
        let every = spots.len().div_ceil(400);
        let spots: Vec<Vec3> = spots.into_iter().step_by(every).collect();
        let radius = self.brush.radius / live.place.scale as f32;
        let mesh = live.mesh.to_trimesh();
        let count = mesh.tris.len();
        let fine = refine(mesh, (radius * 0.1).max(0.03), MOST, |p| spots.iter().any(|s| s.distance_squared(p) < radius * radius));
        let same = fine.tris.len() == count;
        let mut fine = SculptMesh::new(fine);
        if let Some(keep) = live.base.as_ref().filter(|_| !same).and_then(|p| p.keep.clone()) {
            fine = fine.guarded_as(&keep, live.mesh.guard.as_deref());
        }
        if same {
            return Entry::Stroke(step);
        }
        let mut old = self.replace_live(fine);
        // From after the stroke back to before it.
        old.swap(&mut step);
        old.take_dirty();
        Entry::Mesh(Box::new(old))
    }

    pub(super) fn sculpt_info(&self, id: BodyId) -> Option<SculptInfo> {
        let step = self.design.step(id.0)?;
        let Op::Sculpt { input, source, paused, .. } = &step.op else { return None };
        let behind = *source != 0 && self.shown.body(*input).is_some_and(|b| source_of(b) != *source);
        let lost = self.item(id).map_or(0, |i| i.part.marks.len());
        Some(SculptInfo { step: id.0, paused: *paused, behind, earlier: step.before.is_some() || behind && !paused && step.layer.is_some(), lost })
    }

    pub(super) fn bring_back(&mut self, step: StepId) {
        let Some(info) = self.sculpt_info(BodyId(step, 0)).filter(|i| i.earlier) else { return };
        let Some(s) = self.design.step(step) else { return };
        let Some(layer) = (if info.behind { &s.layer } else { &s.before }).clone() else { return };
        let Some(item) = self.item(BodyId(step, 0)) else { return };
        // Next to the one that is there now.
        let own = layer.0.bounds();
        let wide = (item.bounds.size().x + own.size().max_element() * item.place.scale as f32) as f64 / 2.0 + 10.0;
        let place = Placement::at(DVec3::X * wide).then(&item.place);
        let name = format!("{} before the change", body_name(&self.design, BodyId(step, 0)));
        self.change(|d, s| {
            let id = d.next;
            let op = Op::Kept { stamp: id as u64 };
            let new = d.add(op, vec![Out { name, place, ..Default::default() }]);
            if let Some(step) = d.step_mut(new) {
                step.layer = Some(layer);
            }
            *s = vec![BodyId(new, 0)];
        });
    }

    // ---- Colours ----

    pub(super) fn take_apart(&mut self) {
        let [id] = self.selection[..] else {
            self.state.warning = Some("Select one body first.".into());
            return;
        };
        if self.design.user_of(id).is_some() {
            self.state.warning = Some("Ungroup this body first.".into());
            return;
        }
        let Some(part) = self.item(id).map(|i| i.part.clone()) else { return };
        let (parts, count) = match ekcad_core::pieces::split(&part, ekcad_core::pieces::MOST) {
            Ok(p) => p,
            Err(e) => return self.state.warning = Some(e),
        };
        if count < 2 {
            self.state.warning = Some("This body is one piece. Nothing in it is separate.".into());
            return;
        }
        let Some(from) = self.design.out(id) else { return };
        // Each keeps the color it has now.
        let out = Out { hole: from.hole, color: from.color.filter(|_| from.faces.is_empty()), ..Default::default() };
        let made = parts.len();
        self.change(|d, s| {
            let step = d.add(Op::Pieces { input: id }, vec![out; made]);
            *s = (0..made).map(|i| BodyId(step, i as u8)).collect();
        });
        self.state.notice = Some(if count > made {
            format!("{count} pieces were found. The smallest {} are together in the last body.", count - made + 1)
        } else {
            format!("Split into {made} objects.")
        });
    }

    pub(super) fn by_color(&mut self, depth: f64) {
        let [id] = self.selection[..] else {
            self.state.warning = Some("Select one body first.".into());
            return;
        };
        if self.design.user_of(id).is_some() {
            self.state.warning = Some("Ungroup this body first.".into());
            return;
        }
        let Some(part) = self.item(id).map(|i| i.part.clone()) else { return };
        let colors = match part.colors() {
            Ok(c) => c,
            Err(e) => return self.state.warning = Some(e),
        };
        if colors.len() < 2 {
            self.state.warning = Some("This body has only one color. Paint it first.".into());
            return;
        }
        let name = body_name(&self.design, id);
        let filaments = ekcad_core::color::complete(&self.design.filaments);
        let outs = colors.iter().map(|&c| Out { name: format!("{name} {}", filaments[c as usize % filaments.len()].name.to_lowercase()), color: Some(c), ..Default::default() });
        let outs: Vec<Out> = outs.collect();
        self.change(|d, s| {
            let count = outs.len() as u8;
            let step = d.add(Op::ByColor { input: id, depth, colors }, outs);
            *s = (0..count).map(|i| BodyId(step, i)).collect();
        });
    }

    // ---- Shapes from files ----

    pub(super) fn brought(&mut self, path: &Path, b: Brought) {
        self.finish_open();
        let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        // In the middle of the work plane, standing on it.
        let foot = DVec3::new(b.bounds.center().x as f64, b.bounds.center().y as f64, b.bounds.min.z as f64);
        let place = self.plane.then(&Placement::at(-foot));
        let count = b.names.len();
        let outs: Vec<Out> = b.names.into_iter().map(|name| Out { name: name.chars().take(80).collect(), place, ..Default::default() }).collect();
        let size = b.bounds.size().max_element();
        self.change(|d, s| {
            let step = d.add(Op::Import { name: stem, format: b.format, scale: 1.0, stamp: stamp(&b.bytes) }, outs);
            if let Some(new) = d.step_mut(step) {
                new.file = Some(FileBytes(Arc::new(b.bytes)));
            }
            *s = (0..count).map(|i| BodyId(step, i as u8)).collect();
        });
        self.state.notice = Some(match size {
            s if s < 1.0 => format!("{} is only {s:.2} mm large. It may be in another unit, which you can choose in its properties.", file_name(path)),
            s if s > 2000.0 => format!("{} is {:.1} m large. It may be in another unit, which you can choose in its properties.", file_name(path), s / 1000.0),
            _ => format!("Added {}", file_name(path)),
        });
    }

    pub(super) fn set_import(&mut self, step: StepId, new: f64) {
        if !(1e-4..=1e4).contains(&new) {
            self.state.warning = Some("This scale cannot be used.".into());
            return;
        }
        let Some(Op::Import { scale: old, .. }) = self.design.step(step).map(|s| &s.op) else { return };
        let grow = new / old;
        let all = self.items.iter().filter(|i| i.id.0 == step).map(|i| i.part.bounds).reduce(Aabb::union);
        let Some(b) = all else { return };
        // The middle of the underside stays where it is.
        let foot = DVec3::new(b.center().x as f64, b.center().y as f64, b.min.z as f64);
        self.change(|d, _| {
            let Some(s) = d.step_mut(step) else { return };
            if let Op::Import { scale, .. } = &mut s.op {
                *scale = new;
            }
            for o in &mut s.outs {
                o.place.pos += o.place.rot * (foot * (1.0 - grow) * o.place.scale);
            }
        });
    }

    // ---- Lining up ----

    /// Selected bodies with their boxes in the work plane.
    fn boxes(&self) -> Vec<(BodyId, handles::Marks, bool)> {
        let one = |id: &BodyId| {
            let locked = self.design.out(*id).is_some_and(|o| o.locked);
            Some((*id, self.box_in(&self.plane, self.item(*id)?), locked))
        };
        self.selection.iter().filter_map(one).collect()
    }

    fn shift_all(&mut self, axis: usize, by: Vec<(BodyId, f64)>) {
        let dir = self.plane.rot * DVec3::AXES[axis];
        self.change(|d, _| {
            for (id, by) in by.into_iter().filter(|b| b.1.abs() > 1e-9) {
                let outer = outer(d, id);
                if let Some(o) = d.out_mut(id) {
                    o.place = outer.inverse().then(&Placement::at(dir * by)).then(&outer).then(&o.place);
                }
            }
        });
    }

    pub(super) fn align(&mut self, axis: usize, to: usize) {
        let boxes = self.boxes();
        if boxes.len() < 2 {
            self.state.warning = Some("Select two or more bodies to line them up.".into());
            return;
        }
        // Locked bodies stay, and the others go to them.
        let fixed: Vec<_> = boxes.iter().filter(|b| b.2).collect();
        let base: Vec<_> = if fixed.is_empty() { boxes.iter().collect() } else { fixed };
        let low = base.iter().map(|b| b.1[axis][0]).fold(f64::MAX, f64::min);
        let high = base.iter().map(|b| b.1[axis][2]).fold(f64::MIN, f64::max);
        let goal = [low, (low + high) / 2.0, high][to];
        self.shift_all(axis, boxes.iter().filter(|b| !b.2).map(|b| (b.0, goal - b.1[axis][to])).collect());
    }

    pub(super) fn distribute(&mut self, axis: usize) {
        let mut boxes = self.boxes();
        if boxes.len() < 3 {
            self.state.warning = Some("Select three or more bodies to spread them evenly.".into());
            return;
        }
        if boxes.iter().any(|b| b.2) {
            self.state.warning = Some("Locked bodies stay as they are. Unlock them first.".into());
            return;
        }
        boxes.sort_by(|a, b| a.1[axis][1].total_cmp(&b.1[axis][1]));
        let (first, last) = (boxes[0].1[axis][0], boxes[boxes.len() - 1].1[axis][2]);
        let wide: f64 = boxes.iter().map(|b| b.1[axis][2] - b.1[axis][0]).sum();
        let gap = (last - first - wide) / (boxes.len() - 1) as f64;
        let mut at = first;
        let mut by = Vec::new();
        for (id, b, _) in &boxes {
            by.push((*id, at - b[axis][0]));
            at += b[axis][2] - b[axis][0] + gap;
        }
        self.shift_all(axis, by);
    }

    /// Flat faces and the middles of round edges of other bodies, for snapping.
    pub(super) fn shape_marks(&self) -> Vec<handles::Marks> {
        let back = self.plane.inverse();
        let mut out: Vec<handles::Marks> = Vec::new();
        let mut put = |k: usize, v: f64| {
            if out.len() < 2000 && !out.iter().any(|m| (m[k][0] - v).abs() < 1e-6) {
                let mut m = [[f64::NAN; 3]; 3];
                m[k] = [v; 3];
                out.push(m);
            }
        };
        for i in self.items.iter().filter(|i| !i.used && !i.hidden && !self.selection.contains(&i.id)) {
            for f in i.part.faces.iter().filter(|f| f.flat) {
                let n = back.rot * (i.place.rot * f.normal.as_dvec3());
                if let Some(k) = (0..3).find(|k| n[*k].abs() > 0.99999) {
                    put(k, back.point(i.place.point(f.center.as_dvec3()))[k]);
                }
            }
            for e in i.part.edges.iter().filter(|e| !e.seam) {
                let Some((center, normal)) = e.axis() else { continue };
                let straight = (e.points[0].as_dvec3() - center).cross(normal).length() < 1e-3;
                let n = back.rot * (i.place.rot * normal);
                if let Some(k) = (0..3).find(|k| !straight && n[*k].abs() > 0.99999) {
                    let p = back.point(i.place.point(center));
                    (0..3).filter(|j| *j != k).for_each(|j| put(j, p[j]));
                }
            }
        }
        out
    }

    // ---- Looking inside ----

    fn section_range(&self, axis: usize) -> [f64; 2] {
        let all = self.items.iter().filter(|i| self.is_drawn(i)).map(|i| i.bounds).reduce(Aabb::union);
        all.map_or([-50.0, 50.0], |b| [b.min[axis] as f64, b.max[axis] as f64])
    }

    pub(super) fn section_state(&self) -> Option<SectionState> {
        let Section { axis, at, flip } = self.section?;
        let axis = axis.min(2);
        let range = self.section_range(axis);
        Some(SectionState { axis, at: at.unwrap_or((range[0] + range[1]) / 2.0), flip, range })
    }

    /// What lies further along the direction than the distance is cut away.
    pub(super) fn section_plane(&self) -> Option<(DVec3, f64)> {
        // Drawing boards and other modes show their own things.
        if self.sketching.is_some() {
            return None;
        }
        let s = self.section_state()?;
        let side = if s.flip { -1.0 } else { 1.0 };
        Some((DVec3::AXES[s.axis] * side, s.at * side))
    }

    pub(super) fn is_cut(&self, p: DVec3) -> bool {
        self.section_plane().is_some_and(|(n, w)| n.dot(p) > w + 1e-3)
    }

    /// The pointer's ray, from where it enters the part that is left.
    pub(super) fn cut_ray(&self, at: Vec2) -> Option<(DVec3, DVec3)> {
        let (eye, ray) = self.ray(at);
        let Some((n, w)) = self.section_plane().filter(|(n, w)| n.dot(eye) > *w) else { return Some((eye, ray)) };
        let slope = ray.dot(n);
        (slope < -1e-9).then(|| (eye + ray * ((w - n.dot(eye)) / slope), ray))
    }

    // ---- Measuring ----

    pub(super) fn measure(&mut self, at: Vec2, more: bool) {
        let Some(spot) = self.spot_at(at) else {
            self.spots.clear();
            return;
        };
        if self.spots.len() >= 2 && !more {
            self.spots.clear();
        } else if self.spots.len() >= 2 {
            self.spots.pop();
        }
        self.spots.push(spot);
    }

    fn spot_at(&self, at: Vec2) -> Option<Spot> {
        if let Some(Aim::Edge(body, n)) = self.edge_at(at) {
            let i = self.item(body)?;
            let e = &i.part.edges[n as usize];
            let [a, b] = [e.points[0], e.points[e.points.len() - 1]].map(|p| i.place.point(p.as_dvec3()));
            // A corner, if the pointer is on one.
            let corner = [a, b].into_iter().find(|p| self.camera.project(p.as_vec3(), self.view_size()).is_some_and(|q| q.distance(at) < 9.0));
            if let Some(point) = corner.filter(|_| a.distance(b) >= 1e-4) {
                return Some(Spot { point, kind: Kinds::Point });
            }
            return Some(edge_spot(i, n));
        }
        let (id, point, _, face) = self.pick(at)?;
        let i = self.item(id)?;
        let flat = face.map(|f| &i.part.faces[f as usize]).filter(|f| f.flat);
        Some(match flat {
            Some(f) => Spot { point, kind: Kinds::Flat { normal: i.place.rot * f.normal.as_dvec3() } },
            None => Spot { point, kind: Kinds::Point },
        })
    }

    pub(super) fn measured(&self) -> Option<Measured> {
        let on = self.state.mode == Mode::Measure && self.live.is_none();
        on.then(|| Measured { rows: between(&self.spots), spots: self.spots.len() })
    }

    // ---- Before printing ----

    pub(super) fn check_print(&mut self, selected: bool) {
        let only = if selected { self.selection.clone() } else { vec![] };
        self.state.busy = Some("Checking".into());
        self.job(Job::Check { design: self.current(), only, output: self.output });
    }

    // ---- Pictures behind sketches ----

    pub(super) fn put_picture(&mut self, path: &Path) -> Result<(), String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{} could not be read: {e}", file_name(path)))?;
        let (w, h, _) = ekcad_core::trace::dots(&bytes, DOTS)?;
        let stamp = stamp(&bytes);
        let step = self.open.as_ref().map(|o| o.step).ok_or("Open a sketch first.")?;
        if let Some(s) = self.design.step_mut(step) {
            s.file = Some(FileBytes(Arc::new(bytes)));
        }
        let new = ekcad_core::sketch::Picture { at: DVec2::ZERO, width: 100.0, ratio: h as f64 / w as f64, opacity: 0.6, stamp };
        self.set_picture(new)
    }

    /// Sends the picture to the graphics card when it is new.
    pub(super) fn load_backdrop(&mut self) {
        let wanted = self.sketching.as_ref().and_then(|s| Some((s.step, s.sketch.picture?)));
        let Some((step, p)) = wanted else {
            self.backdrop = None;
            return;
        };
        let opacity = (p.opacity * 255.0) as u8;
        if self.backdrop.as_ref().is_some_and(|b| b.stamp == p.stamp && b.opacity == opacity) {
            return;
        }
        let Some(file) = self.design.step(step).and_then(|s| s.file.clone()) else { return };
        self.backdrop = picture_model(&self.gpu, &file.0, p.stamp, opacity, false).map(Rc::new);
    }

    pub(super) fn draw_backdrop<'a>(&self, picture: Option<&'a Backdrop>, f: &mut Frame<'a>) {
        let (Some(b), Some(s)) = (picture, &self.sketching) else { return };
        let Some(p) = s.sketch.picture else { return };
        let own = Mat4::from_scale_rotation_translation(
            Vec3::new(p.width as f32, (p.width * p.ratio) as f32, 1.0),
            glam::Quat::IDENTITY,
            Vec3::new(p.at.x as f32, p.at.y as f32, -0.02),
        );
        let model = Mat4::from(Affine3A::from(s.plane.matrix().as_affine3())) * own;
        f.pictures.push((&b.model, Style { model, look: Vec4::X, ..Default::default() }));
    }

    // ---- Drawing ----

    pub(super) fn draw_finishing(&self, f: &mut Frame) {
        let size = self.view_size();
        let camera = &self.camera;
        let mut ink = sketching::Ink { camera, size, plane: Placement::default(), out: &mut f.marks };
        if self.state.mode == Mode::Measure && self.live.is_none() {
            const BLUE: Rgba = [110, 190, 255, 255];
            for s in &self.spots {
                match s.kind {
                    Kinds::Line { dir, length } => ink.stroke((s.point - dir * length / 2.0).as_vec3(), (s.point + dir * length / 2.0).as_vec3(), 3.5, BLUE),
                    Kinds::Round { normal, radius, .. } => {
                        let (u, v) = normal.any_orthonormal_pair();
                        let at = |i: usize| {
                            let (s2, c) = (i as f64 / 64.0 * std::f64::consts::TAU).sin_cos();
                            (s.point + (u * c + v * s2) * radius).as_vec3()
                        };
                        ink.path(&(0..=64).map(at).collect::<Vec<_>>(), 3.0, BLUE);
                    }
                    _ => {}
                }
                if let Some(n) = s.kind.normal() {
                    let mm = camera.mm_per_point(s.point.as_vec3(), size) as f64;
                    ink.stroke(s.point.as_vec3(), (s.point + n * 22.0 * mm).as_vec3(), 2.0, BLUE);
                }
                ink.dot(s.point.as_vec3(), 9.0, ORANGE);
            }
            if let [a, b] = self.spots[..] {
                ink.stroke(a.point.as_vec3(), b.point.as_vec3(), 2.0, ORANGE);
            }
        }
        // Walls that are too thin, and places where sculpting got lost.
        const RED: Rgba = [255, 70, 80, 230];
        if self.live.is_none() {
            for c in self.state.check.iter().flatten() {
                c.spots.iter().for_each(|p| ink.dot(*p, 6.0, RED));
            }
            for i in self.items.iter().filter(|i| self.selection.contains(&i.id)) {
                i.part.marks.iter().for_each(|p| ink.dot(i.place.point(p.as_dvec3()).as_vec3(), 6.0, RED));
            }
        }
    }
}

/// A picture as a sheet with one vertex for every dot, from -0.5 to 0.5.
pub(super) fn picture_model(gpu: &Gpu, bytes: &[u8], stamp: u64, opacity: u8, flipped: bool) -> Option<Backdrop> {
    let (w, h, dots) = ekcad_core::trace::dots(bytes, DOTS).ok()?;
    let vertices: Vec<GpuVertex> = (0..dots.len())
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let c = dots[y * w + if flipped { w - 1 - x } else { x }];
            GpuVertex {
                position: Vec3::new(x as f32 / (w - 1).max(1) as f32 - 0.5, 0.5 - y as f32 / (h - 1).max(1) as f32, 0.0),
                normal: Vec3::Z,
                color: [c[0], c[1], c[2], (c[3] as u16 * opacity as u16 / 255) as u8],
            }
        })
        .collect();
    let mut index = Vec::with_capacity(w * h * 6);
    for y in 1..h as u32 {
        for x in 1..w as u32 {
            let at = |x: u32, y: u32| y * w as u32 + x;
            index.extend([at(x - 1, y - 1), at(x - 1, y), at(x, y), at(x - 1, y - 1), at(x, y), at(x, y - 1)]);
        }
    }
    Some(Backdrop { stamp, opacity, model: gpu.model(&vertices, &index) })
}

/// What there is to know about an edge.
pub(super) fn edge_spot(i: &Item, n: u32) -> Spot {
    let e = &i.part.edges[n as usize];
    let world: Vec<DVec3> = e.points.iter().map(|p| i.place.point(p.as_dvec3())).collect();
    let closed = world[0].distance(world[world.len() - 1]) < 1e-4;
    let length: f64 = world.windows(2).map(|w| w[0].distance(w[1])).sum();
    match e.axis() {
        Some((c, d)) => {
            let (c, d) = (i.place.point(c), i.place.rot * d);
            if (world[0] - c).cross(d).length() < 1e-3 {
                Spot { point: c, kind: Kinds::Line { dir: d, length } }
            } else {
                let radius = world[0].distance(c);
                // The drawn edge has corners, a circle does not.
                let length = if closed { std::f64::consts::TAU * radius } else { length };
                Spot { point: c, kind: Kinds::Round { normal: d, radius, length } }
            }
        }
        None => Spot { point: world[world.len() / 2], kind: Kinds::Curve { length } },
    }
}

/// The middle of a face.
pub(super) fn face_spot(i: &Item, n: u32) -> Spot {
    let f = &i.part.faces[n as usize];
    let kind = if f.flat { Kinds::Flat { normal: i.place.rot * f.normal.as_dvec3() } } else { Kinds::Point };
    Spot { point: i.place.point(f.center.as_dvec3()), kind }
}

pub(super) fn point_spot(point: DVec3) -> Spot {
    Spot { point, kind: Kinds::Point }
}

/// The sizes of one thing, or the distances between two.
pub(super) fn between(spots: &[Spot]) -> Vec<(String, Amount)> {
    use Amount::*;
    let mut rows: Vec<(String, Amount)> = Vec::new();
    let mut put = |label: &str, v| rows.push((label.into(), v));
    match spots[..] {
        [a] => match a.kind {
            Kinds::Line { length, .. } | Kinds::Curve { length } => put("Length", Mm(length)),
            Kinds::Round { radius, length, .. } => {
                put("Radius", Mm(radius));
                put("Diameter", Mm(radius * 2.0));
                put("Length", Mm(length));
            }
            Kinds::Point | Kinds::Flat { .. } => {
                ["X", "Y", "Z"].iter().zip(a.point.to_array()).for_each(|(l, v)| put(l, Mm(v)));
            }
        },
        [a, b] => {
            let by = b.point - a.point;
            let fold = |x: f64| x.abs().clamp(0.0, 1.0).acos().to_degrees();
            let parallel = |d: f64| d.abs() > 0.999_999;
            match (a.kind, b.kind) {
                (Kinds::Flat { normal: n }, Kinds::Flat { normal: m }) if parallel(n.dot(m)) => put("Between the faces", Mm(by.dot(n).abs())),
                (Kinds::Flat { normal: n }, Kinds::Flat { normal: m }) => put("Angle", Degrees(180.0 - n.dot(m).clamp(-1.0, 1.0).acos().to_degrees())),
                (Kinds::Line { dir: d, .. }, Kinds::Line { dir: e, .. }) if parallel(d.dot(e)) => put("Between the edges", Mm(by.reject_from(d).length())),
                (Kinds::Line { dir: d, .. }, Kinds::Line { dir: e, .. }) => put("Angle", Degrees(fold(d.dot(e)))),
                (Kinds::Line { dir: d, .. }, Kinds::Flat { normal: n }) | (Kinds::Flat { normal: n }, Kinds::Line { dir: d, .. }) => {
                    let angle = 90.0 - fold(d.dot(n));
                    if angle < 0.001 { put("To the face", Mm(by.dot(n).abs())) } else { put("Angle", Degrees(angle)) }
                }
                (Kinds::Flat { normal: n }, _) | (_, Kinds::Flat { normal: n }) => put("To the face", Mm(by.dot(n).abs())),
                (Kinds::Line { dir: d, .. }, _) | (_, Kinds::Line { dir: d, .. }) => put("To the edge", Mm(by.reject_from(d).length())),
                _ => {}
            }
            if let (Kinds::Round { .. }, Kinds::Round { .. }) = (a.kind, b.kind) {
                put("Between the middles", Mm(by.length()));
            } else {
                put("Between the points", Mm(by.length()));
            }
            ["Along X", "Along Y", "Along Z"].iter().zip(by.to_array()).for_each(|(l, v)| put(l, Mm(v.abs())));
        }
        _ => {}
    }
    rows
}
