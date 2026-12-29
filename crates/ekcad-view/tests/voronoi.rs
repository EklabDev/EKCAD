//! Patterns of cells, as the interface uses them: picking a face or an area,
//! changing the settings, raising the bars and cutting out the cells.

#[path = "common/app.rs"]
mod app;
use app::*;
use ekcad_core::feature::Join;
use ekcad_core::shape::Kind;
use ekcad_view::engine::*;
use serde_json::{Value, json};

fn begin(app: &mut App, kind: &str) -> State {
    app.act(Command::Make { action: Make::Begin { kind: kind.into(), color: 3 } })
}
fn set(app: &mut App, field: &str, value: &str) -> State {
    app.act(Command::Make { action: Make::Set { field: field.into(), value: value.into() } })
}
fn finish(app: &mut App) -> State {
    app.act(Command::Make { action: Make::Finish })
}
/// The panel, as the interface gets it.
fn panel(s: &State) -> Value {
    serde_json::to_value(s.feature.as_ref().expect("no panel")).unwrap()
}
fn list(s: &State) -> Value {
    serde_json::to_value(&s.sketches).unwrap()
}
/// A plate of 60 x 60 x 4 in the middle of the bed.
fn plate(app: &mut App) {
    let id = app.add(Kind::Box, Some(at(0.0, 0.0, 0.0)), 1);
    app.set(id, "width", 60.0);
    app.set(id, "depth", 60.0);
    app.set(id, "height", 4.0);
}
/// Picks the top of the plate for a new pattern.
fn on_top(app: &mut App) -> State {
    begin(app, "voronoi");
    app.click(at(5.0, 5.0, 4.0), false)
}

#[test]
fn bars_on_a_face() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    plate(&mut app);
    let s = begin(&mut app, "voronoi");
    let p = panel(&s);
    assert_eq!((&p["kind"], &p["ready"]), (&"voronoi".into(), &false.into()));
    assert!(s.steps.last().unwrap().problem.is_none());
    let s = app.click(at(5.0, 5.0, 4.0), false);
    let p = panel(&s);
    assert_eq!(p["ready"], true, "{p}");
    assert!(p["problem"].is_null(), "{p}");
    let cells: usize = p["picked"].as_str().unwrap().split(' ').next().unwrap().parse().unwrap();
    assert!((40..90).contains(&cells), "{cells}");
    app.shot("voronoi-pattern");
    // Larger cells are fewer.
    let p = panel(&set(&mut app, "size", "15"));
    let fewer: usize = p["picked"].as_str().unwrap().split(' ').next().unwrap().parse().unwrap();
    assert!(fewer < cells / 2, "{fewer} of {cells}");
    // Straight on to a solid: the bars stand on the body.
    let s = begin(&mut app, "extrude");
    let p = panel(&s);
    assert_eq!((&p["join"], &p["choices"][0][2]), (&"add".into(), &"bars".into()), "{p}");
    assert_eq!(p["picked"], "Voronoi");
    set(&mut app, "distance", "3");
    let s = finish(&mut app);
    assert!(s.steps.iter().all(|x| x.problem.is_none()), "{:?}", s.steps);
    near(size(&s), [60.0, 60.0, 7.0], 0.01);
    assert_eq!(list(&s)[0]["hidden"], true);
    app.shot("voronoi-raised");
    // Two steps, and each one can be taken back.
    let s = app.act(Command::Undo);
    assert_eq!((s.steps.len(), &list(&s)[0]["hidden"]), (2, &false.into()));
    let s = app.act(Command::Undo);
    assert_eq!(s.steps.len(), 1);
}

