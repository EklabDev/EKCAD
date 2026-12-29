//! Models of molecules that are made up here by formula.

use ekcad_core::chem::{Atom, Chem, Fold, Group, Run, Sort, Source, Unit, UnitKind};
use ekcad_core::geom::Part;
use ekcad_core::mesh::{TriMesh, ray_triangle};
use ekcad_core::molecule::{DATA, MAKER, MOST_BALLS, OFF, facts, first_look, model};
use ekcad_core::object::{MAKERS, Object, Value};
use ekcad_core::repair::thin_walls;
use glam::{Quat, Vec3};
use std::collections::{HashMap, HashSet};

const STYLES: [&str; 6] = ["balls", "sticks", "spheres", "tube", "ribbon", "surface"];

/// Adds a group of atoms to the last unit, and tells where its atoms start.
fn add(chem: &mut Chem, name: &str, sort: Sort, atoms: &[(&str, u8, Vec3)]) -> u32 {
    let start = chem.atoms.len() as u32;
    let group = chem.groups.len() as u32;
    chem.groups.push(Group { name: name.into(), number: group as i32 + 1, unit: chem.units.len() as u32 - 1, sort });
    chem.atoms.extend(atoms.iter().map(|(n, e, p)| Atom { at: *p, element: *e, name: n.to_string(), group }));
    start
}
fn unit(chem: &mut Chem, key: &str, kind: UnitKind) {
    chem.units.push(Unit { key: key.into(), shown: format!("Chain {key}"), kind });
}
/// Around the z axis, with the angle in degrees.
fn round(r: f32, angle: f32, z: f32) -> Vec3 {
    let a = angle.to_radians();
    Vec3::new(r * a.cos(), r * a.sin(), z)
}

