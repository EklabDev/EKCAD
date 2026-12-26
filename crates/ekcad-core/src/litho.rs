//! Lithophanes: pictures that show when light comes through them.
//!
//! Everything is made flat first: `u` runs across the picture as it is seen, `v`
//! up, and `d` is the thickness from the smooth side. Bending, standing up and
//! the foot come afterwards.
//!
//! Lying down, a printer lays thin layers of color, and more of them are darker.
//! Standing up, the same would be walls thinner than a nozzle can draw. There each
//! color is one printed line thick, and a spot is darker the more of its layers
//! have the color.

use crate::color::{Filament, complete, rgba};
use crate::geom::Part;
use crate::mesh::{SculptMesh, TriMesh};
use crate::object::{Given, Maker, Preset, Setting, Value};
use crate::planar::{Loops, section};
use crate::shape::{FONTS, outlines};
use glam::{DVec2, DVec3, Vec3};
use image::{DynamicImage, ImageDecoder, Rgb32FImage, imageops};
use manifold3d::{CrossSection, Manifold, MeshGL};
use rayon::prelude::*;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex};

pub const PICTURE: &str = "lithophane";
pub const CARD: &str = "lithoCard";

type Rgb = [f64; 3];
const LUMA: Rgb = [0.2126, 0.7152, 0.0722];

// ---- Light ----

fn linear(v: f64) -> f64 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}
fn shown(v: f64) -> u8 {
    let v = v.clamp(0.0, 1.0);
    ((if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }) * 255.0).round() as u8
}
fn luma(c: Rgb) -> f64 {
    (0..3).map(|k| c[k] * LUMA[k]).sum()
}

/// After how many millimetres half of the light is left, if nobody measured it.
/// It is about the part of the light that a filament stops the most.
pub fn usual_half(color: [u8; 3]) -> f64 {
    let [r, g, b] = color.map(|v| linear(v as f64 / 255.0));
    if r.min(g).min(b) > 0.4 {
        0.7
    } else if r < g.min(b) * 0.5 {
        // Blue and cyan stop red more than others stop anything.
        0.053
    } else {
        0.087
    }
}

/// The same for a filament, measured or not.
pub fn half_of(f: &Filament) -> f64 {
    f.light.filter(|h| h.is_finite() && *h > 0.0).unwrap_or(usual_half(f.color))
}
/// Pale filaments are measured by themselves, others on white.
pub fn is_white(color: [u8; 3]) -> bool {
    usual_half(color) > 0.5
}

/// How much of the red, green and blue light a filament stops for each
/// millimetre. Its color tells how the three compare, one number how much it is.
/// Compared with photos of 0.1 to 0.5 mm of cyan, magenta and yellow PLA.
fn stops(f: &Filament) -> Rgb {
    let c = f.color.map(|v| linear(v as f64 / 255.0));
    // Pale filaments mostly scatter light, whatever its color is.
    let scatter = 3.0 * c.iter().copied().fold(1.0, f64::min);
    let own = c.map(|v| scatter - v.clamp(0.003, 0.97).ln());
    let most = own.iter().copied().fold(0.0, f64::max);
    let half = half_of(f);
    own.map(|v| std::f64::consts::LN_2 / half * v / most)
}

/// Light and color as eyes compare them.
fn seen(c: Rgb) -> Rgb {
    let [r, g, b] = c;
    let l = (0.412_221_47 * r + 0.536_332_54 * g + 0.051_445_99 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_55 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_84 * g + 0.629_978_7 * b).cbrt();
    [0.210_454_26 * l + 0.793_617_78 * m - 0.004_072_05 * s, 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s, 0.025_904_04 * l + 0.782_771_77 * m - 0.808_675_77 * s]
}

/// The filaments and layers of a color picture.
struct Mix {
    white: Rgb,
    /// What is left of the light with 0, 1, 2 and so on of each color in place of white.
    pass: Vec<Vec<Rgb>>,
    /// How much white there can be on top of the thinnest.
    extra: f64,
}

/// How much there is of each color.
type Counts = [u8; 4];
/// Steps of each color in the table below.
const TONES: usize = 25;

impl Mix {
    fn through(&self, n: &Counts, white: f64) -> Rgb {
        std::array::from_fn(|k| (-white * self.white[k]).exp() * self.pass.iter().zip(n).map(|(p, n)| p[*n as usize][k]).product::<f64>())
    }
    /// How much white on top gives this brightness.
    fn relief(&self, n: &Counts, target: Rgb) -> f64 {
        let k = luma(self.white);
        ((luma(self.through(n, 0.0)) / luma(target).max(1e-5)).ln() / k).clamp(0.0, self.extra)
    }
    fn all(&self) -> Vec<Counts> {
        let mut out = vec![[0; 4]];
        for i in 0..self.pass.len() {
            out = out.into_iter().flat_map(|c| (0..self.pass[i].len() as u8).map(move |n| { let mut c = c; c[i] = n; c })).collect();
        }
        out
    }
    /// The best layers for every color there is, in even steps.
    fn table(&self) -> Arc<Vec<Counts>> {
        static LAST: Mutex<Vec<(u64, Arc<Vec<Counts>>)>> = Mutex::new(vec![]);
        let mut h = DefaultHasher::new();
        self.white.iter().chain(self.pass.iter().flatten().flatten()).chain([&self.extra]).for_each(|v| v.to_bits().hash(&mut h));
        self.pass.iter().for_each(|p| p.len().hash(&mut h));
        let key = h.finish();
        if let Some(t) = LAST.lock().unwrap().iter().find(|t| t.0 == key) {
            return t.1.clone();
        }
        let all: Vec<(Counts, Rgb)> = self.all().into_iter().map(|n| (n, self.through(&n, 0.0))).collect();
        let k = luma(self.white);
        let made: Vec<Counts> = (0..TONES.pow(3)).into_par_iter().map(|i| {
            let target = [i / TONES / TONES, i / TONES % TONES, i % TONES].map(|v| linear(v as f64 / (TONES - 1) as f64));
            let (goal, bright) = (seen(target), luma(target).max(1e-5));
            let miss = |(n, c): &(Counts, Rgb)| {
                let white = ((luma(*c) / bright).ln() / k).clamp(0.0, self.extra);
                let got = seen(std::array::from_fn(|k| c[k] * (-white * self.white[k]).exp()));
                // Among equals, the one with the fewest layers.
                (0..3).map(|k| (got[k] - goal[k]).powi(2)).sum::<f64>() + 2e-5 * n.iter().map(|n| *n as f64).sum::<f64>()
            };
            all.iter().map(|c| (miss(c), c.0)).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap().1
        }).collect();
        let made = Arc::new(made);
        let mut last = LAST.lock().unwrap();
        last.truncate(3);
        last.insert(0, (key, made.clone()));
        made
    }
}

// ---- The picture ----

/// Larger pictures are made smaller when they are read.
const LARGEST: u32 = 2400;

