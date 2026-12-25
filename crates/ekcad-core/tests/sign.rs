use ekcad_core::design::{BodyId, Design, On, Op, Out};
use ekcad_core::eval::{Evaluated, Evaluator};
use ekcad_core::geom::Placement;
use ekcad_core::import::{add_to, read};
use ekcad_core::outline::Outline;
use ekcad_core::planar::{Loops, area, split};
use ekcad_core::sign::*;
use ekcad_core::sketch::{Form, Sketch};
use ekcad_core::trace::picture;
use glam::DVec2;
use std::collections::HashMap;

fn square(x: f64, y: f64, s: f64) -> Loops {
    vec![[(x, y), (x + s, y), (x + s, y + s), (x, y + s)].map(|(x, y)| DVec2::new(x, y)).to_vec()]
}
fn art(sign: &mut Sign, source: Source, x: f64, y: f64) -> u32 {
    let id = sign.number();
    let look = Look { height: Some(Height::Mm(1.0)), ..Default::default() };
    sign.art.push(Art { id, name: "Art".into(), source, at: DVec2::new(x, y), turn: 0.0, scale: 1.0, look });
    id
}
fn basic(kind: BasicKind, width: f64, height: f64) -> Source {
    Source::Basic(Basic { kind, width, height, corner: 0.0, sides: 5 })
}
fn text(t: &str) -> Source {
    Source::Text(Lettering { text: t.into(), ..Default::default() })
}
fn plate(sign: &mut Sign, w: f64, h: f64) {
    sign.plate = Plate { kind: PlateKind::Rectangle, fit: false, width: w, height: h, ..Default::default() };
}
fn volume(sign: &Sign) -> f64 {
    let (_, bodies, _) = build(sign, &HashMap::new()).unwrap();
    bodies.iter().for_each(|b| assert!(b.is_watertight()));
    bodies.iter().map(|b| b.volume()).sum()
}
fn close(a: f64, b: f64, by: f64) {
    assert!((a - b).abs() <= by, "{a} is not {b}");
}
fn run(d: &Design) -> Evaluated {
    let e = Evaluator::default().run(d);
    assert!(e.problems.is_empty(), "{:?}", e.problems);
    e
}

#[test]
fn overlapping_areas_split_without_gaps() {
    // Four squares, two of them overlapping, one sharing a side, one inside another.
    let areas = [square(0.0, 0.0, 10.0), square(5.0, 5.0, 10.0), square(10.0, -5.0, 10.0), square(1.0, 1.0, 2.0)];
    let plan = split(&areas);
    let of = |n: usize| plan.cells.iter().filter(|c| c.label == n).map(|c| c.area).sum::<f64>();
    close(of(0), 100.0 - 25.0 - 4.0, 1e-6);
    close(of(1), 100.0, 1e-6);
    close(of(2), 100.0, 1e-6);
    close(of(3), 4.0, 1e-6);
    // Every border is walked from both sides, except along the outside.
    let outside = plan.left.keys().filter(|(a, b)| !plan.left.contains_key(&(*b, *a))).count();
    assert!(outside < plan.left.len());
    // Many slanted shapes at once: what they cover together stays the same.
    let turned = |k: usize| -> Loops {
        let a = DVec2::from_angle(k as f64 * 0.7);
        square(-3.0, -2.0, 7.0).into_iter().map(|l| l.into_iter().map(|p| a.rotate(p) + DVec2::new((k % 9) as f64 * 3.3, (k / 9) as f64 * 3.1)).collect()).collect()
    };
    let many: Vec<Loops> = (0..90).map(turned).collect();
    let whole = ekcad_core::planar::section(&many.iter().flatten().cloned().collect()).area();
    let plan = split(&many);
    close(plan.cells.iter().map(|c| c.area).sum(), whole, 0.02);
    for c in 0..plan.cells.len() {
        close(plan.loops(c).iter().map(|l| area(l)).sum(), plan.cells[c].area, 1e-6);
    }
}

