//! Reads the files a board is made from: Gerber layers and drill files.

use crate::board::{chain, recognise, to_edge};
use crate::planar::{Loops, area, bounds, grow, inside, loops_of, section, tidy};
use glam::DVec2;
use std::collections::{HashMap, HashSet};
use std::f64::consts::{PI, TAU};
use std::rc::Rc;

const INCH: f64 = 25.4;
/// How far a flattened arc may be off.
const FINE: f64 = 0.004;
/// Nothing on a board is further away than this.
pub(crate) const FAR: f64 = 1e5;
/// More points or holes than this cannot belong to a keyboard.
pub(crate) const MOST: usize = 2_000_000;
const MOST_HOLES: usize = 200_000;

/// A hole, or a slot if its ends differ.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Drill {
    pub a: DVec2,
    pub b: DVec2,
    pub size: f64,
    pub plated: Option<bool>,
}

impl Drill {
    pub fn round(&self) -> bool {
        self.a.distance(self.b) < 0.02
    }
    pub fn middle(&self) -> DVec2 {
        (self.a + self.b) / 2.0
    }
    pub fn moved(&self, by: DVec2) -> Self {
        Self { a: self.a + by, b: self.b + by, ..self.clone() }
    }
}

// ---- Curves ----

/// Points along an arc, from exactly `a` to exactly `b`.
pub(crate) fn arc(center: DVec2, a: DVec2, b: DVec2, sweep: f64) -> Vec<DVec2> {
    let (from, r, s) = ((a - center).to_angle(), a.distance(center), b.distance(center));
    let step = (2.0 * (1.0 - FINE / r.max(s).max(FINE)).acos()).min(TAU / 12.0);
    let n = (sweep.abs() / step - 1e-9).ceil().clamp(2.0, 4000.0) as usize;
    let mut out: Vec<_> = (0..=n)
        .map(|i| {
            let t = i as f64 / n as f64;
            center + DVec2::from_angle(from + sweep * t) * (r + (s - r) * t)
        })
        .collect();
    (out[0], out[n]) = (a, b);
    out
}

/// The angle from `a` to `b` around a center. Ends in one place are a full turn.
pub(crate) fn sweep(center: DVec2, a: DVec2, b: DVec2, left: bool) -> f64 {
    let turn = (b - center).to_angle() - (a - center).to_angle();
    match (a.distance(b) < 1e-9, left) {
        (true, true) => TAU,
        (true, false) => -TAU,
        (_, true) => turn.rem_euclid(TAU),
        (_, false) => -(-turn).rem_euclid(TAU),
    }
}

// ---- Gerber ----

#[derive(Clone, Default)]
pub(crate) struct Layer {
    /// What the file says it is, like "Profile,NP".
    role: String,
    lines: Vec<Line>,
    areas: Loops,
    flashes: Vec<(DVec2, f64)>,
}
#[derive(Clone)]
struct Line {
    points: Vec<DVec2>,
    width: f64,
    /// Drawn with a tool that is meant for the outline.
    profile: bool,
}

/// Splits "G01X100Y-20D01" into letters with their numbers.
fn words(s: &str) -> Vec<(u8, &str)> {
    let (b, mut i, mut out) = (s.as_bytes(), 0, vec![]);
    while i < b.len() {
        let letter = b[i].to_ascii_uppercase();
        i += 1;
        if letter.is_ascii_uppercase() {
            let from = i;
            while i < b.len() && matches!(b[i], b'0'..=b'9' | b'.' | b'+' | b'-') {
                i += 1;
            }
            out.push((letter, &s[from..i]));
        }
    }
    out
}

/// How coordinates without a decimal point are written.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Digits {
    whole: usize,
    part: usize,
    /// Zeros at the end are left out, not those at the start.
    cut_end: bool,
}

impl Digits {
    fn read(&self, s: &str) -> Option<f64> {
        if s.contains('.') {
            return s.parse().ok();
        }
        let digits = s.trim_start_matches(['+', '-']);
        if digits.is_empty() || digits.len() > 15 || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let all = self.whole + self.part;
        let more = if self.cut_end { all.saturating_sub(digits.len()) } else { 0 };
        let value = digits.parse::<f64>().ok()? * 10f64.powi(more as i32 - self.part as i32);
        Some(if s.starts_with('-') { -value } else { value })
    }
}

struct Plotter {
    layer: Layer,
    digits: Option<Digits>,
    steps: bool,
    unit: Option<f64>,
    tools: HashMap<u32, (f64, bool)>,
    tool: (f64, bool),
    profile: bool,
    at: DVec2,
    /// 1 for lines, 2 and 3 for arcs.
    way: u8,
    /// Whether arcs may be longer than a quarter.
    long: Option<bool>,
    area: Option<Vec<DVec2>>,
    last: u32,
    points: usize,
    /// Drawings that are used like a tool, and those not yet complete with the
    /// layer around them.
    blocks: HashMap<u32, Rc<Layer>>,
    making: Vec<(u32, Layer)>,
    /// The one in use.
    block: Option<u32>,
    /// How blocks are placed: mirrored, then turned, then scaled.
    mirror: DVec2,
    turn: f64,
    scale: f64,
    /// What is repeated from here on: how often, and how far apart.
    repeat: Option<(Start, [u32; 2], DVec2)>,
}

/// How many lines, areas and flashes there are.
type Start = [usize; 3];

impl Layer {
    fn end(&self) -> Start {
        [self.lines.len(), self.areas.len(), self.flashes.len()]
    }
    /// What was drawn since then.
    fn since(&self, start: Start) -> Self {
        let mut out = Self::default();
        out.lines.extend_from_slice(&self.lines[start[0]..]);
        out.areas.extend_from_slice(&self.areas[start[1]..]);
        out.flashes.extend_from_slice(&self.flashes[start[2]..]);
        out
    }
    fn size(&self) -> usize {
        self.lines.iter().map(|l| l.points.len()).chain(self.areas.iter().map(|a| a.len())).sum::<usize>() + self.flashes.len()
    }
}