/// Reads a PNG or JPG the right way up. The last ones are remembered.
fn read(bytes: &[u8]) -> Result<Arc<DynamicImage>, String> {
    static LAST: Mutex<Vec<(u64, Arc<DynamicImage>)>> = Mutex::new(vec![]);
    let key = crate::design::stamp(bytes);
    if let Some(p) = LAST.lock().unwrap().iter().find(|p| p.0 == key) {
        return Ok(p.1.clone());
    }
    let bad = |e: &dyn std::fmt::Display| format!("The picture could not be read: {e}");
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| bad(&e))?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(1 << 30);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|e| bad(&e))?;
    // Phones store which way up a photo was taken.
    let way = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut p = DynamicImage::from_decoder(decoder).map_err(|e| bad(&e))?;
    if p.width().max(p.height()) > LARGEST {
        p = p.resize(LARGEST, LARGEST, imageops::FilterType::Triangle);
    }
    p.apply_orientation(way);
    // What is see-through becomes white.
    let mut p = p.to_rgba8();
    p.pixels_mut().for_each(|p| {
        let a = p.0[3] as u32;
        (0..3).for_each(|k| p.0[k] = ((p.0[k] as u32 * a + 255 * (255 - a) + 127) / 255) as u8);
        p.0[3] = 255;
    });
    let p = Arc::new(DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(p).to_rgb8()));
    let mut last = LAST.lock().unwrap();
    last.truncate(2);
    last.insert(0, (key, p.clone()));
    Ok(p)
}

fn turned(g: &Given) -> Result<Arc<DynamicImage>, String> {
    let p = read(g.picture("picture")?)?;
    Ok(match g.text("turn") {
        "90" => Arc::new(p.rotate90()),
        "180" => Arc::new(p.rotate180()),
        "270" => Arc::new(p.rotate270()),
        _ => p,
    })
}

/// The whole picture for cropping, no larger than this, as a PNG.
pub fn source(g: &Given, most: u32) -> Result<(u32, u32, Vec<u8>), String> {
    let p = turned(g)?;
    let small = if p.width().max(p.height()) > most { p.resize(most, most, imageops::FilterType::Triangle) } else { (*p).clone() };
    Ok((small.width(), small.height(), png(&small)?))
}
fn png(p: &DynamicImage) -> Result<Vec<u8>, String> {
    let mut out = std::io::Cursor::new(vec![]);
    p.write_to(&mut out, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

/// Left, top, width and height of what is kept, in dots.
fn kept(g: &Given, w: u32, h: u32) -> Result<[u32; 4], String> {
    let [l, r, t, b] = ["left", "right", "top", "bottom"].map(|k| g.number(k) / 100.0);
    if l + r > 0.95 || t + b > 0.95 {
        return Err("Nothing is left of the picture. Crop less of it.".into());
    }
    let at = |from: f64, to: f64, size: u32| {
        let first = (from * size as f64).round() as u32;
        (first.min(size - 1), (((1.0 - to) * size as f64).round() as u32).clamp(first.min(size - 1) + 1, size))
    };
    let ((x0, x1), (y0, y1)) = (at(l, r, w), at(t, b, h));
    Ok([x0, y0, x1 - x0, y1 - y0])
}

/// The light that should come through, for `nx` by `ny` points from the lower
/// left. Brightness is on a scale where 1 is all of it.
fn wanted(g: &Given, p: &DynamicImage, crop: [u32; 4], [nx, ny]: [usize; 2], pitch: f64, mirrored: bool) -> Vec<Rgb> {
    let [x, y, w, h] = crop;
    let mut p: Rgb32FImage = imageops::resize(&p.crop_imm(x, y, w, h).to_rgb32f(), nx as u32, ny as u32, imageops::FilterType::Triangle);
    let blur = g.number("smooth") / pitch / 2.0;
    if blur > 0.2 {
        p = imageops::blur(&p, blur as f32);
    }
    let [light, contrast, strength] = ["brightness", "contrast", "strength"].map(|k| g.number(k) / 100.0);
    let steep = if contrast > 0.0 { 1.0 + 2.0 * contrast } else { 1.0 + contrast };
    let color = g.text("kind") == "color";
    let invert = g.on("invert");
    let dots: Vec<[f32; 3]> = p.pixels().map(|p| p.0).collect();
    (0..nx * ny).into_par_iter().map(|i| {
        let (x, y) = (i % nx, ny - 1 - i / nx);
        let mut c = dots[y * nx + if mirrored { nx - 1 - x } else { x }].map(|v| v as f64);
        if invert {
            // In color only the lightness turns round. A red stays a red.
            let sum = c.iter().copied().fold(1.0, f64::min) + c.iter().copied().fold(0.0, f64::max);
            c = c.map(|v| if color { v + 1.0 - sum } else { 1.0 - v });
        }
        let grey = luma(c);
        let c = c.map(|v| (grey + (v - grey) * (1.0 + strength) - 0.5) * steep + 0.5 + light / 2.0).map(|v| linear(v.clamp(0.0, 1.0)));
        if color { c } else { [luma(c); 3] }
    }).collect()
}

// ---- Layers ----

/// Squares of one color. Those of different colors are not above each other, so
/// that bodies never meet only along a line.
struct Cells {
    /// Where the columns and rows begin and end.
    x: Vec<f64>,
    y: Vec<f64>,
    layers: Vec<u8>,
}

/// Lines this far apart, without narrow strips at the ends.
fn lines(size: f64, step: f64, shift: f64) -> Vec<f64> {
    let mut out = vec![0.0];
    out.extend((1..).map(|i| (i as f64 - shift) * step).take_while(|p| *p < size - 0.45 * step).filter(|p| *p > 0.45 * step));
    out.push(size);
    out
}
fn find(lines: &[f64], p: f64) -> usize {
    lines.partition_point(|l| *l <= p).clamp(1, lines.len() - 1) - 1
}

impl Cells {
    fn new([w, h]: [f64; 2], step: [f64; 2], shift: [f64; 2]) -> Self {
        let (x, y) = (lines(w, step[0], shift[0]), lines(h, step[1], shift[1]));
        let count = (x.len() - 1) * (y.len() - 1);
        Self { x, y, layers: vec![0; count] }
    }
    fn wide(&self) -> usize {
        self.x.len() - 1
    }
    fn high(&self) -> usize {
        self.y.len() - 1
    }
    fn at(&self, u: f64, v: f64) -> u8 {
        self.layers[find(&self.y, v) * self.wide() + find(&self.x, u)]
    }
    /// Takes away single squares, and corners where only two squares touch.
    fn clean(&mut self) {
        let (w, h) = (self.wide(), self.high());
        let old = self.layers.clone();
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let near = [(x > 0).then(|| old[i - 1]), (x + 1 < w).then(|| old[i + 1]), (y > 0).then(|| old[i - w]), (y + 1 < h).then(|| old[i + w])];
                let (low, high) = near.into_iter().flatten().fold((u8::MAX, 0), |(l, h), n| (l.min(n), h.max(n)));
                if low <= high {
                    self.layers[i] = old[i].clamp(low, high);
                }
            }
        }
        self.part_corners();
    }
    /// Fills up where only the corners of two squares touch.
    fn part_corners(&mut self) {
        let (w, h) = (self.wide(), self.high());
        let mut again = true;
        while std::mem::take(&mut again) {
            for y in 1..h {
                for x in 1..w {
                    let [a, b, c, d] = [(y - 1) * w + x - 1, (y - 1) * w + x, y * w + x - 1, y * w + x];
                    for (p, q, r, s) in [(a, d, b, c), (b, c, a, d)] {
                        let low = self.layers[p].min(self.layers[q]);
                        if low > self.layers[r].max(self.layers[s]) {
                            self.layers[r] = low;
                            again = true;
                        }
                    }
                }
            }
        }
    }
    /// The squares with at least this many layers.
    fn area(&self, least: u8) -> CrossSection {
        // Left, right and lower line of each, and the upper one so far.
        let mut runs: Vec<[usize; 4]> = vec![];
        let mut open: HashMap<(usize, usize), usize> = HashMap::new();
        for y in 0..self.high() {
            let mut next = HashMap::new();
            let row = &self.layers[y * self.wide()..][..self.wide()];
            let mut x = 0;
            while x < row.len() {
                let end = x + row[x..].iter().take_while(|n| **n >= least).count();
                if end > x {
                    let i = open.get(&(x, end)).copied().unwrap_or_else(|| {
                        runs.push([x, end, y, y]);
                        runs.len() - 1
                    });
                    runs[i][3] = y + 1;
                    next.insert((x, end), i);
                }
                x = end.max(x + 1);
            }
            open = next;
        }
        let boxes: Loops = runs.iter().map(|[l, r, b, t]| {
            let (a, b) = (DVec2::new(self.x[*l], self.y[*b]), DVec2::new(self.x[*r], self.y[*t]));
            vec![a, DVec2::new(b.x, a.y), b, DVec2::new(a.x, b.y)]
        }).collect();
        section(&boxes)
    }
    /// The same squares cut into printed layers, of which as many are filled as
    /// each square asks for. `whole` is the level that fills all of them.
    fn in_layers(&self, layer: f64, whole: u8) -> Self {
        let mut y = vec![0.0];
        let mut from = vec![];
        for (row, s) in self.y.windows(2).enumerate() {
            let n = ((s[1] - s[0]) / layer).round().max(1.0) as usize;
            for i in 1..=n {
                // The ends of the picture do not have to be whole layers.
                y.push(if i == n { s[1] } else if row == 0 { s[1] - (n - i) as f64 * layer } else { s[0] + i as f64 * layer });
                from.push((row, i, n));
            }
        }
        let layers = from.iter().flat_map(|(row, i, n)| {
            let cells = &self.layers[row * self.wide()..][..self.wide()];
            cells.iter().map(move |l| u8::from(*i <= (*l as usize * n + whole as usize / 2) / whole as usize))
        }).collect();
        let mut out = Self { x: self.x.clone(), y, layers };
        out.part_corners();
        out
    }
}

