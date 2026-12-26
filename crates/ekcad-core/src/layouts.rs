//! Where the keys of a keyboard are: ready-made ones, and those read from a
//! layout file or from a board.

use crate::keycap::{Dish, Homing, Outline, PITCH, Row, stabilizer};
use crate::keyset::{Key, MOST_KEYS};
use glam::DVec2;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const SIZES: [(&str, &str); 5] = [("full", "Full size"), ("tkl", "Without number pad"), ("75", "75%"), ("65", "65%"), ("60", "60%")];
pub const LANGUAGES: [(&str, &str); 8] = [
    ("uk", "English, UK"),
    ("us", "English, US"),
    ("de", "German"),
    ("fr", "French"),
    ("es", "Spanish"),
    ("se", "Swedish, Finnish"),
    ("no", "Norwegian"),
    ("dk", "Danish"),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub size: String,
    pub iso: bool,
    pub language: String,
    /// A stepped Caps Lock.
    pub stepped: bool,
}

/// What the character keys type: the row of numbers and the three rows below
/// it. First the key alone, then with Shift, then with AltGr. An underlined
/// space stands for nothing. ISO keyboards have the last key of the third row
/// and the first of the fourth.
fn characters(language: &str) -> [&'static str; 4] {
    match language {
        "us" => ["`~ 1! 2@ 3# 4$ 5% 6^ 7& 8* 9( 0) -_ =+", "Q W E R T Y U I O P [{ ]}", "A S D F G H J K L ;: '\" \\|", "\\| Z X C V B N M ,< .> /?"],
        "de" => [
            "^° 1! 2\"² 3§³ 4$ 5% 6& 7/{ 8([ 9)] 0=} ß?\\ ´`",
            "Q␣@ W E␣€ R T Z U I O P Ü +*~",
            "A S D F G H J K L Ö Ä #'",
            "<>| Y X C V B N M␣µ ,; .: -_",
        ],
        "fr" => [
            "² &1 é2~ \"3# '4{ (5[ -6| è7` _8\\ ç9^ à0@ )°] =+}",
            "A Z E␣€ R T Y U I O P ^¨ $£¤",
            "Q S D F G H J K L M ù% *µ",
            "<> W X C V B N ,? ;. :/ !§",
        ],
        "es" => [
            "ºª\\ 1!| 2\"@ 3·# 4$~ 5% 6&¬ 7/ 8( 9) 0= '? ¡¿",
            "Q W E␣€ R T Y U I O P `^[ +*]",
            "A S D F G H J K L Ñ ´¨{ Ç␣}",
            "<> Z X C V B N M ,; .: -_",
        ],
        "se" => [
            "§½ 1! 2\"@ 3#£ 4¤$ 5% 6& 7/{ 8([ 9)] 0=} +?\\ ´`",
            "Q W E␣€ R T Y U I O P Å ¨^~",
            "A S D F G H J K L Ö Ä '*",
            "<>| Z X C V B N M␣µ ,; .: -_",
        ],
        "no" => [
            "|§ 1! 2\"@ 3#£ 4¤$ 5% 6& 7/{ 8([ 9)] 0=} +? \\`´",
            "Q W E␣€ R T Y U I O P Å ¨^~",
            "A S D F G H J K L Ø Æ '*",
            "<> Z X C V B N M␣µ ,; .: -_",
        ],
        "dk" => [
            "½§ 1! 2\"@ 3#£ 4¤$ 5% 6& 7/{ 8([ 9)] 0=} +? ´`|",
            "Q W E␣€ R T Y U I O P Å ¨^~",
            "A S D F G H J K L Æ Ø '*",
            "<>\\ Z X C V B N M␣µ ,; .: -_",
        ],
        _ => ["`¬¦ 1! 2\" 3£ 4$€ 5% 6^ 7& 8* 9( 0) -_ =+", "Q W E R T Y U I O P [{ ]}", "A S D F G H J K L ;: '@ #~", "\\| Z X C V B N M ,< .> /?"],
    }
}

