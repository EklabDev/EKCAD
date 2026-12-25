//! Track side by side, junctions of all kinds, turntables, rides with slopes,
//! and connectors of other sizes.

#[path = "common/track.rs"]
mod common;
use common::*;
use ekcad_core::grips::{Knob, Trial, grips, set};
use ekcad_core::rails::{outlines, section_of, swing};
use ekcad_core::track::*;
use glam::DVec3;
use rayon::prelude::*;

fn form(form: Form, length: f64, gap: f64, switch: bool) -> Kind {
    Kind::Form { form, left: true, length: Len::Mm(length), gap, count: 3, stops: false, switch }
}
fn ride(go: Go, slope: [f64; 2]) -> Kind {
    Kind::Ride { go, length: Len::Units(1.0), slope }
}
fn quiet(s: System) -> Track {
    let mut t = Track::new(s);
    t.supports.on = false;
    t
}
/// A length and gap at which nothing is cramped.
fn sizes(t: &Track) -> (f64, f64) {
    (t.fields.width * 7.0, t.fields.width * 1.6)
}

#[test]
fn every_lane_goes_on() {
    for s in System::ALL {
        let mut t = quiet(s);
        t.fields.lanes = 2;
        chain(&mut t, [straight(1.0), left()]);
        let solved = t.solve();
        let p = &solved.pieces[0];
        assert_eq!((p.centers.len(), p.ports.len()), (2, 4));
        // Both lanes are joined, and four ends are left.
        assert_eq!((solved.joints.len(), solved.open.len()), (2, 4), "{}", s.name());
        // Single track on each lane of the wide one.
        for e in solved.open.clone().into_iter().filter(|e| e.0 == 2) {
            let id = t.add(straight(0.5), Some(Attach { to: e, mine: 0 }), DVec3::ZERO, 0.0);
            t.piece_mut(id).unwrap().own.insert("lanes".into(), 1.into());
        }
        let solved = t.solve();
        let (a, b) = (solved.piece(3).unwrap(), solved.piece(4).unwrap());
        assert!((a.at.distance(b.at) - t.fields.spacing).abs() < 1e-6, "{}", s.name());
        assert_eq!(solved.joints.len(), 4);
        t.fields.auto_bank = false;
        sound(&mut t, s.name());
    }
}

#[test]
fn wide_track_goes_back_to_wide_track() {
    let mut t = quiet(System::Train);
    t.fields.lanes = 3;
    let ids = chain(&mut t, [straight(1.0)]);
    // Attached to where the first one begins.
    let solved = t.solve();
    for lane in 0..3 {
        let to = End(ids[0], lane * 2);
        let mine = Track::lane_for(&solved, to, 3, 2);
        let mut u = t.clone();
        u.add(straight(1.0), Some(Attach { to, mine }), DVec3::ZERO, 0.0);
        assert_eq!(u.solve().joints.len(), 3, "lane {lane}");
    }
}

