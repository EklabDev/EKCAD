//! Cases for keyboards. What is checked is what matters when it is printed:
//! every piece is closed, and nothing is where something else is.

use ekcad_core::board::{Board, BoardPart, BoardSwitch, Hole, HoleKind, PartKind, Plug, SwitchKind};
use ekcad_core::case::{Built, Case, Face, SLOTS, build};
use ekcad_core::geom::{Geom, Part, Placement};
use ekcad_core::mesh::TriMesh;
use ekcad_core::planar::Loops;
use glam::{DVec2, DVec3, Vec3};
use manifold3d::{Manifold, MeshGL};

const NO: &[ekcad_core::case::Cap] = &[];
/// Where the bodies of the stabilizers are in each half.
const HOUSINGS: usize = 28;
const SLIDERS: usize = 29;
const WIRES: usize = 30;
const GUIDE: usize = 31;

fn v(x: f64, y: f64) -> DVec2 {
    DVec2::new(x, y)
}
fn switch(n: usize, at: DVec2, size: DVec2) -> BoardSwitch {
    let long = size.max_element();
    BoardSwitch { name: format!("S{n}"), at, turn: 0.0, raw_turn: if size.y > size.x { 90.0 } else { 0.0 }, size, kind: SwitchKind::Mx, hotswap: true, on: true, stabilizer: (long >= 2.0).then_some(11.938), bar: (long >= 2.0).then_some(90.0) }
}
fn controller(at: DVec2, turn: f64, way: DVec2) -> BoardPart {
    BoardPart { name: "U1".into(), what: PartKind::Controller, label: "RP2040_Zero".into(), at, size: v(18.0, 23.5), turn, back: false, high: 4.5, plug: Some(Plug { at: at + way * 12.9, way }) }
}
/// Four by four keys and two tall ones, a slanted corner, screw holes, and a
/// controller at the left.
fn pad() -> Board {
    let outline = vec![vec![v(-60.0, -52.0), v(60.0, -52.0), v(60.0, 31.0), v(19.0, 31.0), v(0.0, 50.0), v(-60.0, 50.0)]];
    let mut switches: Vec<_> = (0..16).map(|i| switch(i, v(-45.0 + 19.05 * (i % 4) as f64, -40.0 + 19.05 * (i / 4) as f64), v(1.0, 1.0))).collect();
    switches.retain(|s| s.at.y < 15.0);
    switches.extend([switch(20, v(40.0, -30.5), v(1.0, 2.0)), switch(21, v(40.0, 7.6), v(1.0, 2.0))]);
    let holes = [v(57.0, -49.0), v(-57.0, -48.8), v(-26.0, 33.0), v(54.0, 26.0)].map(|at| Hole { at, size: 4.0, kind: HoleKind::Mount }).into();
    Board { name: "Pad".into(), outline, thickness: 1.6, holes, switches, parts: vec![controller(v(-45.7, 38.0), 90.0, v(-1.0, 0.0))], low: None, sure: true }
}
/// A wide T without holes, and a controller in the middle of the back.
fn wide() -> Board {
    let outline = vec![vec![v(-79.0, -40.0), v(79.0, -40.0), v(79.0, -2.0), v(126.0, -2.0), v(126.0, 41.0), v(-126.0, 41.0), v(-126.0, -2.0), v(-79.0, -2.0)]];
    let spot = |x: i32, y: i32| v(x as f64 * 19.05, 9.5 + 19.05 * y as f64);
    let mut at: Vec<DVec2> = (-6..=6).flat_map(|x| [spot(x, 0), spot(x, 1)]).filter(|p| p.x.abs() > 25.0 || p.y < 20.0).collect();
    at.extend((-3..=3).map(|x| spot(x, -2)));
    let switches = at.into_iter().enumerate().map(|(i, p)| switch(i, p, v(1.0, 1.0))).collect();
    Board { name: "Wide".into(), outline, thickness: 1.6, holes: vec![], switches, parts: vec![controller(v(0.0, 28.0), 0.0, v(0.0, 1.0))], low: None, sure: true }
}

fn with(mut c: Case, set: &[(&str, &str)]) -> Case {
    for (k, v) in set {
        let value = match *v {
            "on" => ekcad_core::object::Value::On(true),
            "off" => ekcad_core::object::Value::On(false),
            t => t.into(),
        };
        c.style.set(k, value).unwrap_or_else(|e| panic!("{k}: {e}"));
    }
    c
}
fn values(c: &Case) -> Vec<f64> {
    c.style.formulas().into_iter().map(|f| ekcad_core::formula::evaluate(f, &vec![]).unwrap()).collect()
}
fn made(c: &Case, sketch: Option<&Loops>) -> Built {
    build(c, &values(c), sketch, NO).unwrap()
}

fn mesh(p: &Part) -> &TriMesh {
    if let Geom::Mesh(m) = &p.geom { m } else { panic!("a case is made of meshes") }
}
fn solid(p: &Part) -> Manifold {
    let m = mesh(p);
    let v: Vec<f32> = m.positions.iter().flat_map(|p| p.to_array()).collect();
    let m = Manifold::from_meshgl(&MeshGL::new(&v, 3, m.tris.as_flattened()).unwrap().merge(0.0)).expect("it is closed");
    assert!(m.volume() > 1.0);
    m
}
fn block(loops: &Loops, z: [f64; 2]) -> Manifold {
    Manifold::extrude(&ekcad_core::planar::section(loops), z[1] - z[0]).translate(0.0, 0.0, z[0])
}
fn shared(a: &Manifold, b: &Manifold) -> f64 {
    a.intersection(b).volume()
}