/// The name of a key in a language, given in English.
fn word(name: &str, language: &str) -> String {
    let list: &[(&str, &str)] = match language {
        "de" => &[
            ("Ctrl", "Strg"), ("Caps", "Feststell"), ("Shift", "Umschalt"), ("Ins", "Einfg"), ("Del", "Entf"), ("Home", "Pos1"), ("End", "Ende"),
            ("PgUp", "Bild ↑"), ("PgDn", "Bild ↓"), ("PrtSc", "Druck"), ("ScrLk", "Rollen"), ("Num", "Num"), ("Bksp", "←"), (".", ","),
        ],
        "fr" => &[
            ("Esc", "Échap"), ("Caps", "Verr Maj"), ("Shift", "Maj"), ("Ins", "Inser"), ("Del", "Suppr"), ("Home", "Début"), ("End", "Fin"),
            ("PgUp", "Pg ↑"), ("PgDn", "Pg ↓"), ("PrtSc", "Impr"), ("ScrLk", "Défil"), ("Num", "Verr Num"), ("Enter", "Entrée"), ("Bksp", "←"),
        ],
        "es" => &[
            ("Caps", "Bloq Mayús"), ("Shift", "Mayús"), ("Ins", "Insert"), ("Del", "Supr"), ("Home", "Inicio"), ("End", "Fin"),
            ("PgUp", "RePág"), ("PgDn", "AvPág"), ("PrtSc", "Impr Pant"), ("ScrLk", "Bloq Despl"), ("Num", "Bloq Num"), ("Enter", "Intro"), ("Bksp", "←"),
        ],
        "se" | "no" | "dk" => &[(".", ","), ("Bksp", "←")],
        _ => &[("Bksp", "Backspace")],
    };
    list.iter().find(|w| w.0 == name).map_or(name, |w| w.1).into()
}

/// Puts keys one after another from left to right.
struct Line<'a> {
    x: f64,
    y: f64,
    row: Row,
    language: &'a str,
    keys: &'a mut Vec<Key>,
}

impl Line<'_> {
    fn put(&mut self, size: DVec2, change: impl FnOnce(&mut Key)) -> &mut Self {
        // A key that is two deep reaches toward the front.
        let at = DVec2::new(self.x + size.x / 2.0, self.y - (size.y - 1.0) / 2.0);
        let mut k = Key { at, size, row: self.row, ..Default::default() };
        change(&mut k);
        self.keys.push(k);
        self.x += size.x;
        self
    }
    /// A key with a word on it.
    fn named(&mut self, name: &str, wide: f64) -> &mut Self {
        let main = word(name, self.language);
        self.put(DVec2::new(wide, 1.0), |k| (k.main, k.second) = (main, true))
    }
    fn all(&mut self, names: &str) -> &mut Self {
        names.split(' ').for_each(|n| _ = self.named(n, 1.0));
        self
    }
    fn types(&mut self, what: &str, wide: f64) -> &mut Self {
        let c: Vec<String> = what.chars().map(|c| if c == '␣' { String::new() } else { c.to_string() }).collect();
        let get = |i: usize| c.get(i).cloned().unwrap_or_default();
        self.put(DVec2::new(wide, 1.0), |k| (k.main, k.shift, k.alt) = (get(0), get(1), get(2)))
    }
    fn skip(&mut self, by: f64) -> &mut Self {
        self.x += by;
        self
    }
}

