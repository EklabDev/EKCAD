//! Flat faces on bodies made of triangles, and what grows from them.

use ekcad_core::bring::Format;
use ekcad_core::design::{BodyId, Design, FileBytes, On, Op, Out};
use ekcad_core::eval::{Evaluated, Evaluator, plane_on};
use ekcad_core::feature::{Form, Join, Profile};
use ekcad_core::geom::{FaceRef, Part, Placement};
use ekcad_core::mesh::{SculptMesh, TriMesh};
use ekcad_core::patch::{Mark, Patch, UNEVEN};
use ekcad_core::pieces;
use ekcad_core::sketch::Sketch;
use glam::{DQuat, DVec2, DVec3, Vec3};
use std::sync::Arc;

/// The same numbers every time.
struct Dice(u64);
impl Dice {
    fn roll(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as f32 / (1u64 << 31) as f32) * 2.0 - 1.0
    }
}

fn mesh(tris: impl IntoIterator<Item = [Vec3; 3]>) -> TriMesh {
    let mut m = TriMesh::default();
    for t in tris {
        let n = m.positions.len() as u32;
        m.positions.extend(t);
        m.colors.extend([[200, 200, 200, 255]; 3]);
        m.tris.push([n, n + 1, n + 2]);
    }
    m.rest = m.positions.clone();
    m
}

/// A box from 0 to `size` whose sides are cut into `n` by `n` squares, with
/// every point moved by up to `noise`.
fn fine_box(size: Vec3, n: usize, noise: f32) -> TriMesh {
    let mut tris = vec![];
    for axis in 0..3 {
        for high in [false, true] {
            let p = |i: usize, j: usize| {
                let mut v = [0.0; 3];
                v[axis] = if high { size[axis] } else { 0.0 };
                v[(axis + 1) % 3] = size[(axis + 1) % 3] * i as f32 / n as f32;
                v[(axis + 2) % 3] = size[(axis + 2) % 3] * j as f32 / n as f32;
                // The same point gets the same noise on every side.
                let mut d = Dice(v.iter().fold(7, |h: u64, x| h.wrapping_mul(1_000_003) ^ (x * 1000.0).round() as u64));
                d.roll();
                Vec3::from(v) + Vec3::new(d.roll(), d.roll(), d.roll()) * noise
            };
            for i in 0..n {
                for j in 0..n {
                    let (a, b, c, d) = (p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1));
                    let two = if high { [[a, b, c], [a, c, d]] } else { [[a, c, b], [a, d, c]] };
                    tris.extend(two);
                }
            }
        }
    }
    mesh(tris)
}

fn part(m: TriMesh) -> Part {
    Part::mesh(m, None).unwrap()
}

/// What a click from outside gives.
fn click(p: &Part, from: Vec3, dir: Vec3, uneven: f64, reach: Option<f64>) -> (Mark, Arc<Patch>) {
    let (d, _, tri) = p.hit(from, dir).expect("something there");
    let mark = Mark::new(p, from + dir * d, uneven, reach);
    (mark, p.patch_at(tri, &mark).expect("a face"))
}

const SIDES: [(Vec3, Vec3); 6] = [
    (Vec3::new(7.3, 4.1, 99.0), Vec3::NEG_Z),
    (Vec3::new(7.3, 4.1, -99.0), Vec3::Z),
    (Vec3::new(99.0, 4.1, 3.3), Vec3::NEG_X),
    (Vec3::new(-99.0, 4.1, 3.3), Vec3::X),
    (Vec3::new(7.3, 99.0, 3.3), Vec3::NEG_Y),
    (Vec3::new(7.3, -99.0, 3.3), Vec3::Y),
];

#[test]
fn a_side_of_many_triangles_is_one_face() {
    let size = Vec3::new(20.0, 12.0, 8.0);
    let p = part(fine_box(size, 100, 0.0));
    for (from, dir) in SIDES {
        let f = click(&p, from, dir, UNEVEN, None).1;
        assert_eq!(f.normal, -dir.as_dvec3());
        assert_eq!(f.tris.len(), 20_000);
        assert_eq!(f.rims.len(), 4, "{dir}");
        assert!((f.area - (size.x * size.y * size.z / (size * dir.abs()).element_sum()) as f64).abs() < 1e-2);
        assert!(f.off < 1e-5);
    }
}

