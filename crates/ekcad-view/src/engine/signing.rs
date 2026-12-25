//! Sign mode: artwork, plate and segments of one sign, in a flat view drawn by
//! the interface and in the 3D view next to it.

use super::*;
use ekcad_core::import::Import;
use ekcad_core::planar::triangles;
use ekcad_core::sign::{
    Art, Basic, BasicKind, Edge, Height, Imported, Inlay, Layout, Lettering, Level, Look, Mount, MountKind, PLATE, Picture, Plate, Pose, Segment, Sign, Source,
    Spot, imported,
};
use glam::DVec2;

pub(super) struct Signing {
    /// None until there is something on it.
    pub step: Option<StepId>,
    pub picked: Vec<Spot>,
    /// Artwork that is picked as a whole, also when it gets more segments.
    whole: Option<u32>,
    hot: Option<Spot>,
    hot_arrow: bool,
    /// Highlights over the segments: areas and outlines.
    sheets: Vec<GpuVertex>,
    lines: Vec<GpuVertex>,
    camera: Camera,
    /// Turn the view to the sign once it has been built.
    look: bool,
    /// Keep all of it in view as it grows, until the user moves the view.
    pub follow: bool,
    /// Drags in the 3D view count down, so they never meet the interface's gestures.
    drags: u64,
}

impl Signing {
    pub fn clear(&mut self) {
        self.picked.clear();
        self.whole = None;
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SignEdit {
    /// Opens a sign, or starts an empty one.
    Open { step: Option<StepId> },
    Close,
    AddText,
    AddShape { kind: BasicKind },
    AddSketch { step: StepId },
    /// Reads an SVG or DXF, or traces a picture.
    Import { path: PathBuf },
    /// Traces the picture of this artwork again.
    Trace { art: u32, colors: usize, backdrop: bool },
    SetArt { art: u32, name: Option<String>, at: Option<[f64; 2]>, turn: Option<f64>, scale: Option<f64> },
    SetText { art: u32, text: Lettering },
    SetShape { art: u32, shape: Basic },
    RemoveArt { art: u32 },
    /// Back to front.
    MoveArt { art: u32, to: usize },
    CopyArt { art: u32 },
    Pick { spots: Vec<Spot>, extend: bool },
    /// All artwork, one piece of it, or everything like what is picked.
    PickAll,
    PickArt { art: u32 },
    PickColor { color: u8 },
    PickHeight,
    /// For the picked segments. Null goes back to what the artwork says.
    Height { height: Option<Height> },
    Color { color: Option<u8> },
    Edge { edge: Option<Edge> },
    ColorHeight { color: u8, height: Height },
    Plate { plate: Plate },
    Settings { layer: f64, snap: bool, line: f64, bands: bool, inlay: Option<Inlay> },
    AddLevel { height: f64 },
    SetLevel { level: Level },
    RemoveLevel { id: u32 },
    AddMount { kind: MountKind },
    SetMount { mount: Mount },
    RemoveMount { id: u32 },
}

/// Which part of a look is changed.
#[derive(Clone, Copy)]
enum Part {
    Height(Option<Height>),
    Color(Option<u8>),
    Edge(Option<Edge>),
}

impl Part {
    fn put(self, l: &mut Look) {
        match self {
            Part::Height(h) => l.height = h,
            Part::Color(c) => l.color = c,
            Part::Edge(e) => l.edge = e,
        }
    }
    fn none(self) -> Self {
        match self {
            Part::Height(_) => Part::Height(None),
            Part::Color(_) => Part::Color(None),
            Part::Edge(_) => Part::Edge(None),
        }
    }
    fn is_none(self) -> bool {
        matches!(self, Part::Height(None) | Part::Color(None) | Part::Edge(None))
    }
}

/// A segment without its outline.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SegmentRow {
    pub spot: Spot,
    pub color: u8,
    pub raise: f64,
    pub area: f64,
    pub look: Look,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignState {
    pub step: Option<StepId>,
    /// Everything but the outlines of imported artwork.
    pub sign: Sign,
    pub segments: Vec<SegmentRow>,
    pub picked: Vec<Spot>,
    pub hot: Option<Spot>,
    pub warnings: Vec<String>,
    pub problem: Option<String>,
    /// How many places are too thin.
    pub thin: usize,
    pub bounds: [DVec2; 2],
    /// The outlines have changed when this has.
    pub revision: u64,
    /// Signs that can be opened.
    pub others: Vec<(StepId, String)>,
}

/// The layout on screen. Two are the same only if they are the same object.
#[derive(Clone, Default)]
pub struct Flat(Option<Arc<Layout>>);

impl PartialEq for Flat {
    fn eq(&self, o: &Self) -> bool {
        self.revision() == o.revision()
    }
}
impl std::fmt::Debug for Flat {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Flat({})", self.revision())
    }
}

/// Outlines for the flat view, as SVG paths with y pointing down.
#[derive(Default, Serialize)]
pub struct Outlines {
    revision: u64,
    segments: Vec<(Spot, String)>,
    thin: Vec<String>,
    poses: Vec<Pose>,
}

impl Flat {
    fn revision(&self) -> u64 {
        self.0.as_ref().map_or(0, |l| l.stamp)
    }
    pub fn outlines(&self) -> Outlines {
        let Some(l) = &self.0 else { return Outlines::default() };
        let path = |loops: &ekcad_core::planar::Loops| {
            use std::fmt::Write;
            let mut out = String::new();
            for l in loops {
                for (i, p) in l.iter().enumerate() {
                    let _ = write!(out, "{}{:.3} {:.3}", if i == 0 { 'M' } else { 'L' }, p.x, -p.y);
                }
                out.push('Z');
            }
            out
        };
        Outlines {
            revision: self.revision(),
            segments: l.segments.iter().map(|s| (s.spot, path(&s.loops))).collect(),
            thin: l.thin.iter().map(path).collect(),
            poses: l.poses.clone(),
        }
    }
}

impl Engine {
    fn sign(&self) -> Option<(StepId, &Sign)> {
        let step = self.signing.as_ref()?.step?;
        match &self.design.step(step)?.op {
            Op::Sign { sign } => Some((step, sign)),
            _ => None,
        }
    }

