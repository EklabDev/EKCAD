//! Sculpting tools, colours, imports, measuring, lining up, the cut through
//! the view and the print check, through the engine as the interface uses it.

#[path = "common/app.rs"]
mod app;
use app::*;
use ekcad_core::brush::{Falloff, MaskEdit};
use ekcad_core::color::filaments;
use ekcad_core::design::BodyId;
use ekcad_core::shape::Kind;
use ekcad_view::engine::*;
use glam::Vec2;
use std::time::Duration;

fn brush(tool: &str, radius: f32, color: u8) -> Command {
    Command::Brush { tool: tool.into(), radius, strength: 0.8, color }
}
fn id(s: &State) -> BodyId {
    BodyId(s.selection[0].0, s.selection[0].1)
}
fn sculpting(app: &mut App, triangles: usize) -> State {
    app.add(Kind::Box, Some(at(0.0, 0.0, 0.0)), 0);
    app.send(Command::Sculpt { triangles });
    app.until("sculpting", |s| s.sculpting && s.busy.is_none())
}

#[test]
fn masks_and_buckets_work_by_hand() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    sculpting(&mut app, 60_000);
    // Protect the top, then try to paint and push everything.
    app.act(brush("maskFace", 5.0, 1));
    let top = at(0.0, 0.0, 20.0);
    let s = app.click(top, false);
    assert!(s.masked);
    let masked = app.shot("mask-top");
    app.act(brush("paintColor", 5.0, 1));
    let side = at(10.0, 0.0, 10.0);
    app.click(side, false);
    let painted = app.shot("mask-painted");
    assert_ne!(masked, painted);
    // Picking gives the colour back to the interface.
    app.act(brush("pick", 5.0, 4));
    assert_eq!(app.click(side, false).paint, 1);
    assert_eq!(app.click(top, false).paint, 0, "the protected top was not painted");
    app.act(Command::Mask { edit: MaskEdit::Clear });
    assert!(!app.last.masked);
    // Each of these is one step back.
    app.act(Command::Undo);
    assert!(app.last.masked);
    app.act(Command::Undo);
    app.act(Command::Undo);
    let s = app.act(Command::Mask { edit: MaskEdit::Clear });
    assert!(!s.masked && s.sculpting);
    app.act(brush("pick", 5.0, 4));
    assert_eq!(app.click(side, false).paint, 0);
}

#[test]
fn detail_grows_under_the_brush_and_can_be_undone_and_reduced() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let start = sculpting(&mut app, 5_000).triangles;
    app.act(brush("draw", 3.0, 1));
    app.drag(at(-4.0, 0.0, 20.0), at(4.0, 0.0, 20.0));
    assert_eq!(app.last.triangles, start);
    app.act(Command::Undo);
    app.point(Phase::Leave, Vec2::ZERO, false);
    app.settle();
    let flat = app.shot("detail-before");
    app.act(Command::BrushShape { falloff: Falloff::Sharp, detail: true });
    let s = app.drag(at(-4.0, 0.0, 20.0), at(4.0, 0.0, 20.0));
    assert!(s.triangles > start + 500, "{} {start}", s.triangles);
    let fine = s.triangles;
    app.shot("detail-after");
    // One step takes back both the stroke and the new triangles.
    let s = app.act(Command::Undo);
    assert_eq!(s.triangles, start);
    app.point(Phase::Leave, Vec2::ZERO, false);
    app.settle();
    assert_eq!(app.shot("detail-undone"), flat);
    assert_eq!(app.act(Command::Redo).triangles, fine);
    app.drag(at(0.0, -4.0, 20.0), at(0.0, 4.0, 20.0));
    app.send(Command::Reduce { triangles: 3000 });
    app.until("reducing", |s| s.busy.is_some());
    let s = app.until("reduced", |s| s.sculpting && s.busy.is_none() && s.triangles <= 3000);
    assert!(s.triangles > 2900);
    app.act(Command::LeaveSculpt);
    app.shot("reduced");
}