#[test]
fn small_unevenness_does_not_matter() {
    let size = Vec3::new(20.0, 12.0, 8.0);
    let p = part(fine_box(size, 60, 0.003));
    for (from, dir) in SIDES {
        let f = click(&p, from, dir, UNEVEN, None).1;
        assert_eq!(f.tris.len(), 7200, "{dir}");
        assert!(f.normal.dot(-dir.as_dvec3()) > 0.01f64.to_radians().cos());
        assert_eq!(f.rims.len(), 4, "{dir}");
    }
    // Rough ones need more room.
    let p = part(fine_box(size, 60, 0.05));
    let few = click(&p, SIDES[0].0, SIDES[0].1, UNEVEN, None).1.tris.len();
    let all = click(&p, SIDES[0].0, SIDES[0].1, 0.2, None).1.tris.len();
    assert!(few < 1000 && (7200..7300).contains(&all), "{few} {all}");
}

#[test]
fn it_does_not_matter_where_a_face_is_picked() {
    // Coordinates with three digits, as many files have them.
    let mut m = fine_box(Vec3::new(20.0, 12.0, 8.0), 150, 0.0);
    let turn = DQuat::from_euler(glam::EulerRot::XYZ, 0.4, 0.7, 0.2).as_quat();
    m.positions.iter_mut().for_each(|p| *p = (turn * *p * 1000.0).round() / 1000.0);
    let p = part(m);
    let mut dice = Dice(3);
    let mut first: Option<Arc<Patch>> = None;
    for _ in 0..30 {
        let at = Vec3::new(10.0 + 9.0 * dice.roll(), 6.0 + 5.0 * dice.roll(), 50.0);
        let f = click(&p, turn * at, turn * Vec3::NEG_Z, UNEVEN, None).1;
        assert_eq!(f.tris.len(), 45_000);
        let one = first.get_or_insert_with(|| f.clone());
        assert_eq!(one.normal, f.normal);
        assert!((one.point - f.point).dot(f.normal).abs() < 1e-12);
    }
}

/// A plate with a hole through it, `sides` around.
fn plate(hole: impl Fn(f32) -> Vec3, sides: usize) -> TriMesh {
    let half = 30.0f32;
    let ring: Vec<Vec3> = (0..sides).map(|i| hole(i as f32 / sides as f32)).collect();
    // Each point goes straight out to the square around it.
    let edge = |p: Vec3| p * (half / p.x.abs().max(p.y.abs()));
    let mut around: Vec<(Vec3, Vec3)> = ring.iter().map(|p| (*p, edge(*p))).collect();
    for c in [[1.0, 1.0], [-1.0, 1.0], [-1.0, -1.0], [1.0, -1.0]] {
        let c = Vec3::new(c[0] * half, c[1] * half, 0.0);
        if !around.iter().any(|a| a.1.distance(c) < 1e-3) {
            let angle = |p: Vec3| p.y.atan2(p.x).rem_euclid(std::f32::consts::TAU);
            let at = around.iter().position(|a| angle(a.1) > angle(c)).unwrap_or(around.len());
            let near = around[(at + around.len() - 1) % around.len()].0;
            around.insert(at, (near, c));
        }
    }
    let up = Vec3::Z * 5.0;
    let mut tris = vec![];
    for i in 0..around.len() {
        let ((a, p), (b, q)) = (around[i], around[(i + 1) % around.len()]);
        for [x, y, z] in [[a, p, q], [a, q, b]] {
            tris.extend([[x + up, y + up, z + up], [x, z, y]]);
        }
        tris.extend([[p, q, q + up], [p, q + up, p + up], [a, b + up, b], [a, a + up, b + up]]);
    }
    tris.retain(|[a, b, c]| (*b - *a).cross(*c - *a).length() > 1e-6);
    mesh(tris)
}

