//! Track: everything is closed, neighbours fit, and nothing is in the way.

#[path = "common/track.rs"]
mod common;
use common::*;
use ekcad_core::geom::Placed;
use ekcad_core::rails::build;
use ekcad_core::track::*;
use glam::DVec3;

#[test]
fn all_systems_make_sound_track() {
    for s in System::ALL {
        let mut t = Track::new(s);
        let (l, w) = (Len::Units(1.0), t.fields.width);
        chain(&mut t, [straight(1.0), left(), Kind::Curve { left: false, rise: 0.0 }, Kind::Station { length: l, sides: Sides::Both, platform: 20.0 }, straight(0.5), Kind::Buffer { length: Len::Units(0.5) }]);
        t.vehicle.on = true;
        t.supports.on = false;
        let _ = w;
        let made = sound(&mut t, s.name());
        assert!(made.built.len() >= 7, "{}", s.name());
    }
}

#[test]
fn all_connectors_fit() {
    for c in [Connector::Peg, Connector::Puzzle, Connector::Clip, Connector::Pin, Connector::None] {
        for s in System::ALL {
            let mut t = Track::new(s);
            t.fields.connector = c;
            t.supports.on = false;
            chain(&mut t, [straight(0.5), left(), straight(0.5)]);
            let what = format!("{} {c:?}", s.name());
            let made = sound(&mut t, &what);
            assert_eq!(made.built.iter().any(|b| b.slot == Slot::Pins), c == Connector::Pin);
            if matches!(c, Connector::None | Connector::Pin) {
                continue;
            }
            // Pulled apart, the tab catches. Lying in its place, it has the play it should.
            let (a, b) = (&made.built[0], &made.built[1]);
            let mut moved = b.same();
            moved.place.pos += DVec3::X * (t.fields.play * 0.75);
            assert!(overlap(a, &moved) < 0.3, "{what}: no play");
            moved.place.pos += DVec3::X * (t.fields.play * 3.5);
            assert!(overlap(a, &moved) > 0.05, "{what}: nothing holds it");
        }
    }
}

#[test]
fn circles_close_and_gaps_are_filled() {
    let mut t = Track::new(System::Train);
    chain(&mut t, (0..8).map(|_| left()));
    let s = t.solve();
    assert!(s.open.is_empty() && s.joints.len() == 8, "{:?}", s.open);
    // Without the last piece, the search finds it.
    let id = t.pieces[7].id;
    t.remove(&[id]);
    let s = t.solve();
    let (a, b) = t.nearest_gap(&s).unwrap();
    assert_eq!(s.open.len(), 2);
    let way = t.close_with(s.port(End(7, 1)).unwrap(), s.port(End(1, 0)).unwrap()).unwrap();
    println!("{:?} {}", way.kinds, way.gap);
    assert!(way.kinds.len() == 1 && way.kinds[0].0 == left() && way.gap < 1e-6);
    // Anything else is closed by a bent piece.
    t.pieces[3].own.insert("angle".into(), 30.0.into());
    let s = t.solve();
    let on = Attach { to: b, mine: 0 };
    t.add(Kind::Link { to: a }, Some(on), DVec3::ZERO, 0.0);
    drop(s);
    let s = t.solve();
    assert!(s.open.is_empty(), "{:?}", s.open);
    sound(&mut t, "closed with a link");
}

#[test]
fn junctions_crossings_and_double_track() {
    for s in [System::Train, System::Road, System::Marble, System::Model, System::WoodenCoaster, System::Coaster] {
        for fork in [Fork::Left, Fork::Right, Fork::Y] {
            let mut t = Track::new(s);
            t.supports.on = false;
            let steers = matches!(s, System::Train | System::Road | System::Marble);
            if s == System::Marble {
                t.fields.angle = 60.0;
            }
            chain(&mut t, [straight(0.5), Kind::Junction { fork, length: Len::Units(1.0), switch: steers }]);
            for k in [1, 2] {
                t.add(straight(0.5), Some(Attach { to: End(2, k), mine: 0 }), DVec3::ZERO, 0.0);
            }
            let made = sound(&mut t, &format!("{} {fork:?}", s.name()));
            assert_eq!(made.built.iter().any(|b| matches!(b.slot, Slot::Switch(_))), steers, "{:?}", made.notes);
        }
        let mut t = Track::new(s);
        t.supports.on = false;
        chain(&mut t, [Kind::Crossing { length: Len::Units(1.0), angle: 90.0 }, straight(0.5)]);
        t.add(straight(0.5), Some(Attach { to: End(1, 3), mine: 0 }), DVec3::ZERO, 0.0);
        sound(&mut t, &format!("{} crossing", s.name()));
        t = Track::new(s);
        t.fields.lanes = 2;
        t.supports.on = false;
        chain(&mut t, [straight(0.5), left(), straight(0.5)]);
        sound(&mut t, &format!("{} double", s.name()));
        t.fields.auto_bank = false;
        // The outer lane is longer by the angle times the distance.
        let r = &t.solve().pieces[1].routes[0];
        let long = |k: f64| r.spots.windows(2).map(|w| w[0].at(k, 0.0).distance(w[1].at(k, 0.0))).sum::<f64>();
        let d = t.fields.spacing;
        assert!((long(-d / 2.0) - long(d / 2.0) - d * t.fields.angle.to_radians()).abs() < 0.1);
    }
}

