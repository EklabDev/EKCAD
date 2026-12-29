use ekcad_core::design::{BodyId, Design, On, Op, Out, StepId};
use ekcad_core::eval::{Evaluated, Evaluator};
use ekcad_core::feature::{Finish, Form as Make, Join, Profile};
use ekcad_core::formula::{Names, evaluate};
use ekcad_core::geom::{EdgeRef, FaceRef, Placement};
use ekcad_core::outline::{Outline, control, fit, spline};
use ekcad_core::sketch::{Form, Id, Link, ORIGIN, Sketch, Symmetry, X_AXIS, Y_AXIS};
use ekcad_core::solve::freedom;
use glam::{DQuat, DVec2, DVec3, Vec3};
use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

fn v(x: f64, y: f64) -> DVec2 {
    DVec2::new(x, y)
}
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-5 * b.abs().max(1.0), "{a} is not {b}");
}
fn none() -> Names {
    vec![]
}
fn left(s: &Sketch) -> usize {
    freedom(s, &s.values(&none()).unwrap()).left
}
fn areas(s: &Sketch) -> Vec<f64> {
    let mut a: Vec<f64> = Outline::new(s).regions.iter().map(|r| r.area).collect();
    a.sort_by(f64::total_cmp);
    a
}
/// A rectangle from the origin with driving sizes. Returns its lines and sizes.
fn plate(s: &mut Sketch, w: &str, h: &str) -> ([Id; 4], [Id; 2]) {
    let q = s.point(v(47.0, 31.0));
    let lines = s.rectangle(ORIGIN, q);
    let (a, b) = s.ends(lines[0]).unwrap();
    let (c, d) = s.ends(lines[1]).unwrap();
    let sizes = [s.dimension(Link::Distance(a, b), w, DVec2::ZERO), s.dimension(Link::Distance(c, d), h, DVec2::ZERO)];
    (lines, sizes)
}

#[test]
fn formulas() {
    let names: Names = [("wall", "2"), ("width", "wall * 10"), ("loop", "loop + 1")].map(|(a, b)| (a.into(), b.into())).into();
    let ok = |t: &str, want: f64| near(evaluate(t, &names).unwrap(), want);
    ok("width / 4 + 1/8", 5.125);
    ok("-2^2 + (3 - 1) * 2", 0.0);
    ok("2 cm + 1 in", 45.4);
    ok("max(wall, 3) + sin(30) + round(2.6)", 6.5);
    ok(".5", 0.5);
    for bad in ["", "2 +", "(2", "2)", "nothing", "1/0", "loop", "2 apples", "1..2", "foo(2)", "2 & 3", "sqrt(-1)", "é"] {
        assert!(evaluate(bad, &names).is_err(), "{bad}");
    }
    assert!(evaluate(&"(".repeat(100_000), &names).is_err());
}

#[test]
fn rules_hold_and_freedom_is_counted() {
    let mut s = Sketch::default();
    let (lines, sizes) = plate(&mut s, "40", "20");
    s.attempt(&none(), |_| Ok(())).unwrap();
    assert_eq!(left(&s), 0);
    near(areas(&s)[0], 800.0);

    // A size that follows from the others only shows its value.
    let (a, b) = s.ends(lines[2]).unwrap();
    let extra = s.measure_new(Link::Distance(a, b), DVec2::ZERO, &none()).unwrap();
    assert!(s.rules.get(extra).unwrap().size.as_ref().unwrap().driven);
    assert!(s.set_formula(extra, "50", &none()).is_err());
    s.set_formula(sizes[0], "d11 * 0 + 60".replace("d11", &format!("d{}", sizes[1])).as_str(), &none()).unwrap();
    near(areas(&s)[0], 1200.0);
    near(s.measure(&s.rules.get(extra).unwrap().link), 60.0);

    // Contradictions change nothing.
    let before = s.clone();
    assert!(s.constrain("equal", &[lines[0], lines[1]], &none()).is_err());
    assert!(s.set_formula(sizes[0], "oops", &none()).is_err());
    assert!(s.set_formula(sizes[0], "-4", &none()).is_err());
    assert!(s.constrain("perpendicular", &[lines[0], lines[1]], &none()).is_err(), "it is already so");
    assert_eq!(s, before);

    // Without one size, the shown one takes over.
    s.delete(&[sizes[0]]);
    assert_eq!(left(&s), 1);
    s.refresh_driven(&none());
    assert_eq!(left(&s), 0);

    let mut s = Sketch::default();
    let (c, p) = (s.point(v(5.0, 5.0)), s.point(v(15.0, 6.0)));
    let sides = s.polygon(c, p, 6);
    s.attempt(&none(), |_| Ok(())).unwrap();
    assert_eq!(left(&s), 4);
    s.constrain("horizontal", &sides[..1], &none()).unwrap();
    s.measure_new(Link::Distance(s.ends(sides[0]).unwrap().0, s.ends(sides[0]).unwrap().1), DVec2::ZERO, &none()).unwrap();
    s.constrain("coincident", &[c, ORIGIN], &none()).unwrap();
    assert_eq!(left(&s), 0);

    let mut s = Sketch::default();
    let (m, n) = (s.point(v(0.0, 0.0)), s.point(v(30.0, 4.0)));
    s.slot(m, n, 5.0);
    s.attempt(&none(), |_| Ok(())).unwrap();
    assert_eq!(left(&s), 5);
    near(areas(&s)[0], v(30.0, 4.0).length() * 10.0 + PI * 25.0 * (1.0 - 2.3e-4 * 2.0));
}