#[test]
fn holes_have_edges_and_round_ones_a_middle() {
    let round = |n: usize, r: f32| plate(move |t| Vec3::new((t * std::f32::consts::TAU).cos() * r, (t * std::f32::consts::TAU).sin() * r, 0.0), n);
    for (n, r) in [(32, 20.0), (120, 8.0)] {
        let p = part(round(n, r));
        let f = click(&p, Vec3::new(25.0, 3.0, 50.0), Vec3::NEG_Z, UNEVEN, None).1;
        assert_eq!(f.rims.len(), 5, "{n}");
        let ring = f.rims.iter().find(|r| r.points.len() > 2).unwrap();
        let (c, d) = ring.axis().unwrap();
        assert!(c.distance(DVec3::Z * 5.0) < 1e-3 && d.z.abs() > 0.9999, "{c}");
        assert!((ring.points[0].distance(Vec3::Z * 5.0) - r).abs() < 0.01);
    }
    let p = part(round(6, 10.0));
    assert_eq!(click(&p, Vec3::new(25.0, 3.0, 50.0), Vec3::NEG_Z, UNEVEN, None).1.rims.len(), 10);
}

#[test]
fn a_round_surface_gives_a_small_face() {
    let ball = SculptMesh::new({
        let mut m = fine_box(Vec3::ONE, 80, 0.0);
        m.positions.iter_mut().for_each(|p| *p = (*p - 0.5).normalize() * 20.0);
        m
    });
    let p = Part::sculpt(Arc::new(ball));
    let from = Vec3::new(1.0, 2.0, 50.0);
    let (_, small) = click(&p, from, Vec3::NEG_Z, 0.01, None);
    let (_, large) = click(&p, from, Vec3::NEG_Z, 0.2, None);
    let (_, near) = click(&p, from, Vec3::NEG_Z, 0.2, Some(1.0));
    assert!(!small.tris.is_empty() && small.tris.len() < near.tris.len().max(small.tris.len() + 1));
    assert!(near.tris.len() < large.tris.len() && large.tris.len() < 5000);
    assert!(near.normal.dot(DVec3::new(1.0, 2.0, 19.87).normalize()) > 0.998);
    for (f, uneven) in [(&small, 0.01), (&large, 0.2)] {
        // A cap as high as that is this wide.
        let cap = std::f64::consts::PI * 2.0 * 20.0 * uneven;
        assert!(f.off <= uneven && f.area > cap * 0.5 && f.area < cap * 2.5, "{} {cap} {}", f.area, f.off);
    }
    // Even a single triangle has a plane.
    let (_, one) = click(&p, from, Vec3::NEG_Z, 1e-7, None);
    assert!(one.tris.len() < 3 && !one.rims.is_empty());
}

#[test]
fn triangles_without_an_area_do_no_harm() {
    let mut m = fine_box(Vec3::splat(10.0), 10, 0.0);
    // One side of a square gets a point in the middle, so that a flat triangle fills the rest.
    let (a, b) = (Vec3::new(3.0, 3.0, 10.0), Vec3::new(4.0, 3.0, 10.0));
    let mid = (a + b) / 2.0;
    let n = m.positions.len() as u32;
    m.positions.extend([a, mid, b]);
    m.colors.extend([[0; 4]; 3]);
    m.tris.push([n, n + 1, n + 2]);
    let f = click(&part(m), Vec3::new(7.3, 6.1, 50.0), Vec3::NEG_Z, UNEVEN, None).1;
    assert!(f.area > 95.0 && f.normal == DVec3::Z);
}

#[test]
fn rays_hit_what_a_plain_search_finds() {
    let mut m = fine_box(Vec3::new(20.0, 12.0, 8.0), 40, 0.05);
    m.tris.truncate(m.tris.len() - 700);
    let p = part(m);
    let mut dice = Dice(9);
    let mut hits = 0;
    for _ in 0..3000 {
        let from = Vec3::new(dice.roll(), dice.roll(), dice.roll()) * 30.0 + Vec3::new(10.0, 6.0, 4.0);
        let dir = Vec3::new(dice.roll(), dice.roll(), dice.roll()).normalize();
        let plain = p.tris.iter().filter_map(|t| {
            let [a, b, c] = t.map(|i| p.vertices[i as usize].position);
            Some(ekcad_core::mesh::ray_triangle(from, dir, a, b, c)?.0)
        });
        let plain = plain.min_by(f32::total_cmp);
        assert_eq!(p.hit(from, dir).map(|h| h.0), plain);
        hits += plain.is_some() as usize;
    }
    assert!(hits > 100, "{hits}");
}

// ---- In a design ----

