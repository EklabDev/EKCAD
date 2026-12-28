//! Heads as a step of a design.
use ekcad_core::design::{BodyId, Design, Op, Out};
use ekcad_core::eval::{Evaluated, Evaluator};
use ekcad_core::file;
use ekcad_core::heads::*;
use ekcad_core::object::{Kind, Value};

fn design(change: &[(&str, Value)]) -> Design {
    let mut head = Head::default();
    change.iter().for_each(|(k, v)| head.style.set(k, v.clone()).unwrap());
    let mut d = Design::default();
    d.add(Op::Head { head }, vec![Out::default()]);
    d.fit_copies();
    d
}
fn run(d: &Design) -> Evaluated {
    let e = Evaluator::default().run(d);
    assert!(e.problems.is_empty(), "{:?}", e.problems);
    e
}
fn slots(e: &Evaluated) -> Vec<u8> {
    e.bodies.iter().map(|b| b.id.1).collect()
}
/// The size of a body where it stands, as the least and the most along each axis.
fn stands(e: &Evaluated, slot: u8) -> [[f64; 2]; 3] {
    let b = e.bodies.iter().find(|b| b.id.1 == slot).unwrap();
    let points: Vec<_> = b.part.trimesh().unwrap().positions.iter().map(|p| b.place.point(p.as_dvec3())).collect();
    [0, 1, 2].map(|k| points.iter().fold([f64::MAX, f64::MIN], |[a, z], p| [a.min(p[k]), z.max(p[k])]))
}

#[test]
fn every_piece_keeps_its_place() {
    // These numbers are in files, so they may never change.
    let human = [0, 16, 40, 41, 42, 43, 44, 45, 48, 49, 50];
    assert_eq!(slots(&run(&design(&[]))), human);
    assert_eq!(slots(&run(&design(&[("style", "doll".into()), ("show", "open".into())]))), human);
    assert_eq!(slots(&run(&design(&[("style", "furry".into())]))), [0, 16, 40, 41, 42, 43, 44, 45, 48, 51, 52, 53]);
    assert_eq!(slots(&run(&design(&[("style", "furry".into()), ("ears", Value::On(false))]))), [0, 16, 40, 41, 42, 43, 44, 45, 48, 51]);
}

#[test]
fn every_color_setting_reaches_a_piece() {
    let kinds: Vec<_> = (0..SLOTS).map(piece_kind).collect();
    for s in maker().settings {
        if let Kind::Color { pieces } = s.kind {
            assert!(!pieces.is_empty() && pieces.iter().all(|p| kinds.contains(&p.as_str())), "{}", s.key);
        }
    }
    let e = run(&design(&[("iris", Value::Color(4))]));
    let color = |slot: u8| e.bodies.iter().find(|b| b.id.1 == slot).unwrap().part.trimesh().unwrap().colors[0];
    assert_eq!((color(42), color(45), color(16)), (ekcad_core::color::rgba(4), ekcad_core::color::rgba(4), ekcad_core::color::rgba(0)));
}

#[test]
fn it_stands_on_the_plane_and_comes_apart() {
    for style in ["anime", "doll", "furry"] {
        let e = run(&design(&[("style", style.into())]));
        let low = stands(&e, 0)[2][0].min(stands(&e, 16)[2][0]);
        assert!(low.abs() < 1e-3, "{style} stands at {low}");
        let e = run(&design(&[("style", style.into()), ("show", "apart".into())]));
        // What lies on the bed does not overlap, and nothing floats or sinks in.
        let mut lies: Vec<(u8, [[f64; 2]; 3])> = vec![];
        for s in slots(&e).into_iter().filter(|s| [0, 16, 40, 43, 52, 53].contains(s)) {
            let b = stands(&e, s);
            assert!(b[2][0].abs() < 1e-3, "{style} {}: {:?}", piece_name(s as usize), b[2]);
            for (other, o) in &lies {
                assert!((0..2).any(|k| b[k][0] > o[k][1] || o[k][0] > b[k][1]), "{style}: {} and {}", piece_name(s as usize), piece_name(*other as usize));
            }
            lies.push((s, b));
        }
        // An eye lies on its face: it is much wider than high.
        let eye = stands(&e, 40);
        assert!(eye[2][1] < 6.0 && eye[0][1] - eye[0][0] > 40.0, "{style} {eye:?}");
        // All of its colors are in the plate.
        for s in [41, 42] {
            let b = stands(&e, s);
            assert!((0..3).all(|k| b[k][0] > eye[k][0] - 1e-3 && b[k][1] < eye[k][1] + 1e-3), "{style} {s}");
        }
    }
}