impl Plotter {
    fn stamp(&mut self, what: &Layer, to: impl Fn(DVec2) -> DVec2, scale: f64) {
        self.points = self.points.saturating_add(what.size());
        if self.points > MOST {
            return;
        }
        let all = |l: &[DVec2]| l.iter().map(|p| to(*p)).collect::<Vec<_>>();
        self.layer.lines.extend(what.lines.iter().map(|l| Line { points: all(&l.points), width: l.width * scale, profile: l.profile }));
        self.layer.areas.extend(what.areas.iter().map(|a| all(a)));
        self.layer.flashes.extend(what.flashes.iter().map(|f| (to(f.0), f.1 * scale)));
    }

    fn finish_repeat(&mut self) {
        let Some((start, [nx, ny], step)) = self.repeat.take() else { return };
        self.close();
        let what = self.layer.since(start);
        if nx as f64 * ny as f64 * (what.size() + 1) as f64 > MOST as f64 {
            // Too much, as if all of it was drawn.
            self.points = MOST + 1;
            return;
        }
        for i in 1..nx * ny {
            let by = DVec2::new((i % nx) as f64, (i / nx) as f64) * step;
            self.stamp(&what, |p| p + by, 1.0);
        }
    }

    /// Ends the block that is being drawn.
    fn finish_block(&mut self) {
        self.finish_repeat();
        if let Some((number, outer)) = self.making.pop() {
            self.close();
            let block = std::mem::replace(&mut self.layer, outer);
            self.blocks.insert(number, Rc::new(block));
        }
    }

    fn extended(&mut self, s: &str) {
        let head = |n: usize| s.get(..n).unwrap_or_default();
        if let Some(role) = s.strip_prefix("TF.FileFunction,") {
            self.layer.role = role.trim().into();
        } else if let Some(f) = s.strip_prefix("TA.AperFunction,") {
            self.profile = f.starts_with("Profile");
        } else if head(2) == "TD" {
            self.profile = false;
        } else if head(2) == "FS" {
            let w = words(&s[2..]);
            if let Some(f) = w.iter().find(|w| w.0 == b'X' && w.1.len() == 2 && w.1.bytes().all(|b| b.is_ascii_digit())) {
                let n = |i: usize| (f.1.as_bytes()[i] - b'0') as usize;
                self.digits = Some(Digits { whole: n(0), part: n(1), cut_end: w.iter().any(|w| w.0 == b'T') });
            }
            self.steps = w.iter().any(|w| w.0 == b'I');
        } else if head(4) == "MOMM" {
            self.unit = Some(1.0);
        } else if head(4) == "MOIN" {
            self.unit = Some(INCH);
        } else if head(2) == "AB" {
            match s[2..].trim_start_matches('D').parse() {
                Ok(number) => {
                    self.finish_repeat();
                    // Every tool of an ordinary file has a number of its own.
                    if self.making.len() < 100 {
                        self.making.push((number, std::mem::take(&mut self.layer)));
                    }
                }
                Err(_) => self.finish_block(),
            }
        } else if head(2) == "SR" {
            self.finish_repeat();
            let w = words(&s[2..]);
            let get = |letter: u8| w.iter().find(|w| w.0 == letter).map(|w| w.1);
            let [nx, ny] = (*b"XY").map(|l| get(l).and_then(|v| v.parse().ok()).unwrap_or(1).max(1));
            let [x, y] = (*b"IJ").map(|l| get(l).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.abs() < FAR).unwrap_or(0.0));
            if (nx, ny) != (1, 1) {
                self.repeat = Some((self.layer.end(), [nx, ny], DVec2::new(x, y) * self.unit.unwrap_or(1.0)));
            }
        } else if head(2) == "LM" {
            self.mirror = DVec2::new(if s[2..].contains('X') { -1.0 } else { 1.0 }, if s[2..].contains('Y') { -1.0 } else { 1.0 });
        } else if head(2) == "LR" {
            self.turn = s[2..].parse().ok().filter(|v: &f64| v.is_finite()).unwrap_or(0.0);
        } else if head(2) == "LS" {
            self.scale = s[2..].parse().ok().filter(|v: &f64| *v > 0.0 && *v < 1000.0).unwrap_or(1.0);
        } else if let Some(rest) = s.strip_prefix("ADD") {
            let n = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
            let (number, shape) = rest.split_at(n);
            let size = match shape.split_once(',') {
                Some(("C" | "R" | "O" | "P", sizes)) => sizes.split('X').next().and_then(|v| v.parse::<f64>().ok()).filter(|v| (0.0..FAR).contains(v)),
                _ => None,
            };
            if let Ok(number) = number.parse() {
                self.tools.insert(number, (size.unwrap_or(0.0) * self.unit.unwrap_or(1.0), self.profile));
            }
        }
    }

    /// Returns false at the end of the file.
    fn command(&mut self, s: &str) -> Result<bool, String> {
        let s = s.trim();
        let mut words = words(s);
        if words.first().is_some_and(|w| w.0 == b'G' && w.1.parse() == Ok(4u32)) {
            if let Some((_, more)) = s.split_once("#@!") {
                self.extended(more.trim());
            }
            return Ok(true);
        }
        let (mut to, mut middle, mut placed, mut step) = (self.at, DVec2::ZERO, false, None);
        for (letter, text) in words.drain(..) {
            let whole = || text.parse::<u32>().map_err(|_| format!("\"{letter}{text}\" is not a command.", letter = letter as char));
            match letter {
                b'G' => match whole()? {
                    n @ 1..=3 => self.way = n as u8,
                    36 => self.area = Some(vec![]),
                    37 => {
                        self.close();
                        self.area = None;
                    }
                    70 => self.unit = Some(INCH),
                    71 => self.unit = Some(1.0),
                    74 => self.long = Some(false),
                    75 => self.long = Some(true),
                    90 => self.steps = false,
                    91 => self.steps = true,
                    _ => {}
                },
                b'X' | b'Y' | b'I' | b'J' => {
                    let digits = match self.digits {
                        Some(d) => d,
                        None if text.contains('.') => Digits { whole: 4, part: 6, cut_end: false },
                        None => return Err("It does not say how its numbers are written.".into()),
                    };
                    let v = digits.read(text).ok_or_else(|| format!("\"{text}\" is not a number."))? * self.unit.unwrap_or(1.0);
                    let old = if self.steps { self.at } else { DVec2::ZERO };
                    match letter {
                        b'X' => to.x = old.x + v,
                        b'Y' => to.y = old.y + v,
                        b'I' => middle.x = v,
                        _ => middle.y = v,
                    }
                    placed = true;
                }
                b'D' => match whole()? {
                    n @ 1..=3 => step = Some(n),
                    n => {
                        self.tool = self.tools.get(&n).copied().unwrap_or_default();
                        self.block = Some(n).filter(|n| self.blocks.contains_key(n));
                    }
                },
                b'M' if matches!(whole()?, 0 | 2) => return Ok(false),
                _ => {}
            }
        }
        if placed || step.is_some() {
            if to.abs().max_element() > FAR || middle.abs().max_element() > FAR {
                return Err("It draws something kilometers away.".into());
            }
            self.last = step.unwrap_or(self.last);
            self.draw(to, middle);
            self.at = to;
        }
        Ok(true)
    }

    fn close(&mut self) {
        if let Some(a) = &mut self.area
            && a.len() > 2
        {
            self.layer.areas.push(std::mem::take(a));
        }
    }

    fn draw(&mut self, to: DVec2, middle: DVec2) {
        match self.last {
            1 => {
                let points = self.curve(to, middle);
                self.points += points.len();
                match &mut self.area {
                    Some(a) if a.is_empty() => *a = points,
                    Some(a) => a.extend(&points[1..]),
                    None => self.layer.lines.push(Line { points, width: self.tool.0, profile: self.tool.1 }),
                }
            }
            2 => {
                self.close();
                self.area.iter_mut().for_each(|a| a.clear());
            }
            _ if self.block.is_some() => {
                let block = self.blocks[&self.block.unwrap()].clone();
                let (mirror, way, scale) = (self.mirror, DVec2::from_angle(self.turn.to_radians()), self.scale);
                self.stamp(&block, |p| to + way.rotate(p * mirror) * scale, scale);
            }
            _ => {
                self.points += 1;
                self.layer.flashes.push((to, self.tool.0));
            }
        }
    }

    fn curve(&self, to: DVec2, middle: DVec2) -> Vec<DVec2> {
        if self.way == 1 || middle == DVec2::ZERO {
            return vec![self.at, to];
        }
        let (at, left) = (self.at, self.way == 3);
        let off = |c: DVec2| (c.distance(at) - c.distance(to)).abs();
        // The old way gives no signs, so each corner is tried.
        let short = || {
            let all = [DVec2::ONE, DVec2::new(-1.0, 1.0), DVec2::new(1.0, -1.0), DVec2::NEG_ONE].map(|k| at + middle.abs() * k);
            all.into_iter().filter(|c| sweep(*c, at, to, left).abs() < PI / 2.0 + 0.02).min_by(|a, b| off(*a).total_cmp(&off(*b)))
        };
        let center = at + middle;
        let fits = off(center) < (middle.length() * 0.01).max(0.05);
        let center = match self.long {
            Some(false) if at.distance(to) < 1e-9 => return vec![at, to],
            Some(false) => short().unwrap_or(center),
            None if !fits => short().unwrap_or(center),
            _ => center,
        };
        arc(center, at, to, sweep(center, at, to, left))
    }
}

