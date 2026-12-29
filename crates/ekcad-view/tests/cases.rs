//! Keyboard cases, through the engine as the interface uses it.
#[path = "common/app.rs"]
mod app;
use app::*;
use ekcad_core::case::Face;
use ekcad_core::keycap::Outline;
use ekcad_core::layouts::Plan;
use ekcad_core::object::Value;
use ekcad_view::engine::*;
use glam::DVec2;
use std::path::{Path, PathBuf};

fn act(app: &mut App, action: CaseEdit) -> CaseState {
    app.act(Command::Case { action, gesture: 0 }).case.expect("the case is open")
}
fn set(app: &mut App, key: &str, value: Value) -> CaseState {
    act(app, CaseEdit::Style { action: ObjectEdit::Set { key: key.into(), value } })
}
fn row(c: &CaseState, name: &str) -> String {
    c.facts.rows.iter().find(|r| r.0 == name).unwrap_or_else(|| panic!("no {name}: {:?}", c.facts.rows)).1.clone()
}

/// Four by three keys, a controller at the back and four screw holes.
fn board(folder: &Path, name: &str, columns: usize) -> PathBuf {
    let mut s = String::from("(kicad_pcb (version 20240108) (general (thickness 1.6))\n");
    for i in 0..columns * 3 {
        let (x, y) = (100.0 + (i % columns) as f64 * 19.05, 100.0 + (i / columns) as f64 * 19.05);
        s += &format!(
            "(footprint \"Lib:MX_Hotswap_1.00u\" (layer \"F.Cu\") (at {x} {y}) (property \"Reference\" \"SW{}\" (at 0 0))
              (pad \"\" np_thru_hole circle (at 0 0) (size 4 4) (drill 4)) (pad \"\" np_thru_hole circle (at -5.08 0) (size 1.75 1.75) (drill 1.75))
              (pad \"\" np_thru_hole circle (at 5.08 0) (size 1.75 1.75) (drill 1.75)) (pad \"\" np_thru_hole circle (at -3.81 -2.54) (size 3 3) (drill 3))
              (pad \"\" np_thru_hole circle (at 2.54 -5.08) (size 3 3) (drill 3)))\n",
            i + 1
        );
    }
    let (x0, x1, y0, y1) = (84.0, 100.0 + (columns - 1) as f64 * 19.05 + 16.0, 62.0, 154.0);
    s += "(footprint \"Lib:RP2040_Zero\" (layer \"F.Cu\") (at 110 75) (property \"Reference\" \"U1\" (at 0 0))";
    for i in 0..18 {
        s += &format!(" (pad \"{}\" thru_hole circle (at {} {}) (size 1.6 1.6) (drill 1))", i + 1, [-7.62, 7.62][i / 9], (i % 9) as f64 * 2.54 - 10.16);
    }
    s += ")\n";
    s += &format!("(gr_rect (start {x0} {y0}) (end {x1} {y1}) (layer \"Edge.Cuts\"))\n");
    for (x, y) in [(x0 + 5.0, y0 + 5.0), (x1 - 5.0, y0 + 5.0), (x0 + 5.0, y1 - 5.0), (x1 - 5.0, y1 - 5.0)] {
        s += &format!("(footprint \"MountingHole:MountingHole_3.2mm_M3\" (layer \"F.Cu\") (at {x} {y}) (property \"Reference\" \"H1\" (at 0 0)) (pad \"\" np_thru_hole circle (at 0 0) (size 3.2 3.2) (drill 3.2)))\n");
    }
    let path = folder.join(name);
    std::fs::write(&path, s + ")").unwrap();
    path
}

#[test]
fn from_a_board_to_a_case_with_caps() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let c = act(&mut app, CaseEdit::Import { path: board(dir.path(), "pad.kicad_pcb", 4), new: true });
    assert!(app.last.warning.is_none(), "{:?}", app.last.warning);
    assert_eq!((c.switches.len(), c.posts.len(), c.openings.len(), c.sure), (12, 4, 1, true));
    assert_eq!(app.last.bodies.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), ["Case", "Plate"]);
    assert!(app.last.steps[0].problem.is_none() && c.facts.clashes.is_empty(), "{:?} {:?}", app.last.steps[0], c.facts.clashes);
    assert!(app.last.steps[0].name.contains("pad"));
    let front = row(&c, "Front height");
    app.shot("case");

    // The angle, and back again.
    let c = set(&mut app, "tilt", "10".into());
    assert_ne!(row(&c, "Back height"), front);
    app.act(Command::Undo);
    let c = act(&mut app, CaseEdit::Confirm);
    assert_eq!(row(&c, "Front height"), front);

    // Caps for its switches land on them.
    let c = act(&mut app, CaseEdit::MakeCaps);
    assert!(c.caps.is_some() && c.show_caps && app.last.bodies.len() == 14, "{}", app.last.bodies.len());
    let c = act(&mut app, CaseEdit::PlaceCaps { flat: false });
    assert!(app.last.warning.is_none() && c.facts.clashes.is_empty(), "{:?} {:?}", app.last.warning, c.facts.clashes);
    app.shot("case-caps");
    act(&mut app, CaseEdit::PlaceCaps { flat: true });
    set(&mut app, "show", "apart".into());
    app.shot("case-flat");
    let c = act(&mut app, CaseEdit::PlaceCaps { flat: false });
    assert!(c.style.settings.iter().any(|s| s.setting.key == "show" && s.value == Some("together".into())));
    // A wall right at the caps would be hit by them.
    let c = set(&mut app, "hold", "top".into());
    assert!(app.last.steps.iter().all(|s| s.problem.is_none()), "{:?}", app.last.steps);
    app.shot("case-top");
    assert_eq!(c.style.settings.iter().filter(|s| s.setting.key == "into").count(), 1);

    // It is the same after saving and opening.
    let path = dir.path().join("case.ekcad");
    app.send(Command::Save { path: path.clone() });
    app.until("saved", |s| !s.unsaved);
    let (step, rows, bodies) = (c.step, c.facts.rows.clone(), app.last.bodies.len());
    app.act(Command::Open { path });
    let s = app.until("opened", |s| s.bodies.len() == bodies && s.busy.is_none());
    assert!(s.case.is_none());
    let c = act(&mut app, CaseEdit::Open { step });
    assert_eq!(c.facts.rows, rows);
    let out = dir.path().join("case.3mf");
    app.send(Command::Export { path: out.clone(), open: false, selected: false });
    let began = std::time::Instant::now();
    while std::fs::metadata(&out).map_or(0, |m| m.len()) < 10_000 {
        assert!(began.elapsed().as_secs() < 20, "nothing was written");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[test]
fn one_board_after_two_has_no_second_half() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let one = board(dir.path(), "one.kicad_pcb", 4);
    let (two, text) = (dir.path().join("two.kicad_pcb"), std::fs::read_to_string(&one).unwrap());
    // The same board again, further to the right.
    let more = text.lines().skip(1).collect::<Vec<_>>().join("\n").replace("(at 1", "(at 3").replace("(start 84 ", "(start 284 ").replace("(end 173.15 ", "(end 373.15 ").replace("(at 89 ", "(at 289 ");
    std::fs::write(&two, text.trim_end().strip_suffix(')').unwrap().to_string() + &more).unwrap();
    let half = |c: &CaseState| c.style.settings.iter().find(|s| s.setting.key == "half").unwrap().value.clone();
    let c = act(&mut app, CaseEdit::Import { path: two.clone(), new: true });
    assert_eq!((c.switches.len(), app.last.bodies.len(), half(&c)), (24, 4, Some("left".into())));
    let c = act(&mut app, CaseEdit::Import { path: one.clone(), new: false });
    assert_eq!((c.switches.len(), app.last.bodies.len(), half(&c)), (12, 2, Some("one".into())));
    // What was chosen for one board stays with the next.
    set(&mut app, "half", "right".into());
    let c = act(&mut app, CaseEdit::Import { path: one, new: false });
    assert_eq!((app.last.bodies.len(), half(&c)), (4, Some("right".into())));
}

#[test]
fn openings_posts_and_switches_are_edited() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    act(&mut app, CaseEdit::Import { path: board(dir.path(), "a.kicad_pcb", 4), new: true });
    // An opening goes to the nearest edge and looks out from there.
    let c = act(&mut app, CaseEdit::AddOpening { face: Face::Side, at: DVec2::new(500.0, 3.0) });
    let o = c.openings.last().unwrap().clone();
    assert!((o.way - DVec2::X).length() < 1e-9 && (o.at.y - 3.0).abs() < 1e-9 && o.at.x > 40.0, "{o:?}");
    let change = |json: &str| serde_json::from_str(json).unwrap();
    let c = act(&mut app, CaseEdit::SetOpening { id: o.id, change: change(r#"{"size":[12,900],"name":"Knob","id":99}"#) });
    let n = c.openings.last().unwrap();
    assert_eq!((n.id, n.name.as_str(), n.size), (o.id, "Knob", DVec2::new(12.0, 80.0)));
    act(&mut app, CaseEdit::SetOpening { id: o.id, change: change(r#"{"size":"large"}"#) });
    assert!(app.last.warning.is_some());
    let c = act(&mut app, CaseEdit::Move { thing: Thing::Opening(o.id), to: DVec2::new(0.0, -300.0) });
    assert!((c.openings.last().unwrap().way + DVec2::Y).length() < 1e-9 && app.last.warning.is_none());
    act(&mut app, CaseEdit::AddOpening { face: Face::Bottom, at: DVec2::new(3.0, 3.0) });
    let c = act(&mut app, CaseEdit::ResetOpenings);
    assert_eq!(c.openings.len(), 1);

    // A post under a socket is told, and undo takes it back.
    let under = c.switches[5].at + DVec2::new(0.0, 4.0);
    let c = act(&mut app, CaseEdit::AddPost { at: under, hole: 0.0 });
    assert!(c.facts.clashes.iter().any(|k| k.text.contains("socket")), "{:?}", c.facts.clashes);
    app.act(Command::Undo);
    let c = app.last.case.clone().unwrap();
    assert_eq!((c.posts.len(), c.facts.clashes.len()), (4, 0));
    act(&mut app, CaseEdit::AddPost { at: DVec2::NAN, hole: 0.0 });
    assert!(app.last.warning.is_some());

    let c = act(&mut app, CaseEdit::Switches { list: vec![0, 1, 700], on: Some(false), kind: None, hotswap: None });
    assert_eq!(c.switches.iter().filter(|s| s.on).count(), 10);
    act(&mut app, CaseEdit::Thickness { value: 90.0 });
    assert!(app.last.warning.is_some());

    // Another board keeps the settings.
    set(&mut app, "tilt", "9".into());
    let c = act(&mut app, CaseEdit::Import { path: board(dir.path(), "b.kicad_pcb", 6), new: false });
    assert_eq!(c.switches.len(), 18);
    assert!(c.style.settings.iter().any(|s| s.setting.key == "tilt" && s.value == Some("9".into())));
    assert_eq!(app.last.steps.len(), 1);
    // A file that is no board changes nothing.
    std::fs::write(dir.path().join("no.kicad_pcb"), "nothing").unwrap();
    let c = act(&mut app, CaseEdit::Import { path: dir.path().join("no.kicad_pcb"), new: false });
    assert!(app.last.warning.is_some() && c.switches.len() == 18);
    assert!(app.act(Command::Case { action: CaseEdit::Close, gesture: 0 }).case.is_none());
}

#[test]
fn a_case_goes_to_another_design_with_or_without_its_caps() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let step = act(&mut app, CaseEdit::Import { path: board(dir.path(), "a.kicad_pcb", 4), new: true }).step;
    act(&mut app, CaseEdit::MakeCaps);
    app.act(Command::Case { action: CaseEdit::Close, gesture: 0 });
    let path = dir.path().join("a.ekcad");
    app.send(Command::Save { path: path.clone() });
    app.until("saved", |s| !s.unsaved);
    for with in [false, true] {
        app.act(Command::Open { path: path.clone() });
        app.until("opened", |s| s.bodies.len() == 14 && s.busy.is_none());
        if with { app.act(Command::SelectAll) } else { app.select(&[0, 8].map(|i| ekcad_core::design::BodyId(step, i))) };
        app.act(Command::Copy);
        app.act(Command::New);
        let s = app.act(Command::Paste);
        assert_eq!((s.steps.len(), s.bodies.len()), if with { (2, 14) } else { (1, 2) });
        assert!(s.steps.iter().all(|s| s.problem.is_none()), "{:?}", s.steps);
        let id = s.steps.iter().find(|s| s.kind == "case").unwrap().id;
        assert_eq!(act(&mut app, CaseEdit::Open { step: id }).caps.is_some(), with);
    }
}

#[test]
fn an_outline_can_be_drawn_and_used() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let c = act(&mut app, CaseEdit::Import { path: board(dir.path(), "a.kicad_pcb", 4), new: true });
    let (step, size) = (c.step, row(&c, "Size"));
    let s = app.act(Command::Case { action: CaseEdit::DrawOutline, gesture: 0 });
    assert!(s.case.is_none() && s.sketch.is_some());
    app.act(Command::Make { action: Make::Finish });
    let c = act(&mut app, CaseEdit::Open { step });
    assert!(c.outline.is_some() && app.last.steps.iter().all(|s| s.problem.is_none()), "{:?}", app.last.steps);
    assert_eq!(row(&c, "Size"), size);
    // Without the sketch the case goes back to an even margin.
    let c = act(&mut app, CaseEdit::Outline { sketch: None });
    assert_eq!((c.outline, row(&c, "Size")), (None, size));
}

/// A number that was just typed counts for the button that is clicked next.
#[test]
fn buttons_wait_for_the_case() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let step = act(&mut app, CaseEdit::Import { path: board(dir.path(), "a.kicad_pcb", 4), new: true }).step;
    let caps = act(&mut app, CaseEdit::MakeCaps).caps.unwrap();
    let both = |app: &mut App, key: &str, value: &str, action: CaseEdit| {
        let style = ObjectEdit::Set { key: key.into(), value: value.into() };
        app.send(Command::Case { action: CaseEdit::Style { action: style }, gesture: 0 });
        app.act(Command::Case { action, gesture: 0 });
    };
    let first = |app: &mut App| {
        app.act(Command::Case { action: CaseEdit::Close, gesture: 0 });
        let at = position(&app.select(&[ekcad_core::design::BodyId(caps, 0)]));
        act(app, CaseEdit::Open { step });
        at
    };
    let old = first(&mut app);
    both(&mut app, "tilt", "15", CaseEdit::PlaceCaps { flat: false });
    let at_once = first(&mut app);
    act(&mut app, CaseEdit::PlaceCaps { flat: false });
    near(at_once, first(&mut app), 1e-6);
    assert!(at_once[2] > old[2] + 3.0, "{old:?} {at_once:?}");

    let size = row(app.last.case.as_ref().unwrap(), "Size");
    both(&mut app, "wall", "10", CaseEdit::DrawOutline);
    app.until("the sketch", |s| s.sketch.is_some());
    app.act(Command::Make { action: Make::Finish });
    assert_ne!(row(&act(&mut app, CaseEdit::Open { step }), "Size"), size);
}

#[test]
fn a_case_around_keys_without_a_board() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let keys = |app: &mut App, action| app.act(Command::Keys { action, gesture: 0 });
    keys(&mut app, KeyEdit::Open { step: None });
    let s = keys(&mut app, KeyEdit::Ready { plan: Plan { size: "60".into(), iso: true, language: "uk".into(), stepped: false } });
    let k = s.keys.unwrap();
    let c = act(&mut app, CaseEdit::Around { step: k.step.unwrap() });
    assert!(app.last.keys.is_none());
    assert_eq!((c.switches.len(), c.caps), (k.keys.len(), k.step));
    assert!(app.last.steps.iter().all(|s| s.problem.is_none()), "{:?}", app.last.steps);
    act(&mut app, CaseEdit::PlaceCaps { flat: false });
    app.shot("case-around");
    // Opening the caps closes the case.
    let s = keys(&mut app, KeyEdit::Open { step: k.step });
    assert!(s.case.is_none() && s.keys.is_some());
    // A cap of the same kind cannot be made to depend on the case.
    keys(&mut app, KeyEdit::Add { size: DVec2::ONE, outline: Outline::Plain });
    assert!(app.last.steps.iter().all(|s| s.problem.is_none()), "{:?}", app.last.steps);
}

/// Caps are on a case that is put together, and flat beside one that is not.
#[test]
fn caps_go_where_the_case_is() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let step = act(&mut app, CaseEdit::Import { path: board(dir.path(), "a.kicad_pcb", 4), new: true }).step;
    let first = |app: &mut App, step: u32, caps: u32| {
        app.act(Command::Case { action: CaseEdit::Close, gesture: 0 });
        let at = position(&app.select(&[ekcad_core::design::BodyId(caps, 0)]));
        act(app, CaseEdit::Open { step });
        at
    };
    set(&mut app, "half", "left".into());
    set(&mut app, "show", "apart".into());
    let caps = act(&mut app, CaseEdit::MakeCaps).caps.unwrap();
    let flat = first(&mut app, step, caps);
    assert!(flat[2].abs() < 0.01 && flat[1] < -50.0, "{flat:?}");
    act(&mut app, CaseEdit::PlaceCaps { flat: false });
    let on = first(&mut app, step, caps);
    // On the left half, and not between the two.
    assert!(on[0] < -100.0 && on[2] > 15.0, "{on:?}");
    act(&mut app, CaseEdit::PlaceCaps { flat: false });
    near(first(&mut app, step, caps), on, 1e-6);
    set(&mut app, "show", "apart".into());
    near(first(&mut app, step, caps), flat, 1e-6);
    // One step back for both.
    app.act(Command::Undo);
    near(first(&mut app, step, caps), on, 1e-6);
    set(&mut app, "show", "apart".into());
    set(&mut app, "show", "together".into());
    near(first(&mut app, step, caps), on, 1e-6);

    // Also on a case that is made around keys.
    app.act(Command::New);
    app.act(Command::Keys { action: KeyEdit::Open { step: None }, gesture: 0 });
    let s = app.act(Command::Keys { action: KeyEdit::Add { size: DVec2::ONE, outline: Outline::Plain }, gesture: 0 });
    let keys = s.keys.unwrap().step.unwrap();
    let step = act(&mut app, CaseEdit::Around { step: keys }).step;
    assert!(first(&mut app, step, keys)[2] > 15.0);
    let s = app.act(Command::Undo);
    assert!(s.steps.len() == 1 && position(&app.select(&[ekcad_core::design::BodyId(keys, 0)]))[2].abs() < 0.01);
}

#[test]
fn pieces_that_come_later_are_where_the_case_is() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let step = act(&mut app, CaseEdit::Import { path: board(dir.path(), "a.kicad_pcb", 4), new: true }).step;
    app.act(Command::Case { action: CaseEdit::Close, gesture: 0 });
    app.act(Command::SelectAll);
    app.act(Command::SetPosition { axis: 0, value: 200.0 });
    act(&mut app, CaseEdit::Open { step });
    set(&mut app, "hold", "top".into());
    app.act(Command::Case { action: CaseEdit::Close, gesture: 0 });
    let top = app.last.bodies.iter().find(|b| b.name == "Top").unwrap().id;
    let s = app.select(&[ekcad_core::design::BodyId(top.0, top.1)]);
    assert!((position(&s)[0] - 200.0).abs() < 0.5, "{:?}", position(&s));
}

/// A copy is as good as the case it was made from.
#[test]
fn copies_get_new_pieces_too() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let step = act(&mut app, CaseEdit::Import { path: board(dir.path(), "a.kicad_pcb", 4), new: true }).step;
    app.act(Command::Case { action: CaseEdit::Close, gesture: 0 });
    let grows = |app: &mut App, pieces: usize| {
        let step = app.last.selection[0].0;
        assert!(app.last.selection.len() == pieces && app.last.selection.iter().all(|b| b.0 == step), "{:?}", app.last.selection);
        let had = app.last.bodies.len();
        assert_eq!(act(app, CaseEdit::Open { step }).removed, pieces == 1);
        set(app, "hold", "top".into());
        assert_eq!(app.last.bodies.len(), had + 1);
        let place = |s: State, slot: u8| { let b = s.bodies.iter().find(|b| b.id.0 == step && b.id.1 == slot).unwrap().id; ekcad_core::design::BodyId(b.0, b.1) };
        app.act(Command::Case { action: CaseEdit::Close, gesture: 0 });
        let (plate, top) = (place(app.last.clone(), 8), place(app.last.clone(), 16));
        let (a, b) = (position(&app.select(&[plate])), position(&app.select(&[top])));
        assert!((a[0] - b[0]).abs() < 0.5, "{a:?} {b:?}");
    };
    app.act(Command::SelectAll);
    app.act(Command::Copy);
    app.act(Command::SavePart { name: "Case".into() });
    app.act(Command::Duplicate);
    grows(&mut app, 2);
    app.act(Command::Paste);
    grows(&mut app, 2);
    // Without the piece that was not copied.
    app.select(&[ekcad_core::design::BodyId(step, 8)]);
    app.act(Command::Duplicate);
    grows(&mut app, 1);
    app.act(Command::New);
    app.act(Command::Add { what: What::Part("Case".into()), at: None, color: 0 });
    app.until("the part", |s| s.bodies.len() == 2 && s.busy.is_none());
    grows(&mut app, 2);
}