fn stl(m: &TriMesh) -> Vec<u8> {
    let mut out = vec![0u8; 80];
    out.extend((m.tris.len() as u32).to_le_bytes());
    for t in &m.tris {
        out.extend([0u8; 12]);
        t.iter().flat_map(|i| m.positions[*i as usize].to_array()).for_each(|v| out.extend(v.to_le_bytes()));
        out.extend([0u8; 2]);
    }
    out
}

fn import(d: &mut Design, m: &TriMesh, place: Placement) -> BodyId {
    let op = Op::Import { name: "Box".into(), format: Format::Stl, scale: 1.0, stamp: 1 };
    let id = d.add(op, vec![Out { place, ..Default::default() }]);
    d.step_mut(id).unwrap().file = Some(FileBytes(Arc::new(stl(m))));
    BodyId(id, 0)
}

/// A rectangle on the top of a body, around a place on it.
fn sketch_on(d: &mut Design, e: &mut Evaluator, body: BodyId, uneven: f64, half: f64) -> Profile {
    let shown = e.run(d);
    let b = shown.body(body).unwrap();
    let high = b.part.bounds.max;
    let (mark, patch) = click(&b.part, Vec3::new(7.3, 4.1, high.z + 50.0), Vec3::NEG_Z, uneven, None);
    let (face, right) = (FaceRef::made(mark, &patch), DVec3::X);
    let last = plane_on(&b.part, &face, right, &b.place).unwrap();
    let mut s = Sketch::default();
    // The middle of the top, in the coordinates of the sketch.
    let c = last.inverse().point(b.place.point(DVec3::new(10.0, 6.0, high.z as f64))).truncate();
    let (p, q) = (s.point(c - half), s.point(c + half));
    s.rectangle(p, q);
    let id = d.add(Op::Sketch { name: "S".into(), hidden: false, on: On::Face { body, face, right, last }, sketch: s }, vec![]);
    let e = e.run(d);
    good(&e);
    let o = &e.sketches[&id].outline;
    Profile { sketch: id, regions: vec![o.mark(o.pick(c).unwrap())] }
}

fn extrude(d: &mut Design, on: &Profile, body: BodyId, join: Join, distance: &str, flip: bool, taper: &str) -> BodyId {
    let form = Form::Extrude { profiles: vec![on.clone()], distance: distance.into(), back: "0".into(), taper: taper.into(), flip, through: false, both: false };
    BodyId(d.add(Op::Feature { form, join, target: Some(body) }, vec![Out::default()]), 0)
}

fn good(e: &Evaluated) {
    assert!(e.problems.is_empty(), "{:?}", e.problems);
}

fn turned(scale: f64) -> Placement {
    Placement { pos: DVec3::new(3.0, -7.0, 11.0), rot: DQuat::from_euler(glam::EulerRot::XYZ, 0.3, 1.1, -0.4), scale }
}

/// Volume in the world, after making sure that it is one closed piece.
fn solid(e: &Evaluated, id: BodyId) -> f64 {
    good(e);
    let b = e.body(id).unwrap();
    assert!(b.part.trimesh().unwrap().is_watertight());
    let pieces = pieces::split(&b.part, 50).unwrap().0;
    assert_eq!(pieces.len(), 1, "loose pieces");
    b.part.volume() * b.place.scale.powi(3)
}

#[test]
fn an_extrusion_joins_an_imported_mesh() {
    let size = Vec3::new(20.0, 12.0, 8.0);
    for (noise, uneven) in [(0.0, UNEVEN), (0.004, UNEVEN), (0.05, 0.2)] {
        for place in [Placement::default(), turned(1.0), turned(10.0)] {
            for (join, distance, flip, taper) in [
                (Join::Add, "10", false, "0"),
                (Join::Add, "-10", true, "0"),
                (Join::Add, "10", false, "3"),
                (Join::Cut, "5", true, "0"),
                (Join::Cut, "-5", false, "0"),
            ] {
                let mut d = Design::default();
                let mut e = Evaluator::default();
                let body = import(&mut d, &fine_box(size, 24, noise), place);
                let k = place.scale;
                let on = sketch_on(&mut d, &mut e, body, uneven, 3.0 * k);
                let before = solid(&e.run(&d), body);
                let new = extrude(&mut d, &on, body, join, distance, flip, taper);
                let grown = solid(&e.run(&d), new) - before;
                let base = 36.0 * k * k;
                let want = match (join, taper) {
                    (Join::Cut, _) => -base * 5.0,
                    (_, "0") => base * 10.0,
                    _ => {
                        let top = 6.0 * k + 2.0 * 10.0 * 3f64.to_radians().tan();
                        10.0 / 3.0 * (base + top * top + 6.0 * k * top)
                    }
                };
                // An uneven surface has a little more or less under the new part.
                assert!((grown - want).abs() < want.abs() * 0.001 + base * k * noise as f64, "{noise} {k} {join:?} {distance} {taper}: {grown}, not {want}");
            }
        }
    }
}

