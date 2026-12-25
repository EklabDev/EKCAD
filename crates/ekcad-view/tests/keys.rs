//! Keyboard mode, through the engine as the interface uses it.
#[path = "common/app.rs"]
mod app;
use app::*;
use ekcad_core::keycap::{Outline, Row};
use ekcad_core::layouts::Plan;
use ekcad_core::object::Value;
use ekcad_view::engine::*;
use glam::DVec2;

fn act(app: &mut App, action: KeyEdit) -> KeyState {
    app.act(Command::Keys { action, gesture: 0 }).keys.expect("the mode is open")
}
fn plan(iso: bool) -> KeyEdit {
    KeyEdit::Ready { plan: Plan { size: "full".into(), iso, language: "uk".into(), stepped: true } }
}
fn style(key: &str, value: Value) -> KeyEdit {
    KeyEdit::Style { action: ObjectEdit::Set { key: key.into(), value } }
}
fn change(keys: &[u32], json: &str) -> KeyEdit {
    KeyEdit::Set { keys: keys.into(), change: serde_json::from_str(json).unwrap() }
}

#[test]
fn a_whole_keyboard_from_start_to_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let k = act(&mut app, KeyEdit::Open { step: None });
    assert!(k.step.is_none() && k.keys.is_empty() && app.last.steps.is_empty());
    // Settings can be made before there is a key.
    act(&mut app, style("profile", "sa".into()));
    let k = act(&mut app, plan(true));
    assert_eq!((k.keys.len(), app.last.bodies.len(), k.overlap.len()), (105, 105, 0));
    assert!(app.last.steps[0].problem.is_none() && app.last.steps[0].note.is_none(), "{:?}", app.last.steps[0]);
    assert!(k.style.settings.iter().any(|s| s.value == Some("sa".into())));
    app.shot("keys-iso-sa");
    act(&mut app, style("profile", "cherry".into()));
    act(&mut app, style("spot", "corner".into()));
    act(&mut app, style("color2", Value::Color(3)));
    act(&mut app, style("ink2", Value::Color(6)));
    app.shot("keys-iso-cherry");

    // Undo goes back over all of it, and the mode stays open.
    for _ in 0..5 {
        app.act(Command::Undo);
    }
    let k = app.last.keys.clone().unwrap();
    assert!(k.step.is_none() && app.last.bodies.is_empty());
    for _ in 0..5 {
        app.act(Command::Redo);
    }
    assert_eq!(app.last.keys.as_ref().unwrap().keys.len(), 105);

    let path = dir.path().join("board.ekcad");
    app.send(Command::Save { path: path.clone() });
    app.until("saved", |s| !s.unsaved);
    let step = app.last.keys.as_ref().unwrap().step;
    app.act(Command::Open { path });
    let s = app.until("opened", |s| s.bodies.len() == 105 && s.busy.is_none());
    assert!(s.keys.is_none());
    let k = act(&mut app, KeyEdit::Open { step });
    assert_eq!(k.keys.len(), 105);
    for (file, least) in [("board.stl", 1_000_000), ("board.3mf", 100_000)] {
        let path = dir.path().join(file);
        app.send(Command::Export { path: path.clone(), open: false, selected: false });
        let began = std::time::Instant::now();
        while std::fs::metadata(&path).map_or(0, |m| m.len()) < least {
            assert!(began.elapsed().as_secs() < 20, "{file} was not written");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

#[test]
fn keys_are_added_changed_moved_and_removed() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    act(&mut app, KeyEdit::Open { step: None });
    act(&mut app, KeyEdit::Add { size: DVec2::ONE, outline: Outline::Plain });
    act(&mut app, KeyEdit::Add { size: DVec2::new(1.5, 1.0), outline: Outline::Plain });
    let k = act(&mut app, KeyEdit::Add { size: DVec2::ONE, outline: Outline::IsoEnter });
    assert_eq!(k.keys.iter().map(|k| k.key.at.x).collect::<Vec<_>>(), [0.0, 1.25, 2.875]);
    assert_eq!((k.picked.as_slice(), k.keys[2].key.size, k.overlap.len()), (&[2][..], DVec2::new(1.25, 2.0), 0));
    let k = act(&mut app, change(&[0], r#"{"main":"Tab","row":"top","size":[2,1],"color":4,"id":77}"#));
    let key = &k.keys[0].key;
    assert_eq!((key.id, key.main.as_str(), key.row, key.at.x), (0, "Tab", Row::Top, 0.5));
    assert_eq!(k.overlap, [0, 1]);
    assert!(app.last.bodies[0].name == "Key Tab");
    act(&mut app, change(&[0], r#"{"row":"sideways"}"#));
    assert!(app.last.warning.is_some());
    // A key takes the row of the place it is moved to.
    let k = act(&mut app, KeyEdit::Add { size: DVec2::ONE, outline: Outline::Plain });
    let new = k.picked[0];
    act(&mut app, KeyEdit::Move { keys: vec![new], by: DVec2::new(0.0, -3.0) });
    let k = act(&mut app, change(&[new], r#"{"row":"space"}"#));
    assert_eq!(k.keys[3].key.row, Row::Space);
    let k = act(&mut app, KeyEdit::Move { keys: vec![new], by: DVec2::new(3.0, 3.0) });
    assert_eq!(k.keys[3].key.row, Row::Home);
    let k = act(&mut app, KeyEdit::Duplicate { keys: vec![new] });
    assert_eq!((k.keys.len(), k.picked.len()), (5, 1));
    // Beside a key that has a neighbour it goes past that.
    act(&mut app, KeyEdit::Pick { keys: vec![0], extend: false });
    let k = act(&mut app, KeyEdit::Add { size: DVec2::ONE, outline: Outline::Plain });
    let added = k.picked[0];
    assert!(!k.overlap.contains(&added), "{:?}", k.overlap);
    act(&mut app, KeyEdit::Remove { keys: vec![added] });
    // One is taken out and another one put in: it gets the free place.
    act(&mut app, KeyEdit::Remove { keys: vec![1] });
    let k = act(&mut app, KeyEdit::Add { size: DVec2::ONE, outline: Outline::Plain });
    assert_eq!((k.picked.as_slice(), app.last.bodies.len()), (&[1][..], 5));
    // Without any key there is no step, and undo brings it back.
    let all = k.keys.iter().map(|k| k.key.id).collect();
    let k = act(&mut app, KeyEdit::Remove { keys: all });
    assert!(k.step.is_none() && app.last.steps.is_empty());
    app.act(Command::Undo);
    assert_eq!(app.last.keys.as_ref().unwrap().keys.len(), 5);
    // Leaving the mode picks all caps, and one can be deleted there as well.
    app.act(Command::Keys { action: KeyEdit::Close, gesture: 0 });
    assert_eq!(app.last.selection.len(), 5);
    let id = app.last.selection[0];
    app.act(Command::Select { ids: vec![ekcad_core::design::BodyId(id.0, id.1)], extend: false });
    let s = app.act(Command::Delete);
    assert_eq!(s.bodies.len(), 4);
}

#[test]
fn layouts_and_drawings_come_from_files() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let kle = dir.path().join("Pad.json");
    std::fs::write(&kle, r#"[["7","8"],["4","5"]]"#).unwrap();
    act(&mut app, KeyEdit::Open { step: None });
    let k = act(&mut app, KeyEdit::Import { path: kle });
    assert_eq!((k.keys.len(), app.last.steps[0].name.as_str()), (4, "Pad"));
    let bad = dir.path().join("bad.json");
    std::fs::write(&bad, "nothing").unwrap();
    let k = act(&mut app, KeyEdit::Import { path: bad });
    assert!(k.keys.len() == 4 && app.last.warning.is_some(), "the keys stay");
    let svg = dir.path().join("ring.svg");
    std::fs::write(&svg, r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="M0 0H10V10H0zM3 3V7H7V3z" fill="#000"/></svg>"##).unwrap();
    let k = act(&mut app, KeyEdit::Art { keys: vec![0], path: svg });
    assert_eq!(k.keys[0].art_name.as_deref(), Some("ring"));
    let k = act(&mut app, change(&[0], r#"{"row":"number"}"#));
    assert!(k.keys[0].art_name.is_some());
    app.shot("keys-pad");
    assert!(act(&mut app, change(&[0], r#"{"art":null}"#)).keys[0].art_name.is_none());
}