fn residue(chem: &mut Chem, last: &mut Option<u32>, p: [Vec3; 5]) {
    let s = add(chem, "ALA", Sort::Amino, &[("N", 7, p[0]), ("CA", 6, p[1]), ("C", 6, p[2]), ("O", 8, p[3]), ("CB", 6, p[4])]);
    chem.bonds.extend([[s, s + 1], [s + 1, s + 2], [s + 2, s + 3], [s + 1, s + 4]]);
    if let Some(l) = *last {
        chem.bonds.push([l + 2, s]);
    }
    *last = Some(s);
}
/// An ideal helix: 3.6 links for each turn, and 1.5 Å up for each link.
fn coil(chem: &mut Chem, key: &str, n: usize, at: Vec3) {
    unit(chem, key, UnitKind::Protein);
    let from = chem.groups.len() as u32;
    let mut last = None;
    for i in 0..n {
        let (a, z) = (i as f32 * 100.0, i as f32 * 1.5);
        residue(chem, &mut last, [round(1.55, a - 28.0, z - 0.9), round(2.29, a, z), round(1.66, a + 26.0, z + 1.1), round(2.0, a + 22.0, z + 2.3), round(3.3, a - 20.0, z - 0.7)].map(|p| p + at));
    }
    chem.runs.push(Run { from: from + 1, to: from + n as u32 - 2, fold: Fold::Helix });
}
fn helix(n: usize) -> Chem {
    let mut c = Chem { source: Source::Entry, id: "1abc".into(), title: "A helix".into(), ..Default::default() };
    coil(&mut c, "A", n, Vec3::ZERO);
    c
}
/// Two helices that do not touch.
fn far() -> Chem {
    let mut c = helix(18);
    coil(&mut c, "B", 18, Vec3::new(30.0, 0.0, 0.0));
    c
}
/// Two strands side by side, the second one going back, with a turn between them.
fn sheet() -> Chem {
    let mut c = Chem::default();
    unit(&mut c, "A", UnitKind::Protein);
    let mut last = None;
    let mut line: Vec<(Vec3, f32)> = (0..9).map(|i| (Vec3::new(0.0, if i % 2 == 0 { 0.9 } else { -0.9 }, i as f32 * 3.3), if i % 2 == 0 { 1.0 } else { -1.0 })).collect();
    line.extend([(Vec3::new(0.6, 1.5, 29.5), 1.0), (Vec3::new(4.2, 1.5, 29.8), 1.0)]);
    line.extend((0..9).map(|i| (Vec3::new(4.8, if i % 2 == 0 { -0.9 } else { 0.9 }, (8 - i) as f32 * 3.3), if i % 2 == 0 { 1.0 } else { -1.0 })));
    for (i, (p, side)) in line.iter().enumerate() {
        let way = (line[(i + 1).min(line.len() - 1)].0 - line[i.saturating_sub(1)].0).normalize();
        let c1 = *p + way * 1.3;
        residue(&mut c, &mut last, [*p - way * 1.2, *p, c1, c1 + Vec3::X * *side * 1.2, *p + Vec3::Y * p.y.signum() * 1.5]);
    }
    c.runs = vec![Run { from: 0, to: 8, fold: Fold::Strand }, Run { from: 11, to: 19, fold: Fold::Strand }];
    c
}
/// Two strands of DNA around each other, ten pairs for each turn.
fn duplex(n: usize) -> Chem {
    let mut c = Chem { source: Source::Entry, id: "1xyz".into(), ..Default::default() };
    for (strand, key) in ["A", "B"].into_iter().enumerate() {
        unit(&mut c, key, UnitKind::Nucleic);
        let mut last: Option<u32> = None;
        for i in 0..n {
            let k = if strand == 0 { i } else { n - 1 - i };
            // The second strand is the first one turned around the x axis.
            let at = |r: f32, a: f32, z: f32| if strand == 0 { round(r, a - 36.0 * k as f32, z - 3.38 * k as f32) } else { round(r, -a - 36.0 * k as f32, -z - 3.38 * k as f32) };
            let large = (k + strand) % 2 == 0;
            let mut list = vec![("P", 15, at(8.9, 95.0, 2.0)), ("O5'", 8, at(7.8, 88.0, 1.6)), ("C5'", 6, at(7.7, 78.0, 1.9)), ("C4'", 6, at(7.6, 70.0, 0.9)), ("C3'", 6, at(8.2, 65.0, -0.3)), ("O3'", 8, at(8.9, 66.0, -1.2)), ("C1'", 6, at(5.9, 64.0, 0.4))];
            if large {
                list.extend([("N9", 7, at(4.6, 58.0, 0.2)), ("C4", 6, at(3.4, 50.0, 0.1)), ("N1", 7, at(0.8, 95.0, 0.0))]);
            } else {
                list.extend([("N1", 7, at(4.6, 58.0, 0.2)), ("C2", 6, at(3.4, 50.0, 0.1)), ("N3", 7, at(2.2, 60.0, 0.0))]);
            }
            let s = add(&mut c, if large { "DG" } else { "DC" }, Sort::Nucleic, &list);
            c.bonds.extend([[0, 1], [1, 2], [2, 3], [3, 4], [4, 5], [3, 6], [6, 7], [7, 8], [8, 9]].map(|b| b.map(|a| a + s)));
            if let Some(l) = last {
                c.bonds.push([l + 5, s]);
            }
            last = Some(s);
        }
    }
    c.bonds.sort();
    c.rungs = (0..n as u32).map(|i| [i, 2 * n as u32 - 1 - i]).collect();
    c
}
/// A ring of six carbons with a hydrogen each, and one oxygen that sticks out.
fn small() -> Chem {
    let mut c = Chem { source: Source::Compound, id: "996".into(), title: "Phenol".into(), ..Default::default() };
    unit(&mut c, "A", UnitKind::Small);
    let mut list: Vec<(&str, u8, Vec3)> = (0..6).map(|i| ("", 6, round(1.39, i as f32 * 60.0, 0.0))).collect();
    list.extend((1..6).map(|i| ("", 1, round(2.47, i as f32 * 60.0, 0.0))));
    list.extend([("", 8, round(2.75, 0.0, 0.0)), ("", 1, Vec3::new(3.1, 0.9, 0.0))]);
    add(&mut c, "", Sort::Other, &list);
    c.bonds = (0..5).map(|i| [i, i + 1]).chain([[0, 5]]).chain((1..6).map(|i| [i, i + 5])).chain([[0, 11], [11, 12]]).collect();
    c
}
/// A helix that holds a small ring by a metal atom.
fn holding() -> Chem {
    let mut c = helix(18);
    unit(&mut c, "L", UnitKind::Ligand);
    let middle = c.atoms[8 * 5 + 4].at + Vec3::new(0.0, 0.0, 0.0);
    let out = Vec3::new(middle.x, middle.y, 0.0).normalize();
    let turn = Quat::from_rotation_arc(Vec3::X, out);
    let list: Vec<(&str, u8, Vec3)> = [("FE", 26, Vec3::ZERO)].into_iter().chain((0..6).map(|i| ("", if i % 3 == 0 { 7 } else { 6 }, round(2.0, i as f32 * 60.0, 0.0)))).map(|(n, e, p)| (n, e, middle + out * 4.0 + turn * p)).collect();
    let s = add(&mut c, "HEM", Sort::Other, &list);
    c.bonds.extend((0..6).map(|i| [s + 1 + i, s + 1 + (i + 1) % 6]).map(|[a, b]| [a.min(b), a.max(b)]));
    c.bonds.extend([[s, s + 1], [s, s + 4], [8 * 5 + 4, s]]);
    c
}
fn single() -> Chem {
    let mut c = Chem::default();
    unit(&mut c, "A", UnitKind::Ion);
    add(&mut c, "NA", Sort::Other, &[("NA", 11, Vec3::new(5.0, 6.0, 7.0))]);
    c
}