pub(crate) fn layer(text: &str) -> Result<Layer, String> {
    let text: String = text.chars().filter(|c| !matches!(c, '\r' | '\n')).collect();
    let mut p = Plotter {
        layer: Layer::default(),
        digits: None,
        steps: false,
        unit: None,
        tools: HashMap::new(),
        tool: (0.0, false),
        profile: false,
        at: DVec2::ZERO,
        way: 1,
        long: None,
        area: None,
        last: 2,
        points: 0,
        blocks: HashMap::new(),
        making: vec![],
        block: None,
        mirror: DVec2::ONE,
        turn: 0.0,
        scale: 1.0,
        repeat: None,
    };
    let (mut rest, mut inside) = (text.as_str(), false);
    loop {
        rest = rest.trim_start();
        if let Some(r) = rest.strip_prefix('%') {
            (rest, inside) = (r, !inside);
            continue;
        }
        if rest.is_empty() {
            break;
        }
        if inside && rest.starts_with("AM") {
            // The shape of a tool.
            rest = &rest[rest.find('%').unwrap_or(rest.len())..];
            continue;
        }
        // Only a comment may have a percent sign in it.
        let note = !inside && ["G04", "G4"].iter().any(|g| rest.strip_prefix(g).is_some_and(|r| !r.starts_with(|c: char| c.is_ascii_digit())));
        let (s, after) = rest.split_at(rest.find(|c| c == '*' || (c == '%' && !note)).unwrap_or(rest.len()));
        rest = after.strip_prefix('*').unwrap_or(after);
        if inside {
            p.extended(s.trim());
        } else if !s.trim().is_empty() && !p.command(s)? {
            break;
        }
        if p.points > MOST {
            return Err("It has too many lines.".into());
        }
    }
    p.close();
    p.finish_repeat();
    while !p.making.is_empty() {
        p.finish_block();
    }
    if p.points > MOST {
        return Err("It has too many lines.".into());
    }
    let mut out = p.layer;
    // Old files may not name their unit. No board is this small in mm.
    let all = || out.lines.iter().flat_map(|l| &l.points).chain(out.areas.iter().flatten()).chain(out.flashes.iter().map(|f| &f.0));
    if p.unit.is_none() && bounds(all()).is_some_and(|[a, b]| (b - a).max_element() < 20.0) {
        for l in &mut out.lines {
            l.points.iter_mut().for_each(|p| *p *= INCH);
            l.width *= INCH;
        }
        out.areas.iter_mut().flatten().for_each(|p| *p *= INCH);
        out.flashes.iter_mut().for_each(|f| *f = (f.0 * INCH, f.1 * INCH));
    }
    Ok(out)
}

