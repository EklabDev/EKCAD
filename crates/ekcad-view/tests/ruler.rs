//! The ruler, as the interface uses it: dragging, typing over the numbers,
//! keeping them or putting everything back.

#[path = "common/app.rs"]
mod app;
use app::*;
use ekcad_core::design::BodyId;
use ekcad_core::shape::Kind;
use ekcad_view::camera::Camera;
use ekcad_view::engine::*;
use glam::{Vec2, Vec3};
use std::f32::consts::TAU;

fn ruler(app: &mut App, edit: RulerEdit) -> State {
    app.act(Command::Ruler { action: edit })
}
fn typed(app: &mut App, key: &str, text: &str) -> State {
    ruler(app, RulerEdit::Type { key: key.into(), text: text.into(), done: false })
}
fn on(app: &mut App) {
    assert!(ruler(app, RulerEdit::Switch { on: true }).ruler.on);
}
fn value(s: &State, key: &str) -> f64 {
    let b = s.ruler.open.as_ref().unwrap_or_else(|| panic!("no box"));
    b.fields.iter().find(|f| f.key == key).unwrap_or_else(|| panic!("no {key} in {b:?}")).value
}
fn boxed(app: &mut App) -> BodyId {
    app.add(Kind::Box, Some(at(0.0, 0.0, 0.0)), 1)
}
/// Drags a body by its top, which is at a height of 20.
fn slide(app: &mut App, from: [f32; 2], by: [f32; 2]) -> State {
    app.drag(at(from[0] - 3.0, from[1] - 3.0, 20.0), at(from[0] - 3.0 + by[0], from[1] - 3.0 + by[1], 20.0))
}
/// How often Undo works until nothing is left.
fn undos(app: &mut App) -> usize {
    let mut n = 0;
    while app.last.can_undo {
        app.act(Command::Undo);
        n += 1;
    }
    n
}
/// Where the handle that turns around an axis is, and where it is after a turn.
fn handle(middle: Vec3, radius: f32, axis: usize, turn: f32) -> Vec2 {
    let camera = Camera::default();
    let r = radius + 26.0 * camera.mm_per_point(middle, SIZE);
    let a = ([0.10, 0.06, 0.53][axis] + 0.06) * TAU + turn.to_radians();
    camera.project(middle + (Vec3::AXES[(axis + 1) % 3] * a.cos() + Vec3::AXES[(axis + 2) % 3] * a.sin()) * r, SIZE).unwrap()
}
const HALF: f32 = 17.3205; // Half the diagonal of a box of 20 mm.

#[test]
fn a_drag_is_measured_and_can_be_set() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    boxed(&mut app);
    // Without the ruler everything is as it always was.
    let s = slide(&mut app, [0.0, 0.0], [5.0, 0.0]);
    assert_eq!(s.ruler, RulerState::default());
    app.act(Command::Undo);
    on(&mut app);
    let s = slide(&mut app, [0.0, 0.0], [30.0, -10.0]);
    // It has moved already, by whole steps.
    let (x, y) = (value(&s, "x"), value(&s, "y"));
    assert!((x - 30.0).abs() < 1.1 && x.fract() == 0.0 && (y + 10.0).abs() < 1.1, "{x} {y}");
    near(position(&s), [x, y, 0.0], 1e-6);
    let b = s.ruler.open.as_ref().unwrap();
    assert!(!b.moving && b.main == "x" && b.note.is_none() && b.reach > 40.0, "{b:?}");
    app.shot("ruler-slide");
    // Numbers, formulas and what cannot be right.
    let s = typed(&mut app, "x", "12.5");
    near(position(&s), [12.5, y, 0.0], 1e-6);
    let s = typed(&mut app, "y", "(1/8) * 1in");
    near(position(&s), [12.5, 3.175, 0.0], 1e-6);
    let s = typed(&mut app, "z", "4 +");
    assert!(s.ruler.open.as_ref().unwrap().problem.is_some());
    near(position(&s), [12.5, 3.175, 0.0], 1e-6);
    assert!(typed(&mut app, "x", "1e9").ruler.open.unwrap().problem.is_some());
    let s = typed(&mut app, "z", "4");
    assert!(s.ruler.open.as_ref().unwrap().problem.is_none());
    near(position(&s), [12.5, 3.175, 4.0], 1e-6);
    let s = ruler(&mut app, RulerEdit::Type { key: "z".into(), text: "0".into(), done: true });
    assert!(s.ruler.open.is_none());
    near(position(&s), [12.5, 3.175, 0.0], 1e-6);
    // However often it was changed, it is one step.
    let s = app.act(Command::Undo);
    near(position(&s), [0.0; 3], 1e-6);
    let s = app.act(Command::Redo);
    near(position(&s), [12.5, 3.175, 0.0], 1e-6);
    assert!(s.ruler.open.is_none());
    assert_eq!(undos(&mut app), 2);
}

