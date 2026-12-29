//! Reads the board of a keyboard, from KiCad or from the files it is made from.

use crate::gerber::{self, Drill, FAR, MOST, arc, sweep};
use crate::keycap::{PITCH, stabilizer};
use crate::keyset::Key;
use crate::layouts::{self, upright};
use crate::planar::{Loops, area, bounds, inside};
use glam::DVec2;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::f64::consts::TAU;
use std::io::Read;
use std::path::Path;

/// In mm, seen from above, with y to the back.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Board {
    pub name: String,
    /// The outside runs counterclockwise, cutouts clockwise. Empty if the file
    /// has none. Round cutouts the size of a screw are in `holes` instead.
    pub outline: Loops,
    /// 1.6 if the files do not say it. Gerber files only do in a .gbrjob beside them.
    pub thickness: f64,
    pub holes: Vec<Hole>,
    pub switches: Vec<BoardSwitch>,
    pub parts: Vec<BoardPart>,
    /// Parts so low that they are only in the way of what lies on the board.
    /// None if the file does not tell them.
    #[serde(default)]
    pub low: Option<Vec<BoardPart>>,
    /// False if switches were only recognised by their holes.
    pub sure: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hole {
    pub at: DVec2,
    /// Its diameter, or the width of a slot.
    pub size: f64,
    pub kind: HoleKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HoleKind {
    /// For a screw.
    Mount,
    Other,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardSwitch {
    pub name: String,
    /// The middle of its stem.
    pub at: DVec2,
    /// Of its cap, in degrees counterclockwise.
    pub turn: f64,
    /// Of the switch itself, from 0 to 360. At 0 its pins are at the back.
    pub raw_turn: f64,
    /// Of its cap, in units.
    pub size: DVec2,
    pub kind: SwitchKind,
    pub hotswap: bool,
    /// Off for one that is only a guess.
    pub on: bool,
    /// From the middle to each side, if the cap needs a stabilizer.
    pub stabilizer: Option<f64>,
    /// If the board has the holes for that stabilizer: how it is turned. At 0
    /// its wire is at the front.
    #[serde(default)]
    pub bar: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SwitchKind {
    Mx,
    Choc,
    Alps,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardPart {
    pub name: String,
    pub what: PartKind,
    /// The name of its footprint.
    pub label: String,
    /// The middle of the box around it.
    pub at: DVec2,
    /// Of the box before turning.
    pub size: DVec2,
    pub turn: f64,
    /// It is on the underside.
    pub back: bool,
    /// Estimated height above the board.
    pub high: f64,
    pub plug: Option<Plug>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PartKind {
    Controller,
    Usb,
    Button,
    /// For the power.
    Switch,
    Battery,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plug {
    /// Where a cable goes in.
    pub at: DVec2,
    /// Points out of it.
    pub way: DVec2,
}

impl Board {
    /// Seen from the other side.
    pub(crate) fn mirror(&mut self) {
        let flip = |p: DVec2| DVec2::new(-p.x, p.y);
        self.outline.iter_mut().for_each(|l| {
            l.iter_mut().for_each(|p| *p = flip(*p));
            l.reverse();
        });
        self.holes.iter_mut().for_each(|h| h.at = flip(h.at));
        for s in &mut self.switches {
            (s.at, s.turn, s.raw_turn, s.bar) = (flip(s.at), -s.turn, -s.raw_turn, s.bar.map(|b| -b));
        }
        for p in self.parts.iter_mut().chain(self.low.iter_mut().flatten()) {
            (p.at, p.turn) = (flip(p.at), -p.turn);
            p.plug.iter_mut().for_each(|g| (g.at, g.way) = (flip(g.at), flip(g.way)));
        }
    }

    /// A cap for every switch that is on.
    pub fn keys(&self) -> Result<Vec<Key>, String> {
        let on = self.switches.iter().filter(|s| s.on);
        layouts::keys_of(on.map(|s| layouts::Switch { name: s.name.clone(), at: s.at, turn: s.turn, size: s.size }).collect())
    }
}

// ---- Files ----

const LARGEST: u64 = 100_000_000;
const MOST_FILES: usize = 2000;

/// Reads a KiCad board, a zip or folder of Gerber files, or one of those files.
pub fn read(path: &Path) -> Result<Board, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let bad = |e: String| format!("{name} could not be read. {e}");
    let about = std::fs::metadata(path).map_err(|e| bad(e.to_string()))?;
    if about.is_dir() {
        return folder(path, true).map_err(bad);
    }
    let end = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if end == "zip" {
        return zipped(path).map_err(bad);
    }
    let text = text(path).map_err(bad)?;
    if end == "kicad_pcb" || text.trim_start().starts_with("(kicad_") {
        let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        return from_kicad(&text).map(|b| Board { name: stem, ..b }).map_err(bad);
    }
    // One file is not a whole board. The others are beside it.
    let dir = path.parent().unwrap_or(Path::new(""));
    let own = gerber::base(&name);
    let beside = names(dir).into_iter().filter(|n| gerber::fits(n) && *n != name);
    let (same, others): (Vec<_>, Vec<_>) = beside.partition(|n| gerber::base(n) == own);
    let mut all = vec![(name.clone(), text)];
    all.extend(texts(dir, same).map_err(bad)?);
    if all.len() < 2 {
        all.extend(texts(dir, others).map_err(bad)?);
    } else if let Some(drills) = gerber::missing(&all) {
        // Some programs give the drill files a name of their own.
        let others = texts(dir, others).map_err(bad)?;
        all.extend(gerber::without_board(others, &own, drills));
    }
    from_gerbers(all).map_err(bad)
}

/// Opening a pipe would wait for its other end, so that is looked at first.
fn open(path: &Path) -> Result<std::fs::File, String> {
    if !std::fs::metadata(path).map_err(|e| e.to_string())?.is_file() {
        return Err("It is not a file.".into());
    }
    std::fs::File::open(path).map_err(|e| e.to_string())
}

fn text(path: &Path) -> Result<String, String> {
    let file = open(path)?;
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err("It is not a file.".into());
    }
    limited(file, LARGEST)
}

fn limited(from: impl Read, most: u64) -> Result<String, String> {
    let mut bytes = vec![];
    from.take(most + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > most {
        return Err("It is too large for a board.".into());
    }
    Ok(match String::from_utf8(bytes) {
        Ok(t) => t,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    })
}

/// The text of a file that belongs to a board. Its start already shows that.
fn part(path: &Path) -> Option<String> {
    let mut file = open(path).ok()?;
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return None;
    }
    let mut start = vec![];
    (&mut file).take(20_000).read_to_end(&mut start).ok()?;
    if !gerber::is_part(&String::from_utf8_lossy(&start)) && !gerber::is_job(&path.to_string_lossy()) {
        return None;
    }
    limited(start.as_slice().chain(file), LARGEST).ok()
}

/// The files in a folder, in order.
fn names(dir: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(if dir.as_os_str().is_empty() { Path::new(".") } else { dir });
    let mut all: Vec<String> = entries.into_iter().flatten().flatten().take(MOST_FILES * 5).filter_map(|e| e.file_name().into_string().ok()).collect();
    all.sort();
    all
}

fn texts(dir: &Path, files: Vec<String>) -> Result<Vec<(String, String)>, String> {
    let (mut out, mut total) = (vec![], 0);
    for n in files.into_iter().take(MOST_FILES) {
        // Other files may be anything, so one that cannot be read is no problem.
        let Some(t) = part(&dir.join(&n)) else { continue };
        total += t.len() as u64;
        if total > LARGEST * 2 {
            return Err("There is too much here for one board.".into());
        }
        out.push((n, t));
    }
    Ok(out)
}

const NOTHING: &str = "There is no board here. EKCAD reads a .kicad_pcb file, or the Gerber and drill files of a board.";

/// Only a folder that was chosen is also searched one level down.
fn folder(dir: &Path, down: bool) -> Result<Board, String> {
    let all = names(dir);
    let ends = |e: &str| all.iter().filter(|n| n.to_lowercase().ends_with(e) && !n.starts_with(['.', '_'])).collect::<Vec<_>>();
    match &ends(".kicad_pcb")[..] {
        [] => {}
        [one] => return read(&dir.join(one)),
        more => return Err(format!("There are {} boards in this folder. Choose one of them.", more.len())),
    }
    let files = texts(dir, all.iter().filter(|n| gerber::fits(n)).cloned().collect())?;
    if files.iter().any(|f| gerber::is_part(&f.1)) {
        return from_gerbers(files);
    }
    if let [one] = &ends(".zip")[..] {
        return zipped(&dir.join(one));
    }
    if down {
        let below = all.iter().filter(|n| !n.starts_with('.') && n.as_str() != "__MACOSX").map(|n| dir.join(n)).filter(|p| p.is_dir());
        let mut failed = None;
        for d in below.take(50) {
            match folder(&d, false) {
                Ok(b) => return Ok(b),
                Err(e) if e == NOTHING => {}
                Err(e) => failed = failed.or(Some(e)),
            }
        }
        return Err(failed.unwrap_or(NOTHING.into()));
    }
    Err(NOTHING.into())
}

fn zipped(path: &Path) -> Result<Board, String> {
    let file = open(path)?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(|_| "It is not a zip file, or it is damaged.")?;
    if zip.len() > MOST_FILES {
        return Err("It has too many files for a board.".into());
    }
    let (mut files, mut boards, mut left) = (vec![], vec![], LARGEST * 2);
    for i in 0..zip.len() {
        // Other files may be packed in a way that cannot be read.
        let entry = zip.by_index_raw(i).map_err(|e| e.to_string())?;
        let (name, is_file) = (entry.name().to_string(), entry.is_file());
        drop(entry);
        let short = name.rsplit('/').next().unwrap_or_default().to_string();
        let board = short.to_lowercase().ends_with(".kicad_pcb") && !short.starts_with(['.', '_']);
        if !is_file || name.contains("__MACOSX") || name.contains("backups/") || !(board || gerber::fits(&short)) {
            continue;
        }
        let entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let text = limited(entry, LARGEST.min(left))?;
        left -= text.len().min(left as usize) as u64;
        if board { boards.push((short, text)) } else { files.push((name, text)) }
    }
    match &boards[..] {
        [(name, text)] => from_kicad(text).map(|b| Board { name: Path::new(name).file_stem().unwrap_or_default().to_string_lossy().into(), ..b }),
        [] if files.is_empty() => Err(NOTHING.into()),
        [] => from_gerbers(files),
        more => Err(format!("There are {} boards in this file. Unpack it and choose one of them.", more.len())),
    }
}

// ---- Outlines ----

/// Ends this close are in one place.
const NEAR: f64 = 0.005;

/// Joins the pieces of an outline in any order. Coordinates in messages count y
/// `down` if the program that made the file does.
pub(crate) fn chain(pieces: Vec<Vec<DVec2>>, down: bool) -> Result<Loops, String> {
    const GAP: f64 = 0.05;
    if pieces.iter().map(|p| p.len()).sum::<usize>() > MOST {
        return Err("The outline has too many points.".into());
    }
    let place = |p: DVec2| format!("x {:.2}, y {:.2} mm", p.x, if down { -p.y } else { p.y });
    let mut loops: Loops = vec![];
    let mut open: Vec<Vec<DVec2>> = vec![];
    let mut seen = HashSet::new();
    for mut p in pieces {
        p.dedup_by(|a, b| a.distance(*b) < 1e-6);
        if p.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>() < 1e-3 {
            continue;
        }
        // Some boards have lines twice.
        let whole = |p: DVec2| ((p.x * 500.0).round() as i64, (p.y * 500.0).round() as i64);
        let [a, b] = bounds(&p).unwrap();
        let mut ends = [whole(p[0]), whole(p[p.len() - 1])];
        ends.sort();
        if !seen.insert((ends, whole(a), whole(b), whole(p.iter().sum::<DVec2>() / p.len() as f64))) {
            continue;
        }
        if p[0].distance(p[p.len() - 1]) < NEAR {
            p.pop();
            if p.len() > 2 {
                loops.push(p);
            }
        } else {
            open.push(p);
        }
    }

    // Ends that meet get the same number.
    let mut spots: Vec<DVec2> = vec![];
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    let cell = |p: DVec2, size: f64| ((p.x / size).floor() as i64, (p.y / size).floor() as i64);
    let around = |c: (i64, i64)| (-1..=1).flat_map(move |x| (-1..=1).map(move |y| (c.0 + x, c.1 + y)));
    let mut ends: Vec<[usize; 2]> = vec![];
    for p in &open {
        ends.push([p[0], p[p.len() - 1]].map(|e| {
            let c = cell(e, NEAR);
            let known = around(c).filter_map(|c| grid.get(&c)).flatten().find(|i| spots[**i].distance(e) < NEAR);
            known.copied().unwrap_or_else(|| {
                spots.push(e);
                grid.entry(c).or_default().push(spots.len() - 1);
                spots.len() - 1
            })
        }));
    }
    cut(&mut open, &mut ends, &spots)?;
    let count = |ends: &[[usize; 2]], used: &[bool]| {
        let mut n = vec![0; spots.len()];
        ends.iter().zip(used).filter(|e| *e.1).flat_map(|e| e.0).for_each(|i| n[*i] += 1);
        n
    };
    let mut used = vec![true; open.len()];
    let n = count(&ends, &used);
    let free: Vec<usize> = (0..spots.len()).filter(|i| n[*i] == 1).collect();
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    free.iter().for_each(|i| grid.entry(cell(spots[*i], GAP)).or_default().push(*i));
    let mut gaps: Vec<(f64, usize, usize)> = vec![];
    for i in &free {
        // More than a few ends in such a small place are not a gap.
        let others = around(cell(spots[*i], GAP)).filter_map(|c| grid.get(&c)).flat_map(|c| c.iter().take(20));
        gaps.extend(others.filter(|j| *j > i).map(|j| (spots[*i].distance(spots[*j]), *i, *j)).filter(|g| g.0 <= GAP));
    }
    gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut same: HashMap<usize, usize> = HashMap::new();
    for (_, i, j) in gaps {
        if !same.contains_key(&i) && !same.contains_key(&j) {
            same.extend([(i, i), (j, i)]);
        }
    }
    ends.iter_mut().flatten().for_each(|e| *e = *same.get(e).unwrap_or(e));

    // Lines on top of a closed shape add nothing.
    let sizes = loops.iter().map(|l| l.len()).sum::<usize>();
    if sizes > 0 && sizes * open.len() < 100_000_000 {
        let n = count(&ends, &used);
        let groups = groups(&ends, &used, spots.len());
        let mut loose = vec![false; spots.len()];
        ends.iter().flatten().filter(|i| n[**i] == 1).for_each(|i| loose[groups[*i]] = true);
        let mut keep: Vec<bool> = loose.iter().map(|l| !l).collect();
        for (p, e) in open.iter().zip(&ends).filter(|(_, e)| loose[groups[e[0]]]) {
            let on = |l: &Vec<DVec2>| p.windows(2).all(|w| [w[0], w[0].midpoint(w[1]), w[1]].iter().all(|q| to_edge(*q, l) < 0.02));
            keep[groups[e[0]]] |= !loops.iter().any(on);
        }
        used = ends.iter().map(|e| keep[groups[e[0]]]).collect();
    }

    // A lone line, like the mark of a cut, is no part of the outline.
    let n = count(&ends, &used);
    let first = n.iter().position(|n| *n == 1);
    let mut lone = vec![];
    for (k, e) in ends.iter().enumerate() {
        if used[k] && open[k].len() == 2 && e.iter().any(|i| n[*i] == 1) {
            used[k] = false;
            lone.push(k);
        }
    }
    let broken = |at: usize| {
        let p = spots[at];
        let gap = free.iter().filter(|i| **i != at).map(|i| spots[*i].distance(p)).min_by(f64::total_cmp).unwrap_or(0.0);
        format!("The outline of this board is open at {}. The next loose end is {gap:.2} mm away. Close it and try again.", place(p))
    };
    if let Some(first) = first
        && count(&ends, &used).contains(&1)
    {
        return Err(broken(first));
    }
    let groups = groups(&ends, &used, spots.len());
    let mut around = vec![false; spots.len()];
    walk(&open, &ends, &used, spots.len(), &mut |piece, l| {
        around[groups[ends[piece][0]]] = true;
        loops.push(l);
    });
    // Curves on top of each other give no way around. Better no board than half of one.
    for k in (0..open.len()).filter(|k| used[*k] && !around[groups[ends[*k][0]]]) {
        let [a, b] = bounds(&open[k]).unwrap();
        if a.distance(b) > 1.0 {
            return Err(format!("Lines of the outline lie on top of each other near {}. Delete the ones that are there twice.", place(open[k][0])));
        }
    }
    if let Some(first) = first
        && lone.iter().any(|k| !inside(open[*k][0].midpoint(open[*k][1]), &loops))
    {
        return Err(broken(first));
    }
    nest(loops)
}

/// Cuts straight lines where others end on them. Lines on top of each other are
/// then made of the same pieces, and one of each is enough.
fn cut(open: &mut Vec<Vec<DVec2>>, ends: &mut Vec<[usize; 2]>, spots: &[DVec2]) -> Result<(), String> {
    // No outline has this many. Each line is compared with many spots.
    if open.len() > 20_000 {
        return Ok(());
    }
    let mut order: Vec<usize> = (0..spots.len()).collect();
    order.sort_by(|a, b| spots[*a].x.total_cmp(&spots[*b].x));
    let (mut seen, mut work) = (HashSet::new(), 0);
    for (l, e) in std::mem::take(open).into_iter().zip(std::mem::take(ends)) {
        let (a, b) = (spots[e[0]], spots[e[1]]);
        let (way, long) = ((b - a).normalize_or_zero(), a.distance(b));
        if l.len() != 2 || long < NEAR {
            open.push(l);
            ends.push(e);
            continue;
        }
        let (low, high) = (a.min(b) - NEAR, a.max(b) + NEAR);
        let near = order[order.partition_point(|i| spots[*i].x < low.x)..].iter().take_while(|i| spots[**i].x <= high.x);
        let along = near.map(|i| ((spots[*i] - a).dot(way), *i)).filter(|(t, i)| *t > NEAR && *t < long - NEAR && way.perp_dot(spots[*i] - a).abs() < NEAR);
        let mut on: Vec<(f64, usize)> = along.collect();
        on.sort_by(|a, b| a.0.total_cmp(&b.0));
        work += on.len();
        if work > MOST {
            return Err("The outline has too many lines on top of each other.".into());
        }
        let whole = on.is_empty();
        let all: Vec<usize> = std::iter::once(e[0]).chain(on.into_iter().map(|o| o.1)).chain([e[1]]).collect();
        for w in all.windows(2) {
            if seen.insert([w[0].min(w[1]), w[0].max(w[1])]) {
                open.push(if whole { l.clone() } else { vec![spots[w[0]], spots[w[1]]] });
                ends.push([w[0], w[1]]);
            }
        }
    }
    Ok(())
}

/// The same number for all spots that hang together.
fn groups(ends: &[[usize; 2]], used: &[bool], spots: usize) -> Vec<usize> {
    let mut up: Vec<usize> = (0..spots).collect();
    fn top(up: &mut [usize], mut i: usize) -> usize {
        while up[i] != i {
            up[i] = up[up[i]];
            i = up[i];
        }
        i
    }
    for (e, _) in ends.iter().zip(used).filter(|e| *e.1) {
        let (a, b) = (top(&mut up, e[0]), top(&mut up, e[1]));
        up[a] = b;
    }
    (0..spots).map(|i| top(&mut up, i)).collect()
}

/// Goes around the outside of all pieces that hang together. Each way around is
/// handed over with one of its pieces.
fn walk(open: &[Vec<DVec2>], ends: &[[usize; 2]], used: &[bool], spots: usize, found: &mut impl FnMut(usize, Vec<DVec2>)) {
    // Every piece can be walked in two ways: 2 k and, backward, 2 k + 1.
    let way = |h: usize| {
        let p = &open[h / 2];
        if h.is_multiple_of(2) { p[1] - p[0] } else { p[p.len() - 2] - p[p.len() - 1] }.to_angle()
    };
    let mut leaving: Vec<Vec<usize>> = vec![vec![]; spots];
    for k in (0..open.len()).filter(|k| used[*k]) {
        leaving[ends[k][0]].push(2 * k);
        leaving[ends[k][1]].push(2 * k + 1);
    }
    let mut next = vec![usize::MAX; open.len() * 2];
    for l in &mut leaving {
        l.sort_by(|a, b| way(*a).total_cmp(&way(*b)));
        for (i, h) in l.iter().enumerate() {
            // The first way to the right after coming in keeps the area on the left.
            next[h ^ 1] = l[(i + l.len() - 1) % l.len()];
        }
    }
    let mut done = vec![false; next.len()];
    for start in 0..next.len() {
        if done[start] || !used[start / 2] {
            continue;
        }
        let (mut h, mut l) = (start, vec![]);
        while !done[h] {
            done[h] = true;
            let p = &open[h / 2];
            let mut add = |q: &DVec2| {
                if l.last().is_none_or(|e: &DVec2| e.distance(*q) > NEAR) {
                    l.push(*q);
                }
            };
            // The last point comes with the next piece.
            if h.is_multiple_of(2) { p.iter().for_each(&mut add) } else { p.iter().rev().for_each(&mut add) }
            h = next[h];
        }
        // Seen from outside it runs the other way.
        if area(&l) < 0.0 {
            l.reverse();
            found(start / 2, l);
        }
    }
}

/// How far a point is from the line around an area.
pub(crate) fn to_edge(p: DVec2, l: &[DVec2]) -> f64 {
    let far = |i: usize| {
        let (a, d) = (l[i], l[(i + 1) % l.len()] - l[i]);
        let t = ((p - a).dot(d) / d.length_squared().max(1e-18)).clamp(0.0, 1.0);
        p.distance_squared(a + d * t)
    };
    (0..l.len()).map(far).fold(f64::MAX, f64::min).sqrt()
}

/// Whether two outlines are one, drawn twice or as both sides of a line.
/// `b` is the smaller one.
fn twin(a: &[DVec2], b: &[DVec2], work: &mut usize) -> bool {
    let mut all = |a: &[DVec2], b: &[DVec2], most: f64| {
        (0..a.len()).all(|i| {
            *work += b.len() * 2;
            let (p, q) = (a[i], a[(i + 1) % a.len()]);
            *work < 1_000_000_000 && to_edge(p, b) <= most && to_edge(p.midpoint(q), b) <= most
        })
    };
    // Corners are further apart than the lines between them.
    all(b, a, 0.5) && all(a, b, 0.75)
}

/// Whether a loop is small enough to be the hole of a screw, by its box.
fn small(l: &[DVec2], [a, b]: [DVec2; 2]) -> bool {
    l.len() >= 12 && (b - a).max_element() <= SCREW[1] + 0.02
}

/// Leaves out points on straight lines, and gives each loop its direction.
fn nest(loops: Loops) -> Result<Loops, String> {
    let mut all: Vec<Loops> = vec![];
    for mut l in loops {
        while l.len() > 1 && l[0].distance(l[l.len() - 1]) < NEAR {
            l.pop();
        }
        let mut out: Vec<DVec2> = vec![];
        let n = l.len();
        for (i, p) in l.iter().enumerate() {
            let (a, b) = (*out.last().unwrap_or(&l[n - 1]), l[(i + 1) % n]);
            let d = (b - a).normalize_or_zero();
            let on = d != DVec2::ZERO && d.perp_dot(*p - a).abs() < 1e-5 && (*p - a).dot(b - *p) >= 0.0;
            if !on && p.distance(a) > 1e-4 {
                out.push(*p);
            }
        }
        if out.len() > 2 && area(&out).abs() > 0.01 {
            all.push(vec![out]);
        }
    }
    // Panels have rows of small holes along their cuts.
    if all.iter().filter(|l| !small(&l[0], bounds(&l[0]).unwrap())).count() > 2000 || all.len() > 10_000 {
        return Err("The outline has too many cutouts.".into());
    }
    all.sort_by(|a, b| area(&b[0]).abs().total_cmp(&area(&a[0]).abs()));
    let mut boxes: Vec<[DVec2; 2]> = vec![];
    let (mut work, mut kept) = (0, vec![]);
    all.retain(|l| {
        let own = bounds(&l[0]).unwrap();
        let close = |o: &[DVec2; 2]| (own[0] - o[0]).min(o[1] - own[1]).min_element() > -0.02 && (own[0] - o[0]).max(o[1] - own[1]).max_element() < 0.75;
        let again = boxes.iter().zip(&kept).any(|(o, k): (_, &Vec<DVec2>)| close(o) && twin(k, &l[0], &mut work));
        if !again {
            boxes.push(own);
            kept.push(l[0].clone());
        }
        !again
    });
    let deep: Vec<usize> = (0..all.len())
        .map(|i| {
            let p = all[i][0][0];
            (0..i).filter(|j| p.cmpge(boxes[*j][0]).all() && p.cmple(boxes[*j][1]).all() && inside(p, &all[*j])).count()
        })
        .collect();
    Ok(all
        .into_iter()
        .zip(deep)
        .map(|(mut l, deep)| {
            let mut l = l.remove(0);
            if (area(&l) > 0.0) == (deep % 2 == 1) {
                l.reverse();
            }
            l
        })
        .collect())
}

/// Takes the cutouts for screws out of an outline.
fn take_rounds(outline: &mut Loops) -> Vec<Drill> {
    let mut out = vec![];
    outline.retain(|l| {
        let Some([a, b]) = bounds(l) else { return false };
        if !small(l, [a, b]) {
            return true;
        }
        let mut middle = (a + b) / 2.0;
        // The box of an arc from lines is a little off.
        for _ in 0..20 {
            let r = l.iter().map(|p| p.distance(middle)).sum::<f64>() / l.len() as f64;
            middle += l.iter().map(|p| (*p - middle) * (1.0 - r / p.distance(middle).max(1e-9))).sum::<DVec2>() * 2.0 / l.len() as f64;
        }
        let r = l.iter().map(|p| p.distance(middle)).sum::<f64>() / l.len() as f64;
        if l.iter().any(|p| (p.distance(middle) - r).abs() > 0.01) {
            return true;
        }
        out.push(Drill { a: middle, b: middle, size: (r * 2e4).round() / 1e4, plated: Some(false) });
        false
    });
    out
}

// ---- Switches by their holes ----

/// Sizes of holes for screws.
const SCREW: [f64; 2] = [2.0, 6.5];

struct Pattern {
    kind: SwitchKind,
    middle: [f64; 2],
    /// From the middle to the plastic posts, or 0 without them.
    post: f64,
    contacts: [DVec2; 2],
}

const MX: [DVec2; 2] = [DVec2::new(-3.81, 2.54), DVec2::new(2.54, 5.08)];
const CHOC: [DVec2; 2] = [DVec2::new(0.0, 5.9), DVec2::new(5.0, 3.8)];
const PATTERNS: [Pattern; 7] = [
    Pattern { kind: SwitchKind::Mx, middle: [3.8, 4.2], post: 5.08, contacts: MX },
    // For both kinds.
    Pattern { kind: SwitchKind::Mx, middle: [4.8, 5.3], post: 5.08, contacts: MX },
    Pattern { kind: SwitchKind::Choc, middle: [3.3, 3.6], post: 5.5, contacts: CHOC },
    Pattern { kind: SwitchKind::Choc, middle: [4.8, 5.3], post: 5.5, contacts: CHOC },
    Pattern { kind: SwitchKind::Mx, middle: [3.8, 4.2], post: 0.0, contacts: MX },
    Pattern { kind: SwitchKind::Choc, middle: [4.8, 5.3], post: 0.0, contacts: CHOC },
    // Low ones from Gateron.
    Pattern { kind: SwitchKind::Mx, middle: [5.1, 5.4], post: 0.0, contacts: [DVec2::new(4.4, 4.7), DVec2::new(-2.6, 5.75)] },
];
const OFF: f64 = 0.15;
/// Everything this close to its middle belongs to a switch.
const BODY: f64 = 7.0;

pub(crate) struct Found {
    at: DVec2,
    turn: f64,
    kind: SwitchKind,
    hotswap: bool,
    /// Both contacts are there, not only the posts.
    sure: bool,
    /// It goes in from the back of the board.
    behind: bool,
}

struct Holes<'a> {
    all: &'a [Drill],
    grid: HashMap<(i32, i32), Vec<usize>>,
}

impl<'a> Holes<'a> {
    fn new(all: &'a [Drill]) -> Self {
        let mut grid: HashMap<_, Vec<usize>> = HashMap::new();
        for (i, h) in all.iter().enumerate().filter(|(_, h)| h.size > 0.85) {
            for p in [h.a, h.middle(), h.b] {
                let cell = grid.entry(Self::cell(p)).or_default();
                // No more than this fit without cutting into each other.
                if cell.len() < 8 && !cell.contains(&i) {
                    cell.push(i);
                }
            }
        }
        Self { all, grid }
    }
    fn cell(p: DVec2) -> (i32, i32) {
        (p.x.floor() as i32, p.y.floor() as i32)
    }
    fn within(&self, p: DVec2, far: f64) -> impl Iterator<Item = (usize, &'a Drill)> {
        let (a, b) = (Self::cell(p - far), Self::cell(p + far));
        let cells = (a.0..=b.0).flat_map(move |x| (a.1..=b.1).map(move |y| (x, y)));
        cells.filter_map(|c| self.grid.get(&c)).flatten().map(|i| (*i, &self.all[*i]))
    }
    /// A hole at a place. A slot may also only reach there.
    fn at(&self, p: DVec2, off: f64, size: impl Fn(f64) -> bool) -> Option<usize> {
        let far = |h: &Drill| {
            let d = h.b - h.a;
            let t = if h.round() { 0.5 } else { ((p - h.a).dot(d) / d.length_squared()).clamp(0.0, 1.0) };
            h.a.lerp(h.b, t).distance(p)
        };
        self.within(p, off).filter(|(_, h)| size(h.size) && far(h) < off).min_by(|a, b| far(a.1).total_cmp(&far(b.1))).map(|h| h.0)
    }
}

fn pin(size: f64) -> bool {
    (0.9..1.65).contains(&size) || socket(size)
}
fn socket(size: f64) -> bool {
    (2.8..3.25).contains(&size)
}

/// Finds switches at any angle, on either side of the board.
pub(crate) fn recognise(all: &[Drill]) -> Vec<Found> {
    let holes = Holes::new(all);
    let mut found: Vec<(u32, Found)> = vec![];
    for middle in all.iter().filter(|h| h.round() && (3.3..5.4).contains(&h.size)) {
        let c = middle.a;
        let mut best: Option<(u32, Found)> = None;
        for p in PATTERNS.iter().filter(|p| middle.size >= p.middle[0] && middle.size <= p.middle[1]) {
            let mut try_at = |angle: f64, side: f64, posts: u32| {
                let turn = DVec2::from_angle(angle);
                let contacts = p.contacts.map(|q| holes.at(c + turn.rotate(DVec2::new(q.x * side, q.y)), OFF, pin));
                let both = contacts.iter().flatten().count() as u32;
                if posts + both < 2 || (posts == 0 && both < 2) {
                    return;
                }
                let score = posts + both + if both == 2 { 10 } else { 0 };
                if best.as_ref().is_none_or(|b| b.0 < score) {
                    let mut turn = angle.to_degrees().rem_euclid(360.0);
                    let right = (turn / 90.0).round() * 90.0;
                    turn = if (turn - right).abs() < 0.5 { right } else { (turn * 100.0).round() / 100.0 }.rem_euclid(360.0);
                    let hotswap = contacts.iter().flatten().any(|i| socket(all[*i].size));
                    best = Some((score, Found { at: c, turn, kind: p.kind, hotswap, sure: both == 2, behind: side < 0.0 }));
                }
            };
            if p.post > 0.0 {
                let post = |s: f64| (1.5..=2.0).contains(&s);
                for (_, h) in holes.within(c, p.post + OFF).filter(|(_, h)| post(h.size) && (h.middle().distance(c) - p.post).abs() < OFF) {
                    let d = h.middle() - c;
                    if let Some(other) = holes.at(c - d, OFF, post) {
                        let angle = (h.middle() - all[other].middle()).to_angle();
                        [1.0, -1.0].into_iter().for_each(|side| try_at(angle, side, 2));
                    }
                }
            } else {
                for side in [1.0, -1.0] {
                    let first = DVec2::new(p.contacts[0].x * side, p.contacts[0].y);
                    for (_, h) in holes.within(c, first.length() + OFF).filter(|(_, h)| pin(h.size) && (h.middle().distance(c) - first.length()).abs() < OFF) {
                        try_at((h.middle() - c).to_angle() - first.to_angle(), side, 0);
                    }
                }
            }
        }
        found.extend(best);
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.at.x.total_cmp(&b.1.at.x)).then(a.1.at.y.total_cmp(&b.1.at.y)));
    let mut out: Vec<Found> = vec![];
    let mut taken: HashMap<(i32, i32), Vec<DVec2>> = HashMap::new();
    for (_, f) in found {
        // Two switches cannot be closer than this.
        let c = ((f.at.x / 13.0).floor() as i32, (f.at.y / 13.0).floor() as i32);
        let near = (-1..=1).flat_map(|x| (-1..=1).map(move |y| (c.0 + x, c.1 + y))).filter_map(|c| taken.get(&c)).flatten();
        if near.into_iter().all(|p| p.distance(f.at) > 13.0) {
            taken.entry(c).or_default().push(f.at);
            out.push(f);
        }
    }
    out
}

/// The holes of a stabilizer around a switch: how long the key is, how far the
/// stabilizer reaches, which way it runs, and the holes themselves.
fn stabilized(holes: &Holes, at: DVec2, turn: f64) -> Option<(f64, f64, f64, [usize; 4])> {
    for units in [2.0, 3.0, 4.0, 4.5, 5.5, 6.0, 6.25, 6.5, 7.0, 8.0] {
        let half = stabilizer(units)?;
        for quarter in 0..4 {
            let along = turn + 90.0 * quarter as f64;
            let way = DVec2::from_angle(along.to_radians());
            let hole = |x: f64, y: f64, a: f64, b: f64| holes.at(at + way.rotate(DVec2::new(x, y)), 0.25, |s| s >= a && s <= b);
            let four = || Some([hole(half, 7.0, 2.9, 3.3)?, hole(-half, 7.0, 2.9, 3.3)?, hole(half, -8.24, 3.8, 4.2)?, hole(-half, -8.24, 3.8, 4.2)?]);
            if let Some(four) = four() {
                return Some((units, half, along, four));
            }
        }
    }
    None
}

/// Which holes belong to a switch.
fn covered(holes: &Holes, switches: &[BoardSwitch], used: &mut [bool]) {
    for s in switches {
        holes.within(s.at, BODY).filter(|(_, h)| h.middle().distance(s.at) < BODY).for_each(|(i, _)| used[i] = true);
    }
}

/// The same hole can be in two files, or be drawn in the outline as well.
fn single(mut all: Vec<Drill>) -> Vec<Drill> {
    let cell = |p: DVec2| ((p.x * 10.0).floor() as i64, (p.y * 10.0).floor() as i64);
    let mut seen: HashMap<(i64, i64), Vec<(DVec2, DVec2)>> = HashMap::new();
    all.sort_by(|a, b| b.size.total_cmp(&a.size));
    all.retain(|h| {
        let c = cell(h.a);
        let mut near = (-1..=1).flat_map(|x| (-1..=1).map(move |y| (c.0 + x, c.1 + y))).filter_map(|c| seen.get(&c)).flatten();
        if near.any(|p| p.0.distance(h.a) < 0.05 && p.1.distance(h.b) < 0.05) {
            return false;
        }
        seen.entry(c).or_default().push((h.a, h.b));
        true
    });
    all
}

fn hole(h: &Drill, kind: HoleKind) -> Hole {
    Hole { at: h.middle(), size: h.size, kind }
}
fn for_screw(h: &Drill) -> bool {
    // Some are a little longer than wide.
    h.a.distance(h.b) <= h.size && h.size >= SCREW[0] - 0.01 && h.size <= SCREW[1] + 0.01
}

// ---- Gerber files ----

pub fn from_gerbers(files: Vec<(String, String)>) -> Result<Board, String> {
    let fab = gerber::read(files)?;
    let mut outline = fab.outline;
    let mut all = take_rounds(&mut outline);
    all.extend(fab.holes);
    let all = single(all);
    let holes = Holes::new(&all);
    let mut used = vec![false; all.len()];
    let mut found = recognise(&all);
    // From the back to the front, and from left to right.
    found.sort_by(|a, b| ((b.at.y / 6.0).round().total_cmp(&(a.at.y / 6.0).round())).then(a.at.x.total_cmp(&b.at.x)));
    let some = found.iter().any(|f| f.sure);
    let mut switches = vec![];
    for (i, f) in found.into_iter().enumerate() {
        let bar = stabilized(&holes, f.at, f.turn).filter(|_| f.kind == SwitchKind::Mx);
        let (units, along) = bar.as_ref().map_or((1.0, f.turn), |b| (b.0, b.2));
        bar.iter().flat_map(|b| b.3).for_each(|i| used[i] = true);
        let (turn, size) = upright(along, DVec2::new(units, 1.0));
        switches.push(BoardSwitch {
            name: format!("S{}", i + 1),
            at: f.at,
            turn,
            raw_turn: f.turn,
            size,
            kind: f.kind,
            hotswap: f.hotswap,
            on: f.sure || !some,
            stabilizer: bar.as_ref().map(|b| b.1),
            bar: bar.map(|b| b.2.rem_euclid(360.0)),
        });
    }
    guess_long(&mut switches);
    guess_wide(&mut switches);
    covered(&holes, &switches, &mut used);
    let parts = modules(&all);
    let left = all.iter().zip(&used).filter(|(_, used)| !**used).map(|(h, _)| h);
    let holes = left
        .filter_map(|h| match h.plated {
            // Copper in a hole this small is for a pin.
            plated if for_screw(h) && (plated != Some(true) || h.size > 2.15) => Some(hole(h, HoleKind::Mount)),
            Some(false) => Some(hole(h, HoleKind::Other)),
            _ => None,
        })
        .collect();
    Ok(Board { name: fab.name, outline, thickness: fab.thickness.unwrap_or(1.6), holes, switches, parts, low: None, sure: false })
}

/// The label of a controller that only its pins show.
pub(crate) const BY_PINS: &str = "found by its pins";

/// Controllers by their two rows of pins, 2.54 mm from one to the next. Drill
/// files do not say what they are, or at which end the plug is.
fn modules(all: &[Drill]) -> Vec<BoardPart> {
    const STEP: f64 = 2.54;
    let pins: Vec<DVec2> = all.iter().filter(|h| h.plated != Some(false) && h.round() && (0.7..1.35).contains(&h.size)).map(|h| h.a).collect();
    let cell = |p: DVec2| (p.x.floor() as i64, p.y.floor() as i64);
    let mut grid: HashMap<(i64, i64), Vec<DVec2>> = HashMap::new();
    pins.iter().for_each(|p| grid.entry(cell(*p)).or_default().push(*p));
    let at = |p: DVec2| {
        let c = cell(p);
        let near = (-1..=1).flat_map(|x| (-1..=1).map(move |y| (c.0 + x, c.1 + y))).filter_map(|c| grid.get(&c)).flatten();
        near.copied().find(|q| q.distance(p) < 0.06)
    };
    let mut out: Vec<BoardPart> = vec![];
    for (way, turn) in [(DVec2::Y, 0.0), (DVec2::X, 90.0)] {
        // Where each row starts, and how many steps it has.
        let mut rows: Vec<(DVec2, usize)> = vec![];
        for p in pins.iter().filter(|p| at(**p - way * STEP).is_none()) {
            let (mut last, mut steps) = (*p, 0);
            while let Some(next) = at(last + way * STEP).filter(|_| steps < 40) {
                (last, steps) = (next, steps + 1);
            }
            if steps >= 6 {
                rows.push((*p, steps));
            }
        }
        for (i, (a, steps)) in rows.iter().enumerate().take(200) {
            let other = rows[i + 1..].iter().find(|(b, n)| n == steps && (*b - *a).dot(way).abs() < 0.1 && (10.0..27.0).contains(&(*b - *a).perp_dot(way).abs()));
            let Some((b, _)) = other else { continue };
            let long = *steps as f64 * STEP;
            let middle = a.midpoint(*b) + way * long / 2.0;
            // The module is a little larger than its pins, and longer than wide.
            let size = DVec2::new(a.distance(*b) + 2.6, long + 5.0);
            if out.iter().all(|o| o.at.distance(middle) > 10.0) {
                out.push(BoardPart { name: format!("U{}", out.len() + 1), what: PartKind::Controller, label: BY_PINS.into(), at: middle, size, turn, back: false, high: 4.5, plug: None });
            }
        }
    }
    out
}

/// Without stabilizers only the empty space around it shows that a key is long:
/// it sits beside two rows or columns, in the middle between them. With such a
/// pair on both sides it is rather a single key between shifted columns.
fn guess_long(switches: &mut [BoardSwitch]) {
    let plain: Vec<bool> = switches.iter().map(|s| s.size == DVec2::ONE && s.turn == 0.0).collect();
    let spots: Vec<(DVec2, DVec2)> = switches.iter().map(|s| (s.at / PITCH, s.size)).collect();
    // Far more than a keyboard has. This compares each with each.
    if spots.len() > 1000 {
        return;
    }
    for i in (0..spots.len()).filter(|i| plain[*i]) {
        let to = |j: &(DVec2, DVec2)| j.0 - spots[i].0;
        for size in [DVec2::new(1.0, 2.0), DVec2::new(2.0, 1.0)] {
            // Seen with the key standing up.
            let seen = |d: DVec2| if size.y > 1.0 { d } else { DVec2::new(d.y, d.x) };
            let beside = |x: f64, y: f64| spots.iter().any(|s| (seen(to(s)) - DVec2::new(x, y)).abs().max_element() < 0.03);
            let [left, right] = [-1.0, 1.0].map(|x| beside(x, 0.5) && beside(x, -0.5));
            let free = spots.iter().enumerate().all(|(j, s)| {
                let reach = (size + s.1) / 2.0 - 0.05;
                j == i || to(s).abs().cmpge(reach).any()
            });
            if left != right && free {
                switches[i].size = size;
                switches[i].stabilizer = stabilizer(2.0);
            }
        }
    }
}

/// Most widths have no holes of their own, but in a row without gaps the
/// distance to a key of known width tells them. Two keys 1U apart are both 1U.
fn guess_wide(switches: &mut [BoardSwitch]) {
    let spots: Vec<DVec2> = switches.iter().map(|s| s.at / PITCH).collect();
    if spots.len() > 1000 {
        return;
    }
    let flat: Vec<bool> = switches.iter().map(|s| s.on && s.turn == 0.0 && s.size.y == 1.0).collect();
    let apart = |i: usize, j: usize, x: f64, y: f64| ((spots[i] - spots[j]).abs() - DVec2::new(x, y)).abs().max_element() < 0.03;
    let next = |i: usize, side: f64| {
        let row = (0..spots.len()).filter(|j| flat[*j] && (spots[*j].y - spots[i].y).abs() < 0.03 && (spots[*j].x - spots[i].x) * side > 0.03);
        row.min_by(|a, b| spots[*a].distance(spots[i]).total_cmp(&spots[*b].distance(spots[i])))
    };
    // Holes for a stabilizer are the same from 2U to 2.75U.
    let mut known: Vec<bool> = (0..spots.len()).map(|i| flat[i] && (switches[i].size.x > 2.75 || (switches[i].size.x == 1.0 && (0..spots.len()).any(|j| apart(i, j, 1.0, 0.0))))).collect();
    let mut again = true;
    while std::mem::take(&mut again) {
        for i in 0..spots.len() {
            if known[i] || !flat[i] {
                continue;
            }
            let wide = |side: f64| next(i, side).filter(|j| known[*j]).map(|j| 2.0 * (spots[j].x - spots[i].x).abs() - switches[j].size.x);
            let sides = [wide(-1.0), wide(1.0)];
            let Some(w) = sides.iter().flatten().next().copied() else { continue };
            let size = DVec2::new((w * 4.0).round() / 4.0, 1.0);
            let [low, high] = if switches[i].size.x == 1.0 { [1.0, 1.75] } else { [2.0, 2.75] };
            // Beside a gap the sides do not agree, and keys above each other are as wide as each other.
            let same = sides.iter().flatten().all(|s| (*s - size.x).abs() < 0.06) && size.x >= low && size.x <= high;
            let free = (0..spots.len()).all(|j| j == i || (spots[j] - spots[i]).abs().cmpge((size + switches[j].size) / 2.0 - 0.06).any());
            if same && free && !(low == 1.0 && size.x > 1.0 && (0..spots.len()).any(|j| apart(i, j, 0.0, 1.0))) {
                switches[i].size = size;
                (known[i], again) = (true, true);
            }
        }
    }
}

// ---- KiCad boards ----

/// A word, or a list in brackets.
enum Node<'a> {
    Word(Cow<'a, str>),
    List(Vec<Node<'a>>),
}

impl Node<'_> {
    fn list(&self) -> &[Node<'_>] {
        if let Self::List(l) = self { l } else { &[] }
    }
    fn word(&self) -> &str {
        if let Self::Word(w) = self { w } else { "" }
    }
    fn head(&self) -> &str {
        self.word_at(0)
    }
    fn word_at(&self, i: usize) -> &str {
        self.list().get(i).map_or("", |n| n.word())
    }
    fn all<'b>(&'b self, name: &'b str) -> impl Iterator<Item = &'b Node<'b>> {
        self.list().iter().filter(move |n| n.head() == name)
    }
    fn get<'b>(&'b self, name: &'b str) -> Option<&'b Node<'b>> {
        self.all(name).next()
    }
    fn numbers(&self) -> Vec<f64> {
        self.list().iter().filter_map(|n| n.word().parse().ok()).filter(|v: &f64| v.abs() < FAR).collect()
    }
    /// A size or place that cannot be on a board.
    fn wild(&self) -> Option<&str> {
        const PLACES: [&str; 11] = ["at", "start", "mid", "end", "center", "xy", "size", "drill", "offset", "radius", "angle"];
        let wild = |n: &&Node| n.word().parse::<f64>().is_ok_and(|v| !v.is_finite() || v.abs() >= FAR);
        let own = self.list().iter().find(|n| wild(n) && PLACES.contains(&self.head()));
        own.map(|n| n.word()).or_else(|| self.list().iter().find_map(|n| n.wild()))
    }
    fn number(&self, name: &str) -> Option<f64> {
        self.get(name)?.numbers().first().copied()
    }
    /// A place, with y turned to the back.
    fn spot(&self) -> Option<DVec2> {
        if let [x, y, ..] = self.numbers()[..] { Some(DVec2::new(x, -y)) } else { None }
    }
    fn place(&self, name: &str) -> Option<DVec2> {
        self.get(name)?.spot()
    }
    fn on(&self, layer: &str) -> bool {
        self.all("layer").chain(self.all("layers")).any(|l| l.list()[1..].iter().any(|n| n.word().ends_with(layer)))
    }
}

