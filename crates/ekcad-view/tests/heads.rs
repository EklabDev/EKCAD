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
    assert_eq!(h.picked.len(), 8, "at first it is the standard of every group: {:?}", h.picked);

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
    let look = |app: &mut App, yaw: f32| {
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

/// A plain picture with a dark face on it.
fn picture(dir: &std::path::Path) -> std::path::PathBuf {
    let path = dir.join("face.png");
    let dots = image::RgbImage::from_fn(300, 400, |x, y| {
        let (u, v) = ((x as f32 - 150.0) / 100.0, (y as f32 - 200.0) / 150.0);
        if u * u + v * v < 1.0 { image::Rgb([200, 120, 90]) } else { image::Rgb([40, 60, 120]) }
    });
    dots.save(&path).unwrap();
    path
}

#[test]
fn a_head_is_sculpted_and_opens_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let h = act(&mut app, HeadEdit::Open { step: None });
    assert_eq!(h.skins.iter().map(|s| (s.0, s.2)).collect::<Vec<_>>(), [(0, false), (16, false)]);
    app.send(Command::Head { action: HeadEdit::Look { yaw: -std::f32::consts::FRAC_PI_2 }, gesture: 0 });
    std::thread::sleep(std::time::Duration::from_millis(500));
    app.send(Command::Head { action: HeadEdit::Sculpt { slot: 0, triangles: 60_000 }, gesture: 0 });
    let s = app.until("sculpting", |s| s.sculpting);
    assert!(s.guarded && s.head.is_none());
    let before = app.shot("head-sculpt-before");
    app.act(Command::Brush { tool: "draw".into(), radius: 18.0, strength: 1.0, color: 1 });
    // Across the forehead.
    app.drag(glam::Vec2::new(520.0, 250.0), glam::Vec2::new(680.0, 250.0));
    assert!(app.last.can_undo);
    assert_ne!(before, app.shot("head-sculpt"));
    let s = app.act(Command::LeaveSculpt);
    let h = s.head.expect("the head opens again");
    assert!(h.skins[0].2 && !h.skins[1].2, "{:?}", h.skins);
    // The sculpted front takes the place of the plain one, and stays when a setting changes.
    let sculpted = |app: &App| app.last.bodies.iter().filter(|b| b.id.0 != h.step).count();
    assert_eq!(sculpted(&app), 1);
    set(&mut app, "mouthWide", Value::Text("120".into()));
    app.shot("head-sculpt-later");
    assert_eq!(sculpted(&app), 1);
    let row = app.last.steps.iter().find(|s| s.kind == "sculpt").unwrap();
    assert!(row.problem.is_none(), "{:?}", row.problem);
    // The same sculpt opens again.
    app.send(Command::Head { action: HeadEdit::Sculpt { slot: 0, triangles: 60_000 }, gesture: 0 });
    app.until("sculpting", |s| s.sculpting);
    app.act(Command::LeaveSculpt);
    assert_eq!(app.last.steps.iter().filter(|s| s.kind == "sculpt").count(), 1);
}

#[test]
fn marks_on_a_picture_change_the_head() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    act(&mut app, HeadEdit::Open { step: None });
    let path = picture(dir.path());
    let h = act(&mut app, HeadEdit::Picture { side: false, path: dir.path().join("none.png") });
    assert!(app.last.warning.is_some() && h.like.unwrap().sheets.is_empty());
    act(&mut app, HeadEdit::Picture { side: false, path });
    std::thread::sleep(std::time::Duration::from_millis(500));
    let like = |app: &App| app.last.head.as_ref().unwrap().like.clone().unwrap();
    app.settle();
    assert_eq!(like(&app).side, Some(false));
    app.shot("head-like");
    // The marks in the middle: the chin is the lowest.
    let find = |app: &mut App, mark: usize, x: f32| -> glam::Vec2 {
        for y in (100..790).rev().step_by(6) {
            app.point(Phase::Hover, glam::Vec2::new(x, y as f32), false);
            app.settle();
            if like(app).hot == Some(mark) {
                return glam::Vec2::new(x, y as f32 - 8.0);
            }
        }
        panic!("no mark {mark}")
    };
    let chin = find(&mut app, 11, 600.0);
    let mouth = find(&mut app, 10, 600.0);
    assert!(mouth.y < chin.y - 10.0);
    // Where they are now they stay, which takes three clicks with a tiny move.
    let by = glam::Vec2::new(0.0, 3.0);
    app.drag(chin, chin + by);
    let l = like(&app);
    assert_eq!(l.sheets[0].marks.iter().filter(|m| m.1).count(), 1);
    assert!(l.off.unwrap().1 < 0.1, "one mark only moves the picture: {:?}", l.off);
    let before = app.last.head.as_ref().unwrap().style.clone();
    let mouth = find(&mut app, 10, 600.0);
    app.drag(mouth, mouth - by * 4.0);
    assert_eq!(app.last.head.as_ref().unwrap().style, before, "two marks say nothing about the settings");
    app.shot("head-marks");
    // Undo takes back a mark as one step.
    app.act(Command::Undo);
    assert_eq!(like(&app).sheets[0].marks.iter().filter(|m| m.1).count(), 1);
    act(&mut app, HeadEdit::Unmark { side: false, mark: None });
    assert_eq!(like(&app).sheets[0].marks.iter().filter(|m| m.1).count(), 0);
    let h = act(&mut app, HeadEdit::PictureLook { side: false, opacity: Some(0.3), flipped: Some(true) });
    assert!(h.like.unwrap().sheets[0].flipped);
    let h = act(&mut app, HeadEdit::NoPicture { side: false });
    assert!(h.like.as_ref().unwrap().sheets.is_empty() && h.like.unwrap().side.is_none());
    app.act(Command::Undo);
    // It is all there after opening the file.
    let file = dir.path().join("head.ekcad");
    app.act(Command::Save { path: file.clone() });
    let s = app.act(Command::Open { path: file });
    assert!(s.warning.is_none(), "{:?}", s.warning);
    let step = s.steps[0].id;
    let h = act(&mut app, HeadEdit::Open { step: Some(step) });
    assert_eq!(h.like.unwrap().sheets[0].name, "face.png");
}

