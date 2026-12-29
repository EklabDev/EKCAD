//! Objects that are made from settings: adding them, changing their settings,
//! and keeping settings as presets.

use super::{Engine, file_name};
use ekcad_core::color::Filament;
use ekcad_core::design::{BodyId, Design, FileBytes, Op, Out, StepId, stamp};
use ekcad_core::formula::evaluate;
use ekcad_core::geom::Placement;
use ekcad_core::object::{Kind, MAKERS, Object, Setting, Value, Values};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ObjectEdit {
    Set { key: String, value: Value },
    Picture { key: String, path: PathBuf },
    /// Takes over a ready-made preset, or one of the user's own.
    Preset { name: String, own: bool },
    SavePreset { name: String },
    RemovePreset { name: String },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectState {
    pub step: StepId,
    pub maker: String,
    pub name: String,
    /// Only those that matter with the choices made.
    pub settings: Vec<SettingState>,
    pub presets: Vec<&'static str>,
    pub own: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingState {
    #[serde(flatten)]
    pub setting: Setting,
    pub value: Option<Value>,
    /// What a formula comes to, if that is not what was typed.
    pub result: Option<String>,
    pub problem: Option<String>,
}

impl Engine {
    pub(super) fn add_object(&mut self, maker: &str, place: Placement, color: u8) {
        let Some(mut object) = Object::new(maker) else {
            self.state.warning = Some("This version of EKCAD cannot make this object.".into());
            return;
        };
        // The first color is the main one.
        let main = object.maker().and_then(|m| m.settings.iter().find(|s| matches!(s.kind, Kind::Color { .. })));
        if let Some(s) = main {
            let _ = object.set(&s.key, Value::Color(color));
        }
        self.change(|d, s| {
            let step = d.add(Op::Object { object }, vec![Out { place, ..Default::default() }]);
            d.fit_copies();
            *s = bodies(d, step);
        });
    }

    /// The object after an edit, with the picture that came with it. There is
    /// none if the edit was about something else, or does not work.
    pub(super) fn changed_object(&mut self, object: &Object, action: ObjectEdit) -> Option<(Object, Option<FileBytes>)> {
        let mut new = object.clone();
        let mut file = None;
        let turned = matches!(&action, ObjectEdit::Set { key, .. } if key == "turn");
        let another = matches!(&action, ObjectEdit::Picture { .. }) && object.picture().is_some();
        let done = match action {
            // Data comes from its own mode, and never from a setting or a picture.
            ObjectEdit::Set { key, .. } if new.maker().is_some_and(|m| m.settings.iter().any(|s| s.key == key && s.kind == Kind::Data)) => Err("This can only be chosen in its own mode.".into()),
            ObjectEdit::Set { key, value } => new.set(&key, value),
            ObjectEdit::Picture { key, .. } if new.maker().is_none_or(|m| !m.settings.iter().any(|s| s.key == key && s.kind == Kind::Picture)) => Err("There is no such picture.".into()),
            ObjectEdit::Picture { key, path } => read_picture(&path).and_then(|(value, bytes)| {
                file = Some(FileBytes(Arc::new(bytes)));
                new.set(&key, value)
            }),
            ObjectEdit::Preset { name, own } => {
                let values = match own {
                    true => self.read_preset(&new.maker, &name),
                    false => new.maker().and_then(|m| m.presets.iter().find(|p| p.name == name)).map(|p| p.values.clone()),
                };
                values.map(|v| new.apply(&v)).ok_or_else(|| format!("{name} could not be read."))
            }
            ObjectEdit::SavePreset { name } => {
                let (maker, values) = (new.maker.clone(), new.preset(&self.design.parameters));
                self.save_preset(&maker, name.trim(), &values);
                return None;
            }
            ObjectEdit::RemovePreset { name } => {
                if let Some(Err(e)) = self.preset_path(&new.maker, &name).map(std::fs::remove_file) {
                    self.state.warning = Some(format!("{name} could not be removed: {e}"));
                }
                self.list_presets();
                return None;
            }
        };
        if let Err(e) = done {
            self.state.warning = Some(e);
            return None;
        }
        if new.is_lit() && (turned || another) {
            keep_crop(object, &mut new, another);
        }
        Some((new, file))
    }

    pub(super) fn set_object(&mut self, step: StepId, action: ObjectEdit, gesture: u64) {
        let Some(object) = self.design.step(step).and_then(|s| s.op.object()).cloned() else { return };
        let Some((mut new, file)) = self.changed_object(&object, action) else { return };
        let filaments = self.find_inks(Some(step), &object, &mut new);
        self.put_object(step, new, file, filaments, gesture);
    }

    pub(super) fn put_object(&mut self, step: StepId, new: Object, file: Option<FileBytes>, filaments: Option<Vec<Filament>>, gesture: u64) {
        if self.design.step(step).is_none_or(|s| s.op.object().is_none()) {
            return;
        }
        let told = self.told.take();
        let put = |d: &mut Design| {
            if let Some(f) = filaments {
                d.filaments = f;
            }
            let Some(s) = d.step_mut(step) else { return };
            let whole_set = matches!(s.op, Op::Keys { .. });
            let Some(object) = s.op.object_mut() else { return };
            // A color that is chosen here counts, even if the body was painted before.
            let changed = |s: &&Setting| object.values.get(&s.key) != new.values.get(&s.key);
            let colors: Vec<_> = new.shown().filter(changed).filter_map(|s| if let Kind::Color { pieces } = &s.kind { Some(pieces) } else { None }).collect();
            // The same for whether there is one color or many.
            let other_colors = new.maker == ekcad_core::molecule::MAKER && object.values.get("colorBy") != new.values.get("colorBy");
            *object = new;
            s.file = file.or(s.file.take());
            if other_colors || whole_set && !colors.is_empty() {
                for o in &mut s.outs {
                    o.color = None;
                    o.faces.clear();
                }
            } else if !colors.is_empty() {
                let names = match &d.step(step).unwrap().op {
                    Op::Object { object } => object.pieces(&d.parameters).unwrap_or_default(),
                    Op::Head { .. } => (0..ekcad_core::heads::SLOTS).map(ekcad_core::heads::piece_kind).collect(),
                    Op::Map { .. } => ekcad_core::maps::LAYERS.to_vec(),
                    Op::Case { .. } => (0..ekcad_core::case::SLOTS).map(ekcad_core::case::piece_kind).collect(),
                    _ => return,
                };
                for (name, out) in names.iter().zip(&mut d.step_mut(step).unwrap().outs) {
                    if colors.iter().any(|c| c.is_empty() || c.iter().any(|n| n == name)) {
                        out.color = None;
                        out.faces.clear();
                    }
                }
            }
        };
        if gesture != 0 && self.gesture == (gesture, self.rev) {
            put(&mut self.design);
            self.state.warning = None;
            self.touch();
        } else {
            let before = self.rev;
            self.change(|d, _| put(d));
            if self.rev == before {
                return;
            }
        }
        self.gesture = (gesture, self.rev);
        if told.is_some() {
            self.state.notice = told;
        }
    }

    pub(super) fn object_state(&self, step: StepId, object: &Object) -> ObjectState {
        let names = &self.design.parameters;
        let settings = object.shown().map(|s| {
            let value = object.value(s).cloned();
            let (mut result, mut problem) = (None, None);
            if let (Kind::Number { .. }, Some(Value::Text(formula))) = (&s.kind, &value) {
                problem = s.number(formula, names).err();
                let shown = evaluate(formula, names).ok().map(|v| format!("{}", (v * 1000.0).round() / 1000.0));
                result = shown.filter(|v| v != formula);
            }
            SettingState { setting: s.clone(), value, result, problem }
        });
        ObjectState {
            step,
            maker: object.maker.clone(),
            name: object.name().into(),
            settings: settings.collect(),
            presets: object.maker().map_or(vec![], |m| m.presets.iter().map(|p| p.name).collect()),
            own: self.presets.get(&object.maker).cloned().unwrap_or_default(),
        }
    }

    // ---- The user's own presets ----

    fn preset_path(&self, maker: &str, name: &str) -> Option<PathBuf> {
        let ok = |n: &str| !n.is_empty() && !n.starts_with('.') && !n.contains(['/', ':']) && n.len() < 100;
        (ok(maker) && ok(name)).then(|| self.folder.join("Presets").join(maker).join(format!("{name}.json")))
    }

    pub(super) fn list_presets(&mut self) {
        let list = |maker: &str| {
            let files = std::fs::read_dir(self.folder.join("Presets").join(maker)).into_iter().flatten();
            let mut names: Vec<String> = files.filter_map(|f| f.ok()?.path().file_name()?.to_str()?.strip_suffix(".json").map(String::from)).collect();
            names.sort_by_key(|n| n.to_lowercase());
            names
        };
        self.presets = MAKERS.iter().map(|m| (m.key.to_string(), list(m.key))).collect();
    }

    fn read_preset(&self, maker: &str, name: &str) -> Option<Values> {
        serde_json::from_slice(&std::fs::read(self.preset_path(maker, name)?).ok()?).ok()
    }

    fn save_preset(&mut self, maker: &str, name: &str, values: &Values) {
        let Some(path) = self.preset_path(maker, name) else {
            self.state.warning = Some("Choose another name. It cannot be empty, start with a dot, or contain / or :.".into());
            return;
        };
        if path.exists() {
            self.state.warning = Some(format!("You already have a preset called {name}. Remove it first, or choose another name."));
            return;
        }
        let bytes = serde_json::to_vec_pretty(values).unwrap_or_default();
        let done = std::fs::create_dir_all(path.parent().unwrap())
            .and_then(|()| ekcad_core::file::write_whole(&path, |out| std::io::Write::write_all(out, &bytes)));
        match done {
            Ok(()) => self.state.notice = Some(format!("Saved the preset {name}.")),
            Err(e) => self.state.warning = Some(format!("The preset {name} could not be saved: {e}")),
        }
        self.list_presets();
    }
}

fn bodies(d: &Design, step: StepId) -> Vec<BodyId> {
    d.step(step).map_or(vec![], |s| (0..s.outs.len()).map(|i| BodyId(step, i as u8)).collect())
}

/// Checks that it is a picture before the design takes it in.
fn read_picture(path: &Path) -> Result<(Value, Vec<u8>), String> {
    let name = file_name(path);
    let bytes = ekcad_core::file::read_plain(path, 1_000_000_000)?;
    ekcad_core::trace::dots(&bytes, 16)?;
    Ok((Value::Picture { name, stamp: stamp(&bytes) }, bytes))
}

/// The crop turns with the picture. Another picture starts whole.
fn keep_crop(old: &Object, new: &mut Object, another: bool) {
    // In the order in which a turn to the right takes them round.
    const SIDES: [&str; 4] = ["left", "top", "right", "bottom"];
    let angle = |o: &Object| if let Some(Value::Text(t)) = o.values.get("turn") { t.parse().unwrap_or(0) } else { 0 };
    let turns = ((angle(new) - angle(old)) / 90i32).rem_euclid(4) as usize;
    for (i, side) in SIDES.iter().enumerate() {
        let value = if another { Some("0".into()) } else { old.values.get(SIDES[(i + 4 - turns) % 4]).cloned() };
        new.values.extend(value.map(|v| (side.to_string(), v)));
    }
}
