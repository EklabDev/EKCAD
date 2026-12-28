//! Pictures to make a head like: how they lie over it, the marks that are put
//! on them, and the settings that follow from the marks.
//!
//! Seen from the front, u goes to the right, and seen from the side it goes to
//! where the face looks. v goes up. All is in the measures that the settings
//! describe, before the head is made larger for its wearer.

use crate::head::{Face, spots};
use crate::heads::{Head, faced};
use crate::object::{Kind, Value};
use glam::DVec2;
use serde::{Deserialize, Serialize};

/// Of each side, the name of every mark.
pub const FRONT: [&str; 12] = [
    "Right side of the face, at the eyes", "Left side of the face, at the eyes", "Right side of the jaw, at the mouth", "Left side of the jaw, at the mouth",
    "Left eye, outer corner", "Left eye, inner corner", "Left eye, top", "Left eye, bottom",
    "Right corner of the mouth", "Left corner of the mouth", "Middle of the mouth", "Lowest point of the chin",
];
pub const SIDE: [&str; 5] = ["Between the eyes, where it is deepest", "Tip of the nose", "Mouth", "Front of the chin", "Forehead"];

/// The settings that the marks of a side say something about.
const FROM_FRONT: [&str; 11] = ["chin", "cheeks", "jaw", "eyeWide", "eyeTall", "eyeApart", "eyeUp", "eyeTilt", "mouthWide", "mouthUp", "smile"];
const FROM_SIDE: [&str; 3] = ["nose", "noseUp", "profile"];

/// A picture that lies over the head.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sheet {
    /// Seen from the side instead of from the front.
    pub side: bool,
    pub name: String,
    /// Which file it is.
    pub stamp: u64,
    /// Its middle, its width in mm, and its height as a share of that.
    pub at: DVec2,
    pub width: f64,
    pub ratio: f64,
    /// From 0 to 1.
    pub opacity: f64,
    /// Left and right are swapped, for a face that looks to the left.
    #[serde(default)]
    pub flipped: bool,
    /// Where on the picture each mark was put, from 0 to 1 to the right and down.
    pub marks: Vec<Option<DVec2>>,
}

impl Sheet {
    /// A picture as it lies at first, about as large as the head.
    pub fn new(side: bool, name: String, stamp: u64, ratio: f64, head: &Head, values: &[f64]) -> Self {
        let count = if side { SIDE.len() } else { FRONT.len() };
        // While a setting has a problem there are no numbers to go by.
        let tall = faced(head, values).ok().map(|f| f.crown + f.chin).filter(|t| *t > 1.0).unwrap_or(273.0);
        let height = tall * 1.15;
        Self { side, name, stamp, at: DVec2::new(0.0, 4.0), width: height / ratio.max(0.01), ratio, opacity: 0.55, flipped: false, marks: vec![None; count] }
    }
    pub fn names(&self) -> &'static [&'static str] {
        if self.side { &SIDE } else { &FRONT }
    }
    /// From a place on the picture to where that lies.
    pub fn lies(&self, p: DVec2) -> DVec2 {
        let x = if self.flipped { 1.0 - p.x } else { p.x };
        self.at + DVec2::new(x - 0.5, (0.5 - p.y) * self.ratio) * self.width
    }
    pub fn on_picture(&self, p: DVec2) -> DVec2 {
        let q = (p - self.at) / self.width;
        let x = q.x + 0.5;
        DVec2::new(if self.flipped { 1.0 - x } else { x }, 0.5 - q.y / self.ratio)
    }
}

/// Where the marks of a side are on a head with these settings.
pub fn on_head(head: &Head, values: &[f64], side: bool) -> Option<Vec<DVec2>> {
    faced(head, values).ok().map(|f| at(&f, side))
}
fn at(f: &Face, side: bool) -> Vec<DVec2> {
    let (front, beside) = spots(f);
    if side { beside.to_vec() } else { front.to_vec() }
}

/// One thing that is looked for: how far one step goes, and what it is without any marks.
struct Dial<'a> {
    key: &'a str,
    least: f64,
    most: f64,
    usual: f64,
    step: f64,
    /// How strongly it is held to that.
    hold: f64,
}

/// How strongly everything is held to what is usual, so that what the marks
/// leave open does not wander off.
const HOLD: f64 = 0.06;
/// A picture does not say how large the head on it is. These settings, which are about
/// the size of all of the face, are the last to change.
const SIZES: [&str; 2] = ["chin", "cheeks"];