    fn layout(&self) -> Option<&Arc<Layout>> {
        self.shown.signs.get(&self.signing.as_ref()?.step?)
    }

    pub(super) fn flat(&self) -> Flat {
        Flat(self.layout().cloned())
    }

    pub(super) fn open_sign(&mut self, step: Option<StepId>) {
        self.state.warning = None;
        if step.is_some_and(|step| !self.design.active().iter().any(|s| s.id == step && s.alive())) {
            self.state.warning = Some("This sign is turned off, or comes after the point the timeline is rolled back to.".into());
            return;
        }
        let camera = self.signing.as_ref().map_or(self.camera, |s| s.camera);
        self.state.mode = Mode::Select;
        self.cut = None;
        self.signing = Some(Signing {
            step,
            picked: vec![],
            whole: None,
            hot: None,
            hot_arrow: false,
            sheets: vec![],
            lines: vec![],
            camera,
            look: true,
            follow: true,
            drags: u64::MAX / 2,
        });
        self.selection = step.map(|s| BodyId(s, 0)).into_iter().collect();
        self.mark_sign();
    }

    pub(super) fn close_sign(&mut self) {
        if let Some(s) = self.signing.take() {
            self.camera = s.camera;
            self.drag = None;
            self.selection = s.step.map(|s| BodyId(s, 0)).into_iter().filter(|id| self.design.out(*id).is_some()).collect();
        }
    }

    /// After undo the sign may be gone, or some of its artwork.
    pub(super) fn check_sign(&mut self) {
        let Some(step) = self.signing.as_ref().and_then(|s| s.step) else { return };
        let there = self.design.active().iter().any(|s| s.id == step && s.alive());
        let art: Vec<u32> = self.sign().map(|s| s.1.art.iter().map(|a| a.id).collect()).unwrap_or_default();
        let Some(s) = &mut self.signing else { return };
        if !there {
            (s.step, s.look, s.follow) = (None, true, true);
        }
        s.picked.retain(|p| there && (p.0 == 0 || art.contains(&p.0)));
    }