/// The parts of a file that say something about its outline and footprints.
/// Copper areas can be far larger than all of these.
fn wanted(head: &str) -> bool {
    matches!(head, "general" | "setup" | "title_block" | "footprint" | "module") || head.starts_with("gr_")
}

/// Hands over each wanted list one level below the top, with its text.
fn lists<'a>(text: &'a str, mut with: impl FnMut(Node<'a>, &'a str) -> Result<(), String>) -> Result<(), String> {
    let bytes = text.as_bytes();
    let mut open: Vec<(usize, Vec<Node>)> = vec![];
    let mut i = 0;
    let (mut skip, mut count) = (false, 0);
    while i < bytes.len() {
        let from = i;
        match bytes[i] {
            b'(' => {
                if open.len() > 200 {
                    return Err("This KiCad file is damaged.".into());
                }
                if open.len() == 1 {
                    let head = &bytes[i + 1..bytes.len().min(i + 20)];
                    let head = head.split(|c| !c.is_ascii_alphanumeric() && *c != b'_').next().unwrap_or_default();
                    skip = !wanted(std::str::from_utf8(head).unwrap_or_default());
                    count = 0;
                }
                open.push((i, vec![]));
            }
            b')' => match open.pop() {
                Some((from, l)) if open.len() == 1 => {
                    if !skip {
                        with(Node::List(l), &text[from..=i])?
                    }
                }
                Some((_, l)) if !open.is_empty() => {
                    if !skip {
                        open.last_mut().unwrap().1.push(Node::List(l));
                        count += 1;
                    }
                }
                _ => return Ok(()),
            },
            b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
                let word = text.get(from + 1..i).ok_or("This KiCad file is cut off. Save it again in KiCad.")?;
                let word = if word.contains('\\') { word.replace("\\\"", "\"").replace("\\\\", "\\").into() } else { word.into() };
                if open.len() > 1 && !skip {
                    open.last_mut().unwrap().1.push(Node::Word(word));
                    count += 1;
                }
            }
            c if c.is_ascii_whitespace() => {}
            _ => {
                while i + 1 < bytes.len() && !matches!(bytes[i + 1], b'(' | b')' | b'"') && !bytes[i + 1].is_ascii_whitespace() {
                    i += 1;
                }
                if open.len() > 1 && !skip {
                    open.last_mut().unwrap().1.push(Node::Word(text[from..=i].into()));
                    count += 1;
                }
            }
        }
        if count > MOST * 2 {
            return Err("This board is too large.".into());
        }
        i += 1;
    }
    Err("This KiCad file is cut off. Save it again in KiCad.".into())
}

