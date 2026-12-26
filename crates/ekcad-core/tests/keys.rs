//! Keycaps, ready-made keyboards, and layouts from files.

use ekcad_core::keycap::*;
use ekcad_core::keyset::*;
use ekcad_core::layouts::*;
use ekcad_core::object::Value;
use glam::DVec2;

fn numbers(set: &KeySet) -> Vec<f64> {
    set.style.formulas().iter().map(|f| f.parse().unwrap()).collect()
}
fn made(style: &[(&str, Value)], key: Key) -> Result<Made, String> {
    let mut set = KeySet::default();
    style.iter().for_each(|(k, v)| set.style.set(k, v.clone()).unwrap());
    let v = numbers(&set);
    cap(&set.style.given(&v, None).unwrap(), &key, &mut vec![])?.build()
}
fn plan(size: &str, iso: bool, language: &str) -> Plan {
    Plan { size: size.into(), iso, language: language.into(), stepped: false }
}
fn key(main: &str) -> Key {
    Key { main: main.into(), ..Default::default() }
}

#[test]
fn every_profile_makes_every_kind_of_cap() {
    for (profile, _) in PROFILES {
        for row in Row::ALL {
            for k in [
                Key { row, homing: Homing::Bar, front: "x".into(), ..key("A") },
                Key { row, outline: Outline::IsoEnter, ..key("Enter") },
                Key { row, outline: Outline::Stepped, ..key("Caps") },
                Key { row, size: DVec2::new(6.25, 1.0), dish: Some(Dish::Arched), ..key("") },
                Key { row, size: DVec2::new(1.0, 2.0), homing: Homing::Dot, ..key("+") },
            ] {
                let what = format!("{profile} {row:?} {:?} {}", k.outline, k.size);
                let part = made(&[("profile", profile.into())], k.clone()).unwrap_or_else(|e| panic!("{what}: {e}")).0;
                let m = part.trimesh().unwrap();
                assert!(m.is_watertight(), "{what} is open");
                assert_eq!(part.colors().unwrap().len(), if k.main.is_empty() { 1 } else { 2 }, "{what} colors");
                // No wider than its place on the board.
                let size = part.bounds.size().as_dvec3().truncate();
                let wide = if k.outline == Outline::IsoEnter { DVec2::new(1.5, 2.0) } else if k.outline == Outline::Stepped { DVec2::new(1.75, 1.0) } else { k.size };
                let gap = wide * PITCH - size;
                assert!(gap.min_element() > 0.3 && gap.max_element() < 1.3, "{what} is {size}");
            }
        }
    }
}

#[test]
fn sa_has_its_published_rows() {
    let high = |row| made(&[("profile", "sa".into()), ("mark", "none".into())], Key { row, ..key("") }).unwrap().0;
    let parts = Row::ALL.map(high);
    // The caps printed for the user's own board are 15.9 and 13.3 mm high.
    assert!((parts[1].bounds.max.z - 16.0).abs() < 0.4, "{}", parts[1].bounds.max.z);
    assert!((parts[2].bounds.max.z - 13.4).abs() < 0.4, "{}", parts[2].bounds.max.z);
    assert!((parts[0].bounds.size().x - 18.415).abs() < 0.01);
    // The back rows lean toward the person typing, the front row away.
    let highest = |i: usize| parts[i].trimesh().unwrap().positions.into_iter().max_by(|a, b| a.z.total_cmp(&b.z)).unwrap().y;
    assert!(highest(1) > 4.0 && highest(2) > 4.0 && highest(4) < -4.0);
}

#[test]
fn a_flat_profile_is_the_same_in_every_row() {
    for p in ["dsa", "xda"] {
        assert!(Row::ALL.iter().all(|r| form(p, *r) == form(p, Row::Home)));
    }
}

#[test]
fn the_exact_solid_is_the_same_shape() {
    for k in [Key { homing: Homing::Bar, ..key("A") }, Key { size: DVec2::new(2.0, 1.0), ..key("") }] {
        let [fine, exact] = [false, true].map(|on| made(&[("exact", Value::On(on))], k.clone()).unwrap().0);
        assert!(exact.is_solid() && !fine.is_solid());
        assert!((fine.volume() / exact.volume() - 1.0).abs() < 0.004, "{} {}", fine.volume(), exact.volume());
        assert_eq!(fine.colors().unwrap(), exact.colors().unwrap());
    }
}

/// How wide the opening is at a height, from the middle along x and y.
fn opening(part: &ekcad_core::geom::Part, at: DVec2) -> [f64; 2] {
    use glam::Vec3;
    let from = Vec3::new(at.x as f32, at.y as f32, 1.0);
    [Vec3::X, Vec3::Y].map(|d| [d, -d].iter().map(|d| part.raycast(from, *d).unwrap().0 as f64).sum())
}