#[test]
fn a_merge_joins_two_ways() {
    let mut t = Track::new(System::Train);
    chain(&mut t, [straight(1.0)]);
    // Entered from behind, through one of its ways out.
    t.add(Kind::Junction { fork: Fork::Left, length: Len::Units(1.0), switch: true }, Some(Attach { to: End(1, 1), mine: 1 }), DVec3::ZERO, 0.0);
    t.add(straight(1.0), Some(Attach { to: End(2, 0), mine: 0 }), DVec3::ZERO, 0.0);
    let s = t.solve();
    assert_eq!(s.pieces[0].ends[1] == Gender::Tab, s.pieces[1].ends[1] == Gender::Socket);
    sound(&mut t, "merge");
}

/// A small closed coaster on supports.
fn coaster() -> Track {
    let mut t = Track::new(System::Coaster);
    let p = |x: f64, y: f64, z: f64| Point { at: DVec3::new(x, y, z), tilt: None };
    let points = vec![p(0.0, 0.0, 20.0), p(150.0, 0.0, 90.0), p(270.0, 110.0, 110.0), p(150.0, 230.0, 60.0), p(0.0, 230.0, 30.0), p(-110.0, 115.0, 20.0)];
    t.add(Kind::Path { points, closed: true }, None, DVec3::ZERO, 0.0);
    t
}

#[test]
fn a_closed_coaster_stands() {
    let mut t = coaster();
    t.vehicle.on = true;
    let made = sound(&mut t, "coaster");
    let posts = made.built.iter().filter(|b| matches!(b.slot, Slot::Support(..))).count();
    let parts: Vec<_> = made.built.iter().filter(|b| matches!(b.slot, Slot::Piece(..))).collect();
    assert!(posts >= 8 && parts.len() >= 4, "{posts} supports, {} parts", parts.len());
    assert!(made.notes.is_empty(), "{:?}", made.notes);
    // Every part fits on the bed, the way it is laid out.
    for r in &made.rows {
        assert!(r.size.iter().all(|s| *s <= t.bed), "{r:?}");
    }
    // It leans into its curves, smoothly.
    let s = t.solve();
    let q = &s.pieces[0].routes[0].spots;
    let most = q.iter().map(|q| q.left().z.abs()).fold(0.0, f64::max);
    assert!(most > 0.35, "{most}");
    for w in q.windows(2).chain([[q[q.len() - 1], q[0]]].iter().map(|w| &w[..])) {
        assert!(w[0].t.angle_between(w[1].t) < 0.12 && w[0].u.angle_between(w[1].u) < 0.15, "a kink");
    }
}

#[test]
fn loops_corkscrews_and_helixes_are_smooth() {
    for (kind, turns) in [
        (Kind::Loop { radius: 45.0, shift: 34.0 }, true),
        (Kind::Corkscrew { length: Len::Units(2.0), radius: 25.0, left: true }, true),
        (Kind::Helix { left: true, turns: 1.5, rise: 60.0 }, false),
    ] {
        let mut t = Track::new(System::Coaster);
        chain(&mut t, [straight(0.5), kind.clone(), straight(0.5)]);
        t.pieces[0].at.z = 20.0;
        let s = t.solve();
        let all: Vec<Spot> = s.pieces.iter().flat_map(|p| p.routes[0].spots.clone()).collect();
        for w in all.windows(2) {
            assert!(w[0].t.angle_between(w[1].t) < 0.14, "{kind:?}: a kink of {}", w[0].t.angle_between(w[1].t));
            assert!(w[0].u.angle_between(w[1].u) < 0.14, "{kind:?}: a twist of {}", w[0].u.angle_between(w[1].u));
        }
        assert_eq!(all.iter().any(|q| q.u.z < -0.9), turns);
        assert!(s.pieces[2].routes[0].spots[0].u.z > 0.99);
        sound(&mut t, &format!("{kind:?}"));
    }
}

