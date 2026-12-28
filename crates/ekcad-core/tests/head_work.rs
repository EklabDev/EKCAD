//! What makes heads something to wear: closings, air, bands, the wig line, and the cuts for the bed.

use ekcad_core::head::{AIR, AIR_APART, Built, Closing, Cover, Face, Opens, Place, Style, Wearer, Wig, air, build, build_for, clash, fitted, lie, seated};
use ekcad_core::mesh::TriMesh;
use glam::{DVec2, DVec3};
use rayon::prelude::*;

const COLORS: [u8; 6] = [0, 7, 6, 3, 1, 5];

fn styles() -> [Face; 3] {
    [Face::anime(), Face::doll(), Face::furry()]
}
fn part<'a>(b: &'a Built, n: &str) -> &'a TriMesh {
    &b.parts.iter().find(|p| p.0 == n).unwrap().1
}
/// How often a straight line goes through the surface, forward from a point.
fn crossings(m: &TriMesh, from: DVec3, way: DVec3) -> usize {
    m.tris.iter().filter(|t| {
        let [a, b, c] = t.map(|i| m.positions[i as usize].as_dvec3());
        let (u, v) = (b - a, c - a);
        let h = way.cross(v);
        let d = u.dot(h);
        if d.abs() < 1e-12 {
            return false;
        }
        let s = from - a;
        let x = s.dot(h) / d;
        let q = s.cross(u);
        let y = way.dot(q) / d;
        x >= 0.0 && y >= 0.0 && x + y <= 1.0 && v.dot(q) / d > 0.0
    }).count()
}

/// How many pieces a mesh falls into.
fn pieces(m: &TriMesh) -> usize {
    let mut up: Vec<usize> = (0..m.positions.len()).collect();
    fn top(up: &mut [usize], mut i: usize) -> usize {
        while up[i] != i {
            up[i] = up[up[i]];
            i = up[i];
        }
        i
    }
    // Points in the same place are one, whatever their color.
    let mut same = std::collections::HashMap::new();
    let id: Vec<usize> = m.positions.iter().enumerate().map(|(i, p)| *same.entry(p.to_array().map(f32::to_bits)).or_insert(i)).collect();
    for t in &m.tris {
        let [a, b, c] = t.map(|i| id[i as usize]);
        for (a, b) in [(a, b), (b, c)] {
            let (a, b) = (top(&mut up, a), top(&mut up, b));
            up[a] = b;
        }
    }
    let used: std::collections::HashSet<usize> = m.tris.iter().map(|t| id[t[0] as usize]).collect();
    used.into_iter().map(|i| top(&mut up, i)).collect::<std::collections::HashSet<_>>().len()
}
/// All distances along a line at which it goes through the surface, in order.
fn through(m: &TriMesh, from: DVec3, way: DVec3) -> Vec<f64> {
    let mut all: Vec<f64> = m.tris.iter().filter_map(|t| {
        let [a, b, c] = t.map(|i| m.positions[i as usize].as_dvec3());
        let (u, v) = (b - a, c - a);
        let h = way.cross(v);
        let d = u.dot(h);
        let s = from - a;
        let (x, q) = (s.dot(h) / d, s.cross(u));
        let y = way.dot(q) / d;
        (d.abs() > 1e-12 && x >= 0.0 && y >= 0.0 && x + y <= 1.0).then(|| v.dot(q) / d)
    }).filter(|t| *t > 0.0).collect();
    all.sort_by(f64::total_cmp);
    all
}

/// All parts with a name, moved by this.
fn all<'a>(b: &'a Built, n: &str) -> Vec<&'a TriMesh> {
    b.parts.iter().filter(|p| p.0 == n).map(|p| &p.1).collect()
}
fn pushed(m: &TriMesh, by: DVec3) -> TriMesh {
    let mut m = m.clone();
    m.positions.iter_mut().for_each(|p| *p += by.as_vec3());
    m
}
fn ends(m: &TriMesh) -> [DVec3; 2] {
    m.positions.iter().map(|p| p.as_dvec3()).fold([DVec3::MAX, DVec3::MIN], |[a, b], p| [a.min(p), b.max(p)])
}

