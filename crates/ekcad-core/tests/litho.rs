//! Lithophanes: the light that comes through the finished bodies is what counts.
use ekcad_core::color::{Filament, filaments};
use ekcad_core::design::{Design, FileBytes, Op, Out, stamp};
use ekcad_core::eval::{Evaluated, Evaluator};
use ekcad_core::formula::evaluate;
use ekcad_core::geom::{Combine, combine, world_trimesh};
use ekcad_core::litho::{self, printing_colors, usual_half};
use ekcad_core::mesh::TriMesh;
use ekcad_core::object::{Given, Object, Value};
use glam::Vec3;
use std::collections::HashMap;
use std::sync::Arc;

fn png(w: u32, h: u32, dot: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::ImageBuffer::from_fn(w, h, |x, y| image::Rgb(dot(x, y))).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}
/// Every hue from left to right, getting darker downward, with grey at the left.
fn hues() -> Vec<u8> {
    png(120, 80, |x, y| {
        let light = 1.0 - y as f32 / 90.0;
        if x < 20 {
            return [(light * 255.0) as u8; 3];
        }
        let h = (x - 20) as f32 / 100.0 * 6.0;
        [5.0, 3.0, 1.0].map(|k: f32| {
            let v = (h + k) % 6.0;
            ((1.0 - 0.7 * (v.min(4.0 - v)).clamp(0.0, 1.0)) * light * 255.0) as u8
        })
    })
}
fn text(s: &str) -> Value {
    s.into()
}
fn object(bytes: &[u8], list: &[(&str, &str)]) -> Object {
    let mut o = Object::new("lithophane").unwrap();
    o.set("picture", Value::Picture { name: "a.png".into(), stamp: stamp(bytes) }).unwrap();
    o.set("fine", text("0.5")).unwrap();
    list.iter().for_each(|(k, v)| o.set(k, match *v { "on" => Value::On(true), "off" => Value::On(false), v if v.starts_with('#') => Value::Color(v[1..].parse().unwrap()), v => text(v) }).unwrap());
    o
}
fn spools() -> Vec<Filament> {
    printing_colors(&filaments(), &[]).unwrap().1
}
fn run_with(bytes: &[u8], o: &Object) -> Evaluated {
    let mut d = Design { filaments: spools(), ..Default::default() };
    let step = d.add(Op::Object { object: o.clone() }, vec![Out::default()]);
    d.step_mut(step).unwrap().file = Some(FileBytes(Arc::new(bytes.to_vec())));
    d.fit_copies();
    Evaluator::default().run(&d)
}
fn run(bytes: &[u8], o: &Object) -> HashMap<String, TriMesh> {
    let e = run_with(bytes, o);
    assert!(e.problems.is_empty(), "{:?}", e.problems);
    let names = o.pieces(&vec![]).unwrap();
    e.bodies.iter().map(|b| (names[b.id.1 as usize].to_string(), world_trimesh(&b.placed()).unwrap())).collect()
}
fn problem(bytes: &[u8], list: &[(&str, &str)]) -> String {
    run_with(bytes, &object(bytes, list)).problems.into_values().next().expect("it should not work")
}
fn given<'a>(o: &'a Object, bytes: &'a [u8]) -> Given<'a> {
    let numbers: Vec<f64> = o.formulas().into_iter().map(|f| evaluate(f, &vec![]).unwrap()).collect();
    o.given(&numbers, Some(bytes)).unwrap().with(&spools())
}
/// How much of the way along a line is inside.
fn inside(m: &TriMesh, from: Vec3, way: Vec3) -> f64 {
    let mut at: Vec<f64> = m.tris.iter().filter_map(|t| {
        let [a, b, c] = t.map(|i| m.positions[i as usize].as_dvec3());
        let (o, d) = (from.as_dvec3(), way.as_dvec3());
        let n = (b - a).cross(c - a);
        let k = n.dot(d);
        if k.abs() < 1e-12 { return None; }
        let t = n.dot(a - o) / k;
        let p = o + d * t;
        [(a, b), (b, c), (c, a)].iter().all(|(a, b)| (*b - *a).cross(p - *a).dot(n) >= 0.0).then_some(t)
    }).collect();
    at.sort_by(f64::total_cmp);
    at.dedup_by(|a, b| (*a - *b).abs() < 1e-7);
    assert!(at.len() % 2 == 0, "open at {from}: {at:?}");
    at.chunks(2).map(|c| c[1] - c[0]).sum()
}
fn linear(v: u8) -> f64 {
    let v = v as f64 / 255.0;
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}
/// What a filament stops for each millimetre, by its color and what was measured.
fn stops(g: &Given, key: &str) -> [f64; 3] {
    let f = g.filament(key);
    let c = f.color.map(linear);
    let scatter = 3.0 * c.iter().copied().fold(1.0, f64::min);
    let own = c.map(|v| scatter - v.clamp(0.003, 0.97).ln());
    let most = own.iter().copied().fold(0.0, f64::max);
    own.map(|v| std::f64::consts::LN_2 / f.light.unwrap_or(usual_half(f.color)) * v / most)
}
/// Every edge belongs to exactly two triangles, not to four.
fn clean(m: &TriMesh) -> bool {
    let mut edges: HashMap<(u32, u32), i32> = HashMap::new();
    m.weld().1.iter().for_each(|t| (0..3).for_each(|k| *edges.entry((t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3]))).or_default() += 1));
    edges.values().all(|n| *n == 2)
}