#[test]
fn all_forms_are_sound_and_open() {
    let jobs: Vec<(System, Form)> = System::ALL.into_iter().flat_map(|s| Form::ALL.map(|f| (s, f))).collect();
    let bad: Vec<String> = jobs
        .into_par_iter()
        .filter_map(|(s, f)| {
            let mut t = quiet(s);
            t.vehicle.on = true;
            let (l, g) = sizes(&t);
            let l = if f == Form::TurningLoop { t.fields.radius * 2.8 } else { l };
            chain(&mut t, [straight(1.0), form(f, l, g, false)]);
            let what = format!("{} {f:?}", s.name());
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                sound(&mut t, &what);
                let worst = drive(&mut t).into_iter().map(|h| h.1).fold(0.0, f64::max);
                assert!(worst < 0.5, "{what}: the car touches {worst:.1} mm³");
            }))
            .err()
            .map(|e| e.downcast_ref::<String>().cloned().unwrap_or(what))
        })
        .collect();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn switches_in_all_forms() {
    let want = [(Form::ThreeWay, 2), (Form::Siding, 1), (Form::Fan, 2), (Form::Crossover, 2), (Form::Scissors, 4), (Form::Triangle, 3), (Form::Delta, 3)];
    for s in [System::Train, System::Road, System::Marble] {
        for (f, n) in want {
            let mut t = quiet(s);
            let (l, g) = sizes(&t);
            let what = format!("{} {f:?}", s.name());
            let g = if f == Form::Scissors { g * 1.8 } else { g };
            chain(&mut t, [form(f, l * 2.0, g, true)]);
            let made = sound(&mut t, &what);
            let blades: Vec<_> = made.built.iter().filter(|b| matches!(b.slot, Slot::Blade(..))).collect();
            let notes = made.notes.iter().any(|n| n.text.contains("switch"));
            println!("{what}: {} of {n}, {:?}", blades.len(), made.notes.iter().map(|n| &n.text).collect::<Vec<_>>());
            assert!(blades.len() == n || notes, "{what}: {} switches and no word about it", blades.len());
            // The curves of a marble run are too short for a switch each.
            assert!(!blades.is_empty() || (s, f) == (System::Marble, Form::ThreeWay), "{what}: none at all");
            let ranges = swing(&t, 1);
            assert_eq!(ranges.len(), blades.len());
            for (b, r) in blades.iter().zip(ranges) {
                for k in 0..=4 {
                    let mut b = b.same();
                    let more = between(r[0].to_degrees(), r[1].to_degrees()).to_radians() * k as f64 / 4.0;
                    b.place.rot = glam::DQuat::from_rotation_z(more) * b.place.rot;
                    let v = overlap(&made.built[0], &b);
                    assert!(v < 0.05, "{what} at {k}: {v}");
                }
            }
        }
    }
}

#[test]
fn by_hand_is_the_same_junction() {
    let l = Len::Units(1.5);
    let kinds = [
        Kind::Junction { fork: Fork::Left, length: l, switch: false },
        Kind::Junction { fork: Fork::Y, length: l, switch: false },
        Kind::Crossing { length: l, angle: 60.0 },
        form(Form::Scissors, 200.0, 60.0, false),
        form(Form::Triangle, 220.0, 60.0, false),
    ];
    for k in kinds {
        let mut t = quiet(System::Train);
        chain(&mut t, [straight(0.5), k.clone()]);
        let ends = t.solve().pieces[1].ports.len();
        for e in 1..ends {
            t.add(straight(0.25), Some(Attach { to: End(2, e), mine: 0 }), DVec3::ZERO, 0.0);
        }
        let before = t.solve();
        t.pieces[1].kind = t.by_hand(&t.pieces[1]).unwrap();
        t.check().unwrap();
        let after = t.solve();
        for (a, b) in before.pieces.iter().zip(&after.pieces) {
            assert_eq!(a.ports.len(), b.ports.len(), "{k:?}");
            assert!(a.ports.iter().zip(&b.ports).all(|(p, q)| p.pos.distance(q.pos) < 0.01), "{k:?}");
        }
        sound(&mut t, "by hand");
    }
}

#[test]
fn yards_have_buffers() {
    for s in System::ALL {
        let mut t = quiet(s);
        let (l, g) = sizes(&t);
        chain(&mut t, [straight(0.5), Kind::Form { form: Form::Fan, left: true, length: Len::Mm(l * 1.4), gap: g, count: 3, stops: true, switch: false }]);
        let solved = t.solve();
        assert_eq!(solved.pieces[1].ports.len(), 1, "{}", s.name());
        assert_eq!(solved.open.len(), 1);
        sound(&mut t, s.name());
    }
}