impl Layer {
    fn outline(&self) -> Result<Loops, String> {
        if self.lines.is_empty() {
            // A hole in an area is reached by a cut that runs in and out.
            return chain(self.areas.iter().flat_map(|a| tidy(&vec![a.clone()], false)).map(closed).collect(), false);
        }
        chain(self.lines.iter().map(|l| l.points.clone()).collect(), false)
    }
    fn drills(self) -> Drills {
        let plated = plating(&self.role);
        let flat = |l: Line| l.points.windows(2).map(|w| (w[0], w[1], l.width)).collect::<Vec<_>>();
        let all = self.flashes.into_iter().map(|(p, s)| (p, p, s)).chain(self.lines.into_iter().flat_map(flat));
        Drills { holes: all.map(|(a, b, size)| Drill { a, b, size, plated }).collect(), ..Default::default() }
    }
}

fn closed(mut l: Vec<DVec2>) -> Vec<DVec2> {
    l.extend(l.first().copied());
    l
}

fn plating(role: &str) -> Option<bool> {
    match role.split(',').next().unwrap_or_default().trim() {
        "Plated" => Some(true),
        "NonPlated" => Some(false),
        _ => None,
    }
}

// ---- Drill files ----

#[derive(Default)]
struct Drills {
    holes: Vec<Drill>,
    /// What each closed path of a router takes away.
    cuts: Vec<Loops>,
    /// Some numbers have no decimal point, so they may have been read wrongly.
    unsure: bool,
}

/// Reads "3:3" after a hint in a comment.
fn hint(s: &str) -> Option<(usize, usize)> {
    let (a, b) = s.trim_start_matches(['{', ' ', '=']).split_once(':')?;
    let b: String = b.chars().take_while(|c| c.is_ascii_digit()).collect();
    Some((a.trim().parse().ok().filter(|n| *n < 8)?, b.parse().ok().filter(|n| *n < 8)?))
}

/// An arc of at most half a turn with this radius.
fn bow(a: DVec2, b: DVec2, r: f64, left: bool) -> Vec<DVec2> {
    let half = a.distance(b) / 2.0;
    if half < 1e-9 {
        return vec![a, b];
    }
    let up = (b - a).perp().normalize() * (r * r - half * half).max(0.0).sqrt();
    let center = (a + b) / 2.0 + if left { up } else { -up };
    arc(center, a, b, sweep(center, a, b, left))
}

