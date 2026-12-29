//! Objects made from settings: what every maker must get right, and the
//! storage box in particular.
use ekcad_core::blocks::{Block, Blocks, Form};
use ekcad_core::chem::Chem;
use ekcad_core::design::{BodyId, Design, FileBytes, Op, Out, stamp};
use ekcad_core::eval::{Evaluated, Evaluator};
use ekcad_core::file;
use ekcad_core::molecule::{DATA, MAKER as MOLECULE, first_look};
use ekcad_core::object::{Kind, MAKERS, Object, Value};
use std::collections::HashSet;
use std::sync::Arc;

fn text(s: &str) -> Value {
    Value::Text(s.into())
}
/// A dark ring with a hole on white.
fn ring() -> Vec<u8> {
    let dot = |x: u32, y: u32| {
        let r = (x as f32 - 40.0).hypot(y as f32 - 30.0);
        image::Rgb(if (10.0..25.0).contains(&r) { [20u8, 30, 90] } else { [255; 3] })
    };
    let mut out = std::io::Cursor::new(Vec::new());
    image::ImageBuffer::from_fn(80, 60, dot).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}
fn picture() -> (Value, FileBytes) {
    let bytes = ring();
    (Value::Picture { name: "ring.png".into(), stamp: stamp(&bytes) }, FileBytes(Arc::new(bytes)))
}
fn design(object: Object) -> Design {
    let mut d = Design::default();
    let has_picture = object.picture().is_some();
    let step = d.add(Op::Object { object }, vec![Out::default()]);
    d.step_mut(step).unwrap().file = has_picture.then(|| picture().1);
    d.fit_copies();
    d
}
fn run(d: &Design) -> Evaluated {
    let e = Evaluator::default().run(d);
    assert!(e.problems.is_empty(), "{:?}", e.problems);
    e
}
fn problem(object: Object) -> String {
    Evaluator::default().run(&design(object)).problems.into_values().next().expect("it should not work")
}
fn sizes(e: &Evaluated) -> Vec<[f32; 3]> {
    e.bodies.iter().map(|b| b.part.bounds.size().to_array()).collect()
}
fn near(a: [f32; 3], b: [f32; 3]) {
    assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.05), "{a:?} is not {b:?}");
}

#[test]
fn every_maker_describes_itself_well() {
    let keys: HashSet<_> = MAKERS.iter().map(|m| m.key).collect();
    assert_eq!(keys.len(), MAKERS.len());
    for m in MAKERS.iter() {
        let own: HashSet<_> = m.settings.iter().map(|s| &s.key).collect();
        assert_eq!(own.len(), m.settings.len(), "{}: two settings with one key", m.key);
        for (i, s) in m.settings.iter().enumerate() {
            assert!(s.start.as_ref().is_none_or(|v| s.takes(v)), "{}.{} starts with something wrong", m.key, s.key);
            assert_eq!(s.start.is_none(), matches!(s.kind, Kind::Picture | Kind::Data));
            if let (Kind::Number { .. }, Some(Value::Text(t))) = (&s.kind, &s.start) {
                s.number(t, &vec![]).unwrap();
            }
            if let Some((key, values)) = &s.when {
                let on = m.settings[..i].iter().find(|o| o.key == *key).expect("depends on an earlier setting");
                assert!(values.iter().all(|v| on.takes(v)));
            }
        }
        for p in &m.presets {
            for (k, v) in &p.values {
                assert!(m.settings.iter().any(|s| s.key == *k && s.takes(v)), "{}: {} has a wrong {k}", m.key, p.name);
            }
        }
    }
}

#[test]
fn every_setting_has_a_key_of_its_own() {
    for m in MAKERS.iter() {
        for (i, s) in m.settings.iter().enumerate() {
            assert!(m.settings[..i].iter().all(|o| o.key != s.key), "{} has {} twice", m.key, s.key);
        }
    }
}