#[test]
fn every_way_to_close_a_head_opens_again() {
    let ways: Vec<Face> = styles().into_iter().flat_map(|f| {
        [Closing::Magnets, Closing::Latches, Closing::Screws].into_iter().flat_map(move |closing| {
            let f = f.clone();
            [Opens::Hinge, Opens::Lift].map(move |opens| Face { closing, opens, ..f.clone() })
        })
    }).collect();
    ways.par_iter().for_each(|f| {
        let who = format!("{:?} {:?} {:?}", f.style, f.opens, f.closing);
        let made = build(f, COLORS).unwrap_or_else(|e| panic!("{who}: {e}"));
        let (front, back) = (part(&made, "Front"), part(&made, "Back"));
        for m in [front, back] {
            assert!(m.is_watertight() && pieces(m) == 1, "{who}");
        }
        let closed = clash(front, back, made.axis, 0.0).unwrap();
        assert!(closed < 0.05, "{who}: closed they share {closed} mm3");
        if f.opens == Opens::Hinge {
            // While a latch lets go, its ramp has to bend past a step. That is all that may be in the way.
            for angle in [1.0, 2.0, 3.0, 5.0, 8.0, 20.0, 45.0, 75.0, 100.0] {
                let shared = clash(front, back, made.axis, angle).unwrap();
                let most = if f.closing == Closing::Latches && angle < 6.0 { 60.0 } else { 0.05 };
                assert!(shared < most, "{who}: {shared} mm3 at {angle} degrees");
            }
        } else {
            // Straight back along what holds it, which leans like the seam.
            let way = DVec3::new(0.0, 8f64.to_radians().cos(), -8f64.to_radians().sin());
            for by in [1.0, 3.0, 6.0, 10.0, 14.0, 18.0, 40.0] {
                let shared = clash(front, &pushed(back, way * by), DVec2::ZERO, 0.0).unwrap();
                let most = if f.closing == Closing::Latches && by < 8.0 { 120.0 } else { 0.05 };
                assert!(shared < most, "{who}: {shared} mm3 after {by} mm");
            }
        }
        if f.closing == Closing::Latches {
            // It holds: a little pull alone does not free it.
            let way = DVec3::new(0.0, 8f64.to_radians().cos(), -8f64.to_radians().sin());
            assert!(clash(front, &pushed(back, way * 1.2), DVec2::ZERO, 0.0).unwrap() > 1.0, "{who}: the latches hold nothing");
        }
    });
}

#[test]
fn what_closes_a_head_stays_out_of_it() {
    let w = Wearer::default();
    let ways: Vec<Face> = [Face::anime(), Face::doll()].into_iter().flat_map(|f| [Closing::Magnets, Closing::Latches, Closing::Screws].map(|closing| Face { closing, opens: Opens::Lift, bed: Some(DVec3::splat(150.0)), ..f.clone() })).collect();
    ways.par_iter().for_each(|f| {
        let (fit, _) = fitted(f, &w);
        let (at, _) = seated(&fit, &w);
        let made = build_for(&fit, &w, COLORS).unwrap();
        let n = w.square().unwrap();
        let (ring, top) = (0.17 * w.tall, w.tall * 0.505 - 0.17 * w.tall);
        for name in ["Front", "Back"] {
            for m in all(&made, name) {
                for p in &m.positions {
                    let p = p.as_dvec3() - DVec3::new(0.0, at.x, at.y);
                    if p.z < ring - 20.0 {
                        continue;
                    }
                    let up = ((p.z - ring).max(0.0) / top).powi(2);
                    let around = ((p.x.abs() / (w.wide / 2.0)).powf(n) + (p.y.abs() / (w.deep / 2.0)).powf(n)).powf(2.0 / n);
                    assert!(around + up > 1.0, "{name} of {:?} with {:?} reaches into the head at {p:.0}", f.style, f.closing);
                }
            }
        }
    });
}