fn make(chem: &Chem, o: &Object) -> Result<(Part, Vec<String>), String> {
    let numbers: Vec<f64> = o.formulas().iter().map(|f| f.parse().unwrap()).collect();
    model(chem, &o.given(&numbers, None).unwrap())
}

/// The molecule with its first settings, and these on top.
fn styled(chem: &Chem, set: &[(&str, &str)]) -> Object {
    let mut o = Object::new(MAKER).unwrap();
    o.apply(&first_look(chem));
    for (k, v) in set {
        o.set(k, match *v { "on" => Value::On(true), "off" => Value::On(false), v => v.into() }).unwrap();
    }
    o
}
fn built(chem: &Chem, set: &[(&str, &str)]) -> (TriMesh, Vec<String>) {
    let (part, notes) = make(chem, &styled(chem, set)).unwrap();
    (part.trimesh().unwrap(), notes)
}
/// How many closed skins there are. A hollow has one of its own.
fn skins(m: &TriMesh) -> usize {
    let mut ids = HashMap::new();
    let id: Vec<usize> = m.positions.iter().map(|p| { let n = ids.len(); *ids.entry(p.to_array().map(|v| (v + 0.0).to_bits())).or_insert(n) }).collect();
    let mut up: Vec<usize> = (0..ids.len()).collect();
    fn top(up: &mut [usize], mut i: usize) -> usize {
        while up[i] != i { up[i] = up[up[i]]; i = up[i]; }
        i
    }
    for t in &m.tris {
        for k in 1..3 {
            let (a, b) = (top(&mut up, id[t[0] as usize]), top(&mut up, id[t[k] as usize]));
            up[a] = b;
        }
    }
    (0..up.len()).filter(|i| up[*i] == *i).count()
}
fn center_of_mass(m: &TriMesh) -> Vec3 {
    let (mut sum, mut all) = (glam::DVec3::ZERO, 0.0);
    for t in &m.tris {
        let [a, b, c] = t.map(|i| m.positions[i as usize].as_dvec3());
        let v = a.dot(b.cross(c));
        sum += (a + b + c) / 4.0 * v;
        all += v;
    }
    (sum / all).as_vec3()
}
fn hits(m: &TriMesh, from: Vec3, way: Vec3) -> usize {
    m.tris.iter().filter(|t| {
        let [a, b, c] = t.map(|i| m.positions[i as usize]);
        ray_triangle(from, way, a, b, c).is_some()
    }).count()
}

#[test]
fn every_style_makes_one_closed_body_of_the_right_size() {
    for (name, chem) in [("helix", helix(18)), ("sheet", sheet()), ("duplex", duplex(12)), ("far", far()), ("small", small()), ("holding", holding()), ("single", single())] {
        for style in STYLES {
            for size in ["18", "150"] {
                let what = format!("{name} as {style} at {size}");
                let (m, _) = built(&chem, &[("style", style), ("size", size), ("loop", "off")]);
                assert!(m.is_watertight(), "{what}");
                assert!(m.volume() > 1.0, "{what}");
                assert_eq!(skins(&m), 1, "{what}");
                let (b, size) = (m.bounds(), size.parse::<f32>().unwrap());
                assert!((b.size().max_element() / size - 1.0).abs() < 0.011, "{what}: {:?}", b.size());
                assert!(b.min.z.abs() < 1e-3 && b.center().truncate().length() < 1e-3, "{what}");
                let (m, _) = built(&chem, &[("style", style), ("size", &size.to_string()), ("loop", "on")]);
                assert!(m.is_watertight() && skins(&m) == 1, "{what}, with a loop");
                assert!(m.bounds().min.z.abs() < 1e-3);
            }
        }
    }
}

