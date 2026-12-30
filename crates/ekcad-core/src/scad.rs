//! A shape made by a SCAD file. OpenSCAD itself runs elsewhere: here is what a
//! design keeps of it, and how to read what OpenSCAD says and to change its files.

use crate::design::stamp;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

/// Files of a library are kept under this name, wherever the library is.
pub const LIBRARY: &str = "@library/";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Script {
    pub name: String,
    /// The folder of the files, with ~ for the home folder. None if they are
    /// only in the design.
    pub root: Option<String>,
    /// A Mac that made the connection to the folder knows this number. On
    /// another one a folder with the same name may be something else.
    #[serde(default)]
    pub link: u64,
    /// The file that is run, seen from the folder.
    pub main: String,
    /// What is kept with the step, in the order of its bytes.
    pub files: Vec<Kept>,
    /// The settings of the main file as it was when it had `fields_of` as stamp.
    pub fields: Vec<Field>,
    pub fields_of: u64,
    /// Settings that differ from the file.
    pub values: BTreeMap<String, Val>,
    /// Tells one result from another. 0 while there is none.
    pub mesh: u64,
    /// What the result was made from, as `key` tells it.
    pub made: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Kept {
    pub path: String,
    pub stamp: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Val {
    On(bool),
    Number(f64),
    Text(String),
    List(Vec<f64>),
}

/// One setting, as the comments in the file describe it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Field {
    pub key: String,
    /// The comment above it.
    #[serde(default)]
    pub about: String,
    pub group: String,
    /// What the file says.
    pub initial: Val,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub step: Option<f64>,
    /// The most letters a text may have.
    #[serde(default)]
    pub most: Option<usize>,
    #[serde(default)]
    pub options: Vec<(String, Val)>,
}

impl Script {
    /// Changes when another result is to be expected.
    pub fn key(&self) -> u64 {
        // The order in which the files were found says nothing.
        let mut files: Vec<_> = self.files.iter().map(|f| (&f.path, f.stamp)).collect();
        files.sort();
        stamp(serde_json::to_string(&(&self.main, &self.values, files)).unwrap_or_default().as_bytes())
    }

    pub fn value(&self, f: &Field) -> Val {
        self.values.get(&f.key).unwrap_or(&f.initial).clone()
    }

    pub fn set(&mut self, key: &str, value: Val) -> Result<(), String> {
        let f = self.fields.iter().find(|f| f.key == key).ok_or("The file has no such setting any more.")?;
        let value = f.fit(value)?;
        if value == f.initial {
            self.values.remove(key);
        } else {
            self.values.insert(key.into(), value);
        }
        Ok(())
    }

    /// Takes over what the main file offers now. Settings it no longer has go away.
    pub fn take_fields(&mut self, fields: Vec<Field>, of: u64) {
        (self.fields, self.fields_of) = (fields, of);
        for (key, value) in std::mem::take(&mut self.values) {
            let _ = self.set(&key, value);
        }
    }

    /// The settings in the form OpenSCAD reads. None if they are those of the file.
    pub fn parameter_set(&self) -> Option<String> {
        let text = |v: &Val| match v {
            Val::Text(t) => t.clone(),
            other => other.code(),
        };
        let values: BTreeMap<_, _> = self.values.iter().map(|(k, v)| (k, text(v))).collect();
        (!values.is_empty()).then(|| serde_json::json!({ "fileFormatVersion": "1", "parameterSets": { "ekcad": values } }).to_string())
    }
}

impl Val {
    /// How it is written in a SCAD file.
    pub fn code(&self) -> String {
        match self {
            Val::On(on) => on.to_string(),
            Val::Number(n) => n.to_string(),
            Val::List(l) => format!("[{}]", l.iter().map(f64::to_string).collect::<Vec<_>>().join(", ")),
            Val::Text(t) => {
                let mut out = String::from('"');
                for c in t.chars() {
                    match c {
                        '"' => out += "\\\"",
                        '\\' => out += "\\\\",
                        '\n' => out += "\\n",
                        '\t' => out += "\\t",
                        '\r' => out += "\\r",
                        c => out.push(c),
                    }
                }
                out + "\""
            }
        }
    }
}

impl Field {
    /// The value as this setting can have it.
    fn fit(&self, v: Val) -> Result<Val, String> {
        let within = |n: f64| -> Result<f64, String> {
            if !n.is_finite() {
                return Err("This is not a number.".into());
            }
            Ok(n.max(self.min.unwrap_or(n)).min(self.max.unwrap_or(n)))
        };
        if !self.options.is_empty() {
            return if self.options.iter().any(|o| o.1 == v) { Ok(v) } else { Err(format!("{} has no such choice.", self.key)) };
        }
        match (&self.initial, v) {
            (Val::On(_), v @ Val::On(_)) => Ok(v),
            (Val::Number(_), Val::Number(n)) => within(n).map(Val::Number),
            (Val::Text(_), Val::Text(t)) => Ok(Val::Text(t.chars().filter(|c| *c != '\0').take(self.most.unwrap_or(10_000)).collect())),
            (Val::List(old), Val::List(new)) if old.len() == new.len() => new.into_iter().map(within).collect::<Result<_, _>>().map(Val::List),
            _ => Err(format!("{} takes another kind of value.", self.key)),
        }
    }
}

/// Reads the list of settings that OpenSCAD makes from a file.
pub fn read_fields(json: &str) -> Option<Vec<Field>> {
    let all: serde_json::Value = serde_json::from_str(json).ok()?;
    let one = |p: &serde_json::Value| -> Option<Field> {
        let val = |v: &serde_json::Value| serde_json::from_value::<Val>(v.clone()).ok();
        let text = |k: &str| p[k].as_str().unwrap_or_default().to_string();
        let options = p["options"].as_array().into_iter().flatten().filter_map(|o| {
            let value = val(&o["value"])?;
            let name = o["name"].as_str().map(String::from).unwrap_or_else(|| value.code());
            Some((name, value))
        });
        let key = p["name"].as_str()?.to_string();
        Some(Field {
            about: text("caption"),
            group: Some(text("group")).filter(|g| !g.is_empty()).unwrap_or("Parameters".into()),
            initial: val(&p["initial"])?,
            min: p["min"].as_f64(),
            max: p["max"].as_f64(),
            step: p["step"].as_f64().filter(|s| *s > 0.0),
            most: p["maxLength"].as_u64().map(|n| n as usize),
            options: options.collect(),
            key,
        })
    };
    Some(all["parameters"].as_array()?.iter().filter_map(one).collect())
}

// ---- What OpenSCAD says ----

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Tone {
    Error,
    /// How an error was reached.
    Trace,
    Warning,
    /// What the file prints itself.
    Echo,
    /// It works, but will not for ever.
    Old,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub tone: Tone,
    pub text: String,
    /// As it is seen from the folder of the main file.
    pub file: Option<String>,
    pub line: Option<u32>,
}

/// At most this many messages of one kind are shown.
const MOST_MESSAGES: usize = 100;

pub fn read_log(log: &str) -> Vec<Message> {
    let mut out: Vec<Message> = Vec::new();
    let mut left: BTreeMap<Tone, usize> = BTreeMap::new();
    for line in log.lines() {
        let Some((word, rest)) = line.split_once(':') else { continue };
        let tone = match word.trim() {
            "ERROR" | "EXPORT-ERROR" | "UI-ERROR" => Tone::Error,
            "WARNING" | "EXPORT-WARNING" | "FONT-WARNING" | "UI-WARNING" => Tone::Warning,
            "TRACE" => Tone::Trace,
            "ECHO" => Tone::Echo,
            "DEPRECATED" => Tone::Old,
            _ => continue,
        };
        let (text, file, line) = place(rest.trim());
        // It only repeats the error before it.
        if tone == Tone::Error && out.iter().any(|m| m.tone == Tone::Error) && (text.starts_with("Can't parse file") || text.starts_with("Current top level object is")) {
            continue;
        }
        let new = Message { tone, text: text.chars().take(2000).collect(), file, line };
        if tone != Tone::Echo && out.contains(&new) {
            continue;
        }
        let n = left.entry(tone).or_insert(0);
        *n += 1;
        if *n <= MOST_MESSAGES {
            out.push(new);
        }
    }
    for (tone, n) in left.into_iter().filter(|l| l.1 > MOST_MESSAGES) {
        out.push(Message { tone, text: format!("{} more like these", n - MOST_MESSAGES), file: None, line: None });
    }
    // Errors first, each followed by how it came about.
    out.sort_by_key(|m| m.tone.max(Tone::Trace));
    out
}

/// Takes "in file a.scad, line 3" off the end of a message.
fn place(text: &str) -> (String, Option<String>, Option<u32>) {
    let whole = || (text.to_string(), None, None);
    let Some((before, number)) = text.rsplit_once("line ") else { return whole() };
    let Ok(line) = number.trim_end_matches(['.', ' ']).parse() else { return whole() };
    if let Some((text, file)) = before.trim_end().trim_end_matches(',').rsplit_once(" in file ") {
        return (text.trim_end_matches(['.', ' ']).into(), Some(file.trim_matches('\'').into()), Some(line));
    }
    // Reading another file only tells the line, not in which file it is.
    whole()
}

/// The files a run has used, from the list OpenSCAD writes for `make`.
pub fn read_deps(text: &str) -> Vec<PathBuf> {
    // The first line is the result.
    let lines = text.lines().skip(1).map(|l| l.trim_start_matches('\t'));
    let lines = lines.map(|l| l.strip_suffix(" \\").unwrap_or(l).replace("\\ ", " ").replace("\\#", "#").replace("$$", "$"));
    lines.filter(|l| !l.is_empty()).map(PathBuf::from).collect()
}

// ---- Names of files ----

/// Takes "." and ".." out without looking at the disk.
pub fn tidy(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir if matches!(out.components().next_back(), Some(Component::Normal(_))) => _ = out.pop(),
            c => out.push(c),
        }
    }
    out
}