/// `other` replaces the way coordinates are written, and a missing unit.
fn drills(text: &str, name: &str, other: Option<(Digits, f64)>) -> Result<Drills, String> {
    let upper = name.to_uppercase();
    // NPTH has PTH in it.
    let letters: String = upper.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let mut file = if upper.contains("NPTH") || ["NONPLATED", "NOTPLATED", "UNPLATED"].iter().any(|w| letters.contains(w)) {
        Some(false)
    } else if upper.contains("PTH") || upper.contains("PLATED") {
        Some(true)
    } else {
        None
    };
    let mut next = None;
    let (mut unit, mut digits, mut cut_end) = (None, None, None);
    // Without a unit, small drills mean inches.
    let lines = || text.split(['\r', '\n']);
    let sizes = lines().filter(|l| l.trim_start().starts_with('T')).flat_map(words).filter(|w| w.0 == b'C').filter_map(|w| w.1.parse::<f64>().ok());
    let guess = if sizes.fold(0.0, f64::max) < 0.3 { INCH } else { 1.0 };
    // Zeros at the start are only written if those at the end are not.
    let places = lines().filter(|l| l.trim_start().starts_with(['X', 'Y', 'T'])).flat_map(words).filter(|w| matches!(w.0, b'X' | b'Y'));
    let zeros = places.map(|w| w.1.trim_start_matches('-')).any(|n| n.len() > 1 && n.starts_with('0') && !n.contains('.'));
    let mut tools: HashMap<u32, (f64, Option<bool>)> = HashMap::new();
    let mut tool = (0.0, None);
    let (mut header, mut steps, mut route, mut way) = (false, false, false, 1);
    let mut at = DVec2::ZERO;
    let mut path: Option<Vec<DVec2>> = None;
    let mut out = Drills::default();
    let (mut unknown, mut unsure) = (0, false);

    for line in lines() {
        let (line, comment) = line.split_once(';').unwrap_or((line, ""));
        if !comment.is_empty() {
            if let Some((_, role)) = comment.split_once("TF.FileFunction,") {
                file = plating(role).or(file.filter(|_| !role.starts_with("Mixed")));
            } else if let Some((_, role)) = comment.split_once("TA.AperFunction,") {
                next = plating(role);
            }
            let c = comment.to_uppercase();
            if let Some((_, f)) = c.split_once("FORMAT") {
                digits = hint(f).or(digits);
                if f.contains("SUPPRESS TRAILING") {
                    cut_end = Some(true);
                }
            }
            if let Some((_, t)) = c.split_once("TYPE=") {
                file = Some(!t.starts_with("NON"));
            }
        }
        let line = line.trim().to_uppercase();
        if line.is_empty() {
            continue;
        }
        if line == "M48" {
            header = true;
            continue;
        }
        if line == "%" || line == "M95" {
            header = false;
            continue;
        }
        if line.starts_with("METRIC") || line.starts_with("INCH") || line == "M71" || line == "M72" {
            unit = Some(if line.starts_with("INCH") || line == "M72" { INCH } else { 1.0 });
            // Here the name says which zeros are kept.
            for part in line.split(',').skip(1) {
                match part {
                    "LZ" => cut_end = Some(true),
                    "TZ" => cut_end = Some(false),
                    p => {
                        if let Some((a, b)) = p.split_once('.')
                            && a.len() < 8 && b.len() < 8 && p.bytes().all(|c| matches!(c, b'0' | b'.'))
                        {
                            digits = Some((a.len(), b.len()));
                        }
                    }
                }
            }
            continue;
        }
        if line.starts_with("ICI") {
            steps = !line.ends_with("OFF");
            continue;
        }
        let words = words(&line);
        let (scale, format) = match other {
            Some((d, s)) => (unit.unwrap_or(s), d),
            None => {
                let s = unit.unwrap_or(guess);
                let (whole, part) = digits.unwrap_or(if s == INCH { (2, 4) } else { (3, 3) });
                (s, Digits { whole, part, cut_end: cut_end.unwrap_or(zeros) })
            }
        };
        let has_place = words.iter().any(|w| matches!(w.0, b'X' | b'Y'));
        // Some files do not mark the end of their header.
        header &= !(has_place && line.starts_with(['X', 'Y', 'G', 'T']));
        if line.starts_with('T') {
            let Some(Ok(number)) = words.first().map(|w| w.1.parse::<u32>()) else { continue };
            let size = words.iter().find(|w| w.0 == b'C');
            let chosen = !header || size.is_none();
            if let Some(size) = size.and_then(|w| w.1.parse::<f64>().ok()).filter(|s| *s > 0.0 && *s < 1000.0) {
                tools.insert(number, (size * unit.unwrap_or(guess), next.or(file)));
            }
            next = None;
            if chosen {
                // "T0101" is tool 1 with its correction.
                tool = tools.get(&number).or_else(|| tools.get(&(number / 100))).copied().unwrap_or_default();
            }
            if !has_place {
                continue;
            }
        }
        if (header && !line.starts_with('G')) || line.starts_with("G93") || !line.starts_with(['G', 'M', 'X', 'Y', 'R', 'T']) {
            continue;
        }
        let mut number = |text: &str| -> Result<f64, String> {
            unsure |= !text.contains('.');
            let v = format.read(text).ok_or_else(|| format!("\"{text}\" is not a number."))? * scale;
            if v.abs() > FAR { Err("A hole is kilometers away.".into()) } else { Ok(v) }
        };
        let (old, mut to, mut placed, mut slot) = (at, at, false, None);
        let (mut times, mut middle, mut radius) = (0, None, None);
        let (mut offset, mut lift) = (DVec2::ZERO, false);
        for (letter, text) in words {
            let whole = text.parse::<u32>().unwrap_or(u32::MAX);
            match letter {
                b'G' => match whole {
                    85 => slot = Some(to),
                    90 => steps = false,
                    91 => steps = true,
                    // Both lift the router.
                    0 | 5 | 81 => {
                        route = whole == 0;
                        finish(path.take(), tool, &mut out);
                    }
                    n @ 1..=3 => way = n,
                    _ => {}
                },
                b'M' => match whole {
                    15 => path = Some(vec![to]),
                    // On one line with a place it is still down on its way there.
                    16 | 17 if placed => lift = true,
                    16 | 17 => finish(path.take(), tool, &mut out),
                    2 | 25 if whole == 25 || has_place => return Err("It repeats groups of holes, which EKCAD cannot read. Export it again without that.".into()),
                    71 => unit = Some(1.0),
                    72 => unit = Some(INCH),
                    0 | 2 | 30 => {
                        finish(path.take(), tool, &mut out);
                        return done(out, unknown, unsure);
                    }
                    _ => {}
                },
                b'R' => times = whole.min(MOST_HOLES as u32),
                b'X' | b'Y' => {
                    let v = number(text)?;
                    let k = (letter == b'Y') as usize;
                    offset[k] = v;
                    to[k] = if steps { old[k] + v } else { v };
                    placed = true;
                }
                b'I' | b'J' => middle.get_or_insert(DVec2::ZERO)[(letter == b'J') as usize] = number(text)?,
                b'A' => radius = Some(number(text)?),
                _ => {}
            }
        }
        if !placed {
            continue;
        }
        if times > 0 {
            // The distance is given from hole to hole.
            for _ in 0..times {
                at += offset;
                out.holes.push(Drill { a: at, b: at, size: tool.0, plated: tool.1 });
                if out.holes.len() > MOST_HOLES {
                    return Err("It has too many holes.".into());
                }
            }
            if at.abs().max_element() > FAR {
                return Err("A hole is kilometers away.".into());
            }
            continue;
        }
        at = to;
        if let Some(p) = &mut path {
            let (from, left) = (p[p.len() - 1], way == 3);
            let points = match (way, middle, radius) {
                (1, ..) | (_, None, None) => vec![from, to],
                (_, Some(m), _) => arc(from + m, from, to, sweep(from + m, from, to, left)),
                (_, None, Some(r)) => bow(from, to, r, left),
            };
            if from != to || middle.is_some() {
                p.extend(&points[1..]);
            }
            if p.len() > MOST_HOLES {
                return Err("It has too many lines.".into());
            }
        } else if !route {
            unknown += (tool.0 == 0.0) as usize;
            out.holes.push(Drill { a: slot.unwrap_or(to), b: to, size: tool.0, plated: tool.1 });
            if out.holes.len() > MOST_HOLES {
                return Err("It has too many holes.".into());
            }
        }
        if lift {
            finish(path.take(), tool, &mut out);
        }
    }
    finish(path, tool, &mut out);
    done(out, unknown, unsure)
}