/// The arc through three points.
fn arc3(a: DVec2, m: DVec2, b: DVec2) -> Vec<DVec2> {
    let (u, v) = (m - a, b - a);
    let k = 2.0 * u.perp_dot(v);
    if k.abs() < 1e-9 {
        return vec![a, m, b];
    }
    let c = a + DVec2::new(v.y * u.length_squared() - u.y * v.length_squared(), u.x * v.length_squared() - v.x * u.length_squared()) / k;
    if !c.is_finite() || c.distance(a) > FAR {
        return vec![a, m, b];
    }
    arc(c, a, b, sweep(c, a, b, k > 0.0))
}

/// Points along a drawn line. Closed shapes end where they start.
fn drawn(n: &Node) -> Option<Vec<DVec2>> {
    let (start, end) = (n.place("start"), n.place("end"));
    match n.head().split_once('_')?.1 {
        "line" => Some(vec![start?, end?]),
        "arc" => match (n.place("mid"), n.number("angle")) {
            (Some(m), _) => Some(arc3(start?, m, end?)),
            // Older files give the center first, then the start and the angle.
            (_, Some(angle)) => {
                let (c, a) = (start?, end?);
                let turn = -angle.clamp(-360.0, 360.0).to_radians();
                Some(arc(c, a, if angle.abs() >= 360.0 { a } else { c + DVec2::from_angle(turn).rotate(a - c) }, turn))
            }
            _ => None,
        },
        "rect" => {
            let (a, b) = (start?, end?);
            let r = n.number("radius").unwrap_or(0.0).min((b - a).abs().min_element() / 2.0);
            if r > 1e-3 {
                let (low, high) = (a.min(b) + r, a.max(b) - r);
                let ways = [DVec2::X, DVec2::Y, DVec2::NEG_X, DVec2::NEG_Y, DVec2::X];
                let middles = [high, DVec2::new(low.x, high.y), low, DVec2::new(high.x, low.y)];
                let corner = |i: usize| arc(middles[i], middles[i] + ways[i] * r, middles[i] + ways[i + 1] * r, TAU / 4.0);
                return Some((0..4).flat_map(corner).chain([high + DVec2::X * r]).collect());
            }
            Some(vec![a, DVec2::new(b.x, a.y), b, DVec2::new(a.x, b.y), a])
        }
        "circle" => Some(arc(n.place("center")?, end?, end?, TAU)),
        "poly" => {
            let mut out = vec![];
            for p in n.get("pts")?.list() {
                match p.head() {
                    "xy" => out.push(p.spot()?),
                    "arc" => out.extend(arc3(p.place("start")?, p.place("mid")?, p.place("end")?)),
                    _ => {}
                }
            }
            out.extend(out.first().copied());
            Some(out)
        }
        "curve" | "bezier" => {
            let p: Vec<DVec2> = n.get("pts")?.all("xy").filter_map(Node::spot).collect();
            let &[a, b, c, d] = &p[..] else { return None };
            let bend = (a - b * 2.0 + c).length().max((b - c * 2.0 + d).length());
            let steps = (bend * 6.0 / 8.0 / 0.005).sqrt().ceil().clamp(2.0, 2000.0) as usize;
            let at = |t: f64| {
                let u = 1.0 - t;
                a * (u * u * u) + b * (3.0 * u * u * t) + c * (3.0 * u * t * t) + d * (t * t * t)
            };
            Some((0..=steps).map(|i| at(i as f64 / steps as f64)).collect())
        }
        _ => None,
    }
}