/// `path` as it is seen from the folder `from`. Both are whole paths.
pub fn seen_from(path: &Path, from: &Path) -> String {
    let (path, from) = (tidy(path), tidy(from));
    let same = path.components().zip(from.components()).take_while(|(a, b)| a == b).count();
    let up = from.components().count() - same;
    let rest = path.components().skip(same).map(|c| c.as_os_str().to_string_lossy().into_owned());
    std::iter::repeat_n("..".to_string(), up).chain(rest).collect::<Vec<_>>().join("/")
}

/// How many folders a kept name goes up, if it is one that can be written
/// safely. A design can come from anybody, so its names are not trusted.
pub fn ups(name: &str) -> Option<usize> {
    let name = name.strip_prefix(LIBRARY).map_or(Ok(name), |n| if n.starts_with("..") { Err(()) } else { Ok(n) }).ok()?;
    if name.is_empty() || name.len() > 1000 || name.starts_with('/') || name.contains('\0') {
        return None;
    }
    // On Windows these lead to other folders and drives too.
    if cfg!(windows) && name.contains(['\\', ':']) {
        return None;
    }
    let up = name.split('/').take_while(|p| *p == "..").count();
    let mut rest = name.split('/').skip(up).peekable();
    rest.peek()?;
    rest.all(|p| !p.is_empty() && p != "." && p != "..").then_some(up).filter(|u| *u <= 32)
}