    /// Every edit to the sign. The first one makes the step.
    fn edit_sign(&mut self, gesture: u64, edit: impl FnOnce(&mut Sign)) {
        let Some(open) = &self.signing else { return };
        let (at, place) = (open.step, self.plane);
        let put = |d: &mut Design, s: &mut Vec<BodyId>| {
            let step = at.unwrap_or_else(|| d.add(Op::Sign { sign: Sign::default() }, vec![Out { place, ..Default::default() }]));
            let Some(step) = d.step_mut(step) else { return };
            if let Op::Sign { sign } = &mut step.op {
                edit(sign);
            }
            // A colour given to the whole body would hide all others.
            step.outs.iter_mut().for_each(|o| {
                o.color = None;
                o.faces.clear();
            });
            *s = vec![BodyId(step.id, 0)];
        };
        if gesture != 0 && self.gesture == (gesture, self.rev) {
            put(&mut self.design, &mut self.selection);
            self.state.warning = None;
            self.touch();
        } else {
            let before = self.rev;
            self.change(put);
            if self.rev == before {
                return;
            }
        }
        self.gesture = (gesture, self.rev);
        let step = self.selection.first().map(|b| b.0);
        if let Some(s) = &mut self.signing {
            s.step = step;
        }
    }

    /// Below everything that is there already.
    fn free_spot(&self, high: f64) -> DVec2 {
        let own = self.layout().map(|l| {
            l.segments.iter().filter(|s| s.spot.0 != 0).flat_map(|s| s.loops.iter().flatten()).map(|p| p.y).fold(f64::MAX, f64::min)
        });
        own.filter(|y| *y < f64::MAX).map_or(DVec2::ZERO, |y| DVec2::new(0.0, ((y - 3.0 - high / 2.0) * 10.0).round() / 10.0))
    }

    fn add_art(&mut self, name: &str, source: Source, at: DVec2) {
        let mut id = 0;
        self.edit_sign(0, |s| {
            id = s.number();
            let look = Look { height: Some(Height::Mm(1.0)), ..Default::default() };
            s.art.push(Art { id, name: name.into(), source, at, turn: 0.0, scale: 1.0, look });
        });
        // Its segments are not known yet; the largest one always exists.
        if let Some(s) = &mut self.signing {
            (s.picked, s.whole) = (vec![Spot(id, 0, 0)], Some(id));
            s.look |= s.sheets.is_empty() && s.lines.is_empty();
        }
    }

    pub(super) fn artwork_read(&mut self, path: &Path, picture: Option<Picture>, import: Import, art: Option<u32>) -> Result<(), String> {
        if self.signing.is_none() {
            return Err("Sign mode was closed before the drawing was read.".into());
        }
        let source = Source::Import(imported(import, picture, &self.design.filaments));
        match art {
            Some(id) => self.edit_sign(0, |s| {
                // Colours and heights of single segments belonged to the old outlines.
                s.looks.retain(|l| l.0.0 != id);
                if let Some(a) = s.art.iter_mut().find(|a| a.id == id) {
                    a.source = source;
                }
            }),
            None => self.add_art(&path.file_stem().unwrap_or_default().to_string_lossy(), source, DVec2::ZERO),
        }
        Ok(())
    }