struct Pad {
    name: String,
    /// In the footprint before it is turned.
    at: DVec2,
    size: DVec2,
}

struct Footprint {
    /// With and without its library.
    label: String,
    name: String,
    reference: String,
    at: DVec2,
    turn: f64,
    back: bool,
    pads: Vec<Pad>,
    /// On the board.
    holes: Vec<Drill>,
    /// Corners of the space it needs, and of its drawing.
    space: Vec<DVec2>,
    lines: Vec<DVec2>,
}

impl Footprint {
    /// Adds what it has of the outline to `edges`, and stops at too many `points`.
    fn new(n: &Node, edges: &mut Vec<Vec<DVec2>>, points: &mut usize) -> Option<Self> {
        let label = n.word_at(1).to_string();
        let at = n.place("at")?;
        let turn = n.get("at")?.numbers().get(2).copied().unwrap_or(0.0);
        let way = DVec2::from_angle(turn.to_radians());
        let property = n.all("property").find(|p| p.word_at(1) == "Reference").or_else(|| n.all("fp_text").find(|t| t.word_at(1) == "reference"));
        let mut f = Self {
            name: label.rsplit(':').next().unwrap_or_default().to_string(),
            label,
            reference: property.map_or(String::new(), |p| p.word_at(2).into()),
            at,
            turn: turn.rem_euclid(360.0),
            back: n.on("B.Cu"),
            pads: vec![],
            holes: vec![],
            space: vec![],
            lines: vec![],
        };
        for p in n.all("pad") {
            let Some(spot) = p.place("at") else { continue };
            // The angle of a pad already has the one of its footprint in it.
            let own = p.get("at").and_then(|a| a.numbers().get(2).copied()).unwrap_or(0.0);
            let size = p.get("size").map(|s| s.numbers()).unwrap_or_default();
            let size = DVec2::new(size.first().copied().unwrap_or(0.0), size.get(1).copied().unwrap_or(0.0)).abs();
            let across = ((own - turn).to_radians().sin()).abs() > 0.7;
            f.pads.push(Pad { name: p.word_at(1).into(), at: spot, size: if across { DVec2::new(size.y, size.x) } else { size } });
            let kind = p.word_at(2);
            if let Some(d) = p.get("drill").filter(|_| matches!(kind, "thru_hole" | "np_thru_hole")) {
                let d = d.numbers();
                let (x, y) = (d.first().copied().unwrap_or(0.0), d.get(1).or(d.first()).copied().unwrap_or(0.0));
                if x > 0.0 && y > 0.0 {
                    let (c, along) = (at + way.rotate(spot), DVec2::from_angle(own.to_radians()));
                    let half = if x > y { along * (x - y) / 2.0 } else { along.perp() * (y - x) / 2.0 };
                    f.holes.push(Drill { a: c - half, b: c + half, size: x.min(y), plated: Some(kind == "thru_hole") });
                }
            }
        }
        for g in n.list().iter().filter(|g| g.head().starts_with("fp_")) {
            let Some(shape) = drawn(g) else { continue };
            if g.on("Edge.Cuts") {
                *points += shape.len();
                if *points > MOST {
                    break;
                }
                edges.push(shape.iter().map(|p| at + way.rotate(*p)).collect());
            }
            if g.on(".CrtYd") || g.on(".Courtyard") {
                f.space.extend(bounds(&shape).into_iter().flatten());
            } else if [".Fab", ".SilkS", ".Silkscreen", "Dwgs.User"].iter().any(|l| g.on(l)) {
                f.lines.extend(bounds(&shape).into_iter().flatten());
            }
        }
        Some(f)
    }