#[test]
fn the_open_head_swings_back() {
    let (closed, open) = (run(&design(&[])), run(&design(&[("show", "open".into())])));
    assert_eq!(stands(&closed, 0), stands(&open, 0));
    let (a, b) = (stands(&closed, 16), stands(&open, 16));
    assert!(b[2][0] > a[2][0] + 60.0 && b[1][1] > a[1][1], "{a:?} {b:?}");
}

#[test]
fn the_shelf_sets_what_its_group_needs() {
    let start = Head::default().style;
    let settings = maker().settings;
    for group in PARTS {
        let all: Vec<_> = SHELF.iter().filter(|r| r.group == group).collect();
        assert!(all.len() > 3 && has(&start, all[0]) && all[1..].iter().all(|r| !has(&start, r)), "{group}");
        for r in all {
            let mut s = start.clone();
            for (k, v) in &r.values {
                s.set(k, v.clone()).unwrap();
                if let (Kind::Number { least, most, .. }, Value::Text(t)) = (&settings.iter().find(|s| s.key == *k).unwrap().kind, v) {
                    assert!((*least..=*most).contains(&t.parse().unwrap()), "{group} {} {k}", r.name);
                }
            }
            assert!(has(&s, r));
        }
    }
}

#[test]
fn a_file_keeps_the_head_and_what_is_known_about_it() {
    let d = design(&[("style", "doll".into()), ("cheeks", "104".into())]);
    let mut before = Evaluator::default();
    let first = before.run(&d);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.ekcad");
    file::save(&path, &d, &before.last).unwrap();
    let (again, last) = file::load(&path).unwrap();
    assert_eq!(serde_json::to_string(&again).unwrap(), serde_json::to_string(&d).unwrap());
    let mut e = Evaluator::default();
    e.last = last;
    let second = e.run(&again);
    let step = d.steps[0].id;
    assert!(first.heads[&step].rows.len() > 4 && first.heads[&step] == second.heads[&step]);
    assert_eq!(slots(&first), slots(&second));
}

#[test]
fn a_problem_is_told_and_keeps_the_last_head() {
    let mut e = Evaluator::default();
    let mut d = design(&[]);
    let was = e.run(&d).bodies.len();
    let step = d.steps[0].id;
    let set = |d: &mut Design, k: &str, v: &str| d.step_mut(step).unwrap().op.object_mut().unwrap().set(k, v.into()).unwrap();
    set(&mut d, "wall", "40");
    let now = e.run(&d);
    assert!(now.problems[&step].contains("Wall"), "{:?}", now.problems);
    assert_eq!(now.bodies.len(), was);
    set(&mut d, "wall", "2.6");
    set(&mut d, "hole", "2.5");
    set(&mut d, "holeStep", "1.6");
    assert!(e.run(&d).problems[&step].contains("holes"));
    // Measurements that contradict each other are noticed, but do not stop it.
    set(&mut d, "hole", "1.5");
    set(&mut d, "holeStep", "2.4");
    set(&mut d, "around", "650");
    let now = e.run(&d);
    assert!(now.problems.is_empty() && now.notes[&step].contains("do not belong together"), "{:?}", now.notes);
    assert!(now.body(BodyId(step, 0)).is_some());
}

#[test]
fn a_larger_wearer_gets_a_larger_head() {
    let d = design(&[("around", "605".into()), ("wide", "163".into()), ("deep", "211".into()), ("tall", "250".into()), ("room", "12".into())]);
    let e = run(&d);
    assert!(e.notes[&d.steps[0].id].contains("larger"), "{:?}", e.notes);
}

#[test]
fn the_opening_for_the_neck_is_what_was_made() {
    let read = |change: &[(&str, Value)]| {
        let d = design(change);
        let e = run(&d);
        let row = e.heads[&d.steps[0].id].rows.iter().find(|r| r.0.contains("neck")).unwrap().1.clone();
        row.split(' ').next().unwrap().parse::<f64>().unwrap()
    };
    let (anime, wide, furry) = (read(&[]), read(&[("neck", "420".into())]), read(&[("style", "furry".into())]));
    assert!((380.0..395.0).contains(&anime) && (420.0..435.0).contains(&wide), "{anime} {wide}");
    // Where it cannot be as wide as was asked for, that is told.
    let d = design(&[("style", "doll".into()), ("neck", "440".into())]);
    assert!(run(&d).notes[&d.steps[0].id].contains("opening for the neck is only"));
    assert!(run(&design(&[("neck", "440".into())])).notes.is_empty());
    // This one is open further than was asked for.
    assert!(furry > 440.0, "{furry}");
}