#[test]
fn heights_are_exact_and_the_body_is_closed() {
    let mut s = Sign::default();
    plate(&mut s, 60.0, 40.0);
    let a = art(&mut s, basic(BasicKind::Rectangle, 10.0, 10.0), -15.0, 0.0);
    let b = art(&mut s, basic(BasicKind::Rectangle, 10.0, 10.0), -5.0, 0.0);
    let base = 60.0 * 40.0 * 2.0;
    close(volume(&s), base + 200.0, 0.01);
    // Raised, recessed and cut through, side by side.
    s.set_look(Spot(a, 0, 0), |l| l.height = Some(Height::Mm(3.0)));
    s.set_look(Spot(b, 0, 0), |l| l.height = Some(Height::Mm(-1.0)));
    close(volume(&s), base + 300.0 - 100.0, 0.01);
    s.set_look(Spot(b, 0, 0), |l| l.height = Some(Height::Through));
    close(volume(&s), base + 300.0 - 200.0, 0.01);
    // Heights go to whole layers unless told otherwise.
    s.set_look(Spot(a, 0, 0), |l| l.height = Some(Height::Mm(1.09)));
    close(volume(&s), base + 100.0 - 200.0, 0.01);
    s.snap = false;
    close(volume(&s), base + 109.0 - 200.0, 0.01);
    s.snap = true;
    // A saved height changes everything that uses it.
    s.levels.push(Level { id: 9, name: "High".into(), height: 2.0 });
    for spot in [Spot(a, 0, 0), Spot(b, 0, 0)] {
        s.set_look(spot, |l| l.height = Some(Height::Level(9)));
    }
    close(volume(&s), base + 400.0, 0.01);
    s.levels[0].height = 1.6;
    close(volume(&s), base + 320.0, 0.01);
    // A border of its own height.
    s.plate.border = 2.0;
    s.plate.border_height = 1.0;
    close(volume(&s), base + 320.0 + (60.0 * 40.0 - 56.0 * 36.0), 0.01);
    // Colours reach the triangles.
    s.set_look(Spot(a, 0, 0), |l| l.color = Some(1));
    let (layout, bodies, _) = build(&s, &HashMap::new()).unwrap();
    assert!(bodies[0].colors.contains(&ekcad_core::color::rgba(1)));
    assert_eq!(layout.segments.iter().find(|x| x.spot == Spot(a, 0, 0)).unwrap().color, 1);
}

#[test]
fn letters_become_segments() {
    let mut s = Sign::default();
    let id = art(&mut s, text("BiO"), 0.0, 0.0);
    let (layout, bodies, _) = build(&s, &HashMap::new()).unwrap();
    assert!(bodies[0].is_watertight());
    // The i has two parts. The B has two eyes and the O one, which belong to the plate.
    assert_eq!(layout.segments.iter().filter(|x| x.spot.0 == id).count(), 4);
    assert_eq!(layout.segments.iter().filter(|x| x.spot.0 == 0).count(), 4);
    assert!(layout.segments.iter().all(|x| ekcad_core::planar::inside(x.center, &x.loops)));
    // A capital is as high as it says.
    let b = layout.segments.iter().find(|x| x.spot == Spot(id, 0, 0)).unwrap();
    let y = |f: fn(f64, f64) -> f64, from: f64| b.loops.iter().flatten().map(|p| p.y).fold(from, f);
    close(y(f64::max, -1e9) - y(f64::min, 1e9), 12.0, 0.05);
    // Around a bend the letters lean outward, and the middle stays on top.
    let Source::Text(t) = &mut s.art[0].source else { unreachable!() };
    (t.text, t.bend) = ("CURVED".into(), 180.0);
    let bent = build(&s, &HashMap::new()).unwrap();
    assert!(bent.1[0].is_watertight());
    let size = bent.0.bounds[1] - bent.0.bounds[0];
    assert!(size.y > 30.0, "{size}");
    // Every font on this Mac can be asked for by its full name.
    let fonts = ekcad_core::font::names();
    assert!(fonts.len() > 50 && fonts.iter().any(|f| f == "Arial Bold"), "{}", fonts.len());
    for f in fonts.iter().step_by(fonts.len() / 12) {
        let Source::Text(t) = &mut s.art[0].source else { unreachable!() };
        (t.text, t.bend, t.font) = ("A1".into(), 0.0, f.clone());
        match build(&s, &HashMap::new()) {
            Ok(b) => assert!(b.1[0].is_watertight(), "{f}"),
            Err(e) => assert!(e.contains("has no letter"), "{f}: {e}"),
        }
    }
}

