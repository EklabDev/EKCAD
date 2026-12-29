//! Areas, lengths, radii and nearest distances of faces and edges.

use ekcad_core::geom::{Combine, Part, Placed, Placement, combine};
use ekcad_core::inspect::*;
use ekcad_core::mesh::TriMesh;
use ekcad_core::shape::{Kind, Shape};
use glam::{DQuat, DVec3, Vec3};
use std::f64::consts::{PI, TAU};

fn shape(kind: Kind) -> Part {
    let mut s = Shape::new(kind);
    if kind == Kind::Cylinder {
        s.set("height", 20.0);
    }
    Part::solid(s.build().unwrap(), Some(1), &[]).unwrap()
}
fn face(p: &Part, normal: Vec3) -> usize {
    p.faces.iter().position(|f| f.flat && f.normal.dot(normal) > 0.999).expect("such a face")
}
fn round(p: &Part) -> usize {
    p.faces.iter().position(|f| !f.flat).expect("a round face")
}
fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6 * b.abs().max(1.0), "{a} is not {b}");
}
fn gap(a: &Part, at: Placement, m: Piece, b: &Part, to: Placement, n: Piece) -> Near {
    let near = nearest((a, &at, m), (b, &to, n)).expect("a distance");
    assert!((near.a.distance(near.b) - near.gap).abs() < 1e-6, "{near:?}");
    let other = nearest((b, &to, n), (a, &at, m)).unwrap();
    assert!((other.gap - near.gap).abs() < 1e-5, "{near:?} but {other:?}");
    near
}

#[test]
fn faces_know_their_area_and_shape() {
    let b = shape(Kind::Box);
    let top = face_facts(&b, face(&b, Vec3::Z)).unwrap();
    close(top.area, 400.0);
    close(top.rim, 80.0);
    assert_eq!(top.surface, Surface::Flat { normal: DVec3::Z });

    let c = shape(Kind::Cylinder);
    let wall = face_facts(&c, round(&c)).unwrap();
    close(wall.area, TAU * 10.0 * 20.0);
    close(wall.rim, 2.0 * TAU * 10.0);
    assert!(matches!(wall.surface, Surface::Pipe { radius, axis, .. } if (radius - 10.0).abs() < 1e-9 && axis.z.abs() > 0.999), "{wall:?}");

    let s = shape(Kind::Sphere);
    let all: f64 = (0..s.faces.len()).map(|n| face_facts(&s, n).unwrap().area).sum();
    assert!((all - 4.0 * PI * 100.0).abs() < 1e-3, "{all}");
    assert!(matches!(face_facts(&s, round(&s)).unwrap().surface, Surface::Ball { radius, .. } if (radius - 10.0).abs() < 1e-6));
    assert!(face_facts(&b, 99).is_none());
}

#[test]
fn round_edges_are_as_long_as_they_are() {
    let c = shape(Kind::Cylinder);
    let n = (0..c.edges.len()).find(|n| c.edges[*n].radius().is_some()).unwrap();
    close(c.edge_length(n), TAU * 10.0);
    let b = shape(Kind::Box);
    (0..12).for_each(|n| close(b.edge_length(n), 20.0));
    assert!(b.edges.iter().all(|e| e.is_straight() && e.radius().is_none()));
}