    fn global(&self, p: DVec2) -> DVec2 {
        self.at + DVec2::from_angle(self.turn.to_radians()).rotate(p)
    }

    fn pad_box(&self) -> Option<[DVec2; 2]> {
        bounds(&self.pads.iter().flat_map(|p| [p.at - p.size / 2.0, p.at + p.size / 2.0]).collect::<Vec<_>>())
    }

    /// Only letters and digits, in small letters.
    fn plain(&self) -> String {
        self.name.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase()
    }
    fn words(&self) -> Vec<String> {
        self.name.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).map(String::from).collect()
    }

    /// Modules can also have mounting holes in their name, but they have more pins.
    fn has_pins(&self) -> bool {
        let mut pins: Vec<&str> = self.pads.iter().map(|p| p.name.as_str()).filter(|n| !n.is_empty()).collect();
        pins.sort();
        pins.dedup();
        pins.len() > 2
    }

    fn for_screw(&self) -> bool {
        let plain = self.plain();
        let reference = self.reference.trim_end_matches(|c: char| c.is_ascii_digit());
        plain.contains("mountinghole") || plain.contains("screwhole") || (["H", "MH"].contains(&reference) && self.holes.iter().any(for_screw) && self.pads.len() < 12)
    }
}

/// The switch of a footprint by its name.
fn named(f: &Footprint, text: &str) -> Option<layouts::Switch> {
    // The makers of switches also make other things.
    const OTHER: [&str; 13] = ["encoder", "rotary", "ec11", "ec12", "push", "potentiometer", "joystick", "slide", "skr", "skq", "skh", "skp", "sks"];
    let words = f.words();
    if OTHER.iter().any(|o| words.iter().any(|w| w.starts_with(o))) {
        return None;
    }
    // Those of Matias are Alps switches.
    let matias = || words.iter().any(|w| w.starts_with("matias")).then(|| text.replacen(&f.label, &f.label.to_lowercase().replace("matias", "alps"), 1));
    layouts::switch(text).or_else(|| layouts::switch(&matias()?))
}

