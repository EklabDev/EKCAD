//! Objects made from settings, through the engine as the interface uses it.
#[path = "common/app.rs"]
mod app;
use app::*;
use ekcad_core::object::Value;
use ekcad_view::engine::*;

fn text(s: &str) -> Value {
    Value::Text(s.into())
}
fn object(s: &State) -> &ObjectState {
    s.details.as_ref().and_then(|d| d.object.as_ref()).expect("an object is selected")
}
fn edit(app: &mut App, action: ObjectEdit, gesture: u64) -> State {
    let step = object(&app.last).step;
    app.act(Command::Object { step, action, gesture })
}
fn set(app: &mut App, key: &str, value: Value) -> State {
    edit(app, ObjectEdit::Set { key: key.into(), value }, 0)
}
fn setting<'a>(s: &'a State, key: &str) -> &'a SettingState {
    object(s).settings.iter().find(|s| s.setting.key == key).unwrap_or_else(|| panic!("{key} is not shown"))
}
fn size(s: &State) -> [f64; 3] {
    s.details.as_ref().unwrap().size
}

#[test]
fn an_object_works_from_the_panel_a_file_and_undo() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let s = app.act(Command::Add { what: What::Object("storageBox".into()), at: None, color: 2 });
    assert_eq!((s.selection.len(), s.steps[0].kind.as_str(), s.steps[0].name.as_str()), (2, "object-storageBox", "Storage box"));
    assert_eq!(s.bodies.iter().map(|b| (b.name.as_str(), b.color)).collect::<Vec<_>>(), [("Box", None), ("Lid", None)]);
    assert_eq!(setting(&s, "color").value, Some(Value::Color(2)));
    assert_eq!(size(&s), [168.0, 60.0, 35.0]);
    app.shot("object-start");

    // Typing a number is one step back.
    for w in ["1", "10", "100"] {
        edit(&mut app, ObjectEdit::Set { key: "width".into(), value: text(w) }, 7);
    }
    assert_eq!(size(&app.last)[0], 208.0);
    app.act(Command::Undo);
    assert_eq!(size(&app.last)[0], 168.0);
    app.act(Command::Redo);
    assert_eq!(size(&app.last)[0], 208.0);

    // Formulas, and one that does not work.
    app.act(Command::SetParameter { old: None, name: "shelf".into(), formula: "300".into() });
    let s = set(&mut app, "width", text("shelf / 2"));
    assert_eq!((setting(&s, "width").result.as_deref(), size(&s)[0]), (Some("150"), 308.0));
    let s = set(&mut app, "depth", text("2000"));
    assert!(setting(&s, "depth").problem.as_ref().unwrap().contains("between 10 and 500 mm"));
    assert_eq!(s.bodies[1].name, "Lid", "names stay while a number is wrong");
    assert_eq!((size(&s)[0], s.steps[0].problem.is_some()), (308.0, true), "the last good box is still there");
    app.act(Command::Undo);

    // Settings come and go with what was chosen, and so do bodies.
    assert!(object(&app.last).settings.iter().all(|s| s.setting.key != "text"));
    let s = set(&mut app, "label", text("text"));
    assert_eq!(s.bodies.len(), 3);
    set(&mut app, "text", text("Bolts"));
    app.act(Command::ResetView);
    app.act(Command::Fit);
    app.shot("object-label");
    let s = set(&mut app, "lid", Value::On(false));
    assert_eq!(s.bodies.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), ["Box", "Label"]);

    let path = dir.path().join("a.ekcad");
    app.send(Command::Save { path: path.clone() });
    app.until("saved", |s| !s.unsaved && s.path.is_some());
    app.act(Command::New);
    app.send(Command::Open { path });
    app.until("opened", |s| s.busy.is_none() && s.steps.len() == 1);
    let step = app.last.steps[0].id;
    // A double-click in the timeline shows its settings.
    let s = app.act(Command::EditStep { step });
    assert_eq!((setting(&s, "text").value.clone(), setting(&s, "width").value.clone()), (Some(text("Bolts")), Some(text("shelf / 2"))));
    let s = app.act(Command::Delete);
    assert!(s.steps.is_empty());
}