#[test]
fn colors_come_apart_and_the_sculpt_keeps_its_past() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let b = app.add(Kind::Box, Some(at(0.0, 0.0, 0.0)), 0);
    app.send(Command::Sculpt { triangles: 30_000 });
    app.until("sculpting", |s| s.sculpting && s.busy.is_none());
    app.act(brush("paint", 4.0, 1));
    app.click(at(0.0, 0.0, 20.0), false);
    let s = app.act(Command::LeaveSculpt);
    let sculpt = id(&s);
    let info = serde_json::to_value(s.details.unwrap().sculpt.unwrap()).unwrap();
    assert_eq!((info["earlier"].as_bool(), info["behind"].as_bool()), (Some(false), Some(false)));
    let s = app.act(Command::ByColor { depth: 1.5 });
    assert_eq!(s.bodies.len(), 2);
    assert_eq!(s.bodies.iter().map(|b| b.color.unwrap()).collect::<Vec<_>>(), [0, 1]);
    assert!(s.bodies[1].name.contains("red"), "{}", s.bodies[1].name);
    assert!(s.steps.iter().all(|s| s.problem.is_none()), "{:?}", s.steps);
    app.shot("by-color");
    app.act(Command::Undo);
    // The box changes, so the sculpt follows. Its past can be brought back.
    app.act(Command::SetShape { id: b, field: "height".into(), value: 30.0 });
    let s = app.select(&[sculpt]);
    let info = serde_json::to_value(s.details.unwrap().sculpt.unwrap()).unwrap();
    assert_eq!((info["earlier"].as_bool(), info["behind"].as_bool()), (Some(true), Some(true)));
    let s = app.act(Command::BringBack { step: sculpt.0 });
    assert_eq!(s.bodies.len(), 2);
    near(size(&s), [20.0; 3], 0.1);
    app.select(&[sculpt]);
    near(size(&app.last), [20.0, 20.0, 30.0], 0.1);
    let s = app.act(Command::PauseSculpt { step: sculpt.0, on: true });
    near(size(&s), [20.0; 3], 0.1);
}

#[test]
fn files_from_elsewhere_are_added() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.add(Kind::Cylinder, Some(at(0.0, 0.0, 0.0)), 1);
    let amounts = app.last.details.clone().unwrap();
    assert!((amounts.volume.unwrap() - 6283.2).abs() < 1.0 && (amounts.area.unwrap() - 1885.0).abs() < 1.0, "{amounts:?}");
    for (ext, solid) in [("step", true), ("stl", false), ("3mf", false)] {
        let path = dir.path().join(format!("Some part.{ext}"));
        app.send(Command::Export { path: path.clone(), open: false, selected: false });
        app.until("exported", |s| s.notice.as_deref().is_some_and(|n| n.contains(ext)));
        app.act(Command::New);
        app.send(Command::Bring { path });
        app.until("added", |s| s.bodies.len() == 1 && s.busy.is_none());
        let s = app.settle();
        near(size(&s), [20.0; 3], 0.01);
        near(position(&s), [0.0; 3], 0.01);
        assert_eq!((s.bodies[0].name.as_str(), s.bodies[0].solid), ("Some part", solid));
        assert!(s.steps[0].problem.is_none());
        // It was in inches.
        let s = app.act(Command::SetImport { step: s.steps[0].id, scale: 25.4 });
        near(size(&s), [508.0; 3], 0.1);
        near(position(&s), [0.0; 3], 0.1);
        app.act(Command::Undo);
    }
    let glb = dir.path().join("a.glb");
    app.send(Command::Export { path: glb.clone(), open: false, selected: true });
    app.until("exported", |s| s.notice.as_deref().is_some_and(|n| n.contains("glb")));
    assert!(std::fs::read(glb).unwrap().starts_with(b"glTF"));
    std::fs::write(dir.path().join("bad.stl"), "nothing").unwrap();
    app.send(Command::Bring { path: dir.path().join("bad.stl") });
    app.until("refused", |s| s.warning.is_some() && s.busy.is_none());
}