#[test]
fn turntables_turn() {
    for s in System::ALL {
        let mut t = quiet(s);
        t.vehicle.on = true;
        let long = (t.fields.width * 4.0).max(t.vehicle.length + 60.0);
        chain(&mut t, [straight(1.0), Kind::Turntable { length: Len::Mm(long), ways: vec![0.0, 60.0, -60.0], facing: 0 }]);
        for e in 1..4 {
            t.add(straight(0.5), Some(Attach { to: End(2, e), mine: 0 }), DVec3::ZERO, 0.0);
        }
        t.check().unwrap();
        let made = sound(&mut t, s.name());
        let base = made.built.iter().find(|b| matches!(b.slot, Slot::Piece(2, _))).unwrap();
        let disc = made.built.iter().find(|b| b.slot == Slot::Disc(2)).unwrap();
        // Lies on the floor of the base, and turns freely all the way.
        for k in 0..12 {
            let mut d = disc.same();
            d.place.rot = glam::DQuat::from_rotation_z(k as f64 * 0.5236) * d.place.rot;
            assert!(overlap(base, &d) < 0.05, "{} at {k}", s.name());
            d.place.pos.z -= 0.5;
            assert!(overlap(base, &d) > 1.0, "{}: it floats", s.name());
        }
        assert!(!t.advice(&t.solve()).iter().any(|n| n.text.contains("disc")), "{:?}", t.advice(&t.solve()));
        // The track on the disc is level with the track before it.
        let top = |b: &ekcad_core::rails::Built| ekcad_core::eval::world_bounds(&placed(b)).min.z;
        assert!(top(base).abs() < 0.01);
    }
    let mut t = quiet(System::Train);
    chain(&mut t, [Kind::Turntable { length: Len::Mm(160.0), ways: vec![0.0, 10.0], facing: 0 }]);
    assert!(t.check().is_err(), "two ends on top of each other");
}

#[test]
fn rides_follow_the_slope() {
    let mut t = Track::new(System::Coaster);
    chain(&mut t, [straight(1.0), ride(Go::Straight, [0.0, 40.0]), ride(Go::Straight, [0.0, 40.0]), ride(Go::Left, [0.0, 0.0]), ride(Go::Straight, [0.0, -30.0]), ride(Go::Right, [0.0, 0.0]), straight(1.0)]);
    t.check().unwrap();
    let solved = t.solve();
    assert!(solved.notes.is_empty(), "{:?}", solved.notes);
    for (a, b) in &solved.joints {
        let (p, q) = (solved.port(*a).unwrap(), solved.port(*b).unwrap());
        assert!(p.pos.distance(q.pos) < 1e-6 && p.dir().dot(q.dir()) < -0.9999, "a kink between {a:?} and {b:?}");
    }
    // Along the way, too, and the length is right.
    for p in &solved.pieces {
        for w in p.routes[0].spots.windows(2) {
            let step = w[1].p - w[0].p;
            assert!(step.normalize().dot(w[0].t) > 0.999, "{}", p.id);
            assert!((w[1].s - w[0].s - step.length()).abs() < 0.02);
        }
    }
    assert!(solved.pieces[3].at.z > 40.0);
    sound(&mut t, "ride");
    // A level piece on a slope is noticed.
    let mut t = Track::new(System::Coaster);
    chain(&mut t, [ride(Go::Straight, [0.0, 40.0]), Kind::Station { length: Len::Units(1.0), sides: Sides::Left, platform: 20.0 }]);
    assert!(t.solve().notes.iter().any(|n| n.text.contains("level")));
    // Taken off, it keeps its slope.
    let mut t = Track::new(System::Coaster);
    chain(&mut t, [ride(Go::Straight, [0.0, 40.0]), ride(Go::Straight, [0.0, 10.0])]);
    t.detach(2);
    assert!(matches!(t.pieces[1].kind, Kind::Ride { slope, .. } if (slope[0] - 40.0).abs() < 1e-6), "{:?}", t.pieces[1].kind);
}

