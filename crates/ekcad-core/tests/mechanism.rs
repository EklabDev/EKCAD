use ekcad_core::mechanism::*;
use ekcad_core::motion::*;
use glam::DVec2;
use std::time::Instant;

fn never() -> bool {
    false
}

fn templates() -> Vec<(&'static str, Template)> {
    vec![
        ("four-bar", Template::FourBar),
        ("slider-crank", Template::SliderCrank),
        ("scissor", Template::Scissor),
        ("parallel", Template::Parallel),
        ("Jansen", Template::Jansen),
        ("Klann", Template::Klann),
        ("geared leg", Template::GearedLeg),
        ("rack", Template::RackPinion),
        ("planetary", Template::Planetary { sun: 12, planet: 18, count: 3 }),
    ]
}

fn at(m: &Mechanism, p: &Pose, name: &str) -> DVec2 {
    p.joints[m.joints.iter().position(|j| j.name == name).unwrap()]
}

/// Every template runs all the way round, keeps its lengths and touches nothing.
#[test]
fn templates_run_freely() {
    for (name, t) in templates() {
        let start = Instant::now();
        let m = t.build().unwrap();
        let built = start.elapsed();
        let start = Instant::now();
        let r = run_all(&m, &never);
        eprintln!("{name}: built in {built:?}, ran in {:?}, {} poses, {:.3} s, {} planes", start.elapsed(), r.poses.len(), r.end(), m.planes.len());
        assert_eq!(r.blocked, None, "{name}");
        assert!(r.repeats, "{name} does not repeat");
        assert_eq!(r.loose, Vec::<u32>::new(), "{name}");
        assert_eq!(r.apart, vec![], "{name}");
        assert_eq!(r.hits, vec![], "{name}");
        for l in &m.links {
            for pair in l.joints.windows(2) {
                let [a, b] = [pair[0], pair[1]].map(|id| m.joints.iter().position(|j| j.id == id).unwrap());
                let want = m.joints[a].at.distance(m.joints[b].at);
                for p in &r.poses {
                    assert!((p.joints[a].distance(p.joints[b]) - want).abs() < 1e-4, "{name}: {} changed", l.name);
                }
            }
        }
        for t in &m.meshes {
            assert!(m.misfit(m.gear(t.0).unwrap(), m.gear(t.1).unwrap()).abs() < 1e-6, "{name}: teeth clash");
        }
    }
}

/// The foot of both legs stays level while it is on the ground.
#[test]
fn feet_walk_flat() {
    for (t, foot, stride) in [(Template::Jansen, "H", 60.0), (Template::Klann, "H", 45.0)] {
        let m = t.build().unwrap();
        let r = run(&m, &never);
        let path = r.path(m.joints.iter().position(|j| j.trace).unwrap());
        assert!(m.joints.iter().find(|j| j.trace).unwrap().name == foot);
        let low = path.iter().map(|p| p.y).fold(f64::MAX, f64::min);
        let high = path.iter().map(|p| p.y).fold(f64::MIN, f64::max);
        let ground: Vec<f64> = path.iter().filter(|p| p.y < low + (high - low) * 0.12).map(|p| p.x).collect();
        let long = ground.iter().copied().fold(f64::MIN, f64::max) - ground.iter().copied().fold(f64::MAX, f64::min);
        eprintln!("{foot}: ground {long:.1}, lift {:.1}", high - low);
        assert!(long > stride * 0.75, "stride {long}");
        assert!(high - low > 10.0);
    }
}

#[test]
fn a_slider_crank_matches_the_formula() {
    let m = Template::SliderCrank.build().unwrap();
    let r = run(&m, &never);
    for (t, p) in r.times.iter().zip(&r.poses) {
        let a = t * 10.0 / 60.0 * std::f64::consts::TAU;
        let x = -30.0 + 15.0 * a.cos() + (50.0f64.powi(2) - (15.0 * a.sin()).powi(2)).sqrt();
        assert!(at(&m, p, "C").distance(DVec2::new(x, 0.0)) < 1e-4);
    }
    assert!((r.end() - 6.0).abs() < 1e-6);
}