// ---- The whole plan ----

#[derive(Clone, Copy, PartialEq)]
enum Bend {
    None,
    Round,
    Ball,
    Wave,
}

/// Where the flat picture goes in space.
struct Way {
    bend: Bend,
    /// The relief is on the outside of the curve.
    out: bool,
    radius: f64,
    wave: [f64; 2],
    lying: bool,
    /// Seen from the smooth side, so it is turned round.
    back: bool,
    size: [f64; 2],
    lift: f64,
}

impl Way {
    fn point(&self, p: DVec3) -> DVec3 {
        let [u, v, d] = [p.x - self.size[0] / 2.0, p.y, p.z];
        if self.lying {
            return DVec3::new(u, v - self.size[1] / 2.0, d);
        }
        let r = self.radius;
        let far = if self.out { r + d } else { r - d };
        let mut p = match self.bend {
            Bend::None => DVec3::new(u, -d, v),
            Bend::Round => {
                let (s, c) = (u / r).sin_cos();
                DVec3::new(far * s, if self.out { r - far * c } else { far * c - r }, v)
            }
            Bend::Ball => {
                let (s, c) = (u / r).sin_cos();
                let (up, level) = ((v - self.size[1] / 2.0) / r).sin_cos();
                DVec3::new(far * level * s, if self.out { r - far * level * c } else { far * level * c - r }, far * up)
            }
            Bend::Wave => {
                let [deep, k] = self.wave;
                let slope = deep * k * (u * k).cos();
                let along = DVec2::new(1.0, slope).normalize();
                // Square to the wave, toward whoever looks.
                DVec3::new(u + along.y * d, deep * (u * k).sin() - along.x * d, v)
            }
        };
        if self.back {
            p = DVec3::new(-p.x, -p.y, p.z);
        }
        p + DVec3::Z * self.lift
    }
    /// How far apart the folds are, so that they miss the curve by 0.01 mm.
    fn step(&self) -> Option<f64> {
        match self.bend {
            Bend::None => None,
            Bend::Wave => Some((0.08 / (self.wave[0] * self.wave[1] * self.wave[1]).max(1e-6)).sqrt().clamp(0.5, 4.0)),
            _ => Some((0.08 * self.radius).sqrt().clamp(0.5, 4.0)),
        }
    }
}

struct Plan {
    /// Of the picture alone, and where it begins.
    size: [f64; 2],
    frame: f64,
    frame_deep: f64,
    whole: [f64; 2],
    /// Points across and up, their distance, and the thickness at each.
    count: [usize; 2],
    pitch: [f64; 2],
    thick: Vec<f32>,
    /// What comes through at each.
    light: Vec<Rgb>,
    /// How thick it can get.
    most: f64,
    /// The squares of each color, where they begin, and how thick one level is.
    cells: Vec<(Cells, f64, f64)>,
    way: Way,
    notes: Vec<String>,
}

/// Every piece has its place, also while it is not needed. So a stand that was
/// moved is still the stand when the picture gets colors.
const PIECES: [&str; 7] = ["Picture", "Cyan", "Magenta", "Yellow", "Black", "Frame", "Stand"];
const COLORS: [&str; 4] = ["cyan", "magenta", "yellow", "black"];
/// More points than this only make it slow.
const POINTS: f64 = 700_000.0;

