//! The printable pieces of a mechanism, checked as real solids.
use ekcad_core::mechanism::*;
use ekcad_core::motion::*;
use ekcad_core::parts::{self, Parts};
use glam::DVec2;
use manifold3d::{Manifold, MeshGL};
use rayon::prelude::*;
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

fn solids(p: &Parts) -> Vec<Manifold> {
    let one = |b: &parts::Built| {
        let v: Vec<f32> = b.mesh.positions.iter().flat_map(|p| p.to_array()).collect();
        Manifold::from_meshgl(&MeshGL::new(&v, 3, b.mesh.tris.as_flattened()).unwrap().merge(0.0)).unwrap()
    };
    p.built.iter().map(one).collect()
}

/// Where a piece is at one moment: turned by so many degrees, then moved.
fn place(m: &Mechanism, piece: Piece, p: &Pose) -> (f64, DVec2) {
    let joint = |id: u32| p.joints[m.joints.iter().position(|j| j.id == id).unwrap()];
    match piece {
        Piece::Base => (0.0, DVec2::ZERO),
        Piece::Link(id) => {
            let i = m.links.iter().position(|l| l.id == id).unwrap();
            (p.angles[i].to_degrees(), joint(m.links[i].joints[0]))
        }
        Piece::Pin(j) | Piece::Cap(j) | Piece::Spacer(j, _) => (0.0, joint(j)),
    }
}

/// The largest overlap of any two pieces, in cubic millimetres.
fn clashes(m: &Mechanism, motion: &Motion, p: &Parts, moments: usize) -> Vec<(String, String, f64, f64)> {
    let bodies = solids(p);
    let end = motion.end();
    let found: Vec<_> = (0..moments)
        .into_par_iter()
        .flat_map_iter(|k| {
            let t = end * k as f64 / moments as f64;
            let pose = motion.pose(t);
            let now: Vec<Manifold> = bodies
                .iter()
                .zip(&p.built)
                .map(|(s, b)| {
                    let (turn, at) = place(m, b.piece, &pose);
                    s.rotate(0.0, 0.0, turn).translate(at.x, at.y, 0.0)
                })
                .collect();
            let mut out = Vec::new();
            for i in 0..now.len() {
                for j in 0..i {
                    let (a, b) = (now[i].bounding_box().unwrap(), now[j].bounding_box().unwrap());
                    if !a.overlaps_box(&b) {
                        continue;
                    }
                    let v = now[i].intersection(&now[j]).volume();
                    if v > 0.01 {
                        out.push((m.piece_name(p.built[j].piece), m.piece_name(p.built[i].piece), v, t));
                    }
                }
            }
            out
        })
        .collect();
    let mut worst: Vec<(String, String, f64, f64)> = Vec::new();
    for f in found {
        match worst.iter_mut().find(|w| w.0 == f.0 && w.1 == f.1) {
            Some(w) if w.2 < f.2 => *w = f,
            Some(_) => {}
            None => worst.push(f),
        }
    }
    worst
}

fn sound(name: &str, m: &Mechanism, p: &Parts) {
    let mut want = m.pieces();
    let mut have: Vec<Piece> = p.built.iter().map(|b| b.piece).collect();
    (want.sort(), have.sort());
    assert_eq!(want, have, "{name}: the pieces differ from those expected");
    for (b, s) in p.built.iter().zip(solids(p)) {
        let piece = m.piece_name(b.piece);
        assert!(b.mesh.is_watertight(), "{name}: {piece} is open");
        assert!(b.mesh.volume() > 0.0, "{name}: {piece} is inside out");
        assert_eq!(s.decompose().len(), 1, "{name}: {piece} is in several bits");
    }
}

/// Every template, with every kind of joint, can be made and turns all the way
/// round without any two solid pieces running into each other.
#[test]
fn pieces_move_freely() {
    let mut bad = Vec::new();
    for joint in [JointKind::Pin, JointKind::Snap, JointKind::Screw, JointKind::InPlace] {
        for (name, t) in templates() {
            let mut m = t.build().unwrap();
            m.settings.style.joint = joint;
            if joint == JointKind::InPlace {
                m.settings.style.play = 0.3;
            }
            let motion = run_all(&m, &never);
            let start = Instant::now();
            let p = parts::build(&m, &motion, &never).unwrap();
            let took = start.elapsed();
            let label = format!("{name}, {joint:?}");
            sound(&label, &m, &p);
            let start = Instant::now();
            let c = clashes(&m, &motion, &p, 60);
            eprintln!("{label}: {} pieces in {took:?}, checked in {:?}; {:?}", p.built.len(), start.elapsed(), p.notes.iter().map(|n| &n.text).collect::<Vec<_>>());
            c.iter().for_each(|c| eprintln!("   {} / {}: {:.3} mm³ at {:.2} s", c.0, c.1, c.2, c.3));
            if !c.is_empty() {
                bad.push(label);
            }
        }
    }
    assert!(bad.is_empty(), "pieces run into each other: {bad:?}");
}