/// A ready-made keyboard. A full one has 105 keys with ISO and 104 without.
pub fn ready(plan: &Plan) -> Vec<Key> {
    let language = plan.language.as_str();
    let chars = characters(language).map(|r| r.split(' ').collect::<Vec<_>>());
    let iso = plan.iso;
    let (full, tkl) = (plan.size == "full", plan.size == "tkl" || plan.size == "full");
    let (small, has_function) = (plan.size == "60", tkl || plan.size == "75");
    let column = !tkl && !small;
    let mut keys = vec![];
    let mut line = |x: f64, y: f64, row: Row, f: &mut dyn FnMut(&mut Line)| f(&mut Line { x, y, row, language, keys: &mut keys });

    if tkl {
        line(0.0, 5.5, Row::Function, &mut |l| {
            l.named("Esc", 1.0).skip(1.0).all("F1 F2 F3 F4").skip(0.5).all("F5 F6 F7 F8").skip(0.5).all("F9 F10 F11 F12").skip(0.25).all("PrtSc ScrLk Pause");
        });
    } else if has_function {
        line(0.0, 5.0, Row::Function, &mut |l| _ = l.all("Esc F1 F2 F3 F4 F5 F6 F7 F8 F9 F10 F11 F12 PrtSc Ins Del"));
    }
    line(0.0, 4.0, Row::Number, &mut |l| {
        if has_function {
            l.types(chars[0][0], 1.0);
        } else {
            l.named("Esc", 1.0);
        }
        chars[0][1..].iter().for_each(|c| _ = l.types(c, 1.0));
        l.named("Bksp", 2.0);
        if tkl {
            l.skip(0.25).all("Ins Home PgUp");
        } else if column {
            l.named(if has_function { "Home" } else { "Del" }, 1.0);
        }
    });
    line(0.0, 3.0, Row::Top, &mut |l| {
        l.named("Tab", 1.5);
        chars[1].iter().for_each(|c| _ = l.types(c, 1.0));
        if iso {
            let main = word("Enter", language);
            // Its middle is that of the narrow part.
            l.skip(0.25).put(DVec2::new(1.25, 2.0), |k| (k.main, k.second, k.outline) = (main, true, Outline::IsoEnter));
        } else {
            l.types(chars[2][11], 1.5);
        }
        if tkl {
            l.skip(0.25).all("Del End PgDn");
        } else if column {
            l.named("PgUp", 1.0);
        }
    });
    line(0.0, 2.0, Row::Home, &mut |l| {
        l.named("Caps", 1.75);
        if plan.stepped {
            l.keys.last_mut().unwrap().outline = Outline::Stepped;
        }
        for (i, c) in chars[2].iter().take(if iso { 12 } else { 11 }).enumerate() {
            l.types(c, 1.0);
            if i == 3 || i == 6 {
                l.keys.last_mut().unwrap().homing = Homing::Bar;
            }
        }
        if iso { l.skip(1.25) } else { l.named("Enter", 2.25) };
        if column {
            l.named("PgDn", 1.0);
        }
    });
    line(0.0, 1.0, Row::Bottom, &mut |l| {
        l.named("Shift", if iso { 1.25 } else { 2.25 });
        chars[3].iter().skip(if iso { 0 } else { 1 }).for_each(|c| _ = l.types(c, 1.0));
        l.named("Shift", if column { 1.75 } else { 2.75 });
        if tkl {
            l.skip(1.25).named("↑", 1.0);
        } else if column {
            l.named("↑", 1.0).named("End", 1.0);
        }
    });
    line(0.0, 0.0, Row::Space, &mut |l| {
        ["Ctrl", "Win", "Alt"].iter().for_each(|n| _ = l.named(n, 1.25));
        l.put(DVec2::new(6.25, 1.0), |k| k.dish = Some(Dish::Arched));
        let right = if iso { "AltGr" } else { "Alt" };
        if column {
            l.named(right, 1.0).all("Fn Ctrl ← ↓ →");
        } else {
            [right, "Win", "Menu", "Ctrl"].iter().for_each(|n| _ = l.named(n, 1.25));
        }
        if tkl {
            l.skip(0.25).all("← ↓ →");
        }
    });
    if full {
        let tall = DVec2::new(1.0, 2.0);
        line(18.5, 4.0, Row::Number, &mut |l| _ = l.all("Num / * -"));
        for (y, row, digits) in [(3.0, Row::Top, "789"), (2.0, Row::Home, "456"), (1.0, Row::Bottom, "123")] {
            line(18.5, y, row, &mut |l| {
                for d in digits.chars() {
                    l.types(&d.to_string(), 1.0);
                    if d == '5' {
                        l.keys.last_mut().unwrap().homing = Homing::Bar;
                    }
                }
                let main = match row {
                    Row::Top => "+".into(),
                    Row::Bottom => word("Enter", language),
                    _ => return,
                };
                l.put(tall, |k| (k.main, k.second) = (main, true));
            });
        }
        line(18.5, 0.0, Row::Space, &mut |l| {
            let point = word(".", language);
            l.types("0", 2.0).types(&point, 1.0);
        });
    }
    centered(keys)
}

