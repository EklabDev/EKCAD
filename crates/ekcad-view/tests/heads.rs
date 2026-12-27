//! Heads, through the engine as the interface uses it.
#[path = "common/app.rs"]
mod app;
use app::*;
use ekcad_core::design::BodyId;
use ekcad_core::object::Value;
use ekcad_view::engine::*;

fn act(app: &mut App, action: HeadEdit) -> HeadState {
    app.act(Command::Head { action, gesture: 0 }).head.expect("the head is open")
}
fn set(app: &mut App, key: &str, value: Value) -> HeadState {
    act(app, HeadEdit::Style { action: ObjectEdit::Set { key: key.into(), value } })
}
fn value(h: &HeadState, key: &str) -> Option<Value> {
    h.style.settings.iter().find(|s| s.setting.key == key).and_then(|s| s.value.clone())
}

#[test]
fn a_head_from_start_to_done() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let h = act(&mut app, HeadEdit::Open { step: None });
    assert!(app.last.warning.is_none() && app.last.steps[0].problem.is_none(), "{:?}", app.last.steps);
    assert_eq!((app.last.steps.len(), app.last.steps[0].kind.as_ref(), app.last.bodies.len()), (1, "head", 11));
    assert!(h.facts.rows.len() > 4 && !h.removed);
    assert_eq!(h.picked.len(), 5, "at first it is the standard of every group: {:?}", h.picked);

    // Something from the shelf is one step for undo.
    let h = act(&mut app, HeadEdit::Pick { group: "Eyes".into(), name: "Large".into() });
    assert!(h.picked.contains(&("Eyes", "Large")) && !h.picked.contains(&("Eyes", "Standard")));
    assert_eq!(value(&h, "eyeTall"), Some("122".into()));
    app.act(Command::Undo);
    let h = app.last.head.clone().unwrap();
    assert!(h.picked.contains(&("Eyes", "Standard")));

    // What a style does not have is not offered.
    let h = set(&mut app, "style", "furry".into());
    assert!(value(&h, "muzzle").is_some() && value(&h, "nose").is_none() && value(&h, "brows").is_none());
    assert_eq!(app.last.bodies.len(), 12);

    let h = act(&mut app, HeadEdit::Rename { name: "  Mia ".into() });
    assert_eq!((h.name.as_str(), app.last.steps[0].name.as_str()), ("Mia", "Mia"));

    let step = h.step;
    let s = app.act(Command::Head { action: HeadEdit::Close, gesture: 0 });
    assert!(s.head.is_none() && s.selection.len() == 12);
    // Opened again from the timeline, it is the same one.
    assert_eq!(app.act(Command::EditStep { step }).head.unwrap().step, step);
    // Undo to before it was there closes the mode.
    for _ in 0..3 {
        app.act(Command::Undo);
    }
    assert!(app.last.head.is_none() && app.last.steps.is_empty(), "{:?}", app.last.steps);
}

#[test]
fn deleted_pieces_come_back_and_copies_are_whole() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let h = act(&mut app, HeadEdit::Open { step: None });
    app.act(Command::Head { action: HeadEdit::Close, gesture: 0 });
    let back = app.last.bodies.iter().find(|b| b.name == "Back of the head").unwrap().id;
    app.act(Command::Select { ids: vec![BodyId(back.0, back.1)], extend: false });
    app.act(Command::Delete);
    assert_eq!(app.last.bodies.len(), 10);
    let h = act(&mut app, HeadEdit::Open { step: Some(h.step) });
    assert!(h.removed);
    assert!(!act(&mut app, HeadEdit::Restore).removed);
    assert_eq!(app.last.bodies.len(), 11);
    app.act(Command::Head { action: HeadEdit::Close, gesture: 0 });
    app.act(Command::SelectAll);
    app.act(Command::Duplicate);
    assert_eq!((app.last.bodies.len(), app.last.steps.len()), (22, 2));
    // Deleting all pieces takes the step along.
    app.act(Command::Delete);
    assert_eq!((app.last.bodies.len(), app.last.steps.len()), (11, 1));
}

#[test]
fn another_mode_closes_the_head() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    act(&mut app, HeadEdit::Open { step: None });
    let s = app.act(Command::Keys { action: KeyEdit::Open { step: None }, gesture: 0 });
    assert!(s.head.is_none() && s.keys.is_some());
    let s = app.act(Command::Head { action: HeadEdit::Open { step: None }, gesture: 0 });
    assert!(s.head.is_some() && s.keys.is_none());
    // Something late for a mode that was left does nothing.
    app.act(Command::Head { action: HeadEdit::Close, gesture: 0 });
    let steps = app.last.steps.len();
    let s = app.act(Command::Head { action: HeadEdit::Pick { group: "Eyes".into(), name: "Large".into() }, gesture: 0 });
    assert!(s.head.is_none() && s.steps.len() == steps);
}

#[test]
fn it_is_looked_at_from_its_own_front() {
    use std::f32::consts::{FRAC_PI_2, TAU};
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let h = act(&mut app, HeadEdit::Open { step: None });
    let mut look = |app: &mut App, yaw: f32| {
        act(app, HeadEdit::Look { yaw });
        std::thread::sleep(std::time::Duration::from_millis(500));
        app.settle();
        app.last.look.get()
    };
    let near = |a: [f32; 2], yaw: f32| ((a[0] - yaw + TAU / 2.0).rem_euclid(TAU) - TAU / 2.0).abs() < 0.01 && a[1].abs() < 0.01;
    let at = look(&mut app, -FRAC_PI_2);
    assert!(near(at, -FRAC_PI_2), "{at:?}");
    // Turned by a quarter, its face is on another side.
    app.act(Command::Head { action: HeadEdit::Close, gesture: 0 });
    app.act(Command::Select { ids: vec![BodyId(h.step, 0)], extend: false });
    app.act(Command::SetRotation { axis: 2, value: 90.0 });
    act(&mut app, HeadEdit::Open { step: Some(h.step) });
    let at = look(&mut app, -FRAC_PI_2);
    assert!(near(at, 0.0), "{at:?}");
}
