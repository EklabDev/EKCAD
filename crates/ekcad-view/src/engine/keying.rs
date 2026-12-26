//! Keyboard mode: a set of keycaps, seen from above beside the 3D view. The
//! keys that are picked are the selected bodies, so undo brings those back too.

use super::*;
use super::objects::ObjectEdit;
use ekcad_core::keycap::Outline;
use ekcad_core::keyset::{Art, Key, KeySet, MOST_KEYS, STEMS};
use ekcad_core::layouts::{self, Plan};
use glam::DVec2;
use serde_json::{Map, Value};
use std::path::Path;

pub(super) struct Keying {
    /// None until there is a key. It is kept when undo takes the set away.
    step: Option<StepId>,
    /// The settings while there is no key yet.
    draft: KeySet,
    camera: Camera,
    pub follow: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum KeyEdit {
    Open { step: Option<StepId> },
    Close,
    /// A whole keyboard in place of all keys.
    Ready { plan: Plan },
    /// The keys of a KiCad board or of a layout file, in place of all keys.
    Import { path: PathBuf },
    /// Next to what is picked, or else at the end.
    Add { size: DVec2, outline: Outline },
    /// Changes some fields of some keys.
    Set { keys: Vec<u32>, change: Map<String, Value> },
    /// An SVG in place of letters.
    Art { keys: Vec<u32>, path: PathBuf },
    /// By this many units.
    Move { keys: Vec<u32>, by: DVec2 },
    Duplicate { keys: Vec<u32> },
    Remove { keys: Vec<u32> },
    Pick { keys: Vec<u32>, extend: bool },
    /// The settings of the whole set.
    Style { action: ObjectEdit },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyState {
    pub step: Option<StepId>,
    pub name: String,
    pub keys: Vec<KeyRowState>,
    pub picked: Vec<u32>,
    pub style: ObjectState,
    /// Keys that lie on others.
    pub overlap: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyRowState {
    #[serde(flatten)]
    pub key: Key,
    pub art_name: Option<String>,
}

impl Engine {
    fn keys(&self) -> Option<(StepId, &KeySet)> {
        let step = self.keying.as_ref()?.step?;
        let step = self.design.active().iter().find(|s| s.id == step && s.alive())?;
        if let Op::Keys { keys } = &step.op { Some((step.id, keys)) } else { None }
    }
    pub(super) fn keys_step(&self) -> Option<StepId> {
        self.keys().map(|k| k.0)
    }
    fn key_set(&self) -> Option<&KeySet> {
        self.keys().map(|k| k.1).or(self.keying.as_ref().map(|k| &k.draft))
    }
    fn picked_keys(&self) -> Vec<u32> {
        let Some((step, set)) = self.keys() else { return vec![] };
        let ids = self.selection.iter().filter(|b| b.0 == step).map(|b| b.1 as u32 % STEMS as u32);
        ids.filter(|id| set.keys.iter().any(|k| k.id == *id)).collect()
    }

    pub(super) fn open_keys(&mut self, step: Option<StepId>) {
        self.state.warning = None;
        if step.is_some_and(|step| !self.design.active().iter().any(|s| s.id == step && s.alive())) {
            self.state.warning = Some("This set is turned off, or comes after the point the timeline is rolled back to.".into());
            return;
        }
        let camera = self.keying.as_ref().map_or(self.camera, |s| s.camera);
        self.state.mode = Mode::Select;
        self.cut = None;
        self.selection.clear();
        self.keying = Some(Keying { step, draft: KeySet::default(), camera, follow: true });
        if step.is_some() {
            self.fit();
        }
    }

    pub(super) fn close_keys(&mut self) {
        let step = self.keys_step();
        if let Some(k) = self.keying.take() {
            self.camera = k.camera;
            self.drag = None;
            // All caps, so that they can be moved together.
            let Some(s) = step.and_then(|s| self.design.step(s)) else { return };
            self.selection = (0..s.outs.len()).filter(|i| !s.outs[*i].removed).map(|i| BodyId(s.id, i as u8)).collect();
        }
    }

    /// The caps were rebuilt.
    pub(super) fn keys_made(&mut self) {
        if self.keying.as_ref().is_some_and(|k| k.follow) && self.keys().is_some() && self.drag.is_none() {
            let picked = std::mem::take(&mut self.selection);
            self.fit();
            self.selection = picked;
        }
    }

    /// Every edit to the set. The first key makes the step. What `edit` gives
    /// back is picked afterwards.
    fn edit_keys(&mut self, gesture: u64, edit: impl FnOnce(&mut KeySet) -> Result<Vec<u32>, String>) {
        let Some(mut new) = self.key_set().cloned() else { return };
        let at = self.keys_step();
        let picked = match edit(&mut new) {
            Ok(p) => p,
            Err(e) => return self.state.warning = Some(e),
        };
        self.state.warning = None;
        let Some(open) = &mut self.keying else { return };
        if new.keys.is_empty() {
            open.draft = new;
            if let Some(step) = at {
                self.change(|d, s| {
                    d.remove_step(step);
                    s.clear();
                });
            }
            return;
        }
        let place = self.plane;
        let mut made = at;
        let put = |d: &mut Design, s: &mut Vec<BodyId>| {
            let id = at.unwrap_or_else(|| d.add(Op::Keys { keys: KeySet::default() }, vec![Out { place, ..Default::default() }]));
            let Some(step) = d.step_mut(id) else { return };
            if let Op::Keys { keys } = &mut step.op {
                // A color that is chosen here counts, even if the cap was painted before.
                for k in &new.keys {
                    let old = keys.keys.iter().find(|o| o.id == k.id);
                    if old.is_some_and(|o| (o.color, o.ink, o.second) != (k.color, k.ink, k.second))
                        && let Some(o) = step.outs.get_mut(k.id as usize)
                    {
                        o.color = None;
                        o.faces.clear();
                    }
                }
                *keys = new;
            }
            made = Some(id);
            *s = picked.iter().map(|k| BodyId(id, *k as u8)).collect();
        };
        if gesture != 0 && self.gesture == (gesture, self.rev) {
            put(&mut self.design, &mut self.selection);
            self.touch();
        } else {
            let before = self.rev;
            self.change(put);
            if self.rev == before {
                return;
            }
        }
        self.gesture = (gesture, self.rev);
        if let Some(k) = &mut self.keying {
            k.step = made;
        }
    }

    /// Edits a set, or makes one, without opening it. Says which set it is.
    pub(super) fn with_keys(&mut self, step: Option<StepId>, edit: impl FnOnce(&mut KeySet) -> Result<(), String>) -> Option<StepId> {
        let mine = self.keying.replace(Keying { step, draft: KeySet::default(), camera: self.camera, follow: false });
        self.edit_keys(0, |s| edit(s).map(|()| vec![]));
        let made = self.keys_step();
        self.keying = mine;
        made
    }

    pub(super) fn key_with(&mut self, action: KeyEdit, gesture: u64) {
        use KeyEdit as E;
        self.state.notice = None;
        let some = |ids: Vec<u32>| move |k: &&mut Key| ids.contains(&k.id);
        match action {
            E::Open { step } => self.open_keys(step),
            E::Close => self.close_keys(),
            E::Ready { plan } => {
                let known = |list: &[(&str, &str)], key: &str| list.iter().any(|l| l.0 == key);
                if known(&layouts::SIZES, &plan.size) && known(&layouts::LANGUAGES, &plan.language) {
                    self.replace_keys("Keycaps".into(), Ok(layouts::ready(&plan)));
                }
            }
            E::Import { path } => {
                let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                let read = std::fs::read(&path).map_err(|e| format!("{} could not be opened: {e}", file_name(&path)));
                let is_board = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("kicad_pcb"));
                let keys = read.and_then(|b| {
                    let text = String::from_utf8_lossy(&b);
                    if is_board { layouts::from_board(&text) } else { layouts::from_kle(&text) }
                });
                self.replace_keys(name, keys);
            }
            E::Add { size, outline } => {
                let picked = self.picked_keys();
                self.edit_keys(gesture, |s| {
                    let size = whole_size(size, outline);
                    let last = s.keys.iter().rev().find(|k| picked.contains(&k.id)).or(s.keys.last());
                    let mut key = Key { size, outline, ..Default::default() };
                    if let Some(l) = last {
                        // To the right of it, with the back edges on one line.
                        let nose = if outline == Outline::IsoEnter { 0.25 } else { 0.0 };
                        let by = DVec2::new((l.size.x + size.x) / 2.0 + nose, (l.size.y - size.y) / 2.0);
                        let way = DVec2::from_angle(l.turn.to_radians());
                        (key.at, key.turn, key.row) = (l.at + way.rotate(by), l.turn, l.row);
                        // Past the keys that are there already.
                        for _ in 0..400 {
                            if s.has_room(&key) {
                                break;
                            }
                            key.at += way * 0.25;
                        }
                    }
                    if size.x >= 3.0 && outline == Outline::Plain {
                        key.dish = Some(ekcad_core::keycap::Dish::Arched);
                    }
                    let new = s.add(vec![key]);
                    if new.is_empty() { Err(format!("A set can have {MOST_KEYS} keys.")) } else { Ok(new) }
                });
            }
            E::Set { keys, change } => self.edit_keys(gesture, |s| {
                for k in s.keys.iter_mut().filter(some(keys.clone())) {
                    *k = changed(k, &change)?;
                }
                Ok(keys)
            }),
            E::Art { keys, path } => match read_art(&path) {
                Ok(art) => {
                    let art = Arc::new(art);
                    self.edit_keys(gesture, |s| {
                        s.keys.iter_mut().filter(some(keys.clone())).for_each(|k| k.art = Some(art.clone()));
                        Ok(keys)
                    })
                }
                Err(e) => self.state.warning = Some(e),
            },
            E::Move { keys, by } => self.edit_keys(gesture, |s| {
                if !by.is_finite() {
                    return Err("This place does not exist.".into());
                }
                s.keys.iter_mut().filter(some(keys.clone())).for_each(|k| k.at = (k.at + by).clamp(DVec2::splat(-100.0), DVec2::splat(100.0)));
                if by.y != 0.0 {
                    s.take_rows(&keys);
                }
                Ok(keys)
            }),
            E::Duplicate { keys } => self.edit_keys(gesture, |s| {
                let copies: Vec<Key> = s.keys.iter().filter(|k| keys.contains(&k.id)).map(|k| Key { at: k.at + DVec2::new(0.25, -0.25), ..k.clone() }).collect();
                if s.keys.len() + copies.len() > MOST_KEYS {
                    return Err(format!("A set can have {MOST_KEYS} keys."));
                }
                Ok(s.add(copies))
            }),
            E::Remove { keys } => self.edit_keys(gesture, |s| {
                s.keys.retain(|k| !keys.contains(&k.id));
                Ok(vec![])
            }),
            E::Pick { keys, extend } => self.pick_keys(keys, extend),
            E::Style { action } => match self.keys_step() {
                Some(step) => {
                    self.set_object(step, action, gesture);
                }
                None => {
                    let Some(style) = self.key_set().map(|s| s.style.clone()) else { return };
                    if let (Some((new, _)), Some(k)) = (self.changed_object(&style, action), &mut self.keying) {
                        k.draft.style = new;
                        self.state.warning = None;
                    }
                }
            },
        }
    }

    fn replace_keys(&mut self, name: String, keys: Result<Vec<Key>, String>) {
        self.edit_keys(0, |s| {
            // Read before anything is thrown away.
            let keys = keys?;
            s.keys.clear();
            s.name = name;
            s.add(keys);
            Ok(vec![])
        });
        if let Some(k) = &mut self.keying {
            k.follow = true;
        }
    }

    fn pick_keys(&mut self, keys: Vec<u32>, extend: bool) {
        let Some(step) = self.keys_step() else { return };
        if !extend {
            self.selection.clear();
        }
        for id in keys.into_iter().filter(|k| *k < STEMS as u32).map(|k| BodyId(step, k as u8)) {
            match self.selection.iter().position(|s| *s == id) {
                Some(i) => _ = self.selection.remove(i),
                None => self.selection.push(id),
            }
        }
        let picked = self.picked_keys();
        self.selection = picked.into_iter().map(|k| BodyId(step, k as u8)).collect();
    }

    fn key_at(&self, at: Vec2) -> Option<u32> {
        self.pick(at).map(|p| p.0.1 as u32 % STEMS as u32)
    }

    pub(super) fn press_keys(&mut self, at: Vec2, shift: bool) -> Option<Drag> {
        match self.key_at(at) {
            Some(key) => self.pick_keys(vec![key], shift),
            // A click beside the caps lets go of them, dragging turns the view.
            None => return Some(Drag::Orbit { click: !shift }),
        }
        None
    }

    pub(super) fn menu_keys(&mut self, at: Vec2) {
        let key = self.key_at(at);
        if key.is_none_or(|k| !self.picked_keys().contains(&k)) {
            self.pick_keys(key.into_iter().collect(), false);
        }
    }

    pub(super) fn key_state(&self) -> Option<KeyState> {
        let set = self.key_set()?;
        let step = self.keys_step();
        Some(KeyState {
            step,
            name: set.name.clone(),
            // The outlines of drawings are large, and nobody asks for them.
            keys: set.keys.iter().map(|k| KeyRowState { art_name: k.art.as_ref().map(|a| a.name.clone()), key: Key { art: None, ..k.clone() } }).collect(),
            picked: self.picked_keys(),
            style: self.object_state(step.unwrap_or(0), &set.style),
            overlap: set.overlapping(),
        })
    }
}

/// Some outlines only come in one size.
fn whole_size(size: DVec2, outline: Outline) -> DVec2 {
    let ok = |v: f64| if v.is_finite() { v.clamp(0.5, 12.0) } else { 1.0 };
    match outline {
        Outline::IsoEnter => DVec2::new(1.25, 2.0),
        Outline::Stepped => DVec2::new(1.75, 1.0),
        Outline::Plain => DVec2::new(ok(size.x), ok(size.y)),
    }
}

pub(super) fn changed(old: &Key, change: &Map<String, Value>) -> Result<Key, String> {
    let wrong = |_| "This key cannot be set to that.".to_string();
    let mut all = serde_json::to_value(Key { art: None, ..old.clone() }).map_err(wrong)?;
    let fields = all.as_object_mut().unwrap();
    change.iter().filter(|(k, _)| *k != "id").for_each(|(k, v)| _ = fields.insert(k.clone(), v.clone()));
    let mut new: Key = serde_json::from_value(all).map_err(wrong)?;
    if !change.contains_key("art") {
        new.art = old.art.clone();
    }
    for t in [&mut new.main, &mut new.shift, &mut new.alt, &mut new.front] {
        *t = t.chars().filter(|c| !c.is_control()).take(20).collect();
    }
    if !(new.at.is_finite() && new.turn.is_finite()) {
        return Err("This place does not exist.".into());
    }
    new.size = whole_size(new.size, new.outline);
    // It grows to the right and to the front, so that its neighbors at the left can stay.
    let by = (new.size - old.size) / 2.0 * DVec2::new(1.0, -1.0);
    new.at += DVec2::from_angle(old.turn.to_radians()).rotate(by);
    Ok(new)
}

fn read_art(path: &Path) -> Result<Art, String> {
    let read = ekcad_core::import::read(path)?;
    let loops: Vec<_> = read.items.into_iter().flat_map(|i| i.loops).collect();
    let empty = "There are no filled areas in this drawing.";
    let [low, high] = ekcad_core::planar::bounds(loops.iter().flatten()).ok_or(empty)?;
    let size = high - low;
    if size.min_element() < 1e-6 {
        return Err(empty.into());
    }
    let put = |p: DVec2| (p - (low + high) / 2.0) / size.y;
    let loops = loops.into_iter().map(|l| l.into_iter().map(put).collect()).collect();
    Ok(Art { name: path.file_stem().unwrap_or_default().to_string_lossy().into(), loops })
}