#[test]
fn supports_leave_the_lower_track_free() {
    let mut t = Track::new(System::Train);
    // A bridge right over another track.
    chain(&mut t, [Kind::Bridge { length: Len::Units(4.0), height: 70.0 }]);
    let low = t.add(straight(2.0), None, DVec3::new(400.0, -200.0, 0.0), 90.0);
    t.supports.every = 100.0;
    let made = sound(&mut t, "bridge");
    assert!(made.built.iter().any(|b| matches!(b.slot, Slot::Support(1, _))));
    assert!(!made.built.iter().any(|b| matches!(b.slot, Slot::Support(i, _) if i == low)));
    // Tracks on the same level are reported.
    t.pieces[0].kind = straight(4.0);
    assert!(t.advice(&t.solve()).iter().any(|n| n.text.contains("runs into")));
}

#[test]
fn a_ground_plate_holds_the_supports() {
    let mut t = coaster();
    t.supports.plate = 3.0;
    let made = sound(&mut t, "plate");
    assert!(made.built.iter().filter(|b| matches!(b.slot, Slot::Plate(_))).count() >= 2);
}

#[test]
fn short_pieces_and_tight_curves_are_noticed() {
    let mut t = Track::new(System::Train);
    chain(&mut t, [straight(0.125), straight(0.125)]);
    t.fields.connector = Connector::Peg;
    t.unit = 100.0;
    let says = |t: &Track, what: &str| t.advice(&t.solve()).iter().any(|n| n.text.contains(what));
    assert!(says(&t, "connectors need"));
    let mut t = Track::new(System::Model);
    chain(&mut t, [left()]);
    assert!(!says(&t, "too tight"), "{:?}", t.advice(&t.solve()));
    t.fields.radius = 60.0;
    assert!(says(&t, "too tight"));
}

#[test]
fn equal_pieces_are_one_shape() {
    let mut t = Track::new(System::Train);
    chain(&mut t, (0..8).map(|_| left()));
    let made = make(&mut t);
    assert_eq!(made.rows.len(), 1, "{:?}", made.rows);
    assert_eq!(made.rows[0].count, 8);
    // Laid out, they lie on the bed and apart from each other.
    t.flat = true;
    let places = made.places(&t);
    let boxes: Vec<_> = made.built.iter().zip(places).map(|(b, place)| ekcad_core::eval::world_bounds(&Placed { part: b.part.clone(), place })).collect();
    for (i, a) in boxes.iter().enumerate() {
        assert!(a.min.z.abs() < 1e-3);
        assert!(boxes[i + 1..].iter().all(|b| a.min.cmpgt(b.max).any() || b.min.cmpgt(a.max).any()));
    }
}

#[test]
fn switches_guide_both_ways() {
    for s in [System::Train, System::Road] {
        let mut t = Track::new(s);
        t.supports.on = false;
        chain(&mut t, [Kind::Junction { fork: Fork::Left, length: Len::Units(1.0), switch: true }]);
        let made = make(&mut t);
        let blade = made.built.iter().find(|b| matches!(b.slot, Slot::Switch(_))).unwrap();
        let track = &made.built[0];
        // It turns freely between its two stops.
        let range = ekcad_core::rails::swing(&t, 1)[0];
        for k in 0..=6 {
            let mut b = blade.same();
            let more = ekcad_core::track::between(range[0].to_degrees(), range[1].to_degrees()).to_radians() * k as f64 / 6.0;
            b.place.rot = glam::DQuat::from_rotation_z(more) * b.place.rot;
            assert!(overlap(track, &b) < 0.05, "{} at {k}: {}", s.name(), overlap(track, &b));
        }
    }
}

