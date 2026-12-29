//! Objects that are made from settings. A maker describes its settings once,
//! and the panel, the file, formulas and presets all follow from that.

use crate::color::Filament;
use crate::formula::{Names, evaluate};
use crate::geom::Part;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// What a setting is set to. Numbers are kept as they were typed, because they
/// can be formulas.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    On(bool),
    Color(u8),
    /// The picture itself is the file of the step.
    Picture { name: String, stamp: u64 },
    /// A formula, the key of a choice, or text.
    Text(String),
}
impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Value::Text(s.into())
    }
}
pub type Values = BTreeMap<String, Value>;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Kind {
    Number { least: f64, most: f64, unit: String, whole: bool },
    /// Keys with the names shown for them.
    Choice { options: Vec<(String, String)> },
    Switch,
    Text { longest: usize, lines: bool },
    /// The pieces that have this color, or all of them if there are none here.
    Color { pieces: Vec<String> },
    Picture,
    /// Bytes that a mode of its own puts into the file of the step.
    Data,
    /// The name of a font on this Mac.
    Font,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Setting {
    pub key: String,
    pub name: String,
    pub group: String,
    pub kind: Kind,
    /// What it is at first. Nothing for a picture.
    pub start: Option<Value>,
    /// It only matters while a choice or a switch is one of these.
    pub when: Option<(String, Vec<Value>)>,
}

impl Setting {
    fn new(group: &str, key: &str, name: &str, kind: Kind, start: Option<Value>) -> Self {
        Self { key: key.into(), name: name.into(), group: group.into(), kind, start, when: None }
    }
    pub fn length(group: &str, key: &str, name: &str, start: &str, [least, most]: [f64; 2]) -> Self {
        Self::new(group, key, name, Kind::Number { least, most, unit: "mm".into(), whole: false }, Some(start.into()))
    }
    pub fn angle(group: &str, key: &str, name: &str, start: &str, [least, most]: [f64; 2]) -> Self {
        Self::new(group, key, name, Kind::Number { least, most, unit: "°".into(), whole: false }, Some(start.into()))
    }
    pub fn font(group: &str, key: &str, name: &str, start: &str) -> Self {
        Self::new(group, key, name, Kind::Font, Some(start.into()))
    }
    pub fn count(group: &str, key: &str, name: &str, start: &str, [least, most]: [f64; 2]) -> Self {
        Self::new(group, key, name, Kind::Number { least, most, unit: String::new(), whole: true }, Some(start.into()))
    }
    /// Any other number, with its unit.
    pub fn amount(group: &str, key: &str, name: &str, start: &str, [least, most]: [f64; 2], unit: &str) -> Self {
        Self::new(group, key, name, Kind::Number { least, most, unit: unit.into(), whole: false }, Some(start.into()))
    }
    /// The first option is the one it starts with.
    pub fn choice(group: &str, key: &str, name: &str, options: &[(&str, &str)]) -> Self {
        let kind = Kind::Choice { options: options.iter().map(|(k, n)| (k.to_string(), n.to_string())).collect() };
        Self::new(group, key, name, kind, Some(options[0].0.into()))
    }
    pub fn switch(group: &str, key: &str, name: &str, on: bool) -> Self {
        Self::new(group, key, name, Kind::Switch, Some(Value::On(on)))
    }
    pub fn text(group: &str, key: &str, name: &str, start: &str, longest: usize) -> Self {
        Self::new(group, key, name, Kind::Text { longest, lines: false }, Some(start.into()))
    }
    pub fn color(group: &str, key: &str, name: &str, start: u8, pieces: &[&str]) -> Self {
        Self::new(group, key, name, Kind::Color { pieces: pieces.iter().map(|p| p.to_string()).collect() }, Some(Value::Color(start)))
    }
    pub fn picture(group: &str, key: &str, name: &str) -> Self {
        Self::new(group, key, name, Kind::Picture, None)
    }
    /// It has no group, so it is not in the panel and not in presets.
    pub fn data(key: &str, name: &str) -> Self {
        Self::new("", key, name, Kind::Data, None)
    }
    pub fn when(self, key: &str, values: &[&str]) -> Self {
        Self { when: Some((key.into(), values.iter().map(|v| Value::from(*v)).collect())), ..self }
    }
    pub fn when_on(self, key: &str) -> Self {
        Self { when: Some((key.into(), vec![Value::On(true)])), ..self }
    }

    /// Whether this can be set to that.
    pub fn takes(&self, value: &Value) -> bool {
        match (&self.kind, value) {
            (Kind::Number { .. }, Value::Text(t)) => t.len() <= 500,
            (Kind::Choice { options }, Value::Text(t)) => options.iter().any(|o| o.0 == *t),
            (Kind::Switch, Value::On(_)) | (Kind::Color { .. }, Value::Color(_)) | (Kind::Picture | Kind::Data, Value::Picture { .. }) => true,
            (Kind::Font, Value::Text(t)) => t.len() <= 200,
            (Kind::Text { longest, lines }, Value::Text(t)) => t.chars().count() <= *longest && (*lines || !t.contains('\n')),
            _ => false,
        }
    }

    /// The number a formula gives, if it is within the limits.
    pub fn number(&self, formula: &str, names: &Names) -> Result<f64, String> {
        self.check(evaluate(formula, names)?)
    }
    fn check(&self, v: f64) -> Result<f64, String> {
        let Kind::Number { least, most, unit, whole } = &self.kind else { return Ok(v) };
        let v = if *whole { v.round() } else { v };
        if (*least..=*most).contains(&v) {
            return Ok(v);
        }
        let gap = if unit.is_empty() || unit == "°" || unit == "%" { "" } else { " " };
        Err(format!("{} must be between {least} and {most}{gap}{unit}.", self.name))
    }
}

pub struct Preset {
    pub name: &'static str,
    pub values: Values,
}
impl Preset {
    pub fn new(name: &'static str, values: &[(&str, Value)]) -> Self {
        Self { name, values: values.iter().map(|(k, v)| (k.to_string(), v.clone())).collect() }
    }
}

/// Knows how to make one sort of object.
pub struct Maker {
    pub key: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    /// The mode that offers it: "build", the key of a plugin, or nothing.
    pub place: &'static str,
    pub settings: Vec<Setting>,
    pub presets: Vec<Preset>,
    /// The names of the bodies it makes with these settings.
    pub pieces: fn(&Given) -> Vec<&'static str>,
    /// Makes exactly those bodies, and says what is worth knowing about them.
    pub build: fn(&Given) -> Result<(Vec<Part>, Vec<String>), String>,
}

pub static MAKERS: LazyLock<Vec<Maker>> = LazyLock::new(|| vec![crate::storage_box::maker(), crate::keyset::maker(), crate::clicker::clicker(), crate::clicker::fit_strip(), crate::case::maker(), crate::litho::maker(), crate::litho::card(), crate::heads::maker(), crate::maps::maker(), crate::molecule::maker(), crate::stabilizer::maker()]);

/// An object in a design: which maker it has, and all its settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Object {
    pub maker: String,
    pub values: Values,
}