fn centered(mut keys: Vec<Key>) -> Vec<Key> {
    let ends = keys.iter().flat_map(|k| [k.at - k.size / 2.0, k.at + k.size / 2.0]).collect::<Vec<_>>();
    if let Some([low, high]) = crate::planar::bounds(&ends) {
        // Quarters of a unit stay quarters.
        let middle = ((low + high) / 2.0 * 4.0).round() / 4.0;
        keys.iter_mut().for_each(|k| k.at -= middle);
    }
    keys
}

/// Finds out which row each key is in from how far to the back it is.
fn find_rows(keys: &mut [Key]) {
    let mut order: Vec<usize> = (0..keys.len()).collect();
    order.sort_by(|a, b| keys[*b].at.y.total_cmp(&keys[*a].at.y));
    let mut lines: Vec<(f64, Vec<usize>)> = vec![];
    for i in order {
        // A tall key belongs to the row of its back half.
        let y = keys[i].at.y + (keys[i].size.y - 1.0).max(0.0) / 2.0;
        match lines.iter_mut().min_by(|a, b| (a.0 - y).abs().total_cmp(&(b.0 - y).abs())).filter(|l| (l.0 - y).abs() < 0.6) {
            Some(l) => l.1.push(i),
            None => lines.push((y, vec![i])),
        }
    }
    lines.sort_by(|a, b| b.0.total_cmp(&a.0));
    let rows: &[Row] = match lines.len() {
        1 => &[Row::Home],
        2 => &[Row::Home, Row::Bottom],
        3 => &[Row::Top, Row::Home, Row::Bottom],
        4 => &[Row::Top, Row::Home, Row::Bottom, Row::Space],
        _ => &[Row::Function, Row::Number, Row::Top, Row::Home, Row::Bottom, Row::Space],
    };
    let count = lines.len();
    for (n, (_, line)) in lines.into_iter().enumerate() {
        // Counted from the front, because more rows are added at the back.
        let row = rows[rows.len().saturating_sub(count - n)];
        line.into_iter().for_each(|i| keys[i].row = row);
    }
}

fn finish(mut keys: Vec<Key>) -> Result<Vec<Key>, String> {
    if keys.is_empty() {
        return Err("No keys were found in this file.".into());
    }
    if keys.len() > MOST_KEYS {
        return Err(format!("This layout has {} keys. A set can have {MOST_KEYS}.", keys.len()));
    }
    find_rows(&mut keys);
    for k in &mut keys {
        let one = k.main.chars().count() == 1 && k.size == DVec2::ONE;
        k.second = !one && !k.main.is_empty();
        if k.size.x >= 3.0 && k.main.is_empty() && k.dish.is_none() {
            k.dish = Some(Dish::Arched);
        }
    }
    Ok(centered(keys))
}

// ---- Keyboard Layout Editor ----

/// Reads JSON the way that site shows it: names without quotes, and rows
/// without brackets around them.
struct Loose<'a> {
    text: &'a [u8],
    at: usize,
    deep: usize,
}