fn finish(path: Option<Vec<DVec2>>, tool: (f64, Option<bool>), out: &mut Drills) {
    let Some(p) = path else { return };
    if p.len() > 3 && p[0].distance(p[p.len() - 1]) < 0.01 {
        // The router also takes away half its width on the outside.
        out.cuts.push(loops_of(&grow(&section(&tidy(&vec![p], false)), tool.0 / 2.0, false)));
    } else {
        out.holes.extend(p.windows(2).map(|w| Drill { a: w[0], b: w[1], size: tool.0, plated: tool.1 }));
    }
}

fn done(mut out: Drills, unknown: usize, unsure: bool) -> Result<Drills, String> {
    out.unsure = unsure;
    if unknown > 0 && unknown == out.holes.len() {
        return Err("It does not say how large its holes are.".into());
    }
    out.holes.retain(|h| h.size > 0.0);
    Ok(out)
}

// ---- A set of files ----

/// A board as its files describe it.
pub(crate) struct Fab {
    pub name: String,
    pub outline: Loops,
    pub holes: Vec<Drill>,
    pub thickness: Option<f64>,
}

struct File {
    name: String,
    text: String,
    kind: Kind,
}
#[derive(PartialEq)]
enum Kind {
    Gerber,
    Drill,
    Other,
}

fn kind(text: &str) -> Kind {
    // What a file is stands near its start.
    let end = (0..=text.len().min(20_000)).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0);
    let start = &text[..end];
    let tool = |l: &str| {
        let w = words(l);
        l.starts_with('T') && w.first().is_some_and(|w| w.1.parse::<u32>().is_ok()) && w.iter().any(|w| w.0 == b'C' && w.1.parse::<f64>().is_ok())
    };
    if start.contains("%FS") || start.contains("%MO") || start.contains("%ADD") {
        Kind::Gerber
    } else if start.split(['\r', '\n']).any(|l| l.trim() == "M48" || tool(l.trim())) {
        Kind::Drill
    } else {
        Kind::Other
    }
}

pub(crate) fn is_part(text: &str) -> bool {
    kind(text) != Kind::Other
}

/// KiCad writes one of these beside the other files. It has the thickness.
pub(crate) fn is_job(name: &str) -> bool {
    name.to_lowercase().ends_with(".gbrjob")
}
fn thickness(job: &str) -> Option<f64> {
    let job: serde_json::Value = serde_json::from_str(job.trim_start_matches('\u{feff}')).ok()?;
    job["GeneralSpecs"]["BoardThickness"].as_f64().filter(|t| (0.1..20.0).contains(t))
}

/// Whether some files have no drill file (true) or no layers (false).
pub(crate) fn missing(files: &[(String, String)]) -> Option<bool> {
    let has = |k: Kind| files.iter().any(|f| kind(&f.1) == k);
    match (has(Kind::Gerber), has(Kind::Drill) || files.iter().any(|f| f.1.contains("TF.FileFunction,Plated") || f.1.contains("TF.FileFunction,NonPlated"))) {
        (true, false) => Some(true),
        (false, true) => Some(false),
        _ => None,
    }
}

/// The drill files or the layers that go with no other board, those with
/// a name like this one if there are any.
pub(crate) fn without_board(files: Vec<(String, String)>, own: &str, drills: bool) -> Vec<(String, String)> {
    let is = |f: &(String, String), drill: bool| kind(&f.1) == if drill { Kind::Drill } else { Kind::Gerber };
    let others: HashSet<String> = files.iter().filter(|f| is(f, !drills)).map(|f| base(&f.0)).collect();
    let mut free: Vec<_> = files.into_iter().filter(|f| is(f, drills) && !others.contains(&base(&f.0))).collect();
    let like = |f: &(String, String)| f.0.strip_prefix(own).is_some_and(|r| r.starts_with(['-', '_', '.', ' ']));
    if free.iter().any(like) {
        free.retain(like);
    }
    free
}

/// Whether a file could belong to a board, by the end of its name.
pub(crate) fn fits(name: &str) -> bool {
    let name = name.to_lowercase();
    let end = name.rsplit_once('.').map_or("", |n| n.1);
    let gerber = end.starts_with('g') && end.len() <= 4 && !["gif", "gz", "go", "glb", "gltf"].contains(&end);
    let drill = ["drl", "xln", "exc", "txt", "drd", "nc", "ncd", "tap", "rou", "drill"].contains(&end);
    !name.starts_with('.') && (gerber || drill || is_job(&name) || ["pho", "art", "dim", "outline", "oln"].contains(&end))
}

fn plain(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or(name)
}
fn stem(name: &str) -> &str {
    let name = plain(name);
    name.rsplit_once('.').map_or(name, |n| n.0)
}

/// The name of the board in the name of one of its files.
pub(crate) fn base(name: &str) -> String {
    const LAYERS: [&str; 16] = ["roundholes", "slotholes", "plated", "nonplated", "cu", "mask", "paste", "silkscreen", "silks", "cuts", "pth", "npth", "drl", "drl_map", "job", "adhesive"];
    let mut stem = stem(name);
    while let Some((start, end)) = stem.rsplit_once('-') {
        let end = end.to_lowercase();
        if start.is_empty() || !LAYERS.iter().any(|l| end == *l || end.ends_with(&format!("_{l}")) || end.ends_with(&format!(".{l}"))) {
            break;
        }
        stem = start;
    }
    stem.into()
}

fn role(f: &File) -> &str {
    f.text.split_once("TF.FileFunction,").map_or("", |t| t.1.split(['*', '%', '\n']).next().unwrap_or_default())
}

