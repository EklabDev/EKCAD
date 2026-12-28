//! Heads: they fit who they are made for, one can look out, and the halves open and close.

use ekcad_core::head::{Built, Face, Style, Wearer, axis, build, clash, eye_depths, fitted, peepholes, seated, side_line, skin, spare};
use ekcad_core::mesh::TriMesh;
use glam::{DVec2, DVec3};
use rayon::prelude::*;

const COLORS: [u8; 6] = [0, 7, 6, 3, 1, 5];

/// Small, usual, large, and one with glasses.
fn wearers() -> Vec<Wearer> {
    let of = |around, wide, deep, tall| Wearer { around, wide, deep, tall, ..Default::default() };
    vec![of(532.0, 140.0, 178.0, 205.0), Wearer::default(), of(605.0, 163.0, 211.0, 250.0), Wearer { glasses: true, ..Default::default() }]
}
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

#[test]
fn a_head_fits_whoever_it_is_made_for() {
    styles().par_iter().for_each(|face| {
        wearers().par_iter().for_each(|w| {
            let (f, larger) = fitted(face, w);
            assert!((1.0..1.4).contains(&larger), "{:?} for {w:?} needs {larger}", f.style);
            let least = spare(&f, w).into_iter().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
            assert!(least.1 >= 0.0, "{:?} for {w:?}: {least:?}", f.style);
        });
    });
}

#[test]
fn a_face_that_is_too_small_is_noticed() {
    let f = Face { half: 80.0, ..Default::default() };
    assert!(spare(&f, &Wearer::default()).iter().any(|(name, room)| *name == "the sides" && *room < 0.0));
}

#[test]
fn measurements_that_contradict_each_other_are_noticed() {
    assert!(Wearer::default().square().is_some_and(|n| (2.0..3.0).contains(&n)));
    assert_eq!(Wearer { around: 700.0, ..Default::default() }.square(), None);
    assert_eq!(Wearer { around: 420.0, ..Default::default() }.square(), None);
}

/// Every part of every style, for a small, a usual and a large head.
fn check(face: Face) {
    wearers()[..3].par_iter().for_each(|w| {
        let (f, _) = fitted(&face, w);
        let made = build(&f, COLORS).unwrap();
        let who = format!("{:?} for {w:?}", f.style);
        for (name, m) in &made.parts {
            assert!(m.is_watertight() && m.volume() > 10.0, "{name} of {who}");
        }
        let (front, back) = (part(&made, "Front"), part(&made, "Back"));
        let at = axis(&f, &skin(&f));
        for angle in [0.0, 1.0, 3.0, 8.0, 20.0, 45.0, 75.0, 100.0] {
            let shared = clash(front, back, at, angle).unwrap();
            assert!(shared < 0.05, "{shared} mm3 at {angle} degrees, {who}");
        }
        // No two parts are in the same place.
        for (i, (a, m)) in made.parts.iter().enumerate() {
            for (b, n) in &made.parts[i + 1..] {
                let shared = clash(m, n, DVec2::ZERO, 0.0).unwrap();
                assert!(shared < 0.5, "{a} and {b} share {shared} mm3, {who}");
            }
        }
        // The ears belong to the face: the back has nothing outside of the skin at the sides.
        if f.style == Style::Furry {
            // They stand on the front half, so the back swings past them.
            for angle in [3.0, 20.0, 60.0, 100.0] {
                let shared = clash(part(&made, "Ears"), back, at, angle).unwrap();
                assert!(shared < 0.05, "{shared} mm3 of the ears at {angle} degrees, {who}");
            }
        } else {
            let s = skin(&f);
            let widest = s.shown.iter().map(|p| p.x).fold(0.0, f64::max);
            let most = |m: &TriMesh| m.positions.iter().map(|p| p.x as f64).fold(0.0, f64::max);
            assert!(most(front) > widest + 3.0 && most(back) <= widest + 0.01, "{who}");
        }
        // Each eye is open, and a line through any hole meets nothing but air.
        let eyes = ["Eyes", "Eye darks", "Iris"];
        let holes = peepholes(&f);
        assert!(holes.len() > 80, "{} holes, {who}", holes.len());
        for (p, way) in &holes {
            for name in eyes {
                let m = part(&made, name);
                assert_eq!(crossings(m, *p, *way) + crossings(m, *p, -*way), 0, "a hole of {name} is closed, {who}");
            }
            assert_eq!(crossings(front, *p, -DVec3::Y), 0, "the face is before a hole, {who}");
        }
    });
}
#[test]
fn an_anime_head_opens_and_its_eyes_let_light_through() {
    check(Face::anime());
}
#[test]
fn a_doll_head_opens_and_its_eyes_let_light_through() {
    check(Face::doll());
}
#[test]
fn a_furry_head_opens_and_its_eyes_let_light_through() {
    check(Face::furry());
}