#[test]
fn every_preset_fits_every_molecule() {
    for chem in [helix(18), duplex(12), small(), sheet()] {
        for p in &MAKERS.iter().find(|m| m.key == MAKER).unwrap().presets {
            let mut o = styled(&chem, &[]);
            o.apply(&p.values);
            let (part, _) = make(&chem, &o).unwrap();
            let m = part.trimesh().unwrap();
            assert!(m.is_watertight() && skins(&m) == 1, "{}", p.name);
            if p.values["colorBy"] == "one".into() {
                assert_eq!(m.colors.iter().collect::<HashSet<_>>().len(), 1);
            }
        }
    }
}

#[test]
fn nothing_is_thinner_than_promised() {
    for chem in [helix(18), sheet(), duplex(12), small()] {
        for style in ["balls", "sticks", "spheres", "tube", "ribbon"] {
            let (m, _) = built(&chem, &[("style", style), ("size", "25"), ("least", "1.2")]);
            let (share, _) = thin_walls(&m, 1.2);
            assert!(share < 0.004, "{style}: {share}");
        }
    }
}

#[test]
fn it_is_turned_but_never_mirrored() {
    // Four different neighbors in four directions, which is different from its mirror image.
    let mut c = Chem::default();
    unit(&mut c, "A", UnitKind::Small);
    let dirs = [Vec3::new(1.0, 1.0, 1.0), Vec3::new(1.0, -1.0, -1.0), Vec3::new(-1.0, 1.0, -1.0), Vec3::new(-1.0, -1.0, 1.0)];
    let list: Vec<(&str, u8, Vec3)> = [("", 6, Vec3::ZERO)].into_iter().chain([7, 8, 16, 17].into_iter().zip(dirs).zip([1.0, 1.1, 1.3, 1.5]).map(|((e, d), l)| ("", e, d * l))).collect();
    add(&mut c, "", Sort::Other, &list);
    c.bonds = (1..5).map(|i| [0, i]).collect();
    for pose in ["tall", "lying", "file"] {
        for turn in ["0", "70", "-200"] {
            let (m, _) = built(&c, &[("pose", pose), ("turn", turn), ("loop", "off")]);
            let middle = |color: u8| {
                let c = ekcad_core::color::rgba(color);
                let of: Vec<Vec3> = m.positions.iter().zip(&m.colors).filter(|p| *p.1 == c).map(|p| *p.0).collect();
                of.iter().sum::<Vec3>() / of.len() as f32
            };
            let [n, o, s, cl] = [3, 1, 2, 4].map(middle);
            assert!((n - cl).cross(o - cl).dot(s - cl) * (dirs[0] - dirs[3]).cross(dirs[1] - dirs[3]).dot(dirs[2] - dirs[3]) > 0.0, "{pose} {turn}");
            let b = m.bounds().size();
            if pose == "tall" { assert!(b.z >= b.x * 0.9 && b.z >= b.y * 0.9) }
        }
    }
}

#[test]
fn loose_parts_get_struts() {
    let (m, notes) = built(&far(), &[("struts", "off"), ("loop", "off")]);
    assert_eq!(skins(&m), 2);
    assert!(notes.iter().any(|n| n.contains("2 separate pieces")), "{notes:?}");
    // Two long parts that hung on one strut could swing.
    let (m, notes) = built(&far(), &[("loop", "off")]);
    assert_eq!(skins(&m), 1);
    assert!(notes.iter().any(|n| n.contains("3 struts")), "{notes:?}");
    let (_, notes) = built(&helix(18), &[]);
    assert!(!notes.iter().any(|n| n.contains("strut")), "{notes:?}");
}

#[test]
fn the_loop_is_open_and_straight_above_the_middle() {
    for chem in [helix(18), duplex(12), single(), holding(), far()] {
        for turn in 0..8 {
            for style in ["spheres", "ribbon"] {
                let (hole, wire) = (4.0f32, 1.4f32);
                let angle = (turn * 45) as f32;
                let (m, _) = built(&chem, &[("style", style), ("loopTurn", &angle.to_string()), ("colorBy", "chain")]);
                let c = center_of_mass(&m);
                // The ring is the only part that is this high.
                let top = m.bounds().max.z - wire - hole / 2.0;
                if m.bounds().size().z < 42.0 { continue }
                let (sin, cos) = angle.to_radians().sin_cos();
                let (along, through) = (Vec3::new(cos, sin, 0.0), Vec3::new(-sin, cos, 0.0));
                for i in 0..40 {
                    let (r, a) = (hole / 2.0 * 0.93 * (i as f32 / 40.0).sqrt(), i as f32 * 2.4);
                    let p = Vec3::new(c.x, c.y, top) + along * r * a.cos() + Vec3::Z * r * a.sin();
                    assert_eq!(hits(&m, p - through * 100.0, through), 0, "{style} {angle}: {i}");
                }
                // And there is a wire around it.
                assert!(hits(&m, Vec3::new(c.x, c.y, top + hole / 2.0 + wire / 2.0) + along * 0.037 - through * 100.0, through) >= 2);
            }
        }
    }
}