/// Writes files to look at in a slicer: EKCAD_PRINTS=folder.
#[test]
fn print_files() {
    let Ok(folder) = std::env::var("EKCAD_PRINTS") else { return };
    let mut train = Track::new(System::Train);
    chain(&mut train, [straight(0.5), left(), Kind::Junction { fork: Fork::Left, length: Len::Units(1.0), switch: true }]);
    train.vehicle.on = true;
    let mut ride = coaster();
    ride.vehicle.on = true;
    let mut yard = Track::new(System::Train);
    let on = yard.add(yard.usual().pop().unwrap(), None, DVec3::ZERO, 0.0);
    let fan = yard.usual().into_iter().find(|k| matches!(k, Kind::Form { form: ekcad_core::ways::Form::Fan, .. })).unwrap();
    yard.add(fan, Some(Attach { to: End(on, 1), mine: 0 }), DVec3::ZERO, 0.0);
    let three = yard.usual().into_iter().next().unwrap();
    yard.add(three, None, DVec3::new(0.0, 400.0, 0.0), 0.0);
    let mut lanes = Track::new(System::Train);
    lanes.fields.lanes = 2;
    chain(&mut lanes, [straight(1.0), left()]);
    for (name, mut t) in [("train", train), ("coaster", ride), ("yard", yard), ("lanes", lanes)] {
        let made = make(&mut t);
        for r in &made.rows {
            println!("{name}: {} x {} {:?}", r.count, r.name, r.size);
        }
        t.flat = true;
        for (i, (b, p)) in made.built.iter().zip(made.places(&t)).enumerate() {
            let m = ekcad_core::geom::world_trimesh(&Placed { part: b.part.clone(), place: p }).unwrap();
            let mut out = vec![0u8; 80];
            out.extend((m.tris.len() as u32).to_le_bytes());
            for t in &m.tris {
                out.extend([0u8; 12]);
                t.iter().for_each(|v| m.positions[*v as usize].to_array().iter().for_each(|c| out.extend(c.to_le_bytes())));
                out.extend([0u8; 2]);
            }
            std::fs::write(format!("{folder}/{name}-{i:02}-{}.stl", t.slot_name(b.slot).replace([' ', '/', ','], "_")), out).unwrap();
        }
    }
}

#[test]
fn odd_sizes_stay_sound() {
    // Many sizes, scaled from small models to large toys, with leaning curves and slopes.
    let mut jobs = Vec::new();
    for s in System::ALL {
        for k in [0.6, 1.0, 1.7] {
            for c in [Connector::Peg, Connector::Clip, Connector::Pin] {
                jobs.push((s, k, c));
            }
        }
    }
    let bad: Vec<String> = jobs
        .into_iter()
        .filter_map(|(s, k, c)| {
            let mut t = Track::new(s);
            let f = &mut t.fields;
            for v in [&mut f.gauge, &mut f.width, &mut f.height, &mut f.rail, &mut f.spacing, &mut f.radius, &mut f.ties] {
                *v *= k;
            }
            f.width = f.width.max(f.gauge + 2.0);
            f.connector = c;
            t.unit *= k;
            chain(&mut t, [straight(0.5), left(), Kind::Straight { length: Len::Units(2.0), rise: 60.0 }, left(), Kind::Path { points: [[0.0, 0.0, 0.0], [120.0, 10.0, 20.0], [220.0, 90.0, 0.0]].map(|p| Point { at: DVec3::from(p) * k, tilt: None }).into(), closed: false }]);
            // The second curve leans more than usual.
            t.pieces[3].own.insert("tilt".into(), serde_json::json!([null, 15.0]));
            t.pieces[0].at.z = 12.0;
            t.fit_slots();
            let what = format!("{} x{k} {c:?}", s.name());
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sound(&mut t, &what))).err().map(|e| e.downcast_ref::<String>().cloned().unwrap_or(what))
        })
        .collect();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn a_steep_hill_stands_on_single_columns() {
    let mut t = coaster();
    if let Kind::Path { points, .. } = &mut t.pieces[0].kind {
        points[1].at = DVec3::new(191.0, -39.0, 128.0);
    }
    assert!(t.posts(&t.solve()).0.iter().all(|p| p.apart == 0.0));
    sound(&mut t, "steep");
    // So does a slope made of pieces, while a helix still needs two legs.
    let mut t = Track::new(System::Coaster);
    chain(&mut t, [Kind::Straight { length: Len::Units(1.0), rise: 90.0 }, Kind::Straight { length: Len::Units(1.0), rise: 90.0 }]);
    let (posts, notes) = t.posts(&t.solve());
    assert!(posts.len() >= 3 && notes.is_empty() && posts.iter().all(|p| p.apart == 0.0));
    let mut t = Track::new(System::Coaster);
    chain(&mut t, [Kind::Helix { left: true, turns: 2.0, rise: 140.0 }]);
    assert!(t.posts(&t.solve()).0.iter().any(|p| p.apart > 0.0));
    sound(&mut t, "helix");
}

