//! Cells with bars between them, on faces and in areas of sketches.

use ekcad_core::design::{BodyId, Design, On, Op, Out, StepId};
use ekcad_core::eval::{Evaluated, Evaluator};
use ekcad_core::feature::{EXACT, Form, Join, Profile};
use ekcad_core::geom::{FaceRef, Part, Placement};
use ekcad_core::mesh::TriMesh;
use ekcad_core::outline::{Loops, Outline, Seg};
use ekcad_core::patch::{Mark, UNEVEN};
use ekcad_core::planar::{self, grow, section};
use ekcad_core::shape::{Kind, Shape};
use ekcad_core::sketch::{Form as Curve, Sketch};
use ekcad_core::voronoi::{Cells, Pattern, Settings, Source, build};
use glam::{DVec2, DVec3, Vec3};
use std::f64::consts::PI;
use std::time::Instant;

fn v(x: f64, y: f64) -> DVec2 {
    DVec2::new(x, y)
}
fn polygon(p: &[DVec2]) -> Vec<Seg> {
    (0..p.len()).map(|i| Seg::Line { a: p[i], b: p[(i + 1) % p.len()] }).collect()
}
fn plate(w: f64, h: f64) -> Loops {
    Loops { outer: polygon(&[v(0.0, 0.0), v(w, 0.0), v(w, h), v(0.0, h)]), holes: vec![] }
}
fn hole(at: DVec2, r: f64) -> Vec<Seg> {
    vec![Seg::circle(at, r).reversed()]
}
fn usual() -> Settings {
    Settings { size: 8.0, bars: 1.2, edge: 2.0, round: 0.3, even: 2, variation: 1 }
}
fn flat(l: &[Seg]) -> Vec<DVec2> {
    let mut p: Vec<DVec2> = l.iter().flat_map(|g| (0..240).map(|i| g.point(i as f64 / 240.0)).collect::<Vec<_>>()).collect();
    p.dedup_by(|a, b| a.distance(*b) < 1e-9);
    p
}
fn lines(l: &Loops) -> planar::Loops {
    std::iter::once(&l.outer).chain(&l.holes).map(|l| flat(l)).collect()
}
fn size(l: &Loops) -> f64 {
    lines(l).iter().map(|l| planar::area(l)).sum()
}
/// What has to be true for every pattern.
fn check(area: &Loops, s: &Settings, what: &str) -> Pattern {
    let p = build(std::slice::from_ref(area), s).unwrap_or_else(|e| panic!("{what}: {e}"));
    assert_eq!(p.bars.len(), 1, "{what}");
    assert!(!p.cells.is_empty(), "{what}");
    let bars = section(&lines(&p.bars[0]));
    let loose: Vec<_> = bars.decompose().iter().map(|c| (c.area(), planar::bounds(planar::loops_of(c).iter().flatten()))).collect();
    assert_eq!(loose.len(), 1, "{what}: {loose:?}");
    let field = grow(&section(&lines(area)), -(s.edge - 0.03), false);
    let mut sum = 0.0;
    let mut all = vec![];
    for c in &p.cells {
        for (i, g) in c.outer.iter().enumerate() {
            let next = &c.outer[(i + 1) % c.outer.len()];
            assert!(g.end().distance(next.start()) < 1e-9, "{what}: open");
            let long: f64 = g.flat().windows(2).map(|w| w[0].distance(w[1])).sum();
            assert!(long > 0.004, "{what}: side of {long}");
        }
        let l = lines(c);
        assert!(planar::area(&l[0]) > 0.0, "{what}");
        sum += size(c);
        assert!(section(&l).difference(&field).area() < 0.01, "{what}: over the border");
        all.extend(l);
    }
    // None of them overlap, and all are in the bars as holes.
    let cells = section(&all);
    assert!((cells.area() - sum).abs() < 1e-3 * sum, "{what}: {} {sum}", cells.area());
    assert!((size(&p.bars[0]) + sum - size(area)).abs() < 1e-6 * size(area), "{what}");
    p
}
fn near(a: f64, b: f64, by: f64) {
    assert!((a - b).abs() < by, "{a} is not {b}");
}