#[test]
fn stems_have_the_room_that_was_asked_for() {
    for room in ["0", "0.25"] {
        let part = made(&[("room", room.into())], Key { size: DVec2::new(2.0, 1.0), ..key("") }).unwrap().0;
        let more: f64 = room.parse().unwrap();
        for at in [0.0, 11.938, -11.938] {
            let [x, y] = opening(&part, DVec2::new(at, 0.0));
            assert!((x - 4.1 - more).abs() < 0.01 && (y - 4.1 - more).abs() < 0.01, "at {at}: {x} {y}");
        }
    }
    let volume = |stem: &str| made(&[("stem", stem.into()), ("profile", "sa".into())], key("")).unwrap().0.volume();
    let bare = volume("none");
    assert!(["mx", "box", "choc", "alps"].iter().all(|s| volume(s) > bare + 20.0));
}

#[test]
fn a_stem_apart_leaves_the_cap_whole() {
    let one = made(&[], key("A")).unwrap().0;
    let (cap, stem) = made(&[("apart", Value::On(true))], key("A")).unwrap();
    let stem = stem.unwrap();
    assert!(stem.trimesh().unwrap().is_watertight());
    assert!((cap.volume() + stem.volume() - one.volume()).abs() < 1.0, "{} {} {}", cap.volume(), stem.volume(), one.volume());
}

#[test]
fn legends_are_sunk_raised_or_level() {
    let volume = |mark: &str| made(&[("mark", mark.into())], key("M")).unwrap().0.volume();
    let plain = volume("none");
    assert!((volume("color") - plain).abs() < 0.05);
    assert!(volume("engraved") < plain - 2.0 && volume("raised") > plain + 2.0);
}

#[test]
fn a_thin_top_is_never_cut_through() {
    let mut set = KeySet::default();
    [("thick", "1"), ("deep", "2.5"), ("mark", "engraved")].iter().for_each(|(k, v)| set.style.set(k, (*v).into()).unwrap());
    set.add(vec![key("A")]);
    let built = build(&set, &numbers(&set)).unwrap();
    assert!(built.notes[0].contains("0.6 mm"), "{:?}", built.notes);
}

#[test]
fn an_unknown_letter_is_left_out_with_a_note() {
    let mut set = KeySet::default();
    set.add(vec![key("A"), key("\u{E123}")]);
    let built = build(&set, &numbers(&set)).unwrap();
    assert_eq!(built.parts.len(), 2);
    assert!(built.notes[0].contains("has no letter"), "{:?}", built.notes);
}

#[test]
fn ready_made_keyboards_have_all_their_keys() {
    for (size, iso, count) in [("full", true, 105), ("full", false, 104), ("tkl", true, 88), ("tkl", false, 87), ("60", true, 62), ("60", false, 61), ("75", true, 85), ("65", true, 69)] {
        for (language, _) in LANGUAGES {
            let keys = ready(&plan(size, iso, language));
            assert_eq!(keys.len(), count, "{size} {iso} {language}");
            let mut set = KeySet::default();
            set.add(keys.clone());
            assert_eq!(set.overlapping(), Vec::<u32>::new(), "{size} {iso}: keys overlap");
            set.keys[20].at.x += 0.25;
            assert_eq!(set.overlapping().len(), 2);
            assert_eq!(keys.iter().filter(|k| k.homing != Homing::None).count(), if size == "full" { 3 } else { 2 });
        }
    }
    let uk = ready(&plan("full", true, "uk"));
    let find = |m: &str| uk.iter().find(|k| k.main == m).unwrap();
    assert_eq!((find("3").shift.as_str(), find("3").row, find("4").alt.as_str()), ("£", Row::Number, "€"));
    assert_eq!((find("Enter").outline, find("A").row, find("Z").row, find("F5").row), (Outline::IsoEnter, Row::Home, Row::Bottom, Row::Function));
    // The short Shift, with the extra key beside it.
    let shift = uk.iter().find(|k| k.main == "Shift").unwrap();
    let extra = uk.iter().filter(|k| k.main == "\\").min_by(|a, b| a.at.x.total_cmp(&b.at.x)).unwrap();
    assert!(shift.size.x == 1.25 && (extra.at.x - shift.at.x - 1.125).abs() < 1e-9);
}