impl Loose<'_> {
    fn next(&mut self) -> Option<u8> {
        while self.text.get(self.at).is_some_and(|c| c.is_ascii_whitespace()) {
            self.at += 1;
        }
        self.text.get(self.at).copied()
    }
    fn wrong(&self) -> String {
        format!("This is not a keyboard layout. It stops making sense at character {}.", self.at)
    }
    fn string(&mut self) -> Result<String, String> {
        let from = self.at;
        self.at += 1;
        while self.text.get(self.at).ok_or("A text in this layout has no end.")? != &b'"' {
            self.at += if self.text[self.at] == b'\\' { 2 } else { 1 };
        }
        self.at += 1;
        let raw = String::from_utf8_lossy(&self.text[from..self.at]).replace('\n', "\\n").replace('\t', " ");
        serde_json::from_str(&raw).map_err(|_| self.wrong())
    }
    fn value(&mut self) -> Result<Value, String> {
        self.deep += 1;
        if self.deep > 20 {
            return Err(self.wrong());
        }
        let v = match self.next().ok_or_else(|| self.wrong())? {
            b'"' => Value::String(self.string()?),
            open @ (b'[' | b'{') => {
                self.at += 1;
                let (mut list, mut map) = (vec![], serde_json::Map::new());
                loop {
                    match self.next().ok_or_else(|| self.wrong())? {
                        b']' | b'}' => break self.at += 1,
                        b',' => self.at += 1,
                        _ if open == b'[' => list.push(self.value()?),
                        first => {
                            let name = if first == b'"' { self.string()? } else { self.word() };
                            if self.next() != Some(b':') {
                                return Err(self.wrong());
                            }
                            self.at += 1;
                            let v = self.value()?;
                            map.insert(name, v);
                        }
                    }
                }
                if open == b'[' { Value::Array(list) } else { Value::Object(map) }
            }
            _ => {
                let w = self.word();
                serde_json::from_str(&w).or_else(|_| w.parse::<f64>().map(Value::from)).map_err(|_| self.wrong())?
            }
        };
        self.deep -= 1;
        Ok(v)
    }
    fn word(&mut self) -> String {
        let from = self.at;
        while self.text.get(self.at).is_some_and(|c| c.is_ascii_alphanumeric() || b"_.+-$".contains(c)) {
            self.at += 1;
        }
        String::from_utf8_lossy(&self.text[from..self.at]).into()
    }
}