fn plan(g: &Given, most_points: f64) -> Result<Plan, String> {
    let picture = turned(g)?;
    let crop = kept(g, picture.width(), picture.height())?;
    let mut notes = vec![];
    let color = g.text("kind") == "color";
    let [width, frame, frame_deep] = ["width", "frame", "frameDeep"].map(|k| g.number(k));
    let w = width - 2.0 * frame;
    if w < 10.0 {
        return Err("The frame leaves no room for the picture. Make it narrower.".into());
    }
    let h = w * crop[3] as f64 / crop[2] as f64;
    if !(5.0..=600.0).contains(&h) {
        return Err(format!("The picture would be {h:.0} mm high. Crop it, or change the width."));
    }
    let whole = [width, h + 2.0 * frame];

    // The points.
    let fine = g.number("fine");
    let pitch = fine.max((w * h / most_points).sqrt());
    if pitch > fine * 1.001 && most_points == POINTS {
        notes.push(format!("At this size there is one point every {pitch:.2} mm."));
    }
    let count = [w, h].map(|s| (s / pitch).round().max(2.0) as usize + 1);
    let pitch = [w / (count[0] - 1) as f64, h / (count[1] - 1) as f64];
    let back = g.text("seen") == "smooth";
    let want = wanted(g, &picture, crop, count, pitch[0], back);

    let white = stops(&g.filament("white"));
    let foot = g.text("stand") == "foot";
    let lying = g.text("shape") == "flat" && g.text("pose") == "lying" && !foot;
    let layer = g.number("layer");
    let mut lift = if foot { g.number("footHigh") } else { 0.0 };
    // Nothing that stands can be thinner than a line.
    let line = g.number("line");
    let [under, cover] = ["under", "cover"].map(|k| if lying { g.number(k) } else { g.number(k).max(line) });
    let mut cells = vec![];
    let most;
    let (thick, light): (Vec<f32>, Vec<Rgb>) = if color {
        let names = &COLORS[..if g.on("withBlack") { 4 } else { 3 }];
        let slots: Vec<u8> = names.iter().map(|k| g.color(k)).chain([g.color("white")]).collect();
        if (0..slots.len()).any(|i| slots[..i].contains(&slots[i])) {
            return Err("Two of the colors use the same filament. Choose another one under Filaments.".into());
        }
        let own = names.iter().map(|k| stops(&g.filament(k)));
        // Printed layers in one spot of color.
        let spot = (g.number("dot") / layer).round().max(1.0);
        let levels = if lying { g.number("layers") } else { spot.min(8.0) };
        let deep = if lying { levels * layer } else { line };
        let pass = own.map(|o| (0..=levels as usize).map(|n| std::array::from_fn(|k| {
            let share = n as f64 / levels;
            if lying { ((white[k] - o[k]) * share * deep).exp() } else { 1.0 - share + share * ((white[k] - o[k]) * deep).exp() }
        })).collect()).collect();
        let mix = Mix { white, pass, extra: g.number("relief") - cover };
        if mix.extra < 0.0 {
            return Err(if lying { "The thickest white on top must be more than the thinnest.".into() } else { format!("The thickest white on top must be more than the thinnest. Standing, that is at least one printed line, so {cover} mm here.") });
        }
        // What cannot get darker is lifted evenly, so that shadows keep their detail.
        let floor = mix.all().iter().map(|n| luma(mix.through(n, mix.extra))).fold(1.0, f64::min);
        let want: Vec<Rgb> = want.into_iter().map(|c| c.map(|v| floor + (1.0 - floor) * v)).collect();
        let table = mix.table();
        let base = under + deep * names.len() as f64 + cover;
        most = base + mix.extra;
        let squares = (0..names.len()).into_par_iter().map(|i| {
            let shift = i as f64 / 4.0;
            let mut c = if lying {
                Cells::new([w, h], [g.number("dot"); 2], [shift; 2])
            } else {
                // Whole printed layers, counted from the bed.
                let up = (frame + lift).rem_euclid(layer) + (shift * spot).floor() * layer;
                Cells::new([w, h], [g.number("dot").max(1.6 * line), spot * layer], [shift, up / (spot * layer)])
            };
            let mut sums = vec![([0.0; 3], 0.0); c.layers.len()];
            let columns: Vec<usize> = (0..count[0]).map(|x| find(&c.x, x as f64 * pitch[0])).collect();
            for y in 0..count[1] {
                let row = find(&c.y, y as f64 * pitch[1]) * c.wide();
                for (x, column) in columns.iter().enumerate() {
                    let s = &mut sums[row + column];
                    (0..3).for_each(|k| s.0[k] += want[y * count[0] + x][k]);
                    s.1 += 1.0;
                }
            }
            for y in 0..c.high() {
                for x in 0..c.wide() {
                    let at = y * c.wide() + x;
                    let (sum, n) = sums[at];
                    let mean = if n > 0.0 {
                        sum.map(|v| v / n)
                    } else {
                        // Points further apart than the squares.
                        let [px, py] = [((c.x[x] + c.x[x + 1]) / 2.0 / pitch[0]).round() as usize, ((c.y[y] + c.y[y + 1]) / 2.0 / pitch[1]).round() as usize];
                        want[py.min(count[1] - 1) * count[0] + px.min(count[0] - 1)]
                    };
                    let [r, g, b] = mean.map(|v| (shown(v) as usize * (TONES - 1) + 127) / 255);
                    c.layers[at] = table[(r * TONES + g) * TONES + b][i];
                }
            }
            c.clean();
            c
        }).collect::<Vec<_>>();
        let whole = levels as u8;
        let made = want.par_iter().enumerate().map(|(i, target)| {
            let (u, v) = ((i % count[0]) as f64 * pitch[0], (i / count[0]) as f64 * pitch[1]);
            let mut n = [0; 4];
            squares.iter().zip(&mut n).for_each(|(c, n)| *n = c.at(u, v));
            let relief = mix.relief(&n, *target);
            ((base + relief) as f32, mix.through(&n, relief))
        }).unzip();
        cells = squares.into_iter().enumerate().map(|(i, c)| {
            let low = under + i as f64 * deep;
            if lying {
                return (c, low, layer);
            }
            // A hair apart, so that colors behind each other never change on one
            // line. A printer looks at the middle of a layer.
            let mut c = c.in_layers(layer, whole);
            let last = c.y.len() - 1;
            c.y[1..last].iter_mut().for_each(|y| *y += i as f64 * 0.008);
            (c, low, line)
        }).collect();
        made
    } else {
        let [thin, thickest] = ["thin", "thick"].map(|k| g.number(k));
        if thickest < thin + 0.2 {
            return Err("The thickest point must be at least 0.2 mm more than the thinnest.".into());
        }
        most = thickest;
        let k = luma(white);
        let floor = (-k * (thickest - thin)).exp();
        want.par_iter().map(|c| {
            let extra = -(floor + (1.0 - floor) * c[0]).ln() / k;
            ((thin + extra) as f32, std::array::from_fn(|i| (-white[i] * extra).exp()))
        }).unzip()
    };

    // Where it goes.
    let bend = match g.text("shape") {
        "round" => Bend::Round,
        "ball" => Bend::Ball,
        "wave" => Bend::Wave,
        _ => Bend::None,
    };
    if bend == Bend::None && g.text("pose") == "lying" && foot {
        notes.push("It stands up, because of its foot. With a separate stand it can lie on the bed.".into());
    }
    let hidden = g.number("slotDeep") - frame;
    if g.text("stand") == "slot" && hidden > 0.05 {
        notes.push(format!("The stand hides the lowest {} mm of the picture. A wider frame or a less deep slot prevents that.", (hidden * 10.0).round() / 10.0));
    }
    let out = (g.text("bulge") == "toward") != back;
    let deep = if frame > 0.0 { most.max(frame_deep) } else { most };
    let angle = g.number("bend").to_radians();
    let radius = if matches!(bend, Bend::Round | Bend::Ball) { whole[0] / angle } else { 0.0 };
    let waves = g.number("waves") * std::f64::consts::TAU / whole[0];
    let wave = [g.number("waveDeep") / 2.0, waves];
    match bend {
        Bend::Round | Bend::Ball if radius < deep + 3.0 => return Err("It is bent too much for its thickness. Bend it less, or make it wider.".into()),
        Bend::Ball if angle.max(whole[1] / radius) > 2.63 => return Err("A double curve can go around 150° at most, across and up. Bend it less.".into()),
        Bend::Wave if wave[0] * waves * waves * (deep + 0.5) > 0.9 => return Err("The waves are too tight for its thickness. Take fewer or flatter ones.".into()),
        Bend::Ball => {
            let half = (whole[1] / 2.0 / radius).sin();
            lift += half * if out { radius + deep } else { radius };
            if !foot {
                notes.push("The lower edge of a double curve is slanted. Give it a foot, so that it holds on the bed.".into());
            }
            if whole[1] / 2.0 / radius > 0.8 {
                notes.push("The top or the bottom leans over more than 45°, so it needs support.".into());
            }
        }
        _ => {}
    }
    if color {
        let hint = format!("Slice it with {layer} mm layers, filled completely (100 % infill).");
        // A nozzle cannot print a very thick first layer, so more follow it.
        let mut first = under;
        while first > 0.3 + 1e-6 && first - layer > 0.1 - 1e-6 {
            first -= layer;
        }
        let first = (first * 1000.0).round() / 1000.0;
        notes.insert(0, if lying { format!("{hint} The first layer is {first} mm.") } else { format!("A color picture that stands changes filament on nearly every layer, which is slow and wastes a lot. Lying flat it needs only a few changes. {hint} Set the wall generator to Arachne, or the lines of color get too thick.") });
    } else {
        notes.insert(0, "Slice it filled completely (100 % infill).".into());
    }
    let way = Way { bend, out, radius, wave, lying, back: back && !lying, size: whole, lift };
    Ok(Plan { size: [w, h], frame, frame_deep, whole, count, pitch, thick, light, most, cells, way, notes })
}