/// Moves the car along every way through every piece, and measures what it touches.
#[test]
fn cars_run_everywhere() {
    let mut bad = Vec::new();
    for s in System::ALL {
        let mut t = Track::new(s);
        t.vehicle.on = true;
        let straight_on = Kind::Junction { fork: Fork::Right, length: Len::Units(1.0), switch: false };
        chain(&mut t, [straight(0.5), left(), straight_on, straight(1.0), Kind::Station { length: Len::Units(1.0), sides: Sides::Both, platform: 25.0 }, Kind::Crossing { length: Len::Units(1.0), angle: 90.0 }, Kind::Straight { length: Len::Units(3.0), rise: 40.0 }]);
        let hits = drive(&mut t);
        let worst = hits.iter().fold((0, 0.0), |w: (u32, f64), h| if h.1 > w.1 { *h } else { w });
        if worst.1 > 0.5 {
            bad.push(format!("{}: {:.1} mm³ in piece {} ({:?})", s.name(), worst.1, worst.0, t.piece(worst.0).map(|p| t.name(p))));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn own_sections_and_connectors() {
    use glam::DVec2;
    let loops = |l: &[[f64; 2]]| Some(vec![l.iter().map(|p| DVec2::from(*p)).collect::<Vec<_>>()]);
    let mut t = Track::new(System::Train);
    t.fields.section = Section::Own;
    t.fields.connector = Connector::Own;
    (t.profile, t.tab) = (Some(1), Some(2));
    t.supports.on = false;
    chain(&mut t, [straight(0.5), left(), straight(0.5)]);
    t.fit_slots();
    let profile = loops(&[[-20.0, 0.0], [20.0, 0.0], [20.0, 12.0], [14.0, 12.0], [10.0, 8.0], [-10.0, 8.0], [-14.0, 12.0], [-20.0, 12.0]]);
    // An arrow head that points outwards.
    let tab = loops(&[[-0.5, -3.0], [6.0, -3.0], [6.0, -6.0], [13.0, 0.0], [6.0, 6.0], [6.0, 3.0], [-0.5, 3.0]]);
    assert!(build(&t, None, tab.clone()).is_err() && build(&t, profile.clone(), None).is_err());
    let made = build(&t, profile, tab).unwrap();
    for b in &made.built {
        assert!(b.part.trimesh().unwrap().is_watertight() && b.part.volume() > 1000.0);
    }
    assert!(overlap(&made.built[0], &made.built[1]) < 0.5);
    let mut b = made.built[1].same();
    b.place.pos.x += 2.0;
    assert!(overlap(&made.built[0], &b) > 1.0, "the arrow does not hold");
}

#[test]
fn quick_leans_are_noticed() {
    let mut t = Track::new(System::Coaster);
    chain(&mut t, [straight(0.5), left(), left(), straight(0.5)]);
    let says = |t: &Track| t.advice(&t.solve()).iter().any(|n| n.text.contains("leans over"));
    assert!(!says(&t), "{:?}", t.advice(&t.solve()));
    t.pieces[1].own.insert("tilt".into(), serde_json::json!([null, 80.0]));
    t.pieces[2].own.insert("tilt".into(), serde_json::json!([-80.0, null]));
    assert!(says(&t));
}

#[test]
fn platforms_in_the_way_are_noticed() {
    for s in System::ALL {
        let says = |between: Option<Kind>, sides: Sides| {
            let mut t = Track::new(s);
            let mut all = vec![straight(0.5), Kind::Junction { fork: Fork::Right, length: Len::Units(1.0), switch: false }];
            all.extend(between);
            all.push(Kind::Station { length: Len::Units(1.0), sides, platform: 25.0 });
            all.push(left());
            for k in all {
                chain(&mut t, [k]);
            }
            t.advice(&t.solve()).iter().any(|n| n.text.contains("platform"))
        };
        // With these sizes, only the branch of the model train reaches that far.
        assert_eq!(says(None, Sides::Both), s == System::Model, "{}", s.name());
        assert!(!says(None, Sides::Left), "{}", s.name());
        assert!(!says(Some(straight(2.0)), Sides::Both), "{}", s.name());
    }
}