#[test]
fn cells_fill_the_area() {
    // With next to no bars, every place is in the cell of one point.
    let s = Settings { bars: 0.2, edge: 0.2, round: 0.0, even: 0, ..usual() };
    let p = check(&plate(100.0, 60.0), &s, "thin");
    let around: f64 = p.cells.iter().map(|c| c.outer.iter().map(|g| g.start().distance(g.end())).sum::<f64>()).sum();
    let sum: f64 = p.cells.iter().map(size).sum();
    let outside = 2.0 * (99.6 + 59.6);
    near(sum, 99.6 * 59.6 - (around - outside) * 0.1, 0.02 * sum);
    near(p.cells.len() as f64, 6000.0 / (64.0 * 0.866), 25.0);
}

#[test]
fn bars_have_their_width() {
    let s = Settings { round: 0.0, ..usual() };
    let p = check(&plate(150.0, 150.0), &s, "large");
    let sides: Vec<(usize, DVec2, DVec2)> =
        p.cells.iter().enumerate().flat_map(|(i, c)| c.outer.iter().map(move |g| (i, g.start(), g.end()))).collect();
    let (mut found, mut exact) = (0, 0);
    for (i, a, b) in &sides {
        let (m, d) = ((*a + *b) / 2.0, (*b - *a).normalize());
        if a.distance(*b) < 2.0 || [m.x, m.y].iter().any(|k| !(8.0..142.0).contains(k)) {
            continue;
        }
        let across = |s: &&(usize, DVec2, DVec2)| s.0 != *i && (s.2 - s.1).normalize().dot(d) < -0.999999 && (s.1 - m).dot(d) * (s.2 - m).dot(d) < 0.0;
        let gap = sides.iter().filter(across).map(|s| (s.1 - m).perp_dot(d).abs()).fold(f64::MAX, f64::min);
        // The other side may be shorter, and end before the middle of this one.
        if gap == f64::MAX {
            continue;
        }
        // Leaving out a tiny side can only make a bar wider.
        assert!(gap > 1.2 - 1e-6 && gap < 1.21, "{gap}");
        exact += (gap < 1.2 + 1e-6) as usize;
        found += 1;
    }
    assert!(found > 500 && exact * 100 > found * 97, "{exact} of {found}");
}

#[test]
fn many_shapes_can_be_filled() {
    let l = Loops { outer: polygon(&[v(0.0, 0.0), v(60.0, 0.0), v(60.0, 20.0), v(20.0, 20.0), v(20.0, 60.0), v(0.0, 60.0)]), holes: vec![] };
    let round = Loops { outer: vec![Seg::circle(v(5.0, 5.0), 30.0)], holes: vec![] };
    let ring = Loops { holes: vec![hole(v(5.0, 5.0), 18.0)], ..round.clone() };
    let screws = Loops { holes: [v(6.0, 6.0), v(74.0, 6.0), v(74.0, 44.0), v(6.0, 44.0), v(40.0, 25.0)].map(|p| hole(p, 1.6)).to_vec(), ..plate(80.0, 50.0) };
    let wave: Vec<DVec2> = (0..=200).map(|i| i as f64 / 200.0 * 2.0 * PI).map(|t| DVec2::from_angle(t) * (30.0 + 4.0 * (5.0 * t).cos())).collect();
    let wave = Loops { outer: vec![Seg::Path(wave)], holes: vec![] };
    let strip = plate(90.0, 6.0);
    let small = plate(7.0, 7.0);
    for (what, area) in [("L", l), ("round", round), ("ring", ring), ("screws", screws), ("wave", wave), ("strip", strip), ("small", small)] {
        for (even, round, variation) in [(0, 0.0, 1), (2, 0.3, 2), (20, 0.5, 3), (1, 0.8, 5), (0, 0.6, 6), (5, 1.0, 4)] {
            for size in [5.0, 8.0, 25.0] {
                let s = Settings { size, even, round, variation, ..usual() };
                check(&area, &s, &format!("{what} {s:?}"));
            }
        }
    }
}

#[test]
fn a_ring_around_a_screw_hole_is_held() {
    // One cell is larger than the hole and its border.
    let area = Loops { holes: vec![hole(v(20.0, 20.0), 1.0)], ..plate(40.0, 40.0) };
    for variation in 0..20 {
        check(&area, &Settings { size: 40.0, even: 0, edge: 1.0, variation, ..usual() }, "held");
    }
}

