//! Lithophanes through the engine, as the interface uses it.
#[path = "common/app.rs"]
mod app;
use app::*;
use ekcad_core::object::Value;
use ekcad_view::engine::*;
use std::path::{Path, PathBuf};

fn picture(dir: &Path) -> PathBuf {
    let path = dir.join("a.png");
    image::ImageBuffer::from_fn(120, 90, |x, y| {
        let (dx, dy) = (x as f32 / 120.0, y as f32 / 90.0);
        let round = ((dx - 0.5).powi(2) + (dy - 0.5).powi(2)).sqrt() < 0.3;
        image::Rgb(if round { [230, 60, 40] } else { [(dx * 255.0) as u8, (dy * 200.0) as u8, 230] })
    })
    .save(&path)
    .unwrap();
    path
}
fn light(app: &mut App, action: LightEdit) -> State {
    app.act(Command::Light { action, gesture: 0 })
}
fn set(app: &mut App, key: &str, value: Value) -> State {
    light(app, LightEdit::Style { action: ObjectEdit::Set { key: key.into(), value } })
}
fn open(s: &State) -> &LightState {
    s.light.as_ref().expect("the mode is open")
}
fn names(s: &State) -> Vec<&str> {
    s.bodies.iter().map(|b| b.name.as_str()).collect()
}
/// Smaller and coarser, so that it is quick.
fn start(app: &mut App, dir: &Path) -> State {
    light(app, LightEdit::Open { step: None });
    assert!(open(&app.last).step.is_none() && app.last.steps.is_empty());
    set(app, "fine", "0.5".into());
    set(app, "width", "60".into());
    assert!(app.last.steps.is_empty() && !app.last.can_undo, "nothing is made before there is a picture");
    light(app, LightEdit::Style { action: ObjectEdit::Picture { key: "picture".into(), path: picture(dir) } })
}

#[test]
fn a_picture_becomes_a_lithophane() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let s = start(&mut app, dir.path());
    let l = open(&s);
    assert_eq!((l.step.is_some(), l.size, names(&s)), (true, [60.0, 46.5], vec!["Picture"]));
    let p = s.lit.pictures();
    assert!(p.revision == l.revision && p.source.as_ref().unwrap().1 == [120, 90] && p.lit.unwrap().0.starts_with("data:image/png;base64,iVBOR"));
    app.shot("litho-white");
    let s = light(&mut app, LightEdit::Glow { on: true });
    assert!(open(&s).glow);
    app.shot("litho-glow");

    // Cropping asks for a new picture, and one drag is one step back.
    let old = open(&app.last).revision;
    for v in [10.0, 20.0, 25.0] {
        app.act(Command::Light { action: LightEdit::Crop { left: v, right: 25.0, top: 0.0, bottom: 0.0 }, gesture: 9 });
    }
    let l = open(&app.last);
    assert!(l.crop == [25.0, 25.0, 0.0, 0.0] && l.revision > old && l.size[1] > 80.0);
    app.act(Command::Undo);
    assert_eq!(open(&app.last).crop, [0.0; 4]);

    // What cannot be made says so, and the last picture stays.
    let s = set(&mut app, "thin", "4".into());
    assert!(open(&s).problem.is_some() && s.steps[0].problem.is_some() && s.lit.pictures().lit.is_some());
    app.act(Command::Undo);

    // Undo takes the picture away, but the mode stays open.
    while app.last.can_undo {
        app.act(Command::Undo);
    }
    assert!(open(&app.last).step.is_none() && app.last.lit.pictures().source.is_none());
    app.act(Command::Redo);
    assert!(open(&app.last).step.is_some());
    let s = light(&mut app, LightEdit::Close);
    assert!(s.light.is_none() && s.selection.len() == 1);
    assert_eq!(s.details.unwrap().made_by.as_deref(), Some("lithophane"));
    let step = s.steps[0].id;
    let s = app.act(Command::EditStep { step });
    assert_eq!(open(&s).step, Some(step));
}