/// All pieces are closed and in one piece, no two are in the same place, and
/// the board with its sockets and controller fits between them.
fn check(name: &str, c: &Case, b: &Built) {
    let pieces: Vec<(usize, Manifold)> = b.parts.iter().enumerate().take(SLOTS / 2).filter_map(|(i, p)| Some((i, solid(p.as_ref()?)))).collect();
    if let Ok(dir) = std::env::var("EKCAD_SHOTS") {
        for (i, p) in b.parts.iter().enumerate() {
            let Some(p) = p else { continue };
            let m = mesh(p);
            let mut out = vec![0u8; 80];
            out.extend((m.tris.len() as u32).to_le_bytes());
            for t in &m.tris {
                out.extend([0u8; 12]);
                t.iter().for_each(|k| b.spots[i].point(m.positions[*k as usize].as_dvec3()).as_vec3().to_array().iter().for_each(|x| out.extend(x.to_le_bytes())));
                out.extend([0u8; 2]);
            }
            std::fs::write(std::path::Path::new(&dir).join(format!("case-{name}-{i}.stl")), out).unwrap();
        }
    }
    for (i, p) in &pieces {
        // All stabilizers of one half are in the same few bodies.
        assert!(*i >= HOUSINGS || p.decompose().len() == 1, "{name}: piece {i} is in several parts");
        for (j, q) in pieces.iter().filter(|q| q.0 < *i) {
            let v = shared(p, q);
            assert!(v < 0.05, "{name}: pieces {i} and {j} share {v:.2} mm³");
        }
    }
    let top = -5.0;
    let low = top - c.board.thickness;
    let mut board = block(&c.board.outline, [low, top]);
    for h in &c.board.holes {
        board = board.difference(&block(&circle(h.at, h.size), [low - 1.0, top + 1.0]));
    }
    let mut inside = vec![("the board".to_string(), board)];
    for s in &c.board.switches {
        inside.push((format!("switch {}", s.name), block(&rect(s.at, v(13.9, 13.9)), [top, 0.0])));
        inside.push((format!("the stem of {}", s.name), block(&circle(s.at, 3.8), [low - 1.7, low])));
    }
    for p in &c.board.parts {
        let size = if p.turn == 90.0 { v(p.size.y, p.size.x) } else { p.size };
        inside.push((p.name.clone(), block(&rect(p.at, size), if p.back { [low - p.high, low] } else { [top + 2.5, top + 2.5 + p.high] })));
    }
    for (what, m) in &inside {
        for (i, p) in &pieces {
            let v = shared(p, m);
            assert!(v < 0.05, "{name}: piece {i} is in the way of {what} by {v:.2} mm³");
        }
    }
    // Under every hole for a screw there is still a floor.
    let up = b.facts.stand.rot.inverse() * DVec3::Z;
    if c.style.values["hold"] == "posts".into() && c.style.values["fasten"] != "snap".into() && c.style.values["by"] == "case".into() {
        for p in c.posts.iter().filter(|p| p.hole > 0.0) {
            let bottom = pieces.iter().filter(|q| q.0 < 8).map(|q| q.1.intersection(&block(&circle(p.at, 0.4), [-200.0, 0.0]))).filter(|m| m.volume() > 0.0).map(|m| m.volume() / 0.1253).fold(0.0, f64::max);
            assert!(bottom > 0.9 && up.z > 0.0, "{name}: only {bottom:.2} mm is left under the screw at {}", p.at);
        }
    }
    // The plug gets in, and the way to the outside is free.
    for o in c.openings.iter().filter(|o| o.name == "USB") {
        let side = DVec2::new(-o.way.y, o.way.x);
        for k in 0..40 {
            let p = o.at + o.way * (0.2 + k as f64 * 0.5);
            for across in [-4.0, 0.0, 4.0] {
                let q = (p + side * across).extend(top + c.up_of(o, 2.5));
                for (i, m) in &pieces {
                    assert_eq!(m.winding_number(q.to_array()), 0, "{name}: piece {i} is in front of the plug at {q}");
                }
            }
        }
    }
}
fn circle(at: DVec2, d: f64) -> Loops {
    vec![(0..48).map(|i| at + DVec2::from_angle(i as f64 / 48.0 * std::f64::consts::TAU) * d / 2.0).collect()]
}
fn rect(at: DVec2, s: DVec2) -> Loops {
    vec![[v(-0.5, -0.5), v(0.5, -0.5), v(0.5, 0.5), v(-0.5, 0.5)].map(|p| at + p * s).into()]
}
/// The lowest and highest points of all pieces as they stand.
fn ends(b: &Built) -> [DVec3; 2] {
    let all = b.parts.iter().zip(&b.spots).filter_map(|(p, s)| Some((p.as_ref()?, s)));
    let points = all.flat_map(|(p, s): (_, &Placement)| p.vertices.iter().map(|v| s.point(Vec3::from(v.position).as_dvec3())).collect::<Vec<_>>());
    points.fold([DVec3::MAX, DVec3::MIN], |[a, b], p| [a.min(p), b.max(p)])
}

#[test]
fn every_way_to_hold_the_board_fits() {
    let c = Case::new("Pad".into(), pad());
    assert_eq!(c.style.values["hold"], "posts".into());
    assert_eq!(c.style.values["screw"], "m3".into());
    assert_eq!(c.posts.len(), 4);
    assert_eq!(c.openings.len(), 1);
    for (hold, fasten) in [("posts", "insert"), ("posts", "plastic"), ("posts", "snap"), ("lip", "insert"), ("lip", "plastic"), ("lip", "snap"), ("top", "insert"), ("gasket", "plastic")] {
        for (by, edge) in [("case", "chamfer"), ("feet", "round")] {
            let mut c = with(c.clone(), &[("hold", hold), ("by", by), ("edge", edge), ("lip", "7"), ("screw", "m2")]);
            c.style.set(if ["top", "gasket"].contains(&hold) { "into" } else { "fasten" }, fasten.into()).unwrap();
            let b = made(&c, None);
            check(&format!("{hold}-{fasten}-{by}"), &c, &b);
            let [low, high] = ends(&b);
            assert!(low.z.abs() < 0.01, "{hold}: it stands at {}", low.z);
            assert!(high.z > 20.0 && high.z < 60.0, "{high}");
        }
    }
}

#[test]
fn wide_boards_are_turned_or_split() {
    let c = Case::new("Wide".into(), wide());
    assert_eq!(c.style.values["hold"], "lip".into());
    let b = made(&c, None);
    assert!(b.notes.iter().any(|n| n.contains("if you turn it by")), "{:?}", b.notes);
    check("wide", &c, &b);
    for hold in ["posts", "lip", "top", "gasket"] {
        let c = with(c.clone(), &[("hold", hold), ("split", "always"), ("lip", "7")]);
        let b = made(&c, None);
        check(&format!("wide-{hold}"), &c, &b);
        let count = b.parts.iter().flatten().count();
        assert_eq!(count, if ["top", "gasket"].contains(&hold) { 6 } else { 4 }, "{hold}");
        assert_eq!(b.facts.rows.last().unwrap().1, "2 parts");
    }
    let small = with(c.clone(), &[("bedX", "180"), ("bedY", "180"), ("lip", "7")]);
    let b = made(&small, None);
    assert_eq!(b.facts.seams.iter().filter(|s| s.0 == "case").count(), 1);
    check("wide-small", &small, &b);
}

#[test]
fn a_gap_between_the_keys_leaves_no_loose_block() {
    let mut b = pad();
    b.switches.remove(5);
    let c = Case::new("Gap".into(), b);
    for hold in ["top", "gasket", "lip", "posts"] {
        let c = with(c.clone(), &[("hold", hold), ("lip", "7"), ("screw", "m2")]);
        check(&format!("gap-{hold}"), &c, &made(&c, None));
    }
}

#[test]
fn it_is_tilted_by_the_angle() {
    let c = with(Case::new("Pad".into(), pad()), &[("tilt", "8")]);
    let b = made(&c, None);
    let n = b.facts.stand.rot * DVec3::Z;
    assert!((n.z.acos().to_degrees() - 8.0).abs() < 1e-9 && n.y < 0.0, "it faces the front");
    let row = |k: &str| b.facts.rows.iter().find(|r| r.0 == k).unwrap().1.trim_end_matches(" mm").parse::<f64>().unwrap();
    let deep = b.facts.outer[0].iter().map(|p| p.y).fold(f64::MIN, f64::max) * 2.0;
    assert!((row("Back height") - row("Front height") - deep * 8f64.to_radians().sin()).abs() < 0.1, "{:?}", b.facts.rows);
    // Printed on its lower side, which the wedge has level.
    let flat = made(&with(c, &[("show", "apart")]), None);
    for (i, p) in flat.parts.iter().enumerate().filter_map(|(i, p)| Some((i, p.as_ref()?))) {
        let low: Vec<f64> = p.vertices.iter().map(|v| flat.spots[i].point(Vec3::from(v.position).as_dvec3()).z).collect();
        let on_bed = low.iter().filter(|z| z.abs() < 0.01).count();
        assert!(low.iter().all(|z| *z > -0.01) && on_bed > 20, "piece {i} has {on_bed} corners on the bed");
    }
}