impl Object {
    pub fn new(maker: &str) -> Option<Self> {
        let m = MAKERS.iter().find(|m| m.key == maker)?;
        let values = m.settings.iter().filter_map(|s| Some((s.key.clone(), s.start.clone()?))).collect();
        Some(Self { maker: maker.into(), values })
    }

    pub fn maker(&self) -> Option<&'static Maker> {
        MAKERS.iter().find(|m| m.key == self.maker)
    }
    pub fn name(&self) -> &str {
        self.maker().map_or("Object", |m| m.name)
    }

    /// A value that fits its setting. Files from before there was such a
    /// setting get what it starts with.
    pub fn value<'a>(&'a self, s: &'a Setting) -> Option<&'a Value> {
        self.values.get(&s.key).filter(|v| s.takes(v)).or(s.start.as_ref())
    }

    /// The settings that matter now.
    pub fn shown(&self) -> impl Iterator<Item = &'static Setting> {
        let all: &'static [Setting] = self.maker().map_or(&[], |m| &m.settings);
        all.iter().filter(move |s| self.matters(all, s))
    }
    fn matters(&self, all: &[Setting], s: &Setting) -> bool {
        let Some((key, wanted)) = &s.when else { return true };
        let Some(on) = all.iter().find(|s| s.key == *key) else { return true };
        self.value(on).is_some_and(|v| wanted.contains(v)) && self.matters(all, on)
    }

    pub fn set(&mut self, key: &str, value: Value) -> Result<(), String> {
        let s = self.maker().and_then(|m| m.settings.iter().find(|s| s.key == key)).ok_or("There is no such setting.")?;
        if !s.takes(&value) {
            return Err(match &s.kind {
                Kind::Text { longest, .. } => format!("{} can have at most {longest} letters on one line.", s.name),
                _ => format!("{} cannot be set to that.", s.name),
            });
        }
        self.values.insert(key.into(), value);
        Ok(())
    }
    /// Takes over what fits, and leaves the rest as it is.
    pub fn apply(&mut self, values: &Values) {
        values.iter().for_each(|(k, v)| _ = self.set(k, v.clone()));
    }

    /// Whether it matters how the filaments let light through.
    pub fn is_lit(&self) -> bool {
        self.maker == crate::litho::PICTURE
    }

    pub fn picture(&self) -> Option<&Value> {
        self.values.values().find(|v| matches!(v, Value::Picture { .. }))
    }

    /// The numbers that matter now, as they were typed.
    pub fn formulas(&self) -> Vec<&String> {
        self.numbers().into_iter().map(|n| n.1).collect()
    }
    pub(crate) fn numbers(&self) -> Vec<(&'static Setting, &String)> {
        let numbers = self.shown().filter(|s| matches!(s.kind, Kind::Number { .. }));
        numbers.filter_map(|s| if let Some(Value::Text(t)) = self.values.get(&s.key).or(s.start.as_ref()) { Some((s, t)) } else { None }).collect()
    }
    /// All numbers, also those that do not matter now.
    pub fn formulas_mut(&mut self) -> Vec<&mut String> {
        let settings: &[Setting] = self.maker().map_or(&[], |m| &m.settings);
        let is_number = |k: &String| settings.iter().any(|s| s.key == *k && matches!(s.kind, Kind::Number { .. }));
        self.values.iter_mut().filter(|(k, _)| is_number(k)).filter_map(|(_, v)| if let Value::Text(t) = v { Some(t) } else { None }).collect()
    }

    /// The settings to keep as a preset. Named numbers may not exist in another
    /// design, so formulas become plain numbers. Pictures stay with the design.
    pub fn preset(&self, names: &Names) -> Values {
        let mut values = self.values.clone();
        let own = |k: &String| self.maker().is_some_and(|m| m.settings.iter().any(|s| s.key == *k && s.group.is_empty()));
        values.retain(|k, v| !matches!(v, Value::Picture { .. }) && !own(k));
        for s in self.maker().map_or(&[][..], |m| &m.settings).iter().filter(|s| matches!(s.kind, Kind::Number { .. })) {
            if let Some(Value::Text(t)) = values.get_mut(&s.key)
                && t.parse::<f64>().is_err()
                && let Ok(v) = evaluate(t, names)
            {
                *t = format!("{}", (v * 1e6).round() / 1e6);
            }
        }
        values
    }

    /// Everything a maker needs. The numbers belong to the formulas above.
    pub fn given<'a>(&'a self, numbers: &[f64], file: Option<&'a [u8]>) -> Result<Given<'a>, String> {
        let maker = self.maker().ok_or("This version of EKCAD cannot make this object.")?;
        let list = self.numbers().into_iter().zip(numbers).map(|((s, _), v)| Ok((s.key.as_str(), s.check(*v)?)));
        Ok(Given { object: self, maker, numbers: list.collect::<Result<_, String>>()?, file, filaments: vec![] })
    }

    /// The names of its bodies, if the numbers make sense.
    pub fn pieces(&self, names: &Names) -> Option<Vec<&'static str>> {
        let numbers: Result<Vec<f64>, _> = self.formulas().into_iter().map(|f| evaluate(f, names)).collect();
        let given = self.given(&numbers.ok()?, None).ok()?;
        Some((given.maker.pieces)(&given))
    }

    /// The name of one of its bodies. While a number makes no sense, as half
    /// typed ones do, what that setting starts with is used instead.
    pub fn piece_name(&self, i: usize, names: &Names) -> &str {
        let mut pieces = self.pieces(names);
        if pieces.is_none() {
            let mut calm = self.clone();
            let broken = self.numbers().into_iter().filter(|(s, t)| s.number(t, names).is_err());
            calm.values.extend(broken.filter_map(|(s, _)| Some((s.key.clone(), s.start.clone()?))));
            pieces = calm.pieces(names);
        }
        pieces.and_then(|p| p.get(i).copied()).unwrap_or(self.name())
    }
}