/// How likely a file has the outline. The best has the highest number.
fn rank(f: &File) -> usize {
    let role = role(f);
    if role.starts_with("Profile") {
        return 100;
    }
    let name = plain(&f.name).to_lowercase();
    if ["edge_cuts", "edge.cuts", "outline", "profile", "boardedge", "keepout"].iter().any(|w| name.contains(w)) || name.ends_with(".gko") {
        return 80;
    }
    if !role.is_empty() && !role.starts_with("Other") {
        return 0;
    }
    if [".gml", ".dim", ".oln"].iter().any(|e| name.ends_with(e)) {
        return 60;
    }
    let number = name.rsplit_once(".gm").and_then(|n| n.1.parse::<usize>().ok());
    number.map_or(0, |n| 50usize.saturating_sub(n).max(1))
}

fn role_is(f: &File, what: &[&str]) -> bool {
    f.text.split_once("TF.FileFunction,").is_some_and(|t| what.iter().any(|w| t.1.starts_with(w)))
}

/// Whether a layer may be one for anything, by its name and by what it says.
fn unnamed(f: &File) -> bool {
    let name = plain(&f.name).to_lowercase();
    let end = name.rsplit_once('.').map_or("", |n| n.1);
    let known = end.len() == 3 && (end.starts_with("gt") || (end.starts_with("gb") && !["gbr", "gbx"].contains(&end)));
    !known && (role(f).is_empty() || role(f).starts_with("Other"))
}

/// Which part of the holes is on the board, and how far they reach.
fn on_board(holes: &[Drill], outline: &Loops) -> (f64, f64) {
    // A router may also go around the board.
    let round: Vec<&Drill> = holes.iter().filter(|h| h.round()).collect();
    let holes = if round.is_empty() { holes.iter().collect() } else { round };
    let some: Vec<DVec2> = holes.iter().step_by(holes.len() / 400 + 1).map(|h| h.middle()).collect();
    let (Some([a, b]), Some([c, d])) = (bounds(&some), bounds(outline.iter().flatten())) else { return (1.0, 1.0) };
    let outside: Loops = outline.iter().filter(|l| area(l) > 0.0).cloned().collect();
    (some.iter().filter(|p| inside(**p, &outside)).count() as f64 / some.len() as f64, a.distance(b) / c.distance(d).max(1.0))
}

/// Moves holes back onto the copper if they were measured from another place.
fn shift(holes: &[Drill], spots: &[DVec2]) -> Option<DVec2> {
    let grid = |p: DVec2| ((p.x * 10.0).floor() as i64, (p.y * 10.0).floor() as i64);
    let filled: HashSet<_> = spots.iter().map(|p| grid(*p)).collect();
    let on = |p: DVec2| [(-0.05, -0.05), (-0.05, 0.05), (0.05, -0.05), (0.05, 0.05)].iter().any(|d| filled.contains(&grid(p + DVec2::from(*d))));
    let some: Vec<DVec2> = holes.iter().step_by(holes.len() / 60 + 1).map(Drill::middle).collect();
    let score = |by: DVec2| some.iter().filter(|p| on(**p + by)).count();
    // Some holes have no copper around them, so a few are tried.
    let tries = some.iter().step_by(some.len() / 6 + 1).flat_map(|h| spots.iter().take(5000).map(move |s| *s - *h));
    let best = tries.map(|by| (score(by), by)).max_by_key(|t| t.0)?;
    (some.len() >= 4 && best.0 * 10 >= some.len() * 9).then_some(best.1)
}