#[test]
fn gears_turn_by_their_teeth() {
    // Two pairs with a shared shaft: 12 to 36, then 10 to 40.
    let mut m = Mechanism::default();
    m.add_train(DVec2::ZERO, &[[12, 36], [10, 40]]);
    let r = run_all(&m, &never);
    let rpm: Vec<f64> = m.gears.iter().map(|g| r.rpm[m.links.iter().position(|l| l.id == g.link).unwrap()]).collect();
    for (have, want) in rpm.iter().zip([10.0, -10.0 / 3.0, -10.0 / 3.0, 10.0 / 12.0]) {
        assert!((have - want).abs() < 1e-6, "{rpm:?}");
    }
    assert_eq!(r.hits, vec![]);
    // Wheels go on turning after the end.
    let one = r.pose(r.end() * 0.5).angles[0];
    assert!((r.pose(r.end() * 2.5).angles[0] - one - 4.0 * std::f64::consts::PI * (r.end() / 6.0)).abs() < 1e-6);

    // Sun 12, planets 18, ring 48 held: the carrier turns 1 + 48/12 = 5 times slower.
    let m = Template::Planetary { sun: 12, planet: 18, count: 3 }.build().unwrap();
    let r = run(&m, &never);
    let carrier = m.links.iter().position(|l| l.name == "Carrier").unwrap();
    assert!((r.rpm[carrier] - 2.0).abs() < 1e-6, "{:?}", r.rpm);
    // Impossible ones say why.
    for (sun, planet, count) in [(13, 18, 3), (12, 40, 6), (2, 10, 3)] {
        assert!(Template::Planetary { sun, planet, count }.build().is_err());
    }

    // A rack moves as far as the wheel rolls.
    let m = Template::RackPinion.build().unwrap();
    let r = run(&m, &never);
    let rack = m.links.iter().find(|l| l.name.starts_with("Rack")).unwrap().joints[0];
    let j = m.joints.iter().position(|j| j.id == rack).unwrap();
    for p in &r.poses {
        let moved = p.joints[j].x - r.poses[0].joints[j].x;
        assert!((moved - p.angles[0] * 16.0).abs() < 1e-4, "{moved} {}", p.angles[0]);
    }
}

#[test]
fn it_says_what_blocks() {
    // A four-bar whose crank is too long to go round.
    let mut m = Mechanism::default();
    let p = DVec2::new;
    let (a, b) = (m.add_joint(p(0.0, 0.0), true), m.add_joint(p(50.0, 0.0), true));
    let (c, d) = (m.add_joint(p(0.0, 40.0), false), m.add_joint(p(40.0, 40.0), false));
    let crank = m.add_bar(vec![a, c]).unwrap();
    m.add_bar(vec![c, d]).unwrap();
    m.add_bar(vec![b, d]).unwrap();
    m.add_drive(DriveOn::Turn(crank)).unwrap();
    let r = run(&m, &never);
    let why = r.blocked.clone().unwrap();
    eprintln!("{why:?}");
    // The bars from C to B are straight there: 40 + the length of B to D.
    let last = r.poses.last().unwrap();
    let reach = 40.0 + p(50.0, 0.0).distance(p(40.0, 40.0));
    assert!((at(&m, last, "C").distance(p(50.0, 0.0)) - reach).abs() < 0.05);
    assert!(why.joints.contains(&d) || why.joints.contains(&c), "{why:?}");
    // It runs back and forth.
    assert!((r.fold(r.end() * 1.25) - r.end() * 0.75).abs() < 1e-9);

    // Three gears in a ring hold each other.
    let mut m = Mechanism::default();
    let s = 40.0;
    let spots = [p(0.0, 0.0), p(s, 0.0), p(s / 2.0, s * 0.75f64.sqrt())];
    let g = spots.map(|at| {
        let j = m.add_joint(at, true);
        m.add_gear(j, 20, GearKind::Wheel, None)
    });
    m.mesh(g[0], g[1]);
    m.mesh(g[1], g[2]);
    m.mesh(g[0], g[2]);
    m.add_drive(DriveOn::Turn(m.gear(g[0]).unwrap().link)).unwrap();
    let why = run(&m, &never).blocked.unwrap();
    assert!(why.message.contains("teeth"), "{why:?}");
    assert!(why.at < 0.01);

    // Without a motor on it, a bar is loose.
    let mut m = Mechanism::default();
    let (a, b) = (m.add_joint(p(0.0, 0.0), true), m.add_joint(p(30.0, 0.0), false));
    let bar = m.add_bar(vec![a, b]).unwrap();
    assert_eq!(run(&m, &never).loose, vec![b, bar]);
}