#[test]
fn the_numbers_are_there_while_dragging() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    boxed(&mut app);
    on(&mut app);
    let (from, to) = (at(-3.0, -3.0, 20.0), at(17.0, 7.0, 20.0));
    app.point(Phase::Hover, from, false);
    app.point(Phase::Down, from, false);
    for i in 1..=10 {
        app.point(Phase::Move, from.lerp(to, i as f32 / 10.0), false);
    }
    app.shot("ruler-dragging");
    let s = app.settle();
    assert!(s.ruler.open.as_ref().unwrap().moving);
    assert!((value(&s, "x") - 20.0).abs() < 1.1);
    near(position(&s), [0.0; 3], 1e-6);
    // Escape in the middle of it: nothing has happened.
    let s = ruler(&mut app, RulerEdit::Cancel);
    assert!(s.ruler.open.is_none());
    app.point(Phase::Up, to, false);
    let s = app.settle();
    near(position(&s), [0.0; 3], 1e-6);
    assert_eq!(undos(&mut app), 1);
}

#[test]
fn dragging_again_adds_up_and_escape_goes_all_the_way_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let id = boxed(&mut app);
    // Something to do again, and a file that is up to date.
    app.act(Command::SetPosition { axis: 0, value: 3.7 });
    app.act(Command::SetPosition { axis: 1, value: 9.0 });
    app.act(Command::Undo);
    app.act(Command::Save { path: dir.path().join("a.ekcad") });
    app.until("saved", |s| !s.unsaved);
    on(&mut app);
    let s = slide(&mut app, [3.7, 0.0], [20.0, 0.0]);
    let first = value(&s, "x");
    assert!(first.fract() == 0.0 && s.unsaved && !s.can_redo, "{first}");
    near(position(&s), [3.7 + first, 0.0, 0.0], 1e-5);
    let s = slide(&mut app, [3.7 + first as f32, 0.0], [0.0, 14.0]);
    assert_eq!(value(&s, "x"), first);
    let second = value(&s, "y");
    assert!((second - 14.0).abs() < 1.1 && second.fract() == 0.0, "{second}");
    assert_eq!(s.ruler.open.as_ref().unwrap().main, "y");
    app.shot("ruler-twice");
    let s = ruler(&mut app, RulerEdit::Cancel);
    near(position(&s), [3.7, 0.0, 0.0], 1e-5);
    assert!(!s.unsaved && s.can_redo && s.ruler.open.is_none());
    assert_eq!(s.selection, vec![(id.0, id.1)]);
    let s = app.act(Command::Redo);
    near(position(&s), [3.7, 9.0, 0.0], 1e-5);
}