#[test]
fn brightness_becomes_thickness() {
    // Black, grey with half of the light, and white.
    let bytes = png(90, 30, |x, _| [[0; 3], [188; 3], [255; 3]][x as usize / 30]);
    let o = object(&bytes, &[("width", "90"), ("frame", "0"), ("thin", "0.6"), ("thick", "3")]);
    let m = &run(&bytes, &o)["Picture"];
    let at = |x: f32| inside(m, Vec3::new(x, 0.03, -10.0), Vec3::Z);
    let half = usual_half([250, 250, 250]);
    let floor = 0.5f64.powf(2.4 / half);
    assert!((at(-30.0) - 3.0).abs() < 0.01 && (at(30.0) - 0.6).abs() < 0.01, "{} {}", at(-30.0), at(30.0));
    let light = 0.5f64.powf((at(0.0) - 0.6) / half);
    assert!((light - (floor + (1.0 - floor) * 0.5)).abs() < 0.01, "{light}");
    let s = m.bounds().size();
    assert!((s - Vec3::new(90.0, 30.0, 3.0)).abs().max_element() < 0.01, "{s}");
    assert!(m.bounds().min.z.abs() < 1e-4);
}

#[test]
fn the_light_through_the_bodies_is_the_picture() {
    let bytes = hues();
    for (name, more, limit) in [("cmy", vec![], 0.075), ("black", vec![("withBlack", "on"), ("layers", "4")], 0.085), ("smooth side", vec![("seen", "smooth")], 0.075)] {
        let mut list = vec![("kind", "color"), ("width", "120"), ("frame", "0")];
        list.extend(more);
        let o = object(&bytes, &list);
        let bodies = run(&bytes, &o);
        assert!(bodies.len() >= 4, "{name}");
        let g = given(&o, &bytes);
        let stops = |key: &str| stops(&g, key);
        let brightest = 0.2 + 0.2 + 0.1 * if name == "black" { 16.0 } else { 15.0 };
        let (mut sum, mut count) = (0.0, 0);
        for (x, y) in (0..12).flat_map(|x| (0..7).map(move |y| (x * 10 + 5, y * 11 + 5))) {
            let mut light = [1.0; 3];
            let u = (x as f32 + 0.53 - 60.0) * if name == "smooth side" { -1.0 } else { 1.0 };
            let from = Vec3::new(u, 40.0 - (y as f32 + 0.47), -10.0);
            for (piece, m) in &bodies {
                let key = piece.to_lowercase();
                let k = stops(if key == "picture" { "white" } else { &key });
                let mut thick = inside(m, from, Vec3::Z);
                if piece == "Picture" { thick -= brightest; }
                (0..3).for_each(|i| light[i] *= (-k[i] * thick).exp());
            }
            let p = image::load_from_memory(&bytes).unwrap().to_rgb8().get_pixel(x, y).0;
            // Compared the way screens store them, which is about how eyes see it.
            let miss: f64 = (0..3).map(|i| (light[i].clamp(0.0, 1.0).powf(1.0 / 2.2) - linear(p[i]).powf(1.0 / 2.2)).powi(2)).sum::<f64>().sqrt();
            sum += miss;
            count += 1;
        }
        println!("{name}: {:.4}", sum / count as f64);
        assert!(sum / (count as f64) < limit, "{name}: {}", sum / count as f64);
    }
}