#[test]
fn bodies_line_up_and_spread_evenly() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let ids: Vec<_> = [(-50.0, 10.0), (0.0, -20.0), (60.0, 30.0)].map(|(x, y)| app.add(Kind::Box, Some(at(x, y, 0.0)), 1)).into();
    app.act(Command::SetShape { id: ids[1], field: "width".into(), value: 40.0 });
    app.select(&ids);
    app.act(Command::Align { axis: 1, to: 0 });
    app.act(Command::Distribute { axis: 0 });
    let mut spots = vec![];
    for i in &ids {
        app.select(&[*i]);
        spots.push((position(&app.last), size(&app.last)));
    }
    assert!(spots.iter().all(|s| (s.0[1] - spots[1].0[1]).abs() < 1e-6), "{spots:?}");
    let gap = |a: usize, b: usize| (spots[b].0[0] - spots[b].1[0] / 2.0) - (spots[a].0[0] + spots[a].1[0] / 2.0);
    assert!((gap(0, 1) - gap(1, 2)).abs() < 1e-6 && gap(0, 1) > 0.0, "{spots:?}");
    // The others go to a locked one.
    app.act(Command::SetFlag { ids: vec![ids[2]], flag: Flag::Locked, on: true });
    app.select(&ids);
    app.act(Command::Align { axis: 0, to: 2 });
    app.select(&[ids[2]]);
    let fixed = position(&app.last)[0] + 10.0;
    app.select(&[ids[1]]);
    assert!((position(&app.last)[0] + 20.0 - fixed).abs() < 1e-6);
}

#[test]
fn measuring_between_what_is_clicked() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.add(Kind::Box, Some(at(0.0, 0.0, 0.0)), 1);
    app.add(Kind::Cylinder, Some(at(40.0, 0.0, 0.0)), 3);
    app.act(Command::Mode { mode: Mode::Measure });
    let rows = |s: &State| serde_json::to_value(s.measured.clone().unwrap().rows).unwrap();
    let value = |s: &State, label: &str| {
        let all = rows(s);
        let row = all.as_array().unwrap().iter().find(|r| r[0] == label).unwrap_or_else(|| panic!("no {label} in {all}")).clone();
        row[1].as_object().unwrap().values().next().unwrap().as_f64().unwrap()
    };
    let near = |a: f64, b: f64| assert!((a - b).abs() < 0.02, "{a} is not {b}");
    // The upper front edge of the box, then the round one of the cylinder.
    let s = app.click(at(3.0, -10.0, 20.0), false);
    near(value(&s, "Length"), 20.0);
    let round = at(40.0, -10.0, 20.0);
    let s = app.click(round, false);
    assert_eq!(s.measured.as_ref().unwrap().spots, 2);
    near(value(&s, "To the edge"), 10.0);
    app.shot("measure");
    // A third click starts over.
    let s = app.click(round, false);
    assert_eq!(s.measured.as_ref().unwrap().spots, 1);
    near(value(&s, "Radius"), 10.0);
    app.act(Command::ClearMeasure);
    // Two sides of the box.
    app.click(at(0.0, 0.0, 20.0), false);
    let s = app.click(at(0.0, -10.0, 10.0), false);
    near(value(&s, "Angle"), 90.0);
    let s = app.act(Command::Mode { mode: Mode::Select });
    assert!(s.measured.is_none());
}

