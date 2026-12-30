//! The fonts on this computer, and laying out letters with them.

use crate::planar::{Loops, tidy};
use glam::DVec2;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

struct Font {
    name: String,
    path: PathBuf,
    index: u32,
}

/// Looks through the font folders once. This takes a moment the first time.
fn fonts() -> &'static [Font] {
    static LIST: OnceLock<Vec<Font>> = OnceLock::new();
    LIST.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        let mut list: Vec<Font> = db
            .faces()
            .filter_map(|f| {
                let (usvg::fontdb::Source::File(path) | usvg::fontdb::Source::SharedFile(path, _)) = &f.source else { return None };
                let name = db.with_face_data(f.id, |data, index| {
                    let face = ttf_parser::Face::parse(data, index).ok()?;
                    // Fonts without outlines, such as emoji, cannot become a shape.
                    face.outline_glyph(face.glyph_index('A').or(face.glyph_index('1'))?, &mut Pen::new(1.0))?;
                    full_name(&face)
                })??;
                (!name.starts_with('.')).then(|| Font { name, path: path.clone(), index: f.index })
            })
            .collect();
        list.sort_by_key(|f| f.name.to_lowercase());
        list.dedup_by(|a, b| a.name == b.name);
        list
    })
}

fn full_name(face: &ttf_parser::Face) -> Option<String> {
    let names = face.names();
    let mut found = None;
    for i in 0..names.len() {
        let Some(n) = names.get(i).filter(|n| n.name_id == ttf_parser::name_id::FULL_NAME && n.is_unicode()) else { continue };
        let Some(text) = n.to_string() else { continue };
        // Some fonts are named in many languages. English comes first.
        if n.language().primary_language() == "English" {
            return Some(text);
        }
        found = found.or(Some(text));
    }
    found
}

/// The full names of all installed fonts, in alphabetical order.
pub fn names() -> Vec<String> {
    fonts().iter().map(|f| f.name.clone()).collect()
}

type Data = (Arc<Vec<u8>>, u32);

pub fn load(name: &str) -> Result<Data, String> {
    static OPEN: Mutex<Option<HashMap<String, Data>>> = Mutex::new(None);
    let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    let open = open.get_or_insert_default();
    if let Some(d) = open.get(name) {
        return Ok(d.clone());
    }
    let missing = || format!("The font {name} is not on {}.", crate::system::HERE);
    // The most common fonts are found without looking through all of them.
    let usual = PathBuf::from(format!("/System/Library/Fonts/Supplemental/{name}.ttf"));
    let found = if usual.exists() { Some((usual, 0)) } else { fonts().iter().find(|f| f.name == name).map(|f| (f.path.clone(), f.index)) };
    let (path, index) = found.ok_or_else(missing)?;
    let data = (Arc::new(std::fs::read(path).map_err(|_| missing())?), index);
    if open.len() > 8 {
        open.clear();
    }
    open.insert(name.into(), data.clone());
    Ok(data)
}

/// One letter, with its middle at x = 0 and standing on y = 0.
pub struct Glyph {
    pub loops: Loops,
    /// Where its middle goes along the line.
    pub x: f64,
}

/// Lines of letters with their widths. The size is the height of a capital.
pub fn lines(text: &str, font: &str, size: f64, spacing: f64) -> Result<Vec<(Vec<Glyph>, f64)>, String> {
    if text.trim().is_empty() {
        return Err("Type some text first.".into());
    }
    if !(size > 0.0 && size <= 1000.0) {
        return Err("The letter height must be between 0 and 1,000 mm.".into());
    }
    let (data, index) = load(font)?;
    let face = rustybuzz::Face::from_slice(&data, index).ok_or_else(|| format!("The font {font} cannot be read."))?;
    let capital = face.capital_height().filter(|h| *h > 0).unwrap_or(face.ascender()) as f64;
    let scale = size / capital;
    let mut out = Vec::new();
    for line in text.lines() {
        let mut buffer = rustybuzz::UnicodeBuffer::new();
        buffer.push_str(line);
        buffer.guess_segment_properties();
        let shaped = rustybuzz::shape(&face, &[], buffer);
        let mut x = 0.0;
        let mut glyphs = Vec::new();
        for (info, pos) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
            if info.glyph_id == 0 {
                let c = line[info.cluster as usize..].chars().next().unwrap_or(' ');
                return Err(format!("{font} has no letter \"{c}\"."));
            }
            let mut pen = Pen::new(scale);
            face.outline_glyph(ttf_parser::GlyphId(info.glyph_id as u16), &mut pen);
            let wide = pos.x_advance as f64 * scale;
            let shift = DVec2::new(pos.x_offset as f64 * scale - wide / 2.0, pos.y_offset as f64 * scale);
            pen.done.iter_mut().flatten().for_each(|p| *p += shift);
            glyphs.push(Glyph { loops: tidy(&pen.done, false), x: x + wide / 2.0 });
            x += wide + spacing;
        }
        out.push((glyphs, (x - spacing).max(0.0)));
    }
    Ok(out)
}

/// Turns a letter into closed lines that are true to about 0.01 mm.
struct Pen {
    scale: f64,
    at: DVec2,
    done: Loops,
}

impl Pen {
    fn new(scale: f64) -> Self {
        Self { scale, at: DVec2::ZERO, done: vec![] }
    }
    fn point(&self, x: f32, y: f32) -> DVec2 {
        DVec2::new(x as f64, y as f64) * self.scale
    }
    fn push(&mut self, p: DVec2) {
        if let Some(l) = self.done.last_mut() {
            l.push(p);
        }
        self.at = p;
    }
}

impl ttf_parser::OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.done.push(vec![]);
        self.push(self.point(x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.push(self.point(x, y));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (a, b, c) = (self.at, self.point(x1, y1), self.point(x, y));
        bezier([a, a + (b - a) * 2.0 / 3.0, c + (b - c) * 2.0 / 3.0, c]).into_iter().for_each(|p| self.push(p));
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let c = [self.at, self.point(x1, y1), self.point(x2, y2), self.point(x, y)];
        bezier(c).into_iter().for_each(|p| self.push(p));
    }
    fn close(&mut self) {}
}

/// Points along a curve after its start, close enough to stay within 0.01 mm.
pub fn bezier(c: [DVec2; 4]) -> Vec<DVec2> {
    let bend = (c[0] - c[1] * 2.0 + c[2]).length().max((c[1] - c[2] * 2.0 + c[3]).length());
    let n = (bend * 0.75 / 0.01).sqrt().ceil().clamp(2.0, 64.0) as usize;
    (1..=n)
        .map(|i| {
            if i == n {
                return c[3];
            }
            let t = i as f64 / n as f64;
            let s = 1.0 - t;
            c[0] * (s * s * s) + c[1] * (3.0 * s * s * t) + c[2] * (3.0 * s * t * t) + c[3] * (t * t * t)
        })
        .collect()
}
