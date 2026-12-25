//! Work planes, stretching, mirrors and patterns.

use ekcad_core::design::{BodyId, Copies, Design, Hinge, On, Op, Out, Side, StepId, WorkPlane};
use ekcad_core::eval::{Evaluated, Evaluator, world_bounds};
use ekcad_core::feature::Finish;
use ekcad_core::geom::{Combine, EdgeRef, FaceRef, Part, Placement};
use ekcad_core::shape::{Kind, Shape};
use glam::{DQuat, DVec3, Vec3};
use std::f64::consts::PI;

fn close(a: f64, b: f64, share: f64) {
    assert!((a - b).abs() <= b.abs() * share, "{a} is not within {}% of {b}", share * 100.0);
}
fn same(a: DVec3, b: DVec3) {
    assert!(a.distance(b) < 1e-4, "{a} is not {b}");
}
fn add(d: &mut Design, kind: Kind, size: DVec3, at: DVec3, color: u8) -> BodyId {
    let shape = Shape { width: size.x, depth: size.y, height: size.z, ..Shape::new(kind) };
    let out = Out { place: Placement::at(at), color: Some(color), name: "Thing".into(), ..Default::default() };
    BodyId(d.add(Op::Shape { shape }, vec![out]), 0)
}
fn step(d: &mut Design, op: Op) -> BodyId {
    let id = d.add(op, vec![Out::default()]);
    d.fit_copies();
    BodyId(id, 0)
}
fn volume(e: &Evaluated, id: BodyId) -> f64 {
    let m = e.body(id).unwrap_or_else(|| panic!("no body {id:?}: {:?}", e.problems)).part.trimesh().unwrap();
    assert!(m.is_watertight(), "{id:?} has open edges");
    m.volume()
}
fn bounds(e: &Evaluated, id: BodyId) -> (DVec3, DVec3) {
    let b = world_bounds(&e.body(id).unwrap().placed());
    (b.min.as_dvec3(), b.max.as_dvec3())
}
fn good(e: &Evaluated) {
    assert!(e.problems.is_empty(), "{:?}", e.problems);
}
fn plane(d: &mut Design, on: On, offset: &str, angle: &str, hinge: Hinge) -> StepId {
    let plane = WorkPlane { on, offset: offset.into(), angle: angle.into(), hinge };
    d.add(Op::Plane { name: "Plane".into(), hidden: false, plane }, vec![])
}
fn bed() -> On {
    On::Plane(Placement::default())
}
fn face(p: &Part, normal: Vec3) -> FaceRef {
    FaceRef::new(&p.faces, p.faces.iter().position(|f| f.flat && f.normal.dot(normal) > 0.999).unwrap() as u32)
}
/// The edge whose middle is closest to a point.
fn edge(p: &Part, at: Vec3) -> EdgeRef {
    let far = |i: &u32| EdgeRef::new(&p.edges, *i).middle.distance(at);
    EdgeRef::new(&p.edges, (0..p.edges.len() as u32).filter(|i| !p.edges[*i as usize].seam).min_by(|a, b| far(a).total_cmp(&far(b))).unwrap())
}