#[test]
fn every_kind_of_rule_solves() {
    let mut s = Sketch::default();
    let p: Vec<Id> = [(0.0, 1.0), (20.0, 3.0), (22.0, 18.0), (1.0, 16.0), (40.0, 5.0), (44.0, 20.0)].iter().map(|(x, y)| s.point(v(*x, *y))).collect();
    let (l, m, n) = (s.line(p[0], p[1]), s.line(p[2], p[3]), s.line(p[4], p[5]));
    let (c, d) = (s.point(v(60.0, 0.0)), s.point(v(70.0, 30.0)));
    let round = s.curve(Form::Circle { center: c, radius: 6.0 });
    let (e, f) = (s.point(v(78.0, 30.0)), s.point(v(70.0, 38.0)));
    let arc = s.curve(Form::Arc { center: d, a: e, b: f });
    let ok = |s: &mut Sketch, key: &str, ids: &[Id]| s.constrain(key, ids, &none()).unwrap_or_else(|e| panic!("{key}: {e}"));
    ok(&mut s, "parallel", &[l, m]);
    ok(&mut s, "perpendicular", &[l, n]);
    ok(&mut s, "equal", &[l, n]);
    ok(&mut s, "tangent", &[n, round]);
    ok(&mut s, "tangent", &[round, arc]);
    ok(&mut s, "equal", &[arc, round]);
    ok(&mut s, "symmetric", &[p[0], p[3], X_AXIS]);
    ok(&mut s, "midpoint", &[ORIGIN, n]);
    ok(&mut s, "fix", &[p[2]]);
    let dir = |s: &Sketch, c: Id| { let (a, b) = s.ends(c).unwrap(); s.at(b) - s.at(a) };
    near(dir(&s, l).normalize().perp_dot(dir(&s, m).normalize()), 0.0);
    near(dir(&s, l).normalize().dot(dir(&s, n).normalize()), 0.0);
    near(dir(&s, l).length(), dir(&s, n).length());
    let ((c1, r1), (c2, r2)) = (s.round(round).unwrap(), s.round(arc).unwrap());
    near(r1, r2);
    assert!((c1.distance(c2) - r1 - r2).abs() < 1e-5 || c1.distance(c2) < 1e-5);
    near(s.measure(&Link::ToLine(c, n)), r1);
    near(s.at(p[0]).y, -s.at(p[3]).y);

    // Angles, on either side.
    let mut s = Sketch::default();
    let (a, b) = (s.point(v(30.0, 0.0)), s.point(v(20.0, 14.0)));
    let (l, m) = (s.line(ORIGIN, a), s.line(ORIGIN, b));
    s.constrain("horizontal", &[l], &none()).unwrap();
    let inner = s.dimension_for(&[l, m], v(10.0, 3.0)).unwrap();
    assert_eq!(inner, Link::Angle(l, m, false));
    assert_eq!(s.dimension_for(&[l, m], v(-10.0, 5.0)).unwrap(), Link::Angle(l, m, true));
    let id = s.measure_new(inner, DVec2::ZERO, &none()).unwrap();
    for angle in ["45", "120", "10", "90", "170"] {
        s.set_formula(id, angle, &none()).unwrap();
        near(s.at(b).to_angle().to_degrees(), angle.parse().unwrap());
    }
    let outer = s.measure(&Link::Angle(l, m, true));
    near(outer, 10.0);
}

#[test]
fn areas_are_found_whatever_crosses() {
    // A circle over the corner of a rectangle: three areas.
    let mut s = Sketch::default();
    plate(&mut s, "40", "20");
    s.attempt(&none(), |_| Ok(())).unwrap();
    s.curve(Form::Circle { center: ORIGIN, radius: 10.0 });
    let q = PI * 100.0 / 4.0;
    let got = areas(&s);
    assert_eq!(got.len(), 3);
    [q, 3.0 * q, 800.0 - q].iter().zip(&got).for_each(|(a, b)| assert!((a - b).abs() < 0.2, "{a} {b}"));

    // A hole, a stray line, a bridge between two circles, and a doubled edge.
    let mut s = Sketch::default();
    let (lines, _) = plate(&mut s, "40", "20");
    s.attempt(&none(), |_| Ok(())).unwrap();
    let (a, b) = s.ends(lines[0]).unwrap();
    s.line(a, b);
    let (m, n) = (s.point(v(10.0, 10.0)), s.point(v(30.0, 10.0)));
    s.curve(Form::Circle { center: m, radius: 3.0 });
    s.curve(Form::Circle { center: n, radius: 3.0 });
    let (e, f) = (s.point(v(13.0, 10.0)), s.point(v(27.0, 10.0)));
    s.line(e, f);
    let g = s.point(v(35.0, 15.0));
    s.line(n, g);
    let o = Outline::new(&s);
    assert_eq!(o.regions.len(), 3, "{:?}", areas(&s));
    let big = o.pick(v(20.0, 5.0)).unwrap();
    assert!((o.regions[big].area - (800.0 - 18.0 * PI)).abs() < 0.1);
    assert_eq!(o.loops(&[big])[0].holes.len(), 2);
    // Together with one of the circles, only one hole is left.
    let small = o.pick(v(10.0, 10.0)).unwrap();
    assert_eq!(o.loops(&[big, small])[0].holes.len(), 1);
    assert!(o.pick(v(50.0, 5.0)).is_none());

    // Two circles that touch from inside, and a spline ring crossed by a line.
    let mut s = Sketch::default();
    s.curve(Form::Circle { center: ORIGIN, radius: 10.0 });
    let c = s.point(v(5.0, 0.0));
    s.curve(Form::Circle { center: c, radius: 5.0 });
    let got = areas(&s);
    assert_eq!(got.len(), 2);
    assert!((got[0] - 25.0 * PI).abs() < 0.1 && (got[1] - 75.0 * PI).abs() < 0.3, "{got:?}");
    let mut s = Sketch::default();
    let ring: Vec<Id> = (0..8).map(|i| DVec2::from_angle(i as f64 * PI / 4.0) * 10.0).map(|p| s.point(p)).collect();
    s.curve(Form::Spline { through: ring, closed: true });
    let (a, b) = (s.point(v(-20.0, 1.0)), s.point(v(20.0, 3.0)));
    s.line(a, b);
    let got = areas(&s);
    assert_eq!(got.len(), 2);
    assert!((got[0] + got[1] - 100.0 * PI).abs() < 1.5, "{got:?}");

    // Letters: only the ink counts, and one pick means all of it.
    let mut s = Sketch::default();
    s.curve(Form::Text { at: ORIGIN, text: "BOb".into(), font: "Arial".into(), size: 10.0 });
    let o = Outline::new(&s);
    let ink = o.regions.iter().filter(|r| r.ink.is_some()).count();
    assert_eq!((ink, o.regions.len()), (3, 7));
    let one = o.regions.iter().position(|r| r.ink.is_some()).unwrap();
    assert_eq!(o.find(&o.mark(one)).len(), 3);
}

