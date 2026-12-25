//! Turning the view, looking without perspective, and right-clicks.
#[path = "common/app.rs"]
mod app;
use app::*;
use ekcad_core::shape::Kind;
use ekcad_core::track::{Kind as Rail, Len};
use ekcad_view::camera::Camera;
use ekcad_view::engine::{Command, Phase, State, TrackEdit};
use glam::{Vec2, Vec3};
use std::f32::consts::FRAC_PI_2;
use std::time::Duration;

fn same(s: &State, yaw: f32, pitch: f32) {
    let [y, p] = s.look.get();
    assert!(((y - yaw).sin().abs() < 1e-3) && (p - pitch).abs() < 1e-3, "{y} {p}, not {yaw} {pitch}");
}

#[test]
fn the_view_turns_to_a_side_and_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let id = app.add(Kind::Box, Some(at(0.0, 0.0, 0.0)), 1);
    app.send(Command::Turn { yaw: -FRAC_PI_2, pitch: 0.0 });
    std::thread::sleep(Duration::from_millis(500));
    let s = app.settle();
    same(&s, -FRAC_PI_2, 0.0);
    assert_eq!((s.bodies.len(), s.selection.len()), (1, 1), "only the view changes");
    app.shot("look-front");
    // Another movement of the view stops one that is under way.
    app.send(Command::Turn { yaw: 0.0, pitch: 0.0 });
    app.send(Command::Orbit { by: [100.0, 0.0] });
    std::thread::sleep(Duration::from_millis(400));
    same(&app.settle(), -FRAC_PI_2 - 0.8, 0.0);
    app.send(Command::ResetView);
    std::thread::sleep(Duration::from_millis(500));
    same(&app.settle(), Camera::default().yaw, Camera::default().pitch);

    // Without perspective the same place is hit, and dragging keeps up with the pointer.
    let s = app.act(Command::Perspective { on: false });
    assert!(!s.perspective);
    let flat = Camera { flat: true, ..Camera::default() };
    let there = |x: f32, y: f32, z: f32| flat.project(Vec3::new(x, y, z), SIZE).unwrap();
    app.act(Command::Select { ids: vec![], extend: false });
    let s = app.click(there(9.0, -9.0, 19.5), false);
    assert_eq!(s.selection, vec![(id.0, id.1)]);
    app.shot("look-flat");
    let s = app.drag(there(-3.0, -3.0, 20.0), there(27.0, -13.0, 20.0));
    near(position(&s), [30.0, -10.0, 0.0], 1.01);
}

#[test]
fn a_right_click_picks_what_is_there() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let a = app.add(Kind::Box, Some(at(0.0, 0.0, 0.0)), 1);
    let b = app.add(Kind::Box, Some(at(60.0, 0.0, 0.0)), 1);
    let menu = |app: &mut App, p: Vec2| app.act(Command::Menu { at: p.into() });
    let s = menu(&mut app, at(0.0, 0.0, 20.0));
    assert_eq!((s.selection.clone(), s.menu.unwrap().count), (vec![(a.0, a.1)], 1));
    // All that is selected stays selected.
    app.select(&[a, b]);
    let s = menu(&mut app, at(60.0, 0.0, 20.0));
    assert_eq!((s.selection.len(), s.menu.unwrap().count), (2, 2));
    let s = menu(&mut app, at(-90.0, 90.0, 0.0));
    assert!(s.selection.is_empty() && s.menu.is_some());
    // A right-drag turns the view and opens nothing.
    let p = at(0.0, 0.0, 20.0);
    for (phase, x) in [(Phase::Down, 0.0), (Phase::Move, 30.0), (Phase::Up, 30.0)] {
        app.send(Command::Pointer { phase, x: p.x + x, y: p.y, button: 2, shift: false, alt: false, pressure: 0.5 });
    }
    let s = app.settle();
    assert_eq!(s.menu.unwrap().count, 3);
    same(&s, Camera::default().yaw - 0.24, Camera::default().pitch);

    // Track pieces are picked the same way.
    app.act(Command::New);
    app.act(Command::Track { action: TrackEdit::Open { step: None }, gesture: 0 });
    let straight = Rail::Straight { length: Len::Mm(100.0), rise: 0.0 };
    app.act(Command::Track { action: TrackEdit::Add { kind: straight, own: Default::default() }, gesture: 0 });
    let s = app.act(Command::Track { action: TrackEdit::Pick { pieces: vec![], end: None, point: None, extend: false }, gesture: 0 });
    assert!(s.track.unwrap().picked.is_empty());
    let found = (0..40).any(|i| {
        let s = menu(&mut app, Vec2::new(200.0 + 20.0 * i as f32, 400.0));
        s.track.unwrap().picked == [1]
    });
    assert!(found, "no piece under a line across the view");
}

#[test]
fn panels_do_not_hide_the_middle() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let id = app.add(Kind::Box, Some(at(0.0, 0.0, 0.0)), 1);
    app.select(&[]);
    app.act(Command::Cover { width: 300.0 });
    let moved = |x: f32, y: f32, z: f32| at(x, y, z) - Vec2::new(150.0, 0.0);
    let s = app.click(moved(9.0, -9.0, 19.5), false);
    assert_eq!(s.selection, vec![(id.0, id.1)]);
    let s = app.drag(moved(-3.0, -3.0, 20.0), moved(27.0, -13.0, 20.0));
    near(position(&s), [30.0, -10.0, 0.0], 1.01);
    app.act(Command::Fit);
    app.shot("look-covered");
}

#[test]
fn a_late_message_does_not_close_the_next_mode() {
    use ekcad_view::engine::MechEdit;
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.act(Command::Track { action: TrackEdit::Open { step: None }, gesture: 0 });
    app.send(Command::Mechanism { action: MechEdit::Open { step: None }, gesture: 0 });
    // The panel of Track clears its preview as it goes away.
    let s = app.act(Command::Track { action: TrackEdit::Plan { kind: None, own: Default::default() }, gesture: 0 });
    assert!(s.mechanism.is_some() && s.track.is_none());
}