#[test]
fn edges_stay_closed_and_take_material_away() {
    for edge in [Edge::Chamfer(0.4), Edge::Round(0.4)] {
        let mut s = Sign::default();
        plate(&mut s, 60.0, 40.0);
        art(&mut s, basic(BasicKind::Rectangle, 10.0, 10.0), 0.0, 0.0);
        let plain = volume(&s);
        s.art[0].look.edge = Some(edge);
        let less = plain - volume(&s);
        // Along 40 mm of edge, a little less at the corners.
        let cut = if let Edge::Chamfer(_) = edge { 0.08 } else { 0.16 * (1.0 - std::f64::consts::FRAC_PI_4) };
        close(less, cut * 40.0, 0.25);
        s.plate.edge = edge;
        close(plain - volume(&s) - less, cut * 200.0, 0.8);
        s.plate.border = 3.0;
        s.plate.border_edge = edge;
        s.art[0].source = text("Sign ß&");
        volume(&s);
    }
}

#[test]
fn places_that_are_too_thin_are_found() {
    let mut s = Sign::default();
    plate(&mut s, 60.0, 40.0);
    art(&mut s, basic(BasicKind::Rectangle, 10.0, 0.3), 0.0, 10.0);
    art(&mut s, basic(BasicKind::Rectangle, 10.0, 5.0), 0.0, 0.0);
    let l = build(&s, &HashMap::new()).unwrap().0;
    assert_eq!(l.thin.len(), 1);
    assert!(l.warnings[0].starts_with("1 stroke is narrower"), "{:?}", l.warnings);
    // Two bars close together leave a gap instead.
    s.art[0].source = basic(BasicKind::Rectangle, 10.0, 5.0);
    s.art[0].at = DVec2::new(0.0, 5.2);
    let l = build(&s, &HashMap::new()).unwrap().0;
    assert!(l.warnings.iter().any(|w| w.starts_with("1 gap is narrower")), "{:?}", l.warnings);
    // Pointed shapes are fine.
    s.art.truncate(1);
    s.art[0].source = basic(BasicKind::Star, 20.0, 20.0);
    assert!(build(&s, &HashMap::new()).unwrap().0.thin.is_empty());
}

#[test]
fn colors_in_the_same_layers_are_counted() {
    let mut s = Sign::default();
    plate(&mut s, 60.0, 40.0);
    let a = art(&mut s, basic(BasicKind::Rectangle, 10.0, 10.0), -10.0, 0.0);
    let b = art(&mut s, basic(BasicKind::Rectangle, 10.0, 10.0), 10.0, 0.0);
    s.set_look(Spot(a, 0, 0), |l| l.color = Some(1));
    s.set_look(Spot(b, 0, 0), |l| (l.color, l.height) = (Some(3), Some(Height::Mm(2.0))));
    let mixed = build(&s, &HashMap::new()).unwrap().0;
    assert!(mixed.mixed >= 5 && mixed.warnings.iter().any(|w| w.contains("filament changes")), "{:?}", mixed.warnings);
    s.bands = true;
    let one = build(&s, &HashMap::new()).unwrap();
    assert_eq!((one.0.mixed, one.0.changes), (0, 2));
    assert!(one.1[0].is_watertight());
    // The lower part of the tall one now has the colour of the low one.
    let red = ekcad_core::color::rgba(1);
    assert!(one.1[0].positions.iter().zip(&one.1[0].colors).any(|(p, c)| *c == red && p.x > 4.0));
}

#[test]
fn mounting_and_inlays() {
    let mut s = Sign::default();
    plate(&mut s, 60.0, 40.0);
    s.plate.thickness = 4.0;
    art(&mut s, basic(BasicKind::Star, 15.0, 15.0), 0.0, 0.0);
    let plain = volume(&s);
    let add = |s: &mut Sign, kind, x: f64, y: f64, size, more| s.mounts.push(Mount { id: 1, kind, at: DVec2::new(x, y), size, more });
    add(&mut s, MountKind::Screw, -25.0, 15.0, 4.0, 0.0);
    close(plain - volume(&s), std::f64::consts::PI * 4.0 * 4.0, 0.3);
    s.mounts.clear();
    add(&mut s, MountKind::Magnet, 20.0, 0.0, 6.0, 2.0);
    close(plain - volume(&s), std::f64::consts::PI * 9.0 * 2.0, 0.3);
    add(&mut s, MountKind::Screw, -25.0, 15.0, 4.0, 8.0);
    add(&mut s, MountKind::Keyhole, 0.0, 8.0, 4.0, 8.0);
    add(&mut s, MountKind::Ring, 0.0, 22.0, 4.0, 2.0);
    let v = volume(&s);
    assert!(v < plain && v > plain * 0.8);
    // Screw holes through artwork that touches itself at a corner.
    let c = art(&mut s, basic(BasicKind::Rectangle, 10.0, 10.0), 20.0, -10.0);
    let d = art(&mut s, basic(BasicKind::Rectangle, 10.0, 10.0), 10.0, -20.0);
    assert!(c != d);
    volume(&s);

    s.mounts.clear();
    s.art.truncate(1);
    s.inlay = Some(Inlay { clearance: 0.1, depth: 1.0 });
    let (_, bodies, places) = build(&s, &HashMap::new()).unwrap();
    assert_eq!((bodies.len(), places.len()), (2, 2));
    assert!(bodies.iter().all(|b| b.is_watertight()));
    let star = (plain - 60.0 * 40.0 * 4.0) / 1.0;
    close(bodies[0].volume(), 60.0 * 40.0 * 4.0 - star, 0.1);
    // The piece is a little smaller than its pocket, and as high as both parts.
    assert!(bodies[1].volume() < star * 2.0 && bodies[1].volume() > star * 1.6);
}