#[test]
fn cells_cut_out_and_changed_later() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    plate(&mut app);
    on_top(&mut app);
    let s = finish(&mut app);
    assert_eq!((s.steps.len(), s.steps[1].name.as_str(), s.steps[1].kind.as_str()), (2, "Voronoi", "voronoi"));
    let pattern = s.steps[1].id;
    begin(&mut app, "extrude");
    let s = app.act(Command::Make { action: Make::Choose { field: "use".into(), value: "cells".into() } });
    let p = panel(&s);
    assert_eq!((&p["join"], &p["choices"][0][2]), (&"cut".into(), &"cells".into()), "{p}");
    let toggle = |key: &str| p["toggles"].as_array().unwrap().iter().find(|t| t[0] == key).unwrap()[2].clone();
    assert_eq!((toggle("flip"), toggle("through")), (true.into(), true.into()));
    let s = finish(&mut app);
    assert!(s.steps.iter().all(|x| x.problem.is_none()), "{:?}", s.steps);
    near(size(&s), [60.0, 60.0, 4.0], 0.01);
    app.shot("voronoi-cut");
    // The pattern opens again, with its settings and its place in the timeline.
    let s = app.act(Command::EditStep { step: pattern });
    let p = panel(&s);
    assert_eq!((&p["kind"], &p["new"]), (&"voronoi".into(), &false.into()));
    set(&mut app, "size", "20");
    set(&mut app, "round", "100");
    let s = finish(&mut app);
    assert!(s.steps.iter().all(|x| x.problem.is_none() && x.active), "{:?}", s.steps);
    app.shot("voronoi-changed");
    // Cancel puts it back.
    app.act(Command::EditStep { step: pattern });
    set(&mut app, "size", "9");
    app.act(Command::Make { action: Make::Cancel });
    let s = app.act(Command::EditStep { step: pattern });
    assert_eq!(panel(&s)["fields"][0][3], "20");
    // Settings that cannot work say so, and the solid stays as it is.
    let p = panel(&set(&mut app, "bars", "50"));
    assert!(p["problem"].as_str().unwrap().contains("too wide"), "{p}");
}

#[test]
fn names_hiding_and_picking_by_hand() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    // With nothing there it says what it needs.
    let s = begin(&mut app, "voronoi");
    assert!(s.feature.is_none() && s.warning.unwrap().contains("flat face"));
    plate(&mut app);
    // Finished without a face there is nothing to keep.
    begin(&mut app, "voronoi");
    assert_eq!(finish(&mut app).steps.len(), 1);
    on_top(&mut app);
    let s = finish(&mut app);
    let id = s.steps[1].id;
    let s = app.act(Command::SetSketch { step: id, name: Some("Grille".into()), hidden: Some(true) });
    assert_eq!((&list(&s)[0]["name"], &list(&s)[0]["kind"], &list(&s)[0]["hidden"]), (&"Grille".into(), &"voronoi".into(), &true.into()));
    app.act(Command::SetSketch { step: id, name: None, hidden: Some(false) });
    // The bars come by themselves. A click on them and on a cell swaps the two.
    begin(&mut app, "extrude");
    app.act(Command::Make { action: Make::Join { join: Join::New } });
    let corner = at(-29.5, -29.5, 4.0);
    let s = app.click(corner, false);
    assert_eq!(panel(&s)["ready"], false);
    let s = app.click(corner, false);
    assert_eq!((&panel(&s)["ready"], &panel(&s)["join"]), (&true.into(), &"add".into()));
    app.act(Command::Make { action: Make::Cancel });
    // The side of the plate is a face of its own.
    app.act(Command::EditStep { step: id });
    let s = app.click(at(0.0, -30.0, 2.0), false);
    assert!(panel(&s)["problem"].as_str().is_some_and(|p| p.contains("border")), "{}", panel(&s));
}