#[test]
fn split_cases_with_a_thick_floor_close() {
    for (floor, hold) in [("4.5", "posts"), ("6", "posts"), ("12", "posts"), ("20", "posts"), ("17", "lip"), ("20", "lip")] {
        let c = with(Case::new("Pad".into(), pad()), &[("split", "always"), ("floor", floor), ("hold", hold), ("lip", "7"), ("screw", "m2")]);
        check(&format!("floor-{floor}-{hold}"), &c, &made(&c, None));
    }
}

#[test]
fn halves_are_mirrored_and_tented() {
    let c = with(Case::new("Pad".into(), pad()), &[("half", "left"), ("tent", "10")]);
    let b = made(&c, None);
    check("half", &c, &b);
    let [low, high] = ends(&b);
    assert!((low.x + high.x).abs() < 0.01 && low.z.abs() < 0.01, "{low} {high}");
    let count = |h: usize| b.parts[h * SLOTS / 2..(h + 1) * SLOTS / 2].iter().flatten().count();
    assert_eq!((count(0), count(1)), (2, 2));
    let volume = |i: usize| solid(b.parts[i].as_ref().unwrap()).volume();
    assert!((volume(0) - volume(32)).abs() < volume(0) * 1e-4);
    // The left half is higher at its right side.
    assert!((b.facts.stand.rot * DVec3::X).z > 0.1);
}

#[test]
fn snaps_have_room_in_the_plate() {
    // Choc switches, and holes for screws where four of them meet.
    let at = |i: usize| v(18.0 * (i % 6) as f64 - 45.0, 17.0 * (i / 6) as f64 - 25.5);
    let switches = (0..24).map(|i| BoardSwitch { kind: SwitchKind::Choc, hotswap: false, raw_turn: 180.0, ..switch(i, at(i), v(1.0, 1.0)) }).collect();
    let holes = [v(-36.0, -17.0), v(36.0, -17.0), v(-36.0, 17.0), v(36.0, 17.0)].map(|at| Hole { at, size: 2.2, kind: HoleKind::Mount }).into();
    let choc = Board { name: "Choc".into(), outline: rect(DVec2::ZERO, v(112.0, 72.0)), thickness: 1.6, holes, switches, parts: vec![], low: None, sure: true };
    for thick in ["1.2", "1.8"] {
        let b = made(&with(Case::new("Choc".into(), choc.clone()), &[("fasten", "snap"), ("thick", thick)]), None);
        assert!(texts(&b).is_empty(), "{:?}", texts(&b));
        let v = shared(&solid(b.parts[0].as_ref().unwrap()), &solid(b.parts[8].as_ref().unwrap()));
        assert!(v < 0.05, "plate of {thick} mm: the snaps are in it by {v:.2} mm³");
    }
}

#[test]
fn an_outline_of_ones_own() {
    let c = Case::new("Pad".into(), pad());
    let own = rect(v(5.0, 0.0), v(150.0, 120.0));
    let b = made(&c, Some(&own));
    check("own", &c, &b);
    assert_eq!(b.facts.rows[0].1, "150.0 × 120.0 mm");
    let e = build(&c, &values(&c), Some(&rect(v(20.0, 0.0), v(120.0, 120.0))), NO).err().unwrap();
    assert!(e.contains("too small near x -"), "{e}");
}

#[test]
fn what_touches_is_told() {
    let clash = |c: &Case| made(c, None).facts.clashes.into_iter().map(|c| c.text).collect::<Vec<_>>();
    let c = Case::new("Pad".into(), pad());
    assert_eq!(clash(&c), Vec::<String>::new());
    let mut low = with(c.clone(), &[("under", "1")]);
    assert!(clash(&low)[0].contains("under the board"));
    low = c.clone();
    low.posts[0].at = low.board.switches[0].at + v(0.0, 4.0);
    assert!(clash(&low).iter().any(|t| t.contains("socket")), "{:?}", clash(&low));
    let mut o = c.clone();
    o.openings[0].up = -28.0;
    assert!(clash(&o).iter().any(|t| t.contains("floor")), "{:?}", clash(&o));
    o.openings[0].face = Face::Bottom;
    o.openings[0].at = v(200.0, 0.0);
    assert!(clash(&o).iter().any(|t| t.contains("not above the board")));
}

#[test]
fn the_seam_of_the_top_is_not_in_a_screw() {
    for (lip, screw) in [("7", "m2"), ("7", "m25"), ("8", "m25"), ("8", "m3")] {
        for hold in ["top", "gasket"] {
            for board in [pad(), wide()] {
                let c = with(Case::new("Top".into(), board), &[("hold", hold), ("lip", lip), ("screw", screw), ("split", "always")]);
                let b = made(&c, None);
                let seam = b.facts.seams.iter().find(|s| s.0 == "top").unwrap().1[0].x;
                // A part reaches 6 mm into the next.
                for s in b.facts.spots.iter().filter(|s| ["frame", "plate"].contains(&s.what)) {
                    let d = (s.at.x - seam - 3.0).abs() - 3.0;
                    assert!(d >= s.size / 2.0, "{hold} {lip} {screw}: the joint at {seam} is {d:.1} mm from the screw at {}", s.at);
                }
            }
        }
    }
}

/// Diodes under the board, and tall keys with switches that are not turned.
fn busy() -> Board {
    let mut b = pad();
    b.switches.iter_mut().for_each(|s| (s.raw_turn, s.bar) = (0.0, None));
    let diode = |i: usize, at: DVec2| BoardPart { name: format!("D{i}"), what: PartKind::Other, label: "Diode_DO-35".into(), at, size: v(9.7, 2.5), turn: 90.0, back: true, high: 2.0, plug: None };
    b.parts.extend((0..12).map(|i| diode(i, v(-35.5 + 19.05 * (i % 4) as f64, -40.0 + 19.05 * (i / 4) as f64))));
    b
}
fn texts(b: &Built) -> Vec<&str> {
    b.facts.clashes.iter().map(|c| c.text.as_str()).collect()
}

#[test]
fn it_fits_with_the_settings_people_choose() {
    let c = Case::new("Busy".into(), busy());
    let sets: [&[(&str, &str)]; 14] = [
        &[],
        &[("hold", "gasket")],
        &[("hold", "gasket"), ("lip", "8")],
        &[("hold", "top")],
        &[("hold", "top"), ("lip", "7"), ("by", "feet")],
        &[("fasten", "plastic")],
        &[("fasten", "plastic"), ("pad", "12"), ("padDeep", "2")],
        &[("split", "always")],
        &[("split", "always"), ("by", "feet")],
        &[("split", "always"), ("half", "left"), ("tent", "45")],
        &[("hold", "lip"), ("fasten", "snap"), ("rim", "0")],
        &[("tilt", "0")],
        &[("tilt", "20"), ("hollow", "off")],
        &[("corner", "60"), ("around", "10")],
    ];
    for (i, set) in sets.iter().enumerate() {
        let c = with(c.clone(), set);
        let b = made(&c, None);
        check(&format!("busy-{i}"), &c, &b);
        assert!(!b.notes.iter().any(|n| n.contains("pieces")), "{set:?}: {:?}", b.notes);
    }
}