const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40">
<rect x="0" y="0" width="60" height="40" fill="#2050d0"/>
<g transform="translate(20 20)"><circle r="10" fill="#d02020"/></g>
<path d="M40 10 h10 v10 h-10 z M42 12 v6 h6 v-6 z" fill="#ffffff" fill-rule="evenodd"/>
<path d="M5 35 C 20 25 40 45 55 35" fill="none" stroke="black" stroke-width="2"/>
<text x="38" y="32" font-family="Arial" font-size="6">Hi</text>
</svg>"##;

#[test]
fn an_svg_becomes_a_sign() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.svg");
    std::fs::write(&path, SVG).unwrap();
    let import = read(&path).unwrap();
    assert_eq!(import.notes, Vec::<String>::new());
    assert!(import.items.len() >= 5, "{}", import.items.len());
    let sizes: Vec<f64> = import.items.iter().map(|i| i.loops.iter().map(|l| area(l)).sum()).collect();
    close(sizes[0], 2400.0, 0.01);
    close(sizes[1], std::f64::consts::PI * 100.0, 0.7);
    close(sizes[2], 64.0, 0.01);
    let mut sketch = Sketch::default();
    let before = sketch.curves.0.len();
    add_to(&mut sketch, &import).unwrap();
    // The circle is a real circle again, and lines are lines.
    let circles: Vec<f64> = sketch.curves.iter().filter_map(|c| if let Form::Circle { radius, .. } = c.1.form { Some(radius) } else { None }).collect();
    assert!(circles.iter().any(|r| (r - 10.0).abs() < 0.01), "{circles:?}");
    assert!(sketch.curves.0.len() > before + 12);
    assert!(Outline::new(&sketch).regions.len() >= 4);

    let mut s = Sign::default();
    s.plate.kind = PlateKind::Outline;
    let id = art(&mut s, Source::Import(imported(import, None, &[])), 0.0, 0.0);
    let (layout, bodies, _) = build(&s, &HashMap::new()).unwrap();
    assert!(bodies[0].is_watertight());
    let color = |n: u32| layout.segments.iter().find(|x| x.spot == Spot(id, n, 0)).unwrap().color;
    assert_eq!([color(0), color(1), color(2), color(3)], [3, 1, 6, 7]);
    // Written and read back it is the same drawing.
    let text = serde_json::to_string(&s).unwrap();
    let back: Sign = serde_json::from_str(&text).unwrap();
    close(volume(&back), volume(&s), 0.1);
}

#[test]
fn a_dxf_becomes_a_sketch() {
    // A slot as one line with bulges, a hole in it from two arcs, and a turned block.
    let dxf = "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n5\n0\nENDSEC\n0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n2\nB\n10\n0\n20\n0\n0\nLINE\n10\n0\n20\n0\n11\n1\n21\n0\n0\nLINE\n10\n1\n20\n0\n11\n0\n21\n1\n0\nLINE\n10\n0\n20\n1\n11\n0\n21\n0\n0\nENDBLK\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nLWPOLYLINE\n90\n4\n70\n1\n10\n-2\n20\n-1\n10\n2\n20\n-1\n42\n1\n10\n2\n20\n1\n10\n-2\n20\n1\n42\n1\n0\nARC\n10\n0\n20\n0\n40\n0.5\n50\n0\n51\n180\n0\nARC\n10\n0\n20\n0\n40\n0.5\n50\n180\n51\n360\n0\nINSERT\n2\nB\n10\n6\n20\n0\n50\n90\n0\nMTEXT\n1\nHello\n0\nENDSEC\n0\nEOF\n";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.dxf");
    std::fs::write(&path, dxf).unwrap();
    let d = read(&path).unwrap();
    assert_eq!(d.notes, ["Left out: 1 mtext."]);
    // Centimetres in the file, millimetres here.
    let total: f64 = d.items.iter().flat_map(|i| &i.loops).map(|l| area(l)).sum();
    close(total, (8.0 + std::f64::consts::PI - std::f64::consts::PI * 0.25 + 0.5) * 100.0, 1.5);
    let mut s = Sketch::default();
    add_to(&mut s, &d).unwrap();
    let round = s.curves.iter().filter(|c| c.1.form.is_round()).count();
    assert_eq!((round, s.curves.0.len() - 2), (4, 9));
}

