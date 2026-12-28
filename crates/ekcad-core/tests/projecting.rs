//! Edges of bodies brought into a sketch, and how they stay with the body.

use ekcad_core::design::{BodyId, Design, On, Op, Out, StepId};
use ekcad_core::eval::{Evaluated, Evaluator};
use ekcad_core::feature::{Finish, Form as Make, Join, Profile};
use ekcad_core::formula::Names;
use ekcad_core::geom::{Combine, EdgeRef, FaceRef, Part, Placed, Placement, combine};
use ekcad_core::mesh::TriMesh;
use ekcad_core::outline::Outline;
use ekcad_core::patch::{Mark, UNEVEN};
use ekcad_core::project::{Cast, Source, cast};
use ekcad_core::sketch::{Form, Id, Link, ORIGIN, Sketch, Symmetry, X_AXIS};
use ekcad_core::solve::freedom;
use glam::{DQuat, DVec2, DVec3, Vec3};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

fn v(x: f64, y: f64) -> DVec2 {
    DVec2::new(x, y)
}
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 2e-5 * b.abs().max(1.0), "{a} is not {b}");
}
/// Areas are measured on short straight pieces.
fn about(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-3 * b, "{a} is not {b}");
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
fn good(e: &Evaluated) {
    assert!(e.problems.is_empty(), "{:?}", e.problems);
}
fn volume(e: &Evaluated, id: BodyId) -> f64 {
    let part = &e.body(id).unwrap().part;
    assert!(part.trimesh().unwrap().is_watertight());
    part.volume()
}
fn sketch(d: &mut Design, on: On, sketch: Sketch) -> StepId {
    d.add(Op::Sketch { name: "Sketch".into(), hidden: false, on, sketch }, vec![])
}
fn drawing(d: &mut Design, id: StepId) -> &mut Sketch {
    let Some(Op::Sketch { sketch, .. }) = d.step_mut(id).map(|s| &mut s.op) else { panic!("no sketch") };
    sketch
}
fn solid(d: &mut Design, form: Make, join: Join, target: Option<BodyId>) -> BodyId {
    BodyId(d.add(Op::Feature { form, join, target }, vec![Out::default()]), 0)
}
fn extrude(e: &Evaluated, from: StepId, at: &[DVec2], distance: &str) -> Make {
    let o = &e.sketches[&from].outline;
    let regions = at.iter().map(|p| o.mark(o.pick(*p).unwrap_or_else(|| panic!("no area at {p}")))).collect();
    let profiles = vec![Profile { sketch: from, regions }];
    Make::Extrude { profiles, distance: distance.into(), back: "0".into(), taper: "0".into(), flip: false, through: false, both: false }
}
fn arc(center: DVec3, x: DVec3, y: DVec3, r: f64, from: f64, sweep: f64) -> Vec<Vec3> {
    (0..=40).map(|i| from + sweep * i as f64 / 40.0).map(|t| (center + (x * t.cos() + y * t.sin()) * r).as_vec3()).collect()
}
fn source(part: &Part, body: BodyId, n: usize) -> Source {
    Source { body, edge: EdgeRef::new(&part.edges, n as u32), rim: part.edges[n].clone() }
}
fn face(part: &Part, normal: Vec3) -> FaceRef {
    let n = (0..part.faces.len()).filter(|i| part.faces[*i].flat && part.faces[*i].normal.dot(normal) > 0.999);
    let top = n.max_by(|a, b| part.faces[*a].center.dot(normal).total_cmp(&part.faces[*b].center.dot(normal))).unwrap();
    FaceRef::new(&part.faces, top as u32)
}
/// Brings all edges of a face into a sketch, as one click does.
fn bring(s: &mut Sketch, e: &Evaluated, body: BodyId, face: &FaceRef, plane: &Placement) -> Vec<Id> {
    let b = e.body(body).unwrap();
    let to = plane.inverse().then(&b.place);
    let rims = b.part.rims(face);
    assert!(!rims.is_empty());
    s.attempt(&none(), |s| Ok(rims.into_iter().filter_map(|(edge, rim)| s.project(&b.part, &Source { body, edge, rim }, &to, false)).collect())).unwrap()
}

/// A plate with rounded corners and holes, whose sizes can be changed.
struct Plate {
    d: Design,
    ev: Evaluator,
    base: StepId,
    sizes: [Id; 2],
    round: Id,
    hole: Id,
    body: BodyId,
}
fn plate() -> Plate {
    let mut d = Design::default();
    let mut s = Sketch::default();
    let q = s.point(v(30.0, 20.0));
    let lines = s.rectangle(ORIGIN, q);
    let size = |s: &mut Sketch, l: Id, t: &str| {
        let (a, b) = s.ends(l).unwrap();
        s.dimension(Link::Distance(a, b), t, DVec2::ZERO)
    };
    let sizes = [size(&mut s, lines[0], "30"), size(&mut s, lines[1], "20")];
    let corner = s.ends(lines[1]).unwrap().1;
    let round = s.attempt(&none(), |s| s.round_corner(corner, 3.3333, "3.3333")).unwrap();
    let round = s.rules.iter().find(|(_, r)| r.link == Link::Radius(round)).unwrap().0;
    let m = s.point(v(10.0, 10.0));
    s.rule(Link::Fixed(m, v(10.0, 10.0)));
    let c = s.curve(Form::Circle { center: m, radius: 2.0 });
    let hole = s.dimension(Link::Diameter(c), "5", DVec2::ZERO);
    s.attempt(&none(), |_| Ok(())).unwrap();
    let base = sketch(&mut d, On::Plane(Placement::default()), s);
    let mut ev = Evaluator::default();
    let e = ev.run(&d);
    let body = solid(&mut d, extrude(&e, base, &[v(20.0, 5.0)], "4"), Join::New, None);
    good(&ev.run(&d));
    Plate { d, ev, base, sizes, round, hole, body }
}
fn flat_area(w: f64, h: f64, r: f64, hole: f64) -> f64 {
    w * h - (1.0 - PI / 4.0) * r * r - PI * hole * hole / 4.0
}