#[test]
fn a_combined_body_stretches_along_one_axis() {
    let (mut d, mut e) = (Design::default(), Evaluator::default());
    let block = add(&mut d, Kind::Box, DVec3::new(40.0, 20.0, 10.0), DVec3::ZERO, 2);
    let pin = add(&mut d, Kind::Cylinder, DVec3::new(10.0, 10.0, 30.0), DVec3::ZERO, 5);
    d.out_mut(pin).unwrap().hole = true;
    let group = step(&mut d, Op::Combine { kind: Combine::Group, inputs: vec![block, pin] });
    let wide = step(&mut d, Op::Stretch { input: group, by: DVec3::new(2.0, 1.0, 1.0), shift: DVec3::new(20.0, 0.0, 0.0) });
    let r = e.run(&d);
    good(&r);
    let before = 8000.0 - PI * 25.0 * 10.0;
    close(volume(&r, group), before, 0.002);
    close(volume(&r, wide), before * 2.0, 0.002);
    let (lo, hi) = bounds(&r, wide);
    // One side stayed where it was.
    same(lo, DVec3::new(-20.0, -10.0, 0.0));
    same(hi, DVec3::new(60.0, 10.0, 10.0));
    // Flat faces are still flat for the kernel, so everything else keeps working.
    let part = &r.body(wide).unwrap().part;
    assert_eq!(part.faces.len(), 7);
    let top = part.flat_face(face(part, Vec3::Z).find(&part.faces).unwrap()).unwrap();
    same(top.1, DVec3::Z);
    let corner = edge(part, Vec3::new(-20.0, -10.0, 5.0));
    let round = step(&mut d, Op::Edges { kind: Finish::Fillet, input: wide, edges: vec![corner], size: "3".into() });
    // Joined with another box that lines up, no seam is left.
    let more = add(&mut d, Kind::Box, DVec3::new(20.0, 20.0, 10.0), DVec3::new(70.0, 0.0, 0.0), 2);
    let all = step(&mut d, Op::Combine { kind: Combine::Group, inputs: vec![round, more] });
    let r = e.run(&d);
    good(&r);
    let rounded = before * 2.0 - (9.0 - PI * 9.0 / 4.0) * 10.0;
    close(volume(&r, round), rounded, 0.002);
    close(volume(&r, all), rounded + 4000.0, 0.002);
    assert_eq!(r.body(all).unwrap().part.faces.len(), 8);
}

#[test]
fn stretching_works_on_turned_round_and_meshed_bodies() {
    let (mut d, mut e) = (Design::default(), Evaluator::default());
    let a = add(&mut d, Kind::Sphere, DVec3::splat(20.0), DVec3::ZERO, 2);
    let b = add(&mut d, Kind::Box, DVec3::splat(12.0), DVec3::new(8.0, 0.0, 0.0), 3);
    d.out_mut(b).unwrap().place.rot = DQuat::from_rotation_y(0.4) * DQuat::from_rotation_z(0.3);
    let group = step(&mut d, Op::Combine { kind: Combine::Group, inputs: vec![a, b] });
    let by = DVec3::new(0.5, 1.5, 3.0);
    let bent = step(&mut d, Op::Stretch { input: group, by, shift: DVec3::ZERO });
    let mesh = step(&mut d, Op::Sculpt { input: bent, triangles: 20000, revision: 0, source: 0, paused: false });
    let again = step(&mut d, Op::Stretch { input: mesh, by, shift: DVec3::ONE });
    let r = e.run(&d);
    good(&r);
    let v = volume(&r, group);
    close(volume(&r, bent), v * by.element_product(), 0.01);
    close(volume(&r, again), v * by.element_product().powi(2), 0.02);
    // Colours stay on their faces.
    let colors = |id| {
        let mut c: Vec<_> = r.body(id).unwrap().part.trimesh().unwrap().colors;
        c.sort();
        c.dedup();
        c
    };
    assert_eq!(colors(bent), colors(group));
    assert_eq!(colors(bent).len(), 2);
}