/// Pieces can be deleted, and come back.
#[test]
fn deleted_pieces_come_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let step = act(&mut app, CaseEdit::Import { path: board(dir.path(), "a.kicad_pcb", 4), new: true }).step;
    app.act(Command::Case { action: CaseEdit::Close, gesture: 0 });
    app.select(&[ekcad_core::design::BodyId(step, 8)]);
    let s = app.act(Command::Delete);
    assert_eq!((s.bodies.len(), s.steps.len()), (1, 1));
    assert!(act(&mut app, CaseEdit::Open { step }).removed);
    assert!(!act(&mut app, CaseEdit::Restore).removed && app.last.bodies.len() == 2);
    app.act(Command::Case { action: CaseEdit::Close, gesture: 0 });
    app.act(Command::SelectAll);
    assert!(app.act(Command::Delete).steps.is_empty());
}

#[test]
fn undoing_a_new_case_goes_back_to_building() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.add(ekcad_core::shape::Kind::Box, None, 0);
    app.act(Command::Select { ids: vec![], extend: false });
    act(&mut app, CaseEdit::Import { path: board(dir.path(), "a.kicad_pcb", 4), new: true });
    assert!(app.act(Command::Undo).case.is_none());
    app.home();
    assert_eq!(app.click(at(0.0, 0.0, 10.0), false).selection.len(), 1);
}

