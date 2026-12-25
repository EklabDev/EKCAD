//! What the tests of track share.
#![allow(dead_code)]
use ekcad_core::geom::{Combine, Placed, Placement, combine};
use ekcad_core::rails::{Built, Parts, build};
use ekcad_core::track::*;
use glam::DVec3;
use rayon::prelude::*;

pub fn straight(u: f64) -> Kind {
    Kind::Straight { length: Len::Units(u), rise: 0.0 }
}
pub fn left() -> Kind {
    Kind::Curve { left: true, rise: 0.0 }
}

/// Adds pieces one after the other.
pub fn chain(t: &mut Track, kinds: impl IntoIterator<Item = Kind>) -> Vec<u32> {
    let mut last = t.pieces.last().map(|p| p.id);
    kinds
        .into_iter()
        .map(|k| {
            let on = last.map(|l| Attach { to: End(l, 1), mine: 0 });
            let id = t.add(k, on, DVec3::ZERO, 0.0);
            last = Some(id);
            id
        })
        .collect()
}

pub fn make(t: &mut Track) -> Parts {
    t.fit_slots();
    build(t, None, None).unwrap()
}

pub fn placed(b: &Built) -> Placed {
    Placed { part: b.part.clone(), place: b.place }
}

/// How much two parts have in common, in cubic millimetres.
pub fn overlap(a: &Built, b: &Built) -> f64 {
    let w = |b: &Built| ekcad_core::eval::world_bounds(&placed(b));
    let (p, q) = (w(a), w(b));
    if p.min.cmpgt(q.max).any() || q.min.cmpgt(p.max).any() {
        return 0.0;
    }
    combine(Combine::Intersect, &[(placed(a), false), (placed(b), false)]).map_or(0.0, |p| p.volume())
}

/// Checks that all parts are closed and that no two share any room.
pub fn sound(t: &mut Track, what: &str) -> Parts {
    let made = make(t);
    for b in &made.built {
        let m = b.part.trimesh().unwrap();
        assert!(m.is_watertight(), "{what}: {:?} is not closed", b.slot);
        assert!(b.part.volume() > 1.0, "{what}: {:?} is inside out", b.slot);
    }
    let n = made.built.len();
    let pairs: Vec<(usize, usize)> = (0..n).flat_map(|i| (i + 1..n).map(move |j| (i, j))).collect();
    let bad: Vec<String> = pairs
        .par_iter()
        .filter_map(|&(i, j)| {
            let v = overlap(&made.built[i], &made.built[j]);
            (v > 0.5).then(|| format!("{:?} and {:?}: {v:.2}", made.built[i].slot, made.built[j].slot))
        })
        .collect();
    assert!(bad.is_empty(), "{what}: {bad:?}");
    made
}

/// Moves the car along every way through every piece: how much it touches, by piece.
pub fn drive(t: &mut Track) -> Vec<(u32, f64)> {
    let solved = t.solve();
    let made = make(t);
    let car = made.built.iter().find(|b| b.slot == Slot::Vehicle).unwrap();
    let rest: Vec<&Built> = made.built.iter().filter(|b| !matches!(b.slot, Slot::Vehicle | Slot::Switch(_) | Slot::Blade(..))).collect();
    let half = t.vehicle.base / 2.0;
    let mut spots = Vec::new();
    for p in &solved.pieces {
        for r in &p.routes {
            let l = r.length();
            let n = (l / 12.0).ceil() as usize;
            spots.extend((0..=n).map(|i| half + (l - 2.0 * half) * i as f64 / n as f64).filter(|s| *s >= half && s + half <= l).map(|s| (p.id, r.spot(s - half), r.spot(s + half), r.spot(s))));
        }
    }
    spots
        .par_iter()
        .map(|(id, a, b, mid)| {
            let x = (b.p - a.p).normalize();
            let y = mid.u.cross(x).normalize();
            let rot = glam::DQuat::from_mat3(&glam::DMat3::from_cols(x, y, x.cross(y)));
            let mut c = car.same();
            // Where the track twists, a stiff car stands on its highest wheels. A quarter of a millimetre more is play.
            let lift = (a.u.angle_between(b.u) / 2.0).sin() * t.fields.gauge / 2.0 + 0.25;
            c.place = Placement { pos: (a.p + b.p) / 2.0 + mid.u * lift, rot, scale: 1.0 };
            (*id, rest.iter().map(|b| overlap(&c, b)).sum::<f64>())
        })
        .collect()
}