#[test]
fn a_full_set_is_built_with_every_legend() {
    for (language, _) in LANGUAGES {
        let mut set = KeySet::default();
        set.add(ready(&plan("full", true, language)));
        let start = std::time::Instant::now();
        let built = build(&set, &numbers(&set)).unwrap();
        println!("{language}: {:?}, {} triangles", start.elapsed(), built.parts.iter().map(|p| p.tris.len()).sum::<usize>());
        assert_eq!(built.parts.len(), 105);
        assert!(built.notes.is_empty(), "{language}: {:?}", built.notes);
        for (k, p) in set.keys.iter().zip(&built.parts) {
            assert!(p.trimesh().unwrap().is_watertight(), "{} is open", k.name());
            assert!(k.main.is_empty() || p.colors().unwrap().len() == 2, "{} has no legend", k.name());
        }
    }
}

#[test]
fn layouts_from_the_editor() {
    let text = r##"["Esc",{x:0.5},"!\n1","@\n2\n\n²"],
        [{w:1.5},"Tab","Q",{x:0.25,w:1.25,h:2,w2:1.5,h2:1,x2:-0.25},"Enter"],
        [{w:1.75,l:true},"Caps",{n:true},"F"],
        [{r:15,rx:4,ry:5,y:0},"turned",{d:true},"only a label"],
        [{r:0,rx:0,ry:0,y:3,a:7,w:6.25},""]"##;
    for t in [text.to_string(), format!("[{{\"name\":\"mine\"}},{text}]")] {
        let keys = from_kle(&t).unwrap();
        assert_eq!(keys.len(), 10);
        let find = |m: &str| keys.iter().find(|k| k.main == m).unwrap();
        assert_eq!((find("1").shift.as_str(), find("2").alt.as_str()), ("!", "²"));
        assert_eq!(find("1").at.x - find("Esc").at.x, 1.5);
        assert_eq!((find("Enter").outline, find("Caps").outline, find("F").homing), (Outline::IsoEnter, Outline::Stepped, Homing::Bar));
        assert_eq!(find("turned").turn, -15.0);
        assert_eq!(find("").dish, Some(Dish::Arched));
    }
    assert!(from_kle("hello").is_err() && from_kle("").is_err() && from_kle("[[[[").is_err() && from_kle("[\"a").is_err());
}

#[test]
fn switches_from_a_board() {
    let part = |name: &str, r: &str, at: &str| format!("(footprint \"{name}\"\n(layer \"F.Cu\")\n(at {at})\n(property \"Reference\" \"{r}\" (at 0 -8 0) (effects)))\n");
    let board = format!(
        "(kicad_pcb (version 1)\n{}{}{}{}{}(gr_line (start 0 0)))",
        part("Keys:Hotswap_MX_1.00u", "S1", "100 50"),
        part("Keys:Hotswap_MX_1.00u", "S2", "119.05 50 180"),
        part("Keys:Hotswap_MX_2.00u_90deg", "S3", "138.1 59.525"),
        part("Keys:MX_6.25u", "S4", "119.05 88.1"),
        part("Diode_THT:D_DO-35", "D1", "100 60"),
    );
    let keys = from_board(&board).unwrap();
    assert_eq!(keys.len(), 4);
    assert!((keys[1].at.x - keys[0].at.x - 1.0).abs() < 1e-9);
    assert_eq!((keys[1].turn, keys[2].size, keys[3].size.x), (0.0, DVec2::new(1.0, 2.0), 6.25));
    // The tall key belongs to the back row.
    assert!(keys[0].row == keys[2].row && keys[0].row < keys[3].row);
    assert!(from_board("(kicad_sch)").is_err());
}

fn keyboard(keys: Vec<Key>) -> (ekcad_core::design::Design, u32) {
    use ekcad_core::design::{Design, Op};
    let mut set = KeySet::default();
    set.add(keys);
    let mut d = Design::default();
    let step = d.add(Op::Keys { keys: set }, vec![]);
    d.fit_copies();
    (d, step)
}