#[test]
fn every_maker_makes_what_it_says() {
    // A case needs a board, a lithophane a picture, and heads and maps are steps of their own. They have their own tests.
    for m in MAKERS.iter().filter(|m| !["keyboardCase", "lithophane", "head", "map", "molecule"].contains(&m.key)) {
        let start = Object::new(m.key).unwrap();
        let mut all = vec![start.clone()];
        all.extend(m.presets.iter().map(|p| {
            let mut o = start.clone();
            o.apply(&p.values);
            o
        }));
        for s in &m.settings {
            let values: Vec<Value> = match &s.kind {
                Kind::Choice { options } => options.iter().map(|o| text(&o.0)).collect(),
                Kind::Switch => vec![Value::On(false), Value::On(true)],
                _ => vec![],
            };
            for v in values {
                let mut o = start.clone();
                o.set(&s.key, v).unwrap();
                let wants = o.shown().find(|s| s.kind == Kind::Picture);
                if let Some(p) = wants {
                    o.set(&p.key, picture().0).unwrap();
                }
                // Its card is white, so it measures another filament.
                if m.key == "lithoCard" && s.key == "kind" {
                    o.set("spool", Value::Color(1)).unwrap();
                }
                all.push(o);
            }
        }
        for o in all {
            let d = design(o.clone());
            let e = run(&d);
            let names = o.pieces(&vec![]).unwrap();
            assert_eq!(e.bodies.len(), names.len(), "{:?}", o.values);
            for b in &e.bodies {
                assert!(b.part.trimesh().unwrap().is_watertight(), "{} of {:?} is open", names[b.id.1 as usize], o.values);
            }
        }
    }
}

#[test]
fn a_box_has_the_sizes_that_were_asked_for() {
    let mut o = Object::new("storageBox").unwrap();
    o.set("label", text("text")).unwrap();
    let e = run(&design(o.clone()));
    let s = sizes(&e);
    near(s[0], [80.0, 60.0, 35.0]);
    near(s[1], [80.0, 60.0, 4.6]);
    // The label stands on the front, outside the box.
    let label = e.bodies[2].part.bounds;
    assert!((label.max.y + 30.0).abs() < 0.01 && (label.min.y + 30.8).abs() < 0.01, "{label:?}");
    // What is inside: 4 x 3 compartments and the room for the lid.
    o.apply(&[("across", "4"), ("back", "3"), ("corner", "0"), ("label", "none")].map(|(k, v)| (k.into(), text(v))).into());
    let e = run(&design(o.clone()));
    let (iw, id) = (80.0 - 3.2, 60.0 - 3.2);
    let (cells, top) = ((iw - 3.0 * 1.6) * (id - 2.0 * 1.6), 35.0 - 3.4);
    let want = 80.0 * 60.0 * 35.0 - iw * id * 3.4 - cells * (top - 1.6);
    assert!((e.bodies[0].part.volume() - want).abs() < want * 1e-4, "{} is not {want}", e.bodies[0].part.volume());
    assert!(e.notes.values().next().unwrap().contains("18.0 x 17.9 x 30.0"), "{:?}", e.notes);
    // On the box, the lid fits without touching it.
    o.set("beside", Value::On(false)).unwrap();
    let e = run(&design(o));
    let lid = e.bodies[1].part.bounds;
    assert!((lid.max.z - 36.6).abs() < 0.01 && (lid.min.z - 32.0).abs() < 0.01, "{lid:?}");
    let both = ekcad_core::geom::combine(ekcad_core::geom::Combine::Intersect, &[(e.bodies[0].placed(), false), (e.bodies[1].placed(), false)]);
    assert!(both.is_err() || both.unwrap().volume() < 1e-3);
}

#[test]
fn wrong_settings_say_what_is_wrong() {
    let with = |list: &[(&str, &str)]| {
        let mut o = Object::new("storageBox").unwrap();
        list.iter().for_each(|(k, v)| o.set(k, text(v)).unwrap());
        problem(o)
    };
    assert_eq!(with(&[("width", "5")]), "Width must be between 10 and 500 mm.");
    assert_eq!(with(&[("across", "40")]), "Side by side must be between 1 and 12.");
    assert!(with(&[("corner", "30")]).contains("must be under 30 mm"));
    assert!(with(&[("width", "20"), ("across", "12")]).contains("too narrow"));
    assert!(with(&[("height", "5")]).contains("too low"));
    assert!(with(&[("width", "widht * 2")]).contains("widht"));
    assert!(with(&[("label", "picture")]).contains("Choose a picture"));
    assert!(with(&[("label", "text"), ("text", "")]).contains("Type some text"));
    let mut o = Object::new("storageBox").unwrap();
    assert!(o.set("lid", text("yes")).is_err() && o.set("label", text("sideways")).is_err() && o.set("nothing", text("1")).is_err());
    assert!(o.set("text", text(&"a".repeat(41))).is_err());
    // A setting that does not matter now cannot be in the way.
    o.set("tall", text("nonsense")).unwrap();
    run(&design(o));
}