fn plain(label: &str) -> String {
    // Icons and line breaks come as HTML.
    let (mut out, mut inside) = (String::new(), false);
    for c in label.chars() {
        match c {
            '<' if label.len() > 2 && label.contains('>') => inside = true,
            '>' if inside => inside = false,
            c if !inside => out.push(c),
            _ => {}
        }
    }
    [("&nbsp;", " "), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&amp;", "&")].iter().fold(out, |s, (a, b)| s.replace(a, b)).trim().chars().take(20).collect()
}

/// A file from Keyboard Layout Editor, downloaded or copied from its text.
pub fn from_kle(text: &str) -> Result<Vec<Key>, String> {
    let whole = format!("[{}]", text.trim().trim_start_matches('\u{feff}'));
    let mut read = Loose { text: whole.as_bytes(), at: 0, deep: 0 };
    let Value::Array(mut rows) = read.value()? else { return Err(read.wrong()) };
    // The brackets were there already.
    if let [Value::Array(inner)] = &rows[..]
        && inner.iter().any(|r| r.is_array())
    {
        rows = inner.clone();
    }
    let mut keys = vec![];
    let (mut turn, mut center, mut at) = (0.0, DVec2::ZERO, DVec2::ZERO);
    for row in rows.iter().filter_map(|r| r.as_array()) {
        let mut next = serde_json::Map::new();
        for item in row {
            let get = |m: &serde_json::Map<String, Value>, k: &str| m.get(k).and_then(|v| v.as_f64()).filter(|v| v.abs() < 1000.0);
            if let Value::Object(p) = item {
                let moved = ["r", "rx", "ry"].iter().any(|k| p.contains_key(*k));
                turn = get(p, "r").unwrap_or(turn);
                center = DVec2::new(get(p, "rx").unwrap_or(center.x), get(p, "ry").unwrap_or(center.y));
                if moved {
                    at = center;
                }
                at += DVec2::new(get(p, "x").unwrap_or(0.0), get(p, "y").unwrap_or(0.0));
                next.extend(p.clone());
                continue;
            }
            let Value::String(label) = item else { continue };
            let p = std::mem::take(&mut next);
            let on = |k: &str| p.get(k).and_then(|v| v.as_bool()).unwrap_or(false);
            let size = DVec2::new(get(&p, "w").unwrap_or(1.0), get(&p, "h").unwrap_or(1.0)).clamp(DVec2::splat(0.5), DVec2::splat(12.0));
            // It counts down from the top left corner, and turns clockwise.
            let middle = at + size / 2.0;
            at.x += size.x;
            if on("d") {
                continue;
            }
            let spot = center + DVec2::from_angle(f64::to_radians(turn)).rotate(middle - center);
            let labels: Vec<String> = label.split('\n').map(plain).collect();
            let l = |i: usize| labels.get(i).cloned().unwrap_or_default();
            let first = |list: &[usize]| list.iter().map(|i| l(*i)).find(|t| !t.is_empty()).unwrap_or_default();
            let (shift, main) = if !l(0).is_empty() && !l(1).is_empty() { (l(0), l(1)) } else { (String::new(), first(&[0, 1, 9, 6, 8, 10, 7, 11])) };
            let enter = size == DVec2::new(1.25, 2.0) && get(&p, "w2") == Some(1.5);
            keys.push(Key {
                at: DVec2::new(spot.x, -spot.y),
                size,
                turn: -turn,
                outline: if enter { Outline::IsoEnter } else if on("l") && size == DVec2::new(1.75, 1.0) { Outline::Stepped } else { Outline::Plain },
                homing: if on("n") { Homing::Bar } else { Homing::None },
                main,
                shift,
                alt: first(&[3, 2]),
                front: first(&[4, 5]),
                ..Default::default()
            });
        }
        at = DVec2::new(center.x, at.y + 1.0);
    }
    finish(keys)
}

// ---- KiCad boards ----

/// A switch on a board, in mm with y to the back.
#[derive(Clone, Debug, PartialEq)]
pub struct Switch {
    pub name: String,
    pub at: DVec2,
    pub turn: f64,
    pub size: DVec2,
}

/// Finds the switches on a KiCad board by the names of their footprints.
pub fn switches(board: &str) -> Result<Vec<Switch>, String> {
    if !board.trim_start().starts_with("(kicad_pcb") {
        return Err("This is not a KiCad board.".into());
    }
    let mut out = vec![];
    // Each footprint is one list on the highest level.
    let (bytes, mut deep, mut quoted, mut from) = (board.as_bytes(), 0usize, false, None);
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if quoted => i += 1,
            b'"' => quoted = !quoted,
            b'(' if !quoted => {
                deep += 1;
                if deep == 2 && (board[i..].starts_with("(footprint ") || board[i..].starts_with("(module ")) {
                    from = Some(i);
                }
            }
            b')' if !quoted => {
                deep = deep.saturating_sub(1);
                if deep == 1 && let Some(start) = from.take() {
                    out.extend(switch(&board[start..=i]));
                }
            }
            _ => {}
        }
        i += 1;
    }
    Ok(out)
}