#[test]
fn drawing_tools() {
    // Trim the overlap of two lines and a circle.
    let mut s = Sketch::default();
    plate(&mut s, "40", "20");
    s.attempt(&none(), |_| Ok(())).unwrap();
    let c = s.point(v(40.0, 10.0));
    let round = s.curve(Form::Circle { center: c, radius: 6.0 });
    s.attempt(&none(), |s| s.trim(round, v(34.0, 10.0))).unwrap();
    assert!(matches!(s.form(round), Form::Arc { .. }));
    let side = s.curves.iter().filter(|(_, c)| c.form.is_line()).map(|c| c.0).find(|l| *l > 10 && [s.ends(*l).unwrap().0, s.ends(*l).unwrap().1].iter().all(|p| (s.at(*p).x - 40.0).abs() < 1e-6)).unwrap();
    s.attempt(&none(), |s| s.trim(side, v(40.0, 10.0))).unwrap();
    let got = areas(&s);
    assert_eq!(got.len(), 1);
    assert!((got[0] - 800.0 - 18.0 * PI).abs() < 0.1, "{got:?}");

    // Extend up to a line, and round a corner.
    let mut s = Sketch::default();
    let p: Vec<Id> = [(0.0, 0.0), (10.0, 0.0), (30.0, -5.0), (30.0, 25.0)].iter().map(|(x, y)| s.point(v(*x, *y))).collect();
    let (l, _wall) = (s.line(p[0], p[1]), s.line(p[2], p[3]));
    s.attempt(&none(), |s| s.extend(l, v(9.0, 0.0))).unwrap();
    near(s.at(s.ends(l).unwrap().1).x, 30.0);
    assert!(s.attempt(&none(), |s| s.extend(l, v(1.0, 0.0))).is_err());

    let mut s = Sketch::default();
    let (lines, sizes) = plate(&mut s, "40", "20");
    s.attempt(&none(), |_| Ok(())).unwrap();
    let corner = s.ends(lines[1]).unwrap().1;
    s.attempt(&none(), |s| s.round_corner(corner, 5.0, "5")).unwrap();
    assert_eq!(left(&s), 0, "the sizes to the old corner still count");
    let cut = |r: f64| r * r * (1.0 - PI / 4.0);
    assert!((areas(&s)[0] - (800.0 - cut(5.0))).abs() < 0.02);
    s.set_formula(sizes[0], "80", &none()).unwrap();
    assert!((areas(&s)[0] - (1600.0 - cut(5.0))).abs() < 0.02);
    assert!(s.attempt(&none(), |s| s.round_corner(s.ends(lines[0]).unwrap().1, 50.0, "50")).is_err());

    // An outline around it keeps its distance when the original changes.
    let start = lines[3];
    let n = s.curves.0.len();
    s.attempt(&none(), |s| s.offset(start, 2.0, "2", v(-3.0, 10.0))).unwrap();
    assert_eq!(s.curves.0.len(), n + 5);
    let ring = |w: f64, h: f64| (w + 4.0) * (h + 4.0) - cut(7.0) - (w * h - cut(5.0));
    let got = areas(&s);
    assert!((got[0] - ring(80.0, 20.0)).abs() < 0.05, "{got:?} {}", ring(80.0, 20.0));
    s.set_formula(sizes[1], "30", &none()).unwrap();
    assert!((areas(&s)[0] - ring(80.0, 30.0)).abs() < 0.05);
    assert_eq!(left(&s), 0);

    // A mirror image follows.
    let mut s = Sketch::default();
    let (a, b, c) = (s.point(v(5.0, 0.0)), s.point(v(20.0, 0.0)), s.point(v(12.0, 9.0)));
    let l = [s.line(a, b), s.line(b, c), s.line(c, a)];
    s.attempt(&none(), |s| s.mirror(&l, Y_AXIS)).unwrap();
    assert_eq!(left(&s), 6);
    s.pull(&[(c, v(12.0, 18.0))], &[c], &Default::default());
    let got = areas(&s);
    near(got[0], got[1]);
    assert!((got[0] - 135.0).abs() < 0.1, "{got:?}");
}

#[test]
fn dragging_never_breaks_a_rule() {
    let mut s = Sketch::default();
    let (lines, _) = plate(&mut s, "40", "20");
    let (m, n) = (s.point(v(10.0, 10.0)), s.point(v(24.0, 12.0)));
    let slot = s.slot(m, n, 3.0);
    s.attempt(&none(), |s| {
        s.rule(Link::Parallel(slot[1], lines[0]));
        s.dimension(Link::Radius(slot[0]), "3", DVec2::ZERO);
        Ok(())
    })
    .unwrap();
    let values = s.values(&none()).unwrap();
    let mut seed = 7u64;
    let mut random = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as f64 / 2f64.powi(31)
    };
    let mut moved = 0;
    for _ in 0..300 {
        let ids = [m, n, s.ends(slot[1]).unwrap().0];
        let id = ids[(random() * 3.0) as usize];
        let to = s.at(id) + v(random() * 8.0 - 4.0, random() * 8.0 - 4.0);
        let before = s.at(id);
        s.pull(&[(id, to)], &[id], &values);
        moved += (s.at(id) != before) as usize;
        let mut check = s.clone();
        ekcad_core::solve::solve(&mut check, &values, &[]).unwrap();
        assert!(s.points.iter().all(|(id, p)| check.at(id).distance(*p) < 1e-6));
        near(s.round(slot[0]).unwrap().1, 3.0);
        near(s.at(m).y, s.at(n).y);
    }
    assert!(moved > 250, "{moved}");
}