/// Settings ready for use. Asking for one that does not exist is a mistake in
/// the maker, and the tests go through all of them.
pub struct Given<'a> {
    object: &'a Object,
    pub maker: &'static Maker,
    numbers: BTreeMap<&'static str, f64>,
    file: Option<&'a [u8]>,
    filaments: Vec<Filament>,
}

impl Given<'_> {
    /// Some makers want to know how the filaments let light through.
    pub fn with(self, filaments: &[Filament]) -> Self {
        Self { filaments: crate::color::complete(filaments), ..self }
    }
    /// The filament that a color setting stands for.
    pub fn filament(&self, key: &str) -> Filament {
        let i = self.color(key) as usize;
        self.filaments.get(i).cloned().unwrap_or_else(|| crate::color::filaments().swap_remove(i.min(7)))
    }
    fn value(&self, key: &str) -> Option<&Value> {
        let s = self.maker.settings.iter().find(|s| s.key == key).unwrap_or_else(|| panic!("{} has no {key}", self.maker.key));
        self.object.value(s)
    }
    /// A number that does not matter now is 0.
    pub fn number(&self, key: &str) -> f64 {
        debug_assert!(matches!(self.value(key), Some(Value::Text(_))));
        self.numbers.get(key).copied().unwrap_or(0.0)
    }
    /// A choice or a text.
    pub fn text(&self, key: &str) -> &str {
        if let Some(Value::Text(t)) = self.value(key) { t } else { "" }
    }
    pub fn on(&self, key: &str) -> bool {
        matches!(self.value(key), Some(Value::On(true)))
    }
    pub fn color(&self, key: &str) -> u8 {
        if let Some(Value::Color(c)) = self.value(key) { *c } else { 0 }
    }
    /// The bytes of a PNG or JPG.
    pub fn picture(&self, key: &str) -> Result<&[u8], String> {
        self.value(key).ok_or("Choose a picture first.")?;
        self.file.ok_or_else(|| "The picture is missing.".into())
    }
    /// The bytes that a mode put there.
    pub fn data(&self, key: &str) -> Result<&[u8], String> {
        self.value(key).and(self.file).ok_or_else(|| "Choose something first.".into())
    }
}
