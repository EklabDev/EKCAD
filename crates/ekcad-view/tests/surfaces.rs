//! Flat faces on imported meshes, and edges of bodies in a sketch, through the
//! engine as the interface uses it.

#[path = "common/app.rs"]
mod app;
use app::*;
use ekcad_view::engine::*;
use glam::Vec3;
use serde_json::{Value, json};
use std::path::Path;

fn js(s: &State) -> Value {
    serde_json::to_value(s).unwrap()
}
fn draw(v: Value) -> Command {
    serde_json::from_value(json!({"type": "draw", "action": v})).unwrap()
}
fn make(v: Value) -> Command {
    serde_json::from_value(json!({"type": "make", "action": v})).unwrap()
}
fn no_problems(s: &State) {
    assert!(s.steps.iter().all(|s| s.problem.is_none()), "{:?}", s.steps);
    assert_eq!(s.warning, None);
}

/// A box on the bed with its middle at the origin, each side cut into `n` by `n` squares.
fn write_box(path: &Path, size: Vec3, n: usize) {
    let mut tris: Vec<[Vec3; 3]> = vec![];
    for axis in 0..3 {
        for high in [false, true] {
            let p = |i: usize, j: usize| {
                let mut v = [0.0; 3];
                v[axis] = high as u32 as f32;
                v[(axis + 1) % 3] = i as f32 / n as f32;
                v[(axis + 2) % 3] = j as f32 / n as f32;
                (Vec3::from(v) - Vec3::new(0.5, 0.5, 0.0)) * size
            };
            for (i, j) in (0..n).flat_map(|i| (0..n).map(move |j| (i, j))) {
                let (a, b, c, d) = (p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1));
                tris.extend(if high { [[a, b, c], [a, c, d]] } else { [[a, c, b], [a, d, c]] });
            }
        }
    }
    let mut out = vec![0u8; 80];
    out.extend((tris.len() as u32).to_le_bytes());
    for t in tris {
        out.extend([0u8; 12]);
        t.iter().flat_map(|p| p.to_array()).for_each(|v| out.extend(v.to_le_bytes()));
        out.extend([0u8; 2]);
    }
    std::fs::write(path, out).unwrap();
}

fn imported(app: &mut App, dir: &Path) {
    let path = dir.join("block.stl");
    write_box(&path, Vec3::new(40.0, 30.0, 10.0), 60);
    app.send(serde_json::from_value(json!({"type": "bring", "path": path})).unwrap());
    app.until("imported", |s| s.bodies.len() == 1 && s.busy.is_none());
    app.settle();
}

#[test]
fn a_sketch_on_an_imported_mesh_grows_and_cuts() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    imported(&mut app, dir.path());
    assert!(app.last.has_meshes && app.last.surface.is_none());

    // The whole top lights up before the click.
    app.act(Command::Mode { mode: Mode::Sketch });
    let top = at(8.0, 5.0, 10.0);
    app.point(Phase::Hover, top, false);
    let s = app.settle();
    let face = s.surface.clone().expect("a face under the pointer");
    assert!((face.area - 1200.0).abs() < 0.1 && face.triangles == 7200 && face.uneven < 1e-4, "{face:?}");
    app.shot("mesh-face");
    // Beside it there is none.
    app.point(Phase::Hover, glam::Vec2::new(3.0, 3.0), false);
    assert!(app.settle().surface.is_none());

    let s = app.click(top, false);
    assert_eq!(js(&s)["sketch"]["name"], "Sketch 1", "{:?}", s.warning);
    let flat = |x: f32, y: f32| {
        let d = 132.0;
        let camera = ekcad_view::camera::Camera { target: Vec3::new(0.0, 0.0, 10.0), distance: d, yaw: -std::f32::consts::FRAC_PI_2, pitch: std::f32::consts::FRAC_PI_2, ..Default::default() };
        camera.project(Vec3::new(x, y, 10.0), SIZE).unwrap()
    };
    app.act(draw(json!({"do": "tool", "tool": "rectangle"})));
    app.click(flat(-5.0, -5.0), false);
    app.click(flat(5.0, 5.0), false);
    app.shot("mesh-sketch");
    let s = app.act(make(json!({"do": "begin", "kind": "extrude", "color": 3})));
    assert_eq!(js(&s)["feature"]["join"], "add");
    app.act(make(json!({"do": "set", "field": "distance", "value": "12"})));
    let s = app.act(make(json!({"do": "finish"})));
    no_problems(&s);
    assert_eq!(s.bodies.len(), 1);
    app.shot("mesh-extruded");
    let id = ekcad_core::design::BodyId(s.selection[0].0, s.selection[0].1);
    let s = app.act(Command::Separate);
    assert!(s.warning.as_ref().unwrap().contains("one piece"), "{:?}", s.warning);
    app.select(&[id]);
    let high = size(&app.settle())[2];
    assert!((high - 22.0).abs() < 0.001, "{high}");

    // And again on what just grew, this time into it.
    app.act(Command::Mode { mode: Mode::Sketch });
    let s = app.click(at(1.0, 1.0, 22.0), false);
    assert_eq!(js(&s)["sketch"]["name"], "Sketch 2", "{:?}", s.warning);
    let s = app.act(make(json!({"do": "cancel"})));
    assert_eq!(s.steps.len(), 3);

    // The size of what counts can be changed, within reason.
    app.act(serde_json::from_value(json!({"type": "rough", "rough": {"uneven": 0.05, "reach": 3.0}})).unwrap());
    app.act(serde_json::from_value(json!({"type": "rough", "rough": {"uneven": -1.0, "reach": null}})).unwrap());
    assert_eq!(app.last.rough, Rough { uneven: 0.05, reach: Some(3.0) });
    app.act(Command::Mode { mode: Mode::Sketch });
    app.point(Phase::Hover, at(-14.0, -10.0, 10.0), false);
    let near = app.settle().surface.unwrap();
    assert!(near.area < 100.0, "{near:?}");

    // The work plane goes there too.
    app.act(Command::Mode { mode: Mode::Plane });
    let s = app.click(at(-14.0, -10.0, 10.0), false);
    assert!(s.custom_plane && s.mode == Mode::Select);
}