#[test]
fn the_loop_holds_on_to_a_flat_ring() {
    let mut flat = Chem::default();
    unit(&mut flat, "A", UnitKind::Small);
    let list: Vec<(&str, u8, Vec3)> = (0..6).map(|i| ("", 6, round(1.39, i as f32 * 60.0, 0.0))).collect();
    add(&mut flat, "", Sort::Other, &list);
    flat.bonds = (0..5).map(|i| [i, i + 1]).chain([[0, 5]]).collect();
    for (style, stick, wire, size) in [("sticks", "0.3", "1.4", "22"), ("balls", "1", "3", "25"), ("balls", "1", "3", "40")] {
        for turn in 0..12 {
            for pose in ["lying", "file"] {
                let angle = (turn * 15) as f32;
                let set = [("style", style), ("stick", stick), ("wire", wire), ("pose", pose), ("loopTurn", &angle.to_string()), ("size", size)];
                let (m, _) = built(&flat, &set);
                assert_eq!(skins(&m), 1, "{set:?}");
                // And the opening is free.
                let top = m.bounds().max.z - wire.parse::<f32>().unwrap() - 2.0;
                let (sin, cos) = angle.to_radians().sin_cos();
                let c = center_of_mass(&m);
                assert_eq!(hits(&m, Vec3::new(c.x, c.y, top) - Vec3::new(-sin, cos, 0.0) * 100.0, Vec3::new(-sin, cos, 0.0)), 0, "{set:?}");
            }
        }
    }
}

#[test]
fn the_turns_of_a_helix_stay_apart() {
    let (m, notes) = built(&helix(18), &[("pose", "file"), ("loop", "off"), ("size", "25"), ("struts", "off")]);
    assert_eq!(notes.len(), 1, "{notes:?}");
    // Up along the wall of the helix, there is a gap after each turn.
    let c = m.bounds().center();
    let r = 2.29 * 25.0 / 28.0;
    let crossed = (0..8).map(|i| { let a = i as f32 * 0.785 + 0.1; hits(&m, Vec3::new(c.x + r * a.cos(), c.y + r * a.sin(), -5.0), Vec3::Z) }).max().unwrap();
    assert!(crossed >= 8, "{crossed}");
    // At a size where they cannot, it says so.
    let (_, notes) = built(&helix(40), &[("size", "12")]);
    assert!(notes.iter().any(|n| n.contains("run into each other") && n.contains("at least")), "{notes:?}");
}

#[test]
fn rungs_hold_the_strands_of_dna() {
    for style in ["tube", "ribbon"] {
        let (m, notes) = built(&duplex(12), &[("style", style), ("struts", "off"), ("loop", "off")]);
        assert_eq!(skins(&m), 1, "{style}: {notes:?}");
        // Without the middle ones there is a lot less of it.
        let mut few = duplex(12);
        few.rungs.truncate(2);
        few.atoms.retain(|a| !a.name.starts_with(['N', 'C']) || a.name.ends_with('\''));
        few.bonds.clear();
        let (less, _) = built(&few, &[("style", style), ("struts", "off"), ("loop", "off")]);
        assert!(less.volume() < m.volume() * 0.9);
        // One strand alone keeps its half of the rungs.
        let (one, _) = built(&duplex(12), &[("style", style), ("struts", "off"), ("loop", "off"), (OFF, "B")]);
        assert_eq!(skins(&one), 1);
        assert!(one.is_watertight());
    }
}

#[test]
fn a_ligand_hangs_on_its_bond() {
    for style in ["tube", "ribbon"] {
        let (m, _) = built(&holding(), &[("style", style), ("struts", "off"), ("loop", "off")]);
        assert_eq!(skins(&m), 1, "{style}");
        let (m, _) = built(&holding(), &[("style", style), ("struts", "off"), ("loop", "off"), ("sides", "on")]);
        assert_eq!(skins(&m), 1, "{style} with side chains");
    }
}