#[test]
fn pegs_stay_out_of_the_way_of_screws() {
    // Six by four keys and a controller at the back, so that a screw is in the middle in front.
    let switches = (0..24).map(|i| switch(i, v(19.05 * (i % 6) as f64 - 47.625, 19.05 * (i / 6) as f64 - 28.575), v(1.0, 1.0))).collect();
    let outline = vec![vec![v(-59.15, -40.1), v(59.15, -40.1), v(59.15, 40.1), v(13.0, 40.1), v(13.0, 64.1), v(-13.0, 64.1), v(-13.0, 40.1), v(-59.15, 40.1)]];
    let b = Board { name: "Six".into(), outline, thickness: 1.6, holes: vec![], switches, parts: vec![controller(v(0.0, 52.1), 0.0, v(0.0, 1.0))], low: None, sure: true };
    for hold in ["top", "gasket"] {
        for screw in ["m2", "m3"] {
            let c = with(Case::new("Six".into(), b.clone()), &[("hold", hold), ("lip", "8"), ("screw", screw), ("split", "always")]);
            let b = made(&c, None);
            check(&format!("pegs-{hold}-{screw}"), &c, &b);
            let across = if screw == "m2" { 2.0 } else { 3.0 };
            for s in b.facts.spots.iter().filter(|s| s.what == "frame") {
                let rod = block(&circle(s.at, across), [-60.0, 0.0]);
                let v: f64 = b.parts[..8].iter().flatten().map(|p| shared(&solid(p), &rod)).sum();
                assert!(v < 0.05, "{hold} {screw}: {v:.2} mm³ are in the way of the screw at {}", s.at);
            }
        }
    }
}

#[test]
fn a_controller_may_reach_over_the_edge() {
    for (by, hold) in [(2.0, "posts"), (4.5, "posts"), (4.5, "lip"), (3.0, "top"), (4.5, "gasket")] {
        let mut b = pad();
        b.parts[0].at.x -= by;
        b.parts[0].plug.as_mut().unwrap().at.x -= by;
        let c = with(Case::new("Over".into(), b), &[("hold", hold), ("lip", "7")]);
        check(&format!("over-{hold}-{by}"), &c, &made(&c, None));
    }
}

#[test]
fn heads_of_screws_stay_inside_a_low_case() {
    let made_with = |under: &str, floor: &str, hold: &str, screw: &str, tilt: &str| {
        let c = with(Case::new("Pad".into(), pad()), &[("hold", hold), ("lip", "7"), ("screw", screw), ("under", under), ("floor", floor), ("tilt", tilt)]);
        let b = made(&c, None);
        // How deep a head of this size goes in from below.
        let (across, high) = if screw == "m2" { (4.0, 2.0) } else { (5.8, 3.0) };
        let case = solid(b.parts[0].as_ref().unwrap());
        let base = b.facts.stand.inverse();
        let sunk = b.facts.spots.iter().filter(|s| s.what == "frame").all(|s| {
            let ground = circle(s.at, across)[0].iter().map(|p| {
                let (n, o) = (base.rot * DVec3::Z, base.pos);
                (n.dot(o) - n.truncate().dot(*p)) / n.z
            }).fold(f64::MIN, f64::max);
            shared(&case, &block(&circle(s.at, across), [ground, ground + high])) < 0.05
        });
        (sunk, texts(&b).iter().any(|t| t.contains("sticks out")))
    };
    for hold in ["top", "gasket"] {
        for (screw, floor, tilt) in [("m2", "1.5", "0"), ("m3", "1.2", "0"), ("m3", "2", "6")] {
            assert_eq!(made_with("2.5", floor, hold, screw, tilt), (true, false), "{hold} {screw} {floor} {tilt}");
        }
    }
    assert_eq!(made_with("1", "1.2", "top", "m3", "0"), (false, true));
}

#[test]
fn a_controller_underneath_uses_the_room_in_the_wedge() {
    let c = with(Case::new("Pad".into(), pad()), &[("side", "under")]);
    assert_eq!(texts(&made(&c, None)), Vec::<&str>::new());
    let level = with(c, &[("tilt", "0")]);
    assert!(texts(&made(&level, None)).iter().any(|t| t.contains("controller")));
}

#[test]
fn corners_in_one_row_are_no_problem() {
    // Seven by five keys, where rounding gives triangles that are turned over.
    let switches = (0..35).map(|i| switch(i, v(19.05 * (i % 7) as f64, 19.05 * (i / 7) as f64), v(1.0, 1.0))).collect();
    let (low, high) = (v(-10.65, -11.8), v(6.0 * 19.05 + 12.25, 4.0 * 19.05 + 9.8));
    let b = Board { name: "Grid".into(), outline: vec![vec![low, v(high.x, low.y), high, v(low.x, high.y)]], thickness: 1.6, holes: vec![], switches, parts: vec![], low: None, sure: true };
    let c = with(Case::new("Grid".into(), b), &[("hold", "gasket")]);
    check("grid", &c, &made(&c, None));
}

#[test]
fn round_boards_are_held() {
    let mut b = pad();
    b.outline = circle(DVec2::ZERO, 190.0);
    b.parts.clear();
    b.holes.clear();
    let c = Case::new("Round".into(), b);
    for (hold, fasten) in [("gasket", "insert"), ("lip", "snap"), ("lip", "insert")] {
        let c = with(c.clone(), &[("hold", hold), ("fasten", fasten)]);
        let b = made(&c, None);
        check(&format!("round-{hold}-{fasten}"), &c, &b);
        assert!(texts(&b).is_empty(), "{hold}: {:?}", texts(&b));
        if hold == "gasket" {
            assert!(b.facts.spots.iter().filter(|s| s.what == "tab").count() >= 6);
        }
    }
}

#[test]
fn low_switches_with_screws_between_them() {
    let at = |i: usize| v(-27.0 + 18.0 * (i % 4) as f64, -17.0 + 17.0 * (i / 4) as f64);
    let switches = (0..12).map(|i| BoardSwitch { kind: SwitchKind::Choc, hotswap: false, ..switch(i, at(i), v(1.0, 1.0)) }).collect();
    let holes = [v(-18.0, -8.5), v(18.0, -8.5), v(-18.0, 8.5), v(18.0, 8.5)].map(|at| Hole { at, size: 2.2, kind: HoleKind::Mount }).into();
    let c = Case::new("Low".into(), Board { outline: rect(v(0.0, 0.0), v(76.0, 55.0)), thickness: 1.6, holes, switches, sure: true, ..Default::default() });
    assert_eq!(c.style.values["hold"], "lip".into());
    let b = made(&c, None);
    assert!(texts(&b).is_empty(), "{:?}", texts(&b));
    // No plate is thin enough for the heads of these screws.
    let b = made(&with(c, &[("hold", "posts"), ("screw", "m2"), ("thick", "1.2")]), None);
    assert!(texts(&b).iter().any(|t| t.contains("by a lip")) && !texts(&b).iter().any(|t| t.contains("thinner")), "{:?}", texts(&b));
}

#[test]
fn tabs_stay_clear_of_the_pillars_of_a_wide_lip() {
    for lip in ["18", "20", "22", "25"] {
        for board in [pad(), wide()] {
            let c = with(Case::new("Lip".into(), board), &[("hold", "gasket"), ("lip", lip), ("screw", "m2")]);
            let b = made(&c, None);
            check(&format!("lip-{lip}"), &c, &b);
            assert!(b.facts.spots.iter().filter(|s| s.what == "tab").count() >= 4, "{lip}");
        }
    }
}