#[test]
fn the_color_of_the_lips_and_their_fullness_are_two_things() {
    let look = |change: &[(&str, Value)]| {
        let e = run(&design(&[&[("style", "doll".into())], change].concat()));
        let m = e.bodies.iter().find(|b| b.id.1 == 50).unwrap().part.trimesh().unwrap().clone();
        (m.colors[0], m.volume())
    };
    let (plain, colored, full) = (look(&[]), look(&[("lipColor", Value::Color(4))]), look(&[("lips", "140".into())]));
    assert_eq!((colored.0, full.0), (ekcad_core::color::rgba(4), plain.0));
    assert!((colored.1 - plain.1).abs() < 1e-3 && (full.1 - plain.1).abs() > 1.0, "{} {} {}", plain.1, colored.1, full.1);
}

#[test]
fn a_head_with_a_problem_is_still_there_after_opening_the_file() {
    let mut d = design(&[("cheeks", "104".into())]);
    let step = d.steps[0].id;
    let mut e = Evaluator::default();
    let good = e.run(&d);
    d.step_mut(step).unwrap().op.object_mut().unwrap().set("holeStep", "1.6".into()).unwrap();
    assert!(e.run(&d).problems.contains_key(&step));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.ekcad");
    // Also when it is saved again right after it was opened.
    file::save(&path, &d, &e.last).unwrap();
    let (again, last) = file::load(&path).unwrap();
    file::save(&path, &again, &last).unwrap();
    let (again, last) = file::load(&path).unwrap();
    let now = Evaluator::with(last).run(&again);
    assert!(now.problems.contains_key(&step));
    assert_eq!((slots(&now), &now.heads[&step].rows), (slots(&good), &good.heads[&step].rows));
}

#[test]
fn the_height_counts_the_ears_on_top() {
    let d = design(&[("style", "furry".into())]);
    let e = run(&d);
    let row = &e.heads[&d.steps[0].id].rows.iter().find(|r| r.0.contains("height")).unwrap().1;
    let top = slots(&e).into_iter().map(|s| stands(&e, s)[2][1]).fold(0.0, f64::max);
    assert!(row.ends_with(&format!("{top:.0} mm")), "{row} and {top}");
}

#[test]
fn old_heads_do_not_fill_the_memory() {
    let mut e = Evaluator::default();
    let mut d = design(&[]);
    let step = d.steps[0].id;
    let mut parts = vec![];
    for color in 0..8 {
        d.step_mut(step).unwrap().op.object_mut().unwrap().set("skin", Value::Color(color)).unwrap();
        parts.push(std::sync::Arc::downgrade(&e.run(&d).bodies[0].part));
    }
    let kept = parts.iter().filter(|p| p.strong_count() > 0).count();
    assert!((1..=5).contains(&kept), "{kept} of 8 are still there");
}

fn note(change: &[(&str, Value)]) -> String {
    let d = design(change);
    run(&d).notes.get(&d.steps[0].id).cloned().unwrap_or_default()
}

#[test]
fn it_warns_of_little_air_and_of_a_head_that_is_hard_to_take_off() {
    assert_eq!(note(&[]), "");
    assert!(note(&[("vents", Value::On(false))]).contains("too small"));
    assert!(note(&[("closing", "screws".into())]).contains("quickly"));
    assert_eq!(note(&[("closing", "latches".into()), ("opens", "lift".into())]), "");
    // A half face is open at the back.
    assert_eq!(note(&[("cover", "half".into()), ("vents", Value::On(false))]), "");
}

#[test]
fn a_head_for_a_small_printer_comes_in_numbered_pieces() {
    let small = |more: &[(&str, Value)]| run(&design(&[&[("bedX", "180".into()), ("bedY", "180".into()), ("bedZ", "180".into())], more].concat()));
    let e = small(&[("show", "apart".into()), ("style", "doll".into())]);
    let all = slots(&e);
    assert!(all.contains(&1) && all.contains(&17) && all.contains(&32), "{all:?}");
    // Nothing lies on anything else, and all of it on the bed.
    let mut lies: Vec<(u8, [[f64; 2]; 3])> = vec![];
    for s in all.iter().copied().filter(|s| *s < 33 || [40, 43].contains(s)) {
        let b = stands(&e, s);
        assert!(b[2][0].abs() < 1e-3, "{}: {:?}", piece_name(s as usize), b[2]);
        if s < 32 {
            assert!((0..3).all(|k| b[k][1] - b[k][0] < 180.0), "{}: {b:?}", piece_name(s as usize));
        }
        for (other, o) in &lies {
            assert!((0..2).any(|k| b[k][0] > o[k][1] || o[k][0] > b[k][1]), "{} and {}", piece_name(s as usize), piece_name(*other as usize));
        }
        lies.push((s, b));
    }
    // What is let into the front lies within one of its pieces.
    for s in all.iter().copied().filter(|s| [48, 49, 50].contains(s) || (54..63).contains(s)) {
        assert!(!piece_kind(s as usize).is_empty());
        let b = stands(&e, s);
        assert!(lies.iter().any(|(p, o)| *p < 16 && (0..3).all(|k| b[k][0] > o[k][0] - 2.5 && b[k][1] < o[k][1] + 2.5)), "{} {s}", piece_name(s as usize));
    }
    let row = |e: &Evaluated, name: &str| e.heads.values().next().unwrap().rows.iter().find(|r| r.0 == name).map(|r| r.1.clone());
    let pieces = all.iter().filter(|s| **s < 32).count();
    assert!(row(&e, "Cut into").unwrap().starts_with(&format!("{pieces} pieces")));
    // Without it the head is in two halves again.
    let whole = small(&[("fit", Value::On(false))]);
    assert!(row(&whole, "Cut into").is_none() && !slots(&whole).contains(&1));
}