#[test]
fn standing_colors_are_printed_lines() {
    let bytes = hues();
    let o = object(&bytes, &[("kind", "color"), ("pose", "standing"), ("width", "120"), ("frame", "0"), ("line", "0.5")]);
    let bodies = run(&bytes, &o);
    let g = given(&o, &bytes);
    // From front to back every color is one line thick, or not there.
    for key in ["Cyan", "Magenta", "Yellow"] {
        let m = &bodies[key];
        assert!((m.bounds().size().y - 0.5).abs() < 1e-3, "{key}");
        // It begins and ends where printed layers do.
        let off = m.positions.iter().map(|p| (p.z * 10.0 - (p.z * 10.0).round()).abs()).fold(0.0, f32::max);
        assert!(off < 0.25, "{key} is {off} off");
    }
    let picture = image::load_from_memory(&bytes).unwrap().to_rgb8();
    let (mut sum, mut count) = (0.0, 0);
    for (x, y) in (0..11).flat_map(|x| (0..6).map(move |y| (x * 10 + 5, y * 11 + 8))) {
        // The mean of a spot, as seen from some way off.
        let mut light = [0.0; 3];
        for (i, j) in (0..5).flat_map(|i| (0..16).map(move |j| (i, j))) {
            let from = Vec3::new(x as f32 - 60.0 - 0.33 + 0.32 * i as f32, -20.0, 80.0 - y as f32 - 0.77 + 0.1 * j as f32);
            let mut one = [1.0; 3];
            for (piece, m) in &bodies {
                let key = piece.to_lowercase();
                let k = stops(&g, if key == "picture" { "white" } else { &key });
                let thick = inside(m, from, Vec3::Y) - if key == "picture" { 2.5 } else { 0.0 };
                (0..3).for_each(|i| one[i] *= (-k[i] * thick).exp());
            }
            (0..3).for_each(|k| light[k] += one[k] / 80.0);
        }
        let p = picture.get_pixel(x, y).0;
        sum += (0..3).map(|i| (light[i].clamp(0.0, 1.0).powf(1.0 / 2.2) - linear(p[i]).powf(1.0 / 2.2)).powi(2)).sum::<f64>().sqrt();
        count += 1;
    }
    println!("standing: {:.4}", sum / count as f64);
    assert!(sum / (count as f64) < 0.12, "{}", sum / count as f64);
}

#[test]
fn every_shape_is_closed_and_nothing_overlaps() {
    let bytes = hues();
    let shapes: [&[(&str, &str)]; 8] = [
        &[("shape", "flat"), ("stand", "slot")],
        &[("shape", "flat"), ("pose", "standing"), ("stand", "foot")],
        &[("shape", "round"), ("bend", "150"), ("stand", "foot")],
        &[("shape", "round"), ("bend", "120"), ("bulge", "away"), ("seen", "smooth"), ("stand", "slot")],
        &[("shape", "ball"), ("bend", "80"), ("stand", "foot")],
        &[("shape", "ball"), ("bend", "60"), ("bulge", "away"), ("frame", "0")],
        &[("shape", "wave"), ("waves", "2"), ("stand", "slot")],
        &[("shape", "wave"), ("waves", "1.5"), ("seen", "smooth"), ("stand", "foot")],
    ];
    for shape in shapes {
        for look in [&[("kind", "white")][..], &[("kind", "color"), ("dot", "2"), ("fine", "0.8")], &[("kind", "color"), ("dot", "2"), ("fine", "0.8"), ("withBlack", "on"), ("frameColor", "#7"), ("withBlack", "off")]] {
            let list: Vec<_> = [("width", "80")].iter().chain(shape).chain(look).copied().collect();
            let o = object(&bytes, &list);
            let e = run_with(&bytes, &o);
            assert!(e.problems.is_empty(), "{list:?}: {:?}", e.problems);
            let mut low = f32::MAX;
            // Bending changes how much there is only a little.
            if look.len() > 1 && !shape.contains(&("stand", "foot")) && !shape.contains(&("stand", "slot")) || shape[0].1 == "round" {
                let flat = run_with(&bytes, &object(&bytes, &list.iter().copied().filter(|l| !["shape", "stand", "bulge", "seen"].contains(&l.0)).chain([("pose", "standing")]).collect::<Vec<_>>()));
                for i in 1..4.min(flat.bodies.len()) {
                    let [a, b] = [&e, &flat].map(|e| e.bodies[i].part.trimesh().unwrap().volume());
                    assert!((a / b - 1.0).abs() < 0.25, "{list:?} {i}: {a} {b}");
                }
            }
            for (i, b) in e.bodies.iter().enumerate() {
                let m = b.part.trimesh().unwrap();
                assert!(m.is_watertight() && m.volume() > 0.0, "{list:?} {i}");
                low = low.min(m.bounds().min.z);
                // Bent layers can fall together at a corner, which slicers accept.
                if shape[0].1 == "flat" {
                    assert!(clean(&m), "{list:?}: body {i} meets itself along a line");
                }
                for c in &e.bodies[..i] {
                    let both = combine(Combine::Intersect, &[(b.placed(), false), (c.placed(), false)]);
                    let shared = both.map_or(0.0, |p| p.volume());
                    if shared.abs() > 0.01 { println!("{:?} {i} {}: {shared:.3} of {:.0}", &list[1..4], c.id.1, m.volume()); }
                    assert!(shared.abs() < 0.2, "{list:?}: {i} and {} share {shared} mm³", c.id.1);
                }
            }
            assert!(low.abs() < 0.02, "{list:?} begins at {low}");
        }
    }
}