#[test]
fn turning_is_measured_around_the_same_middle() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.add(Kind::Wedge, Some(at(0.0, 0.0, 0.0)), 2);
    on(&mut app);
    let middle = Vec3::new(0.0, 0.0, 10.0);
    let before = app.last.details.clone().unwrap();
    let s = app.drag(handle(middle, HALF, 2, 0.0), handle(middle, HALF, 2, 45.0));
    assert_eq!(value(&s, "turn"), 45.0);
    assert_eq!(s.ruler.open.as_ref().unwrap().main, "turn");
    near(s.details.as_ref().unwrap().rotation, [0.0, 0.0, 45.0], 1e-3);
    app.shot("ruler-turn");
    let s = typed(&mut app, "turn", "17.5");
    near(s.details.as_ref().unwrap().rotation, [0.0, 0.0, 17.5], 1e-3);
    // More than half a turn is shorter the other way.
    assert_eq!(value(&typed(&mut app, "turn", "350"), "turn"), -10.0);
    let s = typed(&mut app, "turn", "0");
    near(position(&s), before.position, 1e-4);
    near(s.details.as_ref().unwrap().rotation, before.rotation, 1e-4);
    // Around another axis is another measurement.
    typed(&mut app, "turn", "30");
    let wide = (2.0 * 13.6603f32.powi(2) + 100.0).sqrt();
    let s = app.drag(handle(middle, wide, 0, 0.0), handle(middle, wide, 0, 30.0));
    let b = s.ruler.open.as_ref().unwrap();
    assert!(b.fields[0].label == "Turn around X", "{b:?}");
    assert_eq!(undos(&mut app), 3);
}

#[test]
fn nothing_done_is_no_step() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    boxed(&mut app);
    on(&mut app);
    slide(&mut app, [0.0, 0.0], [20.0, 0.0]);
    typed(&mut app, "x", "0");
    typed(&mut app, "y", "0");
    let s = ruler(&mut app, RulerEdit::Done);
    assert!(s.ruler.open.is_none());
    assert_eq!(undos(&mut app), 1);
}

#[test]
fn sides_are_measured_even_when_pulled_fast() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    boxed(&mut app);
    on(&mut app);
    // Twice, without waiting for the new shape in between.
    let pull = |app: &App, x: f32, to: f32| {
        let (a, b) = (at(x, 0.0, 10.0), at(to, 0.0, 10.0));
        app.point(Phase::Hover, a, false);
        app.point(Phase::Down, a, false);
        (1..=10).for_each(|i| app.point(Phase::Move, a.lerp(b, i as f32 / 10.0), false));
        app.point(Phase::Up, b, false);
    };
    let s = app.drag(at(10.0, 0.0, 10.0), at(25.0, 0.0, 10.0));
    let first = value(&s, "size");
    assert!((first - 35.0).abs() < 1.1, "{first}");
    assert_eq!(value(&s, "by"), first - 20.0);
    near(size(&s), [first, 20.0, 20.0], 1e-4);
    app.shot("ruler-side");
    typed(&mut app, "size", "40");
    pull(&app, 30.0, 35.0);
    let s = app.settle();
    let second = value(&s, "size");
    assert!((second - 45.0).abs() < 1.1, "{second}");
    near(size(&s), [second, 20.0, 20.0], 1e-4);
    near([position(&s)[0] - size(&s)[0] / 2.0, 0.0, 0.0], [-10.0, 0.0, 0.0], 1e-4);
    assert!(typed(&mut app, "size", "-3").ruler.open.unwrap().problem.is_some());
    let s = typed(&mut app, "by", "5");
    near(size(&s), [25.0, 20.0, 20.0], 1e-4);
    let s = ruler(&mut app, RulerEdit::Cancel);
    near(size(&s), [20.0; 3], 1e-4);
    assert_eq!(undos(&mut app), 1);
}

#[test]
fn a_mesh_that_is_pulled_gets_one_step() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    boxed(&mut app);
    let file = dir.path().join("a.stl");
    app.act(Command::Export { path: file.clone(), open: false, selected: false });
    app.act(Command::SelectAll);
    app.act(Command::Delete);
    app.send(Command::Bring { path: file });
    app.until("the file", |s| s.bodies.len() == 1 && s.busy.is_none());
    let steps = app.settle().steps.len();
    on(&mut app);
    let s = app.drag(at(10.0, 0.0, 10.0), at(25.0, 0.0, 10.0));
    let first = value(&s, "size");
    near(size(&s), [first, 20.0, 20.0], 0.01);
    for (text, wide) in [("30", 30.0), ("10 * 4", 40.0), ("26", 26.0)] {
        let s = typed(&mut app, "size", text);
        near(size(&s), [wide, 20.0, 20.0], 0.01);
        assert_eq!(s.steps.len(), steps + 1);
    }
    let s = app.drag(at(16.0, 0.0, 10.0), at(20.0, 0.0, 10.0));
    assert!((value(&s, "size") - 30.0).abs() < 1.1, "{:?}", s.ruler);
    assert_eq!(s.steps.len(), steps + 1);
    let s = ruler(&mut app, RulerEdit::Cancel);
    assert_eq!(s.steps.len(), steps);
    near(size(&s), [20.0; 3], 0.01);
}