#[test]
fn rounding_goes_up_to_circles() {
    let area = plate(80.0, 80.0);
    let straight = check(&area, &Settings { round: 0.0, ..usual() }, "straight");
    assert!(straight.cells.iter().flat_map(|c| &c.outer).all(|g| matches!(g, Seg::Line { .. })));
    let circles = check(&area, &Settings { round: 1.0, ..usual() }, "circles");
    let n = circles.cells.iter().filter(|c| matches!(&c.outer[..], [Seg::Arc { sweep, .. }] if *sweep > 6.28)).count();
    assert!(n > 40, "{n} of {}", circles.cells.len());
    let sum = |p: &Pattern| p.cells.iter().map(size).sum::<f64>();
    let half = check(&area, &Settings { round: 0.5, ..usual() }, "half");
    assert!(sum(&straight) > sum(&half) && sum(&half) > sum(&circles));
}

#[test]
fn the_same_settings_give_the_same_cells() {
    let ends = |p: &Pattern| -> Vec<[u64; 2]> { p.cells.iter().flat_map(|c| c.outer.iter().map(|g| g.start().to_array().map(f64::to_bits))).collect() };
    let area = plate(70.0, 70.0);
    let one = ends(&build(&[area.clone()], &usual()).unwrap());
    assert_eq!(one, ends(&build(&[area.clone()], &usual()).unwrap()));
    assert_ne!(one, ends(&build(&[area], &Settings { variation: 2, ..usual() }).unwrap()));
}

#[test]
fn a_larger_face_keeps_the_other_cells() {
    let s = Settings { even: 0, ..usual() };
    let (a, b) = (build(&[plate(100.0, 60.0)], &s).unwrap(), build(&[plate(105.0, 60.0)], &s).unwrap());
    let left = |p: &Pattern| -> Vec<DVec2> { p.cells.iter().filter(|c| c.outer.iter().all(|g| g.start().x < 75.0)).map(|c| c.outer[0].start()).collect() };
    let (a, b) = (left(&a), left(&b));
    assert!(a.len() > 50 && a.len() == b.len());
    assert!(a.iter().all(|p| b.iter().any(|q| p.distance(*q) < 1e-9)));
}

#[test]
fn bad_settings_are_explained() {
    let start = Instant::now();
    let fails = |area: Loops, s: Settings, what: &str| {
        let e = build(&[area], &s).unwrap_err();
        assert!(e.contains(what), "{e}");
    };
    fails(plate(500.0, 500.0), Settings { size: 2.0, bars: 0.4, ..usual() }, "2,000 cells");
    fails(plate(5000.0, 5000.0), Settings { size: 1.0, bars: 0.4, ..usual() }, "2,000 cells");
    fails(plate(10.0, 10.0), Settings { edge: 6.0, ..usual() }, "border is wider");
    fails(plate(4.35, 4.35), Settings { ..usual() }, "leave no room");
    for (at, value, what) in [
        (0, 0.0, "cell size"),
        (0, 201.0, "cell size"),
        (1, 0.1, "at least 0.2"),
        (1, 7.0, "too wide"),
        (2, 0.0, "border"),
        (3, 101.0, "rounding"),
        (3, -1.0, "rounding"),
        (4, 21.0, "evenness"),
        (5, -1.0, "variation"),
        (5, 1e9, "variation"),
        (0, f64::NAN, "cell size"),
    ] {
        let mut all = [8.0, 1.2, 2.0, 30.0, 2.0, 1.0];
        all[at] = value;
        let e = Settings::new(&all).unwrap_err();
        assert!(e.contains(what), "{e}");
    }
    assert!(start.elapsed().as_secs_f64() < 5.0);
}

#[test]
fn a_thousand_cells_are_quick() {
    let start = Instant::now();
    let p = build(&[plate(240.0, 240.0)], &Settings { even: 10, ..usual() }).unwrap();
    assert!(p.cells.len() > 900);
    let o = Outline::given(p.bars, p.cells, vec![]);
    let time = start.elapsed().as_secs_f64();
    println!("{time:.3} s");
    // Alone it takes about half a second. Other tests may be running.
    assert!(time < 6.0 && o.cells().unwrap() > 900, "{time}");
}

// ---- In a design ----