/// Moves one piece away from where it belongs and measures what it runs into.
fn overlap(m: &Mechanism, p: &Parts, bodies: &[Manifold], pose: &Pose, piece: Piece, turn: f64, up: f64, others: &dyn Fn(Piece) -> bool) -> f64 {
    let at = |i: usize, turn: f64, up: f64| {
        let (a, c) = place(m, p.built[i].piece, pose);
        bodies[i].rotate(0.0, 0.0, a + turn).translate(c.x, c.y, up)
    };
    let i = p.built.iter().position(|b| b.piece == piece).unwrap();
    let own = at(i, turn.to_degrees(), up);
    (0..bodies.len()).filter(|j| *j != i && others(p.built[*j].piece)).map(|j| own.intersection(&at(j, 0.0, 0.0)).volume()).sum()
}

/// Teeth of every kind have the free play that was asked for: a gear can be
/// turned by almost that much, and not by more. Holds all the way through.
#[test]
fn teeth_have_the_right_play() {
    let cases: Vec<(&str, Template, Tooth, f64)> = [Tooth::Spur, Tooth::Helical, Tooth::Herringbone]
        .into_iter()
        .flat_map(|k| {
            [
                ("geared leg", Template::GearedLeg, k, 0.2),
                ("rack", Template::RackPinion, k, 0.3),
                ("planetary", Template::Planetary { sun: 12, planet: 18, count: 3 }, k, 0.2),
                ("even planetary", Template::Planetary { sun: 20, planet: 20, count: 4 }, k, 0.4),
            ]
        })
        .collect();
    let bad: Vec<String> = cases
        .into_par_iter()
        .flat_map_iter(|(name, t, tooth, backlash)| {
            let mut m = t.build().unwrap();
            m.settings.style.tooth = tooth;
            m.settings.style.backlash = backlash;
            let motion = run_all(&m, &never);
            let p = parts::build(&m, &motion, &never).unwrap();
            sound(name, &m, &p);
            let bodies = solids(&p);
            // The driven wheel, against what it meshes with.
            let first = m.gears.iter().find(|g| g.kind == GearKind::Wheel && m.meshes.iter().any(|t| t.0 == g.id || t.1 == g.id)).unwrap();
            let r = m.radius(first);
            let with: Vec<Piece> = m.gears.iter().filter(|g| m.meshed(g.id, first.id)).map(|g| if m.grounded(m.link(g.link).unwrap()) { Piece::Base } else { Piece::Link(g.link) }).collect();
            let others = |q: Piece| with.contains(&q);
            let mut out = Vec::new();
            for k in 0..40 {
                // Closely spaced, so that several stages of one tooth are seen.
                let pose = motion.pose(motion.end() * k as f64 * 0.0073);
                for side in [-1.0, 1.0] {
                    let by = |f: f64| overlap(&m, &p, &bodies, &pose, Piece::Link(first.link), side * f * backlash / 2.0 / r, 0.0, &others);
                    let (free, tight) = (by(0.8), by(1.6));
                    if free > 0.005 || tight < 1e-4 {
                        out.push(format!("{name} {tooth:?} step {k} side {side}: {free:.4} mm³ within the play, {tight:.4} beyond it"));
                    }
                }
            }
            out.into_iter().take(3)
        })
        .collect();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Shows that the checks above can fail: teeth that are half a tooth off clash.
#[test]
fn a_wrong_gear_is_caught() {
    let mut m = Template::GearedLeg.build().unwrap();
    let motion = run_all(&m, &never);
    let g = &mut m.gears[1];
    g.angle += std::f64::consts::PI / g.teeth as f64;
    let p = parts::build(&m, &motion, &never).unwrap();
    assert!(!clashes(&m, &motion, &p, 10).is_empty());
}

/// No part can be lifted off its joint, and a cap or screw is all that has to
/// come off to take everything apart.
#[test]
fn joints_hold_and_come_apart() {
    let mut bad = Vec::new();
    for joint in [JointKind::Pin, JointKind::Snap, JointKind::InPlace] {
        for (name, t) in templates() {
            let mut m = t.build().unwrap();
            m.settings.style.joint = joint;
            let motion = run_all(&m, &never);
            let p = parts::build(&m, &motion, &never).unwrap();
            let bodies = solids(&p);
            let pose = motion.pose(0.0);
            for b in p.built.iter().filter(|b| matches!(b.piece, Piece::Link(_))) {
                // Lifted by 1 mm it has to run into something.
                let hit = overlap(&m, &p, &bodies, &pose, b.piece, 0.0, 1.0, &|_| true);
                if hit < 0.05 {
                    bad.push(format!("{name}, {joint:?}: {} comes off", m.piece_name(b.piece)));
                }
            }
            if joint != JointKind::Pin {
                continue;
            }
            // Take pieces off, straight up, until only the base is left. Loose
            // pins may come out below.
            let mut left: Vec<Piece> = p.built.iter().map(|b| b.piece).collect();
            loop {
                let free = left.iter().position(|q| {
                    let rest = |o: Piece| left.contains(&o);
                    let clear = |sign: f64| (1..=24).all(|k| overlap(&m, &p, &bodies, &pose, *q, 0.0, sign * k as f64 * 0.7, &rest) < 0.01);
                    *q != Piece::Base && (clear(1.0) || matches!(q, Piece::Pin(_)) && clear(-1.0))
                });
                match free {
                    Some(i) => _ = left.remove(i),
                    None => break,
                }
            }
            if left.iter().any(|q| *q != Piece::Base) {
                bad.push(format!("{name}: stuck together: {:?}", left.iter().map(|q| m.piece_name(*q)).collect::<Vec<_>>()));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Every style, size and shaft gives sound pieces that still move freely, for
/// the whole mechanism and for single parts that differ from the rest.
#[test]
fn styles_and_overrides_work() {
    let mut cases: Vec<(String, Mechanism)> = Vec::new();
    let mut add = |name: String, t: Template, f: &dyn Fn(&mut Mechanism)| {
        let mut m = t.build().unwrap();
        f(&mut m);
        m.check().unwrap_or_else(|e| panic!("{name}: {e}"));
        cases.push((name, m));
    };
    let planets = Template::Planetary { sun: 20, planet: 28, count: 3 };
    for wheel in [WheelStyle::Solid, WheelStyle::Holes, WheelStyle::Spokes] {
        for texture in [Texture::Smooth, Texture::Lines, Texture::Grid] {
            for t in [Template::GearedLeg, planets.clone()] {
                add(format!("{t:?} {wheel:?} {texture:?}"), t.clone(), &|m| (m.settings.style.wheel, m.settings.style.texture) = (wheel, texture));
            }
        }
    }
    for bar in [BarStyle::Solid, BarStyle::Narrow, BarStyle::Open] {
        for edge in [EdgeStyle::Sharp, EdgeStyle::Chamfer, EdgeStyle::Round] {
            for t in [Template::Jansen, Template::Scissor, Template::SliderCrank] {
                add(format!("{t:?} {bar:?} {edge:?}"), t.clone(), &|m| {
                    (m.settings.style.bar_style, m.settings.style.edge) = (bar, edge);
                    m.settings.style.edge_size = 0.8;
                });
            }
        }
    }
    for shape in [BoreShape::Round, BoreShape::D, BoreShape::Hex, BoreShape::Key] {
        add(format!("bore {shape:?}"), Template::GearedLeg, &|m| {
            let l = m.gears[1].link;
            m.link_mut(l).unwrap().bore = Some(Bore { shape, size: 5.0 });
        });
    }
    add("one of each".into(), Template::Jansen, &|m| {
        m.links[0].own.width = Some(12.0);
        m.links[1].own.thickness = Some(2.0);
        m.links[2].own.bar_style = Some(BarStyle::Narrow);
        m.links[3].own.color = Some(5);
        m.joints[2].own.joint = Some(JointKind::Snap);
        m.joints[3].own.joint = Some(JointKind::Screw);
        m.joints[3].own.pin = Some(3.0);
        arrange(m);
    });
    add("half size".into(), Template::GearedLeg, &|m| m.scale(0.6));
    add("twice the size".into(), Template::GearedLeg, &|m| m.scale(2.0));
    let bad: Vec<String> = cases
        .into_par_iter()
        .filter_map(|(name, m)| {
            let motion = run_all(&m, &never);
            // Too small a scale lets parts touch, which the motion then says.
            let p = parts::build(&m, &motion, &never).unwrap();
            sound(&name, &m, &p);
            let c = clashes(&m, &motion, &p, 24);
            (motion.hits.is_empty() != c.is_empty()).then(|| format!("{name}: motion finds {} hits, solids {c:?}", motion.hits.len()))
        })
        .collect();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Pieces laid out for printing stand on the bed and do not overlap.
#[test]
fn pieces_lie_flat() {
    for (name, t) in templates() {
        for joint in [JointKind::Pin, JointKind::InPlace] {
            let mut m = t.build().unwrap();
            m.settings.style.joint = joint;
            m.flat = true;
            let p = parts::build(&m, &run_all(&m, &never), &never).unwrap();
            let boxes: Vec<_> = p.places(&m).iter().zip(&p.built).map(|(at, b)| {
                let all = b.mesh.positions.iter().map(|p| at.point(p.as_dvec3()).as_vec3());
                (b.cluster, all.clone().reduce(|a, b| a.min(b)).unwrap(), all.reduce(|a, b| a.max(b)).unwrap())
            }).collect();
            for (i, a) in boxes.iter().enumerate() {
                assert!(a.1.z > -1e-3 && (joint == JointKind::InPlace || a.1.z < 1e-3), "{name}: not on the bed");
                for b in &boxes[..i] {
                    let apart = a.0 == b.0 || a.1.x > b.2.x + 3.0 || b.1.x > a.2.x + 3.0 || a.1.y > b.2.y + 3.0 || b.1.y > a.2.y + 3.0;
                    assert!(apart, "{name}, {joint:?}: pieces overlap on the bed");
                }
            }
            let list = p.list(&m);
            assert_eq!(list.iter().map(|r| r.pieces.len()).sum::<usize>(), p.built.len());
            if joint == JointKind::Pin {
                eprintln!("{name}: {}", list.iter().map(|r| format!("{}x {} {:?}", r.pieces.len(), r.names[0], r.size)).collect::<Vec<_>>().join("; "));
            }
        }
    }
}

/// Bodies of a step keep their place while others come and go.
#[test]
fn slots_stay() {
    let mut m = Template::FourBar.build().unwrap();
    m.fit_slots();
    let before = m.slots.clone();
    let gone = m.links[1].id;
    m.remove(&[], &[gone], &[]);
    m.fit_slots();
    for (a, b) in before.iter().zip(&m.slots) {
        assert!(a == b || b.is_none() || !before.contains(b));
    }
    assert!(!m.slots.contains(&Some(Piece::Link(gone))));
}

/// Writes print files to look at in a slicer, if a folder is given for them.
#[test]
fn print_files() {
    use ekcad_core::export::{Part, write_3mf};
    let Ok(dir) = std::env::var("EKCAD_PRINTS") else { return };
    for (name, joint, t) in [
        ("leg-pins", JointKind::Pin, Template::GearedLeg),
        ("leg-snaps", JointKind::Snap, Template::GearedLeg),
        ("planetary-helical", JointKind::Pin, Template::Planetary { sun: 12, planet: 18, count: 3 }),
        ("fourbar-in-place", JointKind::InPlace, Template::FourBar),
    ] {
        let mut m = t.build().unwrap();
        m.settings.style.joint = joint;
        m.settings.style.play = if joint == JointKind::InPlace { 0.3 } else { 0.2 };
        m.settings.style.tooth = if name.contains("helical") { Tooth::Helical } else { Tooth::Spur };
        m.flat = true;
        let p = parts::build(&m, &run_all(&m, &never), &never).unwrap();
        let mut moved: Vec<(String, ekcad_core::mesh::TriMesh)> = Vec::new();
        for (b, at) in p.built.iter().zip(p.places(&m)) {
            let mut mesh = b.mesh.clone();
            mesh.positions.iter_mut().for_each(|v| *v = at.point(v.as_dvec3()).as_vec3());
            moved.push((m.piece_name(b.piece), mesh));
        }
        let list: Vec<Part> = moved.iter().map(|(name, mesh)| Part { name, mesh }).collect();
        write_3mf(&list, &[], std::fs::File::create(format!("{dir}/{name}.3mf")).unwrap()).unwrap();
    }
}