#[test]
fn a_board_without_an_outline_gets_one() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let path = board(dir.path(), "open.kicad_pcb", 4);
    let text = std::fs::read_to_string(&path).unwrap().replace("(gr_rect", "(gr_nothing");
    std::fs::write(&path, &text).unwrap();
    let c = act(&mut app, CaseEdit::Import { path: path.clone(), new: true });
    assert!(app.last.warning.as_ref().is_some_and(|w| w.contains("no closed outline")), "{:?}", app.last.warning);
    assert!(app.last.steps[0].problem.is_none() && c.board.len() == 1 && app.last.bodies.len() == 2);
    std::fs::write(&path, "(kicad_pcb (version 20240108))").unwrap();
    let s = app.act(Command::Case { action: CaseEdit::Import { path, new: true }, gesture: 0 });
    assert_eq!(s.steps.len(), 1);
    assert!(s.warning.as_ref().is_some_and(|w| w.contains("This board is empty")), "{:?}", s.warning);
}

#[test]
fn an_outline_is_not_drawn_for_two_boards() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let path = board(dir.path(), "two.kicad_pcb", 4);
    let text = std::fs::read_to_string(&path).unwrap();
    // The same board again, further to the right.
    let more = text.lines().skip(1).collect::<Vec<_>>().join("\n").replace("(at 1", "(at 3").replace("(start 84 ", "(start 284 ").replace("(end 173.15 ", "(end 373.15 ").replace("(at 89 ", "(at 289 ");
    std::fs::write(&path, text.trim_end().strip_suffix(')').unwrap().to_string() + &more).unwrap();
    act(&mut app, CaseEdit::Import { path, new: true });
    let c = act(&mut app, CaseEdit::DrawOutline);
    assert!(c.outline.is_none() && app.last.sketch.is_none() && app.last.steps.len() == 1);
    assert!(app.last.warning.as_ref().is_some_and(|w| w.contains("Two boards")), "{:?}", app.last.warning);
}