#[test]
fn color_brings_its_filaments() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    start(&mut app, dir.path());
    let s = set(&mut app, "kind", "color".into());
    assert_eq!(names(&s), ["Picture", "Cyan", "Magenta", "Yellow"]);
    assert!(s.notice.as_ref().unwrap().contains("Cyan, Magenta, Yellow"), "{:?}", s.notice);
    let all: Vec<_> = open(&s).spools.iter().map(|(k, i, v)| (k.as_str(), s.filaments[*i as usize].name.as_str(), *v)).collect();
    assert_eq!(all, [("white", "White", 0.7), ("cyan", "Cyan", 0.053), ("magenta", "Magenta", 0.087), ("yellow", "Yellow", 0.087)]);
    assert!(s.steps[0].note.as_ref().unwrap().contains("0.1 mm layers"));
    // The layers of color show at once, and the white around them on demand.
    assert_eq!(open(&s).inks, Some(Inks::All));
    let views = [Inks::All, Inks::Cyan, Inks::Magenta, Inks::Print].map(|show| {
        light(&mut app, LightEdit::Inks { show });
        app.shot(&format!("litho-inks-{show:?}"))
    });
    assert!((0..4).all(|i| (0..i).all(|j| views[i] != views[j])));
    // A color that is taken out is no longer the one that is shown.
    set(&mut app, "withBlack", Value::On(true));
    light(&mut app, LightEdit::Inks { show: Inks::Black });
    assert_eq!(open(&app.last).inks, Some(Inks::Black));
    let s = set(&mut app, "withBlack", Value::On(false));
    assert_eq!(open(&s).inks, Some(Inks::All));
    light(&mut app, LightEdit::Glow { on: true });
    app.shot("litho-color-glow");
    set(&mut app, "shape", "round".into());
    set(&mut app, "bend", "160".into());
    let s = set(&mut app, "stand", "foot".into());
    assert!(s.steps[0].problem.is_none() && s.steps[0].note.as_ref().unwrap().contains("nearly every layer"), "{:?}", s.steps);
    app.shot("litho-curved-glow");
    // One step takes back the choice and the filaments.
    (0..6).for_each(|_| drop(app.act(Command::Undo)));
    assert!(app.last.filaments[3].name == "Blue" && app.last.bodies.len() == 1);
}

#[test]
fn a_color_that_is_not_in_the_picture_leaves_no_trace() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    light(&mut app, LightEdit::Open { step: None });
    set(&mut app, "fine", "1".into());
    let path = dir.path().join("grey.png");
    image::ImageBuffer::from_fn(40, 40, |_, _| image::Rgb([0u8, 150, 220])).save(&path).unwrap();
    light(&mut app, LightEdit::Style { action: ObjectEdit::Picture { key: "picture".into(), path } });
    let s = set(&mut app, "kind", "color".into());
    assert!(s.steps[0].problem.is_none() && !names(&s).contains(&"Yellow") && names(&s).contains(&"Cyan"), "{:?}", names(&s));
    assert_eq!(s.steps[0].bodies.len(), s.bodies.len());
    // Copies, files and deleting work with the empty places.
    light(&mut app, LightEdit::Close);
    let s = app.act(Command::Duplicate);
    assert!(s.steps.len() == 2 && s.steps.iter().all(|s| s.problem.is_none()));
    let path = dir.path().join("a.ekcad");
    app.send(Command::Save { path: path.clone() });
    app.until("saved", |s| !s.unsaved && s.path.is_some());
    let had = app.last.bodies.len();
    app.act(Command::New);
    app.send(Command::Open { path });
    app.until("opened", |s| s.busy.is_none() && s.steps.len() == 2);
    assert_eq!(app.last.bodies.len(), had);
    app.act(Command::SelectAll);
    let s = app.act(Command::Delete);
    assert!(s.steps.is_empty(), "{:?}", s.steps);
}

#[test]
fn the_card_saves_a_value() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    start(&mut app, dir.path());
    set(&mut app, "kind", "color".into());
    let picture = open(&app.last).step.unwrap();
    let before = open(&app.last).revision;
    let s = light(&mut app, LightEdit::Card { spool: 3 });
    let l = open(&s);
    assert!(l.card && l.step != Some(picture) && s.steps.len() == 2 && s.steps[1].problem.is_none(), "{:?}", s.steps);
    let r = l.reading.unwrap();
    assert_eq!((r.spool, r.steps), (3, 10));
    app.shot("litho-card");
    let s = light(&mut app, LightEdit::Measured { spool: 3, half: Some(r.half * 4.0) });
    assert!((s.filaments[3].light.unwrap() - 0.4 / 6.0).abs() < 1e-9 && s.notice.unwrap().contains("Saved for Cyan"));
    let s = app.act(Command::EditStep { step: picture });
    assert!(open(&s).revision > before && open(&s).spools[1].2 > 0.06);
    // Both lie on the bed without touching.
    light(&mut app, LightEdit::Close);
    app.act(Command::Select { ids: vec![], extend: false });
    app.act(Command::Fit);
    app.shot("litho-both");
    let s = light(&mut app, LightEdit::Card { spool: 6 });
    assert_eq!(open(&s).style.settings[0].value, Some("white".into()));
}

/// Something in cyan and red, so that both are needed.
fn colorful(dir: &Path) -> PathBuf {
    let path = dir.join("colors.png");
    image::ImageBuffer::from_fn(60, 40, |x, _| image::Rgb(if x < 30 { [0u8, 150, 220] } else { [230, 40, 40] })).save(&path).unwrap();
    path
}
fn put(app: &mut App, path: PathBuf) -> State {
    light(app, LightEdit::Style { action: ObjectEdit::Picture { key: "picture".into(), path } })
}