#[test]
fn a_picture_is_traced_into_areas_that_fit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.png");
    // A red disc and a blue triangle on white, with soft edges.
    let img = image::RgbImage::from_fn(300, 200, |x, y| {
        let (x, y) = (x as f32, y as f32);
        let disc = (60.0 - ((x - 100.0).powi(2) + (y - 100.0).powi(2)).sqrt()).clamp(0.0, 1.0);
        let tri = (y - 60.0 - (x - 230.0).abs() * 1.5).clamp(0.0, 1.0) * (150.0 - y).clamp(0.0, 1.0);
        let mix = |a: f32, b: f32, c: f32| ((255.0 * (1.0 - disc - tri).max(0.0) + a * disc + b * tri) * c) as u8;
        image::Rgb([mix(220.0, 30.0, 1.0), mix(40.0, 60.0, 1.0), mix(40.0, 200.0, 1.0)])
    });
    img.save(&path).unwrap();
    let all = picture(&path, 3, false).unwrap();
    let mm = 80.0 / 300.0;
    let total: f64 = all.items.iter().flat_map(|i| &i.loops).map(|l| area(l)).sum();
    close(total, 80.0 * 200.0 * mm, 0.01);
    assert_eq!(all.items.len(), 3);
    let front = picture(&path, 3, true).unwrap();
    assert_eq!(front.items.len(), 2);
    let disc: f64 = front.items[0].loops.iter().map(|l| area(l)).sum();
    // The soft edge is halfway at 59.5 dots.
    close(disc, std::f64::consts::PI * (59.5f64 * mm).powi(2), 4.0);
    let mut s = Sign::default();
    art(&mut s, Source::Import(imported(all, None, &[])), 0.0, 0.0);
    volume(&s);
}

#[test]
fn signs_live_in_the_design() {
    let mut d = Design::default();
    let mut sketch = Sketch::default();
    let c = sketch.point(DVec2::ZERO);
    sketch.curve(Form::Circle { center: c, radius: 8.0 });
    sketch.curve(Form::Circle { center: c, radius: 4.0 });
    let step = d.add(Op::Sketch { name: "S".into(), hidden: true, on: On::Plane(Placement::default()), sketch }, vec![]);
    let mut sign = Sign::default();
    art(&mut sign, Source::Sketch { step }, 0.0, 0.0);
    art(&mut sign, text("A"), 20.0, 0.0);
    let id = d.add(Op::Sign { sign }, vec![Out::default()]);
    let e = run(&d);
    let body = e.body(BodyId(id, 0)).unwrap();
    assert_eq!(e.signs[&id].segments.iter().filter(|s| s.spot.0 == 1).count(), 1);
    let ring = e.signs[&id].segments.iter().find(|s| s.spot.0 == 1).unwrap();
    close(ring.area, std::f64::consts::PI * (64.0 - 16.0), 0.4);
    assert!(body.part.trimesh().unwrap().is_watertight());

    // It is saved, copied and combined like any other body.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.ekcad");
    ekcad_core::file::save(&path, &d, &HashMap::new()).unwrap();
    let (mut back, last) = ekcad_core::file::load(&path).unwrap();
    let e = Evaluator::with(last).run(&back);
    assert!(e.problems.is_empty() && e.signs.contains_key(&id));
    let copy = back.duplicate(&[BodyId(id, 0)]);
    assert_eq!(copy.len(), 1);
    run(&back);
    // Without its sketch the sign keeps the rest.
    d.remove_step(step);
    let Some(Op::Sign { sign }) = d.step(id).map(|s| &s.op) else { panic!("the sign is gone") };
    assert_eq!(sign.art.len(), 1);
    run(&d);
}