fn add_box(d: &mut Design, size: DVec3) -> BodyId {
    BodyId(d.add(Op::Shape { shape: Shape { width: size.x, depth: size.y, height: size.z, ..Shape::new(Kind::Box) } }, vec![Out::default()]), 0)
}
fn face(part: &Part, normal: Vec3) -> FaceRef {
    let n = (0..part.faces.len()).find(|i| part.faces[*i].flat && part.faces[*i].normal.dot(normal) > 0.999).unwrap();
    FaceRef::new(&part.faces, n as u32)
}
fn on(body: BodyId, face: FaceRef) -> Option<Source> {
    Some(Source::Face { body, face, right: DVec3::X, last: Placement::default(), areas: vec![] })
}
fn draw(d: &mut Design, source: Option<Source>, size: &str) -> StepId {
    d.add(Op::Voronoi { name: "Voronoi".into(), hidden: false, source, cells: Cells { size: size.into(), ..Default::default() } }, vec![])
}
fn extrude(d: &mut Design, from: StepId, cells: bool, join: Join, target: Option<BodyId>, distance: &str) -> BodyId {
    let profiles = vec![Profile { sketch: from, regions: vec![Outline::part_of_pattern(cells)] }];
    let through = join == Join::Cut;
    let form = Form::Extrude { profiles, distance: distance.into(), back: "0".into(), taper: "0".into(), flip: through, through, both: false };
    BodyId(d.add(Op::Feature { form, join, target }, vec![Out::default()]), 0)
}
fn good(e: &Evaluated) {
    assert!(e.problems.is_empty(), "{:?}", e.problems);
}
fn cells(e: &Evaluated, id: StepId) -> f64 {
    let o = &e.sketches[&id].outline;
    o.regions[o.drawn().len()..].iter().map(|r| r.area).sum()
}
fn volume(e: &Evaluated, id: BodyId) -> f64 {
    let part = &e.body(id).unwrap().part;
    assert!(part.trimesh().unwrap().is_watertight());
    part.volume()
}
fn about(a: f64, b: f64) {
    assert!((a - b).abs() < 2e-3 * b, "{a} is not {b}");
}

#[test]
fn raised_and_cut_out() {
    let (mut d, mut run) = (Design::default(), Evaluator::default());
    let b = add_box(&mut d, DVec3::new(60.0, 40.0, 5.0));
    let top = face(&run.run(&d).body(b).unwrap().part, Vec3::Z);
    let p = draw(&mut d, on(b, top), "8");
    let bars = extrude(&mut d, p, false, Join::Add, Some(b), "3");
    let e = run.run(&d);
    good(&e);
    let open = cells(&e, p);
    assert!(e.body(bars).unwrap().part.is_solid() && open > 800.0);
    about(volume(&e, bars), 12000.0 + (2400.0 - open) * 3.0);
    // The other way round.
    let mut d = Design { steps: d.steps[..2].to_vec(), ..d };
    let cut = extrude(&mut d, p, true, Join::Cut, Some(b), "3");
    let e = run.run(&d);
    good(&e);
    about(volume(&e, cut), (2400.0 - open) * 5.0);
    // Other settings and another size of the body: it is still found.
    let Op::Voronoi { cells: c, .. } = &mut d.step_mut(p).unwrap().op else { panic!() };
    (c.size, c.variation) = ("11".into(), "7".into());
    let Op::Shape { shape } = &mut d.step_mut(b.0).unwrap().op else { panic!() };
    shape.width = 75.0;
    let e = run.run(&d);
    good(&e);
    let open = cells(&e, p);
    about(volume(&e, cut), (3000.0 - open) * 5.0);
}

#[test]
fn round_plates_and_holes() {
    let (mut d, mut run) = (Design::default(), Evaluator::default());
    let b = BodyId(d.add(Op::Shape { shape: Shape { width: 60.0, detail: 14.0, height: 4.0, ..Shape::new(Kind::Tube) } }, vec![Out::default()]), 0);
    let top = face(&run.run(&d).body(b).unwrap().part, Vec3::Z);
    let p = draw(&mut d, on(b, top), "7");
    let bars = extrude(&mut d, p, false, Join::Add, Some(b), "2");
    let e = run.run(&d);
    good(&e);
    let whole = PI * (900.0 - 256.0);
    about(volume(&e, bars), whole * 4.0 + (whole - cells(&e, p)) * 2.0);
}