/// The switch of a footprint, whether its name says so, and whether it is on
/// the back.
fn switch_of(f: &Footprint, text: &str) -> Option<(BoardSwitch, bool, bool)> {
    let named = named(f, text);
    let holes = recognise(&f.holes).into_iter().next();
    if named.is_none() && !holes.as_ref().is_some_and(|h| h.sure) {
        return None;
    }
    let plain = f.plain();
    let has = |w: &[&str]| w.iter().any(|w| plain.contains(w));
    let kind = holes.as_ref().map(|h| h.kind).unwrap_or(match () {
        _ if has(&["choc", "pg1350", "pg1353", "pg1232"]) => SwitchKind::Choc,
        _ if has(&["alps", "matias"]) => SwitchKind::Alps,
        _ => SwitchKind::Mx,
    });
    let at = holes.as_ref().map(|h| h.at).or_else(|| {
        // Its stem goes into the largest hole.
        let large = f.holes.iter().filter(|h| h.round() && (3.3..5.4).contains(&h.size));
        large.min_by(|a, b| a.a.distance(f.at).total_cmp(&b.a.distance(f.at))).map(|h| h.a)
    });
    let at = at.unwrap_or_else(|| {
        // Some count from the first pin instead of the middle.
        let pin = f.pads.iter().any(|p| p.name == "1" && p.at.length() < 0.01);
        let middle = bounds(&f.lines).filter(|_| pin && kind == SwitchKind::Alps).map(|[a, b]| (a + b) / 2.0);
        f.global(middle.unwrap_or(DVec2::ZERO))
    });
    // Footprints are drawn with their pins at any side, and are mirrored on the back.
    let raw_turn = holes.as_ref().filter(|h| h.sure).map_or(f.turn, |h| {
        let same = f.turn + ((h.turn - f.turn) / 90.0).round() * 90.0;
        if (h.turn - same).abs() < 0.5 { same.rem_euclid(360.0) } else { h.turn }
    });
    let sure = named.is_some();
    let s = named.unwrap_or_else(|| {
        let (turn, size) = upright(f.turn, DVec2::ONE);
        layouts::Switch { name: f.reference.clone(), at, turn, size }
    });
    let hotswap = holes.as_ref().is_some_and(|h| h.hotswap) || has(&["hotswap", "socket"]);
    let stabilizer = stabilizer(s.size.max_element());
    // Sockets can be on the back without the switch, which its holes show.
    let behind = f.back && holes.as_ref().is_some_and(|h| h.sure && h.behind);
    Some((BoardSwitch { name: s.name, at, turn: s.turn, raw_turn, size: s.size, kind, hotswap, on: true, stabilizer, bar: None }, sure, behind))
}