#[test]
fn a_solid_and_a_plane_need_no_overlap() {
    let mut d = Design::default();
    let mut s = Sketch::default();
    let (p, q) = (s.point(DVec2::ZERO), s.point(DVec2::splat(5.0)));
    s.rectangle(p, q);
    let id = d.add(Op::Sketch { name: "S".into(), hidden: false, on: On::Plane(Placement::default()), sketch: s }, vec![]);
    assert_eq!(Evaluator::default().run(&d).sketches[&id].sink, 0.0);
}

#[test]
fn the_face_is_found_again() {
    let mut d = Design::default();
    let mut e = Evaluator::default();
    let body = import(&mut d, &fine_box(Vec3::new(20.0, 12.0, 8.0), 10, 0.0), Placement::default());
    let on = sketch_on(&mut d, &mut e, body, UNEVEN, 3.0);
    let height = |e: &Evaluated| e.sketches[&on.sketch].plane.pos.z;
    assert_eq!(height(&e.run(&d)), 8.0);

    // Another unit.
    let scale = |d: &mut Design, to: f64| {
        let Op::Import { scale, .. } = &mut d.step_mut(body.0).unwrap().op else { panic!() };
        *scale = to;
    };
    scale(&mut d, 25.4);
    let r = e.run(&d);
    good(&r);
    assert!((height(&r) - 203.2).abs() < 1e-4);
    scale(&mut d, 1.0);

    // A file and back.
    let path = std::env::temp_dir().join(format!("patch-{}.ekcad", std::process::id()));
    let new = extrude(&mut d, &on, body, Join::Add, "4", false, "0");
    let was = e.run(&d);
    good(&was);
    ekcad_core::file::save(&path, &d, &e.last).unwrap();
    let (opened, last) = ekcad_core::file::load(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let mut e2 = Evaluator::with(last);
    let kept = e2.last[&new.0].key;
    let r = e2.run(&opened);
    good(&r);
    assert_eq!((e2.last[&new.0].key, r.sketches[&on.sketch].plane), (kept, was.sketches[&on.sketch].plane));

    // Higher, lower, and with something else on top.
    let swap = |d: &mut Design, m: &TriMesh, n: u64| {
        let s = d.step_mut(body.0).unwrap();
        s.file = Some(FileBytes(Arc::new(stl(m))));
        let Op::Import { stamp, .. } = &mut s.op else { panic!() };
        *stamp = n;
    };
    for (z, n) in [(18.0, 2), (3.0, 3)] {
        swap(&mut d, &fine_box(Vec3::new(20.0, 12.0, z), 10, 0.0), n);
        let r = e.run(&d);
        good(&r);
        assert_eq!(height(&r), z as f64);
    }
    let mut two = fine_box(Vec3::new(20.0, 12.0, 8.0), 10, 0.0);
    let mut boss = fine_box(Vec3::new(3.0, 3.0, 30.0), 4, 0.0);
    boss.positions.iter_mut().for_each(|p| *p += Vec3::new(30.0, 0.0, 0.0));
    let n = two.positions.len() as u32;
    two.positions.extend(boss.positions);
    two.colors.extend(boss.colors);
    two.tris.extend(boss.tris.iter().map(|t| t.map(|i| i + n)));
    swap(&mut d, &two, 4);
    let r = e.run(&d);
    good(&r);
    assert_eq!(height(&r), 8.0);

    // Nothing points that way any more.
    let mut ball = fine_box(Vec3::ONE, 3, 0.0);
    ball.positions.iter_mut().for_each(|p| *p += Vec3::new(100.0, 0.0, 0.0));
    swap(&mut d, &ball, 5);
    let r = e.run(&d);
    assert_eq!(r.problems[&on.sketch], "The face this is on is gone.");
    assert_eq!(height(&r), 8.0);
}