// ---- Solids ----

fn sketch(d: &mut Design, on: On, sketch: Sketch) -> StepId {
    d.add(Op::Sketch { name: String::new(), hidden: false, on, sketch }, vec![])
}
/// All areas of a sketch that contain one of the points.
fn profile(e: &Evaluated, sketch: StepId, at: &[DVec2]) -> Profile {
    let o = &e.sketches[&sketch].outline;
    Profile { sketch, regions: at.iter().map(|p| o.mark(o.pick(*p).unwrap())).collect() }
}
fn extrude(profile: Profile, distance: &str) -> Make {
    Make::Extrude { profiles: vec![profile], distance: distance.into(), back: "0".into(), taper: "0".into(), flip: false, through: false, both: false }
}
fn feature(d: &mut Design, form: Make, join: Join, target: Option<BodyId>) -> BodyId {
    BodyId(d.add(Op::Feature { form, join, target }, vec![Out::default()]), 0)
}
fn volume(e: &Evaluated, id: BodyId) -> f64 {
    let b = e.body(id).unwrap_or_else(|| panic!("no body {id:?}: {:?}", e.problems));
    assert!(b.part.trimesh().unwrap().is_watertight(), "{id:?} has open edges");
    b.part.volume()
}
fn good(e: &Evaluated) {
    assert!(e.problems.is_empty(), "{:?}", e.problems);
}
fn face(e: &Evaluated, id: BodyId, normal: Vec3, high: bool) -> FaceRef {
    let faces = &e.body(id).unwrap().part.faces;
    let along = |i: &usize| faces[*i].center.dot(normal) * if high { 1.0 } else { -1.0 };
    let i = (0..faces.len()).filter(|i| faces[*i].flat && faces[*i].normal.dot(normal) > 0.999).max_by(|a, b| along(a).total_cmp(&along(b))).unwrap();
    FaceRef::new(faces, i as u32)
}

#[test]
fn a_bracket_is_designed_and_changed_later() {
    let (mut d, mut e) = (Design::default(), Evaluator::default());
    d.set_parameter(None, "wall", "4").unwrap();
    d.set_parameter(None, "width", "wall * 10").unwrap();

    // The base plate, with two holes.
    let mut s = Sketch::default();
    plate(&mut s, "60", "width");
    let mut holes = vec![];
    for x in ["12", "48"] {
        let c = s.point(v(x.parse().unwrap(), 9.0));
        let h = s.curve(Form::Circle { center: c, radius: 2.0 });
        s.dimension(Link::Diameter(h), "5", DVec2::ZERO);
        s.dimension(Link::Across(ORIGIN, c), x, DVec2::ZERO);
        s.dimension(Link::Up(ORIGIN, c), "width / 4", DVec2::ZERO);
        holes.push(h);
    }
    let base = sketch(&mut d, On::Plane(Placement::default()), s);
    let r = e.run(&d);
    good(&r);
    assert_eq!(r.sketches[&base].freedom.left, 0);
    let plate = feature(&mut d, extrude(profile(&r, base, &[v(30.0, 30.0)]), "wall"), Join::New, None);
    let r = e.run(&d);
    good(&r);
    let hole = PI * 6.25;
    near(volume(&r, plate), (60.0 * 40.0 - 2.0 * hole) * 4.0);

    // A wall standing on the back of the plate, drawn on its top face.
    let top = On::Face { body: plate, face: face(&r, plate, Vec3::Z, true), right: DVec3::X, last: Placement::at(DVec3::Z * 4.0) };
    let mut s = Sketch::default();
    let (a, b) = (s.point(v(0.0, 36.0)), s.point(v(60.0, 40.0)));
    s.rectangle(a, b);
    s.dimension(Link::Up(ORIGIN, b), "width", DVec2::ZERO);
    s.dimension(Link::Up(a, b), "wall", DVec2::ZERO);
    s.dimension(Link::Across(ORIGIN, b), "60", DVec2::ZERO);
    s.rule(Link::On(a, Y_AXIS));
    let wall_sketch = sketch(&mut d, top, s);
    let r = e.run(&d);
    good(&r);
    near(r.sketches[&wall_sketch].plane.pos.z, 4.0);
    let form = extrude(profile(&r, wall_sketch, &[v(30.0, 38.0)]), "30");
    let joined = feature(&mut d, form, Join::Add, Some(plate));
    let r = e.run(&d);
    good(&r);
    near(volume(&r, joined), (60.0 * 40.0 - 2.0 * hole) * 4.0 + 60.0 * 4.0 * 30.0);

    // A round opening through the wall only, and rounded edges.
    let front = face(&r, joined, -Vec3::Y, true);
    let mut s = Sketch::default();
    let on = On::Face { body: joined, face: front, right: DVec3::X, last: Placement::default() };
    let c = s.point(v(30.0, 19.0));
    s.curve(Form::Circle { center: c, radius: 8.0 });
    let cut_sketch = sketch(&mut d, on, s);
    let r = e.run(&d);
    good(&r);
    let plane = r.sketches[&cut_sketch].plane;
    assert!((plane.rot * DVec3::Y - DVec3::Z).length() < 1e-9, "up is up on a wall");
    let mut form = extrude(profile(&r, cut_sketch, &[v(30.0, 19.0)]), "1");
    if let Make::Extrude { through, flip, .. } = &mut form {
        (*through, *flip) = (true, true);
    }
    let cut = feature(&mut d, form, Join::Cut, Some(joined));
    let r = e.run(&d);
    good(&r);
    let full = |w: f64, t: f64, hole: f64| (60.0 * w - 2.0 * hole) * t + 60.0 * t * 30.0 - PI * 64.0 * t;
    near(volume(&r, cut), full(40.0, 4.0, hole));

    let part = &r.body(cut).unwrap().part;
    let corner = part.edges.iter().position(|e| e.points.iter().all(|p| (p.x - 60.0).abs() < 1e-3 && p.y.abs() < 1e-3)).unwrap();
    let edge = EdgeRef::new(&part.edges, corner as u32);
    let round = BodyId(d.add(Op::Edges { kind: Finish::Fillet, input: cut, edges: vec![edge], size: "wall * 2".into() }, vec![Out::default()]), 0);
    let r = e.run(&d);
    good(&r);
    let lost = |r: f64, t: f64| r * r * (1.0 - PI / 4.0) * t;
    near(volume(&r, round), full(40.0, 4.0, hole) - lost(8.0, 4.0));

    // Thicker material: everything follows from one number.
    d.set_parameter(Some("wall"), "thickness", "5").unwrap();
    let r = e.run(&d);
    good(&r);
    near(volume(&r, round), full(50.0, 5.0, hole) - lost(10.0, 5.0));
    // Bigger holes, by editing the first sketch.
    if let Op::Sketch { sketch, .. } = &mut d.step_mut(base).unwrap().op {
        for (_, r) in sketch.rules.0.iter_mut().filter(|(_, r)| matches!(r.link, Link::Diameter(_))) {
            r.size.as_mut().unwrap().formula = "6".into();
        }
    }
    let r = e.run(&d);
    good(&r);
    near(volume(&r, round), full(50.0, 5.0, PI * 9.0) - lost(10.0, 5.0));

    // Turning the opening off leaves the rounding in place.
    d.step_mut(cut.0).unwrap().suppressed = true;
    let r = e.run(&d);
    good(&r);
    near(volume(&r, round), full(50.0, 5.0, PI * 9.0) - lost(10.0, 5.0) + PI * 64.0 * 5.0);
    d.step_mut(cut.0).unwrap().suppressed = false;
    let mut without = d.clone();
    without.remove_step(cut.0);
    let r = e.run(&without);
    good(&r);
    near(volume(&r, round), full(50.0, 5.0, PI * 9.0) - lost(10.0, 5.0) + PI * 64.0 * 5.0);

    // A size that cannot work keeps the last good bracket and names the step.
    let mut broken = d.clone();
    broken.set_parameter(Some("thickness"), "thickness", "0").unwrap();
    let r = e.run(&broken);
    assert!(!r.problems.is_empty());
    assert!(r.body(round).is_some());
    // A copy keeps its own number.
    let copy = d.extract(&[round]);
    let mut other = Design::default();
    other.set_parameter(None, "thickness", "1").unwrap();
    let new = other.insert(&copy);
    let r = Evaluator::default().run(&other);
    good(&r);
    near(volume(&r, new[0]), full(50.0, 5.0, PI * 9.0) - lost(10.0, 5.0));

    // Saved and opened again.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bracket.ekcad");
    e.run(&d);
    ekcad_core::file::save(&path, &d, &e.last).unwrap();
    let (back, last) = ekcad_core::file::load(&path).unwrap();
    let r = Evaluator::with(last).run(&back);
    good(&r);
    near(volume(&r, round), full(50.0, 5.0, PI * 9.0) - lost(10.0, 5.0));

    // Deleting the body takes everything that only existed for it.
    d.steps.iter_mut().for_each(|s| if let Op::Sketch { hidden, .. } = &mut s.op { *hidden = true });
    d.remove_body(round);
    assert!(d.steps.is_empty(), "{:?}", d.steps);
}