#[test]
fn a_printer_that_is_too_small_is_told() {
    let c = Case::new("Pad".into(), pad());
    let b = made(&with(c.clone(), &[("bedX", "90"), ("bedY", "90")]), None);
    assert!(b.facts.seams.is_empty() && b.notes.iter().any(|n| n.contains("larger than the printer")), "{:?}", b.notes);
    // A thin case has no room for an insert.
    let b = made(&with(c, &[("under", "2"), ("floor", "1.2"), ("fasten", "insert"), ("screw", "m3")]), None);
    assert!(texts(&b).iter().any(|t| t.contains("hole for a screw is")), "{:?}", texts(&b));
}

#[test]
fn two_boards_in_one_file() {
    let (one, mut two) = (pad(), pad());
    let by = v(150.0, 0.0);
    two.outline.extend(one.outline.iter().map(|l| l.iter().map(|p| *p + by).collect::<Vec<_>>()));
    two.holes.extend(one.holes.iter().map(|h| Hole { at: h.at + by, ..h.clone() }));
    two.switches.extend(one.switches.iter().map(|s| BoardSwitch { at: s.at + by, ..s.clone() }));
    let c = Case::new("Two".into(), two);
    assert_eq!((c.style.values["half"].clone(), c.style.values["screw"].clone()), ("left".into(), "m3".into()));
    let caps: Vec<_> = c.board.switches.iter().map(|s| ekcad_core::case::Cap { at: s.at, shape: rect(s.at, s.size * 18.0), rim: 0.0 }).collect();
    let b = build(&c, &values(&c), None, &caps).unwrap();
    assert!(!texts(&b).iter().any(|t| t.contains("no switch")), "{:?}", texts(&b));
    let mut moved = c.clone();
    let last = moved.board.switches.last().unwrap().at;
    moved.posts.last_mut().unwrap().at = last + v(0.0, 4.0);
    assert!(texts(&made(&moved, None)).iter().any(|t| t.contains("socket")));
}

#[test]
fn plugs_far_outside_of_two_boards() {
    let mut b = pad();
    b.parts[0].at.x -= 5.0;
    b.parts[0].plug.as_mut().unwrap().at.x -= 5.0;
    let (one, by) = (b.clone(), v(150.0, 0.0));
    b.outline.extend(one.outline.iter().map(|l| l.iter().map(|p| *p + by).collect::<Vec<_>>()));
    b.holes.extend(one.holes.iter().map(|h| Hole { at: h.at + by, ..h.clone() }));
    b.switches.extend(one.switches.iter().map(|s| BoardSwitch { at: s.at + by, ..s.clone() }));
    let mut other = one.parts[0].clone();
    other.at += by;
    other.plug.as_mut().unwrap().at += by;
    b.parts.push(other);
    let c = with(Case::new("Two".into(), b), &[("wall", "8")]);
    assert_eq!(c.openings.len(), 2);
    let b = made(&c, None);
    for (slot, o) in [(0, &c.openings[0]), (32, &c.openings[1])] {
        let case = solid(b.parts[slot].as_ref().unwrap());
        let q = (o.at + o.way * 2.0).extend(-5.0 + c.up_of(o, 2.5));
        assert_eq!(case.winding_number(q.to_array()), 0, "the wall is closed at {q}");
    }
}

#[test]
fn halves_are_exact_mirror_images() {
    for stabs in ["board", "plate", "none"] {
        let sides = |b: Board| Case::new(String::new(), b).style.values["stabs"].clone();
        assert_eq!((sides(pad()), sides(busy())), ("board".into(), "plate".into()));
        let c = with(Case::new("Busy".into(), busy()), &[("half", "left"), ("stabs", stabs)]);
        let b = made(&c, None);
        let plate = |i: usize| solid(b.parts[i].as_ref().unwrap());
        let (one, other) = (plate(8).mirror([1.0, 0.0, 0.0]), plate(40));
        assert!((one.volume() - shared(&one, &other)).abs() < 1.0, "{stabs}: {} of {}", shared(&one, &other), one.volume());
    }
}

#[test]
fn feet_are_printed_on_their_soles() {
    let c = with(Case::new("Pad".into(), pad()), &[("by", "feet"), ("show", "apart")]);
    let b = made(&c, None);
    for i in 24..32 {
        let Some(p) = &b.parts[i] else { continue };
        let wide = p.vertices.iter().map(|v| b.spots[i].point(Vec3::from(v.position).as_dvec3())).filter(|v| v.z < 0.05);
        let [low, high] = wide.fold([f64::MAX, f64::MIN], |[a, b], v| [a.min(v.x), b.max(v.x)]);
        assert!(high - low > 10.0, "foot {i} stands on {}", high - low);
    }
}

#[test]
fn every_choice_and_preset_works() {
    use ekcad_core::object::Kind;
    let c = Case::new("Pad".into(), pad());
    let m = ekcad_core::case::maker();
    let mut all: Vec<(String, Case)> = vec![];
    for s in &m.settings {
        let values: Vec<ekcad_core::object::Value> = match &s.kind {
            Kind::Choice { options } => options.iter().map(|o| o.0.as_str().into()).collect(),
            Kind::Switch => vec![ekcad_core::object::Value::On(false), ekcad_core::object::Value::On(true)],
            _ => vec![],
        };
        for v in values {
            let mut c = c.clone();
            c.style.set(&s.key, v.clone()).unwrap();
            all.push((format!("{} {v:?}", s.key), c));
        }
    }
    for p in &m.presets {
        let mut c = c.clone();
        c.style.apply(&p.values);
        all.push((p.name.to_string(), c));
    }
    assert!(all.len() > 30);
    for (name, c) in all {
        let b = build(&c, &values(&c), None, NO).unwrap_or_else(|e| panic!("{name}: {e}"));
        for (i, p) in b.parts.iter().enumerate().filter_map(|(i, p)| Some((i, p.as_ref()?))).filter(|p| p.0 % 32 < HOUSINGS) {
            assert_eq!(solid(p).decompose().len(), 1, "{name}: piece {i} is in several parts");
        }
        // Small screws really do fall through the holes of this board, and the
        // controller needs its opening in the plate.
        let real = ["goes through a hole", "between the board and the plate"];
        let texts: Vec<_> = texts(&b).into_iter().filter(|t| !real.iter().any(|r| t.contains(r))).collect();
        assert!(texts.is_empty(), "{name}: {texts:?}");
    }
}

// ---- Stabilizers that are made with the case ----

