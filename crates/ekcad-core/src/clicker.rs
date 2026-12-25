//! Small things around keycaps: a clicker with a few keys to carry along, and a
//! strip of stems to find out how much room a switch needs.

use crate::font;
use crate::geom::Part;
use crate::keycap::{ALPS, CROSS, CROSS_DEEP, PRONG, PRONG_AT};
use crate::keyset::{Key, KeySet, STEM_KINDS, cap};
use crate::kit::{Body, Fine, Ring, block};
use crate::object::{Given, Maker, Preset, Setting, Value};
use crate::planar::{Loops, bounds, loops_of, section};
use glam::{DAffine3, DVec2, DVec3};

const CAPS: [&str; 4] = ["Cap 1", "Cap 2", "Cap 3", "Cap 4"];

pub fn clicker() -> Maker {
    let (keys, case, color) = ("Keys", "Case", "Colors");
    let profiles: Vec<(&str, &str)> = crate::keycap::PROFILES.into();
    Maker {
        key: "clicker",
        name: "Clicker",
        about: "One to four keys in a small case, for real switches",
        place: "keyboard",
        settings: vec![
            Setting::choice(keys, "keys", "Keys", &[("1", "One"), ("2", "Two"), ("3", "Three"), ("4", "Four in a row"), ("square", "Four in a square")]),
            Setting::choice(keys, "stem", "Switches", &[STEM_KINDS[0], STEM_KINDS[1], STEM_KINDS[2]]),
            Setting::choice(keys, "profile", "Profile", &profiles).when("stem", &["mx", "box"]),
            Setting::text(keys, "letters", "Legends, with spaces between", "A B C D", 80),
            Setting::length(keys, "room", "Room in the stem", "0.1", [-0.2, 0.6]),
            Setting::length(case, "wall", "Wall", "2", [1.2, 6.0]),
            Setting::length(case, "corner", "Corner radius", "4", [0.5, 9.0]),
            Setting::length(case, "fit", "Room around the back", "0.15", [0.0, 0.6]),
            Setting::length(case, "hole", "Room around a switch", "0", [-0.2, 0.5]),
            Setting::switch(case, "ring", "Loop for a key ring", true),
            Setting::color(color, "color", "Case", 0, &["Case", "Back"]),
            Setting::color(color, "caps", "Caps", 1, &CAPS),
            Setting::color(color, "ink", "Legends", 6, &CAPS),
        ],
        presets: vec![
            Preset::new("One key", &[("keys", "1".into()), ("ring", Value::On(true))]),
            Preset::new("Four in a square", &[("keys", "square".into()), ("ring", Value::On(true))]),
        ],
        pieces: |g| ["Case", "Back"].into_iter().chain(CAPS.into_iter().take(grid(g).x as usize * grid(g).y as usize)).collect(),
        build: build_clicker,
    }
}

fn grid(g: &Given) -> DVec2 {
    match g.text("keys") {
        "square" => DVec2::splat(2.0),
        n => DVec2::new(n.parse().unwrap_or(1.0), 1.0),
    }
}

/// A rectangle with round corners around the middle.
fn rounded(size: DVec2, corner: f64) -> Ring {
    let (h, r) = (size / 2.0, corner.clamp(0.05, size.min_element() / 2.0 - 0.05));
    let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| {
        let side = DVec2::new(x, y);
        let center = side * (h - r);
        let (a, b) = if x * y > 0.0 { (DVec2::new(x, 0.0), DVec2::new(0.0, y)) } else { (DVec2::new(0.0, y), DVec2::new(x, 0.0)) };
        [center + a * r, center + side.normalize() * r, center + b * r]
    });
    Ring { corners: corners.into(), frame: DAffine3::IDENTITY }
}
fn slab(size: DVec2, corner: f64, [low, high]: [f64; 2], color: u8) -> Result<Fine, String> {
    let at = |z: f64| Ring { frame: DAffine3::from_translation(DVec3::Z * z), ..rounded(size, corner) };
    Fine::loft(&[at(low), at(high)], color)
}

