//! Making a head like a picture: the pictures over it, the marks on them, and
//! settings that somebody suggests and that are seen before they are used.

use super::doing::{plain, rebuilt};
use super::finishing::{Backdrop, DOTS, picture_model};
use super::helping::{Answer, Next};
use super::sketching::Ink;
use super::*;
use glam::{Affine3A, DVec2, Mat4};
use crate::tools as t;
use ekcad_core::design::FileBytes;
use ekcad_core::heads::Head;
use ekcad_core::like::{self, Sheet};
use ekcad_core::object::Value as Given;
use std::fmt::Write;

/// Settings that are only tried on.
pub(super) struct Suggestion {
    head: Head,
    /// The head it was made for. When that changes, it no longer counts.
    before: Head,
    note: String,
    who: String,
}

/// A picture on the graphics card.
pub(super) struct Loaded {
    stamp: u64,
    flipped: bool,
    drawn: Rc<Backdrop>,
}

/// What of it is open.
#[derive(Default)]
pub(super) struct Liking {
    /// The side whose marks are being put.
    side: Option<bool>,
    loaded: Option<Loaded>,
    hot: Option<usize>,
    /// The mark that is being dragged, and where it is now.
    held: Option<(usize, DVec2)>,
    suggestion: Option<Suggestion>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SheetState {
    pub side: bool,
    pub name: String,
    pub opacity: f64,
    pub flipped: bool,
    /// The name of every mark, and whether it was put.
    pub marks: Vec<(&'static str, bool)>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LikeState {
    pub sheets: Vec<SheetState>,
    /// The side whose marks are being put.
    pub side: Option<bool>,
    pub hot: Option<usize>,
    /// How far marks and head are from each other, in mm: on average, the farthest, and which that is.
    pub off: Option<(f64, f64, &'static str)>,
    pub suggestion: Option<SuggestionState>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestionState {
    pub who: String,
    pub note: String,
    /// The settings that change, from what to what.
    pub rows: Vec<(String, String, String)>,
}

const MARK: Rgba = [255, 150, 60, 255];
const FREE: Rgba = [110, 190, 255, 255];
const DARK: Rgba = [20, 22, 28, 255];

impl Engine {
    fn liking(&mut self) -> Option<&mut Liking> {
        self.heading.as_mut().map(|h| &mut h.liking)
    }
    /// The head as it is shown, with what is suggested.
    fn seen_head(&self) -> Option<&Head> {
        let (_, own) = self.head()?;
        Some(self.suggestion().map_or(own, |s| &s.head))
    }
    fn suggestion(&self) -> Option<&Suggestion> {
        let (_, own) = self.head()?;
        self.heading.as_ref()?.liking.suggestion.as_ref().filter(|s| s.before == *own)
    }
    fn numbers_of(&self, head: &Head) -> Option<Vec<f64>> {
        head.style.formulas().into_iter().map(|f| ekcad_core::formula::evaluate(f, &self.design.parameters).ok()).collect()
    }

    /// What is worked out and shown: the design, with settings that are only suggested.
    pub(super) fn tried(&self) -> Design {
        let mut design = self.design.clone();
        if let (Some((step, _)), Some(s)) = (self.head(), self.suggestion())
            && let Some(Op::Head { head }) = design.step_mut(step).map(|s| &mut s.op)
        {
            *head = s.head.clone();
        }
        design
    }
    /// Works the design out again although nothing in it changed.
    fn try_again(&mut self) {
        let (saved, recovered) = (self.rev == self.saved_rev, self.rev == self.recovery_rev);
        self.touch();
        self.tried_rev = self.rev;
        if saved {
            self.saved_rev = self.rev;
        }
        if recovered {
            self.recovery_rev = self.rev;
        }
    }

    // ---- Pictures ----

    pub(super) fn put_sheet(&mut self, side: bool, path: &Path) {
        let read = || -> Result<_, String> {
            let bytes = ekcad_core::file::read_plain(path, 200_000_000)?;
            let (w, h, _) = ekcad_core::trace::dots(&bytes, DOTS)?;
            Ok((bytes, h as f64 / w as f64))
        };
        let (bytes, ratio) = match read() {
            Ok(r) => r,
            Err(e) => return self.state.warning = Some(e),
        };
        let Some((step, head)) = self.head() else { return };
        let sheet = Sheet::new(side, file_name(path), ekcad_core::design::stamp(&bytes), ratio, head, &self.numbers_of(head).unwrap_or_default());
        self.change(|d, _| {
            let Some(s) = d.step_mut(step) else { return };
            let Op::Head { head } = &mut s.op else { return };
            let old = head.sheets.iter().position(|s| s.side == side);
            let at = old.unwrap_or(head.sheets.len());
            let file = FileBytes(Arc::new(bytes));
            if old.is_some() {
                (head.sheets[at], s.kept[at]) = (sheet, file);
            } else {
                head.sheets.push(sheet);
                s.kept.push(file);
            }
        });
        self.match_side(Some(side));
    }
    pub(super) fn drop_sheet(&mut self, side: bool) {
        let Some((step, _)) = self.head() else { return };
        self.change(|d, _| {
            let Some(s) = d.step_mut(step) else { return };
            let Op::Head { head } = &mut s.op else { return };
            if let Some(i) = head.sheets.iter().position(|s| s.side == side) {
                head.sheets.remove(i);
                s.kept.remove(i);
            }
        });
        self.match_side(None);
    }
    pub(super) fn change_sheet(&mut self, side: bool, gesture: u64, edit: impl FnOnce(&mut Sheet)) {
        let Some((step, _)) = self.head() else { return };
        let put = |d: &mut Design| {
            if let Some(Op::Head { head }) = d.step_mut(step).map(|s| &mut s.op)
                && let Some(s) = head.sheets.iter_mut().find(|s| s.side == side)
            {
                edit(s);
            }
        };
        if gesture != 0 && self.gesture == (gesture, self.rev) {
            put(&mut self.design);
            self.touch();
        } else {
            self.change(|d, _| put(d));
        }
        self.gesture = (gesture, self.rev);
    }

    /// Looks at one side of the head without perspective, with its picture over it.
    pub(super) fn match_side(&mut self, side: Option<bool>) {
        let there = side.filter(|side| self.head().is_some_and(|h| h.1.sheets.iter().any(|s| s.side == *side)));
        let Some(l) = self.liking() else { return };
        (l.side, l.hot, l.held) = (there, None, None);
        if let Some(side) = there {
            self.heading.iter_mut().for_each(|h| h.follow = true);
            self.look_at_head(if side { -std::f64::consts::PI } else { -std::f64::consts::FRAC_PI_2 });
            // It may have been close to one part of the face.
            self.fit_again();
        }
    }

    pub(super) fn is_matching(&self) -> bool {
        self.sheet().is_some()
    }
    /// Undo may have taken the picture away.
    pub(super) fn forget_marks(&mut self) {
        if !self.is_matching() && let Some(l) = self.liking() {
            (l.hot, l.held) = (None, None);
        }
    }
    fn sheet(&self) -> Option<&Sheet> {
        let side = self.heading.as_ref()?.liking.side?;
        self.seen_head()?.sheets.iter().find(|s| s.side == side)
    }
    /// The plane of a side in the world, before the head, and how much larger it is than the settings say.
    fn sheet_plane(&self, side: bool) -> Option<(Placement, f64)> {
        let step = self.head_step()?;
        let front = self.head_place()?;
        let k = self.shown.heads.get(&step).map_or(1.0, |f| f.larger.max(1.0));
        let (x, y) = if side { (-DVec3::Y, DVec3::NEG_X) } else { (DVec3::X, DVec3::NEG_Y) };
        let rot = glam::DMat3::from_cols(x, DVec3::Z, y);
        let own = Placement { pos: y * 260.0, rot: DQuat::from_mat3(&rot), ..Placement::default() };
        Some((front.then(&own), k))
    }
    fn in_world(&self, side: bool, p: DVec2) -> Option<Vec3> {
        let (plane, k) = self.sheet_plane(side)?;
        Some(plane.point((p * k).extend(0.0)).as_vec3())
    }
    fn on_sheet(&self, side: bool, at: Vec2) -> Option<DVec2> {
        let (plane, k) = self.sheet_plane(side)?;
        let (eye, ray) = self.ray(at);
        let back = plane.inverse();
        let (eye, ray) = (back.point(eye), back.rot * ray);
        (ray.z.abs() > 1e-6).then(|| (eye - ray * (eye.z / ray.z)).truncate() / k)
    }

    /// Where each mark is drawn, and whether it was put on the picture.
    fn marks(&self) -> Vec<(DVec2, bool)> {
        let (Some(sheet), Some(head)) = (self.sheet(), self.seen_head()) else { return vec![] };
        let on = self.numbers_of(head).and_then(|v| like::on_head(head, &v, sheet.side)).unwrap_or_default();
        let held = self.heading.as_ref().and_then(|h| h.liking.held);
        on.iter().enumerate().map(|(i, on)| match (held, sheet.marks.get(i).copied().flatten()) {
            (Some((n, p)), _) if n == i => (p, true),
            (_, Some(m)) => (sheet.lies(m), true),
            _ => (*on, false),
        }).collect()
    }

    fn mark_at(&self, at: Vec2) -> Option<usize> {
        let side = self.sheet()?.side;
        let size = self.view_size();
        let near = self.marks().into_iter().enumerate().filter_map(|(i, (p, _))| {
            let far = self.camera.project(self.in_world(side, p)?, size)?.distance(at);
            (far < 13.0).then_some((far, i))
        });
        near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|n| n.1)
    }
    pub(super) fn hover_mark(&mut self, at: Vec2) {
        let hot = self.mark_at(at);
        if let Some(l) = self.liking() {
            l.hot = hot;
        }
    }
    pub(super) fn press_head(&mut self, at: Vec2) -> Option<Drag> {
        if !self.is_matching() {
            return Some(Drag::Orbit { click: true });
        }
        // Turning the view would take the picture away from the head.
        let Some(mark) = self.mark_at(at) else { return Some(Drag::Pan) };
        if self.suggestion().is_some() {
            self.state.warning = Some("Use or decline the suggestion first.".into());
            return None;
        }
        Some(Drag::Mark { mark, start: at, moved: false })
    }
    pub(super) fn drag_mark(&mut self, mark: usize, at: Vec2) {
        let Some(side) = self.sheet().map(|s| s.side) else { return };
        let to = self.on_sheet(side, at);
        if let Some(l) = self.liking() {
            l.held = to.map(|p| (mark, p));
        }
    }
    /// The settings follow once a mark is let go.
    pub(super) fn drop_mark(&mut self) {
        let Some((mark, to)) = self.liking().and_then(|l| l.held.take()) else { return };
        let Some(sheet) = self.sheet() else { return };
        let (side, on) = (sheet.side, sheet.on_picture(to));
        if !(on.cmpge(DVec2::ZERO).all() && on.cmple(DVec2::ONE).all()) {
            self.state.warning = Some("Put the mark on the picture.".into());
            return;
        }
        self.mark_with(side, |s| if let Some(m) = s.marks.get_mut(mark) { *m = Some(on) });
    }
    /// Changes marks, and all that follows from them.
    pub(super) fn mark_with(&mut self, side: bool, edit: impl FnOnce(&mut Sheet)) {
        let Some((step, head)) = self.head() else { return };
        let mut new = head.clone();
        let Some(values) = self.numbers_of(head) else {
            self.state.warning = Some("Fix the settings that have a problem first.".into());
            return;
        };
        let Some(sheet) = new.sheets.iter_mut().find(|s| s.side == side) else { return };
        edit(sheet);
        if let Err(e) = like::follow(&mut new, &values) {
            self.state.warning = Some(e);
            return;
        }
        // The view stays while one works on it.
        self.heading.iter_mut().for_each(|h| h.follow = false);
        self.put_head(step, new);
    }
    fn put_head(&mut self, step: StepId, new: Head) {
        self.change(|d, _| {
            if let Some(Op::Head { head }) = d.step_mut(step).map(|s| &mut s.op) {
                *head = new;
            }
        });
    }

    // ---- Drawing ----

    /// Sends the picture to the graphics card when it is new.
    pub(super) fn load_sheet(&mut self) -> Option<Rc<Backdrop>> {
        let sheet = self.sheet().map(|s| (s.side, s.stamp, s.flipped));
        let Some((side, stamp, flipped)) = sheet else {
            self.liking().iter_mut().for_each(|l| l.loaded = None);
            return None;
        };
        let opacity = (self.sheet()?.opacity * 255.0) as u8;
        if let Some(l) = &self.heading.as_ref()?.liking.loaded
            && l.stamp == stamp && l.flipped == flipped && l.drawn.opacity == opacity
        {
            return Some(l.drawn.clone());
        }
        let file = self.sheet_file(side)?;
        let drawn = Rc::new(picture_model(&self.gpu, &file, stamp, opacity, flipped)?);
        self.liking()?.loaded = Some(Loaded { stamp, flipped, drawn: drawn.clone() });
        Some(drawn)
    }
    fn sheet_file(&self, side: bool) -> Option<Arc<Vec<u8>>> {
        let (step, head) = self.head()?;
        let i = head.sheets.iter().position(|s| s.side == side)?;
        Some(self.design.step(step)?.kept.get(i)?.0.clone())
    }
    fn sheet_style(&self, sheet: &Sheet) -> Option<Style> {
        let (plane, k) = self.sheet_plane(sheet.side)?;
        let own = Mat4::from_scale_rotation_translation(Vec3::new((sheet.width * k) as f32, (sheet.width * sheet.ratio * k) as f32, 1.0), glam::Quat::IDENTITY, (sheet.at * k).extend(0.0).as_vec3());
        Some(Style { model: Mat4::from(Affine3A::from(plane.matrix().as_affine3())) * own, look: Vec4::X, ..Default::default() })
    }

    pub(super) fn draw_sheet<'a>(&self, picture: Option<&'a Backdrop>, f: &mut Frame<'a>) {
        let (Some(b), Some(sheet)) = (picture, self.sheet()) else { return };
        let Some(style) = self.sheet_style(sheet) else { return };
        f.pictures.push((&b.model, style));
        let Some(l) = self.heading.as_ref().map(|h| &h.liking) else { return };
        let Some(head) = self.seen_head() else { return };
        let on = self.numbers_of(head).and_then(|v| like::on_head(head, &v, sheet.side)).unwrap_or_default();
        let mut ink = Ink { camera: &self.camera, size: self.view_size(), plane: Placement::default(), out: &mut f.marks };
        for (i, ((p, put), on)) in self.marks().into_iter().zip(on).enumerate() {
            let (Some(at), Some(on)) = (self.in_world(sheet.side, p), self.in_world(sheet.side, on)) else { continue };
            if put && at.distance(on) > 0.4 {
                ink.stroke(at, on, 2.0, FREE);
                ink.dot(on, 5.0, FREE);
            }
            let hot = l.hot == Some(i) || l.held.is_some_and(|h| h.0 == i);
            let size = if hot { 13.0 } else { 9.0 };
            ink.dot(at, size + 3.0, DARK);
            ink.dot(at, size, if put { MARK } else { FREE });
        }
    }

    pub(super) fn like_state(&self) -> Option<LikeState> {
        let (_, own) = self.head()?;
        let l = &self.heading.as_ref()?.liking;
        let text = |v: Option<Given>| v.map_or(String::new(), |v| self.value_text(&v));
        let suggestion = self.suggestion().map(|s| SuggestionState {
            who: s.who.clone(),
            note: s.note.clone(),
            rows: own.style.maker().map_or(vec![], |m| m.settings.iter().filter_map(|k| {
                let (a, b) = (own.style.value(k), s.head.style.value(k));
                (a != b).then(|| (k.name.clone(), text(a.cloned()), text(b.cloned())))
            }).collect()),
        });
        let seen = self.seen_head()?;
        Some(LikeState {
            sheets: own.sheets.iter().map(|s| SheetState { side: s.side, name: s.name.clone(), opacity: s.opacity, flipped: s.flipped, marks: s.names().iter().zip(&s.marks).map(|(n, m)| (*n, m.is_some())).collect() }).collect(),
            side: l.side,
            hot: l.hot,
            off: self.numbers_of(seen).and_then(|v| like::off(seen, &v)),
            suggestion,
        })
    }

    // ---- Suggestions ----

    pub(super) fn answer_suggestion(&mut self, yes: bool) {
        let Some(step) = self.head_step() else { return };
        let there = self.suggestion().is_some();
        let Some(s) = self.liking().and_then(|l| l.suggestion.take()) else { return };
        if there && yes {
            self.put_head(step, s.head);
        } else {
            self.try_again();
        }
    }
    /// Takes a suggestion back, if there is one, and shows the head as it is.
    pub(super) fn drop_suggestion(&mut self) -> bool {
        let had = self.liking().and_then(|l| l.suggestion.take()).is_some();
        self.try_again();
        had
    }
    /// Before the head is closed.
    pub(super) fn leave_liking(&mut self) {
        self.match_side(None);
        if self.liking().and_then(|l| l.suggestion.take()).is_some() {
            self.try_again();
        }
    }

    fn head_of(&self, id: &Option<String>) -> Result<StepId, String> {
        let heads: Vec<StepId> = self.design.active().iter().filter(|s| s.alive() && matches!(s.op, Op::Head { .. })).map(|s| s.id).collect();
        match id {
            Some(id) => {
                let n = id.trim().trim_start_matches(['s', 'b']).split('.').next().and_then(|n| n.parse().ok());
                n.filter(|n| heads.contains(n)).ok_or(format!("{id} is not a head. get_design lists what is there."))
            }
            None => match (self.head_step(), &heads[..]) {
                (Some(s), _) => Ok(s),
                (_, [one]) => Ok(*one),
                (_, []) => Err("There is no head in this design. add_object with the kind head makes one.".into()),
                _ => Err("There are several heads. Say which one with head.".into()),
            },
        }
    }

    pub(super) fn compare_head(&mut self, w: t::CompareHead) -> Result<Answer, String> {
        let step = self.head_of(&w.head)?;
        self.head_views(step, w.side.map(|s| s == t::HeadSide::Side), true)
    }

    /// The pictures of a head and the head itself from the same sides.
    fn head_views(&self, step: StepId, only: Option<bool>, with_reference: bool) -> Result<Answer, String> {
        let open = self.head_step() == Some(step);
        let own = match self.design.step(step).map(|s| &s.op) { Some(Op::Head { head }) => head, _ => return Err("This is not a head.".into()) };
        let head = if open { self.seen_head().unwrap_or(own) } else { own };
        let kept = self.design.step(step).map(|s| s.kept.clone()).unwrap_or_default();
        let values = self.numbers_of(head);
        let (mut text, mut images) = (String::new(), vec![]);
        if head.sheets.is_empty() {
            text += "The person has not put a picture over this head yet. They can do that in the Head mode under \"Make it like a picture\". Without one, compare with a picture they gave you.\n";
        }
        let sides: Vec<bool> = [false, true].into_iter().filter(|s| only.is_none_or(|o| o == *s)).filter(|s| only.is_some() || !*s || head.sheets.iter().any(|h| h.side)).collect();
        for side in sides {
            let name = if side { "side" } else { "front" };
            let sheet = head.sheets.iter().position(|s| s.side == side);
            if let Some(i) = sheet.filter(|_| with_reference)
                && let Some(file) = kept.get(i)
            {
                images.push(lighting::base64(&ekcad_core::trace::small_png(&file.0, 1000)?));
                let _ = writeln!(text, "Picture {}: the reference from the {name}{}.", images.len(), if head.sheets[i].flipped { ", which is shown mirrored in EKCAD" } else { "" });
            }
            images.push(lighting::base64(&self.picture_of_head(step, side)?));
            let _ = writeln!(text, "Picture {}: the head from the {name}, without perspective.{}", images.len(), if side { " It looks to the right." } else { "" });
            let Some(sheet) = sheet.map(|i| &head.sheets[i]) else { continue };
            let _ = writeln!(text, "Marks from the {name}, as shares of the width from the left and of the height from the top of the reference:");
            for (n, m) in sheet.names().iter().zip(&sheet.marks) {
                let _ = writeln!(text, "- {n}: {}", m.map_or("not put".into(), |m| format!("{:.3}, {:.3}", m.x, m.y)));
            }
        }
        if let Some((mean, far, name)) = values.and_then(|v| like::off(head, &v)) {
            let _ = writeln!(text, "Marks and head are {mean:.1} mm from each other on average. The farthest is {name}, with {far:.1} mm.");
        }
        if open && self.suggestion().is_some() {
            text += "This is the head with your suggestion. The person has not decided about it yet.\n";
        }
        Ok(Answer { text, images, failed: false })
    }

    fn picture_of_head(&self, step: StepId, side: bool) -> Result<Vec<u8>, String> {
        let items: Vec<&Item> = self.items.iter().filter(|i| self.of_head(step, i.id) && !i.hidden).collect();
        let front = self.items.iter().find(|i| i.id.0 == step && i.id.1 < 16).ok_or("This head could not be made. get_details tells why.")?;
        let b = items.iter().map(|i| i.bounds).reduce(Aabb::union).ok_or("There is nothing to see.")?;
        let way = front.place.rot * if side { DVec3::NEG_X } else { DVec3::NEG_Y };
        let mut camera = Camera { yaw: way.y.atan2(way.x) as f32, pitch: way.z.clamp(-1.0, 1.0).asin() as f32, flat: true, ..Camera::default() };
        camera.fit(b.center(), b.size().max_element() * 0.62);
        let size = UVec2::splat(900);
        let mut f = Frame::default();
        for i in items {
            let mut style = Style { model: Mat4::from(i.place.matrix().as_affine3()), ..Default::default() };
            if matches!(i.part.geom, Geom::Sculpt(_)) {
                style.look.w = 1.0;
            }
            f.solids.push((&i.drawn.model, style));
        }
        self.gpu.picture(&self.scene(&camera, size.as_vec2(), Vec4::ZERO), &f, size)
    }

    /// Shows settings on the head without using them. The person decides.
    pub(super) fn suggest_head(&mut self, w: t::SuggestHead) -> Result<Next, String> {
        let step = self.head_of(&w.head)?;
        if let Some(what) = self.in_the_way() {
            return Err(format!("{what}, so nothing can be shown now."));
        }
        if self.head_step() != Some(step) {
            let other = self.signing.is_some() || self.moving.is_some() || self.tracking.is_some() || self.keying.is_some() || self.casing.is_some() || self.lighting.is_some() || self.scripting.is_some() || self.mapping.is_some() || self.molecules.is_some() || self.blocking.is_some();
            if other {
                return Err("The person is working in another mode of EKCAD. Ask them to open the head, then try again.".into());
            }
            self.open_head(Some(step));
        }
        let own = self.head().map(|h| h.1.clone()).ok_or("This head cannot be opened. get_details tells why.")?;
        let mut new = own.clone();
        if let Some(marks) = &w.marks {
            for (side, list) in [(false, &marks.front), (true, &marks.side)] {
                let Some(list) = list else { continue };
                let name = if side { "side" } else { "front" };
                let sheet = new.sheets.iter_mut().find(|s| s.side == side).ok_or(format!("There is no picture from the {name}, so it can have no marks. Use settings instead."))?;
                for (key, [x, y]) in list {
                    let i = sheet.names().iter().position(|n| plain(n) == plain(key)).ok_or_else(|| format!("There is no mark called {key}. From the {name} there are: {}.", sheet.names().join("; ")))?;
                    if !(0.0..=1.0).contains(x) || !(0.0..=1.0).contains(y) {
                        return Err(format!("{key} is not on the picture. Both numbers go from 0 to 1."));
                    }
                    sheet.marks[i] = Some(DVec2::new(*x, *y));
                }
            }
            let values = self.numbers_of(&own).ok_or("Some settings of this head have a problem. get_details lists them.")?;
            like::follow(&mut new, &values)?;
        }
        // What is said in words counts more than what follows from marks.
        new.style = self.with_settings(&new.style, &w.settings)?.0;
        if new == own {
            return Err("This changes nothing.".into());
        }
        let who = self.help_name();
        let note: String = w.why.chars().filter(|c| !c.is_control()).take(300).collect();
        if let Some(l) = self.liking() {
            l.suggestion = Some(Suggestion { head: new, before: own, note, who });
        }
        self.try_again();
        Ok(rebuilt(move |e| {
            if let Some(p) = e.shown.problems.get(&step).cloned() {
                e.answer_suggestion(false);
                return Err(format!("With these settings the head cannot be made: {p} The suggestion was taken back."));
            }
            if e.suggestion().is_none() {
                return Err("The person stopped this, so the suggestion was taken back.".into());
            }
            let mut a = e.head_views(step, None, false)?;
            a.text = format!("The person sees this on the head now and can use or decline it. Compare it with the reference. If something is off, call this again with what should change; it replaces this suggestion and starts from the settings in use, so give all of it again.\n{}", a.text);
            Ok(Next::Done(Ok(a)))
        }))
    }
}