#[test]
fn formulas_follow_named_sizes() {
    let mut o = Object::new("storageBox").unwrap();
    o.set("width", text("shelf / 3")).unwrap();
    let mut d = design(o);
    d.set_parameter(None, "shelf", "300").unwrap();
    d.fit_copies();
    assert_eq!(sizes(&run(&d))[0][0], 100.0);
    d.set_parameter(Some("shelf"), "plank", "240").unwrap();
    assert_eq!(sizes(&run(&d))[0][0], 80.0);
    assert!(d.remove_parameter("plank").is_err());
    // As a preset it works without the name.
    let Op::Object { object } = &d.steps[0].op else { panic!() };
    assert_eq!(object.preset(&d.parameters)["width"], text("80"));
    // Pasted into a design where the name means something else, it gets its own.
    let mut other = Design::default();
    other.set_parameter(None, "plank", "30").unwrap();
    other.insert(&d);
    assert_eq!(sizes(&run(&other))[0][0], 80.0);
}

#[test]
fn a_file_keeps_the_settings_and_the_picture() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("box.ekcad");
    let mut o = Object::new("storageBox").unwrap();
    o.set("label", text("picture")).unwrap();
    o.set("picture", picture().0).unwrap();
    let mut d = design(o);
    d.out_mut(BodyId(d.steps[0].id, 0)).unwrap().color = Some(4);
    let mut ev = Evaluator::default();
    let before = ev.run(&d);
    file::save(&path, &d, &ev.last).unwrap();
    let (back, last) = file::load(&path).unwrap();
    assert_eq!(back.steps[0].op, d.steps[0].op);
    assert_eq!(back.steps[0].file.as_ref().unwrap().0, ring().into());
    // The saved shapes are used, and making them anew gives the same.
    assert_eq!(last.len(), 1);
    assert_eq!(Evaluator::with(last.clone()).run(&back).bodies.len(), 3);
    assert_eq!(last.values().next().unwrap().key, ev.last.values().next().unwrap().key);
    let fresh = run(&back);
    assert_eq!(sizes(&fresh), sizes(&before));
    assert_eq!(fresh.bodies[0].part.colors().unwrap(), vec![4]);
    // The ring keeps its hole and its proportions.
    let ring = &fresh.bodies[2].part;
    let s = ring.bounds.size();
    assert!((s.z - 10.0).abs() < 0.05 && (s.x - 10.0).abs() < 0.4, "{s}");
    let area = ring.volume() / 0.8;
    let want = std::f64::consts::PI * 25.0 * (1.0 - 0.16);
    assert!((area - want).abs() < want * 0.05, "{area} is not {want}");
}

#[test]
fn bodies_come_and_go_with_the_settings() {
    let mut d = design(Object::new("storageBox").unwrap());
    let id = d.steps[0].id;
    let set = |d: &mut Design, k: &str, v: Value| {
        let Op::Object { object } = &mut d.step_mut(id).unwrap().op else { panic!() };
        object.set(k, v).unwrap();
        d.fit_copies();
    };
    assert_eq!(d.steps[0].outs.len(), 2);
    d.remove_body(BodyId(id, 0));
    assert_eq!(run(&d).bodies.len(), 1);
    // Without the lid nothing would be left, so the box comes back.
    set(&mut d, "lid", Value::On(false));
    assert_eq!(run(&d).bodies.len(), 1);
    assert!(!d.steps[0].outs[0].removed);
    // A number that makes no sense changes nothing.
    set(&mut d, "width", text("1 +"));
    assert_eq!(d.steps[0].outs.len(), 1);
    // An object from a newer version is kept, and says so.
    let Op::Object { object } = &mut d.step_mut(id).unwrap().op else { panic!() };
    object.maker = "somethingNew".into();
    let e = Evaluator::default().run(&d);
    assert!(e.problems[&id].contains("This version of EKCAD"));
}