#[test]
fn a_mesh_and_a_round_side() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let id = app.add(Kind::Cylinder, Some(at(0.0, 0.0, 0.0)), 1);
    app.set(id, "width", 50.0);
    app.set(id, "height", 30.0);
    // The round side cannot be picked, the top can.
    begin(&mut app, "voronoi");
    let front = ekcad_view::camera::Camera::default().eye();
    let way = glam::Vec2::new(front.x, front.y).normalize() * 25.0;
    let s = app.click(at(way.x, way.y, 15.0), false);
    assert_eq!(panel(&s)["ready"], false);
    let s = app.click(at(0.0, 0.0, 30.0), false);
    assert_eq!(panel(&s)["ready"], true);
    begin(&mut app, "extrude");
    let s = finish(&mut app);
    assert!(s.steps.iter().all(|x| x.problem.is_none()), "{:?}", s.steps);
    near(size(&s), [50.0, 50.0, 40.0], 0.02);
}

/// A flat box from an STL file, 40 x 40 x 4.
fn imported(app: &mut App, dir: &std::path::Path) {
    let mut out = vec![0u8; 80];
    out.extend(12u32.to_le_bytes());
    for (axis, high) in (0..6).map(|i| (i / 2, i % 2 == 1)) {
        let p = |i: f32, j: f32| {
            let mut v = [0.0f32; 3];
            (v[axis], v[(axis + 1) % 3], v[(axis + 2) % 3]) = (high as u32 as f32, i, j);
            [v[0] * 40.0 - 20.0, v[1] * 40.0 - 20.0, v[2] * 4.0]
        };
        let (a, b, c, d) = (p(0.0, 0.0), p(1.0, 0.0), p(1.0, 1.0), p(0.0, 1.0));
        for t in if high { [[a, b, c], [a, c, d]] } else { [[a, c, b], [a, d, c]] } {
            out.extend([0u8; 12]);
            t.iter().flatten().for_each(|v| out.extend(v.to_le_bytes()));
            out.extend([0u8; 2]);
        }
    }
    let path = dir.join("flat.stl");
    std::fs::write(&path, out).unwrap();
    app.send(serde_json::from_value(json!({"type": "bring", "path": path})).unwrap());
    app.until("imported", |s| s.bodies.len() == 1 && s.busy.is_none());
    app.settle();
}

#[test]
fn on_an_imported_mesh() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    imported(&mut app, dir.path());
    begin(&mut app, "voronoi");
    let s = app.click(at(3.0, 3.0, 4.0), false);
    assert_eq!(panel(&s)["ready"], true, "{}", panel(&s));
    let p = panel(&set(&mut app, "size", "5"));
    assert!(p["problem"].is_null() && p["picked"].as_str().unwrap().ends_with("cells"), "{p}");
    begin(&mut app, "extrude");
    app.act(Command::Make { action: Make::Choose { field: "use".into(), value: "cells".into() } });
    let s = finish(&mut app);
    assert!(s.steps.iter().all(|x| x.problem.is_none()), "{:?}", s.steps);
    near(size(&s), [40.0, 40.0, 4.0], 0.05);
    app.shot("voronoi-mesh");
}

#[test]
fn in_an_area_of_a_sketch() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let draw = |v: Value| serde_json::from_value::<Command>(json!({"type": "draw", "action": v})).unwrap();
    app.act(serde_json::from_value(json!({"type": "startSketch", "on": "bed"})).unwrap());
    app.act(draw(json!({"do": "tool", "tool": "circle"})));
    let middle = SIZE / 2.0;
    app.click(middle, false);
    app.click(middle + glam::Vec2::new(250.0, 0.0), false);
    // Straight from the open sketch, whose only area is taken.
    let s = begin(&mut app, "voronoi");
    let p = panel(&s);
    assert_eq!(p["ready"], true, "{p}");
    assert!(p["problem"].is_null(), "{p}");
    app.shot("voronoi-sketch");
    // Without a body it becomes one.
    let s = begin(&mut app, "extrude");
    assert_eq!((&panel(&s)["join"], &panel(&s)["ready"]), (&"new".into(), &true.into()));
    let s = finish(&mut app);
    assert!(s.steps.iter().all(|x| x.problem.is_none()), "{:?}", s.steps);
    assert_eq!(s.bodies.len(), 1);
    let rows = list(&s);
    assert!(rows.as_array().unwrap().iter().all(|r| r["hidden"] == true) && rows.as_array().unwrap().len() == 2, "{rows}");
    app.shot("voronoi-coaster");
}