#[test]
fn nearest_is_between_the_real_surfaces() {
    let (b, c, s) = (shape(Kind::Box), shape(Kind::Cylinder), shape(Kind::Sphere));
    let at = |x, y, z| Placement::at(DVec3::new(x, y, z));
    let (right, left) = (Piece::Face(face(&b, Vec3::X)), Piece::Face(face(&b, Vec3::NEG_X)));
    // Opposite each other, and moved sideways past each other.
    close(gap(&b, at(0.0, 0.0, 0.0), right, &b, at(25.0, 5.0, 0.0), left).gap, 5.0);
    close(gap(&b, at(0.0, 0.0, 0.0), right, &b, at(25.0, 23.0, 0.0), left).gap, 34f64.sqrt());
    // Two round walls, wherever the drawn corners are.
    let wall = Piece::Face(round(&c));
    let tilt = Placement { rot: DQuat::from_rotation_z(0.3123), ..at(24.0, 7.0, 0.0) };
    let near = gap(&c, at(0.0, 0.0, 0.0), wall, &c, tilt, wall).gap;
    assert!((near - (25.0 - 20.0)).abs() < 1e-5, "{near}");
    // A ball over a flat side.
    let low = (0..s.vertices.len()).map(|v| s.vertices[v].position.z as f64).fold(f64::MAX, f64::min);
    let near = gap(&s, at(1.3, 2.1, 23.0 - low), Piece::Face(round(&s)), &b, at(0.0, 0.0, 0.0), Piece::Face(face(&b, Vec3::Z))).gap;
    assert!((near - 3.0).abs() < 1e-5, "{near}");
    // Through each other, and sharing an edge.
    assert_eq!(gap(&c, at(15.0, 0.0, 0.0), wall, &b, at(0.0, 0.0, 0.0), right).gap, 0.0);
    assert_eq!(gap(&b, at(0.0, 0.0, 0.0), right, &b, at(0.0, 0.0, 0.0), Piece::Face(face(&b, Vec3::Z))).gap, 0.0);
    // A point, with a body that is larger and turned.
    let big = Placement { scale: 2.0, rot: DQuat::from_rotation_x(1.0), pos: DVec3::new(3.0, 4.0, 5.0) };
    let p = big.point(DVec3::new(13.0, 1.0, 9.0));
    close(gap(&b, big, right, &b, big, Piece::Point(p)).gap, 6.0);
}

#[test]
fn skew_edges_have_a_distance() {
    let b = shape(Kind::Box);
    let edge = |along: DVec3, through: DVec3| {
        let n = b.edges.iter().position(|e| e.axis().is_some_and(|(c, d)| d.dot(along).abs() > 0.99 && c.distance(through) < 1e-3));
        Piece::Edge(n.expect("such an edge"))
    };
    let top = edge(DVec3::X, DVec3::new(0.0, 10.0, 20.0));
    let low = edge(DVec3::Y, DVec3::new(10.0, 0.0, 0.0));
    // The second box stands 7 above the first.
    let near = gap(&b, Placement::default(), top, &b, Placement::at(DVec3::new(-5.0, 5.0, 27.0)), low);
    close(near.gap, 7.0);
    assert!((near.a - DVec3::new(5.0, 10.0, 20.0)).length() < 1e-6, "{near:?}");
}

#[test]
fn round_surfaces_that_nearly_touch() {
    let (b, c) = (shape(Kind::Box), shape(Kind::Cylinder));
    let (wall, side) = (Piece::Face(round(&c)), Piece::Face(face(&b, Vec3::X)));
    for turn in [0.0, 0.02, 0.05, 0.31] {
        for off in [0.0, 0.05, 0.1, 0.2] {
            for scale in [1.0, 5.0] {
                let at = Placement { rot: DQuat::from_rotation_z(turn), scale, pos: DVec3::new(10.0 + 10.0 * scale + off, 1.0, 0.0) };
                let near = gap(&c, at, wall, &b, Placement::default(), side).gap;
                assert!((near - off).abs() < 1e-5, "turned {turn}, {scale} as large: {near} is not {off}");
            }
        }
        // A little into each other.
        let at = Placement { rot: DQuat::from_rotation_z(turn), scale: 1.0, pos: DVec3::new(19.99, 0.0, 0.0) };
        assert_eq!(gap(&c, at, wall, &b, Placement::default(), side).gap, 0.0, "turned {turn}");
    }
}