#[test]
fn the_side_view_has_a_hollow_at_the_eyes_and_a_nose_before_it() {
    for f in [Face::anime(), Face::doll()] {
        let s = skin(&f);
        // How far the face reaches to the front in its middle, between two heights.
        let front = |low: f64, high: f64| s.shown.iter().filter(move |p| p.x.abs() < 3.0 && p.y < 0.0 && (low..high).contains(&p.z)).map(|p| -p.y);
        let most = |low, high| front(low, high).fold(0.0, f64::max);
        let hollow = front(-20.0, 5.0).fold(f64::MAX, f64::min);
        let tip = if f.style == Style::Doll { 0.294 } else { 0.276 } * (f.crown + f.chin) - f.chin;
        let (brow, nose, chin) = (most(20.0, 50.0), most(tip - 5.0, tip + 5.0), most(-0.97 * f.chin, -0.88 * f.chin));
        assert!(brow > hollow + 4.0 && nose > hollow + 16.0 && nose > chin + 12.0, "{:?}: brow {brow}, hollow {hollow}, nose {nose}, chin {chin}", f.style);
    }
}

#[test]
fn both_sides_are_alike() {
    for f in styles() {
        let s = skin(&f);
        let widest = s.shown.iter().fold([0f64; 2], |[a, b], p| [a.min(p.x), b.max(p.x)]);
        assert!((widest[0] + widest[1]).abs() < 1e-6, "{widest:?}");
    }
}