/// The switch a footprint stands for, by its name.
pub(crate) fn switch(text: &str) -> Option<Switch> {
    let quoted = |after: &str| -> Option<&str> {
        let rest = text.split_once(after)?.1.trim_start();
        Some(if let Some(r) = rest.strip_prefix('"') { r.split('"').next()? } else { rest.split([' ', ')', '\n']).next()? })
    };
    let footprint = quoted("(footprint ").or_else(|| quoted("(module "))?;
    let name = footprint.rsplit(':').next()?.to_lowercase();
    let reference = quoted("(property \"Reference\"").or_else(|| quoted("(fp_text reference")).unwrap_or_default().to_string();
    let words: Vec<&str> = name.split(|c: char| !c.is_ascii_alphanumeric()).collect();
    let kind = ["mx", "choc", "alps", "cherry", "gateron", "kailh", "keyswitch"].iter().any(|k| words.iter().any(|w| w.starts_with(k)));
    // Stabilizers, reset buttons and diodes are not keys.
    let other = ["stab", "stabilizer", "diode", "reset", "led", "spst", "tactile", "button"].iter().any(|k| words.contains(k));
    if !kind || other {
        return None;
    }
    // Its own place comes first; those of its parts lie deeper.
    let mut deep = 0;
    let at = text.char_indices().find_map(|(i, c)| {
        deep += (c == '(') as i32 - (c == ')') as i32;
        (c == '(' && deep == 2 && text[i..].starts_with("(at ")).then(|| &text[i + 4..])
    })?;
    let at: Vec<f64> = at.split(')').next()?.split_whitespace().filter_map(|n| n.parse().ok()).collect();
    let (x, y, turn) = (*at.first()?, *at.get(1)?, at.get(2).copied().unwrap_or(0.0));
    let units = words.windows(2).find_map(|w| {
        // "2.00u" was split at its point.
        let u = w[1].strip_suffix('u')?;
        format!("{}.{u}", w[0]).parse::<f64>().ok()
    });
    let units = units.or_else(|| words.iter().find_map(|w| w.strip_suffix('u')?.parse().ok())).filter(|u| (0.5..=12.0).contains(u)).unwrap_or(1.0);
    let mut size = DVec2::new(units, 1.0);
    if words.contains(&"90deg") || words.contains(&"vertical") {
        size = size.perp().abs();
    }
    if name.contains("isoenter") || name.contains("iso_enter") {
        size = DVec2::new(1.25, 2.0);
    }
    let (turn, size) = upright(turn, size);
    Some(Switch { name: reference, at: DVec2::new(x, -y), turn, size })
}

/// A cap looks the same after half a turn, and legends are read from the front.
pub(crate) fn upright(turn: f64, size: DVec2) -> (f64, DVec2) {
    let turn = (turn + 90.0).rem_euclid(180.0) - 90.0;
    if (turn.abs() - 90.0).abs() < 1.0 { (0.0, DVec2::new(size.y, size.x)) } else { (turn, size) }
}

pub fn from_board(board: &str) -> Result<Vec<Key>, String> {
    // The names of footprints are enough if the rest of the board is damaged.
    crate::board::from_kicad(board).and_then(|b| b.keys()).or_else(|_| keys_of(switches(board)?))
}

pub(crate) fn keys_of(found: Vec<Switch>) -> Result<Vec<Key>, String> {
    if found.is_empty() {
        return Err("No switches were found on this board. Their footprints need a name with MX, Choc, Alps or Cherry in it.".into());
    }
    // Most boards use 19.05 mm. Some have their keys closer together.
    let whole = |v: DVec2| (v * 1e4).round() / 1e4;
    let mut keys = finish(found.into_iter().map(|s| Key { at: whole(s.at / PITCH), size: s.size, turn: s.turn, ..Default::default() }).collect())?;
    keys.iter_mut().for_each(|k| k.at = whole(k.at));
    keys.sort_by(|a, b| a.row.cmp(&b.row).then(a.at.x.total_cmp(&b.at.x)));
    Ok(keys)
}

/// The sizes to choose from, with those that need stabilizers.
pub fn sizes() -> Vec<(f64, bool)> {
    [1.0, 1.25, 1.5, 1.75, 2.0, 2.25, 2.75, 3.0, 6.0, 6.25, 6.5, 7.0].iter().map(|u| (*u, stabilizer(*u).is_some())).collect()
}