// ---- What it looks like ----

/// The picture with light behind it.
pub struct Look {
    pub count: [usize; 2],
    /// Red, green and blue of every point, from the upper left as it is seen.
    pub dots: Vec<[u8; 3]>,
    /// Where they are in space, from the lower left as it is made: first in front
    /// of the relief, then behind the smooth side.
    pub surface: Vec<Vec3>,
    pub colors: Vec<[u8; 3]>,
    /// In millimetres, with the frame.
    pub size: [f64; 2],
}

pub fn look(g: &Given, points: usize) -> Result<Look, String> {
    let p = plan(g, points as f64)?;
    let [nx, ny] = p.count;
    let colors: Vec<[u8; 3]> = p.light.iter().map(|c| c.map(shown)).collect();
    let mirrored = g.text("seen") == "smooth";
    let dots = (0..nx * ny).map(|i| colors[(ny - 1 - i / nx) * nx + if mirrored { nx - 1 - i % nx } else { i % nx }]).collect();
    let at = |i: usize, d: f64| p.way.point(DVec3::new(p.frame + (i % nx) as f64 * p.pitch[0], p.frame + (i / nx) as f64 * p.pitch[1], d)).as_vec3();
    let surface = [p.most + 0.05, -0.05].into_iter().flat_map(|d| (0..nx * ny).map(move |i| (i, d))).map(|(i, d)| at(i, d)).collect();
    Ok(Look { count: p.count, dots, surface, colors, size: p.whole })
}

impl Look {
    pub fn png(&self) -> Result<Vec<u8>, String> {
        let p = image::RgbImage::from_raw(self.count[0] as u32, self.count[1] as u32, self.dots.concat()).ok_or("The picture is empty.")?;
        png(&DynamicImage::ImageRgb8(p))
    }
}

// ---- Bodies ----

fn body(positions: &[f32], tris: &[[u32; 3]]) -> Result<Manifold, String> {
    let gl = MeshGL::new(positions, 3, tris.as_flattened()).map_err(|e| e.to_string())?;
    Manifold::from_meshgl(&gl).map_err(|e| format!("One of the shapes is not closed: {e}"))
}
fn mesh_of(m: &Manifold, color: u8) -> Result<TriMesh, String> {
    m.status().map_err(|e| format!("These shapes could not be combined: {e}"))?;
    let out = m.to_meshgl();
    let mut positions: Vec<Vec3> = out.vert_properties().chunks_exact(out.num_prop()).map(|v| Vec3::new(v[0], v[1], v[2])).collect();
    for (from, to) in out.merge_from_vert().into_iter().zip(out.merge_to_vert()) {
        positions[from as usize] = positions[to as usize];
    }
    let tris = out.tri_verts().chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect();
    Ok(TriMesh::new(positions, tris, rgba(color)))
}
/// Cuts triangles into strips where they cross these lines.
fn fold(mesh: &mut TriMesh, axis: usize, lines: &[f64]) {
    const NEAR: f32 = 1e-4;
    let lines: Vec<f32> = lines.iter().map(|l| *l as f32).collect();
    let mut made: HashMap<(u32, u32, usize), u32> = HashMap::new();
    let old = std::mem::take(&mut mesh.tris);
    let mut done = Vec::with_capacity(old.len() * 2);
    for t in old {
        let at = |i: u32| mesh.positions[i as usize][axis];
        let mut s = t;
        s.sort_by(|a, b| at(*a).total_cmp(&at(*b)));
        let [low, mid, high] = s;
        let (from, middle, to) = (at(low), at(mid), at(high));
        let crossed = lines.partition_point(|l| *l <= from + NEAR)..lines.partition_point(|l| *l < to - NEAR);
        if crossed.is_empty() {
            done.push(t);
            continue;
        }
        // From the whole edge, so that both of its triangles get the same corner.
        let mut cut = |a: u32, b: u32, k: usize| {
            let (a, b) = (a.min(b), a.max(b));
            *made.entry((a, b, k)).or_insert_with(|| {
                let (p, q) = (mesh.positions[a as usize], mesh.positions[b as usize]);
                let mut n = p.lerp(q, (lines[k] - p[axis]) / (q[axis] - p[axis]));
                n[axis] = lines[k];
                mesh.positions.push(n);
                mesh.positions.len() as u32 - 1
            })
        };
        // The long side goes from the lowest to the highest corner.
        let turned = (0..3).any(|i| t[i] == low && t[(i + 1) % 3] == mid);
        let (mut long, mut short, mut before) = (low, low, true);
        for k in crossed.clone().map(Some).chain([None]) {
            let (l, s) = match k {
                None => (high, high),
                Some(k) if (middle - lines[k]).abs() <= NEAR => (cut(low, high, k), mid),
                Some(k) if lines[k] < middle => (cut(low, high, k), cut(low, mid, k)),
                Some(k) => (cut(low, high, k), cut(mid, high, k)),
            };
            // The corner in the middle lies in one of the strips.
            let has = before && short != mid && s != mid && k.is_none_or(|k| lines[k] > middle);
            before &= !has && s != mid;
            let mut round = Vec::with_capacity(5);
            for c in [has.then_some(mid), Some(short), Some(long), Some(l), Some(s)].into_iter().flatten() {
                if !round.contains(&c) {
                    round.push(c);
                }
            }
            done.extend(round.windows(2).skip(1).map(|w| if turned { [round[0], w[1], w[0]] } else { [round[0], w[0], w[1]] }));
            (long, short) = (l, s);
        }
    }
    mesh.tris = done;
}
fn block(low: DVec3, high: DVec3) -> Manifold {
    let s = high - low;
    Manifold::cube(s.x, s.y, s.z, false).translate(low.x, low.y, low.z)
}
fn raised(area: &CrossSection, low: f64, high: f64) -> Manifold {
    area.extrude(high - low).translate(0.0, 0.0, low)
}
/// A place for a body that this picture does not need.
fn nothing() -> Part {
    Part::sculpt(Arc::new(SculptMesh::new(TriMesh::default())))
}