#[test]
fn many_cells_become_a_mesh() {
    let (mut d, mut run) = (Design::default(), Evaluator::default());
    let b = add_box(&mut d, DVec3::new(120.0, 120.0, 3.0));
    let top = face(&run.run(&d).body(b).unwrap().part, Vec3::Z);
    let p = draw(&mut d, on(b, top), "6");
    let cut = extrude(&mut d, p, true, Join::Cut, Some(b), "3");
    let start = Instant::now();
    let e = run.run(&d);
    good(&e);
    assert!(start.elapsed().as_secs_f64() < 5.0, "{:?}", start.elapsed());
    assert!(e.sketches[&p].outline.cells().unwrap() > EXACT);
    assert!(!e.body(cut).unwrap().part.is_solid() && e.notes[&cut.0].contains("mesh"));
    about(volume(&e, cut), (14400.0 - cells(&e, p)) * 3.0);
    let Op::Feature { form: Form::Extrude { taper, through, .. }, .. } = &mut d.step_mut(cut.0).unwrap().op else { panic!() };
    (*taper, *through) = ("5".into(), false);
    assert!(run.run(&d).problems[&cut.0].contains("taper"));
}

#[test]
fn in_an_area_of_a_sketch() {
    let (mut d, mut run) = (Design::default(), Evaluator::default());
    let mut s = Sketch::default();
    let c = s.point(v(0.0, 0.0));
    s.curve(Curve::Circle { center: c, radius: 25.0 });
    s.curve(Curve::Circle { center: c, radius: 8.0 });
    let from = d.add(Op::Sketch { name: "S".into(), hidden: true, on: On::Plane(Placement::default()), sketch: s }, vec![]);
    let o = run.run(&d).sketches[&from].outline.clone();
    let area = o.mark(o.pick(v(15.0, 0.0)).unwrap());
    let p = draw(&mut d, Some(Source::Areas { of: Profile { sketch: from, regions: vec![area] } }), "7");
    let bars = extrude(&mut d, p, false, Join::New, None, "2");
    let e = run.run(&d);
    good(&e);
    let whole = PI * (625.0 - 64.0);
    about(volume(&e, bars), (whole - cells(&e, p)) * 2.0);
    // A copy brings everything along that only it needs.
    let mut two = d.clone();
    let copy = two.duplicate(&[bars]);
    let e = run.run(&two);
    good(&e);
    assert_eq!(two.steps.len(), 6);
    about(volume(&e, copy[0]), (whole - cells(&e, p)) * 2.0);
    // The body goes with everything that was hidden behind it.
    let Op::Voronoi { hidden, .. } = &mut d.step_mut(p).unwrap().op else { panic!() };
    *hidden = true;
    let mut gone = d.clone();
    gone.remove_body(bars);
    assert!(gone.steps.is_empty());
    d.remove_step(from);
    assert!(d.steps.is_empty());
}

#[test]
fn on_a_mesh() {
    let (mut d, mut run) = (Design::default(), Evaluator::default());
    let b = add_box(&mut d, DVec3::new(50.0, 40.0, 5.0));
    let mesh: TriMesh = run.run(&d).body(b).unwrap().part.trimesh().unwrap();
    let mut file = vec![];
    ekcad_core::export::write_stl(&[ekcad_core::export::Part { name: "Block", mesh: &mesh }], &mut file).unwrap();
    let mut d = Design::default();
    let id = d.add(Op::Import { name: "Block".into(), format: ekcad_core::bring::Format::Stl, scale: 1.0, stamp: 1 }, vec![Out::default()]);
    d.step_mut(id).unwrap().file = Some(ekcad_core::design::FileBytes(std::sync::Arc::new(file)));
    let b = BodyId(id, 0);
    let e = run.run(&d);
    good(&e);
    let part = e.body(b).unwrap().part.clone();
    let from = Vec3::new(part.bounds.min.x + 11.0, part.bounds.min.y + 7.0, part.bounds.max.z + 10.0);
    let (far, _, tri) = part.hit(from, -Vec3::Z).unwrap();
    let mark = Mark::new(&part, from - Vec3::Z * far, UNEVEN, None);
    let patch = part.patch_at(tri, &mark).unwrap();
    let p = draw(&mut d, on(b, FaceRef::made(mark, &patch)), "9");
    let bars = extrude(&mut d, p, false, Join::Add, Some(b), "2");
    let e = run.run(&d);
    good(&e);
    let open = cells(&e, p);
    assert!(open > 600.0 && !e.body(bars).unwrap().part.is_solid());
    about(volume(&e, bars), 10000.0 + (2000.0 - open) * 2.0);
}