#[test]
fn the_bodies_are_ordinary_ones() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.act(Command::Add { what: What::Object("storageBox".into()), at: None, color: 2 });
    let step = object(&app.last).step;
    // Painted by hand, and then again from the panel.
    app.act(Command::SetColor { color: 1 });
    assert!(app.last.bodies.iter().all(|b| b.color == Some(1)));
    set(&mut app, "color", Value::Color(3));
    assert!(app.last.bodies.iter().all(|b| b.color.is_none()));
    // Cut a hole into it, and change the box behind the cut.
    set(&mut app, "lid", Value::On(false));
    let hole = app.act(Command::Add { what: What::Shape(ekcad_core::shape::Kind::Cylinder), at: None, color: 0 }).selection[0];
    let ids = [(step, 0), hole].map(|i| ekcad_core::design::BodyId(i.0, i.1));
    app.act(Command::SetPosition { axis: 0, value: 0.0 });
    app.act(Command::Select { ids: ids.into(), extend: false });
    let s = app.act(Command::Combine { kind: ekcad_core::geom::Combine::Subtract });
    let cut = s.details.unwrap().volume.unwrap();
    let s = app.act(Command::EditStep { step });
    assert!(object(&s).step == step && s.warning.is_none());
    let s = set(&mut app, "wall", text("3"));
    assert_eq!(s.bodies.len(), 1);
    assert!(s.steps.iter().all(|s| s.problem.is_none()));
    app.act(Command::Select { ids: vec![ekcad_core::design::BodyId(s.bodies[0].id.0, 0)], extend: false });
    assert!(app.last.details.as_ref().unwrap().volume.unwrap() > cut);
    for name in ["a.3mf", "a.step"] {
        app.send(Command::Export { path: dir.path().join(name), open: false, selected: false });
        app.until("exported", |s| s.notice.as_deref().is_some_and(|n| n.contains(name)));
    }
    app.send(Command::Sculpt { triangles: 20_000 });
    app.until("sculpting", |s| s.sculpting && s.busy.is_none());
}

#[test]
fn presets_are_kept_for_other_designs() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let add = Command::Add { what: What::Object("storageBox".into()), at: None, color: 2 };
    let s = app.act(add.clone());
    let name = object(&s).presets[1].to_string();
    let s = edit(&mut app, ObjectEdit::Preset { name, own: false }, 0);
    assert_eq!(setting(&s, "across").value, Some(text("4")));
    app.act(Command::SetParameter { old: None, name: "shelf".into(), formula: "200".into() });
    set(&mut app, "width", text("shelf / 2"));
    let s = edit(&mut app, ObjectEdit::SavePreset { name: " Drawer ".into() }, 0);
    assert_eq!(object(&s).own, ["Drawer"]);
    let s = edit(&mut app, ObjectEdit::SavePreset { name: "Drawer".into() }, 0);
    assert!(s.warning.unwrap().contains("already have"));
    let s = edit(&mut app, ObjectEdit::SavePreset { name: "../x".into() }, 0);
    assert!(s.warning.is_some());
    // The next start finds it, and it needs no named size.
    drop(app);
    let mut app = App::new(dir.path());
    app.act(add);
    let s = edit(&mut app, ObjectEdit::Preset { name: "Drawer".into(), own: true }, 0);
    assert_eq!((setting(&s, "width").value.clone(), setting(&s, "across").value.clone()), (Some(text("100")), Some(text("4"))));
    // Using a preset is one step back.
    let s = app.act(Command::Undo);
    assert_eq!(setting(&s, "width").value, Some(text("80")));
    let s = edit(&mut app, ObjectEdit::RemovePreset { name: "Drawer".into() }, 0);
    assert!(object(&s).own.is_empty());
}

#[test]
fn a_picture_comes_from_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.act(Command::Add { what: What::Object("storageBox".into()), at: None, color: 2 });
    let s = set(&mut app, "label", text("picture"));
    assert!(s.steps[0].problem.as_ref().unwrap().contains("Choose a picture"));
    let path = dir.path().join("Star.png");
    let picture = image::ImageBuffer::from_fn(60, 60, |x, y| image::Rgb(if (10..50).contains(&x) && (10..50).contains(&y) { [200u8, 0, 0] } else { [255; 3] }));
    picture.save(&path).unwrap();
    let action = |path| ObjectEdit::Picture { key: "picture".into(), path };
    let s = edit(&mut app, action(path), 0);
    assert!(s.steps[0].problem.is_none(), "{:?}", s.steps[0].problem);
    assert!(matches!(&setting(&s, "picture").value, Some(Value::Picture { name, .. }) if name == "Star.png"));
    assert_eq!(s.bodies.len(), 3);
    let words = dir.path().join("a.png");
    std::fs::write(&words, "no picture").unwrap();
    assert!(edit(&mut app, action(words), 0).warning.unwrap().contains("could not be read"));
    // Undo takes the picture back, and redo brings it again.
    let s = app.act(Command::Undo);
    assert!(setting(&s, "picture").value.is_none());
    let s = app.act(Command::Redo);
    assert!(s.steps[0].problem.is_none());
}