#[test]
fn color_can_be_chosen_before_the_picture() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    light(&mut app, LightEdit::Open { step: None });
    set(&mut app, "fine", "1".into());
    set(&mut app, "kind", "color".into());
    let s = put(&mut app, colorful(dir.path()));
    let all: Vec<_> = open(&s).spools.iter().map(|(_, i, _)| s.filaments[*i as usize].name.as_str()).collect();
    assert_eq!(all, ["White", "Cyan", "Magenta", "Yellow"]);
    assert!(s.notice.as_ref().unwrap().contains("Cyan"), "{:?}", s.notice);
}

#[test]
fn a_moved_stand_is_still_the_stand_in_color() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    light(&mut app, LightEdit::Open { step: None });
    set(&mut app, "fine", "1".into());
    set(&mut app, "stand", "slot".into());
    let s = put(&mut app, colorful(dir.path()));
    assert_eq!(names(&s), ["Picture", "Stand"]);
    let step = s.steps[0].id;
    let stand = s.steps[0].bodies[1];
    light(&mut app, LightEdit::Close);
    app.act(Command::Select { ids: vec![ekcad_core::design::BodyId(stand.0, stand.1)], extend: false });
    let s = app.act(Command::Delete);
    assert_eq!(names(&s), ["Picture"]);
    app.act(Command::EditStep { step });
    let s = set(&mut app, "kind", "color".into());
    assert!(names(&s).contains(&"Cyan") && names(&s).contains(&"Magenta") && !names(&s).contains(&"Stand"), "{:?}", names(&s));
}

#[test]
fn the_crop_turns_with_the_picture() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    light(&mut app, LightEdit::Open { step: None });
    set(&mut app, "fine", "1".into());
    put(&mut app, colorful(dir.path()));
    light(&mut app, LightEdit::Crop { left: 30.0, right: 5.0, top: 10.0, bottom: 0.0 });
    let s = set(&mut app, "turn", "90".into());
    // Left goes up, and the top goes to the right.
    assert_eq!(open(&s).crop, [0.0, 10.0, 30.0, 5.0]);
    let s = set(&mut app, "turn", "0".into());
    assert_eq!(open(&s).crop, [30.0, 5.0, 10.0, 0.0]);
    // While a number makes no sense, the pictures and the crop stay.
    let s = set(&mut app, "width", "8".into());
    assert!(open(&s).problem.is_some() && open(&s).crop[0] == 30.0 && open(&s).size[0] > 50.0 && !open(&s).spools.is_empty());
    let shown = s.lit.pictures();
    assert!(shown.lit.is_some() && shown.source.is_some());
    set(&mut app, "width", "80".into());
    let s = put(&mut app, picture(dir.path()));
    assert_eq!(open(&s).crop, [0.0; 4]);
}

#[test]
fn a_filament_of_a_step_that_is_off_is_not_taken() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let s = app.act(Command::Add { what: What::Shape(ekcad_core::shape::Kind::Box), at: None, color: 3 });
    app.act(Command::Suppress { step: s.steps[0].id, on: true });
    light(&mut app, LightEdit::Open { step: None });
    set(&mut app, "fine", "1".into());
    set(&mut app, "kind", "color".into());
    let s = put(&mut app, colorful(dir.path()));
    assert!(s.filaments[3].name == "Blue" && open(&s).spools.iter().any(|(_, i, _)| s.filaments[*i as usize].name == "Cyan"));
}

#[test]
fn a_color_picture_brings_its_filaments_to_another_design() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    light(&mut app, LightEdit::Open { step: None });
    set(&mut app, "fine", "1".into());
    set(&mut app, "kind", "color".into());
    let s = put(&mut app, colorful(dir.path()));
    let cyan = open(&s).spools[1].1;
    light(&mut app, LightEdit::Measured { spool: cyan, half: Some(0.06) });
    light(&mut app, LightEdit::Close);
    app.act(Command::SelectAll);
    app.act(Command::Copy);
    app.act(Command::New);
    // A design for another printer.
    app.act(Command::Filaments { filaments: ekcad_core::color::filaments() });
    let s = app.act(Command::Paste);
    assert!(s.notice.as_ref().is_some_and(|n| n.contains("Cyan")), "{:?}", s.notice);
    let step = s.steps[0].id;
    let s = app.act(Command::EditStep { step });
    let (_, i, half) = open(&s).spools[1].clone();
    assert_eq!((s.filaments[i as usize].name.as_str(), half), ("Cyan", 0.06), "{:?}", s.filaments);
}