/// Finds the settings and the places of the pictures that bring head and marks
/// together. Only settings that marks say something about are changed.
pub fn follow(head: &mut Head, values: &[f64]) -> Result<(), String> {
    let maker = head.style.maker().ok_or("This version of EKCAD cannot make this object.")?;
    let mut face = head.clone();
    // The marks only count for what they can say something about.
    let put = |side: bool| head.sheets.iter().filter(|s| s.side == side).flat_map(|s| &s.marks).flatten().count();
    let keys: Vec<&str> = [(false, &FROM_FRONT[..]), (true, &FROM_SIDE[..])].into_iter().filter(|(side, _)| put(*side) > 2).flat_map(|k| k.1.iter().copied()).collect();
    // Where the marks that are on the pictures lie on the head.
    let marked = |head: &Head, values: &[f64]| -> Result<Vec<DVec2>, String> {
        let f = faced(head, values)?;
        Ok(head.sheets.iter().flat_map(|s| s.marks.iter().zip(at(&f, s.side)).filter(|m| m.0.is_some()).map(|m| m.1)).collect())
    };
    let before = marked(head, values)?;
    let mut dials: Vec<Dial> = vec![];
    for s in face.style.shown().filter(|s| keys.contains(&s.key.as_str())) {
        let (Kind::Number { least, most, .. }, Some(Value::Text(usual))) = (&s.kind, &s.start) else { continue };
        let usual = usual.parse().unwrap_or(0.0);
        // What none of the marks says anything about stays as it is.
        let Some(own) = head.style.numbers().iter().position(|n| n.0.key == s.key) else { continue };
        let moves = [0.02, -0.02].into_iter().any(|by| {
            let mut other = values.to_vec();
            other[own] = (other[own] + by * (most - least)).clamp(*least, *most);
            marked(head, &other).is_ok_and(|now| now.iter().zip(&before).any(|(a, b)| a.distance(*b) > 0.01))
        });
        if !moves {
            continue;
        }
        dials.push(Dial { key: maker.settings.iter().find(|m| m.key == s.key).map_or("", |m| m.key.as_str()), least: *least, most: *most, usual, step: (most - least) / 4.0, hold: HOLD * if SIZES.contains(&s.key.as_str()) { 10.0 } else { 1.0 } });
    }
    // Formulas of these settings are replaced by plain numbers from here on.
    let set = |face: &mut Head, dials: &[Dial], x: &[f64]| {
        for (d, x) in dials.iter().zip(x) {
            face.style.values.insert(d.key.into(), Value::Text(format!("{}", d.usual + x * d.step)));
        }
    };
    let others: Vec<(String, f64)> = head.style.numbers().iter().zip(values).map(|((s, _), v)| (s.key.clone(), *v)).collect();
    let numbers = |dials: &[Dial], x: &[f64], head: &Head| -> Vec<f64> {
        let find = |key: &str| dials.iter().position(|d| d.key == key).map(|i| dials[i].usual + x[i] * dials[i].step);
        head.style.numbers().iter().map(|(s, t)| find(&s.key).or_else(|| others.iter().find(|o| o.0 == s.key).map(|o| o.1)).unwrap_or_else(|| t.parse().unwrap_or(0.0))).collect()
    };
    let sheets: Vec<Sheet> = head.sheets.iter().filter(|s| s.marks.iter().any(Option::is_some)).cloned().collect();
    if sheets.is_empty() {
        return Ok(());
    }
    // Of every picture three more: how much wider, and how far it has to go.
    let n = dials.len();
    let mut x = vec![0.0; n + 3 * sheets.len()];
    let count = |s: &Sheet| s.marks.iter().flatten().count();
    let wide = |s: &Sheet, x: &[f64]| s.width * x[0].exp();
    let miss = |x: &[f64], face: &mut Head| -> Result<Vec<f64>, String> {
        set(face, &dials, &x[..n]);
        let f = faced(face, &numbers(&dials, &x[..n], face))?;
        let mut all: Vec<f64> = x[..n].iter().zip(&dials).map(|(x, d)| x * d.hold).collect();
        for (i, s) in sheets.iter().enumerate() {
            let place = &x[n + 3 * i..n + 3 * i + 3];
            let lies = Sheet { at: s.at + DVec2::new(place[1], place[2]) * 100.0, width: wide(s, place), ..s.clone() };
            // Two marks are needed to tell how large a picture is.
            all.push(place[0] * if count(s) > 1 { 0.02 } else { 1000.0 });
            for (m, on) in s.marks.iter().zip(at(&f, s.side)) {
                if let Some(m) = m {
                    let d = lies.lies(*m) - on;
                    all.extend([d.x, d.y]);
                }
            }
        }
        Ok(all)
    };
    let cost = |r: &[f64]| r.iter().map(|v| v * v).sum::<f64>();
    let clamp = |x: &mut [f64]| {
        for (d, x) in dials.iter().zip(x) {
            *x = x.clamp((d.least - d.usual) / d.step, (d.most - d.usual) / d.step);
        }
    };
    let mut now = miss(&x, &mut face)?;
    let mut damp = 1e-3;
    for _ in 0..40 {
        // What is at its limit and wants to go further takes no part.
        const TINY: f64 = 1e-4;
        let mut lean = vec![];
        for i in 0..x.len() {
            let mut y = x.clone();
            // Not past the end of a setting.
            let by = if dials.get(i).is_some_and(|d| d.usual + (x[i] + TINY) * d.step > d.most) { -TINY } else { TINY };
            y[i] += by;
            let r = miss(&y, &mut face)?;
            lean.push(r.iter().zip(&now).map(|(a, b)| (a - b) / by).collect::<Vec<f64>>());
        }
        let pull: Vec<f64> = lean.iter().map(|l| -l.iter().zip(&now).map(|(a, b)| a * b).sum::<f64>()).collect();
        let stuck: Vec<bool> = (0..x.len()).map(|i| dials.get(i).is_some_and(|d| {
            let v = d.usual + x[i] * d.step;
            v <= d.least + 1e-9 && pull[i] < 0.0 || v >= d.most - 1e-9 && pull[i] > 0.0
        })).collect();
        let free: Vec<usize> = (0..x.len()).filter(|i| !stuck[*i]).collect();
        let mut better = false;
        for _ in 0..8 {
            let a: Vec<Vec<f64>> = free.iter().map(|&i| {
                let mut row: Vec<f64> = free.iter().map(|&j| lean[i].iter().zip(&lean[j]).map(|(a, b)| a * b).sum()).collect();
                let k = row.len();
                let own = free.iter().position(|&f| f == i).unwrap_or(k);
                row[own] *= 1.0 + damp;
                row.push(pull[i]);
                row
            }).collect();
            let Some(by) = solved(a) else { damp *= 10.0; continue };
            let mut y = x.clone();
            free.iter().zip(&by).for_each(|(&i, b)| y[i] += b);
            clamp(&mut y);
            let r = miss(&y, &mut face)?;
            if cost(&r) < cost(&now) {
                better = cost(&now) - cost(&r) > 1e-6;
                (x, now, damp) = (y, r, (damp / 5.0).max(1e-9));
                break;
            }
            damp *= 6.0;
        }
        if !better {
            break;
        }
    }
    for (d, x) in dials.iter().zip(&x) {
        let v = ((d.usual + x * d.step) * 10.0).round() / 10.0;
        head.style.set(d.key, Value::Text(format!("{v}")))?;
    }
    for (i, s) in sheets.iter().enumerate() {
        let place = &x[n + 3 * i..];
        if let Some(to) = head.sheets.iter_mut().find(|t| t.side == s.side) {
            to.at = s.at + DVec2::new(place[1], place[2]) * 100.0;
            to.width = wide(s, place);
        }
    }
    Ok(())
}