#[test]
fn revolve_sweep_loft_taper_and_shell() {
    let (mut d, mut e) = (Design::default(), Evaluator::default());
    let square = |x: f64, y: f64, w: f64, h: f64| {
        let mut s = Sketch::default();
        let (a, b) = (s.point(v(x, y)), s.point(v(x + w, y + h)));
        s.rectangle(a, b);
        s
    };
    let first = sketch(&mut d, On::Plane(Placement::default()), square(5.0, 0.0, 4.0, 6.0));
    let r = e.run(&d);
    let ring = profile(&r, first, &[v(7.0, 3.0)]);
    let whole = feature(&mut d, Make::Revolve { profiles: vec![ring.clone()], axis: Some(Y_AXIS), angle: "360".into() }, Join::New, None);
    let part = feature(&mut d, Make::Revolve { profiles: vec![ring.clone()], axis: Some(Y_AXIS), angle: "90".into() }, Join::New, None);
    let across = feature(&mut d, Make::Revolve { profiles: vec![ring.clone()], axis: Some(X_AXIS), angle: "400".into() }, Join::New, None);
    // A taper outward, inward, and both ways.
    let lean = |taper: &str, back: &str| Make::Extrude {
        profiles: vec![ring.clone()],
        distance: "3".into(),
        back: back.into(),
        taper: taper.into(),
        flip: false,
        through: false,
        both: false,
    };
    let out = feature(&mut d, lean("45", "0"), Join::New, None);
    let both = feature(&mut d, lean("-20", "3"), Join::New, None);
    let steep = feature(&mut d, lean("-70", "0"), Join::New, None);
    let r = e.run(&d);
    near(volume(&r, whole), PI * (81.0 - 25.0) * 6.0);
    near(volume(&r, part), PI * (81.0 - 25.0) * 6.0 / 4.0);
    let exact = |g: f64| (0..1000).map(|i| (i as f64 + 0.5) / 1000.0 * g).map(|k| (4.0 + 2.0 * k) * (6.0 + 2.0 * k)).sum::<f64>() * 3.0 / 1000.0;
    assert!((volume(&r, out) - exact(3.0)).abs() < 0.01);
    assert!((volume(&r, both) - 2.0 * exact(-3.0 * 20f64.to_radians().tan())).abs() < 0.01);
    assert!(r.problems[&across.0].contains("360"));
    assert!(r.problems[&steep.0].contains("steep"));
    assert_eq!(r.problems.len(), 2, "{:?}", r.problems);

    // A round rod along an L-shaped path, drawn on the upright plane.
    let (mut d, mut e) = (Design::default(), Evaluator::default());
    let mut s = Sketch::default();
    s.curve(Form::Circle { center: ORIGIN, radius: 3.0 });
    s.curve(Form::Circle { center: ORIGIN, radius: 2.0 });
    let rod = sketch(&mut d, On::Plane(Placement::default()), s);
    let upright = Placement { rot: DQuat::from_rotation_x(FRAC_PI_2), ..Default::default() };
    let mut s = Sketch::default();
    let (a, b) = (s.point(v(0.0, 30.0)), s.point(v(20.0, 30.0)));
    let (l, m) = (s.line(ORIGIN, a), s.line(a, b));
    let bend = s.attempt(&none(), |s| s.round_corner(a, 10.0, "10")).unwrap();
    let path = sketch(&mut d, On::Plane(upright), s);
    let r = e.run(&d);
    let tube = profile(&r, rod, &[v(2.5, 0.0)]);
    let form = Make::Sweep { profiles: vec![tube.clone()], path: Some(path), curves: vec![m, l, bend] };
    let pipe = feature(&mut d, form, Join::New, None);
    let r = e.run(&d);
    good(&r);
    let length = 20.0 + 10.0 + 10.0 * FRAC_PI_2;
    assert!((volume(&r, pipe) / (PI * 5.0 * length) - 1.0).abs() < 1e-3, "{}", volume(&r, pipe));

    // From a round hole-carrying area to a square one.
    let mut s = square(-6.0, -6.0, 12.0, 12.0);
    s.curve(Form::Circle { center: ORIGIN, radius: 2.0 });
    let high = sketch(&mut d, On::Plane(Placement::at(DVec3::Z * 15.0)), s);
    let r = e.run(&d);
    let form = Make::Loft { profiles: vec![tube, profile(&r, high, &[v(5.0, 5.0)])], smooth: false };
    let funnel = feature(&mut d, form, Join::New, None);
    let r = e.run(&d);
    good(&r);
    let got = volume(&r, funnel);
    assert!(got > PI * 5.0 * 15.0 && got < 140.0 * 15.0, "{got}");

    // A box hollowed out, open at the top.
    let (mut d, mut e) = (Design::default(), Evaluator::default());
    let base = sketch(&mut d, On::Plane(Placement::default()), square(0.0, 0.0, 30.0, 20.0));
    let r = e.run(&d);
    let solid = feature(&mut d, extrude(profile(&r, base, &[v(5.0, 5.0)]), "10"), Join::New, None);
    let r = e.run(&d);
    let top = face(&r, solid, Vec3::Z, true);
    let hollow = BodyId(d.add(Op::Shell { input: solid, faces: vec![top], thickness: "2".into() }, vec![Out::default()]), 0);
    let r = e.run(&d);
    good(&r);
    near(volume(&r, hollow), 6000.0 - 26.0 * 16.0 * 8.0);
    // Chamfer on the lower edges after hollowing out.
    let edges = &r.body(hollow).unwrap().part.edges;
    let low: Vec<EdgeRef> = (0..edges.len()).filter(|i| edges[*i].points.iter().all(|p| p.z.abs() < 1e-4)).map(|i| EdgeRef::new(edges, i as u32)).collect();
    assert_eq!(low.len(), 4);
    let bevel = BodyId(d.add(Op::Edges { kind: Finish::Chamfer, input: hollow, edges: low, size: "1".into() }, vec![Out::default()]), 0);
    let r = e.run(&d);
    good(&r);
    assert!(volume(&r, bevel) < volume(&r, hollow) - 45.0);
}