/// A key of this many units with the holes for its stabilizer, turned like this.
fn long(n: usize, at: DVec2, units: f64, bar: f64) -> (BoardSwitch, Vec<Hole>) {
    let half = match units { u if u < 3.0 => 11.938, u if u < 6.5 => 50.0, _ => 57.15 };
    let way = DVec2::from_angle(bar.to_radians());
    let size = if way.y.abs() > 0.5 { v(1.0, units) } else { v(units, 1.0) };
    let hole = |x: f64, y: f64, size: f64| Hole { at: at + way.rotate(v(x, y)), size, kind: HoleKind::Other };
    let holes = [-half, half].into_iter().flat_map(|x| [hole(x, -8.24, 4.0), hole(x, 7.0, 3.05)]).collect();
    (BoardSwitch { stabilizer: Some(half), bar: Some(bar), raw_turn: bar, ..switch(n, at, size) }, holes)
}
fn with_long(name: &str, size: DVec2, keys: &[(DVec2, f64, f64)]) -> Board {
    let mut b = Board { name: name.into(), outline: rect(DVec2::ZERO, size), thickness: 1.6, sure: true, ..Default::default() };
    let corner = size / 2.0 - 5.0;
    b.holes = [v(-1.0, -1.0), v(1.0, -1.0), v(1.0, 1.0), v(-1.0, 1.0)].map(|k| Hole { at: corner * k, size: 4.0, kind: HoleKind::Mount }).into();
    for (i, (at, units, bar)) in keys.iter().enumerate() {
        let (s, holes) = long(i, *at, *units, *bar);
        b.switches.push(s);
        b.holes.extend(holes);
    }
    b
}
/// Wide keys in three rows and two tall ones, whose wires are on different sides.
fn stabilized() -> Board {
    let mut b = with_long("Long", v(170.0, 90.0), &[(v(0.0, -19.05), 6.25, 0.0), (v(-5.0, 0.0), 2.25, 0.0), (v(-45.0, 19.05), 2.0, 180.0), (v(66.0, 10.0), 2.0, 90.0), (v(40.0, 10.0), 2.0, 270.0)]);
    b.switches.extend([switch(20, v(-16.4, 19.05), v(1.0, 1.0)), switch(21, v(2.65, 19.05), v(1.0, 1.0))]);
    b
}
fn shells(b: &Built, slot: usize) -> usize {
    b.parts[slot].as_ref().map_or(0, |p| solid(p).decompose().len())
}
fn find<'a>(b: &'a Built, row: &str) -> &'a str {
    &b.facts.rows.iter().find(|r| r.0 == row).unwrap_or_else(|| panic!("no {row}: {:?}", b.facts.rows)).1
}
/// Everything that the second half has where the first has its own.
fn second_half(name: &str, b: &Built) {
    let pieces: Vec<_> = (32..64).filter_map(|i| Some((i, solid(b.parts[i].as_ref()?)))).collect();
    for (i, p) in &pieces {
        for (j, q) in pieces.iter().filter(|q| q.0 < *i) {
            assert!(shared(p, q) < 0.05, "{name}: pieces {i} and {j} share {:.2} mm³", shared(p, q));
        }
        let first = solid(b.parts[i - 32].as_ref().unwrap());
        assert!((first.volume() - p.volume()).abs() < first.volume() * 1e-3, "{name}: piece {i}");
    }
}

#[test]
fn stabilizers_fit_into_the_case() {
    let c = Case::new("Long".into(), stabilized());
    assert_eq!(c.style.values["stabs"], "board".into());
    for stabs in ["board", "plate"] {
        for thick in ["1.2", "1.5", "2.5", "4"] {
            let name = format!("stabs-{stabs}-{thick}");
            let c = with(c.clone(), &[("stabs", stabs), ("stabParts", "on"), ("thick", thick), ("half", "left"), ("tent", "5")]);
            let b = made(&c, None);
            assert!(texts(&b).is_empty(), "{name}: {:?}", texts(&b));
            check(&name, &c, &b);
            second_half(&name, &b);
            // The rim of a switch is on the plate, and wider than its hole.
            for s in &c.board.switches {
                let rim = block(&rect(s.at, v(15.6, 15.6)), [0.0, 1.0]);
                for i in HOUSINGS..GUIDE {
                    assert!(shared(&rim, &solid(b.parts[i].as_ref().unwrap())) < 0.05, "{name}: piece {i} touches {}", s.name);
                }
            }
            for h in [0, 32] {
                assert_eq!([HOUSINGS, SLIDERS, WIRES, GUIDE].map(|i| shells(&b, h + i)), [10, 10, 5, 0], "{name}");
                assert_eq!(shells(&b, h + 8), 1, "{name}: the plate");
            }
            assert_eq!(b.notes.iter().any(|n| n.contains("larger than for bought ones")), stabs == "board");
        }
    }
}

#[test]
fn stabilizers_work_with_every_way_to_hold_the_board() {
    for hold in ["posts", "lip", "top", "gasket"] {
        for stabs in ["board", "plate"] {
            let c = with(Case::new("Long".into(), stabilized()), &[("hold", hold), ("lip", "7"), ("stabs", stabs), ("stabParts", "on"), ("split", "always")]);
            let b = made(&c, None);
            check(&format!("stabs-{hold}-{stabs}"), &c, &b);
            assert!(texts(&b).is_empty(), "{hold} {stabs}: {:?}", texts(&b));
        }
    }
    // Without a plate they still stand on the board.
    let c = with(Case::new("Long".into(), stabilized()), &[("plate", "off"), ("stabParts", "on")]);
    let b = made(&c, None);
    check("stabs-no-plate", &c, &b);
    assert_eq!(shells(&b, HOUSINGS), 10);
}

#[test]
fn stabilizers_are_only_there_when_they_are_wanted() {
    let c = Case::new("Long".into(), stabilized());
    let none = |b: &Built| (0..SLOTS).all(|i| i % 32 < HOUSINGS || b.parts[i].is_none()) && !b.facts.rows.iter().any(|r| r.0 == "Stabilizers" || r.0.starts_with("Wire"));
    let same = |a: &Built, b: &Built| {
        for (i, (p, q)) in a.parts.iter().zip(&b.parts).enumerate() {
            assert_eq!(p.is_some(), q.is_some(), "piece {i}");
            if let (Some(p), Some(q)) = (p, q) {
                assert!(mesh(p).positions == mesh(q).positions && mesh(p).tris == mesh(q).tris, "piece {i} is different");
            }
        }
        assert_eq!((&a.facts.rows, &a.facts.clashes, &a.notes), (&b.facts.rows, &b.facts.clashes, &b.notes));
    };
    let off = made(&c, None);
    assert!(none(&off));
    // Their sizes say nothing as long as they are not made.
    same(&off, &made(&with(c.clone(), &[("stabRoom", "0.4"), ("stabWire", "1.8")]), None));
    let without = with(c.clone(), &[("stabs", "none")]);
    let on = made(&with(without.clone(), &[("stabParts", "on")]), None);
    assert!(none(&on));
    same(&made(&without, None), &on);
    // The hole for a bought one stays as it is known, and is larger for one that is made.
    let c = with(c, &[("thick", "1.5")]);
    let open = |c: &Case, y: f64| solid(made(c, None).parts[8].as_ref().unwrap()).winding_number([-50.0, -19.05 + y, -0.75]) == 0;
    assert_eq!([-8.2, 6.2, -8.4, 6.4].map(|y| open(&c, y)), [true, true, false, false]);
    let c = with(c, &[("stabParts", "on")]);
    assert_eq!([-10.2, 8.9, -10.4, 9.1].map(|y| open(&c, y)), [true, true, false, false]);
}