impl Plan {
    /// The relief, with a rim that reaches into the frame.
    fn relief(&self) -> Result<Manifold, String> {
        let rim = if self.frame > 0.0 { (self.frame / 2.0).min(0.4) } else { 0.0 };
        let more = usize::from(rim > 0.0);
        let [nx, ny] = self.count.map(|n| n + 2 * more);
        let place = |i: usize, n: usize, pitch: f64, size: f64| if more == 0 {
            if i == n - 1 { size } else { i as f64 * pitch }
        } else if i == 0 { -rim } else if i == n - 1 { size + rim } else if i == n - 2 { size } else { (i - 1) as f64 * pitch };
        let low = self.frame_deep - 0.05;
        let top = (0..nx * ny).into_par_iter().flat_map_iter(|i| {
            let (x, y) = (i % nx, i / nx);
            let inner = |i: usize, n: usize| i.saturating_sub(more).min(n - 1);
            let mut z = self.thick[inner(y, self.count[1]) * self.count[0] + inner(x, self.count[0])] as f64;
            if more > 0 && (x == 0 || y == 0 || x == nx - 1 || y == ny - 1) {
                z = z.min(low);
            }
            [place(x, nx, self.pitch[0], self.size[0]) + self.frame, place(y, ny, self.pitch[1], self.size[1]) + self.frame, z].map(|v| v as f32)
        });
        let mut positions: Vec<f32> = top.collect();
        let mut tris: Vec<[u32; 3]> = Vec::with_capacity(nx * ny * 4);
        let id = |x: usize, y: usize| (y * nx + x) as u32;
        let z = |i: u32| positions[i as usize * 3 + 2];
        for y in 0..ny - 1 {
            for x in 0..nx - 1 {
                let [a, b, c, d] = [id(x, y), id(x + 1, y), id(x + 1, y + 1), id(x, y + 1)];
                // Along the smaller step, which follows lines in the picture better.
                if (z(a) - z(c)).abs() < (z(b) - z(d)).abs() { tris.extend([[a, b, c], [a, c, d]]) } else { tris.extend([[a, b, d], [b, c, d]]) }
            }
        }
        // The smooth side only needs the points of its edge, unless it is bent.
        let edge: Vec<(usize, usize)> = (0..nx - 1).map(|x| (x, 0)).chain((0..ny - 1).map(|y| (nx - 1, y))).chain((1..nx).rev().map(|x| (x, ny - 1))).chain((1..ny).rev().map(|y| (0, y))).collect();
        let first = (positions.len() / 3) as u32;
        let flat: Vec<DVec2> = edge.iter().map(|(x, y)| {
            let i = id(*x, *y) as usize * 3;
            DVec2::new(positions[i] as f64, positions[i + 1] as f64)
        }).collect();
        positions.extend(flat.iter().flat_map(|p| [p.x as f32, p.y as f32, 0.0]));
        let n = edge.len() as u32;
        for i in 0..n {
            let j = (i + 1) % n;
            let [a, b] = [i, j].map(|k| id(edge[k as usize].0, edge[k as usize].1));
            tris.extend([[first + i, first + j, b], [first + i, b, a]]);
        }
        tris.extend(crate::planar::triangles(&vec![flat]).iter().map(|t| [first + t[0], first + t[2], first + t[1]]));
        body(&positions, &tris)
    }

    /// Bends a flat body and stands it up. All bodies fold along the same lines
    /// and are straight in between, so they still fit each other exactly.
    fn placed(&self, m: &Manifold) -> Result<Manifold, String> {
        let mut mesh = mesh_of(m, 0)?;
        let folds = |size: f64| -> Vec<f64> {
            let n = self.way.step().map_or(1, |s| (size / s).ceil().max(1.0) as usize);
            (0..=n).map(|i| size * i as f64 / n as f64).collect()
        };
        let across = folds(self.whole[0]);
        // Only a ball bends upward too.
        let up = if self.way.bend == Bend::Ball { folds(self.whole[1]) } else { vec![0.0, self.whole[1]] };
        fold(&mut mesh, 0, &across);
        fold(&mut mesh, 1, &up);
        let share = |lines: &[f64], p: f64| {
            let i = find(lines, p);
            (lines[i], lines[i + 1], (p - lines[i]) / (lines[i + 1] - lines[i]))
        };
        mesh.positions.par_iter_mut().for_each(|p| {
            let q = p.as_dvec3();
            let ((u0, u1, s), (v0, v1, t)) = (share(&across, q.x), share(&up, q.y));
            let at = |u: f64, v: f64| self.way.point(DVec3::new(u, v, q.z));
            *p = at(u0, v0).lerp(at(u1, v0), s).lerp(at(u0, v1).lerp(at(u1, v1), s), t).as_vec3();
        });
        let flat: Vec<f32> = mesh.positions.iter().flat_map(|p| p.to_array()).collect();
        body(&flat, &mesh.tris)
    }

    /// The outline of the lower edge seen from above, reaching out by `by`.
    fn outline(&self, thick: f64, by: f64) -> Loops {
        let n = self.way.step().map_or(1, |s| (((self.whole[0] + 2.0 * by) / s).ceil() as usize).max(160));
        // Standing, whatever the picture does.
        let way = Way { lying: false, ..self.way };
        let side = |d: f64| (0..=n).map(move |i| DVec3::new(-by + (self.whole[0] + 2.0 * by) * i as f64 / n as f64, 0.0, d));
        let points = side(thick + by).chain(side(-by).collect::<Vec<_>>().into_iter().rev());
        crate::planar::tidy(&vec![points.map(|p| way.point(p).truncate()).collect()], false)
    }
}

/// How far the foot goes up around the picture, so that both are one piece.
const OVERLAP: f64 = 0.4;