/// Three atoms in a bow.
fn molecule() -> Design {
    let mut sdf = String::from("Bow\n  TEST    3D\n\n  3  2  0     0  0  0  0  0  0999 V2000\n");
    for (x, y, e) in [(0.0, 0.0, "O"), (1.4, 0.0, "C"), (2.1, 1.2, "C")] {
        sdf += &format!("{x:>10.4}{y:>10.4}{:>10.4} {e:<3} 0  0  0  0  0  0  0  0  0  0  0  0\n", 0.0);
    }
    let chem = Chem::parse((sdf + "  1  2  1  0\n  2  3  1  0\nM  END\n$$$$\n").as_bytes()).unwrap();
    let bytes = chem.bytes();
    let mut o = Object::new(MOLECULE).unwrap();
    o.apply(&first_look(&chem));
    o.set(DATA, Value::Picture { name: "Bow".into(), stamp: stamp(&bytes) }).unwrap();
    let mut d = Design::default();
    let step = d.add(Op::Object { object: o }, vec![Out::default()]);
    d.step_mut(step).unwrap().file = Some(FileBytes(Arc::new(bytes)));
    d
}

#[test]
fn round_shapes_stay_round_in_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("round.ekcad");
    let block = Block { at: [0; 3], form: Form::named("roundedge").unwrap(), turn: 0, color: 1 };
    let mut blocks = Design::default();
    blocks.add(Op::Blocks { blocks: Blocks { list: vec![block], ..Default::default() } }, vec![Out::default()]);
    for (name, mut d) in [("molecule", molecule()), ("blocks", blocks)] {
        for color in [None, Some(4)] {
            d.steps[0].outs[0].color = color;
            let mut ev = Evaluator::default();
            let before = ev.run(&d);
            assert!(before.problems.is_empty(), "{:?}", before.problems);
            file::save(&path, &d, &ev.last).unwrap();
            let (back, last) = file::load(&path).unwrap();
            assert_eq!(last.len(), 1);
            let after = Evaluator::with(last).run(&back);
            let look = |e: &Evaluated| e.bodies[0].part.vertices.iter().map(|v| (v.position, v.normal, v.color)).collect::<Vec<_>>();
            assert!(look(&before) == look(&after), "{name} looks different");
        }
    }
}

#[test]
fn only_a_few_molecules_are_kept() {
    let mut d = molecule();
    let id = d.steps[0].id;
    let mut ev = Evaluator::default();
    let mut size = |ev: &mut Evaluator, n: usize| {
        let Op::Object { object } = &mut d.step_mut(id).unwrap().op else { panic!() };
        object.set("size", text(&format!("{}", 40 + n))).unwrap();
        let e = ev.run(&d);
        assert!(e.problems.is_empty(), "{:?}", e.problems);
        Arc::downgrade(&e.bodies[0].part)
    };
    let made: Vec<_> = (0..12).map(|n| size(&mut ev, n)).collect();
    let kept: Vec<_> = made.iter().map(|w| w.strong_count() > 0).collect();
    // The one that is there, and the newest before it, so that undo is quick.
    assert_eq!(kept, (0..12).map(|n| n >= 6).collect::<Vec<_>>());
    assert!(made[10].ptr_eq(&size(&mut ev, 10)));
    // One that is gone is made again.
    assert!(!made[0].ptr_eq(&size(&mut ev, 0)));
}

#[test]
fn molecules_that_were_deleted_are_let_go() {
    let mut ev = Evaluator::default();
    let made: Vec<_> = (0..12).map(|n| {
        let mut d = molecule();
        let mut step = d.steps.remove(0);
        step.id = 100 + n;
        let Op::Object { object } = &mut step.op else { panic!() };
        object.set("size", text(&format!("{}", 40 + n))).unwrap();
        d.steps.push(step);
        let e = ev.run(&d);
        assert!(e.problems.is_empty(), "{:?}", e.problems);
        let part = Arc::downgrade(&e.bodies[0].part);
        d.steps.clear();
        ev.run(&d);
        part
    }).collect();
    assert_eq!(made.iter().map(|w| w.strong_count() > 0).collect::<Vec<_>>(), (0..12).map(|n| n >= 7).collect::<Vec<_>>());
}