#[test]
fn inspecting_faces_edges_and_many_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.add(Kind::Box, Some(at(0.0, 0.0, 0.0)), 1);
    let round = app.add(Kind::Cylinder, Some(at(40.0, 0.0, 0.0)), 3);
    app.act(Command::Mode { mode: Mode::Measure });
    let find = |s: &State, label: &str| {
        let all = serde_json::to_value(s.measured.clone().unwrap().rows).unwrap();
        let labels: Vec<_> = all.as_array().unwrap().iter().map(|r| r[0].to_string()).collect();
        assert_eq!(labels.len(), labels.iter().collect::<std::collections::HashSet<_>>().len(), "{labels:?}");
        all.as_array().unwrap().iter().find(|r| r[0] == label).map(|r| r[1].as_object().unwrap().values().next().unwrap().as_f64().unwrap())
    };
    let has = |s: &State, label: &str, v: f64| {
        let got = find(s, label).unwrap_or_else(|| panic!("no {label} in {:?}", s.measured));
        assert!((got - v).abs() < 1e-3, "{label} is {got}, not {v}");
    };
    let (top, front) = (at(0.0, 0.0, 20.0), at(0.0, -10.0, 10.0));
    // One face, then one place on it to another.
    app.point(Phase::Hover, top, false);
    app.shot("inspect-hover");
    let s = app.click(top, false);
    has(&s, "Area", 400.0);
    has(&s, "Around it", 80.0);
    assert_eq!(s.measured.as_ref().unwrap().items.len(), 1);
    app.shot("inspect-face");
    let s = app.click(at(5.0, 0.0, 20.0), false);
    has(&s, "Between the points", 5.0);
    assert_eq!(find(&s, "Total area"), None);
    app.act(Command::ClearMeasure);
    // Sides that meet have an angle, and no distance.
    app.click(top, false);
    let s = app.click(front, false);
    has(&s, "Angle", 90.0);
    has(&s, "Total area", 800.0);
    assert_eq!(find(&s, "Nearest"), None);
    // The side of the box and the round wall.
    let wall = at(40.0, -10.0, 10.0);
    let s = app.click(wall, false);
    has(&s, "Radius", 10.0);
    has(&s, "Area", std::f64::consts::TAU * 200.0);
    let s = app.click(front, false);
    // From the corner at 10, -10 to the wall around 40, 0.
    has(&s, "Nearest", 1000f64.sqrt() - 10.0);
    has(&s, "Axis to the face", 10.0);
    app.shot("inspect-wall");
    app.act(Command::ClearMeasure);
    // Shift adds, and takes away what is there already.
    let edges = [at(3.0, -10.0, 20.0), at(10.0, 3.0, 20.0), at(-10.0, 3.0, 20.0), at(3.0, 10.0, 20.0)];
    edges.iter().for_each(|e| _ = app.click(*e, true));
    let s = app.last.clone();
    assert_eq!(s.measured.as_ref().unwrap().spots, 4, "{:?}", s.measured);
    has(&s, "Total length", 80.0);
    let s = app.click(top, true);
    has(&s, "Total area", 400.0);
    has(&s, "Total length", 80.0);
    app.shot("inspect-many");
    let s = app.click(edges[1], true);
    has(&s, "Total length", 60.0);
    // Nearest is between what is really there.
    app.act(Command::ClearMeasure);
    app.click(edges[1], false);
    let s = app.click(at(40.0, -10.0, 20.0), false);
    has(&s, "Nearest", 20.0);
    has(&s, "To the edge", 30.0);
    app.shot("inspect-nearest");
    // Empty space turns the view, a click there clears.
    let chosen = app.last.selection.clone();
    let empty = Vec2::new(30.0, 30.0);
    app.point(Phase::Down, empty, false);
    app.point(Phase::Move, empty + Vec2::new(40.0, 10.0), false);
    app.point(Phase::Up, empty + Vec2::new(40.0, 10.0), false);
    assert_eq!(app.settle().measured.unwrap().spots, 2);
    let s = app.click(empty, false);
    assert_eq!((s.measured.unwrap().spots, s.selection), (0, chosen));
    // Nothing is told about a body that has changed.
    app.home();
    app.click(edges[0], false);
    app.select(&[round]);
    app.act(Command::SetFlag { ids: vec![BodyId(1, 0), round], flag: Flag::Hidden, on: true });
    assert_eq!(app.last.measured.as_ref().map(|m| m.spots), Some(0));
}

#[test]
fn the_view_can_be_cut_open() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.add(Kind::Tube, Some(at(0.0, 0.0, 0.0)), 1);
    let far = app.add(Kind::Box, Some(at(0.0, 40.0, 0.0)), 3);
    app.act(Command::Select { ids: vec![], extend: false });
    let whole = app.shot("section-off");
    // Everything in front of y = 0 goes. The camera looks from the front.
    let s = app.act(Command::Section { section: Some(Section { axis: 1, at: Some(0.0), flip: true }) });
    assert_eq!(s.section.unwrap().range, [-10.0, 50.0]);
    assert_ne!(app.shot("section-on"), whole);
    // What was cut away cannot be clicked.
    let front = at(0.0, -10.0, 3.0);
    let s = app.click(front, false);
    assert!(s.selection.is_empty() || id(&s) != far);
    let s = app.act(Command::Section { section: None });
    assert!(s.section.is_none());
    app.act(Command::Select { ids: vec![], extend: false });
    app.point(Phase::Leave, Vec2::ZERO, false);
    app.settle();
    assert_eq!(app.shot("section-gone"), whole);
}

#[test]
fn filaments_change_how_everything_looks() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.add(Kind::Box, Some(at(0.0, 0.0, 0.0)), 1);
    let before = app.shot("filament-red");
    let mut list = filaments();
    list[1].name = "Lilac silk".into();
    list[1].color = [190, 140, 230];
    list[1].loaded = false;
    let s = app.act(Command::Filaments { filaments: list });
    assert_eq!(s.filaments[1].name, "Lilac silk");
    assert_ne!(app.shot("filament-lilac"), before);
    let path = dir.path().join("a.3mf");
    app.send(Command::Export { path, open: false, selected: false });
    let s = app.until("exported", |s| s.notice.as_deref().is_some_and(|n| n.contains("a.3mf")));
    assert!(s.notice.unwrap().contains("Not loaded in your printer: Lilac silk"));
    // A new design is for the same printer.
    assert_eq!(app.act(Command::New).filaments[1].name, "Lilac silk");
}