#[test]
fn it_is_seen_the_right_way_round() {
    // Dark at the upper left.
    let bytes = png(40, 40, |x, y| if x < 15 && y < 15 { [0; 3] } else { [255; 3] });
    for (list, from) in [
        (vec![("pose", "standing")], -1.0),
        (vec![("pose", "standing"), ("seen", "smooth")], -1.0),
        (vec![("shape", "round"), ("bend", "40")], -1.0),
        (vec![("shape", "round"), ("bend", "40"), ("bulge", "away")], -1.0),
        (vec![("shape", "round"), ("bend", "40"), ("seen", "smooth")], -1.0),
        (vec![("shape", "wave"), ("waves", "1"), ("waveDeep", "4"), ("seen", "smooth")], -1.0),
        (vec![("shape", "ball"), ("bend", "40"), ("bulge", "away"), ("seen", "smooth")], -1.0),
    ] {
        let mut all = vec![("width", "60"), ("frame", "0")];
        all.extend(&list);
        let o = object(&bytes, &all);
        let m = &run(&bytes, &o)["Picture"];
        let high = m.bounds().size().z;
        let at = |x: f32, z: f32| inside(m, Vec3::new(x, from * 100.0, m.bounds().min.z + high * z), Vec3::Y);
        let (dark, right, under) = (at(-19.0, 0.8), at(19.0, 0.8), at(-19.0, 0.2));
        assert!(dark > 2.0 * right && dark > 2.0 * under, "{list:?}: {dark} {right} {under}");
        // The picture in the panel is the same.
        let look = litho::look(&given(&o, &bytes), 10_000).unwrap();
        let [w, h] = look.count;
        assert!(look.dots[h / 6 * w + w / 6][0] < 120 && look.dots[h / 6 * w + w * 5 / 6][0] > 250 && look.dots[h * 5 / 6 * w + w / 6][0] > 250, "{list:?}");
        // The lit surface lies on the body.
        let (a, b) = (m.bounds(), ekcad_core::mesh::Aabb::of(look.surface.iter().copied()));
        assert!((a.min - b.min).max_element() < 2.6 && (b.max - a.max).max_element() < 2.6 && (a.size() - b.size()).max_element() < 3.2, "{list:?}: {a:?} {b:?}");
    }
    // Which way the curve bulges is what was asked for, from either side.
    for seen in ["relief", "smooth"] {
        for (bulge, sign) in [("toward", 1.0), ("away", -1.0)] {
            let o = object(&bytes, &[("width", "60"), ("shape", "round"), ("bend", "120"), ("bulge", bulge), ("seen", seen)]);
            let m = &run(&bytes, &o)["Picture"];
            let (mut middle, mut side) = (f32::MAX, f32::MAX);
            m.positions.iter().for_each(|p| if p.x.abs() < 3.0 { middle = middle.min(p.y) } else if p.x.abs() > 20.0 { side = side.min(p.y) });
            assert!((side - middle) * sign > 5.0, "{seen} {bulge}: {middle} {side}");
        }
    }
}