#[test]
fn how_much_of_a_head_there_is() {
    let e = run(&design(&[("cover", "half".into()), ("show", "open".into())]));
    assert!(!slots(&e).contains(&16) && e.heads.values().next().unwrap().needs.contains("bands 20 mm"));
    let e = run(&design(&[("cover", "most".into())]));
    let facts = e.heads.values().next().unwrap();
    assert!(!slots(&e).contains(&16) && facts.rows.iter().any(|r| r.0 == "Opening to put it on"));
}

#[test]
fn every_part_of_the_face_can_be_tuned() {
    // Many at once, first all toward one end and then toward the other.
    let all = maker().settings;
    for (style, end) in [("anime", 0.85), ("doll", 0.15), ("furry", 0.8)] {
        let mut change: Vec<(&str, Value)> = vec![("style", style.into())];
        let quiet = ["hole", "holeStep", "eyeWide", "eyeApart", "half", "cheeks", "eyeTall"];
        for s in all.iter().filter(|s| PARTS.contains(&s.group.as_str()) && !quiet.contains(&s.key.as_str())) {
            if let Kind::Number { least, most, .. } = s.kind {
                change.push((&s.key, Value::Text(format!("{:.1}", least + (most - least) * end))));
            }
        }
        let e = run(&design(&change));
        assert!(e.bodies.iter().all(|b| b.part.trimesh().unwrap().is_watertight()), "{style}");
    }
}

#[test]
fn lashes_have_their_own_color() {
    let e = run(&design(&[("lashColor", Value::Color(5))]));
    let color = |slot: u8| e.bodies.iter().find(|b| b.id.1 == slot).unwrap().part.trimesh().unwrap().colors[0];
    assert_eq!((color(48), color(41)), (ekcad_core::color::rgba(5), ekcad_core::color::rgba(7)));
    // Older files have one color for both.
    let mut d = design(&[("dark", Value::Color(4))]);
    if let Op::Head { head } = &mut d.steps[0].op {
        head.style.values.remove("lashColor");
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.ekcad");
    file::save(&path, &d, &Default::default()).unwrap();
    let d = file::load(&path).unwrap();
    let Op::Head { head } = &d.0.steps[0].op else { panic!() };
    assert_eq!(head.style.values["lashColor"], Value::Color(4));
}

#[test]
fn the_last_good_head_of_an_older_version_is_not_lost() {
    // Their list of numbers is shorter, because there were fewer settings.
    let mut d = design(&[("eyeWide", "104".into())]);
    let mut e = Evaluator::default();
    e.run(&d);
    let mut last = e.last.clone();
    let made = last.values_mut().next().unwrap();
    let mut facts = (**made.head.as_ref().unwrap()).clone();
    facts.from.as_mut().unwrap().1.truncate(24);
    made.head = Some(std::sync::Arc::new(facts));
    if let Op::Head { head } = &mut d.steps[0].op {
        head.style.set("holeStep", "1.6".into()).unwrap();
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.ekcad");
    file::save(&path, &d, &last).unwrap();
    let (again, last) = file::load(&path).unwrap();
    let e = Evaluator::with(last).run(&again);
    assert!(e.problems.len() == 1 && e.bodies.len() == 11, "{:?} {}", e.problems, e.bodies.len());
}

#[test]
fn large_ears_close_together_stay_two() {
    let change = [("style", "furry"), ("earSize", "135"), ("earApart", "75"), ("earTurn", "-24"), ("earLean", "-15")].map(|(k, v)| (k, Value::from(v)));
    let e = run(&design(&change));
    for slot in [52, 53] {
        assert!(e.bodies.iter().find(|b| b.id.1 == slot).unwrap().part.trimesh().unwrap().is_watertight());
    }
}