#[test]
fn connectors_of_all_sizes_fit() {
    for c in [Connector::Peg, Connector::Puzzle, Connector::Clip] {
        for (long, wide, neck, thick) in [(12.0, 9.0, 5.0, 0.0), (8.0, 12.0, 6.0, 4.0), (16.0, 8.0, 0.0, 3.0), (0.0, 0.0, 0.0, 5.0)] {
            let mut t = quiet(System::Train);
            let f = &mut t.fields;
            (f.connector, f.tab_long, f.tab_wide, f.tab_neck, f.tab_thick) = (c, long, wide, neck, thick);
            t.check().unwrap();
            chain(&mut t, [straight(0.5), left(), straight(0.5)]);
            let what = format!("{c:?} {long} {wide} {neck} {thick}");
            let made = sound(&mut t, &what);
            let (tab, hole) = outlines(&t.fields, &None).unwrap();
            let x = |l: &Vec<Vec<glam::DVec2>>| l.iter().flatten().map(|p| p.x).fold(0.0, f64::max);
            let y = |l: &Vec<Vec<glam::DVec2>>| l.iter().flatten().map(|p| p.y).fold(0.0, f64::max);
            if long > 0.0 {
                assert!((x(&tab) - long.max(if c == Connector::Peg { wide * 0.875 } else { 0.0 })).abs() < 0.1, "{what}: {}", x(&tab));
                assert!((y(&tab) * 2.0 - wide).abs() < 0.3, "{what}: {}", y(&tab) * 2.0);
            }
            assert!(x(&hole) > x(&tab));
            // It still holds.
            let mut b = made.built[1].same();
            // A puzzle piece with little slope has to move further before it catches.
            b.place.pos.x += t.fields.play * if c == Connector::Puzzle { 9.0 } else { 4.5 };
            assert!(overlap(&made.built[0], &b) > 0.05, "{what}: nothing holds it");
        }
    }
    let mut t = Track::new(System::Train);
    assert!(section_of(&t.fields, &None).is_some());
    t.fields.tab_neck = 9.0;
    t.fields.tab_wide = 6.0;
    assert!(t.fields.check().is_err());
}

#[test]
fn handles_follow_their_values() {
    let one = Len::Units(1.0);
    let kinds = [
        straight(1.0),
        left(),
        ride(Go::Straight, [0.0, 20.0]),
        ride(Go::Right, [0.0, 10.0]),
        Kind::Helix { left: true, turns: 1.5, rise: 90.0 },
        Kind::Junction { fork: Fork::Right, length: one, switch: false },
        Kind::Junction { fork: Fork::Y, length: one, switch: false },
        Kind::Crossing { length: one, angle: 60.0 },
        Kind::Bridge { length: Len::Units(3.0), height: 30.0 },
        Kind::Station { length: one, sides: Sides::Right, platform: 20.0 },
        Kind::Buffer { length: one },
        Kind::Loop { radius: 60.0, shift: 40.0 },
        Kind::Corkscrew { length: Len::Units(3.0), radius: 20.0, left: true },
        Kind::Turntable { length: Len::Mm(240.0), ways: vec![0.0, 90.0], facing: 0 },
    ];
    let forms = Form::ALL.map(|f| form(f, 260.0, 50.0, false));
    for k in kinds.into_iter().chain(forms) {
        let mut t = Track::new(System::Coaster);
        chain(&mut t, [straight(1.0), k.clone()]);
        t.check().unwrap();
        let solved = t.solve();
        let all = grips(&t, &solved, 2);
        assert!(!all.is_empty(), "{k:?}");
        let trial = Trial::new(&t, &solved, 2).unwrap();
        for g in all {
            assert!(g.at.is_finite() && (g.dir.length() - 1.0).abs() < 0.01 || g.knob == Knob::Radius, "{k:?} {g:?}");
            let more = if g.knob.unit() == "°" { 5.0 } else if g.knob == Knob::Turns { 0.25 } else { 4.0 };
            let next = trial.at(g.knob, g.value + more).unwrap_or_else(|| panic!("{k:?} {g:?} cannot grow"));
            // It moves the way its arrow points.
            let by = next.at - g.at;
            assert!(by.length() > 0.05, "{k:?} {g:?} stays where it is");
            if g.knob != Knob::Turns {
                assert!(by.normalize().dot(g.dir) > 0.3, "{k:?} {g:?} goes to {by}");
            }
            let mut u = t.clone();
            set(&mut u, 2, g.knob, g.value + more).unwrap();
            u.check().unwrap();
            let now = grips(&u, &u.solve(), 2).into_iter().find(|h| h.knob == g.knob).unwrap();
            assert!((now.value - g.value - more).abs() < 1e-6, "{k:?} {g:?} became {}", now.value);
            assert!(now.at.distance(next.at) < 0.01, "{k:?} {g:?}");
        }
    }
}