/// A place seen straight from above, the way a sketch on the bed starts.
fn above(p: Vec3) -> glam::Vec2 {
    let camera = ekcad_view::camera::Camera { target: Vec3::ZERO, distance: 132.0, yaw: -std::f32::consts::FRAC_PI_2, pitch: std::f32::consts::FRAC_PI_2, ..Default::default() };
    camera.project(p, SIZE).unwrap()
}
/// Waits between clicks, so that two of them are not a double-click.
fn slow_click(app: &mut App, p: Vec3) -> Value {
    std::thread::sleep(std::time::Duration::from_millis(400));
    app.point(Phase::Hover, above(p), false);
    js(&app.click(above(p), false))["sketch"].clone()
}

#[test]
fn edges_are_projected_with_a_click_and_follow() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let cube = app.add(ekcad_core::shape::Kind::Box, Some(at(0.0, 0.0, 0.0)), 1);
    app.act(serde_json::from_value(json!({"type": "startSketch", "on": "bed"})).unwrap());
    app.act(draw(json!({"do": "tool", "tool": "project"})));
    // One edge high above the plane, shown before it is there.
    app.point(Phase::Hover, above(Vec3::new(10.0, 2.0, 20.0)), false);
    app.shot("project-edge");
    let k = slow_click(&mut app, Vec3::new(10.0, 2.0, 20.0));
    assert_eq!((&k["areas"], &k["left"]), (&json!(0), &json!(0)), "{k}");
    assert!(app.last.can_undo && app.last.warning.is_none(), "{:?}", app.last.warning);
    let undone = app.act(Command::Undo);
    assert_eq!(js(&undone)["sketch"]["name"], "Sketch 1");
    app.act(Command::Redo);
    // The whole top, which has that edge already.
    app.point(Phase::Hover, above(Vec3::new(3.0, 2.0, 20.0)), false);
    app.shot("project-face");
    let k = slow_click(&mut app, Vec3::new(3.0, 2.0, 20.0));
    assert_eq!((&k["areas"], &k["left"]), (&json!(1), &json!(0)), "{k}");
    app.shot("project-done");
    // Once more takes all of it out, and it can come back.
    let k = slow_click(&mut app, Vec3::new(3.0, 2.0, 20.0));
    assert_eq!(k["areas"], 0);
    let k = slow_click(&mut app, Vec3::new(3.0, 2.0, 20.0));
    assert_eq!(k["areas"], 1);
    // Nothing is there.
    slow_click(&mut app, Vec3::new(30.0, 2.0, 0.0));
    assert!(app.last.warning.as_ref().unwrap().contains("made before this sketch"));

    app.act(draw(json!({"do": "tool", "tool": "select"})));
    app.act(make(json!({"do": "begin", "kind": "extrude", "color": 3})));
    app.act(make(json!({"do": "set", "field": "distance", "value": "5"})));
    let s = app.act(make(json!({"do": "finish"})));
    no_problems(&s);
    let plate = ekcad_core::design::BodyId(s.selection[0].0, s.selection[0].1);
    // The box moves and grows, and the plate goes along.
    app.select(&[cube]);
    app.set(cube, "width", 32.0);
    let s = app.select(&[plate]);
    near(size(&s), [32.0, 20.0, 5.0], 0.001);
    no_problems(&s);

    // Let go of, it stays as it is.
    let step = s.steps.iter().find(|s| s.name.contains("Sketch")).unwrap().id;
    app.act(Command::EditStep { step });
    assert_eq!(js(&app.settle())["sketch"]["linked"], 0);
    let k = js(&app.drag(above(Vec3::new(-24.0, -18.0, 0.0)), above(Vec3::new(24.0, 18.0, 0.0))))["sketch"].clone();
    assert_eq!((&k["picked"], &k["linked"]), (&json!(4), &json!(4)));
    app.shot("project-picked");
    let k = js(&app.act(draw(json!({"do": "unlink"}))))["sketch"].clone();
    assert_eq!((&k["linked"], &k["left"]), (&json!(0), &json!(8)));
    let s = app.act(make(json!({"do": "finish"})));
    no_problems(&s);
    app.select(&[cube]);
    app.set(cube, "width", 20.0);
    near(size(&app.select(&[plate])), [32.0, 20.0, 5.0], 0.001);
}