#[test]
fn stabilizers_lie_flat_with_one_guide() {
    let c = with(Case::new("Long".into(), stabilized()), &[("stabParts", "on"), ("show", "apart"), ("half", "right")]);
    for stabs in ["board", "plate"] {
        let b = made(&with(c.clone(), &[("stabs", stabs)]), None);
        assert_eq!([HOUSINGS, SLIDERS, WIRES, GUIDE].map(|i| shells(&b, i)), [10, 10, 0, 1]);
        assert_eq!([HOUSINGS, SLIDERS, WIRES, GUIDE].map(|i| shells(&b, i + 32)), [10, 10, 0, 0]);
        let ends = |i: usize| {
            let points = b.parts[i].as_ref().unwrap().vertices.iter().map(|v| b.spots[i].point(Vec3::from(v.position).as_dvec3()));
            points.fold([DVec3::MAX, DVec3::MIN], |[a, b], p| [a.min(p), b.max(p)])
        };
        for i in (0..SLOTS).filter(|i| b.parts[*i].is_some()) {
            let [low, high] = ends(i);
            assert!(low.z.abs() < 0.01, "piece {i} is at {}", low.z);
            // Nothing lies on something else.
            for j in (0..i).filter(|j| b.parts[*j].is_some()) {
                let [a, z] = ends(j);
                assert!(low.x > z.x || a.x > high.x || low.y > z.y || a.y > high.y, "pieces {i} and {j}");
            }
        }
        assert_eq!(find(&b, "Stabilizers"), "10 keys, 20 housings, 20 sliders");
        assert_eq!(find(&b, "Wire, 1.6 mm"), "8 × 44.9 mm, 2 × 121.1 mm");
        let screws = b.facts.rows.iter().find(|r| r.0 == "Screws for them").map(|r| r.1.as_str());
        assert_eq!(screws, (stabs == "board").then_some("20 × M2 × 5, with washers"));
    }
}

#[test]
fn the_guide_is_for_both_boards() {
    let mut b = with_long("Two", v(150.0, 50.0), &[(v(0.0, 0.0), 6.25, 0.0)]);
    let other = with_long("Two", v(150.0, 50.0), &[(v(0.0, 0.0), 2.0, 0.0)]);
    let by = v(200.0, 0.0);
    b.outline.extend(other.outline.iter().map(|l| l.iter().map(|p| *p + by).collect::<Vec<_>>()));
    b.holes.extend(other.holes.into_iter().map(|h| Hole { at: h.at + by, ..h }));
    b.switches.extend(other.switches.into_iter().map(|s| BoardSwitch { at: s.at + by, ..s }));
    let c = with(Case::new("Two".into(), b), &[("stabParts", "on"), ("show", "apart"), ("split", "always")]);
    let b = made(&c, None);
    assert_eq!([HOUSINGS, GUIDE, HOUSINGS + 32, GUIDE + 32].map(|i| shells(&b, i)), [2, 1, 2, 0]);
    assert_eq!(find(&b, "Wire, 1.6 mm"), "1 × 44.9 mm, 1 × 121.1 mm");
    assert_eq!(b.facts.rows.last().unwrap().0, "Split into");
    // Both lengths are in it, so it is not the one for the long wire alone.
    let alone = made(&with(Case::new("One".into(), with_long("One", v(150.0, 50.0), &[(v(0.0, 0.0), 6.25, 0.0)])), &[("stabParts", "on"), ("show", "apart")]), None);
    let volume = |b: &Built| solid(b.parts[GUIDE].as_ref().unwrap()).volume();
    assert!(volume(&alone) - volume(&b) > 20.0, "{} {}", volume(&alone), volume(&b));
}

#[test]
fn unknown_small_parts_are_told() {
    let c = Case::new("Long".into(), stabilized());
    let has = |c: &Case| made(c, None).notes.iter().any(|n| n.starts_with("The small parts of this board are not known."));
    assert!(!has(&c) && has(&with(c.clone(), &[("stabParts", "on")])));
    let mut known = with(c, &[("stabParts", "on")]);
    known.board.low = Some(vec![]);
    assert!(!has(&known));
    // Around keys without a board there is nothing to look for.
    let key = ekcad_core::keyset::Key { size: v(2.0, 1.0), ..Default::default() };
    let c = with(Case::around("Keys".into(), &[key]), &[("stabParts", "on")]);
    assert!(made(&c, None).parts[HOUSINGS].is_some() && !has(&c));
}

/// Low parts are moved together with everything else on the board.
#[test]
fn small_parts_stay_with_their_board() {
    let small = |at: DVec2| BoardPart { name: "D7".into(), what: PartKind::Other, label: "Diode".into(), at, size: v(3.0, 2.0), turn: 0.0, back: false, high: 1.2, plug: None };
    let by = v(200.0, 30.0);
    let mut b = with_long("Two", v(150.0, 50.0), &[(v(0.0, 0.0), 6.25, 0.0)]);
    let other = b.clone();
    b.outline.extend(other.outline.iter().map(|l| l.iter().map(|p| *p + by).collect::<Vec<_>>()));
    b.holes.extend(other.holes.into_iter().map(|h| Hole { at: h.at + by, ..h }));
    b.switches.extend(other.switches.into_iter().map(|s| BoardSwitch { at: s.at + by, ..s }));
    b.low = Some(vec![small(v(50.0, 0.0) + by)]);
    let c = with(Case::new("Two".into(), b), &[("stabParts", "on")]);
    let found = made(&c, None).facts.clashes;
    assert_eq!(found.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["Part D7 is under a stabilizer."]);
    assert!(found[0].at.distance(v(150.0, 15.0)) < 1.0, "{}", found[0].at);
}

#[test]
fn keys_without_holes_are_counted_on_both_boards() {
    let by = v(200.0, 0.0);
    let two = |left: Option<f64>| {
        let mut b = with_long("Two", v(150.0, 50.0), &[(v(0.0, 0.0), 6.25, 0.0)]);
        b.switches.push(BoardSwitch { stabilizer: Some(50.0), bar: left, ..switch(5, v(0.0, 19.05), v(6.25, 1.0)) });
        let mut other = with_long("Two", v(150.0, 50.0), &[(v(0.0, 0.0), 2.0, 0.0)]);
        other.switches[0].bar = None;
        b.outline.extend(other.outline.iter().map(|l| l.iter().map(|p| *p + by).collect::<Vec<_>>()));
        b.switches.extend(other.switches.into_iter().map(|s| BoardSwitch { at: s.at + by, ..s }));
        let c = with(Case::new("Two".into(), b), &[("stabParts", "on"), ("hold", "lip")]);
        assert_eq!(c.style.values["stabs"], "board".into());
        let b = made(&c, None);
        assert!(b.parts[HOUSINGS].is_some() && b.parts[HOUSINGS + 32].is_none());
        b.notes.into_iter().filter(|n| n.contains("no holes for the stabilizers")).collect::<Vec<_>>()
    };
    let one = two(Some(0.0));
    assert!(one.len() == 1 && one[0].contains("of one long key.") && one[0].contains("No parts are made"), "{one:?}");
    let both = two(None);
    assert!(both.len() == 1 && both[0].contains("of 2 long keys."), "{both:?}");
    // The second half that is a copy does not count again.
    let mut b = stabilized();
    b.switches[0].bar = None;
    let b = made(&with(Case::new("Half".into(), b), &[("stabParts", "on"), ("half", "left")]), None);
    assert!(b.notes.iter().any(|n| n.contains("of one long key.")), "{:?}", b.notes);
}

/// The groove for the wire of a long key does not keep the plate from being split.
#[test]
fn a_plate_is_split_across_a_long_wire() {
    for x in (-6..=6).map(|i| i as f64 * 5.0) {
        let (mut s, holes) = long(0, v(x, 0.0), 8.0, 0.0);
        // Its stems are further apart than those of 7 units.
        let holes = holes.into_iter().map(|h| Hole { at: h.at + v((h.at.x - x).signum() * 9.525, 0.0), ..h }).collect();
        s.stabilizer = Some(66.675);
        let b = Board { name: "Space".into(), outline: rect(DVec2::ZERO, v(290.0, 60.0)), thickness: 1.6, holes, switches: vec![s], sure: true, ..Default::default() };
        let c = with(Case::new("Space".into(), b), &[("hold", "lip"), ("stabParts", "on")]);
        let b = made(&c, None);
        assert!(b.parts[8].is_some() && b.parts[9].is_some(), "{x}");
        check(&format!("space-{x}"), &c, &b);
    }
}