#[test]
fn anything_else_keeps_the_movement() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let id = boxed(&mut app);
    on(&mut app);
    // A click somewhere else.
    let s = slide(&mut app, [0.0, 0.0], [20.0, 0.0]);
    let x = value(&s, "x");
    let s = app.click(at(-90.0, 90.0, 0.0), false);
    assert!(s.ruler.open.is_none() && s.selection.is_empty());
    let s = app.select(&[id]);
    assert!(s.ruler.open.is_none());
    near(position(&s), [x, 0.0, 0.0], 1e-6);
    // Another change, which is a step of its own.
    slide(&mut app, [x as f32, 0.0], [0.0, 20.0]);
    let s = app.act(Command::SetColor { color: 4 });
    assert!(s.ruler.open.is_none());
    let s = app.act(Command::Undo);
    assert!(s.ruler.open.is_none(), "it does not come back");
    assert!(position(&s)[1] > 10.0);
    // Turning the view, on the other hand, changes nothing.
    slide(&mut app, [x as f32, position(&s)[1] as f32], [5.0, 0.0]);
    let s = app.act(Command::Orbit { by: [10.0, 0.0] });
    assert!(s.ruler.open.is_some());
    // Numbers that come too late go nowhere.
    app.act(Command::Mode { mode: Mode::Measure });
    let was = app.last.steps.clone();
    assert_eq!(typed(&mut app, "x", "99").steps, was);
    // Switching it off keeps everything, too.
    app.act(Command::Mode { mode: Mode::Select });
    let s = ruler(&mut app, RulerEdit::Switch { on: false });
    assert!(!s.ruler.on && s.ruler.open.is_none());
}

#[test]
fn dropping_and_groups_and_tilted_planes() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let a = boxed(&mut app);
    let b = app.add(Kind::Cylinder, Some(at(40.0, 0.0, 0.0)), 3);
    app.select(&[a, b]);
    app.act(Command::SetPosition { axis: 2, value: 12.0 });
    on(&mut app);
    let s = app.act(Command::Drop);
    assert_eq!(value(&s, "z"), -12.0);
    assert_eq!(s.ruler.open.as_ref().unwrap().main, "z");
    // Both move together, also inside a group.
    let s = typed(&mut app, "x", "5");
    assert_eq!(value(&s, "z"), -12.0);
    near(position(&app.select(&[b])), [45.0, 0.0, 0.0], 1e-4);
    app.select(&[a, b]);
    app.act(Command::Combine { kind: ekcad_core::geom::Combine::Group });
    // On the side of a box, along that side.
    app.act(Command::Mode { mode: Mode::Plane });
    app.click(at(5.0, -10.0, 10.0), false);
    let s = app.settle();
    assert!(s.custom_plane, "{:?}", s.warning);
    let was = position(&s);
    let s = app.drag(at(5.0, -10.0, 10.0), at(17.0, -10.0, 10.0));
    let open = s.ruler.open.as_ref().unwrap();
    assert_eq!(open.note, Some("Along the work plane"));
    let far = position(&s)[0] - was[0];
    assert!((far.abs() - value(&s, "x").hypot(value(&s, "y"))).abs() < 1e-4 && far.abs() > 8.0, "{far} {open:?}");
    app.shot("ruler-tilted");
}