#[test]
fn work_planes_follow_what_they_are_on() {
    let (mut d, mut e) = (Design::default(), Evaluator::default());
    let block = add(&mut d, Kind::Box, DVec3::new(40.0, 20.0, 10.0), DVec3::ZERO, 2);
    d.parameters.push(("gap".into(), "5".into()));
    let r = e.run(&d);
    let part = r.body(block).unwrap().part.clone();
    let on = On::Face { body: block, face: face(&part, Vec3::Z), right: DVec3::X, last: Placement::default() };
    let above = plane(&mut d, on, "gap", "0", Hinge::X);
    let tilted = plane(&mut d, On::Work { plane: above, last: Placement::default() }, "2", "90", Hinge::X);
    let side = Side { body: block, edge: edge(&part, Vec3::new(20.0, 0.0, 10.0)) };
    let through = plane(&mut d, bed(), "0", "45", Hinge::Edge(side));
    let r = e.run(&d);
    good(&r);
    same(r.planes[&above].pos, DVec3::new(0.0, 0.0, 15.0));
    // A quarter turn about x takes up to -y.
    same(r.planes[&tilted].rot * DVec3::Z, DVec3::NEG_Y);
    same(r.planes[&tilted].pos, DVec3::new(0.0, -2.0, 15.0));
    let p = r.planes[&through];
    assert!((p.inverse().point(DVec3::new(20.0, 3.0, 10.0)).z).abs() < 1e-6);
    close((p.rot * DVec3::Z).z, 0.5f64.sqrt(), 1e-6);

    // A change to the number or to the body reaches every plane.
    d.parameters[0].1 = "8".into();
    let Op::Shape { shape } = &mut d.step_mut(block.0).unwrap().op else { unreachable!() };
    shape.height = 20.0;
    let r = e.run(&d);
    good(&r);
    same(r.planes[&above].pos, DVec3::new(0.0, 0.0, 28.0));
    same(r.planes[&tilted].pos, DVec3::new(0.0, -2.0, 28.0));

    // Without the first plane, the second stays where it was.
    d.note_planes(|id| Some(match id { i if i == tilted => r.planes[&above], _ => return None }));
    d.remove_step(above);
    let r = e.run(&d);
    good(&r);
    same(r.planes[&tilted].pos, DVec3::new(0.0, -2.0, 28.0));
}

fn circle(count: &str, angle: &str) -> Copies {
    Copies::Circle { on: bed(), x: "0".into(), y: "0".into(), edge: None, count: count.into(), angle: angle.into() }
}