#[test]
fn colors_say_what_is_what() {
    let colors = |chem: &Chem, by: &str, style: &str| built(chem, &[("colorBy", by), ("style", style), ("loop", "off")]).0.colors.into_iter().map(ekcad_core::color::nearest).collect::<HashSet<u8>>();
    // Carbon black, hydrogen white and oxygen red.
    for style in ["balls", "sticks", "spheres", "surface"] {
        assert_eq!(colors(&small(), "element", style), HashSet::from([0, 6, 1]), "{style}");
    }
    assert_eq!(colors(&duplex(6), "chain", "ribbon"), HashSet::from([3, 1]));
    assert_eq!(colors(&small(), "one", "balls"), HashSet::from([0]));
}

#[test]
fn a_surface_has_no_hollow_inside() {
    let mut c = Chem::default();
    unit(&mut c, "A", UnitKind::Small);
    let list: Vec<(&str, u8, Vec3)> = (0..200).map(|i| {
        let z: f32 = 1.0 - (i as f32 + 0.5) / 100.0;
        let a = i as f32 * 2.399_963;
        ("", 6, Vec3::new((1.0 - z * z).sqrt() * a.cos(), (1.0 - z * z).sqrt() * a.sin(), z) * 8.0)
    }).collect();
    add(&mut c, "", Sort::Other, &list);
    let (m, _) = built(&c, &[("style", "surface"), ("loop", "off"), ("size", "40")]);
    assert_eq!(skins(&m), 1);
    let ball = 4.0 / 3.0 * std::f64::consts::PI * 20f64.powi(3);
    assert!(m.volume() > ball * 0.85 && m.volume() < ball, "{}", m.volume());
}

#[test]
fn large_ones_are_refused_with_advice_and_start_with_a_style_that_works() {
    let mut c = Chem::default();
    unit(&mut c, "A", UnitKind::Small);
    let list: Vec<(&str, u8, Vec3)> = (0..MOST_BALLS as i32 + 1).map(|i| ("", 6, Vec3::new((i % 20) as f32, (i / 20 % 20) as f32, (i / 400) as f32) * 2.0)).collect();
    add(&mut c, "", Sort::Other, &list);
    let e = make(&c, &styled(&c, &[("style", "balls")])).err().unwrap();
    assert!(e.contains("6,001 atoms") && e.contains("6,000") && e.contains("surface"), "{e}");
    assert!(make(&c, &styled(&c, &[])).is_ok());
    // A chain far too long for a ribbon.
    let e = make(&helix(8_100), &styled(&helix(8_100), &[("style", "ribbon")])).err().unwrap();
    assert!(e.contains("8,100") && e.contains("surface"), "{e}");
    assert!(make(&helix(8_100), &styled(&helix(8_100), &[])).is_ok());
    // Parts that are thicker than the whole.
    let e = make(&small(), &styled(&small(), &[("size", "5"), ("least", "5")])).err().unwrap();
    assert!(e.contains("does not fit"), "{e}");
}

#[test]
fn odd_molecules_still_give_a_body() {
    let mut all = vec![];
    // Only one hydrogen, two atoms at one place, atoms very far apart, and a chain without its middle atoms.
    for list in [vec![1], vec![6, 6], vec![1, 1]] {
        let mut c = Chem::default();
        unit(&mut c, "A", UnitKind::Small);
        let atoms: Vec<(&str, u8, Vec3)> = list.iter().map(|e| ("", *e, Vec3::ONE)).collect();
        add(&mut c, "", Sort::Other, &atoms);
        if list.len() > 1 { c.bonds = vec![[0, 1]] }
        all.push(c);
    }
    let mut c = single();
    unit(&mut c, "B", UnitKind::Ion);
    add(&mut c, "NA", Sort::Other, &[("NA", 11, Vec3::splat(9_000.0))]);
    all.push(c);
    let mut c = helix(12);
    c.atoms.iter_mut().filter(|a| a.name == "CA").for_each(|a| a.name = "CX".into());
    all.push(c);
    // Only the middle atoms, as in old files, with a gap.
    let mut c = helix(20);
    c.bonds.clear();
    c.atoms.retain(|a| a.name == "CA" && !(8..12).contains(&a.group));
    all.push(c);
    for (i, c) in all.iter().enumerate() {
        for style in STYLES {
            let (m, notes) = built(c, &[("style", style)]);
            assert!(m.is_watertight() && skins(&m) == 1, "{i} as {style}");
            assert!(i != 5 || style != "ribbon" || notes.iter().any(|n| n.contains("a gap")), "{notes:?}");
        }
        let (part, _) = make(c, &styled(c, &[])).unwrap();
        assert!(part.trimesh().unwrap().is_watertight());
    }
}