fn choose(app: &mut App, part: &str) -> Value {
    panel(&app.act(Command::Make { action: Make::Choose { field: "use".into(), value: part.into() } }))
}
fn join(app: &mut App, join: Join) -> Value {
    panel(&app.act(Command::Make { action: Make::Join { join } }))
}
/// The join, and whether it goes the other way and all the way through.
fn ways(p: &Value) -> (String, bool, bool) {
    let on = |key: &str| p["toggles"].as_array().unwrap().iter().any(|t| t[0] == key && t[2] == true);
    (p["join"].as_str().unwrap().into(), on("flip"), on("through"))
}
fn raised() -> (String, bool, bool) {
    ("add".into(), false, false)
}
fn cut() -> (String, bool, bool) {
    ("cut".into(), true, true)
}

#[test]
fn bars_and_cells_change_places() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    plate(&mut app);
    on_top(&mut app);
    finish(&mut app);
    let p = panel(&begin(&mut app, "extrude"));
    assert_eq!(ways(&p), raised());
    // In the view: a cell joins the bars, then the bars leave.
    let (bar, cell) = (at(-29.5, -29.5, 4.0), at(5.0, 5.0, 4.0));
    let p = panel(&app.click(cell, false));
    assert_eq!((ways(&p), &p["choices"][0][2]), (raised(), &"both".into()));
    let p = panel(&app.click(bar, false));
    assert_eq!((ways(&p), &p["choices"][0][2]), (cut(), &"cells".into()));
    // Raised after all: not through the plate.
    assert_eq!(ways(&join(&mut app, Join::Add)), raised());
    assert_eq!(ways(&choose(&mut app, "bars")), raised());
    assert_eq!(ways(&choose(&mut app, "cells")), cut());
    // A body of its own stays one.
    join(&mut app, Join::New);
    assert_eq!(choose(&mut app, "bars")["join"], "new");
    join(&mut app, Join::Add);
    let s = finish(&mut app);
    let step = s.steps[2].id;
    // And the same later on.
    app.act(Command::EditStep { step });
    assert_eq!(ways(&choose(&mut app, "cells")), cut());
    assert_eq!(ways(&choose(&mut app, "bars")), raised());
    choose(&mut app, "cells");
    let s = finish(&mut app);
    assert!(s.steps.iter().all(|x| x.problem.is_none()), "{:?}", s.steps);
    near(size(&s), [60.0, 60.0, 4.0], 0.01);
}

#[test]
fn it_can_be_seen_while_it_is_changed() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    plate(&mut app);
    let id = finish_on_top(&mut app);
    begin(&mut app, "extrude");
    finish(&mut app);
    // It is hidden by now, and drawn all the same while it is open.
    app.act(Command::EditStep { step: id });
    app.point(Phase::Hover, glam::Vec2::new(3.0, 3.0), false);
    app.settle();
    let small = app.shot("voronoi-editing");
    set(&mut app, "size", "20");
    assert_ne!(small, app.shot("voronoi-editing-large"));
}
fn finish_on_top(app: &mut App) -> u32 {
    on_top(app);
    finish(app).steps[1].id
}

#[test]
fn a_grille_outlives_its_plate() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    plate(&mut app);
    let body = app.last.bodies[0].clone();
    let first = serde_json::to_value(&body).unwrap()["id"].clone();
    finish_on_top(&mut app);
    begin(&mut app, "extrude");
    join(&mut app, Join::New);
    let s = finish(&mut app);
    assert_eq!(s.bodies.len(), 2);
    app.select(&[serde_json::from_value(first).unwrap()]);
    let s = app.act(Command::Delete);
    assert_eq!(s.bodies.len(), 1);
    assert!(s.steps.iter().all(|x| x.problem.is_none()), "{:?}", s.steps);
    app.act(Command::SelectAll);
    near(size(&app.last), [60.0, 60.0, 10.0], 0.01);
}