// ---- Changing a file ----

/// A value given to a name outside of any module.
struct Given {
    name: String,
    /// Where the value stands in the text.
    from: usize,
    to: usize,
}

fn givens(text: &str) -> Vec<Given> {
    let b = text.as_bytes();
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$';
    // Some editors put a mark at the start of a file.
    let (mut i, mut depth) = (if text.starts_with('\u{feff}') { 3 } else { 0 }, 0usize);
    let mut out = Vec::new();
    // The words since the last statement ended, and the value that is being read.
    let mut words: Vec<(usize, usize)> = Vec::new();
    let mut open: Option<(String, usize, usize)> = None;
    while i < b.len() {
        let start = i;
        match b[i] {
            c if c.is_ascii_whitespace() => {
                i += 1;
                continue;
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                i = text[i..].find('\n').map_or(b.len(), |n| i + n);
                continue;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i = text[i + 2..].find("*/").map_or(b.len(), |n| i + n + 4);
                continue;
            }
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                i = (i + 1).min(b.len());
                words.push((start, start));
            }
            b'<' if words.len() == 1 && ["include", "use"].contains(&&text[words[0].0..words[0].1]) => {
                i = text[i..].find('>').map_or(b.len(), |n| i + n + 1);
                words.clear();
                continue;
            }
            c if word(c) => {
                while i < b.len() && word(b[i]) {
                    i += 1;
                }
                words.push((start, i));
            }
            c => {
                i += 1;
                match c {
                    b'(' | b'[' | b'{' => depth += 1,
                    b')' | b']' | b'}' => depth = depth.saturating_sub(1),
                    _ => {}
                }
                if depth == 0 && (c == b';' || c == b'}') {
                    if let Some((name, from, to)) = open.take().filter(|o| o.2 > o.1) {
                        out.push(Given { name, from, to });
                    }
                    words.clear();
                    continue;
                }
                if depth == 0 && c == b'=' && b.get(i) != Some(&b'=') && words.len() == 1 && open.is_none() {
                    let (a, z) = words[0];
                    open = Some((text[a..z].into(), usize::MAX, 0));
                    continue;
                }
                words.push((start, start));
            }
        }
        if let Some((_, from, to)) = &mut open {
            (*from, *to) = ((*from).min(start), i);
        }
    }
    out
}