fn build_clicker(g: &Given) -> Result<(Vec<Part>, Vec<String>), String> {
    let grid = grid(g);
    let choc = g.text("stem") == "choc";
    let color = g.color("color");
    // The hole and the plate that a switch clips into, and what it needs behind it.
    let (hole, plate, deep) = if choc { (13.8, 1.2, 6.5) } else { (14.0, 1.5, 9.5) };
    let hole = hole + g.number("hole");

    let mut set = KeySet::default();
    let low = crate::keyset::maker().presets.into_iter().find(|p| p.name == crate::keyset::LOW).unwrap();
    if choc {
        set.style.apply(&low.values);
    } else {
        set.style.set("profile", g.text("profile").into())?;
    }
    for (k, v) in [
        ("stem", Value::from(g.text("stem"))),
        ("room", Value::Text(g.number("room").to_string())),
        ("spot", "center".into()),
        ("color", Value::Color(g.color("caps"))),
        ("ink", Value::Color(g.color("ink"))),
    ] {
        set.style.set(k, v)?;
    }
    let numbers: Vec<f64> = set.style.formulas().into_iter().map(|f| f.parse().map_err(|_| "A number is missing.")).collect::<Result<_, _>>()?;
    let style = set.style.given(&numbers, None)?;
    let pitch = DVec2::new(style.number("pitchX"), style.number("pitchY"));

    let wall = g.number("wall");
    let size = grid * pitch + DVec2::splat(2.0 * (wall - 0.9).max(0.4));
    let (inner, corner) = (size - DVec2::splat(2.0 * wall), g.number("corner"));
    if inner.min_element() < hole + 1.0 {
        return Err("The walls are too thick for the switches.".into());
    }
    let spots: Vec<DVec2> = (0..(grid.x * grid.y) as usize)
        .map(|i| DVec2::new((i % grid.x as usize) as f64, -((i / grid.x as usize) as f64)))
        .map(|p| (p - DVec2::new(grid.x - 1.0, 1.0 - grid.y) / 2.0) * pitch)
        .collect();

    // It stands on its top, the way it is printed.
    let high = deep + 3.0;
    let mut case = slab(size, corner, [0.0, high], color)?;
    let out = size.x / 2.0 + 3.5;
    if g.on("ring") {
        case = case.add(&Fine::post(DVec2::new(-out, 0.0), 5.0, [0.0, 3.5], color)?)?;
        case = case.add(&Fine::prism(&block(DVec2::new(-out, -5.0), DVec2::new(-size.x / 2.0 + wall, 5.0)), &DAffine3::IDENTITY, [0.0, 3.5], color)?)?;
    }
    case = case.cut(&slab(inner, corner - wall, [plate, high + 1.0], color)?)?;
    if g.on("ring") {
        case = case.cut(&Fine::post(DVec2::new(-out, 0.0), 2.6, [-1.0, 5.0], color)?)?;
    }
    for p in &spots {
        let half = DVec2::splat(hole / 2.0);
        case = case.cut(&Fine::prism(&block(p - half, p + half), &DAffine3::IDENTITY, [-1.0, plate + 1.0], color)?)?;
    }
    let plug = inner - DVec2::splat(2.0 * g.number("fit"));
    let back = slab(size, corner, [0.0, 1.6], color)?
        .add(&slab(plug, corner - wall, [1.0, 1.6 + 2.6], color)?)?
        .cut(&slab(plug - DVec2::splat(2.4), corner - wall - 1.2, [1.6, 6.0], color)?)?;

    let mut parts = vec![case.part()?, back.part()?.stretched(DVec3::ONE, DVec3::X * (size.x + 6.0))?];
    let mut notes = vec![];
    let mut letters = g.text("letters").split_whitespace();
    for p in spots {
        let key = Key { main: letters.next().unwrap_or("").into(), ..Default::default() };
        let part = cap(&style, &key, &mut notes)?.cached()?.0;
        parts.push(part.stretched(DVec3::ONE, (p + DVec2::Y * (size.y + 6.0)).extend(0.0))?);
    }
    notes.push("Press the switches into the case from the front, then the back into the case.".into());
    Ok((parts, notes))
}