#[test]
fn a_cut_head_fits_the_bed_and_goes_together() {
    let bed = |v: f64| Some(DVec3::splat(v));
    let mut list: Vec<Face> = styles().into_iter().flat_map(|f| [Face { bed: bed(180.0), ..f.clone() }, Face { bed: bed(220.0), vents: true, ..f }]).collect();
    list.extend([
        Face { bed: bed(180.0), opens: Opens::Lift, closing: Closing::Latches, ..Face::doll() },
        Face { bed: bed(180.0), closing: Closing::Screws, vents: true, wig: Wig::Sew, ..Face::anime() },
        Face { bed: bed(180.0), cover: Cover::Most, vents: true, ..Face::anime() },
        Face { bed: bed(150.0), cover: Cover::Half, ..Face::doll() },
    ]);
    list.par_iter().for_each(|f| {
        let who = format!("{:?} {:?} for {:?}", f.style, f.cover, f.bed);
        let whole = build(&Face { bed: None, ..f.clone() }, COLORS).unwrap();
        let made = build(f, COLORS).unwrap_or_else(|e| panic!("{who}: {e}"));
        let mut list: Vec<(&str, &TriMesh)> = made.parts.iter().filter(|p| ["Front", "Back"].contains(&p.0)).map(|p| (p.0, &p.1)).collect();
        println!("{who}: {} pieces, {} pegs", list.len(), made.pegs);
        assert!(list.len() > 2 && list.len() < 12 && made.pegs >= 2, "{who}: {} pieces, {} pegs", list.len(), made.pegs);
        for (name, m) in &list {
            assert!(m.is_watertight() && pieces(m) == 1, "{who} {name}");
            let points: Vec<DVec3> = m.positions.iter().step_by(3).map(|p| p.as_dvec3()).collect();
            let (_, over) = lie(&points, f.bed.unwrap());
            assert!(over < 1.0, "{who}: a piece of the {name} is {over:.1} mm too large");
        }
        // Nothing of the head is lost but what the numbers and the holes for the pegs take.
        for name in ["Front", "Back"] {
            let before: f64 = all(&whole, name).iter().map(|m| m.volume()).sum();
            let after: f64 = all(&made, name).iter().map(|m| m.volume()).sum();
            if f.cover != Cover::Full && name == "Back" {
                continue;
            }
            assert!((after / before - 1.0).abs() < 0.09, "{who}: {name} was {before:.0} and is {after:.0} mm3");
        }
        // The pegs sit in their holes, and no two pieces are in the same place.
        let pegs = all(&made, "Pegs")[0];
        assert_eq!(pieces(pegs), made.pegs, "{who}");
        list.push(("Pegs", pegs));
        for (i, (a, m)) in list.iter().enumerate() {
            for (b, n) in &list[i + 1..] {
                let shared = clash(m, n, DVec2::ZERO, 0.0).unwrap();
                assert!(shared < 0.1, "{who}: {a} and {b} share {shared} mm3");
            }
        }
        // What is let in is all still there, each part in one piece of the front.
        for name in ["Lashes", "Brows", "Mouth", "Nose"] {
            let sum = |b: &Built| all(b, name).iter().map(|m| m.volume()).sum::<f64>();
            assert!((sum(&whole) - sum(&made)).abs() < 0.5, "{who}: {name}");
        }
        assert_eq!(made.into.len(), made.parts.len());
    });
}

#[test]
fn air_gets_in_where_hair_covers_it() {
    let mut list: Vec<Face> = styles().map(|f| Face { vents: true, ..f }).to_vec();
    list.extend([Face { vents: true, cover: Cover::Most, ..Face::anime() }, Face { vents: true, opens: Opens::Lift, parted: true, wig: Wig::Tape, ..Face::doll() }]);
    list.par_iter().for_each(|f| {
        let (plain, made) = (build(&Face { vents: false, parted: false, ..f.clone() }, COLORS).unwrap(), build(f, COLORS).unwrap());
        let (sum, far) = air(&made.air);
        assert!(sum >= AIR && far >= AIR_APART, "{:?}: {sum:.0} mm2, {far:.0} mm apart", f.style);
        assert!(air(&plain.air).0 < sum - 900.0);
        // One can look through each of them: nothing is in the way for 30 mm on both sides.
        let halves: Vec<&TriMesh> = [all(&made, "Front"), all(&made, "Back")].concat();
        for a in made.air.iter().filter(|a| a.place == Place::Behind) {
            let way = if a.at.y > 40.0 && a.at.z < 60.0 { DVec3::Y } else { DVec3::Z };
            let through: usize = halves.iter().map(|m| through(m, a.at - way * 15.0, way).into_iter().filter(|t| *t < 30.0).count()).sum();
            assert_eq!(through, 0, "{:?}: closed at {:.0}", f.style, a.at);
        }
        // From the front one sees none of them.
        assert!(made.air.iter().filter(|a| a.place == Place::Behind).all(|a| a.at.z > 0.55 * f.crown || a.at.y > 0.0));
        assert_eq!(made.air.iter().any(|a| a.place == Place::Mouth), f.parted || f.style == Style::Furry);
    });
}