/// Sculpts the forehead and stays in there.
fn sculpt(app: &mut App) {
    app.send(Command::Head { action: HeadEdit::Look { yaw: -std::f32::consts::FRAC_PI_2 }, gesture: 0 });
    std::thread::sleep(std::time::Duration::from_millis(500));
    app.send(Command::Head { action: HeadEdit::Sculpt { slot: 0, triangles: 60_000 }, gesture: 0 });
    app.until("sculpting", |s| s.sculpting);
}

#[test]
fn undo_out_of_a_sculpt_goes_back_to_the_head() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.add(ekcad_core::shape::Kind::Box, None, 1);
    act(&mut app, HeadEdit::Open { step: None });
    sculpt(&mut app);
    let s = app.act(Command::Undo);
    assert!(!s.sculpting && s.head.is_some() && !s.steps.iter().any(|s| s.kind == "sculpt"));
    act_close(&mut app);
    assert!(app.last.head.is_none());
}
fn act_close(app: &mut App) {
    app.act(Command::Head { action: HeadEdit::Close, gesture: 0 });
}

#[test]
fn sculpting_goes_on_over_all_pieces_of_a_cut_head() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    act(&mut app, HeadEdit::Open { step: None });
    sculpt(&mut app);
    app.act(Command::Brush { tool: "draw".into(), radius: 18.0, strength: 1.0, color: 1 });
    app.drag(glam::Vec2::new(520.0, 250.0), glam::Vec2::new(680.0, 250.0));
    app.act(Command::LeaveSculpt);
    let sculpts = |s: &State| s.steps.iter().filter(|s| s.kind == "sculpt").count();
    assert_eq!(sculpts(&app.last), 1);
    set(&mut app, "bedX", Value::Text("150".into()));
    let s = app.until("all pieces are sculpted", |s| s.head.as_ref().is_some_and(|h| h.skins.iter().filter(|k| k.0 < 16).count() > 1 && h.skins.iter().filter(|k| k.0 < 16).all(|k| k.2)));
    assert!(sculpts(&s) > 1 && s.steps.iter().all(|s| s.problem.is_none()), "{:?}", s.steps);
    app.settle();
    app.shot("head-sculpt-cut");
    // On a larger bed it is one piece again, and one undo takes back one change.
    set(&mut app, "bedX", Value::Text("256".into()));
    let s = app.until("one piece", |s| s.steps.iter().filter(|s| s.kind == "sculpt").count() == 1);
    assert!(s.steps.iter().all(|s| s.problem.is_none()), "{:?}", s.steps);
    app.act(Command::Undo);
    app.act(Command::Undo);
    assert_eq!(sculpts(&app.last), 1);
    assert!(app.last.can_undo);
}

#[test]
fn a_part_of_the_face_is_focused_and_tuned() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let h = act(&mut app, HeadEdit::Open { step: None });
    assert_eq!(h.part, "Face");
    app.shot("part-face");
    for part in ekcad_core::heads::PARTS {
        let h = act(&mut app, HeadEdit::Focus { part: part.into() });
        assert_eq!(h.part, part);
        std::thread::sleep(std::time::Duration::from_millis(700));
        app.shot(&format!("part-{part}"));
    }
    // The view stays at the eyes while they change.
    act(&mut app, HeadEdit::Focus { part: "Eyes".into() });
    std::thread::sleep(std::time::Duration::from_millis(700));
    set(&mut app, "irisWide", "70".into());
    let h = set(&mut app, "ears", Value::On(false));
    assert_eq!((h.part, value(&h, "irisWide")), ("Eyes", Some("70".into())));
    let h = act(&mut app, HeadEdit::Reset { part: "Iris".into() });
    assert_eq!((value(&h, "irisWide"), value(&h, "ears")), (Some("100".into()), Some(Value::On(false))));
    // A click on the head finds the part. The middle of the view lies between the eyes.
    act(&mut app, HeadEdit::Focus { part: "Mouth".into() });
    std::thread::sleep(std::time::Duration::from_millis(700));
    act(&mut app, HeadEdit::Rename { name: "A".into() });
    app.click(SIZE / 2.0, false);
    assert_eq!(app.last.head.as_ref().unwrap().part, "Mouth");
    act(&mut app, HeadEdit::Focus { part: "Face".into() });
    std::thread::sleep(std::time::Duration::from_millis(700));
    app.click(glam::Vec2::new(SIZE.x / 2.0, SIZE.y * 0.2), false);
    assert_eq!(app.last.head.as_ref().unwrap().part, "Face");
}