#[test]
fn mirrors_and_patterns() {
    let (mut d, mut e) = (Design::default(), Evaluator::default());
    let block = add(&mut d, Kind::Box, DVec3::new(10.0, 4.0, 6.0), DVec3::new(20.0, 3.0, 0.0), 4);
    d.parameters.push(("n".into(), "6".into()));
    let ring = step(&mut d, Op::Copies { input: block, how: circle("n", "360"), join: false });
    let r = e.run(&d);
    good(&r);
    assert_eq!(d.step(ring.0).unwrap().outs.len(), 6);
    assert_eq!(r.bodies.iter().filter(|b| !b.used).count(), 6);
    let turned = |i: u8| r.body(BodyId(ring.0, i)).unwrap().place.point(DVec3::ZERO);
    same(turned(0), DVec3::new(20.0, 3.0, 0.0));
    same(turned(3), DVec3::new(-20.0, -3.0, 0.0));
    // All of them share one shape.
    assert!(std::sync::Arc::ptr_eq(&r.bodies[1].part, &r.bodies[2].part));

    // The count can come from a named number.
    d.parameters[0].1 = "4".into();
    d.fit_copies();
    let r = e.run(&d);
    assert_eq!(r.bodies.iter().filter(|b| !b.used).count(), 4);
    same(r.body(BodyId(ring.0, 1)).unwrap().place.point(DVec3::ZERO), DVec3::new(-3.0, 20.0, 0.0));

    // Moving the first body moves the ring with it, still around the same center.
    d.out_mut(block).unwrap().place.pos.x = 30.0;
    let r = e.run(&d);
    same(r.body(BodyId(ring.0, 2)).unwrap().place.point(DVec3::ZERO), DVec3::new(-30.0, -3.0, 0.0));
    d.remove_step(ring.0);
    assert_eq!(d.steps.len(), 1);

    // As one body, mirrored. The colour comes along.
    let wall = On::Plane(Placement { rot: DQuat::from_rotation_y(PI / 2.0), ..Default::default() });
    let how = Copies::Mirror { on: wall, offset: "27".into() };
    let both = step(&mut d, Op::Copies { input: block, how: how.clone(), join: true });
    let r = e.run(&d);
    good(&r);
    close(volume(&r, both), 2.0 * 240.0 - 2.0 * 4.0 * 6.0 * 2.0, 1e-3);
    same(bounds(&r, both).0, DVec3::new(19.0, 1.0, 0.0));
    d.remove_step(both.0);

    // A skewed sculpt, seen in a mirror, is still the right way out.
    d.out_mut(block).unwrap().place.rot = DQuat::from_rotation_z(0.5);
    let mesh = step(&mut d, Op::Sculpt { input: block, triangles: 5000, revision: 0, source: 0, paused: false });
    let pair = step(&mut d, Op::Copies { input: mesh, how, join: false });
    let r = e.run(&d);
    good(&r);
    close(volume(&r, BodyId(pair.0, 1)), 240.0, 0.03);
    let ((lo, hi), (lo2, hi2)) = (bounds(&r, pair), bounds(&r, BodyId(pair.0, 1)));
    assert!((lo.x + hi2.x - 54.0).abs() < 0.01 && (hi.x + lo2.x - 54.0).abs() < 0.01 && (lo.y - lo2.y).abs() < 0.01);
    d.remove_step(pair.0);

    // Rows both ways.
    let row = |a: &str, b: &str| Copies::Row { on: bed(), count: a.into(), gap: "12".into(), count2: b.into(), gap2: "9".into() };
    let grid = step(&mut d, Op::Copies { input: mesh, how: row("3", "2"), join: false });
    let r = e.run(&d);
    good(&r);
    let at = |i: u8| r.body(BodyId(grid.0, i)).unwrap().place.pos;
    same(at(5) - at(0), DVec3::new(24.0, 9.0, 0.0));
    // Too many are refused in words.
    d.step_mut(grid.0).unwrap().op = Op::Copies { input: mesh, how: row("30", "20"), join: false };
    assert!(e.run(&d).problems[&grid.0].contains("100"));
}

#[test]
fn copies_go_around_a_round_edge() {
    let (mut d, mut e) = (Design::default(), Evaluator::default());
    let post = add(&mut d, Kind::Cylinder, DVec3::new(10.0, 10.0, 10.0), DVec3::new(7.0, 5.0, 0.0), 2);
    let peg = add(&mut d, Kind::Box, DVec3::splat(3.0), DVec3::new(17.0, 5.0, 0.0), 4);
    let r = e.run(&d);
    let side = Side { body: post, edge: edge(&r.body(post).unwrap().part, Vec3::new(0.0, 0.0, 10.0)) };
    let how = Copies::Circle { on: bed(), x: "0".into(), y: "0".into(), edge: Some(side), count: "3".into(), angle: "180".into() };
    let ring = step(&mut d, Op::Copies { input: peg, how, join: false });
    let r = e.run(&d);
    good(&r);
    // Three over a half turn: start, middle and end.
    same(r.body(BodyId(ring.0, 2)).unwrap().place.pos, DVec3::new(-3.0, 5.0, 0.0));

    // It survives being saved and copied into another design.
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.ekcad");
    ekcad_core::file::save(&file, &d, &e.last).unwrap();
    let (back, last) = ekcad_core::file::load(&file).unwrap();
    let r = Evaluator::with(last).run(&back);
    good(&r);
    assert_eq!(r.bodies.iter().filter(|b| !b.used).count(), 4);
    let mut other = Design::default();
    add(&mut other, Kind::Box, DVec3::ONE, DVec3::ZERO, 1);
    let new = other.insert(&d.extract(&[ring]));
    let r = Evaluator::default().run(&other);
    good(&r);
    assert_eq!(new.len(), 2, "one copy and the post it goes around");
}