#[test]
fn a_half_face_ends_at_the_seam_and_has_slots() {
    let f = Face { cover: Cover::Half, ..Face::doll() };
    let made = build(&f, COLORS).unwrap();
    assert!(all(&made, "Back").is_empty() && pieces(part(&made, "Front")) == 1);
    let lean = |p: DVec3| p.y * 8f64.to_radians().cos() - p.z * 8f64.to_radians().sin();
    let front = part(&made, "Front");
    let last = front.positions.iter().map(|p| lean(p.as_dvec3())).fold(f64::MIN, f64::max);
    assert!((last - f.seam).abs() < 0.01, "{last}");
    // A thread through the slot above the ear meets nothing. Somewhere along the edge it is as long as the band is wide.
    let open = |z: f64| (0..60).any(|i| {
        let y = f.seam - 20.0 + i as f64 * 0.3 + z * 8f64.to_radians().tan();
        crossings(front, DVec3::new(60.0, y, z), DVec3::X) == 0
    });
    let long = (0..90).filter(|z| open(*z as f64)).count() as f64;
    assert!((long - f.band - 2.0).abs() < 2.5, "{long} mm for a band of {}", f.band);
}

#[test]
fn a_shell_without_a_seam_lets_the_head_in() {
    [Face::anime(), Face::doll(), Face::furry()].par_iter().for_each(|f| {
        let f = Face { cover: Cover::Most, ..f.clone() };
        let made = build(&f, COLORS).unwrap();
        let [long, wide, room] = made.way_in.unwrap();
        println!("{:?}: {long:.0} x {wide:.0}, {room:.1}", f.style);
        assert!(all(&made, "Back").is_empty() && pieces(part(&made, "Front")) == 1);
        assert!(long > 210.0 && wide > 160.0 && room > -4.0, "{:?}: {long:.0} x {wide:.0}, {room:.1}", f.style);
    });
}

#[test]
fn the_wig_line_leaves_enough_wall() {
    let list: Vec<Face> = [Face::anime(), Face::doll()].into_iter().flat_map(|f| [Wig::Line, Wig::Tape, Wig::Sew, Wig::Magnets].map(|wig| Face { wig, ..f.clone() })).chain([Face { wall: 2.0, wig: Wig::Tape, ..Face::anime() }]).collect();
    list.par_iter().for_each(|f| {
        let (plain, made) = (build(&Face { wig: Wig::None, ..f.clone() }, COLORS).unwrap(), build(f, COLORS).unwrap());
        let (a, b) = (part(&plain, "Front"), part(&made, "Front"));
        assert!(b.is_watertight() && pieces(b) == 1);
        // The groove alone takes about this much.
        assert!((a.volume() - b.volume()).abs() > 100.0, "{:?} {:?}: {}", f.style, f.wig, a.volume() - b.volume());
        let mut least = f64::MAX;
        for i in 0..500 {
            // Along the forehead, and from low to high over it.
            let (x, z) = ((i % 25) as f64 * 5.0 - 60.3, 0.45 * f.crown + (i / 25) as f64 * 1.9 + 0.13);
            let hit = through(b, DVec3::new(x, -300.0, z), DVec3::Y);
            if hit.len() > 1 && 300.0 - hit[0] > 75.0 {
                // At the edge of the groove the line goes through a lip first.
                let lip = if hit.len() > 3 && hit[3] - hit[0] < 12.0 { hit[3] - hit[2] } else { 0.0 };
                least = least.min(hit[1] - hit[0] + lip);
            }
        }
        assert!(least > 0.7, "{:?} {:?}: {least}", f.style, f.wig);
    });
}

#[test]
fn ears_lie_along_the_side_of_the_face() {
    for f in [Face::anime(), Face::doll(), Face { half: 90.0, ..Face::anime() }] {
        let (with, without) = (build(&f, COLORS).unwrap(), build(&Face { ears: 0.0, ..f.clone() }, COLORS).unwrap());
        // How far to the side each reaches at a height: beside the upper and the lower part of the ear.
        let side = |b: &Built, z: f64| part(b, "Front").positions.iter().filter(|p| (p.z as f64 - z).abs() < 1.5 && (-16.0..24.0).contains(&(p.y as f64))).map(|p| p.x as f64).fold(0.0, f64::max);
        let [up, low] = [-25.0, -55.0].map(|z| side(&with, z) - side(&without, z));
        // The face goes in by far more than this between the two.
        assert!(side(&without, -25.0) - side(&without, -55.0) > 7.0);
        assert!((up - low).abs() < 3.5 && up > 3.0 && low > 3.0, "{:?}: it stands off by {up:.1} above and {low:.1} below", f.style);
        assert_eq!(ends(part(&with, "Front"))[1].z, ends(part(&without, "Front"))[1].z);
    }
}