pub(crate) fn read(files: Vec<(String, String)>) -> Result<Fab, String> {
    let hidden = |n: &str| n.contains("__MACOSX") || plain(n).starts_with('.');
    let jobs: Vec<(String, f64)> = files.iter().filter(|(n, _)| is_job(n) && !hidden(n)).filter_map(|(n, t)| Some((base(n), thickness(t)?))).collect();
    let files: Vec<File> = files
        .into_iter()
        .filter(|(n, _)| !hidden(n))
        .map(|(name, text)| File { kind: kind(&text), name, text: text.trim_start_matches('\u{feff}').to_string() })
        // A drawing of the holes also has the outline in it.
        .filter(|f| f.kind != Kind::Other && !role_is(f, &["Drillmap"]) && !f.name.to_lowercase().contains("drl_map"))
        .collect();
    if files.is_empty() {
        return Err("There are no Gerber or drill files here. EKCAD needs the outline and the drill files of a board.".into());
    }
    // Boards in folders of their own may have files with the same names.
    let board = |f: &File| f.name[..f.name.len() - plain(&f.name).len()].to_string() + &base(&f.name);
    let is_drill = |f: &File| f.kind == Kind::Drill || role_is(f, &["Plated", "NonPlated"]);
    let drilled: HashSet<String> = files.iter().filter(|f| is_drill(f)).map(board).collect();
    let mut boards: Vec<String> = files.iter().filter(|f| rank(f) >= 80).map(board).filter(|b| drilled.contains(b)).collect();
    boards.sort();
    boards.dedup();
    if boards.len() > 1 {
        return Err(format!("These files belong to several boards: {}. Choose the files of one.", boards.join(", ")));
    }
    let wrong = |f: &File, e: String| format!("{} could not be read. {e}", plain(&f.name));

    let drilled = |other: Option<(Digits, f64)>| -> Result<Drills, String> {
        let mut all = Drills::default();
        for f in &files {
            let d = match f.kind {
                Kind::Drill => drills(&f.text, plain(&f.name), other).map_err(|e| wrong(f, e))?,
                Kind::Gerber if role_is(f, &["Plated", "NonPlated"]) => layer(&f.text).map_err(|e| wrong(f, e))?.drills(),
                _ => continue,
            };
            all.unsure |= d.unsure;
            all.holes.extend(d.holes);
            all.cuts.extend(d.cuts);
        }
        Ok(all)
    };
    let mut drills = drilled(None);

    let mut likely: Vec<(usize, &File)> = files.iter().filter(|f| f.kind == Kind::Gerber).map(|f| (rank(f), f)).filter(|r| r.0 > 0).collect();
    likely.sort_by_key(|r| std::cmp::Reverse(r.0));
    let (mut best, mut failed) = (None, None);
    let none = vec![];
    let holes = drills.as_ref().map_or(&none, |d| &d.holes);
    for (_, f) in likely {
        match layer(&f.text).and_then(|l| l.outline()) {
            Ok(l) if l.is_empty() => {}
            // One that has the holes in it is certain.
            Ok(l) if on_board(holes, &l).0 >= 0.95 => {
                best = Some((f, l));
                break;
            }
            Ok(l) => best = best.or(Some((f, l))),
            Err(e) => failed = failed.or(Some(wrong(f, e))),
        }
    }
    if best.is_none() {
        // Some programs draw the outline in every layer.
        for f in files.iter().filter(|f| f.kind == Kind::Gerber && f.text.contains("AperFunction,Profile")) {
            let Ok(l) = layer(&f.text) else { continue };
            let own = l.lines.into_iter().filter(|l| l.profile).map(|l| l.points).collect();
            if let Ok(l) = chain(own, false)
                && !l.is_empty()
            {
                best = Some((f, l));
                break;
            }
        }
    }
    if best.is_none() {
        // The name of a file may say nothing. The outline is the smallest closed
        // one around all holes, and has no pads.
        let mut found: Vec<(f64, &File, Loops)> = vec![];
        for f in files.iter().filter(|f| f.kind == Kind::Gerber && unnamed(f)) {
            let Ok(l) = layer(&f.text).and_then(|l| if l.flashes.is_empty() { l.outline() } else { Ok(vec![]) }) else { continue };
            if let Some([a, b]) = bounds(l.iter().flatten())
                && on_board(holes, &l).0 >= 0.95
            {
                found.push((a.distance(b), f, l));
            }
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        if found.len() == 1 || !holes.is_empty() {
            best = found.into_iter().next().map(|(_, f, l)| (f, l));
        }
    }
    let name = match (&best, failed) {
        (Some((f, _)), _) => base(&f.name),
        (None, Some(e)) => return Err(e),
        (None, None) => files.iter().find(|f| f.kind == Kind::Drill).map_or("Board".into(), |f| base(&f.name)),
    };
    let mut outline = best.map(|b| b.1).unwrap_or_default();

    let near = |d: &Drills| {
        let (on, far) = on_board(&d.holes, &outline);
        on >= 0.95 && (far > 0.25 || d.holes.len() < 4)
    };
    // The numbers are read in every usual way until the holes are on the board.
    let small = files.iter().filter(|f| f.kind == Kind::Drill).map(|f| f.text.len()).sum::<usize>() < 4_000_000;
    if small && !outline.is_empty() && drills.as_ref().map_or(true, |d| d.unsure && !near(d)) {
        let mut found: Vec<(usize, f64, Drills)> = vec![];
        for scale in [1.0, INCH] {
            for (whole, part) in [(3, 3), (2, 4), (4, 2), (3, 2), (2, 3), (2, 5), (4, 4), (3, 5)] {
                for cut_end in [false, true] {
                    if let Ok(d) = drilled(Some((Digits { whole, part, cut_end }, scale)))
                        && near(&d)
                    {
                        found.push((recognise(&d.holes).len(), on_board(&d.holes, &outline).1, d));
                    }
                }
            }
        }
        if let Some(f) = found.into_iter().max_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))) {
            drills = Ok(f.2);
        }
    }
    let mut drills = drills?;
    if !drills.holes.is_empty() && on_board(&drills.holes, &outline).0 < 0.95 {
        let copper = files.iter().filter(|f| f.kind == Kind::Gerber && rank(f) == 0 && !role_is(f, &["Plated", "NonPlated"]));
        let spots: Vec<DVec2> = copper.filter_map(|f| layer(&f.text).ok()).flat_map(|l| l.flashes).map(|f| f.0).collect();
        if let Some(by) = shift(&drills.holes, &spots) {
            drills.holes.iter_mut().for_each(|h| *h = h.moved(by));
            drills.cuts.iter_mut().flatten().flatten().for_each(|p| *p += by);
        }
    }
    if drills.cuts.len() > 2000 {
        return Err("The outline has too many cutouts.".into());
    }
    // A router that goes around the board makes its edge, and no cutout.
    let sheets: Vec<_> = outline.iter().filter(|l| area(l) > 0.0).map(|l| section(&vec![l.clone()])).collect();
    drills.cuts.retain(|c| {
        let c = section(c);
        !sheets.iter().any(|s| s.difference(&c).area() < s.area() * 0.01)
    });
    if !outline.is_empty() && !drills.cuts.is_empty() {
        outline = loops_of(&section(&outline).difference(&section(&drills.cuts.concat())));
    }
    let slots = drills.holes.iter().filter(|h| !h.round()).count();
    if !outline.is_empty() && slots * outline.iter().map(|l| l.len()).sum::<usize>() < 200_000_000 {
        let off = |p: DVec2, r: f64| !inside(p, &outline) || outline.iter().any(|l| to_edge(p, l) < r + 0.05);
        drills.holes.retain(|h| h.round() || ![h.a, h.middle(), h.b].iter().all(|p| off(*p, h.size / 2.0)));
    }
    if outline.is_empty() && drills.holes.is_empty() {
        return Err("These files have no outline and no holes. EKCAD needs the outline and the drill files of a board.".into());
    }
    let thickness = jobs.iter().find(|j| j.0 == name).or(jobs.first().filter(|_| jobs.len() == 1)).map(|j| j.1);
    Ok(Fab { name, outline, holes: drills.holes, thickness })
}