#[test]
fn the_face_of_a_mesh_is_projected() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    imported(&mut app, dir.path());
    app.act(serde_json::from_value(json!({"type": "startSketch", "on": "bed"})).unwrap());
    app.act(draw(json!({"do": "tool", "tool": "project"})));
    app.point(Phase::Hover, above(Vec3::new(3.0, 2.0, 10.0)), false);
    assert!(app.settle().surface.is_some());
    app.shot("project-mesh");
    let k = slow_click(&mut app, Vec3::new(3.0, 2.0, 10.0));
    assert_eq!((&k["areas"], &k["left"]), (&json!(1), &json!(0)), "{k}");
    // Only one side of it.
    slow_click(&mut app, Vec3::new(3.0, 2.0, 10.0));
    let k = slow_click(&mut app, Vec3::new(19.9, 2.0, 10.0));
    assert_eq!((&k["areas"], &k["picked"]), (&json!(0), &json!(0)));
    let path = dir.path().join("one.ekcad");
    app.act(Command::Save { path: path.clone() });
    let (design, _) = ekcad_core::file::load(&path).unwrap();
    let lines = design.steps.iter().find_map(|s| match &s.op {
        ekcad_core::design::Op::Sketch { sketch, .. } => Some(sketch.curves.iter().filter(|c| c.0 > 9).count()),
        _ => None,
    });
    assert_eq!(lines, Some(1));
}

#[test]
fn planes_and_copies_lie_on_mesh_faces() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    imported(&mut app, dir.path());
    app.act(make(json!({"do": "begin", "kind": "plane", "color": 1})));
    app.point(Phase::Hover, at(8.0, 5.0, 10.0), false);
    app.click(at(8.0, 5.0, 10.0), false);
    app.act(make(json!({"do": "set", "field": "offset", "value": "6"})));
    let s = app.act(make(json!({"do": "finish"})));
    no_problems(&s);
    let plane = js(&s)["planes"][0]["id"].clone();
    let s = app.act(serde_json::from_value(json!({"type": "startSketch", "on": format!("plane:{plane}")})).unwrap());
    no_problems(&s);
    let path = dir.path().join("plane.ekcad");
    app.act(Command::Save { path: path.clone() });
    let (design, last) = ekcad_core::file::load(&path).unwrap();
    let e = ekcad_core::eval::Evaluator::with(last).run(&design);
    let place = e.planes.values().next().unwrap();
    assert!((place.pos.z - 16.0).abs() < 1e-3, "{place:?}");
}

#[test]
fn a_mesh_that_is_cut_open_hides_nothing_there() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    imported(&mut app, dir.path());
    app.add(ekcad_core::shape::Kind::Box, Some(at(0.0, 0.0, 0.0)), 1);
    let placed = app.settle().bodies.len();
    assert_eq!(placed, 2);
    let length = |s: &State| js(s)["measured"]["rows"].as_array().and_then(|l| l.iter().find(|r| r[0] == "Length").cloned());
    // The mesh is in front of the lower part of the box.
    let low = at(4.0, -10.0, 0.0);
    app.act(Command::Mode { mode: Mode::Measure });
    assert_eq!(length(&app.click(low, false)), None);
    app.act(Command::ClearMeasure);
    app.act(Command::Section { section: Some(Section { axis: 1, at: Some(-10.0), flip: true }) });
    let s = app.click(low, false);
    app.shot("mesh-cut-open");
    assert!(length(&s).is_some(), "{:?}", s.measured);
}

#[test]
fn leaving_the_project_tool_puts_its_light_out() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    imported(&mut app, dir.path());
    app.act(serde_json::from_value(json!({"type": "startSketch", "on": "bed"})).unwrap());
    app.act(draw(json!({"do": "tool", "tool": "project"})));
    app.point(Phase::Hover, above(Vec3::new(3.0, 2.0, 10.0)), false);
    assert!(app.settle().surface.is_some());
    assert!(app.act(draw(json!({"do": "escape"}))).surface.is_none());
}