/// The outline from the side is measured from real masks, and the skin keeps to it.
#[test]
fn from_the_side_the_face_is_as_drawn() {
    let mut faces = styles().to_vec();
    faces.extend([
        Face { nose: 0.0, ..Face::anime() }, Face { nose: 1.6, ..Face::doll() }, Face { nose_up: 6.0, ..Face::anime() }, Face { profile: -6.0, ..Face::doll() },
        Face { muzzle: 0.0, ..Face::furry() }, Face { muzzle: 1.3, ..Face::furry() }, Face { forehead: 1.1, ..Face::anime() },
    ]);
    for f in faces {
        let s = skin(&f);
        let mut middle: Vec<DVec2> = s.shown.iter().filter(|p| p.x.abs() < 1e-6 && p.y < -30.0).map(|p| DVec2::new(-p.y, p.z)).collect();
        middle.sort_by(|a, b| a.y.total_cmp(&b.y));
        if f.muzzle > 0.0 {
            // One sees the pads beside the split lip, and the mouth itself is open.
            let mouth = -f.mouth_at * f.chin;
            for p in &mut middle {
                p.x = s.shown.iter().filter(|q| q.x.abs() < 30.0 && (q.z - p.y).abs() < 0.8).map(|q| -q.y).fold(p.x, f64::max);
            }
            middle.retain(|p| (p.y - mouth).abs() > f.mouth_open);
        }
        let off: Vec<f64> = side_line(&f).iter().filter(|p| f.muzzle == 0.0 || (p.y + f.mouth_at * f.chin).abs() > f.mouth_open).map(|p| {
            // Across the line, since a height alone says little where it runs flat.
            middle.windows(2).map(|w| {
                let d = w[1] - w[0];
                p.distance(w[0] + d * ((*p - w[0]).dot(d) / d.length_squared().max(1e-12)).clamp(0.0, 1.0))
            }).fold(f64::MAX, f64::min)
        }).collect();
        let (mean, most) = (off.iter().sum::<f64>() / off.len() as f64, off.iter().copied().fold(0.0, f64::max));
        assert!(mean < 0.25 && most < 1.0, "{:?}: {mean} mm on average, {most} mm at most", f.style);
    }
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

#[test]
fn the_face_has_a_wall_everywhere() {
    styles().par_iter().for_each(|f| {
        let made = build(f, COLORS).unwrap();
        let front = part(&made, "Front");
        let (mut thin, mut all) = (vec![], 0);
        // From the front, over the face from the chin to the forehead.
        for i in -16..=16 {
            for j in 0..34 {
                let p = DVec3::new(i as f64 * 4.0 + 0.13, -300.0, -0.86 * f.chin + j as f64 * 5.0 + 0.17);
                let hit = through(front, p, DVec3::Y);
                if hit.len() < 2 || 300.0 - hit[0] < 60.0 {
                    continue;
                }
                all += 1;
                if hit[1] - hit[0] < 1.2 {
                    thin.push((p.x, p.z, hit[1] - hit[0]));
                }
            }
        }
        // The edges of what is cut run out thin.
        assert!(all > 400 && thin.len() * 100 <= all, "{:?}: {} of {all}, {thin:.1?}", f.style, thin.len());
    });
}

#[test]
fn nothing_presses_on_the_head() {
    let w = wearers();
    styles().par_iter().for_each(|face| {
        w.par_iter().for_each(|w| {
            let (f, _) = fitted(face, w);
            let (at, _) = seated(&f, w);
            let made = build(&f, COLORS).unwrap();
            // The skull above the eyes: a round top on the widest ring. Hair and padding are not counted.
            let n = w.square().unwrap();
            let ring = 0.17 * w.tall;
            let top = w.tall * 0.505 - ring;
            for name in ["Front", "Back"] {
                for p in &part(&made, name).positions {
                    let p = p.as_dvec3() - DVec3::new(0.0, at.x, at.y);
                    if p.z < ring - 20.0 {
                        continue;
                    }
                    let up = ((p.z - ring).max(0.0) / top).powi(2);
                    let around = ((p.x.abs() / (w.wide / 2.0)).powf(n) + (p.y.abs() / (w.deep / 2.0)).powf(n)).powf(2.0 / n);
                    assert!(around + up > 1.0, "{name} of {:?} reaches into the head at {p:.0} for {w:?}", f.style);
                }
            }
        });
    });
}

#[test]
fn changed_settings_still_make_whole_parts() {
    let changed = [
        Face { ears: 1.4, ..Face::doll() }, Face { seam: 25.0, ..Face::anime() }, Face { wall: 2.0, ..Face::doll() }, Face { muzzle: 0.0, ..Face::furry() },
        Face { muzzle: 1.4, wall: 3.5, ..Face::furry() }, Face { ears: 0.0, smile: 14.0, ..Face::furry() }, Face { eye_wide: 58.0, eye_tall: 44.0, ..Face::anime() },
    ];
    styles().into_iter().chain(changed).collect::<Vec<_>>().par_iter().for_each(|f| {
        let made = build(f, COLORS).unwrap();
        for (name, m) in &made.parts {
            assert!(m.is_watertight(), "{name} of {f:?}");
        }
        for (name, n) in [("Front", 1), ("Back", 1), ("Ears", 2)] {
            if let Some((_, m)) = made.parts.iter().find(|p| p.0 == name) {
                assert_eq!(pieces(m), n, "{name} of {f:?}");
            }
        }
    });
}

#[test]
fn the_closed_head_has_room_for_the_neck() {
    let mut faces = styles().to_vec();
    faces.extend([Face { neck: 420.0, ..Face::anime() }, Face { neck: 420.0, ..Face::doll() }]);
    faces.extend(styles().map(|f| Face { neck: 440.0, ..f }));
    faces.extend(wearers()[..3].iter().map(|w| fitted(&Face::anime(), w).0));
    faces.par_iter().for_each(|f| {
        let made = build(f, COLORS).unwrap();
        // Nothing is cut off by a wide opening, like what holds the lower magnets.
        made.parts.iter().take(2).for_each(|(name, m)| assert_eq!(pieces(m), 1, "{name} of {:?} for a neck of {}", f.style, f.neck));
        let room = made.neck_room();
        println!("{:?} {:.0}: {room:.0}", f.style, f.neck);
        // What the user reads is what was measured, not what was asked for.
        assert!(f.style != Style::Furry || f.neck > 400.0 || room > f.neck + 50.0, "{room:.0}");
        assert!(f.style == Style::Furry || room < f.neck.max(400.0) + 30.0, "{:?}: {room:.0} for {}", f.style, f.neck);
        // A doll cannot go further because of its magnets, which is told with the step.
        let most = if f.style == Style::Doll { 419.0 } else { f.neck };
        assert!(room >= f.neck.min(most), "{:?}: {room:.0} mm around for a neck of {}", f.style, f.neck);
    });
}

#[test]
fn the_doll_is_widest_at_the_temples() {
    // Half the width at rising heights, as measured on a photo of such a head.
    let f = Face::doll();
    let s = skin(&f);
    for (h, half) in [(0.10, 50.2), (0.20, 70.4), (0.30, 82.1), (0.45, 92.8), (0.60, 98.5), (0.70, 95.4), (0.80, 85.6), (0.90, 67.2)] {
        let z = h * (f.crown + f.chin) - f.chin;
        let is = s.shown.iter().filter(|p| (p.z - z).abs() < 1.5).map(|p| p.x).fold(0.0, f64::max);
        assert!((is - half).abs() < 1.0, "at {h}: {is:.1} and not {half}");
    }
}

#[test]
fn slim_faces_are_not_refused_for_their_eyes() {
    let slim = |f: Face, wide: f64, crown: f64, chin: f64| Face { half: f.half * wide, crown: f.crown * crown, chin: f.chin * chin, ..f };
    [slim(Face::anime(), 0.88, 1.0, 0.9), slim(Face::anime(), 0.88, 1.15, 1.0), slim(Face::doll(), 0.88, 1.15, 0.9)].par_iter().for_each(|f| {
        f.check().unwrap();
        let (fit, _) = fitted(f, &Wearer::default());
        let made = build(&fit, COLORS).unwrap();
        for name in ["Front", "Back"] {
            assert_eq!(pieces(part(&made, name)), 1, "{:?}: the {name} is in pieces", f.style);
        }
    });
}

#[test]
fn magnets_and_pegs_stay_out_of_a_wide_head() {
    // Little padding, so that nothing but the fit keeps them out.
    let w = Wearer { wide: 172.0, around: 615.0, room: 3.0, ..Wearer::default() };
    [Face::anime(), Face::doll()].par_iter().for_each(|f| {
        let (fit, larger) = fitted(f, &w);
        assert!(larger > 1.0 && larger < 1.08, "{larger}");
        assert!(spare(&fit, &w).iter().filter(|r| r.0 == "the magnets").all(|r| r.1 >= 0.0));
        let (at, _) = seated(&fit, &w);
        let made = build(&fit, COLORS).unwrap();
        // At the widest ring of the head, where the upper holders are the nearest.
        let n = w.square().unwrap();
        for name in ["Front", "Back"] {
            for p in &part(&made, name).positions {
                let p = p.as_dvec3() - DVec3::new(0.0, at.x, at.y);
                if (p.z - 0.17 * w.tall).abs() < 25.0 {
                    let around = (p.x.abs() / (w.wide / 2.0)).powf(n) + (p.y.abs() / (w.deep / 2.0)).powf(n);
                    assert!(around > 1.0, "{name} of {:?} reaches into the head at {p:.0}", f.style);
                }
            }
        }
    });
}

#[test]
fn eyes_face_the_front_and_lie_close_behind_the_skin() {
    for f in styles() {
        let (deep, [side, _]) = eye_depths(&f);
        assert!(deep.iter().all(|d| (3.0..10.0).contains(d)) && side < 24.0, "{:?} {deep:?} {side}", f.style);
        // Following the round of the head, they look farther to the side.
        let (_, [round, _]) = eye_depths(&Face { eye_front: 0.0, ..f.clone() });
        assert!(round > side + 5.0, "{:?} {round} {side}", f.style);
        // The line of the middle, as seen from the side, stays.
        let [a, b] = [f.eye_front, 0.0].map(|eye_front| side_line(&Face { eye_front, ..f.clone() }));
        assert!(a.iter().zip(&b).all(|(a, b)| a.distance(*b) < 0.8), "{:?}", f.style);
    }
}
