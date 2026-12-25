//! A box with compartments, a lid and a label, made to size.

use crate::geom::{Part, from_manifold};
use crate::object::{Given, Maker, Preset, Setting, Value};
use crate::parts::slab;
use crate::planar::{Loops, bounds, tidy};
use crate::shape::{FONTS, Kind, Shape, outlines};
use cadrum::Solid;
use glam::{DVec2, DVec3, Vec3};
use manifold3d::Manifold;

/// How far the lid reaches into the box.
const LIP: f64 = 3.0;
/// The gap between a lid that lies beside the box and the box.
const BESIDE: f64 = 8.0;

pub fn maker() -> Maker {
    let (size, inside, lid, label) = ("Size", "Compartments", "Lid", "Label");
    let count = |across: &str, back: &str| [("across", across.into()), ("back", back.into())];
    let preset = |name, [w, d, h]: [&str; 3], more: &[(&str, Value)]| {
        let mut values = vec![("width", w.into()), ("depth", d.into()), ("height", h.into())];
        values.extend_from_slice(more);
        Preset::new(name, &values)
    };
    Maker {
        key: "storageBox",
        name: "Storage box",
        about: "With compartments, a lid and a label",
        place: "build",
        settings: vec![
            Setting::length(size, "width", "Width", "80", [10.0, 500.0]),
            Setting::length(size, "depth", "Depth", "60", [10.0, 500.0]),
            Setting::length(size, "height", "Height", "35", [5.0, 500.0]),
            Setting::length(size, "wall", "Wall", "1.6", [0.8, 10.0]),
            Setting::length(size, "corner", "Corner radius", "4", [0.0, 100.0]),
            Setting::color(size, "color", "Color", 0, &["Box", "Lid"]),
            Setting::count(inside, "across", "Side by side", "1", [1.0, 12.0]),
            Setting::count(inside, "back", "Front to back", "1", [1.0, 12.0]),
            Setting::switch(lid, "lid", "With a lid", true),
            Setting::length(lid, "room", "Room around the lid", "0.2", [0.0, 1.0]).when_on("lid"),
            Setting::switch(lid, "beside", "Beside the box, for printing", true).when_on("lid"),
            Setting::choice(label, "label", "On the front", &[("none", "Nothing"), ("text", "Text"), ("picture", "A picture")]),
            Setting::text(label, "text", "Text", "Screws", 40).when("label", &["text"]),
            Setting::picture(label, "picture", "Picture").when("label", &["picture"]),
            Setting::length(label, "tall", "Height of the label", "10", [2.0, 400.0]).when("label", &["text", "picture"]),
            Setting::length(label, "raised", "Raised by", "0.8", [0.2, 5.0]).when("label", &["text", "picture"]),
            Setting::color(label, "ink", "Color of the label", 1, &["Label"]).when("label", &["text", "picture"]),
        ],
        presets: vec![
            preset("Tray without a lid", ["120", "80", "20"], &[&[("lid", Value::On(false))][..], &count("1", "1")].concat()),
            preset("Small parts, 4 by 3", ["160", "120", "30"], &[&[("lid", Value::On(true))][..], &count("4", "3")].concat()),
            preset("Tall, for pens", ["80", "80", "100"], &[&[("lid", Value::On(false))][..], &count("2", "2")].concat()),
        ],
        pieces: |g| {
            let mut names = vec!["Box"];
            names.extend(g.on("lid").then_some("Lid"));
            names.extend((g.text("label") != "none").then_some("Label"));
            names
        },
        build,
    }
}

/// A block standing at this height, with its middle at x = y = 0.
fn block([width, depth]: [f64; 2], [low, high]: [f64; 2], corner: f64) -> Result<Solid, String> {
    let shape = Shape { width, depth, height: high - low, detail: corner.min(width.min(depth) / 2.0 - 0.01).max(0.0), ..Shape::new(Kind::Box) };
    Ok(shape.build()?.remove(0).translate(DVec3::Z * low))
}
fn trouble(e: cadrum::Error) -> String {
    format!("The box could not be built: {e}")
}