#[test]
fn stabilizers_without_a_place_are_told() {
    let has = |b: &Built, t: &str| b.notes.iter().filter(|n| n.contains(t)).count() == 1;
    // Keys without a board, whose wires can only be guessed.
    let mut bare = stabilized();
    bare.switches.iter_mut().for_each(|s| s.bar = None);
    let c = with(Case::new("Bare".into(), bare), &[("stabParts", "on")]);
    assert_eq!(c.style.values["stabs"], "plate".into());
    let b = made(&c, None);
    check("stabs-bare", &c, &b);
    assert_eq!(shells(&b, HOUSINGS), 10);
    let b = made(&with(c.clone(), &[("stabs", "board")]), None);
    assert!(b.parts[HOUSINGS].is_none() && has(&b, "No parts are made for them."), "{:?}", b.notes);
    let b = made(&with(c.clone(), &[("plate", "off")]), None);
    assert!(b.parts[HOUSINGS].is_none() && has(&b, "Without a plate there is nothing to clip"), "{:?}", b.notes);
    let mut choc = c;
    choc.board.switches.iter_mut().for_each(|s| s.kind = SwitchKind::Choc);
    let b = made(&choc, None);
    assert!(b.parts[HOUSINGS].is_none() && has(&b, "only made for MX switches"), "{:?}", b.notes);
}

#[test]
fn what_stabilizers_touch_is_told() {
    let size = v(110.0, 90.0);
    let told = |c: &Case, caps: &[ekcad_core::case::Cap]| {
        let c = with(c.clone(), &[("stabParts", "on")]);
        let b = build(&c, &values(&c), None, caps).unwrap();
        texts(&b).into_iter().map(String::from).collect::<Vec<_>>()
    };
    let case = |keys: &[(DVec2, f64, f64)]| Case::new("Touch".into(), with_long("Touch", size, keys));
    let one = |c: &Case, caps: &[ekcad_core::case::Cap], text: &str| assert_eq!(told(c, caps), [text]);
    let key = (DVec2::ZERO, 2.0, 0.0);
    let plain = case(&[key]);
    assert_eq!(told(&plain, NO), Vec::<String>::new());

    // Two rows as they usually are, right above each other, and with their wires together.
    let row = v(0.0, 19.05);
    assert_eq!(told(&case(&[key, (row + v(4.8, 0.0), 2.0, 0.0)]), NO), Vec::<String>::new());
    let two = "The stabilizers of two keys touch each other.";
    let above = case(&[key, (row, 2.0, 0.0)]);
    let found = told(&above, NO);
    assert!(!found.is_empty() && found.iter().all(|t| t == two), "{found:?}");
    assert_eq!(told(&with(above, &[("stabs", "plate")]), NO), Vec::<String>::new());
    let facing = with(case(&[key, (-row, 2.0, 180.0)]), &[("stabs", "plate")]);
    assert!(told(&facing, NO).iter().any(|t| t == two));

    let mut c = plain.clone();
    c.board.switches.push(switch(9, v(11.9, 15.0), v(1.0, 1.0)));
    one(&c, NO, "A stabilizer touches a switch.");

    let part = |at: DVec2, back: bool| {
        let mut c = case(&[(DVec2::ZERO, 6.25, 0.0)]);
        c.board.outline = rect(DVec2::ZERO, v(150.0, 90.0));
        c.posts.clear();
        c.board.parts.push(BoardPart { name: "D7".into(), what: PartKind::Other, label: "Diode".into(), at, size: v(3.0, 2.0), turn: 0.0, back, high: 1.5, plug: None });
        with(c, &[("hold", "lip")])
    };
    one(&part(v(50.0, 0.0), false), NO, "Part D7 is under a stabilizer.");
    one(&part(v(20.0, -8.0), false), NO, "Part D7 is under the wire of a stabilizer.");
    one(&part(v(50.0, 7.0), true), NO, "Part D7 touches the screw of a stabilizer.");
    assert_eq!(told(&part(v(20.0, -8.0), true), NO), Vec::<String>::new());
    // Parts too low for the plate or a post are still in the way of these.
    let low = |at: DVec2, back: bool, high: f64| {
        let mut c = part(at, back);
        let mut p = c.board.parts.pop().unwrap();
        p.high = high;
        c.board.low = Some(vec![p]);
        c
    };
    one(&low(v(50.0, 0.0), false, 0.5), NO, "Part D7 is under a stabilizer.");
    one(&with(low(v(50.0, 0.0), false, 0.5), &[("stabs", "plate")]), NO, "Part D7 is under a stabilizer.");
    one(&low(v(20.0, -8.0), false, 1.2), NO, "Part D7 is under the wire of a stabilizer.");
    assert_eq!(told(&low(v(20.0, -8.0), false, 0.5), NO), Vec::<String>::new());
    one(&low(v(50.0, 7.0), true, 1.2), NO, "Part D7 touches the screw of a stabilizer.");
    assert_eq!(told(&with(low(v(50.0, 7.0), true, 1.2), &[("stabs", "plate")]), NO), Vec::<String>::new());
    // Nothing is said about them while no stabilizers are made.
    assert!(texts(&made(&low(v(50.0, 0.0), false, 1.2), None)).is_empty());

    let mut c = plain.clone();
    c.posts[0].at = v(11.938, 11.5);
    c.posts[0].hole = 0.0;
    one(&c, NO, "A post touches the screw of a stabilizer.");
    let level = with(plain.clone(), &[("hold", "lip"), ("tilt", "0")]);
    one(&with(level.clone(), &[("under", "2.4")]), NO, "The screws of the stabilizers need 2.6 mm under the board. The space there is 2.4 mm.");
    assert_eq!(told(&with(level, &[("under", "2.7")]), NO), Vec::<String>::new());

    let cap = |rim: f64| [ekcad_core::case::Cap { at: DVec2::ZERO, shape: rect(DVec2::ZERO, v(37.0, 18.0)), rim }];
    one(&plain, &cap(3.0), "A pressed cap touches the housing of a stabilizer. Clip the stabilizers into the plate instead.");
    assert_eq!(told(&plain, &cap(2.0)), Vec::<String>::new());
    assert_eq!(told(&with(plain.clone(), &[("stabs", "plate")]), &cap(3.0)), Vec::<String>::new());

    let mut c = with(plain.clone(), &[("hold", "lip")]);
    c.board.outline = rect(v(0.0, 35.5), v(110.0, 90.0));
    one(&c, NO, "A stabilizer reaches past the edge of the board.");
}

#[test]
fn no_thin_strip_is_left_beside_a_stabilizer() {
    // The edge of the plate is 10.6 mm in front of the key, the opening ends at 10.3.
    let mut c = Case::new("Edge".into(), with_long("Edge", v(110.0, 90.0), &[(DVec2::ZERO, 2.0, 0.0)]));
    c.board.outline = rect(v(0.0, 34.5), v(110.0, 90.0));
    let c = with(c, &[("stabParts", "on")]);
    let plate = |c: &Case| solid(made(c, None).parts[8].as_ref().unwrap());
    let at = [11.938, -10.45, -0.5];
    assert_eq!(plate(&c).winding_number(at), 0);
    assert_eq!(plate(&with(c, &[("stabParts", "off")])).winding_number(at), 1);
}