#[test]
fn units_can_be_left_out() {
    let c = holding();
    let o = styled(&c, &[(OFF, "L")]);
    let f = facts(&c, &o);
    assert_eq!(f.units.iter().map(|u| (u.key.as_str(), u.on, u.atoms)).collect::<Vec<_>>(), [("A", true, 90), ("L", false, 7)]);
    assert!(f.rows.contains(&("Atoms".into(), "90 of 97".into())) && f.rows.contains(&("Chains".into(), "1".into())), "{:?}", f.rows);
    assert_eq!(make(&c, &o).unwrap().0.trimesh().unwrap().volume(), built(&helix(18), &[]).0.volume());
    let e = make(&c, &styled(&c, &[(OFF, "L,A")])).err().unwrap();
    assert!(e.contains("Switch on"), "{e}");
}

#[test]
fn the_right_ones_are_named() {
    let credits = |c: &Chem| facts(c, &styled(c, &[])).credits.join(" ");
    let mut c = helix(5);
    let t = credits(&c);
    assert!(t.contains("1ABC") && t.contains("doi.org/10.2210/pdb1ABC/pdb") && t.contains("CC0"), "{t}");
    c.id = "pdb_00001abc".into();
    let t = credits(&c);
    assert!(t.contains("pdb_00001abc") && !t.contains("doi"), "{t}");
    let t = credits(&small());
    assert!(t.contains("CID 996") && t.contains("may claim rights") && !t.contains("free"), "{t}");
    assert!(credits(&sheet()).is_empty());
}

#[test]
fn it_is_built_from_what_the_design_keeps() {
    let c = duplex(6);
    let mut o = styled(&c, &[]);
    let numbers: Vec<f64> = o.formulas().iter().map(|f| f.parse().unwrap()).collect();
    let bytes = c.bytes();
    let run = |o: &Object, file: Option<&[u8]>| { let g = o.given(&numbers, file).unwrap(); (g.maker.build)(&g) };
    assert!(run(&o, None).is_err());
    o.set(DATA, Value::Picture { name: "1XYZ".into(), stamp: 1 }).unwrap();
    let (parts, _) = run(&o, Some(&bytes)).unwrap();
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].trimesh().unwrap().positions, run(&o, Some(&bytes)).unwrap().0[0].trimesh().unwrap().positions, "not the same twice");
    assert!(run(&o, Some(b"nonsense")).is_err());
    // What belongs to one molecule does not go into a preset.
    assert!(!o.preset(&vec![]).contains_key(DATA) && !o.preset(&vec![]).contains_key(OFF));
}

/// How far it is through the body along a line, where that is closest to a place.
fn across(m: &TriMesh, at: Vec3, way: Vec3) -> f32 {
    let from = at - way * 200.0;
    let mut all: Vec<f32> = m.tris.iter().filter_map(|t| {
        let [a, b, c] = t.map(|i| m.positions[i as usize]);
        ray_triangle(from, way, a, b, c).map(|h| h.0 - 200.0)
    }).collect();
    all.sort_by(f32::total_cmp);
    // A ray on an edge hits twice, so only the two hits around the place count.
    let next = all.partition_point(|d| *d < 0.0);
    if next == 0 || next == all.len() { 0.0 } else { all[next] - all[next - 1] }
}

#[test]
fn balls_that_only_graze_get_a_neck() {
    // Two carbons that nothing holds together. They overlap by a hair.
    let mut c = Chem::default();
    for (key, x) in [("A", 0.0), ("B", 3.405)] {
        unit(&mut c, key, UnitKind::Ligand);
        add(&mut c, "LIG", Sort::Other, &[("C1", 6, Vec3::X * x)]);
    }
    for struts in ["on", "off"] {
        let set = [("style", "spheres"), ("pose", "file"), ("size", "18"), ("least", "0.8"), ("loop", "off"), ("struts", struts)];
        let (m, notes) = built(&c, &set);
        assert_eq!(skins(&m), 1);
        let b = m.bounds().center();
        for i in 0..12 {
            let wide = across(&m, b + Vec3::new(0.0, 0.013, 0.017), Quat::from_rotation_x(i as f32 * 0.5 + 0.01) * Vec3::Y);
            assert!((0.79..1.2).contains(&wide), "{wide}");
        }
        assert!(!notes.iter().any(|n| n.contains("strut")), "{notes:?}");
        // Where a bond holds them it stays as it is.
        let mut held = c.clone();
        held.bonds = vec![[0, 1]];
        assert!(across(&built(&held, &set).0, b + Vec3::new(0.0, 0.013, 0.017), Vec3::Y) < 0.79);
    }
}

