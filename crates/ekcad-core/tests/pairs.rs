//! Bevel gears and worm gears, checked as real solids that turn together.
use ekcad_core::geom::Placement;
use ekcad_core::mechanism::{Bore, BoreShape};
use ekcad_core::pairs::{Pair, PairKind};
use glam::{DAffine3, DQuat};
use manifold3d::{Manifold, MeshGL};
use rayon::prelude::*;

fn bevel(big: u32, small: u32, angle: f64) -> Pair {
    let p = Pair { teeth: [big, small], angle, ..Pair::new(PairKind::Bevel) };
    // Teeth a third as long as the cone, as is usual.
    Pair { face: (p.module * big as f64 / 2.0 / 3.0).clamp(4.0, 12.0), bores: [None; 2], ..p }
}
fn worm(wheel: u32, starts: u32, diameter: f64) -> Pair {
    let p = Pair::new(PairKind::Worm);
    Pair { teeth: [wheel, starts], diameter, thickness: (diameter * 0.5).min(1.6 * (diameter / 2.0 - p.module)), bores: [None; 2], ..p }
}

fn cases() -> Vec<(String, Pair)> {
    let mut out = Vec::new();
    for (a, b, angle) in [(24, 16, 90.0), (20, 20, 90.0), (10, 10, 90.0), (40, 10, 90.0), (60, 12, 90.0), (30, 15, 60.0), (24, 18, 120.0), (16, 24, 90.0), (13, 9, 45.0)] {
        out.push((format!("bevel {a}:{b} at {angle}°"), bevel(a, b, angle)));
    }
    out.push(("bevel, small teeth, 25°".into(), Pair { module: 1.0, pressure: 25.0, backlash: 0.15, face: 6.0, ..bevel(36, 18, 90.0) }));
    for (z, n, d) in [(30, 1, 16.0), (20, 2, 16.0), (40, 1, 14.0), (24, 4, 20.0), (15, 1, 16.0), (60, 3, 24.0)] {
        out.push((format!("worm {z}:{n}, {d} mm"), worm(z, n, d)));
        out.push((format!("left worm {z}:{n}, {d} mm"), Pair { left: true, ..worm(z, n, d) }));
    }
    out.push(("steep worm".into(), Pair { pressure: 28.0, module: 2.0, backlash: 0.3, ..worm(24, 1, 20.0) }));
    out
}

fn solids(p: &Pair) -> [Manifold; 2] {
    let made = p.build([0, 1]).unwrap();
    made.bodies.map(|m| {
        assert!(m.is_watertight());
        let v: Vec<f32> = m.positions.iter().flat_map(|p| p.to_array()).collect();
        Manifold::from_meshgl(&MeshGL::new(&v, 3, m.tris.as_flattened()).unwrap().merge(0.0)).unwrap()
    })
}

fn put(m: &Manifold, p: &Placement) -> Manifold {
    let a: DAffine3 = p.matrix();
    m.transform(&[a.x_axis.x, a.x_axis.y, a.x_axis.z, a.y_axis.x, a.y_axis.y, a.y_axis.z, a.z_axis.x, a.z_axis.y, a.z_axis.z, a.translation.x, a.translation.y, a.translation.z])
}

/// How much the two overlap when the first is turned by a bit more.
fn overlap(p: &Pair, b: &[Manifold; 2], turn: f64, more: f64) -> f64 {
    let mut s = Pair { turn, ..*p }.spots();
    s[0] = s[0].then(&Placement { rot: DQuat::from_rotation_z(more), ..Default::default() });
    put(&b[0], &s[0]).intersection(&put(&b[1], &s[1])).volume()
}

