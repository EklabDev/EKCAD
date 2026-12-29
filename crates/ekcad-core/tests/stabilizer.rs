//! Stabilizers for long keys, as their maker gives them. The shapes have their
//! own tests beside them.

use ekcad_core::design::{Design, Op, Out};
use ekcad_core::eval::{Evaluated, Evaluator};
use ekcad_core::geom::{Combine, Part, combine};
use ekcad_core::object::{Kind, Object, Value};

const MOUNTS: [&str; 3] = ["plate", "screws", "clips"];

fn object(set: &[(&str, &str)]) -> Object {
    let mut o = Object::new("stabilizer").unwrap();
    set.iter().for_each(|(k, v)| o.set(k, (*v).into()).unwrap());
    o
}
fn run(o: Object) -> Evaluated {
    let mut d = Design::default();
    d.add(Op::Object { object: o }, vec![Out::default()]);
    d.fit_copies();
    Evaluator::default().run(&d)
}
fn made(set: &[(&str, &str)]) -> Evaluated {
    let e = run(object(set));
    assert!(e.problems.is_empty(), "{set:?}: {:?}", e.problems);
    e
}
fn problem(set: &[(&str, &str)]) -> String {
    run(object(set)).problems.into_values().next().expect("it should not work")
}
fn notes(set: &[(&str, &str)]) -> String {
    format!("{:?}", made(set).notes)
}

/// How many separate bodies are in one part.
fn shells(p: &Part) -> usize {
    let (_, tris, _) = p.trimesh().unwrap().weld();
    let mut to: Vec<u32> = (0..=tris.iter().flatten().copied().max().unwrap()).collect();
    fn top(to: &mut [u32], mut i: u32) -> u32 {
        while to[i as usize] != i {
            to[i as usize] = to[to[i as usize] as usize];
            i = to[i as usize];
        }
        i
    }
    for t in &tris {
        for k in 1..3 {
            let [a, b] = [t[0], t[k]].map(|i| top(&mut to, i));
            to[a as usize] = b;
        }
    }
    (0..to.len() as u32).filter(|i| top(&mut to, *i) == *i).count()
}

#[test]
fn everything_is_closed_and_lies_apart_on_the_bed() {
    for mount in MOUNTS {
        for show in ["print", "together", "test"] {
            let set = [("mount", mount), ("show", show)];
            let e = made(&set);
            let names = object(&set).pieces(&vec![]).unwrap();
            assert_eq!(e.bodies.len(), names.len(), "{set:?}");
            for (i, b) in e.bodies.iter().enumerate() {
                let name = names[i];
                assert!(b.part.trimesh().unwrap().is_watertight(), "{name} of {set:?} is open");
                for (j, c) in e.bodies.iter().enumerate().skip(i + 1) {
                    if show == "together" {
                        let both = combine(Combine::Intersect, &[(b.placed(), false), (c.placed(), false)]);
                        assert!(both.is_err() || both.unwrap().volume() < 0.1, "{name} and {} of {set:?} overlap", names[j]);
                    } else {
                        let (a, b) = (b.part.bounds, c.part.bounds);
                        assert!((0..2).any(|k| a.max[k] + 2.0 <= b.min[k] || b.max[k] + 2.0 <= a.min[k]), "{name} and {} of {set:?} are too close", names[j]);
                    }
                }
                if show != "together" {
                    assert!(b.part.bounds.min.z.abs() < 1e-4, "{name} of {set:?} is at {}", b.part.bounds.min.z);
                }
            }
        }
    }
}

#[test]
fn every_limit_works() {
    let start = object(&[]);
    for s in &start.maker().unwrap().settings {
        let Kind::Number { least, most, .. } = s.kind else { continue };
        for v in [least, most] {
            for mount in MOUNTS {
                for show in ["print", "test"] {
                    let e = made(&[(&s.key, &v.to_string()), ("mount", mount), ("show", show), ("keys", "2 8")]);
                    assert!(e.bodies.iter().all(|b| b.part.trimesh().unwrap().is_watertight()), "{} {v} {mount} {show}", s.key);
                }
            }
        }
    }
    for p in &start.maker().unwrap().presets {
        let mut o = start.clone();
        o.apply(&p.values);
        assert!(run(o.clone()).problems.is_empty(), "{}", p.name);
        // The first one is how it starts.
        assert_eq!(o == start, p.name == "Filament printer");
    }
}

#[test]
fn there_are_two_of_each_for_every_key() {
    let count = |keys: &str, show: &str| -> Vec<usize> {
        made(&[("keys", keys), ("show", show)]).bodies.iter().map(|b| shells(&b.part)).collect()
    };
    assert_eq!(count("2", "print"), [2, 2, 1]);
    assert_eq!(count("2 2.25 6.25", "together"), [6, 6, 3]);
    assert_eq!(count("2 2 2 2 2 2 3 4 6 6.25 7 8", "print"), [24, 24, 1]);
    assert_eq!(count("6.25", "test"), [1, 1, 3, 1]);
}

#[test]
fn notes_say_what_to_cut_and_to_buy() {
    let all = notes(&[]);
    assert!(all.contains("4 × 44.9 mm, 1 × 121.1 mm") && all.contains("1.6 mm spring steel") && all.contains("into the plate from below"), "{all}");
    for (board, screw) in [("1", "M2 × 4 "), ("1.6", "M2 × 5 "), ("2", "M2 × 5 ")] {
        assert!(notes(&[("mount", "screws"), ("board", board)]).contains(screw));
    }
    assert!(notes(&[("mount", "clips")]).contains("PLA may break"));
    assert!(notes(&[("show", "test")]).contains("one groove"));
    assert!(made(&[("show", "together")]).notes.values().all(|n| n.is_empty()));
}

/// The note of the test says what to enter, and each of it can be entered.
#[test]
fn the_test_of_the_fit_tells_the_room_of_each_slider() {
    for (room, text) in [
        ("0.2", "0.13 mm for one groove, 0.2 mm for two, 0.27 mm for three"),
        ("0.05", "0.05 mm for one groove, 0.05 mm for two, 0.12 mm for three"),
        ("0.5", "0.43 mm for one groove, 0.5 mm for two, 0.5 mm for three"),
    ] {
        let said = notes(&[("show", "test"), ("room", room)]);
        assert!(said.contains(text), "{room}: {said}");
    }
}

#[test]
fn wrong_lengths_are_explained() {
    for wrong in ["2 long", "0", "-2", "11", "nan", "inf", "2,25"] {
        let said = problem(&[("keys", wrong)]);
        let one = wrong.split_whitespace().last().unwrap();
        assert_eq!(said, format!("“{one}” is not the length of a key. Write numbers with spaces between, such as 2 2.25 6.25."));
    }
    assert_eq!(problem(&[("keys", "2 1.5")]), "A key of 1.5 units needs no stabilizer. They start at 2 units.");
    assert_eq!(problem(&[("keys", "  ")]), "Write the length of at least one key.");
    assert_eq!(problem(&[("keys", &["2"; 13].join(" "))]), "At most 12 keys at once.");
    made(&[("keys", &["2"; 12].join(" "))]);
    assert_eq!(problem(&[("room", "0.6")]), "Room around the slider must be between 0.05 and 0.5 mm.");
    // What belongs to another way to hold them is not in the way.
    let mut o = object(&[("mount", "screws")]);
    o.set("clip", "nonsense".into()).unwrap();
    o.set("plate", Value::from("9")).unwrap();
    assert!(run(o).problems.is_empty());
}