#[test]
fn odd_sketches_never_crash() {
    let mut seed = 99u64;
    let mut random = move |n: f64| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((seed >> 33) as f64 / 2f64.powi(31) * n * 4.0).floor() / 4.0
    };
    for round in 0..150 {
        let mut s = Sketch::default();
        // A coarse grid makes touching, doubled and tangent curves common.
        let p: Vec<Id> = (0..10).map(|_| v(random(12.0), random(12.0))).map(|p| s.point(p)).collect();
        for _ in 0..8 {
            let pick = |r: f64| p[(r as usize).min(9)];
            let (a, b, c) = (pick(random(10.0)), pick(random(10.0)), pick(random(10.0)));
            match random(3.0) as usize {
                0 if s.at(a) != s.at(b) => _ = s.line(a, b),
                1 => _ = s.curve(Form::Circle { center: a, radius: 0.5 + random(5.0) }),
                _ if s.at(a) != s.at(b) => {
                    let via = s.at(c);
                    s.arc_through(a, b, via);
                }
                _ => {}
            }
        }
        let o = Outline::new(&s);
        for i in 0..o.regions.len() {
            let r = &o.regions[i];
            let filled: f64 = r.fill.iter().map(|t| (t[1] - t[0]).perp_dot(t[2] - t[0]).abs() / 2.0).sum();
            assert!((filled - r.area).abs() < 1e-3 * r.area.max(1.0), "round {round}: {filled} and {}", r.area);
            assert!(o.pick(r.point).is_some());
        }
        // The areas together cover what their joined outline does.
        let all: Vec<usize> = (0..o.regions.len()).collect();
        let sum: f64 = o.regions.iter().map(|r| r.area).sum();
        let loops = o.loops(&all);
        let flat = |l: &Vec<ekcad_core::outline::Seg>| {
            let p: Vec<DVec2> = l.iter().flat_map(|g| g.flat()).collect();
            (0..p.len()).map(|i| p[i].perp_dot(p[(i + 1) % p.len()])).sum::<f64>() / 2.0
        };
        let joined: f64 = loops.iter().map(|l| flat(&l.outer) + l.holes.iter().map(flat).sum::<f64>()).sum();
        assert!((sum - joined).abs() < 1e-3 * sum.max(1.0), "round {round}: {sum} and {joined}");
        for (id, _) in s.curves.clone().iter().filter(|c| c.0 > 9) {
            let g = ekcad_core::outline::segs(&s, id)[0].point(0.4);
            let _ = s.clone().attempt(&none(), |s| s.trim(id, g));
            let _ = s.clone().attempt(&none(), |s| s.extend(id, g));
            let _ = s.clone().attempt(&none(), |s| s.offset(id, 0.7, "0.7", g + v(0.1, 0.2)));
        }
    }
}