#[test]
fn gears_snap_together() {
    let mut m = Mechanism::default();
    let (a, b) = (m.add_joint(DVec2::ZERO, true), m.add_joint(DVec2::new(80.0, 10.0), true));
    let (g, h) = (m.add_gear(a, 20, GearKind::Wheel, None), m.add_gear(b, 13, GearKind::Wheel, None));
    m.place(&[(b, DVec2::new(30.0, 16.0))], 0.5);
    assert!(!m.meshed(g, h));
    m.place(&[(b, DVec2::new(30.0, 16.0))], 3.0);
    assert!(m.meshed(g, h));
    let spot = m.joint(b).unwrap().at;
    assert!((spot.length() - 33.0).abs() < 1e-9);
    assert!((spot.to_angle() - DVec2::new(30.0, 16.0).to_angle()).abs() < 1e-9);
    assert!(m.misfit(m.gear(g).unwrap(), m.gear(h).unwrap()).abs() < 1e-9);
    // More teeth push the other gear away.
    m.gears[0].teeth = 30;
    m.settle(Some(g));
    let far = m.joint(a).unwrap().at.distance(m.joint(b).unwrap().at);
    assert!((far - 43.0).abs() < 1e-9);
    // Between two gears it touches both.
    let c = m.add_joint(DVec2::new(0.0, 90.0), true);
    let k = m.add_gear(c, 10, GearKind::Wheel, None);
    let (p, q) = (m.joint(a).unwrap().at, m.joint(b).unwrap().at);
    let mid = p + (q - p).normalize() * 36.0 + (q - p).perp().normalize() * 22.0;
    m.place(&[(c, mid)], 6.0);
    assert!(m.meshed(k, g) && m.meshed(k, h));
    let spot = m.joint(c).unwrap().at;
    assert!((spot.distance(m.joint(a).unwrap().at) - 40.0).abs() < 1e-3);
    assert!((spot.distance(m.joint(b).unwrap().at) - 23.0).abs() < 1e-3);
    // Pulled away it lets go.
    m.place(&[(b, DVec2::new(100.0, 0.0))], 2.0);
    assert!(!m.meshed(g, h));
}

#[test]
fn pulling_keeps_lengths() {
    let m = Template::GearedLeg.build().unwrap();
    let start = Pose { joints: m.joints.iter().map(|j| j.at).collect(), angles: vec![0.0; m.links.len()] };
    // Turn the small gear by hand: the whole train follows.
    let small = m.gears.iter().find(|g| g.teeth == 12).unwrap();
    let c = m.joint(m.center(small).unwrap()).unwrap().at;
    let mut p = start.clone();
    for i in 1..=18 {
        let to = c + DVec2::from_angle(i as f64 * 0.1) * 9.0;
        p = pull(&m, &p, Grip::Link(small.link, c + DVec2::X * 9.0), to);
    }
    let turn = |id: u32| p.angles[m.links.iter().position(|l| l.id == id).unwrap()];
    let big = m.gears.iter().find(|g| g.teeth == 32).unwrap();
    assert!((turn(small.link) - 1.8).abs() < 0.01, "{}", turn(small.link));
    assert!((turn(big.link) + 1.8 * 12.0 / 32.0).abs() < 0.01);
    // It becomes the new start, with the same lengths and teeth that fit.
    let mut new = m.clone();
    adopt(&mut new, &p);
    for l in &m.links {
        for w in l.joints.windows(2) {
            let long = |m: &Mechanism| m.joint(w[0]).unwrap().at.distance(m.joint(w[1]).unwrap().at);
            assert!((long(&m) - long(&new)).abs() < 1e-4);
        }
    }
    for (a, b) in m.gears.iter().zip(&new.gears) {
        assert!((b.angle - a.angle - turn(a.link)).abs() < 1e-4, "it was turned again");
    }
}