/// Turned by less than the play nothing touches. Turned by more, teeth meet.
#[test]
fn pairs_turn_freely_with_the_right_play() {
    let bad: Vec<String> = cases()
        .into_par_iter()
        .flat_map_iter(|(name, p)| {
            let start = std::time::Instant::now();
            let b = solids(&p);
            let took = start.elapsed();
            // The play is set in the middle of the teeth of a bevel gear.
            let r = p.module * p.teeth[0] as f64 / 2.0;
            let r = if p.kind == PairKind::Bevel {
                let half = p.angle.to_radians().sin().atan2(p.teeth[1] as f64 / p.teeth[0] as f64 + p.angle.to_radians().cos());
                r - p.face / 2.0 * half.sin()
            } else {
                r
            };
            let mut out = Vec::new();
            let (mut most, mut least) = (0.0f64, f64::MAX);
            for k in 0..48 {
                // A few whole teeth, and every stage between two of them.
                let turn = k as f64 / 48.0 * 3.3 * 360.0 / p.teeth[1] as f64;
                for side in [-1.0, 1.0] {
                    let by = |f: f64| overlap(&p, &b, turn, side * f * p.backlash / 2.0 / r);
                    most = most.max(by(0.7));
                    least = least.min(by(1.6));
                }
            }
            let parts: usize = b.iter().map(|b| b.num_tri()).sum();
            eprintln!("{name}: {parts} triangles in {took:?}, {most:.5} mm³ within the play, {least:.5} beyond it");
            if most > 0.005 || least < 1e-3 {
                out.push(format!("{name}: {most:.5} mm³ within the play, {least:.5} beyond it"));
            }
            out
        })
        .collect();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Shows that the check above can fail.
#[test]
fn a_wrong_position_is_caught() {
    for p in [bevel(24, 16, 90.0), worm(30, 1, 16.0)] {
        let b = solids(&p);
        let half = std::f64::consts::PI / p.teeth[0] as f64;
        assert!(overlap(&p, &b, 0.0, half) > 1.0);
        // A worm that turns the wrong way for its thread.
        let s = Pair { turn: 90.0, left: !p.left, ..p }.spots();
        if p.kind == PairKind::Worm {
            assert!(put(&b[0], &s[0]).intersection(&put(&b[1], &s[1])).volume() > 0.5);
        }
    }
}

#[test]
fn they_stand_on_the_ground() {
    for (name, p) in cases() {
        let b = solids(&p);
        for flat in [false, true] {
            let s = Pair { flat, turn: 17.0, ..p }.spots();
            let boxes = [0, 1].map(|i| put(&b[i], &s[i]).bounding_box().unwrap());
            let low = boxes[0].min()[2].min(boxes[1].min()[2]);
            assert!(low.abs() < if flat { 1e-3 } else { 0.1 } && low > -1e-3, "{name} flat {flat}: lowest at {low}");
            if flat {
                assert!(boxes[1].min()[0] - boxes[0].max()[0] > 3.0, "{name} overlaps when flat");
            }
        }
    }
}

#[test]
fn shafts_and_limits() {
    for kind in [PairKind::Bevel, PairKind::Worm] {
        let plain = Pair { bores: [None; 2], ..Pair::new(kind) };
        let whole = solids(&plain).map(|m| m.volume());
        for shape in [BoreShape::Round, BoreShape::D, BoreShape::Hex, BoreShape::Key] {
            let p = Pair { bores: [Some(Bore { shape, size: 5.0 }); 2], ..plain };
            for (b, v) in solids(&p).iter().zip(whole) {
                assert!(b.volume() < v - 80.0 && b.genus() == 1, "{kind:?} {shape:?}");
            }
        }
        let bad = [
            Pair { module: f64::NAN, ..plain },
            Pair { module: 0.0, ..plain },
            Pair { teeth: [3, 1], ..plain },
            Pair { teeth: [150, 9], ..plain },
            Pair { face: 100.0, thickness: 100.0, ..plain },
            Pair { bores: [Some(Bore { shape: BoreShape::Round, size: 60.0 }); 2], ..plain },
        ];
        for p in bad {
            assert!(p.build([0, 0]).is_err_and(|e| !e.is_empty()), "{p:?}");
        }
        assert!(plain.facts().len() >= 3);
    }
}

/// Writes files for a slicer, if asked to.
#[test]
fn print_files() {
    use ekcad_core::export::{Part, write_3mf};
    let Ok(dir) = std::env::var("EKCAD_PRINTS") else { return };
    for (file, kind) in [("bevel", PairKind::Bevel), ("worm", PairKind::Worm)] {
        let p = Pair { flat: true, ..Pair::new(kind) };
        let mut bodies = p.build([0, 3]).unwrap().bodies;
        for (b, at) in bodies.iter_mut().zip(p.spots()) {
            b.positions.iter_mut().for_each(|v| *v = at.point(v.as_dvec3()).as_vec3());
        }
        let list: Vec<Part> = bodies.iter().enumerate().map(|(i, mesh)| Part { name: p.name(i), mesh }).collect();
        write_3mf(&list, &[], std::fs::File::create(format!("{dir}/{file}.3mf")).unwrap()).unwrap();
    }
}