#[test]
fn back_at_the_start_leaves_no_trace() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let id = boxed(&mut app);
    app.act(Command::SetColor { color: 4 });
    app.act(Command::Undo);
    app.act(Command::Save { path: dir.path().join("a.ekcad") });
    app.until("saved", |s| !s.unsaved);
    on(&mut app);
    // By selecting something else, by switching it off, and by Undo.
    for how in 0..3 {
        app.select(&[id]);
        slide(&mut app, [0.0, 0.0], [20.0, 0.0]);
        typed(&mut app, "y", "0");
        let s = typed(&mut app, "x", "0");
        assert!(s.ruler.open.is_some());
        if how == 2 {
            break;
        }
        let s = if how == 0 { app.click(at(-90.0, 90.0, 0.0), false) } else { ruler(&mut app, RulerEdit::Switch { on: false }) };
        assert!(s.can_redo && !s.unsaved && s.ruler.open.is_none(), "{how}");
        assert_eq!(s.selection.is_empty(), how == 0);
        on(&mut app);
    }
    // Undo takes back the step before it, which made the box.
    let s = app.act(Command::Undo);
    assert!(s.bodies.is_empty() && !s.can_undo);
    app.act(Command::Redo);
    let s = app.act(Command::Redo);
    assert!(!s.can_redo && s.bodies.len() == 1);
}

#[test]
fn locked_and_hidden_bodies_do_not_stop_the_others() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let a = boxed(&mut app);
    let b = app.add(Kind::Box, Some(at(50.0, 0.0, 0.0)), 2);
    app.select(&[a, b]);
    app.act(Command::SetPosition { axis: 2, value: 12.0 });
    app.select(&[b]);
    app.act(Command::SetFlag { ids: vec![b], flag: Flag::Locked, on: true });
    on(&mut app);
    app.select(&[a, b]);
    let s = app.act(Command::Drop);
    assert_eq!(value(&s, "z"), -12.0);
    assert!(s.warning.is_some_and(|w| w.starts_with("Locked")));
    near(position(&app.select(&[a])), [0.0; 3], 1e-5);
    near(position(&app.select(&[b])), [50.0, 0.0, 12.0], 1e-5);
    // Hidden ones move along.
    app.act(Command::SetFlag { ids: vec![b], flag: Flag::Locked, on: false });
    app.act(Command::SetFlag { ids: vec![b], flag: Flag::Hidden, on: true });
    app.select(&[a, b]);
    let s = slide(&mut app, [0.0, 0.0], [0.0, -20.0]);
    let far = value(&s, "y");
    assert!(far < -18.0);
    near(position(&app.select(&[a])), [0.0, far, 0.0], 1e-5);
}

#[test]
fn a_side_waits_for_the_shape_before() {
    let dir = tempfile::tempdir().unwrap();
    for ruled in [false, true] {
        let mut app = App::new(dir.path());
        boxed(&mut app);
        ruler(&mut app, RulerEdit::Switch { on: ruled });
        let pull = |app: &App, x: f32, to: f32| {
            let (a, b) = (at(x, 0.0, 10.0), at(to, 0.0, 10.0));
            app.point(Phase::Hover, a, false);
            app.point(Phase::Down, a, false);
            (1..=5).for_each(|i| app.point(Phase::Move, a.lerp(b, i as f32 / 5.0), false));
            app.point(Phase::Up, b, false);
        };
        pull(&app, 10.0, 30.0);
        pull(&app, -10.0, -20.0);
        // Either it was too early to take hold of it, or it is right.
        let s = app.settle();
        let wide = size(&s)[0];
        assert!((wide - 40.0).abs() < 1.6 || (wide - 50.0).abs() < 2.6, "{wide}");
        if let Some(b) = &s.ruler.open {
            assert_eq!(b.fields.iter().find(|f| f.key == "size").unwrap().value, wide);
        }
    }
}

#[test]
fn threads_have_no_handles_on_their_sides() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.add(Kind::Thread, Some(at(0.0, 0.0, 0.0)), 1);
    on(&mut app);
    let was = app.last.details.clone().unwrap();
    let (x, z) = (was.size[0] as f32 / 2.0, was.size[2] as f32);
    let s = app.drag(at(x, 0.0, z / 2.0), at(x + 20.0, 0.0, z / 2.0));
    assert!(s.ruler.open.is_none_or(|b| b.fields.iter().all(|f| f.key != "size")));
    let s = app.settle();
    near(size(&s), was.size, 1e-3);
}