#[test]
fn a_sketch_follows_the_body_it_was_snapped_to() {
    use ekcad_core::edit::{Snap, Spot};
    use ekcad_core::follow::{End, traces};
    let mut d = Design::default();
    let mut s = Sketch::default();
    let (_, sizes) = plate(&mut s, "30", "20");
    s.attempt(&none(), |_| Ok(())).unwrap();
    let base = sketch(&mut d, On::Plane(Placement::default()), s);
    let mut ev = Evaluator::default();
    let e = ev.run(&d);
    let body = feature(&mut d, extrude(profile(&e, base, &[v(15.0, 10.0)]), "4"), Join::New, None);
    let e = ev.run(&d);
    good(&e);

    // An upright along the back edge: corner to the right edge, 4 thick.
    let top = On::Face { body, face: face(&e, body, Vec3::Z, true), right: DVec3::X, last: Placement::at(DVec3::Z * 4.0) };
    let plane = Placement::at(DVec3::Z * 4.0);
    let b = e.body(body).unwrap();
    let edges = traces(body, &b.part, &b.place, &plane, None);
    assert_eq!(edges.len(), 4, "only the edges on top");
    let corner = edges.iter().enumerate().find_map(|(i, t)| t.places.iter().find(|p| p.1 == v(0.0, 20.0)).map(|p| Snap::End(i, p.0))).unwrap();
    let side = edges.iter().position(|t| t.places.iter().all(|p| p.1.x == 30.0)).unwrap();
    let mut s = Sketch::default();
    s.attempt(&none(), |s| {
        let spots = s.land(&edges, &[Spot { at: v(0.0, 20.0), snap: corner }, Spot { at: v(30.0, 16.0), snap: Snap::Edge(side) }]);
        assert!(matches!((spots[0].snap, spots[1].snap), (Snap::Point(_), Snap::On(_))));
        let (p, q) = (s.place(spots[0]), s.place(spots[1]));
        let lines = s.rectangle(p, q);
        let (a, b) = s.ends(lines[1]).unwrap();
        s.dimension(Link::Distance(a, b), "4", DVec2::ZERO);
        // Asking again adds nothing.
        let n = s.points.0.len();
        assert!(s.trace(&edges[side]).is_some());
        assert_eq!(s.points.0.len(), n);
        Ok(())
    })
    .unwrap();
    assert_eq!(left(&s), 0, "it is held by the body alone");
    assert_eq!(s.follows.0.len(), 3);
    assert!(s.follows.iter().all(|(_, f)| f.body == body && f.end != End::Center));
    let upright = sketch(&mut d, top, s);
    let e = ev.run(&d);
    good(&e);
    let last = feature(&mut d, extrude(profile(&e, upright, &[v(15.0, 18.0)]), "10"), Join::Add, Some(body));
    let e = ev.run(&d);
    good(&e);
    near(volume(&e, last), 30.0 * 20.0 * 4.0 + 30.0 * 4.0 * 10.0);
    assert!(d.step(upright).unwrap().needs().contains(&body.0));

    for (w, h) in [("45", "20"), ("45", "33"), ("12", "9"), ("30", "20")] {
        let Some(Op::Sketch { sketch, .. }) = d.step_mut(base).map(|s| &mut s.op) else { unreachable!() };
        sketch.set_formula(sizes[0], w, &none()).unwrap();
        sketch.set_formula(sizes[1], h, &none()).unwrap();
        let e = ev.run(&d);
        good(&e);
        let (w, h): (f64, f64) = (w.parse().unwrap(), h.parse().unwrap());
        near(volume(&e, last), w * h * 4.0 + w * 4.0 * 10.0);
    }

    // It survives saving, and stays where it was when the body goes.
    let mut d: Design = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
    good(&Evaluator::default().run(&d));
    d.remove_step(body.0);
    let Some(Op::Sketch { sketch, .. }) = d.step(upright).map(|s| &s.op) else { panic!("the drawing is gone") };
    assert!(sketch.follows.0.is_empty());
    good(&Evaluator::default().run(&d));
}

#[test]
fn copies_follow_what_they_were_made_from() {
    let mut s = Sketch::default();
    // A square ring segment, turned into a closed hexagon by a pattern.
    let turn = |i: f64| DVec2::from_angle(TAU / 6.0 * i) * 10.0;
    let (a, b) = (s.point(turn(0.0)), s.point(turn(1.0)));
    let l = s.line(a, b);
    let new = s.attempt(&none(), |s| s.ring(&[l], ORIGIN, 6, TAU)).unwrap();
    assert_eq!(new.len(), 5);
    assert_eq!(s.points.0.len(), 3 + 6, "neighbours share their corners");
    near(areas(&s)[0], 6.0 * 0.5 * 100.0 * (TAU / 6.0).sin());
    // Pulling one corner keeps it regular.
    s.pull(&[(a, v(20.0, 0.0))], &[a], &HashMap::new());
    assert!((areas(&s)[0] - 6.0 * 0.5 * 400.0 * (TAU / 6.0).sin()).abs() < 1.0);

    // Rows of a dimensioned circle: one size for all.
    let mut s = Sketch::default();
    let m = s.point(v(5.0, 5.0));
    let c = s.curve(Form::Circle { center: m, radius: 2.0 });
    let d = s.dimension(Link::Diameter(c), "4", DVec2::ZERO);
    let new = s.attempt(&none(), |s| s.rows(&[c], [3, 2], [v(10.0, 0.0), v(0.0, 8.0)])).unwrap();
    assert_eq!(new.len(), 5);
    s.set_formula(d, "6", &none()).unwrap();
    assert!(new.iter().all(|c| (s.round(*c).unwrap().1 - 3.0).abs() < 1e-6));
    assert_eq!(left(&s), 2, "only the first one can move");
    assert!(s.attempt(&none(), |s| s.ring(&[c], ORIGIN, 1, TAU)).is_err());
}