#[test]
fn the_print_check_finds_problems() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let a = app.add(Kind::Box, Some(at(0.0, 0.0, 0.0)), 1);
    app.set(a, "height", 0.4);
    let b = app.add(Kind::Cylinder, Some(at(40.0, 0.0, 0.0)), 1);
    app.act(Command::Output { output: Output { bed: [180.0; 3], ..Default::default() } });
    app.set(b, "height", 200.0);
    app.act(Command::CheckPrint { selected: false });
    let s = app.until("checked", |s| s.check.is_some());
    let list = s.check.unwrap();
    assert!(list[0].thin > 0.5 && list[0].fits && list[0].closed, "{:?}", list[0]);
    assert!(list[1].thin == 0.0 && !list[1].fits, "{:?}", list[1]);
    app.shot("check");
    // The result is about this version only.
    assert!(app.set(b, "height", 20.0).check.is_none());
}

#[test]
fn a_picture_lies_behind_the_sketch() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.png");
    let mut png = png::Encoder::new(std::fs::File::create(&path).unwrap(), 64, 32);
    png.set_color(png::ColorType::Rgb);
    let data: Vec<u8> = (0..64 * 32).flat_map(|i| if (i / 8) % 2 == 0 { [250, 60, 60] } else { [60, 60, 250] }).collect();
    png.write_header().unwrap().write_image_data(&data).unwrap();
    let mut app = App::new(dir.path());
    app.act(Command::StartSketch { on: "bed".into() });
    let before = app.shot("picture-off");
    app.act(Command::Draw { action: Draw::Picture { path } });
    assert_ne!(app.shot("picture-on"), before);
    app.act(Command::Draw { action: Draw::SetPicture { width: Some(40.0), opacity: Some(0.3), by: None } });
    app.act(Command::Make { action: Make::Finish });
    // It is still there after saving and opening.
    let file = dir.path().join("d.ekcad");
    app.send(Command::Save { path: file.clone() });
    app.until("saved", |s| s.path.is_some() && s.busy.is_none());
    app.act(Command::New);
    app.send(Command::Open { path: file });
    app.until("opened", |s| s.sketches.len() == 1 && s.busy.is_none());
    let step = app.last.steps[0].id;
    let s = app.act(Command::EditStep { step });
    let sketch = serde_json::to_value(s.sketch.unwrap()).unwrap();
    assert_eq!(sketch["picture"][0], 40.0);
    app.shot("picture-back");
}

#[test]
fn snapping_to_a_step_and_a_hole() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.act(Command::Grid { step: 0.0 });
    app.add(Kind::Tube, Some(at(0.0, 0.0, 0.0)), 1);
    let b = app.add(Kind::Box, Some(at(50.0, 7.3, 0.0)), 3);
    app.act(Command::SetShape { id: b, field: "width".into(), value: 6.0 });
    app.act(Command::SetShape { id: b, field: "depth".into(), value: 6.0 });
    app.act(Command::Select { ids: vec![], extend: false });
    // Dropped a little beside the middle of the hole.
    let from = at(50.0, 7.3, 20.0);
    let s = app.drag(from, from + (at(0.4, 0.3, 20.0) - at(50.0, 7.3, 20.0)));
    near(position(&s), [0.0; 3], 1e-3);
}

#[test]
fn long_work_can_be_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    sculpting(&mut app, 1_000_000);
    app.send(Command::Reduce { triangles: 10_000 });
    app.until("reducing", |s| s.busy.as_deref() == Some("Reducing"));
    std::thread::sleep(Duration::from_millis(300));
    app.send(Command::Stop);
    let s = app.until("stopped", |s| s.busy.is_none());
    assert!(s.sculpting && s.triangles > 900_000, "{}", s.triangles);
    assert_eq!(s.notice.as_deref(), Some("Stopped."));
}