#[test]
fn touching_parts_are_found() {
    let mut m = Template::GearedLeg.build().unwrap();
    assert_eq!(run_all(&m, &never).hits.len(), 0);
    // All bars on one plane cannot work.
    let first = m.planes[0].id;
    m.links.iter_mut().for_each(|l| l.plane = first);
    let r = run_all(&m, &never);
    assert!(!r.hits.is_empty());
    // One that touches only for a part of the way.
    assert!(r.hits.iter().any(|h| h.times[0][0] > 0.0 || h.times[0][1] < r.end() - 1e-6));
    let h = &r.hits[0];
    assert!(r.touching(h.times[0][0]).contains(&h.a));
    assert_eq!(arrange(&mut m), 0);
    assert_eq!(run_all(&m, &never).hits.len(), 0);
}

#[test]
fn ratios_are_found() {
    let r = ratios(3.0, 10, 60, 1);
    assert_eq!(r[0], Ratio { stages: vec![[10, 30]], ratio: 3.0 });
    let r = ratios(30.0, 10, 60, 2);
    assert!((r[0].ratio - 30.0).abs() < 1e-9 && r[0].stages.len() == 2);
    let start = Instant::now();
    assert!((ratios(std::f64::consts::PI, 8, 100, 2)[0].ratio - std::f64::consts::PI).abs() < 1e-5);
    eprintln!("ratios in {:?}", start.elapsed());
}

#[test]
fn editing_keeps_it_whole() {
    let mut m = Template::GearedLeg.build().unwrap();
    // Everything that is removed leaves nothing pointing at it.
    let foot = m.joints.iter().find(|j| j.trace).unwrap().id;
    m.remove(&[foot], &[], &[]);
    let small = m.gears.iter().find(|g| g.teeth == 12).unwrap().id;
    m.remove(&[], &[], &[small]);
    assert!(m.meshes.is_empty() && m.drives.is_empty());
    run_all(&m, &never);
    for i in 0..m.joints.len() {
        let mut one = m.clone();
        one.remove(&[m.joints[i].id], &[], &[]);
        run_all(&one, &never);
        one.looks();
    }
    // Two of them side by side.
    let leg = Template::GearedLeg.build().unwrap();
    let mut two = leg.clone();
    two.insert(&leg, DVec2::new(200.0, 0.0));
    assert_eq!(two.links.len(), 2 * leg.links.len());
    assert_eq!(two.planes.len(), leg.planes.len());
    let r = run_all(&two, &never);
    assert!(r.blocked.is_none() && r.repeats && r.hits.is_empty(), "{:?} {} {}", r.blocked, r.repeats, r.hits.len());

    // A bar fastened to a wheel turns with it, and a crank joined to another pivot.
    let mut m = Mechanism::default();
    let a = m.add_joint(DVec2::ZERO, true);
    let g = m.add_gear(a, 20, GearKind::Wheel, None);
    let b = m.add_joint(DVec2::new(40.0, 0.0), false);
    let bar = m.add_bar(vec![a, b]).unwrap();
    let link = m.gear(g).unwrap().link;
    m.fasten(bar, link).unwrap();
    assert_eq!(m.links.len(), 1);
    assert_eq!(m.links[0].id, link);
    let c = m.add_joint(DVec2::new(80.0, 0.0), false);
    let d = m.add_joint(DVec2::new(41.0, 0.0), false);
    m.add_bar(vec![c, d]).unwrap();
    m.weld(d, b).unwrap();
    assert_eq!(m.joints.len(), 3);
    m.set_length(m.links[1].id, 25.0);
    assert!((m.joint(b).unwrap().at.distance(m.joint(c).unwrap().at) - 25.0).abs() < 1e-9);
}