/// What a footprint is and how high it stands, by its name, and whether it
/// is so low that only something on the board itself touches it.
fn part_kind(f: &Footprint) -> Option<(PartKind, f64, bool)> {
    let (plain, words) = (f.plain(), f.words());
    let has = |w: &[&str]| w.iter().any(|w| plain.contains(w));
    let word = |w: &[&str]| w.iter().any(|w| words.iter().any(|v| v == w));
    let through = f.holes.iter().filter(|h| h.plated == Some(true)).count();
    let told = f.name.split('H').skip(1).find_map(|t| {
        let n: String = t.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        t[n.len()..].starts_with("mm").then(|| n.parse::<f64>().ok())?.filter(|h| (0.3..60.0).contains(h))
    });
    let high = |usual: f64| told.unwrap_or(usual);
    let small = ["picoblade", "picolock", "picoezmate", "picoclasp", "picospox"];
    const MODULES: [&str; 32] = [
        "rp2040zero", "promicro", "elitec", "nicenano", "xiao", "kb2040", "teensy", "supermini", "helios", "bluepill", "itsybitsy", "seapicro", "elitepi", "rp2040pro", "qtpy",
        "rp2040stamp", "arduinonano", "feather", "maplemini", "wemosd1", "d1mini",
        "blackpill", "esp32s3zero", "esp32c3zero", "esp32c6zero", "esp32s3devkit", "esp32c3devkit", "nrfmicro", "liatris", "frood", "puchic", "bitcpro",
    ];
    if has(&MODULES) || (has(&["pico"]) && !has(&small)) || (f.label.to_lowercase().split(':').next().is_some_and(|l| l.contains("mcu")) && f.pads.len() >= 14 && through >= 14) {
        // The module lies flat on the board: 1 mm, and its plug.
        return Some((PartKind::Controller, 4.5, false));
    }
    if f.pads.is_empty() || has(&["testpoint", "fiducial", "jumper", "mousebite", "nettie", "logo", "tooling"]) || word(&["stab", "stabilizer"]) {
        return None;
    }
    if has(&["usb", "typec31", "typec"]) || word(&["hro"]) {
        let usual = if has(&["micro"]) { 2.9 } else if has(&["mini"]) { 4.0 } else if has(&["usba"]) { 7.0 } else { 3.3 };
        return Some((PartKind::Usb, high(usual), false));
    }
    if has(&["battery", "jstph", "cr2032", "18650", "lipo"]) || word(&["bat", "batt"]) {
        return Some((PartKind::Battery, high(6.0), false));
    }
    if has(&["slide", "spdt", "dpdt", "dp3t", "msk12", "ss12", "mss12", "toggle", "powerswitch"]) {
        return Some((PartKind::Switch, high(3.5), false));
    }
    if has(&["reset", "button", "tactile", "swpush", "spst", "skqg", "skrk", "evqp"]) || word(&["tact", "rst"]) || f.reference.to_uppercase().starts_with("RESET") {
        return Some((PartKind::Button, high(if through > 0 { 5.0 } else { 2.5 }), false));
    }
    // Low parts are in the way of nothing else.
    let first = words.iter().find(|w| !w.is_empty()).map_or("", |w| w.as_str());
    let sort = |names: &[&str], letters: &[&str]| names.contains(&first) || letters.contains(&first) || letters.contains(&f.reference.trim_end_matches(|c: char| c.is_ascii_digit()));
    if sort(&["diode"], &["d"]) && !has(&["led"]) {
        let usual = if has(&["do41"]) {
            2.7
        } else if has(&["do201"]) {
            5.3
        } else if has(&["dsma", "dsmb", "dsmc"]) {
            2.4
        } else if through > 0 {
            2.0
        } else {
            return Some((PartKind::Other, high(1.2), true));
        };
        return Some((PartKind::Other, high(usual), false));
    }
    if sort(&["resistor", "capacitor", "inductor", "fuse", "led"], &["r", "c", "cp", "l", "f", "led"]) {
        let usual = if has(&["radial"]) { 11.0 } else if has(&["ledd"]) { 6.0 } else if has(&["disc"]) { 5.0 } else if through > 0 { 2.5 } else { 1.0 };
        return Some((PartKind::Other, high(usual), high(usual) <= 2.0));
    }
    let usual = if has(&["pinheader", "pinsocket"]) { 8.5 } else if has(&["encoder"]) { 7.0 } else if through > 0 { 5.0 } else { 2.0 };
    Some((PartKind::Other, high(usual), false))
}