#[test]
fn a_very_large_pattern() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let id = app.add(Kind::Box, Some(at(0.0, 0.0, 0.0)), 1);
    ["width", "depth"].iter().for_each(|k| _ = app.set(id, k, 200.0));
    begin(&mut app, "voronoi");
    app.click(at(5.0, 5.0, 20.0), false);
    let start = std::time::Instant::now();
    let p = panel(&set(&mut app, "size", "5.2"));
    let made = start.elapsed().as_secs_f64();
    let cells: usize = p["picked"].as_str().unwrap().split(' ').next().unwrap().parse().unwrap();
    assert!((1500..2000).contains(&cells), "{cells}");
    let start = std::time::Instant::now();
    begin(&mut app, "extrude");
    let grown = start.elapsed().as_secs_f64();
    // Moving the pointer over it draws it again each time.
    let start = std::time::Instant::now();
    for i in 0..20 {
        app.point(Phase::Hover, at(i as f32, 5.0, 20.0), false);
        app.settle();
        app.shot("voronoi-large");
    }
    let each = start.elapsed().as_secs_f64() / 20.0;
    println!("{cells} cells: made {made:.2} s, extruded {grown:.2} s, each picture {each:.3} s");
    let s = finish(&mut app);
    assert!(s.steps.last().unwrap().note.as_ref().is_some_and(|n| n.contains("mesh")) && made < 10.0 && grown < 20.0 && each < 1.0, "{made} {grown} {each}");
}

#[test]
fn a_grille_outlives_a_lithophane() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    // A step that goes as a whole when the last of its pieces is deleted.
    let path = dir.path().join("a.png");
    image::ImageBuffer::from_fn(60, 45, |x, y| image::Rgb([(x * 4) as u8, (y * 5) as u8, 120])).save(&path).unwrap();
    let light = |app: &mut App, action| app.act(Command::Light { action, gesture: 0 });
    light(&mut app, LightEdit::Open { step: None });
    for (key, v) in [("fine", "0.5"), ("width", "80"), ("frame", "15"), ("shape", "flat"), ("pose", "lying"), ("stand", "none")] {
        light(&mut app, LightEdit::Style { action: ObjectEdit::Set { key: key.into(), value: v.into() } });
    }
    light(&mut app, LightEdit::Style { action: ObjectEdit::Picture { key: "picture".into(), path } });
    let s = light(&mut app, LightEdit::Close);
    let picture = s.bodies.iter().map(|b| serde_json::to_value(b).unwrap()["id"].clone()).collect::<Vec<_>>();
    let ids: Vec<_> = picture.into_iter().map(|id| serde_json::from_value(id).unwrap()).collect();
    let s = app.select(&ids);
    let (size, place) = (size(&s), position(&s));
    println!("{size:?} {place:?} {:?}", s.bodies.len());
    begin(&mut app, "voronoi");
    let s = app.click(at(0.0, 7.0 - size[1] as f32 / 2.0, size[2] as f32), false);
    app.shot("voronoi-frame");
    let p = panel(&s);
    assert!(p["ready"] == true && p["problem"].is_null(), "{p}");
    begin(&mut app, "extrude");
    join(&mut app, Join::New);
    let s = finish(&mut app);
    assert_eq!(s.bodies.len(), ids.len() + 1);
    app.select(&ids);
    let s = app.act(Command::Delete);
    assert_eq!(s.bodies.len(), 1);
    assert!(s.steps.iter().all(|x| x.problem.is_none()), "{:?}", s.steps);
}