/// Takes comments out, but not what looks like one inside of a text.
fn without_comments(code: &str) -> String {
    let (mut out, mut rest) = (String::new(), code);
    while let Some(c) = rest.chars().next() {
        let n = if rest.starts_with("//") {
            rest.find('\n').unwrap_or(rest.len())
        } else if rest.starts_with("/*") {
            rest[2..].find("*/").map_or(rest.len(), |n| n + 4)
        } else {
            let mut n = c.len_utf8();
            if c == '"' {
                let mut escaped = false;
                n = rest[1..].char_indices().find(|(_, c)| {
                    let end = *c == '"' && !escaped;
                    escaped = *c == '\\' && !escaped;
                    end
                }).map_or(rest.len(), |(i, _)| i + 2);
            }
            out += &rest[..n];
            n
        };
        rest = &rest[n..];
    }
    out
}

/// Whether this is a plain value and not something that is worked out.
fn is_plain(code: &str) -> bool {
    let code = without_comments(code);
    let mut code = code.trim();
    let number = |c: &str| {
        let c = c.trim().trim_start_matches(|c: char| "+-".contains(c) || c.is_whitespace());
        let hex = c.strip_prefix("0x").or(c.strip_prefix("0X")).is_some_and(|h| !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit()));
        hex || c.starts_with(|c: char| c.is_ascii_digit() || c == '.') && c.parse::<f64>().is_ok()
    };
    // (4) and -(4) are as good as 4.
    while let Some(inner) = code.trim_start_matches(|c: char| "+-".contains(c) || c.is_whitespace()).strip_prefix('(').and_then(|c| c.strip_suffix(')')) {
        code = inner.trim();
    }
    if let Some(list) = code.strip_prefix('[').and_then(|c| c.strip_suffix(']')) {
        return list.split(',').all(|n| n.trim().is_empty() || number(n));
    }
    let inner = code.strip_prefix('"').and_then(|c| c.strip_suffix('"'));
    let text = inner.is_some_and(|c| !c.replace("\\\\", "").replace("\\\"", "").contains('"'));
    text || ["true", "false"].contains(&code) || number(code)
}

/// Writes settings into the text of a file, where it gives them their values.
/// Also tells which of them have no place there.
pub fn write_values(text: &str, values: &BTreeMap<String, Val>) -> (String, Vec<String>) {
    let found = givens(text);
    let (mut changes, mut left) = (Vec::new(), Vec::new());
    for (key, value) in values {
        let spots: Vec<_> = found.iter().filter(|g| g.name == *key && is_plain(&text[g.from..g.to])).collect();
        if spots.is_empty() {
            left.push(key.clone());
        }
        changes.extend(spots.into_iter().map(|g| (g.from, g.to, value.code())));
    }
    changes.sort();
    let (mut out, mut at) = (String::with_capacity(text.len()), 0);
    for (from, to, code) in changes {
        out += &text[at..from];
        out += &code;
        at = to;
    }
    (out + &text[at..], left)
}

/// The files that a run did not find, as OpenSCAD tells them: what is missing,
/// and the file that wants it. They are not in the list of used files.
pub fn read_missing(log: &str) -> Vec<(PathBuf, Option<PathBuf>)> {
    let one = |line: &str| {
        let rest = line.strip_prefix("WARNING: Can't find include file '").or(line.strip_prefix("WARNING: Can't open library '"))?;
        let (name, rest) = rest.split_once('\'')?;
        Some((PathBuf::from(name), place(rest).1.map(PathBuf::from)))
    };
    let mut out: Vec<_> = log.lines().filter_map(one).collect();
    out.sort();
    out.dedup();
    out.truncate(500);
    out
}

/// A text with the line ends that are used here.
pub fn plain_lines(text: &str) -> String {
    if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n") } else { text.into() }
}

/// A changed text with the line ends that the file had before.
pub fn lines_as(text: &str, old: &str) -> String {
    let windows = old.matches("\r\n").count();
    let text = plain_lines(text);
    if windows * 2 > old.matches('\n').count() { text.replace('\n', "\r\n") } else { text }
}

/// What a new file begins with.
pub const STARTER: &str = r#"// Change the code and save it with Cmd+S, or change the settings on the right.

/* [Size] */
// How wide the cup is
width = 40; // [20:1:100]
// How tall it is
height = 50; // [10:1:150]
// How thick the wall is
wall = 2.4; // [0.8:0.4:6]

/* [Shape] */
sides = "round"; // [round:Round, hexagon:Six sides, square:Four sides]
// Turned from the bottom to the top, in degrees
twist = 0; // [0:5:180]

/* [Hidden] */
$fn = sides == "round" ? 96 : sides == "hexagon" ? 6 : 4;

difference() {
  linear_extrude(height, twist = twist, slices = max(1, twist / 3)) circle(d = width);
  translate([0, 0, wall])
    linear_extrude(height, twist = twist, slices = max(1, twist / 3)) circle(d = width - 2 * wall);
}
"#;