#[test]
fn drawing_with_symmetry() {
    // Two mirrors and three turns at once.
    let mut s = Sketch::default();
    s.symmetry = Symmetry { lines: vec![X_AXIS, Y_AXIS], turns: 1, center: ORIGIN };
    let (a, b) = (s.point(v(4.0, 3.0)), s.point(v(10.0, 0.0)));
    let l = s.line(a, b);
    let new = s.attempt(&none(), |s| s.symmetrize(&[l])).unwrap();
    assert_eq!(new.len(), 3);
    assert_eq!(s.points.0.len(), 3 + 6, "the point on the axis is shared");
    s.pull(&[(b, v(12.0, 5.0))], &[b], &HashMap::new());
    near(s.at(b).y, 0.0);
    assert!((s.at(b).x - 12.0).abs() < 0.01);
    assert_eq!(s.places(v(1.0, 2.0)).len(), 4);
    assert_eq!(s.with_images(&[l]).len(), 4);
    assert_eq!(s.with_images(&[a]).len(), 4);

    // Something that is symmetric already is not drawn twice.
    let mut s = Sketch::default();
    s.symmetry.lines = vec![Y_AXIS];
    let (p, q) = (s.point(v(-10.0, 0.0)), s.point(v(10.0, 6.0)));
    let lines = s.rectangle(p, q);
    let m = s.point(v(0.0, 3.0));
    let c = s.curve(Form::Circle { center: m, radius: 1.0 });
    let all: Vec<Id> = lines.iter().copied().chain([c]).collect();
    assert!(s.attempt(&none(), |s| s.symmetrize(&all)).unwrap().is_empty());
    assert_eq!(areas(&s).len(), 2);
    s.pull(&[(q, v(14.0, 6.0))], &[q], &HashMap::new());
    assert!((s.at(p).x + 14.0).abs() < 0.01);

    // Six petals with a mirror in each: every image matches.
    let mut s = Sketch::default();
    s.symmetry = Symmetry { lines: vec![X_AXIS], turns: 6, center: ORIGIN };
    let tip = s.point(v(20.0, 0.0));
    let side = s.point(v(12.0, 3.0));
    let c = s.curve(Form::Spline { through: vec![ORIGIN, side, tip], closed: false });
    let new = s.attempt(&none(), |s| s.symmetrize(&[c])).unwrap();
    assert_eq!(new.len(), 11);
    assert_eq!(areas(&s).len(), 6);
    let sizes = areas(&s);
    assert!(sizes.iter().all(|a| (a - sizes[0]).abs() < 1e-6), "{sizes:?}");
}

#[test]
fn free_curves() {
    let mut s = Sketch::default();
    // A square of control points gives a rounded shape inside it.
    let p: Vec<Id> = [v(0., 0.), v(20., 0.), v(20., 20.), v(0., 20.)].iter().map(|p| s.point(*p)).collect();
    let c = s.curve(Form::Control { points: p.clone(), closed: true });
    let a = areas(&s)[0];
    assert!(a > 100.0 && a < 300.0, "{a}");
    let new = s.add_point(c, v(10.0, 0.0)).unwrap();
    let Form::Control { points, .. } = s.form(c).clone() else { unreachable!() };
    assert_eq!(points, [p[0], new, p[1], p[2], p[3]]);
    // An open one starts and ends on its points.
    let ends = control(&[v(0., 0.), v(5., 9.), v(10., 0.)], false);
    assert!(ends[0].distance(v(0., 0.)) < 1e-9 && ends.last().unwrap().distance(v(10., 0.)) < 1e-9);

    // A wobbly stroke becomes a curve with few points that stays close.
    let at = |i: usize| {
        let t = i as f64 / 200.0 * TAU;
        DVec2::from_angle(t) * (20.0 + 4.0 * (3.0 * t).sin())
    };
    let stroke: Vec<DVec2> = (0..200).map(at).collect();
    let few = fit(&stroke, 0.2, true);
    assert!(few.len() < 30, "{}", few.len());
    let path = spline(&few, true);
    let far = stroke.iter().map(|p| path.windows(2).map(|w| p.distance((w[0] + w[1]) / 2.0)).fold(f64::MAX, f64::min)).fold(0.0, f64::max);
    assert!(far < 1.0, "{far}");
    // A straight stroke needs only its ends.
    assert_eq!(fit(&(0..50).map(|i| v(i as f64, 0.0)).collect::<Vec<_>>(), 0.2, false).len(), 2);

    let line = s.line(p[0], p[2]);
    s.add_point(line, v(10.0, 10.0)).unwrap();
    assert_eq!(s.connected(line).len(), 2);
}

#[test]
fn parts_of_a_sketch_can_be_copied() {
    let mut s = Sketch::default();
    let (lines, dims) = plate(&mut s, "wide", "20");
    let names: Names = vec![("wide".into(), "30".into())];
    s.set_formula(dims[1], &format!("d{} / 2", dims[0]), &names).unwrap();
    let cut = s.cutting(&lines, &names);
    assert_eq!(cut.rules.iter().filter(|r| r.1.size.is_some()).count(), 2);
    let new = s.attempt(&names, |s| Ok(s.paste(&cut, v(100.0, 0.0)))).unwrap();
    assert_eq!(new.len(), 4);
    let mut sizes = areas(&s);
    sizes.sort_by(f64::total_cmp);
    near(sizes[0], 450.0);
    near(sizes[1], 450.0);
    // The copy still follows its own dimensions, not those of the original.
    s.set_formula(dims[0], "40", &names).unwrap();
    let mut sizes = areas(&s);
    sizes.sort_by(f64::total_cmp);
    near(sizes[0], 450.0);
    near(sizes[1], 800.0);
}