#[test]
fn copies_follow_a_drawn_line() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let draw = |v: serde_json::Value| serde_json::from_value::<Command>(serde_json::json!({ "type": "draw", "action": v })).unwrap();
    app.add(Kind::Cylinder, Some(at(0.0, 0.0, 0.0)), 1);
    app.act(Command::StartSketch { on: "bed".into() });
    app.act(draw(serde_json::json!({ "do": "tool", "tool": "line" })));
    app.click(Vec2::new(300.0, 600.0), false);
    app.click(Vec2::new(900.0, 600.0), false);
    app.act(draw(serde_json::json!({ "do": "escape" })));
    app.act(Command::Make { action: Make::Finish });
    app.home();
    let body = BodyId(app.last.steps[0].id, 0);
    app.select(&[body]);
    app.act(serde_json::from_str(r#"{"type":"make","action":{"do":"begin","kind":"path","color":1}}"#).unwrap());
    let before = app.last.feature.clone().map(|f| serde_json::to_value(f).unwrap()).unwrap();
    assert_eq!((before["kind"].as_str(), before["ready"].as_bool()), (Some("path"), Some(false)), "{before}");
    // The line lies somewhere in front. Find it the way a hand would.
    let mut found = false;
    for y in (380..780).step_by(4) {
        app.click(Vec2::new(600.0, y as f32), false);
        if app.last.feature.as_ref().is_some_and(|f| serde_json::to_value(f).unwrap()["ready"] == true) {
            found = true;
            break;
        }
    }
    assert!(found, "the line could not be picked");
    app.shot("path");
    let s = app.act(Command::Make { action: Make::Finish });
    assert!(s.steps.iter().all(|s| s.problem.is_none()), "{:?}", s.steps);
    assert_eq!(s.bodies.len(), 5);
}

/// What Stage 6 is for: sculpt, paint, print.
#[test]
fn a_sculpted_and_painted_part_goes_to_the_printer() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    sculpting(&mut app, 120_000);
    app.act(brush("paintFace", 5.0, 1));
    app.click(at(0.0, -10.0, 10.0), false);
    app.act(brush("clay", 5.0, 1));
    app.drag(at(-6.0, 0.0, 20.0), at(6.0, 0.0, 20.0));
    app.act(brush("paint", 3.0, 3));
    app.drag(at(-6.0, 0.0, 20.5), at(6.0, 0.0, 20.5));
    app.act(Command::LeaveSculpt);
    app.shot("painted");
    let shots = std::env::var_os("EKCAD_SHOTS").map(std::path::PathBuf::from);
    let path = shots.unwrap_or(dir.path().into()).join("painted.3mf");
    app.send(Command::Export { path: path.clone(), open: false, selected: false });
    app.until("exported", |s| s.notice.as_deref().is_some_and(|n| n.contains("painted.3mf")));
    let bytes = std::fs::read(&path).unwrap();
    let (list, note) = ekcad_core::bring::read(&bytes, ekcad_core::bring::Format::ThreeMf, 1.0).unwrap();
    assert!(list.len() == 1 && note.is_none(), "{note:?}");
    let mesh = list[0].part.trimesh().unwrap();
    assert!(mesh.is_watertight());
    let mut colors = list[0].part.colors().unwrap();
    colors.sort();
    assert_eq!(colors, [0, 1, 3]);
}