#[test]
fn parts_have_a_body() {
    for (name, t) in templates() {
        let m = t.build().unwrap();
        let looks = m.looks();
        assert!(looks.len() >= m.links.len(), "{name}");
        for l in &looks {
            assert!(l.high > l.low && !l.indices.is_empty(), "{name}");
            // The volume from its triangles is that of its outline.
            let v: f64 = l.indices.chunks(3).map(|t| {
                let [a, b, c] = [t[0], t[1], t[2]].map(|i| l.vertices[i as usize].position.as_dvec3());
                a.dot(b.cross(c)) / 6.0
            }).sum();
            let flat: f64 = l.loops.iter().map(|l| ekcad_core::planar::area(l)).sum();
            assert!((v - flat * (l.high - l.low)).abs() < 0.01 * v.abs() + 0.01, "{name}: {v} {flat}");
        }
    }
}

/// A mechanism is a step like any other: it makes a body, and survives a file.
#[test]
fn it_is_a_step_of_the_design() {
    use ekcad_core::design::*;
    use ekcad_core::eval::Evaluator;
    let mut d = Design::default();
    let mechanism = Template::GearedLeg.build().unwrap();
    d.add(Op::Mechanism { mechanism: mechanism.clone() }, vec![Out::default()]);
    d.fit_copies();
    let start = Instant::now();
    let mut e = Evaluator::default();
    let out = e.run(&d);
    eprintln!("body in {:?}", start.elapsed());
    assert!(out.problems.is_empty(), "{:?}", out.problems);
    assert_eq!(out.bodies.len(), mechanism.pieces().len());
    let low = |out: &ekcad_core::eval::Evaluated| out.bodies.iter().map(|b| ekcad_core::eval::world_bounds(&b.placed()).min.z).collect::<Vec<_>>();
    assert!(low(&out).into_iter().fold(f32::MAX, f32::min).abs() < 1e-4, "stands on the bed");
    assert!(out.bodies.iter().all(|b| b.part.trimesh().unwrap().is_watertight()));
    if let Op::Mechanism { mechanism } = &mut d.steps[0].op {
        mechanism.flat = true;
    }
    assert!(low(&e.run(&d)).into_iter().all(|z| z.abs() < 1e-4), "every piece lies on the bed");
    let path = std::env::temp_dir().join(format!("ekcad-mech-{}.ekcad", std::process::id()));
    ekcad_core::file::save(&path, &d, &Default::default()).unwrap();
    let (back, _) = ekcad_core::file::load(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert!(matches!(&back.steps[0].op, Op::Mechanism { mechanism: m } if m.joints.len() == mechanism.joints.len()));
}

#[test]
fn parts_are_copied_with_all_that_sits_on_them() {
    use ekcad_core::mechanism::{DriveOn, GearKind, Mechanism};
    let mut m = Mechanism::default();
    let [a, b, c] = [[0.0, 0.0], [40.0, 0.0], [40.0, 30.0]].map(|p| m.add_joint(glam::DVec2::from(p), p == [0.0, 0.0]));
    let bar = m.add_bar(vec![a, b]).unwrap();
    m.add_bar(vec![b, c]).unwrap();
    let gear = m.add_gear(a, 20, GearKind::Wheel, None);
    m.add_drive(DriveOn::Turn(bar)).unwrap();
    let before = m.clone();
    let new = m.duplicate(&[], &[bar], &[], glam::DVec2::new(10.0, -10.0));
    // The bar with its two pivots and its motor, but not the other bar or the gear.
    assert_eq!((new.len(), m.joints.len(), m.links.len(), m.gears.len(), m.drives.len()), (2, 5, 4, 1, 2));
    let made = m.links.last().unwrap();
    assert!(made.joints.iter().all(|j| new.contains(j)) && made.plane == before.link(bar).unwrap().plane);
    assert_eq!(m.joint(new[0]).unwrap().at, glam::DVec2::new(10.0, -10.0));
    let names: std::collections::HashSet<_> = m.joints.iter().map(|j| &j.name).collect();
    assert_eq!(names.len(), 5, "each pivot has its own name");
    // A gear brings its pivot.
    let new = m.duplicate(&[], &[], &[gear], glam::DVec2::ZERO);
    assert_eq!((new.len(), m.gears.len()), (1, 2));
    assert!(m.duplicate(&[], &[], &[], glam::DVec2::ZERO).is_empty());
}