#[test]
fn new_pieces_survive_a_file() {
    let mut t = Track::new(System::Train);
    chain(&mut t, [form(Form::Fan, 200.0, 50.0, true), ride(Go::Left, [0.0, 5.0]), Kind::Turntable { length: Len::Mm(200.0), ways: vec![0.0], facing: 1 }]);
    t.pieces.push(Piece { id: 9, kind: t.by_hand(&t.pieces[0]).unwrap(), ..t.pieces[0].clone() });
    t.fit_slots();
    let text = serde_json::to_string(&t).unwrap();
    assert_eq!(serde_json::from_str::<Track>(&text).unwrap(), t);
    // Older designs have no connector sizes.
    let mut v = serde_json::to_value(&t.fields).unwrap();
    for k in ["tabLong", "tabWide", "tabNeck", "tabThick", "groove"] {
        assert!(v.as_object_mut().unwrap().remove(k).is_some());
    }
    assert_eq!(serde_json::from_value::<Fields>(v).unwrap(), t.fields);
}

/// What the buttons add, on every system.
#[test]
fn usual_sizes_are_fine() {
    let jobs: Vec<(System, Kind)> = System::ALL.into_iter().flat_map(|s| Track::new(s).usual().into_iter().map(move |k| (s, k))).collect();
    let bad: Vec<String> = jobs
        .into_par_iter()
        .filter_map(|(s, k)| {
            let mut t = quiet(s);
            t.vehicle.on = true;
            chain(&mut t, [straight(1.0), k.clone()]);
            let what = format!("{} {}", s.name(), t.name(&t.pieces[1]));
            let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sound(&mut t, &what).notes));
            match run {
                Ok(notes) if notes.is_empty() => None,
                // Its wide curves do not fit on the bed, and it says so.
                Ok(notes) if s == System::Model && notes.iter().all(|n| n.text.contains("too tight")) => None,
                Ok(notes) => Some(format!("{what}: {:?}", notes.iter().map(|n| &n.text).collect::<Vec<_>>())),
                Err(e) => Some(e.downcast_ref::<String>().cloned().unwrap_or(what)),
            }
        })
        .collect();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn what_is_attached_stays_at_its_end() {
    let mut t = quiet(System::Train);
    chain(&mut t, [Kind::Turntable { length: Len::Mm(220.0), ways: vec![0.0, 60.0, -60.0], facing: 0 }]);
    for e in 1..4 {
        t.add(straight(0.5), Some(Attach { to: End(1, e), mine: 0 }), DVec3::ZERO, 0.0);
    }
    let before = t.solve();
    // The first way out goes away, and with it the numbers of the others change.
    t.reshape(1, |p| Ok(if let Kind::Turntable { ways, .. } = &mut p.kind { ways.remove(0); })).unwrap();
    t.check().unwrap();
    let after = t.solve();
    for (a, b) in before.pieces.iter().zip(&after.pieces) {
        assert!(a.at.distance(b.at) < 1e-6);
    }
    assert!(t.pieces[1].on.is_none() && t.pieces[2].on.is_some() && t.pieces[3].on.is_some());
}