#[test]
fn every_kind_of_edge_from_every_side() {
    let here = Placement::default();
    let turned = |axis: DVec3, by: f64| Placement { rot: DQuat::from_axis_angle(axis, by), ..Placement::default() };
    // Straight: as it is, shortened by a tilt, and end on.
    let l = [Vec3::new(1.0, 2.0, 5.0), Vec3::new(11.0, 2.0, 5.0)];
    assert_eq!(cast(&l, &here), Some(Cast::Line { a: v(1.0, 2.0), b: v(11.0, 2.0), widest: false }));
    let Some(Cast::Line { a, b, .. }) = cast(&l, &turned(DVec3::Y, PI / 3.0)) else { panic!() };
    near(a.distance(b), 5.0);
    assert!(matches!(cast(&l, &turned(DVec3::Y, FRAC_PI_2)), Some(Cast::Dot(_))));

    // Round: the same circle from above and below, tilted, and from its side.
    let ring = arc(DVec3::new(4.0, 5.0, 6.0), DVec3::X, DVec3::Y, 7.0, 0.3, TAU);
    for by in [0.0, PI] {
        let Some(Cast::Circle { center, radius }) = cast(&ring, &turned(DVec3::X, by)) else { panic!() };
        near(radius, 7.0);
        near(center.x, 4.0);
        near(center.y.abs(), 5.0);
    }
    let Some(Cast::Path(p)) = cast(&ring, &turned(DVec3::X, PI / 3.0)) else { panic!() };
    assert_eq!(p[0], p[p.len() - 1]);
    let (lo, hi) = p.iter().fold((DVec2::MAX, DVec2::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
    let m = (lo + hi) / 2.0;
    for q in &p {
        near(((q.x - m.x) / 7.0).powi(2) + ((q.y - m.y) / 3.5).powi(2), 1.0);
    }
    let Some(Cast::Line { a, b, widest: true }) = cast(&ring, &turned(DVec3::X, FRAC_PI_2)) else { panic!() };
    near(a.distance(b), 14.0);

    // Arcs keep their direction, and reach their real width from the side.
    for (from, sweep) in [(0.4, 1.0), (2.0, 200f64.to_radians()), (1.0, -2.5), (5.0, 6.0)] {
        let e = arc(DVec3::new(-3.0, 1.0, 2.0), DVec3::X, DVec3::Y, 3.3333, from, sweep);
        for by in [0.0, PI] {
            let to = turned(DVec3::X, by);
            let Some(Cast::Arc { center, a, b, turned }) = cast(&e, &to) else { panic!("{from} {sweep}") };
            assert_eq!(turned, (sweep < 0.0) != (by > 0.0));
            let around = (b - center).to_angle() - (a - center).to_angle();
            near(around.rem_euclid(TAU), sweep.abs());
            for p in cast(&e, &to).unwrap().line() {
                near(p.distance(center), 3.3333);
            }
        }
    }
    let e = arc(DVec3::ZERO, DVec3::X, DVec3::Y, 5.0, -10f64.to_radians(), 200f64.to_radians());
    let Some(Cast::Line { a, b, widest: true }) = cast(&e, &turned(DVec3::X, FRAC_PI_2)) else { panic!() };
    near(a.distance(b), 10.0);
    // An arc that does not reach its widest place ends at its own ends.
    let e = arc(DVec3::ZERO, DVec3::X, DVec3::Y, 5.0, 60f64.to_radians(), 60f64.to_radians());
    let Some(Cast::Line { a, b, .. }) = cast(&e, &turned(DVec3::X, FRAC_PI_2)) else { panic!() };
    near(a.distance(b), 5.0);
}

#[test]
fn a_whole_face_becomes_an_outline_that_follows() {
    let Plate { mut d, mut ev, base, sizes, round, hole, body } = plate();
    let e = ev.run(&d);
    // Drawn well above it, on a plane that is turned.
    let plane = Placement { pos: DVec3::new(3.0, -2.0, 25.0), rot: DQuat::from_rotation_z(17f64.to_radians()), scale: 1.0 };
    let top = face(&e.body(body).unwrap().part, Vec3::Z);
    let mut s = Sketch::default();
    let all = bring(&mut s, &e, body, &top, &plane);
    assert_eq!(all.len(), 6, "four sides, a corner and a hole");
    assert_eq!(left(&s), 0, "nothing can move");
    assert!(all.iter().all(|c| s.is_linked(*c)));
    let a = areas(&s);
    assert_eq!(a.len(), 2);
    about(a[0], PI * 6.25);
    about(a[1], flat_area(30.0, 20.0, 3.3333, 5.0));

    // Once more, and the same face from below, adds nothing.
    let before = s.clone();
    assert_eq!(bring(&mut s, &e, body, &top, &plane), all);
    let under = face(&e.body(body).unwrap().part, Vec3::NEG_Z);
    bring(&mut s, &e, body, &under, &plane);
    assert_eq!(s.curves, before.curves);
    assert_eq!(s.points, before.points);

    let at = plane.inverse().point(DVec3::new(20.0, 5.0, 25.0)).truncate();
    let up = sketch(&mut d, On::Plane(plane), s);
    let e = ev.run(&d);
    good(&e);
    let copy = solid(&mut d, extrude(&e, up, &[at], "2"), Join::New, None);
    good(&ev.run(&d));
    for (w, h, r, o) in [("42", "20", "3.3333", "5"), ("42", "31", "6", "8"), ("25", "18", "1", "3"), ("30", "20", "3.3333", "5")] {
        let k = drawing(&mut d, base);
        for (id, t) in [(sizes[0], w), (sizes[1], h), (round, r), (hole, o)] {
            k.set_formula(id, t, &none()).unwrap();
        }
        let e = ev.run(&d);
        good(&e);
        let [w, h, r, o] = [w, h, r, o].map(|t| t.parse::<f64>().unwrap());
        near(volume(&e, copy), 2.0 * flat_area(w, h, r, o));
    }

    // It is the same after saving, and drawn as before without the body.
    let mut d: Design = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
    let e = Evaluator::default().run(&d);
    good(&e);
    near(volume(&e, copy), 2.0 * flat_area(30.0, 20.0, 3.3333, 5.0));
    d.remove_step(body.0);
    assert!(drawing(&mut d, up).follows.0.is_empty());
    let e = Evaluator::default().run(&d);
    good(&e);
    near(volume(&e, copy), 2.0 * flat_area(30.0, 20.0, 3.3333, 5.0));
}

#[test]
fn a_tilted_plane_gives_ellipses_that_close() {
    let Plate { mut d, mut ev, base, hole, body, .. } = plate();
    let e = ev.run(&d);
    let tilt = 40f64.to_radians();
    let plane = Placement { pos: DVec3::new(0.0, 0.0, 30.0), rot: DQuat::from_rotation_x(tilt), scale: 1.0 };
    let top = face(&e.body(body).unwrap().part, Vec3::Z);
    let mut s = Sketch::default();
    let all = bring(&mut s, &e, body, &top, &plane);
    assert_eq!(all.iter().filter(|c| matches!(s.form(**c), Form::Cast { .. })).count(), 2, "the corner and the hole");
    let a = areas(&s);
    assert_eq!(a.len(), 2, "the outline is closed");
    let is = |a: f64, b: f64| assert!((a - b).abs() < 2e-3 * b, "{a} is not {b}");
    is(a[0], PI * 6.25 * tilt.cos());
    is(a[1], flat_area(30.0, 20.0, 3.3333, 5.0) * tilt.cos());
    let oval = *all.iter().find(|c| matches!(s.form(**c), Form::Cast { ends, .. } if ends.is_empty())).unwrap();

    // It follows, and goes on as a curve of its own once it is let go.
    let up = sketch(&mut d, On::Plane(plane), s);
    drawing(&mut d, base).set_formula(hole, "9", &none()).unwrap();
    let e = ev.run(&d);
    good(&e);
    let mut s = e.sketches[&up].sketch.clone();
    is(areas(&s)[0], PI * 81.0 / 4.0 * tilt.cos());
    let n = s.points.0.len();
    s.unlink(&[oval]);
    s.attempt(&none(), |_| Ok(())).unwrap();
    assert!(!s.is_linked(oval) && s.points.0.len() > n + 3);
    is(areas(&s)[0], PI * 81.0 / 4.0 * tilt.cos());
    assert!(left(&s) > 5);
    assert_eq!(s.follows.iter().filter(|f| f.0 == oval).count(), 0);

    // Copies of such a curve are told apart from copies that work.
    let Some(c) = all.iter().copied().find(|c| matches!(s.form(*c), Form::Cast { .. })) else { panic!() };
    assert!(s.attempt(&none(), |s| s.mirror(&[c], X_AXIS)).unwrap_err().contains("Unlink"));
    let cutting = s.cutting(&[c], &none());
    assert!(cutting.follows.0.is_empty() && matches!(cutting.form(c), Form::Spline { .. }));
    let new = s.attempt(&none(), |s| Ok(s.paste(&cutting, v(50.0, 0.0)))).unwrap();
    assert!(!s.is_linked(new[0]));
    s.symmetry = Symmetry { lines: vec![X_AXIS], turns: 1, center: ORIGIN };
    assert!(s.symmetrize(&[c]).unwrap().is_empty());
}

#[test]
fn a_moved_and_scaled_body_takes_the_drawing_along() {
    let Plate { mut d, mut ev, body, .. } = plate();
    let e = ev.run(&d);
    let plane = Placement::at(DVec3::Z * 9.0);
    let top = face(&e.body(body).unwrap().part, Vec3::Z);
    let mut s = Sketch::default();
    bring(&mut s, &e, body, &top, &plane);
    let up = sketch(&mut d, On::Plane(plane), s);
    good(&ev.run(&d));
    let put = |d: &mut Design, place| d.step_mut(body.0).unwrap().outs[0].place = place;
    put(&mut d, Placement { pos: DVec3::new(7.0, 3.0, 1.0), rot: DQuat::from_rotation_z(0.7), scale: 1.5 });
    let e = ev.run(&d);
    good(&e);
    about(areas(&e.sketches[&up].sketch)[1], flat_area(30.0, 20.0, 3.3333, 5.0) * 2.25);

    // Tilted, its circles are none here: the drawing stays, and that is said.
    put(&mut d, Placement { rot: DQuat::from_rotation_x(1.0), ..Placement::default() });
    let e = ev.run(&d);
    assert!(e.problems[&up].contains("another shape"));
    put(&mut d, Placement::default());
    let e = ev.run(&d);
    good(&e);
    about(areas(&e.sketches[&up].sketch)[1], flat_area(30.0, 20.0, 3.3333, 5.0));
}

#[test]
fn what_is_left_of_a_trimmed_edge_still_follows() {
    let Plate { mut d, mut ev, base, sizes, body, .. } = plate();
    let e = ev.run(&d);
    let plane = Placement::at(DVec3::Z * 9.0);
    let part = e.body(body).unwrap().part.clone();
    let flat = |n: &usize, y: f64| part.edges[*n].points.iter().all(|p| p.y as f64 == y && p.z == 4.0);
    let front = (0..part.edges.len()).find(|n| flat(n, 0.0)).unwrap();
    let mut s = Sketch::default();
    let line = s.attempt(&none(), |s| Ok(s.project(&part, &source(&part, body, front), &plane.inverse(), false))).unwrap().unwrap();
    // Two lines across take out the middle.
    for x in [8.0, 15.0] {
        let (a, b) = (s.point(v(x, -5.0)), s.point(v(x, 5.0)));
        s.rule(Link::Fixed(a, v(x, -5.0)));
        s.rule(Link::Fixed(b, v(x, 5.0)));
        s.line(a, b);
    }
    s.attempt(&none(), |s| s.trim(line, v(12.0, 0.0))).unwrap();
    assert_eq!(left(&s), 0);
    let pieces: Vec<f64> = s.curves.iter().filter(|(id, c)| *id > 9 && !c.construction).filter_map(|(id, _)| s.ends(id)).map(|(a, b)| s.at(a).distance(s.at(b))).collect();
    assert_eq!(pieces.len(), 4);
    assert!(pieces.iter().any(|l| (l - 8.0).abs() < 1e-6) && pieces.iter().any(|l| (l - 15.0).abs() < 1e-6));
    let up = sketch(&mut d, On::Plane(plane), s);
    drawing(&mut d, base).set_formula(sizes[0], "50", &none()).unwrap();
    let e = ev.run(&d);
    good(&e);
    let s = &e.sketches[&up].sketch;
    let longest = s.curves.iter().filter(|(id, c)| *id > 9 && !c.construction).filter_map(|(id, _)| s.ends(id)).map(|(a, b)| s.at(a).distance(s.at(b))).fold(0.0, f64::max);
    near(longest, 35.0);

    // A trimmed circle keeps its size and its place.
    let e = ev.run(&d);
    let part = e.body(body).unwrap().part.clone();
    let ring = (0..part.edges.len()).find(|n| part.edges[*n].points.len() > 4 && part.edges[*n].points.iter().all(|p| p.z == 4.0) && part.edges[*n].points[0].distance(*part.edges[*n].points.last().unwrap()) < 1e-4).unwrap();
    let mut s = Sketch::default();
    let c = s.project(&part, &source(&part, body, ring), &plane.inverse(), false).unwrap();
    let (a, b) = (s.point(v(0.0, 10.0)), s.point(v(20.0, 10.0)));
    s.rule(Link::Fixed(a, v(0.0, 10.0)));
    s.rule(Link::Fixed(b, v(20.0, 10.0)));
    s.line(a, b);
    s.attempt(&none(), |s| s.trim(c, v(10.0, 13.0))).unwrap();
    assert_eq!(left(&s), 0);
    about(areas(&s)[0], PI * 6.25 / 2.0);
    // Cutting it all away takes the helper along.
    let mut s = Sketch::default();
    let c = s.project(&part, &source(&part, body, ring), &plane.inverse(), false).unwrap();
    s.attempt(&none(), |s| s.trim(c, v(10.0, 13.0))).unwrap();
    assert!(s.is_empty(), "{:?}", s.curves);
}

#[test]
fn letting_go_of_one_side_leaves_the_others() {
    let Plate { mut ev, d, body, .. } = plate();
    let e = ev.run(&d);
    let top = face(&e.body(body).unwrap().part, Vec3::Z);
    let mut s = Sketch::default();
    let all = bring(&mut s, &e, body, &top, &Placement::default());
    let before = areas(&s);
    let line = all.iter().copied().find(|c| s.form(*c).is_line()).unwrap();
    s.unlink(&[line]);
    s.attempt(&none(), |_| Ok(())).unwrap();
    // Its ends belong to the neighbours as well, which stay with the body.
    assert!(all.iter().filter(|c| **c != line).all(|c| s.is_linked(*c)));
    s.unlink(&all);
    s.attempt(&none(), |_| Ok(())).unwrap();
    assert!(s.follows.0.is_empty() && all.iter().all(|c| !s.is_linked(*c)));
    assert!(left(&s) >= 10);
    areas(&s).iter().zip(&before).for_each(|(a, b)| about(*a, *b));
}

#[test]
fn an_edge_that_goes_away_leaves_its_drawing() {
    let Plate { mut d, mut ev, body, .. } = plate();
    let e = ev.run(&d);
    let part = e.body(body).unwrap().part.clone();
    // A chamfer on the upright corner, then the outline of what it gives.
    let corner = (0..part.edges.len()).find(|n| part.edges[*n].points.iter().all(|p| p.x == 30.0 && p.y == 0.0)).unwrap();
    let edges = vec![EdgeRef::new(&part.edges, corner as u32)];
    let cut = BodyId(d.add(Op::Edges { kind: Finish::Chamfer, input: body, edges, size: "4".into() }, vec![Out::default()]), 0);
    let e = ev.run(&d);
    good(&e);
    let plane = Placement::at(DVec3::Z * 9.0);
    let top = face(&e.body(cut).unwrap().part, Vec3::Z);
    let mut s = Sketch::default();
    assert_eq!(bring(&mut s, &e, cut, &top, &plane).len(), 7);
    let whole = areas(&s)[1];
    let up = sketch(&mut d, On::Plane(plane), s);
    good(&ev.run(&d));
    let Some(Op::Edges { size, .. }) = d.step_mut(cut.0).map(|s| &mut s.op) else { panic!() };
    *size = "6".into();
    let e = ev.run(&d);
    good(&e);
    about(areas(&e.sketches[&up].sketch)[1], whole - (36.0 - 16.0) / 2.0);
}

#[test]
fn the_sides_of_a_face_on_a_mesh() {
    // A box of twelve triangles.
    let size = Vec3::new(20.0, 12.0, 8.0);
    let mut m = TriMesh::default();
    for axis in 0..3 {
        for high in [false, true] {
            let p = |i: f32, j: f32| {
                let mut c = [0.0; 3];
                (c[axis], c[(axis + 1) % 3], c[(axis + 2) % 3]) = (if high { size[axis] } else { 0.0 }, size[(axis + 1) % 3] * i, size[(axis + 2) % 3] * j);
                Vec3::from(c)
            };
            let (a, b, c, e) = (p(0.0, 0.0), p(1.0, 0.0), p(1.0, 1.0), p(0.0, 1.0));
            for t in if high { [[a, b, c], [a, c, e]] } else { [[a, c, b], [a, e, c]] } {
                let n = m.positions.len() as u32;
                m.positions.extend(t);
                m.colors.extend([[200, 200, 200, 255]; 3]);
                m.tris.push([n, n + 1, n + 2]);
            }
        }
    }
    m.rest = m.positions.clone();
    let part = Part::mesh(m, None).unwrap();
    let (dist, _, tri) = part.hit(Vec3::new(5.0, 5.0, 50.0), Vec3::NEG_Z).unwrap();
    let mark = Mark::new(&part, Vec3::new(5.0, 5.0, 50.0 - dist), UNEVEN, None);
    let made = FaceRef::made(mark, &part.patch_at(tri, &mark).unwrap());
    let rims = part.rims(&made);
    assert_eq!(rims.len(), 4);
    for (edge, rim) in &rims {
        assert_eq!(part.rim(edge).unwrap().points, rim.points);
    }
    let mut s = Sketch::default();
    for scale in [1.0, 2.0] {
        let to = Placement { scale, ..Placement::at(DVec3::X * 100.0) };
        if scale == 1.0 {
            rims.iter().for_each(|(edge, rim)| _ = s.project(&part, &Source { body: BodyId(7, 0), edge: edge.clone(), rim: rim.clone() }, &to, false));
        } else {
            assert!(s.catch_up(|f| f.find(&part, &to, &Placement::default())));
        }
        s.attempt(&none(), |_| Ok(())).unwrap();
        assert_eq!((areas(&s).len(), left(&s)), (1, 0));
        about(areas(&s)[0], 240.0 * scale * scale);
    }
}

/// A box of triangles, starting with any of them.
fn block(low: Vec3, high: Vec3, first: usize) -> TriMesh {
    let mut tris = vec![];
    for axis in 0..3 {
        for up in [false, true] {
            let p = |i: bool, j: bool| {
                let mut c = [0.0; 3];
                let of = |a: usize, h: bool| if h { high[a] } else { low[a] };
                (c[axis], c[(axis + 1) % 3], c[(axis + 2) % 3]) = (of(axis, up), of((axis + 1) % 3, i), of((axis + 2) % 3, j));
                Vec3::from(c)
            };
            let (a, b, c, e) = (p(false, false), p(true, false), p(true, true), p(false, true));
            tris.extend(if up { [[a, b, c], [a, c, e]] } else { [[a, c, b], [a, e, c]] });
        }
    }
    tris.rotate_left(first);
    let positions: Vec<Vec3> = tris.into_iter().flatten().collect();
    TriMesh {
        tris: (0..positions.len() as u32 / 3).map(|i| [i * 3, i * 3 + 1, i * 3 + 2]).collect(),
        colors: vec![[200, 200, 200, 255]; positions.len()],
        rest: positions.clone(),
        positions,
        ..Default::default()
    }
}
fn made_at(part: &Part, at: Vec3) -> FaceRef {
    let (d, _, tri) = part.hit(at + Vec3::Z * 50.0, Vec3::NEG_Z).unwrap();
    let mark = Mark::new(part, at + Vec3::Z * (50.0 - d), UNEVEN, None);
    FaceRef::made(mark, &part.patch_at(tri, &mark).unwrap())
}

#[test]
fn a_hole_that_moves_in_a_mesh_is_not_mixed_up() {
    // A plate with holes: the first one moves, the others stay.
    let plate = |at: Vec3, first: usize, more: bool| {
        let place = |m: TriMesh| (Placed { part: std::sync::Arc::new(Part::mesh(m, None).unwrap()), place: Placement::default() }, false);
        let hole = |at: Vec3, w: f32| place(block(at.with_z(-1.0), Vec3::new(at.x + w, at.y + w, 9.0), first));
        let mut all = vec![place(block(Vec3::ZERO, Vec3::new(40.0, 30.0, 8.0), first)), hole(at, 6.0)];
        if more {
            all.extend([hole(Vec3::new(31.0, 3.0, 0.0), 6.0), hole(Vec3::new(31.0, 20.0, 0.0), 4.0)]);
        }
        combine(Combine::Subtract, &all).unwrap()
    };
    let here = Placement::default();
    for more in [false, true] {
        let part = plate(Vec3::new(17.0, 12.0, 0.0), 0, more);
        let face = made_at(&part, Vec3::new(1.0, 1.0, 8.0));
        let rims = part.rims(&face);
        assert_eq!(rims.len(), if more { 16 } else { 8 });
        let mut start = Sketch::default();
        start.attempt(&none(), |s| Ok(rims.into_iter().for_each(|(edge, rim)| _ = s.project(&part, &Source { body: BodyId(7, 0), edge, rim }, &here, false)))).unwrap();
        for x in (2..=24).step_by(2) {
            for y in (2..=22).step_by(4) {
                let now = plate(Vec3::new(x as f32, y as f32, 0.0), (x + y) % 12, more);
                let mut s = start.clone();
                assert!(s.catch_up(|f| f.find(&now, &here, &here)), "{x} {y}");
                let a = areas(&s);
                if more {
                    assert_eq!(a.len(), 4);
                    about(a[0], 16.0);
                    about(a[1], 36.0);
                    about(a[2], 36.0);
                } else {
                    assert_eq!(a.len(), 2);
                    about(a[0], 36.0);
                }
                about(a[a.len() - 1], if more { 1112.0 } else { 1164.0 });
                let at = Outline::new(&s).pick(v(x as f64 + 3.0, y as f64 + 3.0));
                assert!(at.is_some_and(|i| Outline::new(&s).regions[i].area < 40.0), "{x} {y}");
            }
        }
        // Gone altogether.
        let whole = Part::mesh(block(Vec3::ZERO, Vec3::new(40.0, 30.0, 8.0), 3), None).unwrap();
        let mut s = start.clone();
        assert!(!s.catch_up(|f| f.find(&whole, &here, &here)));
        assert_eq!(areas(&s), areas(&start));
    }
}

#[test]
fn overlapping_shells_give_the_face_that_was_shown() {
    let mut m = block(Vec3::ZERO, Vec3::new(20.0, 20.0, 8.0), 0);
    let b = block(Vec3::new(11.0, 7.0, 1.0), Vec3::new(37.0, 13.0, 8.0), 5);
    let n = m.positions.len() as u32;
    m.positions.extend(&b.positions);
    m.rest.extend(&b.rest);
    m.colors.extend(&b.colors);
    m.tris.extend(b.tris.iter().map(|t| t.map(|i| i + n)));
    let part = Part::mesh(m, None).unwrap();
    let mut seen = 0;
    for i in 0..400 {
        let at = Vec3::new(0.3 + (i % 25) as f32 * 1.44, 0.3 + (i / 25) as f32 * 1.21, 60.0);
        let Some((d, _, tri)) = part.hit(at, Vec3::NEG_Z).filter(|h| h.1.z > 0.9) else { continue };
        let mark = Mark::new(&part, at - Vec3::Z * d, UNEVEN, None);
        let patch = part.patch_at(tri, &mark).unwrap();
        seen += 1;
        let face = FaceRef::made(mark, &patch);
        assert_eq!(part.rims(&face).len(), patch.rims.len());
        // Also when nothing is remembered any more.
        let fresh = Part::mesh(part.trimesh().unwrap(), None).unwrap();
        let again = fresh.patch(&mark, face.normal).unwrap();
        assert_eq!((again.rims.len(), again.tris.len()), (patch.rims.len(), patch.tris.len()));
    }
    assert!(seen > 100);
}

fn rectangle(d: &mut Design, ev: &mut Evaluator) -> (StepId, BodyId, [Id; 4]) {
    let mut s = Sketch::default();
    let ps = [v(0.0, 0.0), v(30.0, 0.0), v(30.0, 20.0), v(0.0, 20.0)].map(|p| s.point(p));
    (0..4).for_each(|i| _ = s.line(ps[i], ps[(i + 1) % 4]));
    let base = sketch(d, On::Plane(Placement::default()), s);
    let e = ev.run(d);
    let body = solid(d, extrude(&e, base, &[v(15.0, 10.0)], "4"), Join::New, None);
    (base, body, ps)
}

#[test]
fn edges_that_no_longer_meet_are_not_drawn_askew() {
    for corner in 0..4 {
        let (mut d, mut ev) = (Design::default(), Evaluator::default());
        let (base, body, ps) = rectangle(&mut d, &mut ev);
        let e = ev.run(&d);
        let plane = Placement::at(DVec3::Z * 9.0);
        let mut s = Sketch::default();
        bring(&mut s, &e, body, &face(&e.body(body).unwrap().part, Vec3::Z), &plane);
        let up = sketch(&mut d, On::Plane(plane), s);
        good(&ev.run(&d));
        // Rounding a corner takes it away from both of its sides.
        let old = drawing(&mut d, base).clone();
        drawing(&mut d, base).attempt(&none(), |s| s.round_corner(ps[corner], 5.0, "5")).unwrap();
        let e = ev.run(&d);
        assert!(e.problems[&up].contains("another shape"));
        about(areas(&e.sketches[&up].sketch)[0], 600.0);
        *drawing(&mut d, base) = old;
        good(&ev.run(&d));
    }
}

#[test]
fn all_corners_of_a_projected_outline_can_be_rounded() {
    let (mut d, mut ev) = (Design::default(), Evaluator::default());
    let (base, body, ps) = rectangle(&mut d, &mut ev);
    let e = ev.run(&d);
    let mut s = Sketch::default();
    let plane = Placement::at(DVec3::Z * 9.0);
    bring(&mut s, &e, body, &face(&e.body(body).unwrap().part, Vec3::Z), &plane);
    let corners: Vec<Id> = s.points.iter().map(|p| p.0).filter(|p| s.uses(*p) == 2 && *p > 9).collect();
    assert_eq!(corners.len(), 4);
    for (i, c) in corners.into_iter().enumerate() {
        s.attempt(&none(), |s| s.round_corner(c, 2.0, "2")).unwrap_or_else(|e| panic!("{i}: {e}"));
        assert_eq!(left(&s), 0, "after corner {i}");
    }
    let is = |s: &Sketch, w: f64, h: f64| about(areas(s)[0], w * h - (4.0 - PI) * 4.0);
    is(&s, 30.0, 20.0);
    let up = sketch(&mut d, On::Plane(plane), s);
    for (p, to) in [(ps[1], v(44.0, 0.0)), (ps[2], v(44.0, 27.0)), (ps[3], v(0.0, 27.0))] {
        drawing(&mut d, base).points.get_mut(p).map(|q| *q = to);
    }
    let e = ev.run(&d);
    good(&e);
    is(&e.sketches[&up].sketch, 44.0, 27.0);
}

#[test]
fn a_side_that_leans_more_is_still_followed() {
    let (mut d, mut ev) = (Design::default(), Evaluator::default());
    let mut s = Sketch::default();
    let ps = [v(0.0, 0.0), v(30.0, 0.0), v(10.0, 10.0)].map(|p| s.point(p));
    (0..3).for_each(|i| _ = s.line(ps[i], ps[(i + 1) % 3]));
    let base = sketch(&mut d, On::Plane(Placement::default()), s);
    let e = ev.run(&d);
    let body = solid(&mut d, extrude(&e, base, &[v(12.0, 4.0)], "4"), Join::New, None);
    let e = ev.run(&d);
    let mut s = Sketch::default();
    bring(&mut s, &e, body, &face(&e.body(body).unwrap().part, Vec3::Z), &Placement::default());
    let up = sketch(&mut d, On::Plane(Placement::at(DVec3::Z * 9.0)), s);
    for h in [10.0, 16.0, 20.0, 30.0, 6.0] {
        drawing(&mut d, base).points.get_mut(ps[2]).map(|q| *q = v(10.0, h));
        let e = ev.run(&d);
        good(&e);
        about(areas(&e.sketches[&up].sketch)[0], 15.0 * h);
    }
}

#[test]
fn a_drawing_is_free_once_its_body_is_deleted_and_can_be_linked_again() {
    for tilt in [0.0, 0.6] {
        let Plate { mut d, mut ev, base, hole, body, .. } = plate();
        let e = ev.run(&d);
        let plane = Placement { pos: DVec3::Z * 30.0, rot: DQuat::from_rotation_x(tilt), scale: 1.0 };
        let top = face(&e.body(body).unwrap().part, Vec3::Z);
        let mut s = Sketch::default();
        let all = bring(&mut s, &e, body, &top, &plane);
        let up = sketch(&mut d, On::Plane(plane), s.clone());

        // Let go and brought in again, it follows as before.
        let k = drawing(&mut d, up);
        k.unlink(&all);
        k.attempt(&none(), |_| Ok(())).unwrap();
        assert!(k.follows.0.is_empty() && left(k) > 5);
        bring(k, &e, body, &top, &plane);
        assert!(all.iter().all(|c| k.is_linked(*c)));
        assert_eq!((k.curves.0.len(), k.points.0.len(), left(k)), (s.curves.0.len(), s.points.0.len(), 0));
        drawing(&mut d, base).set_formula(hole, "8", &none()).unwrap();
        let e = ev.run(&d);
        good(&e);
        let a = areas(&e.sketches[&up].sketch)[0];
        assert!((a - PI * 16.0 * tilt.cos()).abs() < 2e-3 * a);

        d.remove_step(body.0);
        let k = drawing(&mut d, up);
        assert!(left(k) > 5 && !k.curves.iter().any(|c| matches!(c.1.form, Form::Cast { .. })));
        assert!(!k.rules.iter().any(|(_, r)| matches!(r.link, Link::Held(..) | Link::Fixed(..))));
        assert_eq!(areas(k).len(), 2);
    }
}

#[test]
fn a_second_click_only_takes_out_what_it_brought() {
    let (mut d, mut ev) = (Design::default(), Evaluator::default());
    let (_, body, _) = rectangle(&mut d, &mut ev);
    let e = ev.run(&d);
    let b = e.body(body).unwrap();
    let here = Placement::default();
    let sources = |n: Vec3| -> Vec<Source> { b.part.rims(&face(&b.part, n)).into_iter().map(|(edge, rim)| Source { body, edge, rim }).collect() };
    let add = |s: &mut Sketch, l: &[Source]| s.attempt(&none(), |s| Ok(l.iter().for_each(|f| _ = s.project(&b.part, f, &here, false)))).unwrap();
    let (top, side) = (sources(Vec3::Z), sources(Vec3::X));
    let upright = b.part.edges.iter().position(|e| e.points[0].distance(e.points[1]) == 4.0).unwrap();
    let upright = [source(&b.part, body, upright)];
    let mut s = Sketch::default();
    assert_eq!(s.brought(&b.part, &top, &here), None);
    add(&mut s, &top);
    // Seen end on, these look like something that is there already.
    assert_eq!(s.brought(&b.part, &side, &here), None);
    assert_eq!(s.brought(&b.part, &upright, &here), None);
    let before = (s.curves.clone(), s.points.clone());
    add(&mut s, &side);
    add(&mut s, &upright);
    assert_eq!(before, (s.curves.clone(), s.points.clone()));
    assert_eq!(s.brought(&b.part, &upright, &here), None);
    // One side out: the corners stay for the others, and do not listen to it any more.
    let one = s.brought(&b.part, &top[..1], &here).unwrap();
    assert_eq!(one.len(), 1);
    s.delete(&one);
    assert_eq!(s.curves.0.len(), before.0.0.len() - 1);
    add(&mut s, &top);
    let all = s.brought(&b.part, &top, &here).unwrap();
    assert_eq!(all.len(), 4);
    s.delete(&all);
    assert!(s.is_empty());

    // On a leaning plane two neighbours show, and share an edge.
    let to = Placement { rot: DQuat::from_euler(glam::EulerRot::XYZ, 0.5, 0.6, 0.0), ..here };
    let add = |s: &mut Sketch, l: &[Source]| s.attempt(&none(), |s| Ok(l.iter().for_each(|f| _ = s.project(&b.part, f, &to, false)))).unwrap();
    let mut s = Sketch::default();
    add(&mut s, &top);
    add(&mut s, &side);
    let out = s.brought(&b.part, &side, &to).unwrap();
    assert_eq!(out.len(), 3);
    s.delete(&out);
    assert_eq!(s.brought(&b.part, &top, &to).unwrap().len(), 4);
}

#[test]
fn lines_drawn_by_hand_can_start_to_follow() {
    let (mut d, mut ev) = (Design::default(), Evaluator::default());
    let (base, body, ps) = rectangle(&mut d, &mut ev);
    let e = ev.run(&d);
    let mut s = Sketch::default();
    let qs = [v(30.0, 20.0), v(0.0, 20.0), v(0.0, 0.0), v(30.0, 0.0)].map(|p| s.point(p));
    (0..4).for_each(|i| _ = s.line(qs[i], qs[(i + 1) % 4]));
    let n = s.curves.0.len();
    let all = bring(&mut s, &e, body, &face(&e.body(body).unwrap().part, Vec3::Z), &Placement::default());
    assert_eq!((s.curves.0.len(), left(&s)), (n, 0));
    assert!(all.iter().all(|c| s.is_linked(*c)));
    let up = sketch(&mut d, On::Plane(Placement::at(DVec3::Z * 9.0)), s);
    for p in [ps[1], ps[2]] {
        drawing(&mut d, base).points.get_mut(p).map(|q| q.x = 50.0);
    }
    let e = ev.run(&d);
    good(&e);
    about(areas(&e.sketches[&up].sketch)[0], 1000.0);
}