#[test]
fn crop_turn_and_tones() {
    let bytes = png(80, 40, |x, y| [(x * 3) as u8, (y * 6) as u8, 120]);
    let size = |list: &[(&str, &str)]| litho::look(&given(&object(&bytes, list), &bytes), 5000).unwrap().size;
    assert_eq!(size(&[("width", "80"), ("frame", "0")]), [80.0, 40.0]);
    assert_eq!(size(&[("width", "80"), ("frame", "0"), ("left", "25"), ("right", "25")]), [80.0, 80.0]);
    assert_eq!(size(&[("width", "80"), ("frame", "0"), ("turn", "90")]), [80.0, 160.0]);
    assert_eq!(size(&[("width", "86"), ("frame", "3")]), [86.0, 46.0]);
    let mean = |list: &[(&str, &str)]| {
        let l = litho::look(&given(&object(&bytes, list), &bytes), 5000).unwrap();
        l.dots.iter().map(|d| d[1] as f64).sum::<f64>() / l.dots.len() as f64
    };
    let plain = mean(&[]);
    assert!(mean(&[("brightness", "40")]) > plain + 20.0 && mean(&[("brightness", "-40")]) < plain - 20.0);
    assert!((mean(&[("contrast", "-100")]) - 128.0).abs() < 25.0);
    // A photo that was taken sideways stands upright.
    let mut jpg = std::io::Cursor::new(Vec::new());
    image::load_from_memory(&bytes).unwrap().write_to(&mut jpg, image::ImageFormat::Jpeg).unwrap();
    let mut jpg = jpg.into_inner();
    let exif: &[u8] = &[0xFF, 0xE1, 0, 34, b'E', b'x', b'i', b'f', 0, 0, b'M', b'M', 0, 42, 0, 0, 0, 8, 0, 1, 1, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0, 0, 0, 0, 0];
    jpg.splice(2..2, exif.iter().copied());
    let o = object(&jpg, &[("width", "80"), ("frame", "0")]);
    assert_eq!(litho::look(&given(&o, &jpg), 5000).unwrap().size, [80.0, 160.0]);
}

#[test]
fn wrong_settings_say_what_is_wrong() {
    let bytes = hues();
    assert!(problem(&bytes, &[("frame", "48"), ("width", "100")]).contains("no room"));
    assert!(problem(&bytes, &[("left", "60"), ("right", "40")]).contains("Nothing is left"));
    assert!(problem(&bytes, &[("thin", "3"), ("thick", "3")]).contains("0.2 mm"));
    assert!(problem(&bytes, &[("kind", "color"), ("cover", "2"), ("relief", "1")]).contains("more than"));
    assert!(problem(&bytes, &[("kind", "color"), ("cyan", "#6")]).contains("same filament"));
    assert!(problem(&bytes, &[("shape", "round"), ("bend", "300"), ("width", "30")]).contains("too much"));
    assert!(problem(&bytes, &[("shape", "ball"), ("bend", "200")]).contains("150°"));
    assert!(problem(&bytes, &[("shape", "wave"), ("waves", "12"), ("waveDeep", "40")]).contains("too tight"));
    assert!(problem(&bytes, &[("shape", "ball"), ("bend", "60"), ("stand", "slot")]).contains("foot"));
    assert!(problem(b"nonsense", &[]).contains("could not be read"));
    let o = Object::new("lithophane").unwrap();
    assert!(run_with(&bytes, &o).problems.into_values().next().unwrap().contains("Choose a picture"));
}

#[test]
fn a_measured_filament_changes_the_thickness() {
    let bytes = png(20, 20, |_, _| [150; 3]);
    let o = object(&bytes, &[("width", "40"), ("frame", "0")]);
    let mut d = Design::default();
    let step = d.add(Op::Object { object: o }, vec![Out::default()]);
    d.step_mut(step).unwrap().file = Some(FileBytes(Arc::new(bytes)));
    let mut e = Evaluator::default();
    let thick = |e: &mut Evaluator, d: &Design| e.run(d).bodies[0].part.bounds.size().z;
    let before = thick(&mut e, &d);
    d.filaments = filaments();
    d.filaments[6].light = Some(1.4);
    let after = thick(&mut e, &d);
    assert!(after > before + 0.2, "{before} {after}");
}