/// The part of a footprint, and whether it is a low one.
fn part_of(f: &Footprint) -> Option<(BoardPart, bool)> {
    let (what, high, low) = part_kind(f)?;
    let pads = f.pad_box();
    let [a, b] = bounds(&f.space).or_else(|| bounds(&f.lines)).or(pads)?;
    let middle = (a + b) / 2.0;
    let plain = f.plain();
    let has = |w: &[&str]| w.iter().any(|w| plain.contains(w));
    let plug = match what {
        // This one has none.
        PartKind::Controller if has(&["rp2040stamp"]) => None,
        // Nearly all count their pins from the end with the plug.
        PartKind::Controller => {
            let pin = |n: &str| f.pads.iter().find(|p| p.name == n).map(|p| p.at);
            let other_end = has(&["arduinonano", "wemosd1", "d1mini", "devkit"]);
            pin("1").zip(pin("2")).map(|(a, b)| if other_end { b - a } else { a - b })
        }
        // Its cable comes from above.
        PartKind::Usb if has(&["vertical"]) => None,
        // The contacts are at the end of a plug, away from its mouth.
        PartKind::Usb => {
            let shell = |n: &str| n.is_empty() || n.starts_with(['S', 's']) || n == "MP" || n == "0";
            let contacts: Vec<DVec2> = f.pads.iter().filter(|p| !shell(&p.name)).map(|p| p.at).collect();
            let way = (!contacts.is_empty()).then(|| middle - contacts.iter().sum::<DVec2>() / contacts.len() as f64);
            // With contacts on both sides it also stands upright.
            way.filter(|w| w.abs().max_element() > 0.3)
        }
        _ => None,
    };
    let plug = plug.filter(|w| w.length() > 1e-3).map(|w| {
        let way = if w.x.abs() > w.y.abs() { DVec2::X * w.x.signum() } else { DVec2::Y * w.y.signum() };
        // The box of a module may be uneven, but its pins are not.
        let base = pads.filter(|_| what == PartKind::Controller).map_or(middle, |[a, b]| (a + b) / 2.0);
        let at = base * way.perp().abs() + (middle + (b - a) / 2.0 * way) * way.abs();
        let turned = (DVec2::from_angle(f.turn.to_radians()).rotate(way) * 1e9).round() / 1e9;
        Plug { at: f.global(at), way: turned }
    });
    Some((BoardPart { name: f.reference.clone(), what, label: f.label.clone(), at: f.global(middle), size: b - a, turn: f.turn, back: f.back, high, plug }, low))
}

pub fn from_kicad(text: &str) -> Result<Board, String> {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if !text.starts_with("(kicad_pcb") {
        let other = text.starts_with("(kicad_sch") || text.starts_with("EESchema");
        return Err(if other { "This is the schematic. Choose the board, which ends in .kicad_pcb." } else { "This is not a KiCad board." }.into());
    }
    let mut out = Board { name: "Board".into(), sure: true, ..Default::default() };
    let (mut edges, mut points) = (vec![], 0);
    let mut footprints: Vec<Footprint> = vec![];
    let (mut kept, mut behind) = (0, 0);
    let mut layers = 0.0;
    lists(text, |n, own| {
        if let Some(w) = n.wild() {
            return Err(format!("This KiCad file is damaged. \"{w}\" is no size or place on a board."));
        }
        match n.head() {
            "general" => out.thickness = n.number("thickness").unwrap_or(0.0),
            "setup" => layers = n.get("stackup").map_or(0.0, |s| s.all("layer").filter_map(|l| l.number("thickness")).sum()),
            "title_block" => {
                if let Some(t) = n.get("title").filter(|t| !t.word_at(1).trim().is_empty()) {
                    out.name = t.word_at(1).trim().into();
                }
            }
            "footprint" | "module" => {
                let Some(f) = Footprint::new(&n, &mut edges, &mut points) else { return Ok(()) };
                kept += f.pads.len() + f.lines.len() + f.space.len();
                if let Some((s, named, back)) = switch_of(&f, own) {
                    out.sure &= named;
                    // Two footprints in one place are for two kinds of the same switch.
                    if out.switches.len() < 5000 && out.switches.iter().all(|o| o.at.distance(s.at) > 2.0) {
                        out.switches.push(s);
                        behind += back as usize;
                    }
                    footprints.push(Footprint { pads: vec![], ..f });
                } else {
                    footprints.push(f);
                }
            }
            head if head.starts_with("gr_") && n.on("Edge.Cuts") => {
                if let Some(e) = drawn(&n) {
                    points += e.len();
                    edges.push(e);
                }
            }
            _ => {}
        }
        if points + kept > MOST { Err("This board is too large.".into()) } else { Ok(()) }
    })?;
    if !(0.1..20.0).contains(&out.thickness) {
        out.thickness = if (0.1..20.0).contains(&layers) { (layers * 1000.0).round() / 1000.0 } else { 1.6 };
    }
    out.outline = chain(edges, true)?;
    let rounds = take_rounds(&mut out.outline);

    // Every hole, and the footprint it is in.
    let mut all = vec![];
    let mut owner = vec![];
    for (i, f) in footprints.iter().enumerate() {
        all.extend(f.holes.iter().cloned());
        owner.resize(all.len(), Some(i));
    }
    all.extend(rounds);
    owner.resize(all.len(), None);
    let holes = Holes::new(&all);
    let mut used = vec![false; all.len()];
    for s in out.switches.iter_mut().filter(|s| s.kind == SwitchKind::Mx) {
        if let Some(bar) = stabilized(&holes, s.at, s.raw_turn) {
            (s.stabilizer, s.bar) = (Some(bar.1), Some(bar.2.rem_euclid(360.0)));
            // Not every name says how long a key is, but such a key has at least 2U.
            if s.size.max_element() < 2.0 {
                (s.turn, s.size) = upright(bar.2, DVec2::new(bar.0, 1.0));
            }
            bar.3.iter().for_each(|i| used[*i] = true);
        }
    }
    covered(&holes, &out.switches, &mut used);

    let (mut kinds, mut small) = (vec![], vec![]);
    for f in &footprints {
        let words = f.words();
        let bar = words.iter().any(|w| w == "stab" || w.starts_with("stabilizer"));
        let (screw, part) = (f.for_screw(), if f.pads.is_empty() { None } else { part_of(f) });
        // A hole and nothing else is a hole for a screw.
        let alone = f.pads.len() == 1 && f.holes.len() == 1;
        kinds.push(if bar { None } else if screw || alone { Some(HoleKind::Mount) } else { Some(HoleKind::Other) });
        if (!screw || f.has_pins()) && !alone && !bar {
            match part {
                Some((p, true)) => small.push(p),
                Some((p, false)) => out.parts.push(p),
                None => {}
            }
        }
    }
    for (i, h) in all.iter().enumerate().filter(|(i, _)| !used[*i]) {
        let Some(kind) = owner[i].map_or(Some(HoleKind::Mount), |o| kinds[o]) else { continue };
        match kind {
            // Small ones around a screw hole only join the copper of both sides.
            HoleKind::Mount if for_screw(h) => out.holes.push(hole(h, kind)),
            _ if h.plated == Some(false) => out.holes.push(hole(h, HoleKind::Other)),
            _ => {}
        }
    }
    // A screw hole can also be drawn in the outline.
    let mut holes: Vec<Hole> = vec![];
    for h in out.holes {
        if holes.len() < 5000 && holes.iter().all(|o| o.at.distance(h.at) > 0.05) {
            holes.push(h);
        }
    }
    out.holes = holes;
    if out.outline.is_empty() && out.switches.is_empty() && out.holes.is_empty() && out.parts.is_empty() {
        return Err("This board is empty. Draw it in KiCad first, or choose another file.".into());
    }
    out.low = Some(small);
    // Everything here is seen from the side with the caps.
    if behind * 2 > out.switches.len() {
        out.mirror();
        out.parts.iter_mut().chain(out.low.iter_mut().flatten()).for_each(|p| p.back = !p.back);
        for s in &mut out.switches {
            (s.raw_turn, s.bar) = (s.raw_turn.rem_euclid(360.0), s.bar.map(|b| b.rem_euclid(360.0)));
        }
    }
    Ok(out)
}