/// Half a cylinder: its round edges are arcs.
fn half() -> Part {
    let c = shape(Kind::Cylinder);
    let b = Placed { part: shape(Kind::Box).into(), place: Placement { pos: DVec3::new(0.0, 20.0, -20.0), rot: DQuat::IDENTITY, scale: 2.0 } };
    combine(Combine::Intersect, &[(Placed { part: c.into(), place: Placement::default() }, false), (b, false)]).unwrap()
}

#[test]
fn the_far_side_of_an_arc_is_not_the_nearest() {
    let h = half();
    let n = h.edges.iter().position(|e| e.radius().is_some_and(|r| (r - 10.0).abs() < 1e-3)).expect("an arc");
    let z = h.edges[n].points[0].z as f64;
    let near = gap(&h, Placement::default(), Piece::Edge(n), &h, Placement::default(), Piece::Point(DVec3::new(5.0, -20.0, z)));
    close(near.gap, 425f64.sqrt());
}

#[test]
fn whole_bodies_have_a_distance_to_a_face() {
    let (b, c) = (shape(Kind::Box), shape(Kind::Cylinder));
    let top = Piece::Face(face(&b, Vec3::Z));
    assert_eq!(gap(&b, Placement::at(DVec3::Z * 20.0), Piece::Whole, &b, Placement::default(), top).gap, 0.0);
    let side = Piece::Face(face(&b, Vec3::X));
    let near = gap(&c, Placement::at(DVec3::new(20.3, 0.0, 0.0)), Piece::Whole, &b, Placement::default(), side).gap;
    assert!((near - 0.3).abs() < 1e-5, "{near}");
}

#[test]
fn a_stretched_hole_is_still_round() {
    let c = shape(Kind::Cylinder);
    let tall = c.stretched(DVec3::new(1.0, 1.0, 1.7), DVec3::ZERO).unwrap();
    let wall = face_facts(&tall, round(&tall)).unwrap();
    assert!(matches!(wall.surface, Surface::Pipe { radius, axis, .. } if (radius - 10.0).abs() < 1e-4 && axis.z.abs() > 0.999), "{wall:?}");
    let flat = c.stretched(DVec3::new(1.0, 1.5, 1.0), DVec3::ZERO).unwrap();
    assert_eq!(face_facts(&flat, round(&flat)).unwrap().surface, Surface::Free);
}

/// A sheet of small triangles, tilted, with its triangles in no order.
fn sheet(n: usize, high: f64, turn: DQuat) -> Part {
    let mut m = TriMesh::default();
    let p = |i: usize, j: usize| (turn * DVec3::new(i as f64 * 0.1, j as f64 * 0.1, high)).as_vec3();
    for i in 0..n {
        for j in 0..n {
            for t in [[p(i, j), p(i + 1, j), p(i + 1, j + 1)], [p(i, j), p(i + 1, j + 1), p(i, j + 1)]] {
                let k = m.positions.len() as u32;
                m.positions.extend(t);
                m.colors.extend([[200, 200, 200, 255]; 3]);
                m.tris.push([k, k + 1, k + 2]);
            }
        }
    }
    m.rest = m.positions.clone();
    Part::mesh(m, None).unwrap()
}

#[test]
fn many_triangles_do_not_take_long() {
    let turn = DQuat::from_euler(glam::EulerRot::XYZ, 0.7, 0.4, 0.2);
    let (a, b) = (sheet(300, 0.0, turn), sheet(300, 1.0, turn * DQuat::from_rotation_z(0.01)));
    let all: Vec<u32> = (0..a.tris.len() as u32).collect();
    let start = std::time::Instant::now();
    let near = nearest((&a, &Placement::default(), Piece::Tris(&all)), (&b, &Placement::default(), Piece::Tris(&all))).unwrap();
    let took = start.elapsed();
    assert!((near.gap - 1.0).abs() < 1e-4, "{near:?}");
    println!("{took:?}");
    assert!(took.as_millis() < 2000, "{took:?}");
}