fn build(g: &Given) -> Result<(Vec<Part>, Vec<String>), String> {
    let [w, d, h, wall, corner] = ["width", "depth", "height", "wall", "corner"].map(|k| g.number(k));
    let (across, back) = (g.number("across") as usize, g.number("back") as usize);
    let (iw, id) = (w - 2.0 * wall, d - 2.0 * wall);
    let lid = g.on("lid");
    if corner * 2.0 >= w.min(d) {
        return Err(format!("A corner radius of {corner} mm does not fit. It must be under {} mm.", w.min(d) / 2.0));
    }
    let [cw, cd] = [(iw, across), (id, back)].map(|(space, n)| (space - wall * (n - 1) as f64) / n as f64);
    if cw < 1.0 || cd < 1.0 {
        return Err("The compartments are too narrow. Take fewer of them, or a larger box.".into());
    }
    // The lid reaches in above the dividers.
    let top = if lid { h - LIP - 0.4 } else { h };
    if top < wall + 1.0 {
        return Err("The box is too low for its lid. Make it higher, or leave the lid out.".into());
    }
    let inner = (corner - wall).max(0.0);
    let (outside, space) = (block([w, d], [0.0, h], corner)?, block([iw, id], [wall, h + 1.0], inner)?);
    // They reach into the walls and the floor, so everything becomes one body.
    let half = wall / 2.0;
    let dividers = (1..across)
        .map(|i| (DVec3::X * (i as f64 * (cw + wall) - iw / 2.0 - half), [wall, id + wall]))
        .chain((1..back).map(|i| (DVec3::Y * (i as f64 * (cd + wall) - id / 2.0 - half), [iw + wall, wall])));
    let dividers: Vec<Solid> = dividers.map(|(at, size)| Ok(block(size, [half, top], 0.0)?.translate(at))).collect::<Result<_, String>>()?;
    let shape = dividers.iter().fold(&outside - &space, |shape, wall| shape + wall);
    let mut parts = vec![Part::solid(vec![shape.build().map_err(trouble)?], Some(g.color("color")), &[])?];
    let mut notes = vec![format!("Each compartment is {:.1} x {:.1} x {:.1} mm inside.", cw, cd, top - wall)];

    if lid {
        let room = g.number("room");
        let (lw, ld) = (iw - 2.0 * room, id - 2.0 * room);
        let rim = wall.max(1.2);
        if lw.min(ld) <= 2.0 * rim + 1.0 {
            return Err("The box is too narrow for a lid.".into());
        }
        // Upside down, the way it is printed.
        let inner = (inner - room).max(0.0);
        let ring = block([lw, ld], [half, wall + LIP], inner)?;
        let hollow = block([lw - 2.0 * rim, ld - 2.0 * rim], [wall, wall + LIP + 1.0], (inner - rim).max(0.0))?;
        let plate = block([w, d], [0.0, wall], corner)?;
        let made = (&ring - &hollow + &plate).build().map_err(trouble)?;
        let made = if g.on("beside") {
            made.translate(DVec3::X * (w + BESIDE))
        } else {
            made.rotate_x(std::f64::consts::PI).translate(DVec3::Z * (h + wall))
        };
        parts.push(Part::solid(vec![made], Some(g.color("color")), &[])?);
    }

    let tall = g.number("tall");
    let art: Option<Loops> = match g.text("label") {
        "text" => {
            let letters = outlines(g.text("text"), FONTS[0], tall)?;
            Some(letters.into_iter().flatten().map(|l| l.into_iter().map(DVec2::from_array).collect()).collect())
        }
        "picture" => {
            let bytes = g.picture("picture")?;
            let mut found = crate::trace::picture_in(bytes, "The picture", 2, true)?.items;
            // What has the color of the background is a hole, also further in.
            let corner = crate::trace::dots(bytes, 200)?.2[0];
            if found.len() > 1 && corner[3] >= 128 {
                let far = |c: [u8; 3]| (0..3).map(|k| (c[k] as i32 - corner[k] as i32).pow(2)).sum::<i32>();
                let nearest = found.iter().map(|i| far(i.color)).min();
                found.retain(|i| Some(far(i.color)) != nearest);
            }
            Some(found.into_iter().flat_map(|i| tidy(&i.loops, false)).collect())
        }
        _ => None,
    };
    if let Some(art) = art {
        // Letters have their holes wound either way. Traced areas may touch.
        let art = tidy(&art, g.text("label") == "text");
        let [low, high] = bounds(art.iter().flatten()).ok_or("The label is empty.")?;
        let (middle, size) = ((low + high) / 2.0, high - low);
        let scale = if g.text("label") == "picture" { tall / size.y } else { 1.0 };
        let art: Loops = art.into_iter().map(|l| l.into_iter().map(|p| (p - middle) * scale).collect()).collect();
        if size.x * scale > w - 2.0 * corner || size.y * scale > h {
            notes.push("The label is larger than the flat part of the front.".into());
        }
        // Separate areas each become a slab of their own.
        let made: Manifold = slab(art, 0.0, g.number("raised"), g.color("ink"))?;
        let mut mesh = from_manifold(&made)?;
        // Standing up against the front.
        let front = |p: Vec3| Vec3::new(p.x, (-d / 2.0) as f32 - p.z, p.y + (h / 2.0) as f32);
        mesh.positions.iter_mut().for_each(|p| *p = front(*p));
        mesh.rest = mesh.positions.clone();
        parts.push(Part::mesh(mesh, None)?);
    }
    Ok((parts, notes))
}