#[test]
fn when_things_go_away() {
    let (mut d, mut run) = (Design::default(), Evaluator::default());
    let b = add_box(&mut d, DVec3::new(60.0, 40.0, 5.0));
    let top = face(&run.run(&d).body(b).unwrap().part, Vec3::Z);
    // Nothing is picked yet.
    let empty = draw(&mut d, None, "8");
    let e = run.run(&d);
    assert!(e.problems[&empty].contains("Pick a flat face") && !e.sketches.contains_key(&empty));
    d.remove_step(empty);
    let p = draw(&mut d, on(b, top), "8");
    let bars = extrude(&mut d, p, false, Join::Add, Some(b), "3");
    let before = volume(&run.run(&d), bars);
    // A bad setting keeps the last cells.
    let Op::Voronoi { cells: c, .. } = &mut d.step_mut(p).unwrap().op else { panic!() };
    c.bars = "20".into();
    let e = run.run(&d);
    assert!(e.problems[&p].contains("too wide") && e.problems.len() == 1);
    near(volume(&e, bars), before, 1e-6);
    let Op::Voronoi { cells: c, .. } = &mut d.step_mut(p).unwrap().op else { panic!() };
    c.bars = "wall".into();
    d.parameters.push(("wall".into(), "1.5".into()));
    good(&run.run(&d));
    // Turned off, and rolled back.
    d.step_mut(p).unwrap().suppressed = true;
    assert!(run.run(&d).problems.contains_key(&bars.0));
    d.step_mut(p).unwrap().suppressed = false;
    d.rollback = Some(2);
    good(&run.run(&d));
    d.rollback = None;
    // Saved and opened again.
    let text = serde_json::to_string(&d).unwrap();
    let again: Design = serde_json::from_str(&text).unwrap();
    let (one, two) = (run.run(&d), Evaluator::default().run(&again));
    good(&two);
    near(volume(&one, bars), volume(&two, bars), 1e-6);
    assert_eq!(one.sketches[&p].key, two.sketches[&p].key);
    // Without the body the raised bars are a body of their own, if it is known
    // what they filled. If not, they ask for another face.
    let mut unknown = d.clone();
    unknown.remove_step(b.0);
    assert_eq!(unknown.steps.len(), 2);
    assert!(run.run(&unknown).problems[&p].contains("pick another"));
    let e = run.run(&d);
    d.note_patterns(|id| e.sketches.get(&id).map(|s| (s.outline.filled().unwrap().to_vec(), s.plane)));
    let all = volume(&e, bars);
    d.remove_step(b.0);
    let e = run.run(&d);
    good(&e);
    near(volume(&e, bars), all - 60.0 * 40.0 * 5.0, 1e-3);
}

#[test]
fn a_little_rounding_changes_little() {
    // Corners that are hardly round stay where they are.
    let sum = |round: f64, size: f64, bars: f64| -> Vec<f64> { check(&plate(80.0, 80.0), &Settings { round, size, bars, ..usual() }, "soft").cells.iter().map(self::size).collect() };
    for (size, bars) in [(8.0, 1.2), (3.0, 0.4)] {
        let sharp = sum(0.0, size, bars);
        for round in [0.01, 0.02, 0.04] {
            let soft = sum(round, size, bars);
            assert_eq!(soft.len(), sharp.len());
            let worst = soft.iter().zip(&sharp).map(|(a, b)| (a / b - 1.0).abs()).fold(0.0, f64::max);
            assert!(worst < 0.02, "{size} {round}: {worst}");
        }
    }
}