#[test]
fn copies_in_one_stl_come_apart() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    // Three boxes, saved as one shape.
    for x in [-30.0, 0.0, 30.0] {
        app.add(Kind::Box, Some(at(x, 0.0, 0.0)), 0);
    }
    let ids: Vec<BodyId> = app.last.bodies.iter().map(|b| BodyId(b.id.0, b.id.1)).collect();
    app.select(&ids);
    app.act(Command::Combine { kind: ekcad_core::geom::Combine::Group });
    let path = dir.path().join("three.stl");
    let placed: Vec<_> = app.last.bodies.iter().map(|b| BodyId(b.id.0, b.id.1)).collect();
    assert_eq!(placed.len(), 1);
    app.send(Command::Export { path: path.clone(), open: false, selected: false });
    app.until("exported", |s| s.notice.as_deref().is_some_and(|n| n.starts_with("Saved three.stl")));
    let group = placed[0];
    app.select(&[group]);
    app.act(Command::Delete);
    app.send(serde_json::from_value(serde_json::json!({"type": "bring", "path": path})).unwrap());
    app.until("imported", |s| s.bodies.len() == 1 && s.busy.is_none());
    let s = app.last.clone();
    assert_eq!(s.bodies.len(), 1, "{:?} {:?}", s.warning, s.notice);
    app.select(&[BodyId(s.bodies[0].id.0, s.bodies[0].id.1)]);
    let s = app.act(Command::Separate);
    assert_eq!((s.bodies.len(), s.selection.len()), (3, 3), "{:?}", s.warning);
    assert!(s.notice.as_ref().unwrap().contains("3 objects"));
    assert!(s.steps.iter().all(|s| s.problem.is_none()), "{:?}", s.steps);
    app.shot("separate");
    // Each is an object of its own now, and is one piece.
    let one = BodyId(s.bodies[1].id.0, s.bodies[1].id.1);
    let s = app.select(&[one]);
    near(size(&s), [20.0; 3], 0.1);
    assert!(app.act(Command::Separate).warning.unwrap().contains("one piece"));
    app.act(Command::Delete);
    assert_eq!(app.last.bodies.len(), 2);
    app.act(Command::Undo);
    // It is still so after saving and opening.
    let file = dir.path().join("a.ekcad");
    app.send(serde_json::from_value(serde_json::json!({"type": "save", "path": file})).unwrap());
    app.until("saved", |s| s.busy.is_none() && s.path.is_some());
    app.act(Command::Delete);
    app.send(serde_json::from_value(serde_json::json!({"type": "open", "path": file})).unwrap());
    app.until("opened", |s| s.busy.is_none() && s.bodies.len() == 3);
    app.settle();
    assert_eq!(app.last.bodies.len(), 3);
    assert!(app.last.steps.iter().all(|s| s.problem.is_none()));
    app.act(Command::RemoveStep { step: one.0 });
    assert_eq!(app.last.bodies.len(), 1);
}

#[test]
fn inspecting_a_mesh_counts_all_of_a_face() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    // A star with 400 points, 5 mm thick. Its outline has far more edges than a face keeps.
    let n = 800;
    let p = |i: usize, z: f64| {
        let (a, r) = ((i % n) as f64 / n as f64 * std::f64::consts::TAU, if i % 2 == 0 { 50.0 } else { 49.0 });
        [r * a.cos(), r * a.sin(), z]
    };
    let mut text = "solid star\n".to_string();
    let mut tri = |t: [[f64; 3]; 3]| {
        text += "facet normal 0 0 0\nouter loop\n";
        t.iter().for_each(|v| text += &format!("vertex {} {} {}\n", v[0], v[1], v[2]));
        text += "endloop\nendfacet\n";
    };
    for i in 0..n {
        tri([[0.0, 0.0, 5.0], p(i, 5.0), p(i + 1, 5.0)]);
        tri([[0.0, 0.0, 0.0], p(i + 1, 0.0), p(i, 0.0)]);
        tri([p(i, 0.0), p(i + 1, 0.0), p(i + 1, 5.0)]);
        tri([p(i, 0.0), p(i + 1, 5.0), p(i, 5.0)]);
    }
    text += "endsolid star\n";
    let file = dir.path().join("star.stl");
    std::fs::write(&file, text).unwrap();
    app.send(Command::Bring { path: file });
    app.until("the star", |s| s.bodies.len() == 1 && s.busy.is_none());
    app.act(Command::Mode { mode: Mode::Plane });
    app.act(Command::Rough { rough: Rough { uneven: 0.01, reach: Some(3.0) } });
    app.act(Command::Mode { mode: Mode::Measure });
    let s = app.click(at(4.0, 3.0, 5.0), false);
    let rows = serde_json::to_value(s.measured.unwrap().rows).unwrap();
    let find = |l: &str| rows.as_array().unwrap().iter().find(|r| r[0] == l).unwrap()[1].as_object().unwrap().values().next().unwrap().as_f64().unwrap();
    let side = |i: usize| (0..2).map(|k| (p(i, 0.0)[k] - p(i + 1, 0.0)[k]).powi(2)).sum::<f64>().sqrt();
    let around: f64 = (0..n).map(side).sum();
    assert!((find("Around it") - around).abs() < 0.01, "{} is not {around}", find("Around it"));
    assert!((find("Area") - 50.0 * 49.0 * std::f64::consts::PI).abs() < 1.0, "{}", find("Area"));
    // Cut open, only what is left lights up.
    app.act(Command::Section { section: Some(Section { axis: 1, at: Some(0.0), flip: true }) });
    app.shot("inspect-cut");
}