    pub(super) fn sign_with(&mut self, action: SignEdit, gesture: u64) {
        use SignEdit as E;
        self.state.notice = None;
        if let E::Open { step } = action {
            return self.open_sign(step);
        }
        if self.signing.is_none() {
            return;
        }
        let art = |s: &mut Sign, id: u32, f: &mut dyn FnMut(&mut Art)| _ = s.art.iter_mut().find(|a| a.id == id).map(f);
        match action {
            E::Open { .. } => {}
            E::Close => self.close_sign(),
            E::AddText => {
                let text = Lettering::default();
                let at = self.free_spot(text.size);
                self.add_art("Text", Source::Text(text), at);
            }
            E::AddShape { kind } => {
                let at = self.free_spot(20.0);
                let name = match kind {
                    BasicKind::Rectangle => "Rectangle",
                    BasicKind::Ellipse => "Ellipse",
                    BasicKind::Polygon => "Polygon",
                    BasicKind::Star => "Star",
                    BasicKind::Heart => "Heart",
                };
                let sides = if kind == BasicKind::Polygon { 6 } else { 5 };
                self.add_art(name, Source::Basic(Basic { kind, width: 20.0, height: 20.0, corner: 0.0, sides }), at);
            }
            E::AddSketch { step } => {
                // A sign can only use what comes before it.
                let place = |id| self.design.steps.iter().position(|s| s.id == id);
                if self.sign().is_some_and(|(sign, _)| place(step) > place(sign)) {
                    self.state.warning = Some("This sketch comes after the sign in the timeline. Move it before the sign first.".into());
                    return;
                }
                let name = sketch_name(&self.design, step);
                self.add_art(&name, Source::Sketch { step }, DVec2::ZERO);
            }
            E::Import { path } => {
                let kind = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
                let picture = matches!(kind.as_str(), "png" | "jpg" | "jpeg").then(|| Picture { path: path.clone(), colors: 4, backdrop: true });
                self.state.busy = Some(if picture.is_some() { "Tracing" } else { "Importing" }.into());
                self.job(Job::Import { path, picture, why: Importing::Sign { art: None } });
            }
            E::Trace { art, colors, backdrop } => {
                let old = self.sign().and_then(|s| s.1.art.iter().find(|a| a.id == art));
                let Some(Source::Import(Imported { picture: Some(p), .. })) = old.map(|a| &a.source) else { return };
                let picture = Picture { colors, backdrop, ..p.clone() };
                self.state.busy = Some("Tracing".into());
                self.job(Job::Import { path: picture.path.clone(), picture: Some(picture), why: Importing::Sign { art: Some(art) } });
            }
            E::SetArt { art: id, name, at, turn, scale } => self.edit_sign(gesture, |s| {
                art(s, id, &mut |a| {
                    if let Some(n) = name.as_ref().map(|n| n.trim()).filter(|n| !n.is_empty()) {
                        a.name = n.chars().take(80).collect();
                    }
                    a.at = at.map_or(a.at, |p| DVec2::from(p).clamp(DVec2::splat(-5000.0), DVec2::splat(5000.0)));
                    a.turn = turn.map_or(a.turn, |t| t.rem_euclid(360.0));
                    a.scale = scale.map_or(a.scale, |s| s.clamp(0.01, 100.0));
                })
            }),
            E::SetText { art: id, text } => self.edit_sign(gesture, |s| {
                art(s, id, &mut |a| {
                    a.source = Source::Text(Lettering { size: text.size.clamp(0.5, 1000.0), text: text.text.chars().take(500).collect(), ..text.clone() })
                })
            }),
            E::SetShape { art: id, shape } => self.edit_sign(gesture, |s| art(s, id, &mut |a| a.source = Source::Basic(shape.clone()))),
            E::RemoveArt { art } => self.edit_sign(0, |s| s.remove_art(art)),
            E::MoveArt { art, to } => self.edit_sign(0, |s| {
                if let Some(from) = s.art.iter().position(|a| a.id == art) {
                    let a = s.art.remove(from);
                    s.art.insert(to.min(s.art.len()), a);
                }
            }),
            E::CopyArt { art } => {
                let mut new = 0;
                self.edit_sign(0, |s| {
                    let Some(mut a) = s.art.iter().find(|a| a.id == art).cloned() else { return };
                    new = s.number();
                    a.id = new;
                    a.at += DVec2::new(5.0, -5.0);
                    s.art.push(a);
                    let looks: Vec<_> = s.looks.iter().filter(|l| l.0.0 == art).map(|l| (Spot(new, l.0.1, l.0.2), l.1)).collect();
                    s.looks.extend(looks);
                });
                if let Some(s) = self.signing.as_mut().filter(|_| new > 0) {
                    (s.picked, s.whole) = (vec![Spot(new, 0, 0)], Some(new));
                }
            }
            E::Pick { spots, extend } => {
                if let Some(s) = &mut self.signing {
                    s.whole = None;
                    if !extend {
                        s.picked = spots;
                    } else {
                        for p in spots {
                            match s.picked.iter().position(|q| *q == p) {
                                Some(i) => _ = s.picked.remove(i),
                                None => s.picked.push(p),
                            }
                        }
                    }
                }
                self.mark_sign();
            }
            E::PickAll => self.pick_where(|s| s.spot.0 != 0),
            E::PickArt { art } => {
                self.pick_where(|s| s.spot.0 == art);
                self.signing.iter_mut().for_each(|s| s.whole = Some(art));
            }
            E::PickColor { color } => self.pick_where(|s| s.color == color && s.spot.0 != 0),
            E::PickHeight => {
                let own = self.picked_segments().first().map(|s| s.raise);
                if let Some(own) = own {
                    self.pick_where(|s| s.spot.0 != 0 && (s.raise - own).abs() < 1e-6);
                }
            }
            E::Height { height } => self.set_look(Part::Height(height), gesture),
            E::Color { color } => self.set_look(Part::Color(color), gesture),
            E::Edge { edge } => self.set_look(Part::Edge(edge), gesture),
            E::ColorHeight { color, height } => {
                let spots: Vec<Spot> =
                    self.layout().iter().flat_map(|l| &l.segments).filter(|s| s.color == color && s.spot != PLATE && !(s.spot.0 == 0 && s.spot.1 == 0)).map(|s| s.spot).collect();
                self.look_for(&spots, Part::Height(Some(height)), gesture);
            }
            E::Plate { plate } => self.edit_sign(gesture, |s| s.plate = plate),
            E::Settings { layer, snap, line, bands, inlay } => {
                self.edit_sign(gesture, |s| (s.layer, s.snap, s.line, s.bands, s.inlay) = (layer, snap, line, bands, inlay))
            }
            E::AddLevel { height } => self.edit_sign(0, |s| {
                let id = s.number();
                s.levels.push(Level { id, name: format!("Height {}", s.levels.len() + 1), height });
            }),
            E::SetLevel { level } => self.edit_sign(gesture, |s| {
                if let Some(l) = s.levels.iter_mut().find(|l| l.id == level.id) {
                    *l = level;
                }
            }),
            E::RemoveLevel { id } => self.edit_sign(0, |s| {
                // What used it stays as high as it was.
                let Some(i) = s.levels.iter().position(|l| l.id == id) else { return };
                let height = Some(Height::Mm(s.levels.remove(i).height));
                let looks = s.looks.iter_mut().map(|l| &mut l.1).chain(s.art.iter_mut().map(|a| &mut a.look));
                looks.filter(|l| l.height == Some(Height::Level(id))).for_each(|l| l.height = height);
            }),
            E::AddMount { kind } => {
                let [lo, hi] = self.layout().map_or([DVec2::splat(-20.0), DVec2::splat(20.0)], |l| l.bounds);
                let (at, size, more) = match kind {
                    MountKind::Screw => (DVec2::new(lo.x + 5.0, (lo.y + hi.y) / 2.0), 3.5, 7.0),
                    MountKind::Keyhole => (DVec2::new((lo.x + hi.x) / 2.0, hi.y - (hi.y - lo.y) * 0.45), 4.0, 8.0),
                    MountKind::Magnet => (DVec2::new((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0), 6.2, 2.0),
                    MountKind::Ring => (DVec2::new(lo.x - 1.0, (lo.y + hi.y) / 2.0), 4.0, 2.0),
                };
                self.edit_sign(0, |s| {
                    let id = s.number();
                    s.mounts.push(Mount { id, kind, at: (at * 10.0).round() / 10.0, size, more });
                });
            }
            E::SetMount { mount } => self.edit_sign(gesture, |s| {
                if let Some(m) = s.mounts.iter_mut().find(|m| m.id == mount.id) {
                    *m = mount;
                }
            }),
            E::RemoveMount { id } => self.edit_sign(0, |s| s.mounts.retain(|m| m.id != id)),
        }
    }

    fn pick_where(&mut self, like: impl Fn(&Segment) -> bool) {
        let picked = self.layout().map(|l| l.segments.iter().filter(|s| like(s)).map(|s| s.spot).collect()).unwrap_or_default();
        if let Some(s) = &mut self.signing {
            (s.picked, s.whole) = (picked, None);
        }
        self.mark_sign();
    }

    fn picked_segments(&self) -> Vec<&Segment> {
        let (Some(s), Some(l)) = (&self.signing, self.layout()) else { return vec![] };
        l.segments.iter().filter(|x| s.picked.contains(&x.spot)).collect()
    }

    fn set_look(&mut self, part: Part, gesture: u64) {
        let spots = self.signing.as_ref().map(|s| s.picked.clone()).unwrap_or_default();
        self.look_for(&spots, part, gesture);
    }

    fn look_for(&mut self, spots: &[Spot], part: Part, gesture: u64) {
        let Some(layout) = self.layout().cloned() else { return };
        self.edit_sign(gesture, |s| {
            if let (Part::Height(Some(Height::Mm(h))), true) = (part, spots.contains(&PLATE)) {
                // The plate itself is as thick as it is high.
                s.plate.thickness = h.max(s.layer);
            }
            let ids: Vec<u32> = s.art.iter().map(|a| a.id).collect();
            for id in ids {
                // Changing all of a piece of artwork also counts for letters typed later.
                let all = layout.segments.iter().filter(|x| x.spot.0 == id).all(|x| spots.contains(&x.spot));
                if all && !part.is_none() && spots.iter().any(|p| p.0 == id) {
                    if let Some(a) = s.art.iter_mut().find(|a| a.id == id) {
                        part.put(&mut a.look);
                    }
                    s.looks.iter_mut().filter(|l| l.0.0 == id).for_each(|l| part.none().put(&mut l.1));
                    s.looks.retain(|l| l.1 != Look::default());
                } else {
                    spots.iter().filter(|p| p.0 == id).for_each(|p| s.set_look(*p, |l| part.put(l)));
                }
            }
            spots.iter().filter(|p| p.0 == 0).for_each(|p| s.set_look(*p, |l| part.put(l)));
        });
    }

    // ---- The 3D view ----

    fn sign_place(&self) -> Option<Placement> {
        let step = self.signing.as_ref()?.step?;
        self.item(BodyId(step, 0)).map(|i| i.place)
    }

    fn sign_at(&self, at: Vec2) -> Option<Spot> {
        let (id, point, normal, _) = self.pick(at)?;
        // The inlay pieces lie next to the sign and are only for show.
        if id.1 != 0 {
            return None;
        }
        let back = self.item(id)?.place.inverse();
        // A little inward, so that a wall belongs to what stands higher.
        let p = back.point(point) - back.rot * normal * 0.02;
        self.layout()?.find(p.truncate()).map(|s| s.spot)
    }

    /// Where the arrow stands, which way it goes, and how high it is.
    fn sign_arrow(&self) -> Option<(DVec3, DVec3, f64)> {
        let place = self.sign_place()?;
        let layout = self.layout()?;
        let picked = self.picked_segments();
        let last = self.signing.as_ref()?.picked.last()?;
        let s = picked.iter().find(|s| s.spot == *last)?;
        let (from, length) = if s.spot == PLATE { (0.0, layout.plate) } else { (layout.plate, s.raise) };
        // The rest of the plate is only what is left between the artwork.
        if s.spot.0 == 0 && s.spot.1 == 0 && s.spot != PLATE {
            return None;
        }
        Some((place.point(s.center.extend(from)), place.rot * DVec3::Z, length * place.scale))
    }

    pub(super) fn hover_sign(&mut self, at: Vec2) {
        let size = self.view_size();
        let arrow = self.sign_arrow().is_some_and(|(foot, up, length)| {
            let mm = self.camera.mm_per_point(foot.as_vec3(), size) as f64;
            (0..9).any(|i| {
                let p = foot + up * (length + (2.0 + i as f64 * 4.0) * mm);
                self.camera.project(p.as_vec3(), size).is_some_and(|q| q.distance(at) < 9.0)
            })
        });
        let hot = if arrow { None } else { self.sign_at(at) };
        if let Some(s) = &mut self.signing {
            (s.hot, s.hot_arrow) = (hot, arrow);
        }
    }

    pub(super) fn press_sign(&mut self, at: Vec2, shift: bool) -> Option<Drag> {
        let s = self.signing.as_mut()?;
        if s.hot_arrow {
            s.drags += 1;
            let gesture = s.drags;
            let (foot, up, length) = self.sign_arrow()?;
            return Some(Drag::Raise { foot, up, shift: length - self.along_arrow(foot, up, at)?, start: at, gesture });
        }
        let Some(hot) = s.hot else { return Some(Drag::Orbit { click: !shift }) };
        if shift || s.picked != [hot] {
            self.sign_with(SignEdit::Pick { spots: vec![hot], extend: shift }, 0);
        }
        // The large flat parts are also what one grabs to turn the view.
        Some(Drag::Orbit { click: false })
    }

    pub(super) fn menu_sign(&mut self, at: Vec2) {
        let spot = self.sign_at(at);
        if spot.is_none_or(|s| self.signing.as_ref().is_some_and(|t| !t.picked.contains(&s))) {
            self.sign_with(SignEdit::Pick { spots: spot.into_iter().collect(), extend: false }, 0);
        }
    }

    pub(super) fn pick_sign(&mut self, at: Vec2) {
        if let Some(spot) = self.sign_at(at) {
            self.sign_with(SignEdit::Pick { spots: vec![spot], extend: false }, 0);
        }
    }

    pub(super) fn raise_sign(&mut self, foot: DVec3, up: DVec3, shift: f64, start: Vec2, at: Vec2, gesture: u64) {
        let (Some(first), Some(now), Some(place), Some((_, sign))) =
            (self.along_arrow(foot, up, start), self.along_arrow(foot, up, at), self.sign_place(), self.sign())
        else {
            return;
        };
        let step = if sign.snap { sign.layer } else { 0.05 };
        // Seen from afar a point covers many layers, so the pointer then moves
        // the height by at most a layer for every 4 points.
        let slow = (step * place.scale / (4.0 * self.camera.mm_per_point(foot.as_vec3(), self.view_size()) as f64)).min(1.0);
        let mm = (((first + shift + (now - first) * slow) / place.scale / step).round() * step * 1000.0).round() / 1000.0;
        if mm.abs() < 500.0 {
            self.set_look(Part::Height(Some(Height::Mm(mm))), gesture);
        }
    }

    /// Prepares the highlights over picked segments and thin places.
    pub(super) fn mark_sign(&mut self) {
        if let Some(art) = self.signing.as_ref().and_then(|s| s.whole) {
            let all: Vec<Spot> = self.layout().iter().flat_map(|l| &l.segments).map(|s| s.spot).filter(|s| s.0 == art).collect();
            if let Some(s) = self.signing.as_mut().filter(|_| !all.is_empty()) {
                s.picked = all;
            }
        }
        let (mut sheets, mut lines) = (vec![], vec![]);
        if let (Some(place), Some(layout)) = (self.sign_place(), self.layout()) {
            let mut mark = |loops: &ekcad_core::planar::Loops, z: f64, fill: Rgba, edge: Rgba| {
                let at = |p: DVec2| place.point(p.extend(z + 0.04)).as_vec3();
                let all: Vec<Vec3> = loops.iter().flatten().map(|p| at(*p)).collect();
                for t in triangles(loops) {
                    sheets.extend(t.map(|i| GpuVertex { position: all[i as usize], normal: Vec3::Z, color: fill }));
                }
                for l in loops {
                    (0..l.len()).for_each(|i| line(&mut lines, at(l[i]), at(l[(i + 1) % l.len()]), edge));
                }
            };
            for s in self.picked_segments() {
                mark(&s.loops, s.top.max(0.0), [255, 150, 60, 60], ORANGE);
            }
            let highest = layout.segments.iter().map(|s| s.top).fold(0.0, f64::max);
            for t in &layout.thin {
                mark(t, highest, [235, 40, 60, 200], [235, 40, 60, 255]);
            }
        }
        // With inlay, the loose pieces lie beside the plate.
        let step = self.signing.as_ref().and_then(|s| s.step);
        let bounds = self.items.iter().filter(|i| Some(i.id.0) == step).map(|i| i.bounds).reduce(Aabb::union);
        let Some(s) = &mut self.signing else { return };
        (s.sheets, s.lines) = (sheets, lines);
        let Some(b) = bounds else { return };
        if s.look {
            s.look = false;
            self.camera = Camera { yaw: -1.35, pitch: 0.85, ..Default::default() };
        } else if !s.follow || self.drag.is_some() {
            return;
        }
        self.fit_box(b);
    }

    pub(super) fn draw_sign(&self, f: &mut Frame) {
        let Some(s) = &self.signing else { return };
        f.sheets.extend(&s.sheets);
        f.top_lines.extend(&s.lines);
        if let (Some(hot), Some(place), Some(layout)) = (s.hot, self.sign_place(), self.layout())
            && let Some(x) = layout.segments.iter().find(|x| x.spot == hot)
        {
            for l in &x.loops {
                let at = |p: DVec2| place.point(p.extend(x.top + 0.04)).as_vec3();
                (0..l.len()).for_each(|i| line(&mut f.top_lines, at(l[i]), at(l[(i + 1) % l.len()]), [255, 196, 140, 255]));
            }
        }
        if let Some((foot, up, length)) = self.sign_arrow() {
            let color = if s.hot_arrow || matches!(self.drag, Some(Drag::Raise { .. })) { ORANGE } else { [84, 142, 245, 255] };
            let size = self.view_size();
            let base = foot + up * length;
            let mm = self.camera.mm_per_point(base.as_vec3(), size) as f64;
            let tip = base + up * 18.0 * mm;
            let mut ink = sketching::Ink { camera: &self.camera, size, plane: Placement::default(), out: &mut f.marks };
            ink.stroke(base.as_vec3(), tip.as_vec3(), 2.5, color);
            handles::cone(&mut f.top, tip.as_vec3(), up.as_vec3(), 6.0 * mm as f32, 14.0 * mm as f32, color);
        }
    }

    pub(super) fn sign_state(&self) -> Option<SignState> {
        let s = self.signing.as_ref()?;
        let mut sign = self.sign().map(|s| s.1.clone()).unwrap_or_default();
        for a in &mut sign.art {
            if let Source::Import(i) = &mut a.source {
                i.areas = Arc::new(vec![]);
            }
        }
        let layout = self.layout();
        let row = |s: &Segment| SegmentRow { spot: s.spot, color: s.color, raise: s.raise, area: s.area, look: s.look };
        let others = self.design.active().iter().filter(|x| x.alive() && matches!(x.op, Op::Sign { .. }));
        Some(SignState {
            step: s.step,
            sign,
            segments: layout.iter().flat_map(|l| &l.segments).map(row).collect(),
            picked: s.picked.clone(),
            hot: s.hot,
            warnings: layout.map(|l| l.warnings.clone()).unwrap_or_default(),
            problem: s.step.and_then(|s| self.shown.problems.get(&s).cloned()),
            thin: layout.map_or(0, |l| l.thin.len()),
            bounds: layout.map(|l| l.bounds).unwrap_or_default(),
            revision: self.flat().revision(),
            others: others.map(|x| (x.id, body_name(&self.design, BodyId(x.id, 0)))).collect(),
        })
    }
}