#[test]
fn the_card_measures_what_it_says() {
    let mut o = Object::new("lithoCard").unwrap();
    let read = |o: &Object| {
        let numbers: Vec<f64> = o.formulas().into_iter().map(|f| evaluate(f, &vec![]).unwrap()).collect();
        litho::reading(&o.given(&numbers, None).unwrap().with(&spools()))
    };
    // Two halves are a quarter of the light, which a screen shows as 137.
    let r = read(&o);
    assert_eq!((r.spool, r.tint, r.half), (6, [137; 3], 0.15));
    o.set("kind", text("color")).unwrap();
    o.set("spool", Value::Color(3)).unwrap();
    let r = read(&o);
    assert!((r.half - 0.1 / 6.0).abs() < 1e-9 && r.tint[0] < 40 && r.tint[2] > 150 && r.tint[1] > r.tint[0], "{r:?}");
    let e = run_with(&[], &o);
    assert_eq!(e.bodies.len(), 2, "{:?}", e.problems);
    assert!((e.bodies[1].part.bounds.max.z - 1.4).abs() < 1e-4 && e.bodies.iter().all(|b| b.part.trimesh().unwrap().is_watertight()));
    o.set("spool", Value::Color(6)).unwrap();
    assert!(run_with(&[], &o).problems.into_values().next().unwrap().contains("must be white"));
}

#[test]
fn colors_find_their_places() {
    // Blue, red and yellow give way if nothing has them.
    let (at, all, new) = printing_colors(&filaments(), &[]).unwrap();
    assert_eq!((at, new), ([3, 1, 2], vec!["Cyan", "Magenta", "Yellow"]));
    assert!(all[3].name == "Cyan" && all[3].light.is_none() && usual_half(all[3].color) == 0.053 && all[6].name == "White");
    // The second time they are there already.
    let (again, same, new) = printing_colors(&all, &[1, 2, 3]).unwrap();
    assert!(again == at && same == all && new.is_empty());
    // What is in use stays.
    let (at, all, _) = printing_colors(&filaments(), &[1, 3]).unwrap();
    assert!(!at.contains(&1) && !at.contains(&3) && all[1].name == "Red" && all[3].name == "Blue");
    assert!(printing_colors(&filaments(), &[1, 2, 3, 4]).is_err());
}

#[test]
fn a_large_picture_is_quick_enough() {
    let bytes = png(900, 700, |x, y| [(x / 4) as u8, (y / 3) as u8, ((x + y) / 7) as u8]);
    for kind in ["white", "color"] {
        let o = object(&bytes, &[("width", "200"), ("kind", kind), ("fine", "0.2")]);
        let start = std::time::Instant::now();
        let e = run_with(&bytes, &o);
        let time = start.elapsed().as_secs_f64();
        println!("{kind}: {time:.2} s, {} triangles", e.bodies.iter().map(|b| b.part.tris.len()).sum::<usize>());
        let start = std::time::Instant::now();
        litho::look(&given(&o, &bytes), 60_000).unwrap();
        println!("  preview {:.0} ms", start.elapsed().as_secs_f64() * 1000.0);
        assert!(e.problems.is_empty() && time < 30.0);
        assert!(e.notes.values().next().unwrap().contains("one point every"));
    }
}

#[test]
fn the_stand_fits_and_is_free() {
    let bytes = hues();
    let list = [("kind", "color"), ("shape", "flat"), ("pose", "lying"), ("stand", "slot"), ("frame", "15"), ("fine", "1"), ("dot", "2")];
    let mut o = object(&bytes, &list);
    o.set("frameColor", Value::Color(7)).unwrap();
    let e = run_with(&bytes, &o);
    let names = o.pieces(&vec![]).unwrap();
    let piece = |n: &str| e.bodies.iter().find(|b| names[b.id.1 as usize] == n).unwrap().part.bounds;
    assert!(piece("Frame").min.y - piece("Stand").max.y > 9.0);
    // A picture that is thicker than its frame still goes in.
    let slot = |thick: &str| {
        let e = run_with(&bytes, &object(&bytes, &[("thick", thick), ("pose", "standing"), ("stand", "slot"), ("frame", "2"), ("fine", "1")]));
        assert!(e.notes.values().any(|n| n.contains("hides the lowest 4 mm")), "{:?}", e.notes);
        e.bodies.iter().find(|b| b.id.1 == 6).unwrap().part.bounds.size().y
    };
    assert!((slot("8") - slot("3") - 4.0).abs() < 0.01);
}