#[test]
fn tubes_that_only_graze_get_a_neck() {
    // Two straight chains, one over the other.
    let mut c = Chem::default();
    for (key, way, off) in [("A", Vec3::Z, 0.0), ("B", Vec3::Y, 1.785)] {
        unit(&mut c, key, UnitKind::Protein);
        for i in 0..7 {
            add(&mut c, "ALA", Sort::Amino, &[("CA", 6, way * (i as f32 - 3.0) * 3.8 + Vec3::X * off)]);
        }
    }
    for style in ["tube", "ribbon"] {
        // A round ribbon is half as thick.
        let mut c = c.clone();
        if style == "ribbon" {
            c.atoms.iter_mut().filter(|a| a.at.x > 0.0).for_each(|a| a.at.x = 0.895);
        }
        let (m, notes) = built(&c, &[("style", style), ("pose", "file"), ("size", "60"), ("least", "2"), ("loop", "off"), ("struts", "off")]);
        assert_eq!(skins(&m), 1, "{style}: {notes:?}");
        let b = m.bounds().center();
        for i in 0..12 {
            let wide = across(&m, b + Vec3::new(0.0, 0.013, 0.017), Quat::from_rotation_x(i as f32 * 0.5 + 0.01) * Vec3::Y);
            assert!(wide > 1.98, "{style}: {wide}");
        }
    }
}

#[test]
fn a_larger_size_is_only_named_if_it_helps() {
    let melted = |chem: &Chem, set: &[(&str, &str)]| built(chem, &[&[("loop", "off")], set].concat()).1.into_iter().find(|n| n.contains("run into each other"));
    let set = [("style", "balls"), ("stick", "4"), ("size", "18"), ("least", "0.8")];
    let note = melted(&helix(18), &set).unwrap();
    assert!(note.contains("Make the parts thinner") && !note.contains("at least"), "{note}");
    // And where a size is named, it is enough.
    for (chem, set) in [(helix(18), vec![("style", "balls"), ("size", "18"), ("least", "0.8")]), (duplex(12), vec![("style", "ribbon"), ("stick", "3"), ("size", "8"), ("least", "0.8")])] {
        let note = melted(&chem, &set).unwrap();
        let size = note.split_once("at least ").unwrap_or_else(|| panic!("{note}")).1.split(' ').next().unwrap().to_string();
        let more: Vec<_> = set.iter().map(|(k, v)| (*k, if *k == "size" { size.as_str() } else { *v })).collect();
        assert_eq!(melted(&chem, &more), None, "{note}");
    }
}

#[test]
fn a_chain_goes_on_through_a_fused_residue() {
    // The atoms of two links of a stretched chain become one residue.
    let mut c = helix(18);
    c.runs.clear();
    for a in &mut c.atoms {
        if a.group == 8 || a.group == 9 {
            a.name = match (a.group, a.name.as_str()) { (8, "N") => "N1", (8, "CA") => "CA1", (8, "C") => "C1", (8, "O") => "O1", (8, _) => "CB1", (_, "N") => "N3", (_, "CA") => "CA3", (_, "C") => "C3", (_, "O") => "O3", _ => "CB3" }.into();
        }
        a.group -= (a.group > 8) as u32;
    }
    c.groups.remove(9);
    (c.groups[8].name, c.groups[8].sort) = ("CRO".into(), Sort::Other);
    for style in ["tube", "ribbon"] {
        let set = [("style", style), ("loop", "off"), ("struts", "off")];
        let (m, notes) = built(&c, &set);
        assert!(skins(&m) == 1 && !notes.iter().any(|n| n.contains("gap")), "{style}: {notes:?}");
        // Its atoms are drawn too.
        let mut plain = helix(18);
        plain.runs.clear();
        assert!(m.volume() > built(&plain, &set).0.volume() * 1.01, "{style}");
    }
}