#[test]
fn a_set_in_a_design_keeps_its_bodies_apart() {
    use ekcad_core::design::{BodyId, Op};
    use ekcad_core::eval::Evaluator;
    let (mut d, step) = keyboard(vec![key("A"), Key { at: DVec2::X, ..key("B") }, Key { at: DVec2::X * 2.0, ..key("C") }]);
    let mut e = Evaluator::default();
    let made = e.run(&d);
    assert!(made.problems.is_empty(), "{:?}", made.problems);
    assert_eq!(made.bodies.iter().map(|b| b.place.pos.x).collect::<Vec<_>>(), [0.0, PITCH, 2.0 * PITCH]);
    // One that is deleted leaves the others as they are, and its number is free.
    d.out_mut(BodyId(step, 2)).unwrap().color = Some(3);
    d.remove_body(BodyId(step, 1));
    d.fit_copies();
    let set = |d: &ekcad_core::design::Design| if let Op::Keys { keys } = &d.step(step).unwrap().op { keys.clone() } else { panic!() };
    assert_eq!(set(&d).keys.iter().map(|k| k.id).collect::<Vec<_>>(), [0, 2]);
    let made = e.run(&d);
    assert_eq!(made.bodies.iter().map(|b| b.id.1).collect::<Vec<_>>(), [0, 2]);
    assert_eq!(made.bodies[1].part.colors().unwrap().into_iter().collect::<Vec<_>>(), [3]);
    if let Op::Keys { keys } = &mut d.step_mut(step).unwrap().op {
        assert_eq!(keys.add(vec![key("D")]), [1]);
        keys.style.set("apart", Value::On(true)).unwrap();
    }
    d.fit_copies();
    let made = e.run(&d);
    assert_eq!(made.bodies.iter().map(|b| b.id.1).collect::<Vec<_>>(), [0, 1, 2, 128, 129, 130]);
    assert_eq!(set(&d).body_name(129), "Key D, stem");
    // The file brings everything back.
    let path = std::env::temp_dir().join(format!("ekcad-keys-{}.ekcad", std::process::id()));
    ekcad_core::file::save(&path, &d, &e.last).unwrap();
    let (back, last) = ekcad_core::file::load(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(set(&back), set(&d));
    assert_eq!(Evaluator::with(last).run(&back).bodies.len(), 6);
    // Taking one out leaves a set with only that one.
    let mut one = d.extract(&[BodyId(step, 2)]);
    one.fit_copies();
    assert_eq!(one.steps[0].outs.iter().filter(|o| !o.removed).count(), 1);
}

#[test]
fn clickers_and_fit_strips_can_be_printed() {
    use ekcad_core::object::Object;
    let make = |maker: &str, set: &[(&str, &str)]| {
        let mut o = Object::new(maker).unwrap();
        set.iter().for_each(|(k, v)| o.set(k, (*v).into()).unwrap());
        let v: Vec<f64> = o.formulas().iter().map(|f| f.parse().unwrap()).collect();
        let g = o.given(&v, None).unwrap();
        let parts = (g.maker.build)(&g).unwrap_or_else(|e| panic!("{maker} {set:?}: {e}")).0;
        assert_eq!(parts.len(), (g.maker.pieces)(&g).len());
        for (i, p) in parts.iter().enumerate() {
            assert!(p.trimesh().unwrap().is_watertight(), "{maker} {set:?} {i}");
            assert!(p.bounds.min.z.abs() < 0.01, "{maker} {set:?} {i} is at {}", p.bounds.min.z);
            for q in &parts[i + 1..] {
                assert!((0..2).any(|k| p.bounds.max[k] <= q.bounds.min[k] || q.bounds.max[k] <= p.bounds.min[k]), "{set:?} overlap");
            }
        }
        parts
    };
    for keys in ["1", "2", "3", "4", "square"] {
        for stem in ["mx", "box", "choc"] {
            make("clicker", &[("keys", keys), ("stem", stem)]);
        }
    }
    for stem in ["mx", "box", "choc", "alps"] {
        make("fitStrip", &[("stem", stem)]);
    }
    let strip = &make("fitStrip", &[("count", "3"), ("first", "0.1"), ("step", "0.1")])[0];
    for (i, room) in [0.1, 0.2, 0.3].iter().enumerate() {
        use glam::Vec3;
        let from = Vec3::new(i as f32 * 13.0 - 13.0, 2.8, 5.0);
        let wide: f64 = [Vec3::X, -Vec3::X].iter().map(|d| strip.raycast(from, *d).unwrap().0 as f64).sum();
        assert!((wide - 4.1 - room).abs() < 0.01, "{room}: {wide}");
    }
}

/// Caps in a size of one's own keep their gap when the keys are closer
/// together, and so do those of the low profile.
#[test]
fn own_sizes_follow_the_distance_between_keys() {
    let wide = |style: &[(&str, Value)], size: DVec2| {
        let m = made(style, Key { size, ..key("") }).unwrap().0.trimesh().unwrap();
        let (a, b) = m.positions.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.x), b.max(p.x)));
        (b - a) as f64
    };
    let own = |pitch: &str| vec![("profile", "own".into()), ("pitchX", Value::from(pitch)), ("pitchY", pitch.into())];
    let normal = wide(&own("19.05"), DVec2::ONE);
    for pitch in ["17", "18", "19.05", "21"] {
        // The size that was set is the size of a cap of one unit.
        assert!((wide(&own(pitch), DVec2::ONE) - normal).abs() < 0.01, "{pitch}");
        let by = pitch.parse::<f64>().unwrap();
        assert!((wide(&own(pitch), DVec2::new(2.0, 1.0)) - normal - by).abs() < 0.01, "{pitch}");
    }
}