/// Solves equations, each row with its right side at the end.
fn solved(mut a: Vec<Vec<f64>>) -> Option<Vec<f64>> {
    let n = a.len();
    for i in 0..n {
        let best = (i..n).max_by(|&p, &q| a[p][i].abs().total_cmp(&a[q][i].abs()))?;
        a.swap(i, best);
        if a[i][i].abs() < 1e-14 {
            return None;
        }
        let top = a[i].clone();
        for row in &mut a[i + 1..] {
            let k = row[i] / top[i];
            row.iter_mut().zip(&top).skip(i).for_each(|(r, t)| *r -= k * t);
        }
    }
    let mut x = vec![0.0; n];
    for i in (0..n).rev() {
        x[i] = (a[i][n] - (i + 1..n).map(|j| a[i][j] * x[j]).sum::<f64>()) / a[i][i];
    }
    Some(x)
}

/// How far the marks still are from the head, in mm: on average, and the farthest with its name.
pub fn off(head: &Head, values: &[f64]) -> Option<(f64, f64, &'static str)> {
    let mut all = vec![];
    for s in &head.sheets {
        let on = on_head(head, values, s.side)?;
        all.extend(s.marks.iter().zip(on).zip(s.names()).filter_map(|((m, on), n)| Some((s.lies((*m)?).distance(on), *n))));
    }
    let far = all.iter().copied().max_by(|a, b| a.0.total_cmp(&b.0))?;
    Some((all.iter().map(|a| a.0).sum::<f64>() / all.len() as f64, far.0, far.1))
}