fn build(g: &Given) -> Result<(Vec<Part>, Vec<String>), String> {
    let p = plan(g, POINTS)?;
    let mut picture = p.relief()?;
    let white = g.color("white");
    let mut frame = (p.frame > 0.0).then(|| {
        let [w, h] = p.whole;
        let hole = block(DVec3::new(p.frame, p.frame, -1.0), DVec3::new(w - p.frame, h - p.frame, p.frame_deep + 1.0));
        block(DVec3::ZERO, DVec3::new(w, h, p.frame_deep)).difference(&hole)
    });
    // One body with the picture if it is the same filament.
    let same = g.color("frameColor") == white;
    if let Some(f) = &frame {
        picture = if same { picture.union(f) } else { picture.difference(f) };
    }
    let mut colors: Vec<Option<Manifold>> = p.cells.iter().map(|(c, low, one)| {
        let highest = c.layers.iter().copied().max().unwrap_or(0);
        let steps: Vec<Manifold> = (1..=highest).map(|n| {
            // Each step goes down to the first layer, so the steps are one piece.
            raised(&c.area(n), *low, low + n as f64 * one)
        }).collect();
        (!steps.is_empty()).then(|| Manifold::batch_union(&steps).translate(p.frame, p.frame, 0.0))
    }).collect();
    for c in colors.iter().flatten() {
        picture = picture.difference(c);
    }
    picture = p.placed(&picture)?;
    for c in colors.iter_mut().flatten() {
        *c = p.placed(c)?;
    }
    frame = if same { None } else { frame.map(|f| p.placed(&f)).transpose()? };

    let edge = if p.frame > 0.0 { p.frame_deep } else { p.most };
    let mut stand = None;
    match g.text("stand") {
        "foot" => {
            let [high, by] = ["footHigh", "footWide"].map(|k| g.number(k));
            // The lower edge of a ball is not level.
            let slant = if p.way.bend == Bend::Ball { (p.whole[1] / 2.0 / p.way.radius).sin() * p.most.max(edge) } else { 0.0 };
            let foot = raised(&section(&p.outline(edge, by)), 0.0, high + slant + OVERLAP);
            colors.iter_mut().flatten().for_each(|c| *c = c.difference(&foot));
            if same {
                picture = picture.union(&foot);
            } else {
                picture = picture.difference(&foot);
                frame = Some(match frame {
                    Some(f) => f.union(&foot),
                    None => foot,
                });
            }
        }
        "slot" => {
            if p.way.bend == Bend::Ball {
                return Err("The lower edge of a double curve does not fit in a slot. Give it a foot instead.".into());
            }
            let [deep, room] = ["slotDeep", "slotRoom"].map(|k| g.number(k));
            // Where the slot is deeper than the frame is wide, the picture goes in too.
            let edge = if deep > p.frame { edge.max(p.most) } else { edge };
            let (outside, slot) = (section(&p.outline(edge, 5.0)), section(&p.outline(edge, room)));
            let made = raised(&outside, 0.0, deep + 3.0).difference(&raised(&slot, 3.0, deep + 4.0));
            let Some(own) = made.bounding_box() else { return Err("The stand is empty.".into()) };
            let others = [Some(&picture), frame.as_ref()].into_iter().flatten().filter_map(|m| m.bounding_box());
            let front = others.map(|b| b.min()[1]).fold(f64::INFINITY, f64::min);
            stand = Some(made.translate(0.0, front - own.max()[1] - 10.0, 0.0));
        }
        _ => {}
    }

    let part = |m: &Manifold, color: u8| if m.is_empty() { Ok(nothing()) } else { Part::mesh(mesh_of(m, color)?, None) };
    let mut parts = vec![part(&picture, white)?];
    for (c, key) in colors.iter().zip(COLORS) {
        parts.push(c.as_ref().map_or(Ok(nothing()), |c| part(c, g.color(key)))?);
    }
    parts.resize_with(PIECES.len() - 2, nothing);
    for m in [&frame, &stand] {
        parts.push(m.as_ref().map_or(Ok(nothing()), |m| part(m, g.color("frameColor")))?);
    }
    Ok((parts, p.notes))
}

pub fn maker() -> Maker {
    let (picture, light, shape, thick, frame, stand, spools) = ("Picture", "Light", "Shape", "Thickness", "Frame", "Stand", "Filaments");
    let percent = |key: &str, name: &str, range| Setting::amount(picture, key, name, "0", range, "%");
    let text = |v: &str| Value::from(v);
    Maker {
        key: PICTURE,
        name: "Lithophane",
        about: "A picture that shows when light comes through it",
        place: "lithophane",
        settings: vec![
            Setting::picture(picture, "picture", "Picture"),
            Setting::choice(picture, "turn", "Turned", &[("0", "Not at all"), ("90", "To the right"), ("180", "Upside down"), ("270", "To the left")]),
            percent("left", "Crop left", [0.0, 90.0]),
            percent("right", "Crop right", [0.0, 90.0]),
            percent("top", "Crop top", [0.0, 90.0]),
            percent("bottom", "Crop bottom", [0.0, 90.0]),
            percent("brightness", "Brightness", [-100.0, 100.0]),
            percent("contrast", "Contrast", [-100.0, 100.0]),
            Setting::length(picture, "smooth", "Smooth", "0", [0.0, 5.0]),
            Setting::switch(picture, "invert", "Swap light and dark", false),
            Setting::choice(light, "kind", "Colors", &[("white", "White only"), ("color", "In color")]),
            Setting::amount(light, "strength", "Strength of colors", "0", [-100.0, 100.0], "%").when("kind", &["color"]),
            Setting::switch(light, "withBlack", "Black as a fourth color", false).when("kind", &["color"]),
            Setting::choice(light, "seen", "Seen from", &[("relief", "The side with the relief"), ("smooth", "The smooth side")]),
            Setting::length(shape, "width", "Width", "100", [20.0, 500.0]),
            Setting::choice(shape, "shape", "Shape", &[("flat", "Flat"), ("round", "Curved"), ("ball", "Double curved"), ("wave", "Wavy")]),
            Setting::choice(shape, "pose", "On the bed", &[("lying", "Lying"), ("standing", "Standing")]).when("shape", &["flat"]),
            Setting::angle(shape, "bend", "Goes around by", "90", [5.0, 300.0]).when("shape", &["round", "ball"]),
            Setting::choice(shape, "bulge", "Bulges", &[("toward", "Toward you"), ("away", "Away from you")]).when("shape", &["round", "ball"]),
            Setting::amount(shape, "waves", "Waves", "2", [0.5, 12.0], "").when("shape", &["wave"]),
            Setting::length(shape, "waveDeep", "Depth of the waves", "10", [0.5, 100.0]).when("shape", &["wave"]),
            Setting::length(thick, "thin", "Thinnest point", "0.6", [0.2, 5.0]).when("kind", &["white"]),
            Setting::length(thick, "thick", "Thickest point", "3", [0.4, 10.0]).when("kind", &["white"]),
            Setting::length(thick, "under", "White under the colors", "0.2", [0.08, 1.0]).when("kind", &["color"]),
            Setting::length(thick, "layer", "Layer height", "0.1", [0.04, 0.3]).when("kind", &["color"]),
            Setting::count(thick, "layers", "Layers of each color, lying", "5", [1.0, 6.0]).when("kind", &["color"]),
            Setting::length(thick, "line", "Printed line, standing", "0.5", [0.2, 1.2]).when("kind", &["color"]),
            Setting::length(thick, "cover", "Thinnest white on top", "0.2", [0.08, 3.0]).when("kind", &["color"]),
            Setting::length(thick, "relief", "Thickest white on top", "1.8", [0.1, 8.0]).when("kind", &["color"]),
            Setting::length(thick, "dot", "Smallest spot of color", "0.8", [0.3, 4.0]).when("kind", &["color"]),
            Setting::length(thick, "fine", "Finest detail", "0.25", [0.1, 2.0]),
            Setting::length(frame, "frame", "Width of the frame", "3", [0.0, 50.0]),
            Setting::length(frame, "frameDeep", "Thickness of the frame", "4", [0.6, 30.0]),
            Setting::choice(stand, "stand", "Stand", &[("none", "None"), ("foot", "A foot on it"), ("slot", "A stand with a slot")]),
            Setting::length(stand, "footHigh", "Height of the foot", "3", [0.6, 30.0]).when("stand", &["foot"]),
            Setting::length(stand, "footWide", "Foot reaches out by", "8", [1.0, 60.0]).when("stand", &["foot"]),
            Setting::length(stand, "slotDeep", "Depth of the slot", "6", [2.0, 40.0]).when("stand", &["slot"]),
            Setting::length(stand, "slotRoom", "Room in the slot", "0.2", [0.0, 1.0]).when("stand", &["slot"]),
            Setting::color(spools, "white", "Picture", 6, &["Picture"]),
            Setting::color(spools, "frameColor", "Frame and stand", 6, &["Frame", "Stand"]),
            Setting::color(spools, "cyan", "Cyan", 3, &["Cyan"]).when("kind", &["color"]),
            Setting::color(spools, "magenta", "Magenta", 1, &["Magenta"]).when("kind", &["color"]),
            Setting::color(spools, "yellow", "Yellow", 2, &["Yellow"]).when("kind", &["color"]),
            Setting::color(spools, "black", "Black", 7, &["Black"]).when_on("withBlack"),
        ],
        presets: vec![
            Preset::new("Flat, white, with a stand", &[("kind", text("white")), ("shape", text("flat")), ("pose", text("standing")), ("stand", text("slot")), ("frame", text("6"))]),
            Preset::new("Flat, in color", &[("kind", text("color")), ("shape", text("flat")), ("pose", text("lying")), ("stand", text("slot")), ("frame", text("6"))]),
            Preset::new("Night light, curved", &[("kind", text("white")), ("shape", text("round")), ("bend", text("150")), ("bulge", text("toward")), ("stand", text("foot")), ("frame", text("2"))]),
        ],
        pieces: |_| PIECES.to_vec(),
        build,
    }
}