#[test]
fn many_holes_in_one_cell() {
    // One cell on a slat with holes in a row. Bars go to all of them.
    let holes: Vec<Vec<Seg>> = (0..18).map(|i| hole(v(15.0 + i as f64 * 10.0, 6.0), 1.0)).collect();
    let area = Loops { holes, ..plate(200.0, 12.0) };
    let p = check(&area, &Settings { size: 200.0, edge: 1.0, ..usual() }, "slat");
    let open: f64 = p.cells.iter().map(size).sum();
    assert!(open > 0.7 * 198.0 * 10.0, "{open}");
}

#[test]
fn walls_are_flush_with_the_body() {
    // Sizes that are no round number of anything.
    for (kind, w) in [(Kind::Box, 100.0 / 3.0), (Kind::Cylinder, 100.0 / 3.0), (Kind::Box, 40.0)] {
        let (mut d, mut run) = (Design::default(), Evaluator::default());
        let b = BodyId(d.add(Op::Shape { shape: Shape { width: w, depth: w, height: 5.0, ..Shape::new(kind) } }, vec![Out::default()]), 0);
        let top = face(&run.run(&d).body(b).unwrap().part, Vec3::Z);
        let p = draw(&mut d, on(b, top), "9");
        let bars = extrude(&mut d, p, false, Join::Add, Some(b), "3");
        let e = run.run(&d);
        good(&e);
        let part = &e.body(bars).unwrap().part;
        // The top of the body and that of the bars. A ledge would be one more.
        let up: f64 = part.volume() - 5.0 * if kind == Kind::Box { w * w } else { PI * w * w / 4.0 };
        assert!(up > 0.0);
        let bottom = part.edges.iter().filter(|r| !r.seam && r.points.iter().all(|p| (p.z - 5.0).abs() < 1e-3));
        // At the height of the old top only cells have edges, none goes along the outside.
        let outside = |p: &Vec3| if kind == Kind::Box { p.x.abs().max(p.y.abs()) } else { p.truncate().length() };
        let along = bottom.filter(|r| r.points.iter().all(|p| (outside(p) as f64 - w / 2.0).abs() < 1e-2)).count();
        assert_eq!(along, 0, "{kind:?} {w}");
    }
}

#[test]
fn what_was_made_of_it_stays() {
    // A grille of its own, on a box that is deleted.
    let (mut d, mut run) = (Design::default(), Evaluator::default());
    let b = add_box(&mut d, DVec3::new(60.0, 40.0, 5.0));
    let top = face(&run.run(&d).body(b).unwrap().part, Vec3::Z);
    let p = draw(&mut d, on(b, top.clone()), "8");
    let own = extrude(&mut d, p, false, Join::New, None, "3");
    let e = run.run(&d);
    let (before, place) = (volume(&e, own), e.sketches[&p].plane);
    let note = |d: &mut Design, e: &Evaluated| d.note_patterns(|id| e.sketches.get(&id).map(|s| (s.outline.filled().unwrap().to_vec(), s.plane)));
    note(&mut d, &e);
    d.remove_body(b);
    let e = run.run(&d);
    good(&e);
    near(volume(&e, own), before, 1e-6);
    assert_eq!(e.sketches[&p].plane, place);
    // Also after it was saved, and its settings still work.
    let mut d: Design = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
    near(volume(&Evaluator::default().run(&d), own), before, 1e-6);
    let Op::Voronoi { cells: c, hidden, .. } = &mut d.step_mut(p).unwrap().op else { panic!() };
    (c.size, *hidden) = ("14".into(), true);
    good(&run.run(&d));
    // With the last body the pattern goes as well.
    d.remove_body(own);
    assert!(d.steps.is_empty(), "{:?}", d.steps);

    // Without anything made of it, it goes with the box.
    let b = add_box(&mut d, DVec3::new(60.0, 40.0, 5.0));
    draw(&mut d, on(b, top), "8");
    let e = run.run(&d);
    note(&mut d, &e);
    d.remove_body(b);
    assert!(d.steps.is_empty(), "{:?}", d.steps);
}