pub fn fit_strip() -> Maker {
    let (stems, color) = ("Stems", "Colors");
    Maker {
        key: "fitStrip",
        name: "Fit strip",
        about: "Stems with more and more room, to try on a switch",
        place: "keyboard",
        settings: vec![
            Setting::choice(stems, "stem", "Switches", &STEM_KINDS[..4]),
            Setting::count(stems, "count", "Stems", "6", [2.0, 12.0]),
            Setting::length(stems, "first", "Room in the first", "0", [-0.2, 0.5]),
            Setting::length(stems, "step", "More in each", "0.05", [0.01, 0.2]),
            Setting::color(color, "color", "Strip", 0, &[]),
            Setting::color(color, "ink", "Numbers", 1, &[]),
        ],
        presets: vec![],
        pieces: |_| vec!["Fit strip"],
        build: build_strip,
    }
}

fn build_strip(g: &Given) -> Result<(Vec<Part>, Vec<String>), String> {
    let (count, first, step) = (g.number("count") as usize, g.number("first"), g.number("step"));
    let (color, ink) = (g.color("color"), g.color("ink"));
    let (cell, base, high) = (DVec2::new(13.0, 17.0), 2.0, 2.0 + CROSS_DEEP + 0.6);
    let long = cell.x * count as f64;
    let mut strip = slab(DVec2::new(long, cell.y), 2.0, [0.0, base], color)?;
    for i in 0..count {
        let at = DVec2::new((i as f64 + 0.5) * cell.x - long / 2.0, 2.8);
        let room = first + step * i as f64;
        let rect = |at: DVec2, size: DVec2, z: [f64; 2]| Fine::prism(&block(at - size / 2.0, at + size / 2.0), &DAffine3::IDENTITY, z, color);
        match g.text("stem") {
            "choc" => {
                for side in [-1.0, 1.0] {
                    let size = DVec2::from(PRONG) - DVec2::splat(room);
                    strip = strip.add(&rect(at + DVec2::X * PRONG_AT * side, size, [base - 0.5, base + 3.5])?)?;
                }
            }
            "alps" => strip = strip.add(&rect(at, DVec2::from(ALPS) - DVec2::splat(room), [base - 0.5, base + 4.0])?)?,
            kind => {
                let post = if kind == "mx" { rect(at, DVec2::new(7.0, 5.5), [base - 0.5, high])? } else { Fine::post(at, 2.75, [base - 0.5, high], color)? };
                strip = strip.add(&post)?;
                for arm in [DVec2::new(CROSS[0], CROSS[1]), DVec2::new(CROSS[3], CROSS[2])] {
                    strip = strip.cut(&rect(at, arm + DVec2::splat(room), [high - CROSS_DEEP, high + 1.0])?)?;
                }
            }
        }
        let text = format!("{:.2}", (room * 100.0).round() / 100.0 + 0.0);
        let lines = font::lines(&text, "Arial Bold", 3.4, 0.0)?;
        let loops: Loops = lines.iter().flat_map(|l| &l.0).flat_map(|g| g.loops.iter().map(move |l| l.iter().map(|p| *p + DVec2::X * g.x).collect())).collect();
        let loops = loops_of(&section(&loops));
        let Some([low, top]) = bounds(loops.iter().flatten()) else { continue };
        let by = DVec2::new(at.x, -5.2) - (low + top) / 2.0;
        let loops = loops.into_iter().map(|l| l.into_iter().map(|p| p + by).collect()).collect();
        let number = Fine::prism(&loops, &DAffine3::IDENTITY, [base - 0.4, base + 0.4], ink)?;
        strip = strip.cut(&number)?.add(&number)?;
    }
    let note = "Try a switch in each stem. Use the smallest number that goes on by hand and holds. Print the strip the way up that you will print the caps.";
    Ok((vec![strip.part()?], vec![note.into()]))
}