/// Stabilizers come with a switch, and have names, colors and a way back.
#[test]
fn a_case_with_its_stabilizers() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.act(Command::Keys { action: KeyEdit::Open { step: None }, gesture: 0 });
    let s = app.act(Command::Keys { action: KeyEdit::Ready { plan: Plan { size: "60".into(), iso: false, language: "us".into(), stepped: false } }, gesture: 0 });
    let step = act(&mut app, CaseEdit::Around { step: s.keys.unwrap().step.unwrap() }).step;
    let mine = |app: &App| app.last.bodies.iter().filter(|b| b.id.0 == step).map(|b| (b.name.clone(), b.color)).collect::<Vec<_>>();
    let names = |app: &App| mine(app).into_iter().map(|b| b.0).collect::<Vec<_>>();
    let shown = |c: &CaseState, key: &str| c.style.settings.iter().any(|s| s.setting.key == key);
    set(&mut app, "split", "never".into());
    let bare = names(&app);
    assert_eq!(bare, ["Case", "Plate"]);

    let c = act(&mut app, CaseEdit::PlaceCaps { flat: false });
    assert!(shown(&c, "stabParts") && !shown(&c, "stabRoom") && !shown(&c, "stabColor"));
    let c = set(&mut app, "stabParts", Value::On(true));
    assert!(shown(&c, "stabRoom") && shown(&c, "stabCross") && shown(&c, "stabWire") && shown(&c, "stabColor"));
    assert_eq!(names(&app), ["Case", "Plate", "Housings", "Sliders", "Wires"]);
    assert!(app.last.steps.iter().all(|s| s.problem.is_none()) && c.facts.clashes.is_empty(), "{:?} {:?}", app.last.steps, c.facts.clashes);
    assert_eq!(row(&c, "Stabilizers"), "5 keys, 10 housings, 10 sliders");
    assert_eq!(row(&c, "Wire, 1.6 mm"), "4 × 44.9 mm, 1 × 121.1 mm");
    app.shot("case-stabilizers");

    // The color of the setting takes the place of what they were painted with.
    let of = |app: &App, name: &str| mine(app).into_iter().find(|b| b.0 == name).unwrap().1;
    app.act(Command::Case { action: CaseEdit::Close, gesture: 0 });
    app.select(&[8, 28, 29, 30].map(|i| ekcad_core::design::BodyId(step, i)));
    app.act(Command::SetColor { color: 6 });
    act(&mut app, CaseEdit::Open { step });
    let all = ["Plate", "Housings", "Sliders", "Wires"];
    assert_eq!(all.map(|n| of(&app, n)), [Some(6); 4]);
    set(&mut app, "stabColor", Value::Color(3));
    assert_eq!(all.map(|n| of(&app, n)), [Some(6), None, None, Some(6)]);

    let c = set(&mut app, "show", "apart".into());
    assert_eq!(names(&app), ["Case", "Plate", "Housings", "Sliders", "Bending guide"]);
    assert!(c.facts.clashes.is_empty(), "{:?}", c.facts.clashes);
    app.shot("case-stabilizers-flat");
    // The kind that needs holes in the board is not made without them.
    set(&mut app, "stabs", "board".into());
    assert_eq!(names(&app), bare);
    let note = app.last.steps.iter().find(|s| s.id == step).unwrap().note.clone();
    assert!(note.as_ref().is_some_and(|n| n.contains("No parts are made for them.")), "{note:?}");

    for want in [vec!["Case", "Plate", "Housings", "Sliders", "Bending guide"], vec!["Case", "Plate", "Housings", "Sliders", "Wires"]] {
        app.act(Command::Undo);
        assert_eq!(names(&app), want);
    }
    app.act(Command::Undo);
    assert_eq!(all.map(|n| of(&app, n)), [Some(6); 4]);
    app.act(Command::Undo);
    app.act(Command::Undo);
    assert_eq!(names(&app), bare);
    assert!(app.act(Command::Redo).case.is_some());
    assert_eq!(names(&app), ["Case", "Plate", "Housings", "Sliders", "Wires"]);
}