#[test]
fn from_a_face_into_a_sketch() {
    let (mut d, mut run) = (Design::default(), Evaluator::default());
    let b = add_box(&mut d, DVec3::new(60.0, 40.0, 5.0));
    let top = face(&run.run(&d).body(b).unwrap().part, Vec3::Z);
    let mut sketch = Sketch::default();
    let c = sketch.point(v(0.0, 0.0));
    sketch.curve(Curve::Circle { center: c, radius: 25.0 });
    let at = Placement { pos: DVec3::new(0.0, 0.0, 50.0), ..Default::default() };
    let s = d.add(Op::Sketch { name: "Round".into(), hidden: false, on: On::Plane(at), sketch }, vec![]);
    let p = draw(&mut d, on(b, top), "8");
    let e = run.run(&d);
    let region = e.sketches[&s].outline.mark(0);
    let Op::Voronoi { source, .. } = &mut d.step_mut(p).unwrap().op else { panic!() };
    *source = Some(Source::Areas { of: Profile { sketch: s, regions: vec![region] } });
    good(&run.run(&d));
    // It stays there when the sketch is turned off.
    d.step_mut(s).unwrap().suppressed = true;
    let e = run.run(&d);
    assert!(e.problems.contains_key(&p));
    near(e.sketches[&p].plane.pos.z, 50.0, 1e-9);
}

#[test]
fn a_part_from_one_half() {
    use ekcad_core::geom::Cut;
    let (mut d, mut run) = (Design::default(), Evaluator::default());
    let b = add_box(&mut d, DVec3::new(60.0, 40.0, 10.0));
    let half = d.add(Op::Split { input: b, cut: Cut { axis: 2, offset: 5.0, pegs: false, peg_size: 4.0, clearance: 0.1 } }, vec![Out::default(); 2]);
    let e = run.run(&d);
    let (id, top) = [0, 1].map(|i| BodyId(half, i)).into_iter().map(|id| (id, face(&e.body(id).unwrap().part, Vec3::Z))).next().unwrap();
    let p = draw(&mut d, on(id, top), "8");
    let own = extrude(&mut d, p, false, Join::New, None, "3");
    good(&run.run(&d));
    let part = d.extract(&[own]);
    let e = Evaluator::default().run(&part);
    good(&e);
    volume(&e, own);
}

#[test]
fn halves_cuts_and_unknown_faces() {
    use ekcad_core::geom::Cut;
    let note = |d: &mut Design, e: &Evaluated| d.note_patterns(|id| e.sketches.get(&id).map(|s| (s.outline.filled().unwrap().to_vec(), s.plane)));
    // One half of a split goes, and the grille that was on it stays.
    let (mut d, mut run) = (Design::default(), Evaluator::default());
    let b = add_box(&mut d, DVec3::new(60.0, 40.0, 10.0));
    let half = d.add(Op::Split { input: b, cut: Cut { axis: 2, offset: 5.0, pegs: false, peg_size: 4.0, clearance: 0.1 } }, vec![Out::default(); 2]);
    let id = BodyId(half, 0);
    let top = face(&run.run(&d).body(id).unwrap().part, Vec3::Z);
    let p = draw(&mut d, on(id, top.clone()), "8");
    let own = extrude(&mut d, p, false, Join::New, None, "3");
    let loose = draw(&mut d, on(id, top), "8");
    let e = run.run(&d);
    let before = volume(&e, own);
    note(&mut d, &e);
    d.remove_body(id);
    assert!(d.step(loose).is_none());
    let e = Evaluator::default().run(&d);
    good(&e);
    near(volume(&e, own), before, 1e-6);

    // A cut goes with its body, and so does its pattern.
    let (mut d, mut run) = (Design::default(), Evaluator::default());
    let b = add_box(&mut d, DVec3::new(60.0, 40.0, 5.0));
    let top = face(&run.run(&d).body(b).unwrap().part, Vec3::Z);
    let p = draw(&mut d, on(b, top.clone()), "8");
    extrude(&mut d, p, true, Join::Cut, Some(b), "3");
    let e = run.run(&d);
    note(&mut d, &e);
    d.remove_step(b.0);
    assert!(d.steps.is_empty(), "{:?}", d.steps);

    // What the pattern filled may not be known, such as after a rollback.
    // Then nothing is deleted without a word.
    let b = add_box(&mut d, DVec3::new(60.0, 40.0, 5.0));
    let p = draw(&mut d, on(b, top), "8");
    let own = extrude(&mut d, p, false, Join::New, None, "3");
    d.remove_body(b);
    assert!(d.step(own.0).is_some());
    assert!(Evaluator::default().run(&d).problems[&p].contains("pick another"));
}