// ---- The card ----

/// Millimetres that one step takes on the card, and how many there are.
const STEP_WIDE: f64 = 9.0;
const STEPS: usize = 10;
/// The card is this thick where there is no step.
const CARD_BASE: f64 = 0.4;
/// From its lower to its upper edge, and up to where the steps begin.
pub const CARD_HIGH: f64 = 36.0;
const CARD_LINE: f64 = 14.0;

/// How to read the card: its lower part lies over a tint, its steps over white.
/// Where both look the same, the step lets as much light through as the tint has.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    pub spool: u8,
    pub tint: [u8; 3],
    /// Saved for the filament if step 1 matches. Step 2 gives twice that.
    pub half: f64,
    pub steps: usize,
}

pub fn reading(g: &Given) -> Reading {
    let spool = g.color("spool");
    let color = g.text("kind") == "color";
    // How often the light is halved where it matches.
    let times = if color { 6.0 } else { 2.0 };
    let f = Filament { light: Some(1.0), ..g.filament("spool") };
    let tint = stops(&f).map(|k| shown((-k * times).exp()));
    Reading { spool, tint, half: g.number(if color { "thinStep" } else { "step" }) / times, steps: STEPS }
}

fn build_card(g: &Given) -> Result<(Vec<Part>, Vec<String>), String> {
    let color = g.text("kind") == "color";
    let step = g.number(if color { "thinStep" } else { "step" });
    let (side, low, tall) = (3.0, CARD_LINE, 14.0);
    let (wide, high) = (STEPS as f64 * STEP_WIDE + 2.0 * side, CARD_HIGH);
    let card = block(DVec3::new(-wide / 2.0, 0.0, 0.0), DVec3::new(wide / 2.0, high, CARD_BASE));
    let mut steps = vec![];
    for i in 0..STEPS {
        let x = -wide / 2.0 + side + i as f64 * STEP_WIDE;
        let up = CARD_BASE + (i + 1) as f64 * step;
        // One piece from the lowest to the highest, so no two only share an edge.
        steps.push(block(DVec3::new(x, low, CARD_BASE), DVec3::new(wide / 2.0 - side, low + tall, up)));
        let digits: Loops = outlines(&(i + 1).to_string(), FONTS[0], 4.5)?.into_iter().flatten().map(|l| l.into_iter().map(DVec2::from_array).collect()).collect();
        let digits = crate::planar::tidy(&digits, true);
        let [a, b] = crate::planar::bounds(digits.iter().flatten()).ok_or("The numbers are empty.")?;
        let by = DVec2::new(x + STEP_WIDE / 2.0, (low + tall + high) / 2.0) - (a + b) / 2.0;
        steps.push(raised(&section(&digits).translate(by.x, by.y), CARD_BASE, CARD_BASE + 0.6));
    }
    let steps = Manifold::batch_union(&steps);
    let (spool, base) = (g.color("spool"), g.color("base"));
    let parts = if color {
        if spool == base {
            return Err("The card itself must be white. Choose another filament to measure.".into());
        }
        vec![Part::mesh(mesh_of(&card, base)?, None)?, Part::mesh(mesh_of(&steps, spool)?, None)?]
    } else {
        // They reach into the card, so that both are one piece.
        vec![Part::mesh(mesh_of(&card.union(&steps), spool)?, None)?]
    };
    let layers = if color { format!("{step}") } else { "0.1".into() };
    Ok((parts, vec![format!("Print it lying down with {layers} mm layers and 100 % infill, like your pictures.")]))
}

pub fn card() -> Maker {
    let (card, spools) = ("Card", "Filaments");
    Maker {
        key: CARD,
        name: "Light card",
        about: "Measures how much light a filament lets through",
        place: "lithophane",
        settings: vec![
            Setting::choice(card, "kind", "Measures", &[("white", "A white filament"), ("color", "A color on white")]),
            Setting::length(card, "step", "Each step adds", "0.3", [0.1, 1.0]).when("kind", &["white"]),
            Setting::length(card, "thinStep", "Each step adds", "0.1", [0.04, 0.4]).when("kind", &["color"]),
            Setting::color(spools, "spool", "Filament to measure", 6, &["Card", "Steps"]),
            Setting::color(spools, "base", "White under it", 6, &["Card"]).when("kind", &["color"]),
        ],
        presets: vec![],
        pieces: |g| if g.text("kind") == "color" { vec!["Card", "Steps"] } else { vec!["Card"] },
        build: build_card,
    }
}

// ---- Filaments ----

/// Printing colors that a color picture needs: the setting, the name, the color,
/// and where it goes if it can.
const NEEDS: [(&str, &str, [u8; 3], u8); 3] =
    [("cyan", "Cyan", [0, 134, 214], 3), ("magenta", "Magenta", [236, 0, 140], 1), ("yellow", "Yellow", [244, 238, 42], 2)];

/// Finds cyan, magenta and yellow among the filaments. What is missing takes a
/// place that no body uses. Gives the places, and the filaments with new ones.
pub fn printing_colors(filaments: &[Filament], used: &[u8]) -> Result<([u8; 3], Vec<Filament>, Vec<&'static str>), String> {
    let mut all = complete(filaments);
    let far = |a: [u8; 3], b: [u8; 3]| {
        let (a, b) = (seen(a.map(|v| linear(v as f64 / 255.0))), seen(b.map(|v| linear(v as f64 / 255.0))));
        (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt()
    };
    let mut found: [Option<u8>; 3] = NEEDS.map(|(_, name, color, ..)| {
        // Either its name says so, or it is as good as the same color.
        let fits = |f: &Filament| if f.name.to_lowercase().contains(&name.to_lowercase()) { 0.1 } else { 0.02 };
        let near = (0..all.len()).map(|i| (far(all[i].color, color), i as u8)).filter(|n| n.0 < fits(&all[n.1 as usize]));
        near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|n| n.1)
    });
    let mut new = vec![];
    for (i, (_, name, color, usual)) in NEEDS.into_iter().enumerate() {
        if found[i].is_some() {
            continue;
        }
        // White, black and the first one stay, whatever is in the design.
        let free = |s: &u8| !used.contains(s) && !found.contains(&Some(*s));
        let Some(slot) = [usual, 3, 1, 2, 4, 5].into_iter().find(free) else {
            return Err("There is no free place for cyan, magenta and yellow. Set them under Your filaments, and choose them here.".into());
        };
        all[slot as usize] = Filament { name: name.into(), color, loaded: true, light: None };
        found[i] = Some(slot);
        new.push(name);
    }
    Ok((found.map(|s| s.unwrap()), all, new))
}
