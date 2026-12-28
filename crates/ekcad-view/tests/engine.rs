//! Drives the engine exactly as the interface does, without a window.
use ekcad_core::design::BodyId;
use ekcad_core::geom::{Combine, Cut};
use ekcad_core::shape::Kind;
use ekcad_view::camera::Camera;
use ekcad_view::engine::{Command, Flag, Mode, Phase, State, What};
use glam::{Vec2, Vec3};
use std::path::Path;
use std::sync::mpsc::channel;
use std::time::Duration;

#[path = "common/app.rs"]
mod app;
use app::*;

#[test]
fn drag_drop_move_resize_and_undo() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.send(Command::Ghost { at: Some(at(40.0, 0.0, 0.0).into()) });
    app.shot("1-ghost");
    let cube = app.add(Kind::Box, Some(at(0.0, 0.0, 0.0)), 1);
    let s = app.settle();
    near(position(&s), [0.0; 3], 0.01);
    near(size(&s), [20.0; 3], 0.01);
    app.shot("2-box");

    // Dragging moves along the plane in whole millimetres.
    let s = app.drag(at(-3.0, -3.0, 20.0), at(27.0, -13.0, 20.0));
    near(position(&s), [30.0, -10.0, 0.0], 1.01);
    assert!(position(&s).iter().all(|v| v.fract() == 0.0), "{:?}", position(&s));
    let s = app.act(Command::Undo);
    near(position(&s), [0.0; 3], 0.01);
    let s = app.act(Command::Redo);
    near(position(&s), [30.0, -10.0, 0.0], 1.01);
    app.act(Command::SetPosition { axis: 0, value: 0.0 });
    let s = app.act(Command::SetPosition { axis: 1, value: 0.0 });
    near(position(&s), [0.0; 3], 0.001);

    // Pulling the +x handle grows that side only.
    let s = app.drag(at(10.0, 0.0, 10.0), at(25.0, 0.0, 10.0));
    near(size(&s), [35.0, 20.0, 20.0], 1.01);
    near([position(&s)[0] - size(&s)[0] / 2.0, 0.0, 0.0], [-10.0, 0.0, 0.0], 0.001);
    // Pulling the top handle changes the height and keeps it on the plane.
    let p = position(&s);
    let s = app.drag(at(p[0] as f32, 0.0, 20.0), at(p[0] as f32, 0.0, 32.0));
    near(size(&s), [35.0, 20.0, 32.0], 1.01);
    assert_eq!(position(&s)[2], 0.0);
    app.shot("3-stretched");

    let s = app.act(Command::SetRotation { axis: 2, value: 90.0 });
    near(size(&s), [20.0, 35.0, 32.0], 1.01);
    near(s.details.as_ref().unwrap().rotation, [0.0, 0.0, 90.0], 0.001);
    let s = app.act(Command::SetRotation { axis: 0, value: 90.0 });
    near(size(&s), [32.0, 35.0, 20.0], 1.01);
    let s = app.act(Command::Drop);
    assert!(position(&s)[2].abs() < 0.001);

    // Clicking empty space clears the selection; locked bodies do not move.
    let s = app.click(at(-90.0, 90.0, 0.0), false);
    assert!(s.selection.is_empty());
    app.act(Command::SetFlag { ids: vec![cube], flag: Flag::Locked, on: true });
    app.select(&[cube]);
    let before = position(&app.last);
    let s = app.act(Command::SetPosition { axis: 0, value: 50.0 });
    assert!(s.warning.unwrap().contains("Locked"));
    assert_eq!(s.details.unwrap().position, before);
    let s = app.act(Command::Delete);
    assert_eq!(s.bodies.len(), 1);
}

#[test]
fn moving_snaps_to_other_bodies() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let a = app.add(Kind::Box, Some(at(0.0, 0.0, 0.0)), 1);
    app.set(a, "width", 21.4);
    app.add(Kind::Box, Some(at(50.0, 0.0, 0.0)), 3);
    app.act(Command::Grid { step: 0.0 });
    // Nearly touching: the faces should meet exactly at x = 10.7.
    let s = app.drag(at(50.0, -5.0, 20.0), at(21.2, -4.6, 20.0));
    near(position(&s), [20.7, 0.0, 0.0], 0.002);
}

#[test]
fn a_two_colour_part_from_start_to_export() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let plate = app.add(Kind::Box, Some(at(0.0, 0.0, 0.0)), 3);
    for (f, v) in [("width", 70.0), ("depth", 30.0), ("height", 4.0), ("detail", 4.0)] {
        app.set(plate, f, v);
    }
    let hole = app.add(Kind::Cylinder, Some(at(-28.0, 0.0, 0.0)), 0);
    app.set(hole, "width", 6.0);
    app.act(Command::SetPosition { axis: 2, value: -5.0 });
    app.act(Command::SetFlag { ids: vec![hole], flag: Flag::Hole, on: true });

    // The work plane goes on top of the plate, and text lands on it.
    app.act(Command::Mode { mode: Mode::Plane });
    let s = app.click(at(10.0, 0.0, 4.0), false);
    assert!(s.custom_plane && s.mode == Mode::Select, "{:?}", s.warning);
    // Shapes on a face still land on whole millimetres.
    app.add(Kind::Box, Some(at(12.3, 3.4, 4.0)), 2);
    near(position(&app.settle()), [12.0, 3.0, 4.0], 1e-3);
    app.act(Command::Undo);
    let text = app.add(Kind::Text, Some(at(5.0, 0.0, 4.0)), 2);
    app.act(Command::SetText { id: text, text: "Hello".into(), font: "Arial Rounded Bold".into() });
    let s = app.settle();
    near([0.0, 0.0, position(&s)[2]], [0.0, 0.0, 4.0], 0.001);
    assert!(s.details.as_ref().unwrap().scale == 1.0);
    app.shot("4-parts");
    app.act(Command::ResetPlane);

    app.select(&[plate, hole, text]);
    let s = app.act(Command::Combine { kind: Combine::Group });
    assert!(s.steps.iter().all(|s| s.problem.is_none()), "{:?}", s.steps);
    assert_eq!((s.bodies.len(), s.bodies[0].children.len()), (1, 3));
    near(size(&s), [70.0, 30.0, 7.0], 0.01);
    let group = BodyId(s.selection[0].0, 0);

    // Colour one side of the group.
    app.send(Command::SetColor { color: 3 });
    app.act(Command::Undo);
    app.act(Command::Mode { mode: Mode::Face });
    app.click(at(20.0, -15.0, 2.0), false);
    let s = app.act(Command::Mode { mode: Mode::Select });
    assert!(s.bodies[0].color.is_none());
    app.shot("5-grouped");

    // Members can still be changed; the group follows.
    let s = app.set(plate, "width", 80.0);
    assert_eq!(s.warning, None);
    app.select(&[group]);
    near(size(&app.settle()), [80.0, 30.0, 7.0], 0.01);

    // A value that cannot work is reported, and the last good shape stays.
    let s = app.set(plate, "detail", 60.0);
    let bad = s.steps.iter().find(|s| s.id == plate.0).unwrap();
    assert!(bad.problem.as_ref().unwrap().contains("corner radius"));
    near(size(&s), [80.0, 30.0, 7.0], 0.01);
    app.act(Command::Undo);

    for name in ["two-colour.stl", "two-colour.3mf"] {
        let path = dir.path().join(name);
        app.send(Command::Export { path: path.clone(), open: false, selected: false });
        app.until("exported", |s| s.notice.as_deref() == Some(&format!("Saved {name} with 1 part.")));
        assert!(std::fs::metadata(path).unwrap().len() > 5_000);
    }
    app.act(Command::Export { path: "/nonexistent/x.stl".into(), open: false, selected: false });
    app.until("export fails", |s| s.warning.as_deref().is_some_and(|w| w.contains("Could not save")));
    if let Ok(shots) = std::env::var("EKCAD_SHOTS") {
        std::fs::copy(dir.path().join("two-colour.3mf"), Path::new(&shots).join("two-colour.3mf")).unwrap();
    }

    app.select(&[group]);
    let s = app.act(Command::Ungroup);
    assert_eq!((s.bodies.len(), s.selection.len()), (3, 3));
}

#[test]
fn splitting_duplicating_and_the_timeline() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let a = app.add(Kind::Box, Some(at(0.0, 0.0, 0.0)), 1);
    app.set(a, "width", 60.0);
    let cut = Cut { axis: 0, offset: 5.0, pegs: true, peg_size: 4.0, clearance: 0.15 };
    app.act(Command::PreviewCut { cut: Some(cut.clone()) });
    app.shot("6-cut");
    let s = app.act(Command::Split { cut: cut.clone() });
    assert_eq!(s.bodies.len(), 2);
    let split = s.selection[0].0;
    app.select(&[BodyId(split, 1)]);
    let s = app.act(Command::SetPosition { axis: 0, value: 50.0 });
    assert_eq!(s.details.as_ref().unwrap().cut, Some(cut.clone()));
    app.shot("7-split");
    let s = app.act(Command::SetCut { step: split, cut: Cut { offset: 500.0, ..cut } });
    assert!(s.steps[1].problem.is_some());
    assert_eq!(s.bodies.len(), 2, "the last good halves stay");
    app.act(Command::Undo);

    let s = app.act(Command::Duplicate);
    assert_eq!((s.steps.len(), s.bodies.len()), (4, 3));
    app.act(Command::Undo);
    let s = app.act(Command::Rollback { at: Some(1) });
    assert_eq!((s.bodies.len(), s.rollback), (1, Some(1)));
    assert!(!s.steps[1].active);
    app.act(Command::Rollback { at: None });
    let s = app.act(Command::Suppress { step: split, on: true });
    assert_eq!(s.bodies.len(), 1);
    let s = app.act(Command::RemoveStep { step: split });
    assert_eq!((s.steps.len(), s.bodies.len()), (1, 1));
}

#[test]
fn sculpting_is_part_of_the_design() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let a = app.add(Kind::Box, Some(at(0.0, 0.0, 0.0)), 0);
    app.set(a, "width", 60.0);
    app.set(a, "depth", 40.0);
    app.send(Command::Sculpt { triangles: 200_000 });
    // The split form closes while the sculpt is being prepared.
    app.send(Command::PreviewCut { cut: None });
    let s = app.until("sculpting", |s| s.sculpting);
    assert!((180_000..220_000).contains(&s.triangles), "{}", s.triangles);
    // Without the brush ring, pictures can be compared.
    let picture = |app: &App, name: &str| {
        app.point(Phase::Leave, Vec2::ZERO, false);
        app.shot(name)
    };
    // While the Mac is busy, a frame of a heavy mesh can differ in a few single pixels. The
    // next one is right again, but a wrong shape would stay wrong in all of them.
    let still = |app: &App, name: &str| {
        let mut last = picture(app, name);
        for _ in 0..10 {
            let next = picture(app, name);
            if next == last {
                break;
            }
            last = next;
        }
        last
    };
    let same = |app: &App, name: &str, wanted: &[u8]| (0..10).any(|_| picture(app, name) == wanted);
    let clean = still(&app, "8-clean");
    let brush = |tool: &str| Command::Brush { tool: tool.into(), radius: 5.0, strength: 0.8, color: 1 };
    app.send(brush("draw"));
    app.drag(at(-20.0, 0.0, 20.0), at(-5.0, 5.0, 20.0));
    app.send(brush("paint"));
    app.drag(at(10.0, 0.0, 20.0), at(20.0, 5.0, 20.0));
    let sculpted = still(&app, "9-sculpted");
    assert!(sculpted != clean);
    app.act(Command::Undo);
    app.act(Command::Undo);
    assert!(same(&app, "10-undone", &clean));
    assert!(!same(&app, "10-undone", &sculpted), "another shape is never taken for the same");
    app.act(Command::Redo);
    app.act(Command::Redo);
    assert!(same(&app, "10-redone", &sculpted));

    let s = app.act(Command::LeaveSculpt);
    assert!(!s.sculpting && s.steps.len() == 2);
    assert!(!s.bodies[0].solid && s.bodies[0].children[0].solid);
    near(size(&s), [60.0, 40.0, 21.5], 1.2);
    // The box underneath can still change, and the sculpting follows.
    let s = app.set(a, "height", 30.0);
    assert!(s.steps[1].problem.is_none());
    near(size(&s), [60.0, 40.0, 31.5], 1.2);
    app.act(Command::Select { ids: vec![], extend: false });
    picture(&app, "11-taller");
    app.act(Command::Undo);
    let s = app.act(Command::Undo);
    assert!(!s.sculpting);
    app.act(Command::Redo);

    // Remeshing keeps the session open.
    app.select(&[BodyId(s.steps[1].id, 0)]);
    app.send(Command::Sculpt { triangles: 200_000 });
    app.until("sculpting again", |s| s.sculpting);
    app.send(Command::Remesh { triangles: 50_000 });
    app.until("remeshed", |s| s.sculpting && s.busy.is_none() && s.triangles < 60_000);
    app.act(Command::SpeedTest);
    app.until("speed test", |s| s.notice.as_deref().is_some_and(|n| n.contains("frames per second")));
}

/// Two sculpts of the same body must never be mistaken for each other.
#[test]
fn sculpting_again_after_undo_shows_the_new_sculpt() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let a = app.add(Kind::Box, Some(at(0.0, 0.0, 0.0)), 0);
    app.set(a, "width", 60.0);
    app.set(a, "depth", 40.0);
    let session = |app: &mut App, inward: bool| {
        app.send(Command::Sculpt { triangles: 100_000 });
        app.until("sculpting", |s| s.sculpting && s.busy.is_none());
        app.send(Command::Brush { tool: "draw".into(), radius: 6.0, strength: 1.0, color: 1 });
        // Up on top, or out at the side.
        if inward {
            app.drag(at(15.0, -20.0, 10.0), at(20.0, -20.0, 12.0));
        } else {
            app.drag(at(-20.0, 0.0, 20.0), at(-5.0, 5.0, 20.0));
        }
        app.act(Command::LeaveSculpt)
    };
    let s = session(&mut app, false);
    let up = size(&s);
    assert!(up[2] > 20.8, "{up:?}");
    let s = app.act(Command::Undo);
    assert!(size(&s)[2] < 20.1);
    app.select(&[BodyId(s.steps[1].id, 0)]);
    let s = session(&mut app, true);
    let side = size(&s);
    assert!(side[2] < 20.4 && side[1] > 40.4, "first {up:?}, then {side:?}");
}

#[test]
fn files_recovery_and_the_part_library() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("My design.ekcad");
    let mut app = App::new(dir.path());
    let a = app.add(Kind::Box, Some(at(0.0, 0.0, 0.0)), 1);
    app.act(Command::Rename { id: a, name: " Base ".into() });
    app.send(Command::Save { path: file.clone() });
    let s = app.until("saved", |s| s.path.is_some() && s.busy.is_none());
    assert!(!s.unsaved && s.path.as_deref() == Some(&*file));

    // Unsaved work, sculpting included, survives quitting.
    app.act(Command::Rename { id: a, name: "Changed".into() });
    app.send(Command::Sculpt { triangles: 50_000 });
    app.until("sculpting", |s| s.sculpting);
    app.drag(at(-5.0, 0.0, 20.0), at(5.0, 5.0, 20.0));
    let (reply, done) = channel();
    app.send(Command::Quit { reply });
    done.recv_timeout(Duration::from_secs(20)).unwrap();
    drop(app);
    let mut app = App::new(dir.path());
    let s = app.until("recovered", |s| s.bodies.len() == 1 && s.busy.is_none());
    assert_eq!(s.bodies[0].children[0].name, "Changed");
    assert!(s.unsaved && s.path.as_deref() == Some(&*file));
    app.select(&[BodyId(s.steps[1].id, 0)]);
    assert!(size(&app.last)[2] > 20.5, "the sculpting is back");

    app.act(Command::Open { path: file.clone() });
    let s = app.until("opened", |s| !s.unsaved && s.busy.is_none() && s.steps.len() == 1);
    assert_eq!(s.bodies[0].name, "Base");
    assert!(!dir.path().join("Recovery.ekcad").exists());
    let s = app.act(Command::Open { path: "/nonexistent.ekcad".into() });
    assert!(s.warning.is_some() && s.bodies.len() == 1);

    // Save a part, then use it in a new design.
    app.select(&[a]);
    app.act(Command::SetPosition { axis: 0, value: 70.0 });
    app.send(Command::SavePart { name: "Brick".into() });
    app.until("part saved", |s| s.library == ["Brick"] && s.busy.is_none());
    let s = app.act(Command::SavePart { name: "Brick".into() });
    assert!(s.warning.unwrap().contains("already"));
    let s = app.act(Command::SavePart { name: "../x".into() });
    assert!(s.warning.unwrap().contains("another name"));
    app.act(Command::New);
    app.send(Command::Add { what: What::Part("Brick".into()), at: Some(at(20.0, 10.0, 0.0).into()), color: 0 });
    let s = app.until("part added", |s| s.details.is_some() && s.busy.is_none());
    near(position(&s), [20.0, 10.0, 0.0], 0.01);
}

#[test]
fn an_empty_design_exports_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.send(Command::Export { path: dir.path().join("x.stl"), open: false, selected: false });
    app.until("explains", |s| s.warning.as_deref().is_some_and(|w| w.contains("nothing to export")));
    app.shot("0-empty");
}

#[test]
fn commands_match_what_the_interface_sends() {
    // Kept in step with ui/src/engine.ts.
    let cut = r#"{"axis":2,"offset":1,"pegs":true,"pegSize":4,"clearance":0.15}"#;
    for c in [
        r#"{"type":"pointer","phase":"down","x":1,"y":2,"button":0,"shift":false,"alt":false,"pressure":0.5}"#,
        r#"{"type":"area","window":[1,2],"origin":[0,0],"size":[1,2],"scale":2}"#,
        r#"{"type":"zoom","by":2}"#,
        r#"{"type":"open","path":"/a"}"#,
        r#"{"type":"save","path":"/a"}"#,
        r#"{"type":"export","path":"/a","open":true,"selected":false}"#,
        r#"{"type":"mode","mode":"face"}"#,
        r#"{"type":"grid","step":0.5}"#,
        r#"{"type":"ruler","action":{"do":"switch","on":true}}"#,
        r#"{"type":"ruler","action":{"do":"type","key":"x","text":"1/8 * 1in","done":true}}"#,
        r#"{"type":"ruler","action":{"do":"done"}}"#,
        r#"{"type":"ruler","action":{"do":"cancel"}}"#,
        r#"{"type":"ghost","at":null}"#,
        r#"{"type":"add","what":{"shape":"box"},"at":[1,2],"color":1}"#,
        r#"{"type":"add","what":{"part":"Brick"},"at":null,"color":1}"#,
        r#"{"type":"select","ids":[[3,0]],"extend":true}"#,
        r#"{"type":"combine","kind":"subtract"}"#,
        r#"{"type":"savePart","name":"x"}"#,
        r#"{"type":"setShape","id":[1,0],"field":"width","value":3}"#,
        r#"{"type":"add","what":{"pair":"worm"},"at":null,"color":1}"#,
        r#"{"type":"setPair","step":1,"gesture":3,"pair":{"kind":"bevel","module":2,"teeth":[24,16],"pressure":20,"backlash":0.2,"angle":90,"face":8,"back":3,"diameter":16,"length":36,"thickness":8,"left":false,"bores":[{"shape":"d","size":5},null],"fit":0.1,"turn":12,"flat":true}}"#,
        r#"{"type":"add","what":{"object":"storageBox"},"at":null,"color":1}"#,
        r#"{"type":"object","step":1,"gesture":3,"action":{"do":"set","key":"width","value":"wall * 2"}}"#,
        r#"{"type":"object","step":1,"gesture":0,"action":{"do":"set","key":"lid","value":true}}"#,
        r#"{"type":"object","step":1,"gesture":0,"action":{"do":"set","key":"ink","value":4}}"#,
        r#"{"type":"object","step":1,"gesture":0,"action":{"do":"picture","key":"picture","path":"/a"}}"#,
        r#"{"type":"object","step":1,"gesture":0,"action":{"do":"preset","name":"a","own":true}}"#,
        r#"{"type":"object","step":1,"gesture":0,"action":{"do":"savePreset","name":"a"}}"#,
        r#"{"type":"object","step":1,"gesture":0,"action":{"do":"removePreset","name":"a"}}"#,
        r##"{"type":"scad","gesture":0,"action":{"do":"open","step":null}}"##,
        r##"{"type":"scad","gesture":0,"action":{"do":"close"}}"##,
        r##"{"type":"scad","gesture":0,"action":{"do":"choose","path":"/a","new":true}}"##,
        r##"{"type":"scad","gesture":0,"action":{"do":"main","file":"a.scad"}}"##,
        r##"{"type":"scad","gesture":0,"action":{"do":"starter"}}"##,
        r##"{"type":"scad","gesture":0,"action":{"do":"set","key":"a","value":1.5}}"##,
        r##"{"type":"scad","gesture":0,"action":{"do":"set","key":"a","value":true}}"##,
        r##"{"type":"scad","gesture":0,"action":{"do":"set","key":"a","value":"x"}}"##,
        r##"{"type":"scad","gesture":0,"action":{"do":"set","key":"a","value":[1,2]}}"##,
        r##"{"type":"scad","gesture":0,"action":{"do":"reset","key":null}}"##,
        r##"{"type":"scad","gesture":0,"action":{"do":"reset","key":"a"}}"##,
        r##"{"type":"scad","gesture":0,"action":{"do":"write"}}"##,
        r##"{"type":"scad","gesture":0,"action":{"do":"save","files":[{"file":"a","text":"b","base":"ff"}],"ticket":1766000000000}}"##,
        r##"{"type":"scad","gesture":0,"action":{"do":"run"}}"##,
        r##"{"type":"scad","gesture":0,"action":{"do":"allow"}}"##,
        r##"{"type":"scad","gesture":0,"action":{"do":"link"}}"##,
        r##"{"type":"scad","gesture":0,"action":{"do":"extract","path":"/a"}}"##,
        r##"{"type":"scad","gesture":0,"action":{"do":"find"}}"##,
        r##"{"type":"scad","gesture":0,"action":{"do":"get"}}"##,
        r##"{"type":"light","gesture":0,"action":{"do":"open","step":null}}"##,
        r##"{"type":"light","gesture":0,"action":{"do":"close"}}"##,
        r##"{"type":"light","gesture":0,"action":{"do":"style","action":{"do":"picture","key":"picture","path":"/a"}}}"##,
        r##"{"type":"light","gesture":0,"action":{"do":"crop","left":1,"right":2.5,"top":0,"bottom":0}}"##,
        r##"{"type":"light","gesture":0,"action":{"do":"glow","on":true}}"##,
        r##"{"type":"light","gesture":0,"action":{"do":"card","spool":3}}"##,
        r##"{"type":"light","gesture":0,"action":{"do":"measured","spool":3,"half":0.05}}"##,
        r##"{"type":"light","gesture":0,"action":{"do":"measured","spool":3,"half":null}}"##,
        r##"{"type":"filaments","filaments":[{"name":"a","color":[1,2,3],"loaded":true,"light":0.7}]}"##,
        r##"{"type":"head","gesture":0,"action":{"do":"open","step":null}}"##,
        r##"{"type":"head","gesture":0,"action":{"do":"close"}}"##,
        r##"{"type":"head","gesture":0,"action":{"do":"style","action":{"do":"set","key":"cheeks","value":"104"}}}"##,
        r##"{"type":"head","gesture":0,"action":{"do":"pick","group":"Eyes","name":"Large"}}"##,
        r##"{"type":"head","gesture":0,"action":{"do":"rename","name":"a"}}"##,
        r##"{"type":"head","gesture":0,"action":{"do":"restore"}}"##,
        r##"{"type":"head","gesture":0,"action":{"do":"look","yaw":-1.57}}"##,
        r##"{"type":"case","gesture":0,"action":{"do":"open","step":1}}"##,
        r##"{"type":"case","gesture":0,"action":{"do":"close"}}"##,
        r##"{"type":"case","gesture":0,"action":{"do":"import","path":"/a","new":true}}"##,
        r##"{"type":"case","gesture":0,"action":{"do":"around","step":1}}"##,
        r##"{"type":"case","gesture":0,"action":{"do":"style","action":{"do":"set","key":"tilt","value":"7"}}}"##,
        r##"{"type":"case","gesture":0,"action":{"do":"confirm"}}"##,
        r##"{"type":"case","gesture":0,"action":{"do":"switches","list":[0,1],"on":false,"kind":null,"hotswap":null}}"##,
        r##"{"type":"case","gesture":0,"action":{"do":"switches","list":[0],"on":null,"kind":"choc","hotswap":true}}"##,
        r##"{"type":"case","gesture":0,"action":{"do":"thickness","value":1.2}}"##,
        r##"{"type":"case","gesture":0,"action":{"do":"addOpening","face":"side","at":[1,2]}}"##,
        r##"{"type":"case","gesture":0,"action":{"do":"addPost","at":[1,2],"hole":0}}"##,
        r##"{"type":"case","gesture":0,"action":{"do":"setOpening","id":1,"change":{"up":2,"size":[3,4],"controller":false}}}"##,
        r##"{"type":"case","gesture":0,"action":{"do":"setPost","id":1,"at":[1,2],"hole":3}}"##,
        r##"{"type":"case","gesture":0,"action":{"do":"move","thing":{"opening":1},"to":[1,2]}}"##,
        r##"{"type":"case","gesture":0,"action":{"do":"move","thing":{"post":1},"to":[1,2]}}"##,
        r##"{"type":"case","gesture":0,"action":{"do":"remove","thing":{"post":1}}}"##,
        r##"{"type":"case","gesture":0,"action":{"do":"resetOpenings"}}"##,
        r##"{"type":"case","gesture":0,"action":{"do":"resetPosts"}}"##,
        r##"{"type":"case","gesture":0,"action":{"do":"outline","sketch":null}}"##,
        r##"{"type":"case","gesture":0,"action":{"do":"drawOutline"}}"##,
        r##"{"type":"case","gesture":0,"action":{"do":"caps","step":2}}"##,
        r##"{"type":"case","gesture":0,"action":{"do":"makeCaps"}}"##,
        r##"{"type":"case","gesture":0,"action":{"do":"placeCaps","flat":true}}"##,
        r##"{"type":"case","gesture":0,"action":{"do":"showCaps","on":false}}"##,
        r##"{"type":"case","gesture":0,"action":{"do":"restore"}}"##,
        r##"{"type":"keys","gesture":0,"action":{"do":"open","step":null}}"##,
        r##"{"type":"keys","gesture":0,"action":{"do":"close"}}"##,
        r##"{"type":"keys","gesture":0,"action":{"do":"ready","plan":{"size":"full","iso":true,"language":"uk","stepped":false}}}"##,
        r##"{"type":"keys","gesture":0,"action":{"do":"import","path":"/a"}}"##,
        r##"{"type":"keys","gesture":0,"action":{"do":"add","size":[1.5,1],"outline":"plain"}}"##,
        r##"{"type":"keys","gesture":0,"action":{"do":"add","size":[1.25,2],"outline":"isoEnter"}}"##,
        r##"{"type":"keys","gesture":0,"action":{"do":"set","keys":[1,2],"change":{"row":"home","main":"A","color":null,"homing":"bar","dish":"arched","size":[1,2],"artFront":true,"art":null}}}"##,
        r##"{"type":"keys","gesture":0,"action":{"do":"art","keys":[1],"path":"/a"}}"##,
        r##"{"type":"keys","gesture":0,"action":{"do":"move","keys":[1],"by":[0.25,-1]}}"##,
        r##"{"type":"keys","gesture":0,"action":{"do":"duplicate","keys":[1]}}"##,
        r##"{"type":"keys","gesture":0,"action":{"do":"remove","keys":[1]}}"##,
        r##"{"type":"keys","gesture":0,"action":{"do":"pick","keys":[1],"extend":true}}"##,
        r##"{"type":"keys","gesture":0,"action":{"do":"style","action":{"do":"set","key":"profile","value":"sa"}}}"##,
        r#"{"type":"setText","id":[1,0],"text":"a","font":"Impact"}"#,
        r#"{"type":"setPosition","axis":0,"value":3}"#,
        r#"{"type":"setRotation","axis":0,"value":3}"#,
        r#"{"type":"setScale","value":2}"#,
        r#"{"type":"setColor","color":2}"#,
        r#"{"type":"setFlag","ids":[[1,0]],"flag":"hole","on":true}"#,
        r#"{"type":"rename","id":[1,0],"name":"a"}"#,
        r#"{"type":"setCombine","step":1,"kind":"intersect"}"#,
        r#"{"type":"previewCut","cut":null}"#,
        &format!(r#"{{"type":"split","cut":{cut}}}"#),
        &format!(r#"{{"type":"setCut","step":2,"cut":{cut}}}"#),
        r#"{"type":"removeStep","step":1}"#,
        r#"{"type":"moveStep","step":1,"to":0}"#,
        r#"{"type":"suppress","step":1,"on":true}"#,
        r#"{"type":"rollback","at":null}"#,
        r#"{"type":"sculpt","triangles":5}"#,
        r#"{"type":"remesh","triangles":5}"#,
        r#"{"type":"brush","tool":"draw","radius":1,"strength":1,"color":0}"#,
        r#"{"type":"mode","mode":"sketch"}"#,
        r#"{"type":"startSketch","on":"bed"}"#,
        r#"{"type":"ai","action":{"do":"switch","on":true}}"#,
        r#"{"type":"ai","action":{"do":"answer","id":1,"yes":false}}"#,
        r#"{"type":"ai","action":{"do":"undo","request":1}}"#,
        r#"{"type":"editStep","step":1}"#,
        r#"{"type":"setSketch","step":1,"name":null,"hidden":true}"#,
        r#"{"type":"setSketch","step":1,"name":"a","hidden":null}"#,
        r#"{"type":"setParameter","old":null,"name":"a","formula":"1"}"#,
        r#"{"type":"removeParameter","name":"a"}"#,
        r#"{"type":"draw","action":{"do":"settings","settings":{"radius":"3","distance":"2","sides":6,"text":"a","font":"Arial","size":10}}}"#,
        r#"{"type":"draw","action":{"do":"value","text":"3"}}"#,
        r#"{"type":"draw","action":{"do":"constrain","key":"equal"}}"#,
        r#"{"type":"draw","action":{"do":"pick","id":3}}"#,
        r#"{"type":"draw","action":{"do":"editSize","id":null}}"#,
        r#"{"type":"draw","action":{"do":"setSize","id":3,"formula":"a"}}"#,
        r#"{"type":"draw","action":{"do":"moveLabel","id":3,"by":[1,2]}}"#,
        r#"{"type":"make","action":{"do":"begin","kind":"loft","color":1}}"#,
        r#"{"type":"make","action":{"do":"set","field":"angle","value":"3"}}"#,
        r#"{"type":"make","action":{"do":"toggle","field":"flip","on":true}}"#,
        r#"{"type":"make","action":{"do":"join","join":"intersect"}}"#,
        r#"{"type":"make","action":{"do":"target","id":[1,0]}}"#,
        r#"{"type":"make","action":{"do":"choose","field":"on","value":"bed"}}"#,
        r#"{"type":"draw","action":{"do":"symmetry","x":true,"y":false,"turns":3}}"#,
        r#"{"type":"setSize","axis":1,"value":3,"even":false}"#,
        r#"{"type":"usePlane","step":1}"#,
        r#"{"type":"startSketch","on":"plane:3"}"#,
        r#"{"type":"sculptSymmetry","mirror":[true,false,false],"turns":2,"axis":2,"center":"plane:3"}"#,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"open","step":null}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"close"}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"grab"}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"release"}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"addPlane"}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"arrange"}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"insert","template":{"kind":"gearedLeg"}}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"insert","template":{"kind":"planetary","sun":12,"planet":18,"count":3}}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"addTrain","stages":[[10,30],[12,40]]}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"addBar","ends":[{"joint":1},{"at":[1,2]}]}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"addBar","ends":[{"on":[3,[1,2.5]]},{"at":[1,2]}]}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"addGear","at":{"at":[1,2]},"teeth":20,"kind":"wheel","snap":3}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"addRack","gear":1,"teeth":16}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"addJoint","at":{"at":[1,2]},"fixed":true}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"place","joints":[[1,[2,3]]],"snap":3}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"pull","hold":{"joint":1},"to":[1,2]}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"pull","hold":{"link":[1,[0,1]]},"to":[1,2]}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"setJoint","joint":{"id":1,"name":"A","at":[1,2],"fixed":false,"trace":true,"rail":{"ground":30}}}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"setJoint","joint":{"id":1,"name":"A","at":[1,2],"fixed":false,"trace":true,"rail":{"between":[2,3]}}}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"setLink","link":{"id":1,"name":"Bar","joints":[1,2],"plane":1,"color":2,"locked":false}}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"setGear","gear":{"id":1,"name":"Gear","link":2,"kind":"ring","teeth":20,"plane":1,"color":0,"angle":0.1}}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"setLength","link":1,"length":30}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"mesh","a":1,"b":2,"on":true}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"fasten","a":1,"b":2}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"weld","from":1,"to":2}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"remove","parts":[{"pin":1},{"gear":2},{"link":3}]}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"addDrive","on":{"turn":1}}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"addDrive","on":{"slide":1}}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"setDrive","drive":{"id":1,"name":"Motor 1","on":{"turn":1},"rpm":10,"swing":0,"phase":0}}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"removeDrive","drive":1}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"setPlane","plane":{"id":1,"name":"P","thickness":4,"gap":0.4}}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"movePlane","plane":1,"to":0}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"removePlane","plane":1}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"assign","parts":[{"link":1}],"plane":1}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"settings","settings":{"module":2,"bar":8,"pin":4,"base":3,"clearance":0.3}}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"settings","settings":{"module":2,"bar":8,"pin":4,"base":3,"clearance":0.3,"tooth":"herringbone","helix":25,"pressure":20,"backlash":0.2,"barStyle":"open","wheel":"spokes","joint":"inPlace","play":0.3,"fit":0.05,"edge":"round","edgeSize":0.5,"texture":"grid","color":null}}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"own","parts":[{"gear":1}],"field":"barStyle","value":"narrow"}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"own","parts":[{"pin":1}],"field":"play","value":null}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"own","parts":[{"link":1}],"field":null}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"bore","link":1,"bore":{"shape":"d","size":5}}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"bore","link":1,"bore":null}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"flat","on":true}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"scale","by":2}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"pick","parts":[{"pin":1}],"plane":null,"extend":true}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"showPlanes","on":true}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"play","on":true}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"speed","speed":0.5}}"##,
        r##"{"type":"mechanism","gesture":0,"action":{"do":"seek","time":1.5}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"open","step":null}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"addText"}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"addShape","kind":"heart"}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"addSketch","step":3}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"import","path":"/a.svg"}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"trace","art":1,"colors":4,"backdrop":true}}"##,
        r##"{"type":"sign","gesture":5,"action":{"do":"setArt","art":1,"at":[1,2]}}"##,
        r##"{"type":"sign","gesture":5,"action":{"do":"setText","art":1,"text":{"text":"A","font":"Impact","size":12,"spacing":0,"leading":1.5,"align":1,"bend":0,"along":null}}}"##,
        r##"{"type":"sign","gesture":5,"action":{"do":"setShape","art":1,"shape":{"kind":"star","width":1,"height":2,"corner":0,"sides":5}}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"moveArt","art":1,"to":0}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"copyArt","art":1}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"removeArt","art":1}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"pick","spots":[[1,0,0]],"extend":true}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"pickAll"}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"pickArt","art":1}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"pickColor","color":1}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"height","height":{"mm":1.5}}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"height","height":{"level":2}}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"height","height":"through"}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"height","height":null}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"color","color":2}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"edge","edge":{"chamfer":0.4}}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"edge","edge":"square"}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"colorHeight","color":1,"height":{"mm":2}}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"plate","plate":{"kind":"outline","fit":true,"margin":5,"width":80,"height":40,"corner":4,"thickness":2,"color":6,"edge":"square","border":0,"borderHeight":1,"borderColor":7,"borderEdge":{"round":0.5}}}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"settings","layer":0.2,"snap":true,"line":0.4,"bands":false,"inlay":{"clearance":0.1,"depth":1}}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"addLevel","height":2}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"setLevel","level":{"id":1,"name":"a","height":2}}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"removeLevel","id":1}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"addMount","kind":"keyhole"}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"setMount","mount":{"id":1,"kind":"ring","at":[0,0],"size":4,"more":2}}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"removeMount","id":1}}"##,
        r##"{"type":"sign","gesture":0,"action":{"do":"close"}}"##,
        r##"{"type":"draw","action":{"do":"import","path":"/a.svg"}}"##,
        r#"{"type":"draw","action":{"do":"picture","path":"/a.png"}}"#,
        r#"{"type":"draw","action":{"do":"setPicture","width":40}}"#,
        r#"{"type":"draw","action":{"do":"setPicture","by":[1,2]}}"#,
        r#"{"type":"draw","action":{"do":"calibrate","length":12.5}}"#,
        r#"{"type":"draw","action":{"do":"removePicture"}}"#,
        r#"{"type":"brushShape","falloff":"smooth","detail":true}"#,
        r#"{"type":"brushShape","falloff":"flat","detail":false}"#,
        r#"{"type":"mask","edit":"otherColors"}"#,
        r#"{"type":"reduce","triangles":5000}"#,
        r#"{"type":"pauseSculpt","step":1,"on":true}"#,
        r#"{"type":"bringBack","step":1}"#,
        r#"{"type":"byColor","depth":1.5}"#,
        r#"{"type":"separate"}"#,
        r#"{"type":"setDepth","step":1,"depth":2}"#,
        r#"{"type":"filaments","filaments":[{"name":"Red","color":[255,0,0],"loaded":true}]}"#,
        r#"{"type":"align","axis":0,"to":2}"#,
        r#"{"type":"distribute","axis":1}"#,
        r#"{"type":"section","section":{"axis":1,"at":null,"flip":false}}"#,
        r#"{"type":"section","section":null}"#,
        r#"{"type":"bring","path":"/a.stl"}"#,
        r#"{"type":"setImport","step":1,"scale":25.4}"#,
        r#"{"type":"output","output":{"quality":"fine","triangles":null,"bed":[256,256,256],"thin":0.8}}"#,
        r#"{"type":"checkPrint","selected":true}"#,
        r#"{"type":"mode","mode":"measure"}"#,
        r#"{"type":"make","action":{"do":"begin","kind":"path","color":1}}"#,
    ] {
        serde_json::from_str::<Command>(c).unwrap_or_else(|e| panic!("{c}: {e}"));
    }
    let tools = "select line rectangle rectangleAround circle arc polygon slot spline text point dimension trim extend round offset freehand control addPoint mirror ring rows paste";
    let words = ["enter", "escape", "delete", "construction", "look", "copy", "cut", "paste", "symmetryLine", "symmetryCenter", "symmetrize"].map(|w| format!(r#"{{"type":"draw","action":{{"do":"{w}"}}}}"#));
    let ends = ["finish", "cancel"].map(|w| format!(r#"{{"type":"make","action":{{"do":"{w}"}}}}"#));
    let tools = tools.split(' ').map(|t| format!(r#"{{"type":"draw","action":{{"do":"tool","tool":"{t}"}}}}"#));
    for c in tools.chain(words).chain(ends) {
        serde_json::from_str::<Command>(&c).unwrap_or_else(|e| panic!("{c}: {e}"));
    }
    for t in [
        "undo", "redo", "resetView", "fit", "new", "resetPlane", "selectAll", "delete", "duplicate", "ungroup", "drop",
        "leaveSculpt", "speedTest", "dismissWarning", "copy", "cut", "paste", "clearMeasure", "stop",
    ] {
        serde_json::from_str::<Command>(&format!(r#"{{"type":"{t}"}}"#)).unwrap_or_else(|e| panic!("{t}: {e}"));
    }
}

// ---- Sketches and features ----

/// The state as the interface sees it.
fn json(s: &State) -> serde_json::Value {
    serde_json::to_value(s).unwrap()
}
fn draw(action: serde_json::Value) -> Command {
    serde_json::from_value(serde_json::json!({ "type": "draw", "action": action })).unwrap()
}
fn make(action: serde_json::Value) -> Command {
    serde_json::from_value(serde_json::json!({ "type": "make", "action": action })).unwrap()
}
macro_rules! draw {
    ($($t:tt)*) => { draw(serde_json::json!({ $($t)* })) };
}
macro_rules! make {
    ($($t:tt)*) => { make(serde_json::json!({ $($t)* })) };
}
/// Where a place on the bed appears while looking at an empty sketch on it.
fn on_bed(x: f32, y: f32) -> Vec2 {
    let camera = Camera { target: Vec3::ZERO, distance: 132.0, yaw: -std::f32::consts::FRAC_PI_2, pitch: std::f32::consts::FRAC_PI_2, ..Default::default() };
    camera.project(Vec3::new(x, y, 0.0), SIZE).unwrap()
}
fn no_problems(s: &State) {
    assert_eq!(s.warning, None);
    assert!(s.steps.iter().all(|s| s.problem.is_none()), "{:#?}", s.steps);
}

#[test]
fn a_bracket_drawn_with_the_pointer_and_changed_later() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.act(Command::SetParameter { old: None, name: "wall".into(), formula: "4".into() });
    app.act(Command::StartSketch { on: "bed".into() });
    app.act(draw!("do": "tool", "tool": "rectangle"));
    app.click(on_bed(0.3, 0.2), false);
    app.point(Phase::Hover, on_bed(20.0, 10.0), false);
    let s = json(&app.settle());
    assert_eq!(s["sketch"]["value"], "Width, height");
    app.shot("s1-rectangle");
    let s = app.act(draw!("do": "value", "text": "30, wall * 5"));
    no_problems(&s);
    assert_eq!(json(&s)["sketch"]["left"], 0, "it starts at the origin and has both sizes");
    // Two holes, placed freely, then with sizes.
    app.act(draw!("do": "tool", "tool": "circle"));
    for x in [6.0, 24.0] {
        app.click(on_bed(x, 6.0), false);
        app.click(on_bed(x + 2.0, 6.0), false);
    }
    let s = app.settle();
    assert_eq!(json(&s)["sketch"]["left"], 6);
    app.act(draw!("do": "tool", "tool": "select"));
    app.click(on_bed(8.0, 6.0), false);
    let s = json(&app.click(on_bed(26.0, 6.0), false));
    assert_eq!(s["sketch"]["picked"], 2);
    assert!(s["sketch"]["options"].as_array().unwrap().contains(&"equal".into()));
    app.shot("s2-circles");
    let s = json(&app.act(draw!("do": "constrain", "key": "equal")));
    assert_eq!(s["sketch"]["left"], 5);
    app.act(draw!("do": "tool", "tool": "dimension"));
    app.click(on_bed(8.0, 6.0), false);
    let s = json(&app.click(on_bed(10.0, 14.0), false));
    let id = s["sketch"]["editing"][0].as_u64().unwrap();
    assert_eq!(s["sketch"]["editing"][1], "4");
    let s = app.act(draw!("do": "setSize", "id": id, "formula": "wall + 1"));
    assert_eq!(json(&s)["sketch"]["left"], 4);
    // Wrong input explains itself and changes nothing.
    let s = app.act(draw!("do": "setSize", "id": id, "formula": "wal"));
    assert!(s.warning.is_some());
    app.act(draw!("do": "tool", "tool": "select"));
    // Dragging a free point moves it. Undo inside the sketch takes it back.
    let s = app.drag(on_bed(24.0, 6.0), on_bed(24.0, 14.0));
    assert!(s.can_undo && s.can_redo == false);
    app.shot("s3-dragged");
    app.act(Command::Undo);
    app.shot("s4-undone");
    let s = app.act(make!("do": "begin", "kind": "extrude", "color": 3));
    assert_eq!(s.warning, None);
    let v = json(&s);
    assert!(v["sketch"].is_null());
    assert_eq!(v["feature"]["ready"], false, "three areas, so there is a choice");
    let s = app.click(at(15.0, 10.0, 0.0), false);
    assert_eq!(json(&s)["feature"]["picked"], "1 area");
    app.act(make!("do": "set", "field": "distance", "value": "wall"));
    app.shot("s5-extrude");
    let s = app.act(make!("do": "finish"));
    no_problems(&s);
    near(size(&s), [30.0, 20.0, 4.0], 0.001);
    assert_eq!(s.steps.len(), 2);
    let plate = s.selection[0];

    // A sketch on top of the plate. Pulling the arrow adds, pushing it cuts.
    app.act(Command::Mode { mode: Mode::Sketch });
    app.click(at(15.0, 16.0, 4.0), false);
    let s = app.settle();
    assert_eq!(json(&s)["sketch"]["name"], "Sketch 2");
    app.shot("s6-on-face");
    app.act(draw!("do": "tool", "tool": "rectangle"));
    // The corners of the plate are there to snap to.
    let camera = Camera { target: Vec3::new(15.0, 10.0, 4.0), distance: 132.0, yaw: -std::f32::consts::FRAC_PI_2, pitch: std::f32::consts::FRAC_PI_2, ..Default::default() };
    let top = |x: f32, y: f32| camera.project(Vec3::new(x, y, 4.0), SIZE).unwrap();
    app.click(top(0.2, 19.8), false);
    app.click(top(30.0, 16.0), false);
    let s = app.act(make!("do": "begin", "kind": "extrude", "color": 3));
    let v = json(&s);
    assert_eq!(v["feature"]["join"], "add");
    assert_eq!(v["feature"]["target"], serde_json::json!(plate));
    near(app.select_box(), [30.0, 20.0, 14.0], 0.001);
    // From 10 to 20 along the arrow.
    app.shot("s7-arrow");
    let tip = |h: f32| at(15.0, 18.0, 4.0 + h) ;
    let mm = Camera::default().mm_per_point(Vec3::new(15.0, 18.0, 4.0), SIZE);
    app.drag(tip(10.0 + 20.0 * mm), tip(20.0 + 20.0 * mm));
    near(app.select_box(), [30.0, 20.0, 24.0], 1.01);
    let s = app.act(make!("do": "finish"));
    no_problems(&s);
    assert_eq!(s.bodies.len(), 1);
    assert_eq!(s.bodies[0].name, "Extrusion");
    assert!(s.bodies[0].children.is_empty());
    assert!(json(&s)["sketches"].as_array().unwrap().iter().all(|k| k["hidden"] == true));

    // Round an upright edge by clicking on it.
    app.act(make!("do": "begin", "kind": "fillet", "color": 3));
    let s = app.click(at(30.0, 0.0, 2.0), false);
    assert_eq!(json(&s)["feature"]["picked"], "1 edge");
    let s = app.act(make!("do": "set", "field": "size", "value": "wall"));
    no_problems(&s);
    app.shot("s8-fillet");
    let s = app.act(make!("do": "finish"));
    no_problems(&s);
    assert_eq!(s.steps.len(), 5);
    let last = s.selection[0];

    // Change the first number, and everything follows, as one undo step.
    let s = app.act(Command::SetParameter { old: Some("wall".into()), name: "wall".into(), formula: "6".into() });
    no_problems(&s);
    app.shot("s9-thicker");
    near([size(&s)[0], size(&s)[1], 0.0], [30.0, 30.0, 0.0], 0.001);
    let s = app.act(Command::Undo);
    near([size(&s)[0], size(&s)[1], 0.0], [30.0, 20.0, 0.0], 0.001);

    // Open the first sketch again: later steps step aside, and come back.
    let first = s.steps[0].id;
    let s = app.act(Command::EditStep { step: first });
    assert_eq!(s.bodies.len(), 0);
    assert_eq!(s.steps.iter().filter(|s| s.active).count(), 1);
    let labels = json(&s)["sketch"]["labels"].clone();
    let width = labels.as_array().unwrap().iter().find(|l| l["text"] == "30").unwrap()["id"].clone();
    app.act(draw!("do": "setSize", "id": width, "formula": "45"));
    let s = app.act(make!("do": "finish"));
    no_problems(&s);
    assert_eq!(s.bodies.len(), 1);
    app.select(&[BodyId(last.0, last.1)]);
    let s = app.settle();
    near([size(&s)[0], size(&s)[1], 0.0], [45.0, 20.0, 0.0], 0.001);
    app.shot("s10-wider");
    let s = app.act(Command::Undo);
    near([size(&s)[0], size(&s)[1], 0.0], [30.0, 20.0, 0.0], 0.001);

    // An edge of the body can be picked, which copies it into the sketch.
    let undos = s.can_undo;
    app.act(Command::EditStep { step: s.steps[2].id });
    let edge = Camera { target: Vec3::new(15.0, 10.0, 4.0), distance: 132.0, yaw: -std::f32::consts::FRAC_PI_2, pitch: std::f32::consts::FRAC_PI_2, ..Default::default() };
    let v = json(&app.click(edge.project(Vec3::new(9.0, 0.0, 4.0), SIZE).unwrap(), false));
    assert_eq!(v["sketch"]["picked"], 1);
    let v = json(&app.click(edge.project(Vec3::new(9.0, 7.0, 4.0), SIZE).unwrap(), false));
    assert_eq!(v["sketch"]["picked"], 0);
    let s = app.act(make!("do": "cancel"));
    assert_eq!(s.can_undo, undos);

    // Cancelling leaves no trace, also of an edit to an earlier step.
    let steps = s.steps.clone();
    app.act(Command::EditStep { step: steps[1].id });
    app.act(make!("do": "set", "field": "distance", "value": "15"));
    let s = app.act(make!("do": "cancel"));
    assert_eq!(s.steps, steps);
    let undo = s.can_undo;
    app.act(make!("do": "begin", "kind": "shell", "color": 3));
    let s = app.act(make!("do": "finish"));
    assert_eq!((s.steps, s.can_undo), (steps, undo), "nothing was picked, so nothing was made");

    // Saved while a sketch is open, it opens complete.
    let path = dir.path().join("bracket.ekcad");
    app.act(Command::EditStep { step: first });
    let s = app.act(Command::Save { path: path.clone() });
    assert_eq!(s.warning, None);
    app.act(make!("do": "cancel"));
    let s = app.act(Command::Open { path });
    no_problems(&s);
    assert_eq!((s.steps.len(), s.rollback, s.bodies.len()), (5, None, 1));
}

impl App {
    /// The size of everything on screen.
    fn select_box(&mut self) -> [f64; 3] {
        let open = json(&self.settle())["feature"].is_object();
        if open {
            // Selecting would finish the step, so read a saved copy instead.
            let path = self.folder.join("peek.ekcad");
            self.act(Command::Save { path: path.clone() });
            let (design, last) = ekcad_core::file::load(&path).unwrap();
            let e = ekcad_core::eval::Evaluator::with(last).run(&design);
            let b = e.bodies.iter().filter(|b| !b.used).map(|b| ekcad_core::eval::world_bounds(&b.placed())).reduce(|a, b| a.union(b)).unwrap();
            return b.size().to_array().map(|v| v as f64);
        }
        size(&self.act(Command::SelectAll))
    }
}

#[test]
fn cutting_turning_and_following_with_the_pointer() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.add(Kind::Box, Some(at(0.0, 0.0, 0.0)), 1);
    app.act(Command::Mode { mode: Mode::Sketch });
    app.click(at(0.0, 0.0, 20.0), false);
    app.act(draw!("do": "tool", "tool": "circle"));
    let camera = Camera { target: Vec3::new(0.0, 0.0, 20.0), distance: 132.0, yaw: -std::f32::consts::FRAC_PI_2, pitch: std::f32::consts::FRAC_PI_2, ..Default::default() };
    let top = |x: f32, y: f32| camera.project(Vec3::new(x, y, 20.0), SIZE).unwrap();
    app.click(top(0.0, 0.0), false);
    app.act(draw!("do": "value", "text": "8"));
    app.act(make!("do": "begin", "kind": "extrude", "color": 1));
    // Pushing the arrow into the body turns adding into cutting.
    let mm = Camera::default().mm_per_point(Vec3::new(0.0, 0.0, 20.0), SIZE);
    let s = app.drag(at(0.0, 0.0, 30.0 + 20.0 * mm), at(0.0, 0.0, 12.0 + 20.0 * mm));
    let v = json(&s);
    assert_eq!(v["feature"]["join"], "cut");
    let s = app.act(make!("do": "toggle", "field": "through", "on": true));
    no_problems(&s);
    app.shot("s11-cut");
    let s = app.act(make!("do": "finish"));
    no_problems(&s);
    // Moving the finished body keeps the hole in it.
    let s = app.act(Command::SetPosition { axis: 0, value: 50.0 });
    near(position(&s), [50.0, 0.0, 0.0], 0.001);
    // A hidden tool body, turned around the axis of its own sketch.
    app.act(Command::StartSketch { on: "front".into() });
    app.act(draw!("do": "tool", "tool": "rectangle"));
    let front = Camera { target: Vec3::ZERO, distance: 132.0, yaw: -std::f32::consts::FRAC_PI_2, pitch: 0.0, ..Default::default() };
    let up = |x: f32, z: f32| front.project(Vec3::new(x, 0.0, z), SIZE).unwrap();
    app.click(up(5.0, 0.0), false);
    app.click(up(12.0, 10.0), false);
    app.shot("s12-front");
    app.act(make!("do": "begin", "kind": "revolve", "color": 4));
    let s = app.click(at(0.0, 0.0, 25.0), false);
    assert_eq!(json(&s)["feature"]["ready"], true, "{:#}", json(&s)["feature"]);
    app.shot("s13-revolve");
    let s = app.act(make!("do": "finish"));
    no_problems(&s);
    near(size(&s), [24.0, 24.0, 10.0], 0.05);
    // Hollow it out from above.
    app.act(make!("do": "begin", "kind": "shell", "color": 4));
    app.click(at(8.0, 0.0, 10.0), false);
    let s = app.act(make!("do": "set", "field": "thickness", "value": "1"));
    no_problems(&s);
    assert_eq!(json(&s)["feature"]["picked"], "1 open face");
    app.shot("s14-shell");
    // Escape by undo.
    let s = app.act(Command::Undo);
    assert!(json(&s)["feature"].is_null());

    // Remove a named number that is in use.
    app.act(Command::SetParameter { old: None, name: "a".into(), formula: "3".into() });
    app.act(Command::SetParameter { old: None, name: "b".into(), formula: "a * 2".into() });
    let s = app.act(Command::RemoveParameter { name: "a".into() });
    assert!(s.warning.unwrap().contains("still used"));
    app.act(Command::RemoveParameter { name: "b".into() });
    let s = app.act(Command::RemoveParameter { name: "a".into() });
    assert!(json(&s)["parameters"].as_array().unwrap().is_empty());
}

#[test]
fn a_group_stretches_on_one_side() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let a = app.add(Kind::Box, Some(at(0.0, 0.0, 0.0)), 1);
    let b = app.add(Kind::Cylinder, Some(at(0.0, 0.0, 0.0)), 3);
    app.set(b, "height", 30.0);
    app.act(Command::SetFlag { ids: vec![b], flag: Flag::Hole, on: true });
    app.set(b, "width", 10.0);
    app.select(&[a, b]);
    let s = app.act(Command::Combine { kind: Combine::Group });
    near(size(&s), [20.0; 3], 0.01);
    let steps = s.steps.len();
    let s = app.drag(at(10.0, 0.0, 10.0), at(25.0, 0.0, 10.0));
    near(size(&s), [35.0, 20.0, 20.0], 1.01);
    near([position(&s)[0] - size(&s)[0] / 2.0, 0.0, 0.0], [-10.0, 0.0, 0.0], 0.001);
    no_problems(&s);
    app.shot("30-stretched-group");
    // Pulling another side changes the same step.
    let s = app.drag(at(position(&s)[0] as f32, 0.0, 20.0), at(position(&s)[0] as f32, 0.0, 32.0));
    near(size(&s), [35.0, 20.0, 32.0], 1.01);
    assert_eq!(s.steps.len(), steps + 1);
    let s = app.act(Command::SetSize { axis: 1, value: 50.0, even: false });
    near(size(&s), [35.0, 50.0, 32.0], 1.01);
    assert_eq!(position(&s)[2], 0.0);
    // All sides at once, as before.
    let s = app.act(Command::SetSize { axis: 1, value: 25.0, even: true });
    near(size(&s), [17.5, 25.0, 16.0], 1.01);
    // Members of a group stretch inside it.
    app.act(Command::Undo);
    app.act(Command::Undo);
    let g = BodyId(s.selection[0].0, 0);
    let other = app.add(Kind::Sphere, Some(at(0.0, 60.0, 0.0)), 4);
    app.select(&[g, other]);
    app.act(Command::Combine { kind: Combine::Group });
    app.select(&[a]);
    let s = app.act(Command::SetSize { axis: 0, value: 40.0, even: false });
    no_problems(&s);
    assert_eq!(s.bodies.len(), 1);
}

#[test]
fn work_planes_with_the_pointer() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let s = app.act(make!("do": "begin", "kind": "plane", "color": 1));
    let f = json(&s)["feature"].clone();
    assert_eq!(f["kind"], "plane");
    // Pull the arrow up.
    app.shot("31-new-plane");
    let mm = at(0.0, 0.0, 20.0);
    let up = (at(0.0, 0.0, 40.0) - mm).normalize();
    let s = app.drag(mm + up * 9.0, mm + up * 9.0 + (at(0.0, 0.0, 30.0) - mm));
    let offset: f64 = json(&s)["feature"]["fields"][0][3].as_str().unwrap().parse().unwrap();
    assert!((offset - 30.0).abs() <= 1.0, "{offset}");
    let s = app.act(make!("do": "finish"));
    assert_eq!(s.planes.len(), 1);
    assert_eq!(s.plane, Some(s.steps[0].id), "a new plane is worked on right away");
    let plane = s.steps[0].id;
    app.shot("32-plane");
    // Shapes land on it.
    let cube = app.add(Kind::Box, None, 1);
    let s = app.settle();
    assert_eq!(position(&s)[2], offset);
    // Changing the plane later moves the sketch on it along.
    app.act(Command::StartSketch { on: "work".into() });
    app.act(draw!("do": "tool", "tool": "circle"));
    app.click(SIZE / 2.0, false);
    app.click(SIZE / 2.0 + Vec2::new(60.0, 0.0), false);
    let s = app.act(make!("do": "finish"));
    no_problems(&s);
    let s = app.act(make!("do": "begin", "kind": "extrude", "color": 2));
    no_problems(&s);
    let s = app.act(make!("do": "finish"));
    let low = position(&s)[2];
    assert_eq!(low, offset);
    app.act(Command::EditStep { step: plane });
    app.act(make!("do": "set", "field": "offset", "value": "50"));
    app.act(make!("do": "finish"));
    let extrusion = BodyId(s.selection[0].0, 0);
    let s = app.select(&[extrusion]);
    assert_eq!(position(&s)[2], 50.0);
    // A dragged body lines up with a plane: lift the box from 5 below to the plane.
    app.act(Command::ResetPlane);
    app.select(&[cube]);
    app.act(Command::SetPosition { axis: 0, value: 80.0 });
    let s = app.act(Command::SetPosition { axis: 2, value: 45.3 });
    assert_eq!(position(&s)[2], 45.3);
    // Deleting it leaves the rest where it is.
    let s = app.act(Command::RemoveStep { step: plane });
    no_problems(&s);
    assert!(s.planes.is_empty());
    let s = app.select(&[extrusion]);
    assert_eq!(position(&s)[2], 50.0);
}

#[test]
fn copies_mirrors_and_the_rollback_bar() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let cube = app.add(Kind::Box, Some(at(40.0, 0.0, 0.0)), 1);
    // Copy and paste, twice.
    app.act(Command::Copy);
    let s = app.act(Command::Paste);
    near(position(&s), [50.0, 10.0, 0.0], 1.01);
    let s = app.act(Command::Paste);
    near(position(&s), [60.0, 20.0, 0.0], 1.01);
    assert_eq!(s.bodies.len(), 3);
    app.act(Command::Delete);
    app.act(Command::Undo);
    app.act(Command::Undo);
    app.act(Command::Undo);
    app.select(&[cube]);

    let s = app.act(make!("do": "begin", "kind": "circular", "color": 1));
    no_problems(&s);
    app.shot("33-ring");
    let s = app.act(make!("do": "set", "field": "count", "value": "8"));
    assert_eq!(s.bodies.len(), 8);
    let s = app.act(make!("do": "finish"));
    no_problems(&s);
    assert_eq!(s.bodies.len(), 8);
    // One of the eight can be moved or deleted on its own.
    let ring = s.selection[0].0;
    app.select(&[BodyId(ring, 3)]);
    let s = app.act(Command::Delete);
    assert_eq!(s.bodies.len(), 7);
    app.act(Command::Undo);
    let s = app.act(Command::Undo);
    assert_eq!(s.bodies.len(), 1);

    app.select(&[cube]);
    app.act(make!("do": "begin", "kind": "mirror", "color": 1));
    app.shot("34-mirror");
    app.act(make!("do": "toggle", "field": "join", "on": true));
    let s = app.act(make!("do": "finish"));
    no_problems(&s);
    assert_eq!(s.bodies.len(), 1);
    near(size(&s), [100.0, 20.0, 20.0], 1.01);
    // Around the round edge of a post that is clicked.
    let s = app.act(make!("do": "begin", "kind": "row", "color": 1));
    no_problems(&s);
    let s = app.act(make!("do": "cancel"));
    assert_eq!(s.steps.len(), 2);

    // Dragging the bar through the timeline is one step for undo.
    for k in 0..3 {
        app.add(Kind::Sphere, Some(at(-40.0 + 30.0 * k as f32, 60.0, 0.0)), 2);
    }
    for n in [4, 3, 2, 1] {
        let s = app.act(Command::Rollback { at: Some(n) });
        assert_eq!(s.steps.iter().filter(|s| s.active).count(), n);
    }
    let s = app.act(Command::Undo);
    assert_eq!((s.rollback, s.bodies.len()), (None, 4));
}

fn sketch_of(s: &State) -> serde_json::Value {
    json(s)["sketch"].clone()
}

#[test]
fn sketch_copies_patterns_and_freehand() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.act(Command::StartSketch { on: "bed".into() });
    let tool = |t: &str| draw!("do": "tool", "tool": t);
    app.act(tool("circle"));
    app.click(on_bed(20.0, 0.0), false);
    app.click(on_bed(23.0, 0.0), false);
    // Circular pattern: pick, Return, then the center.
    app.act(tool("ring"));
    app.click(on_bed(20.0, 3.0), false);
    let s = app.act(draw!("do": "enter"));
    assert_eq!(sketch_of(&s)["chosen"], true);
    app.point(Phase::Hover, on_bed(0.0, 0.0), false);
    app.shot("40-sketch-ring");
    let s = app.click(on_bed(0.0, 0.0), false);
    assert_eq!((s.warning.clone(), &sketch_of(&s)["areas"]), (None, &6.into()));
    // One circle's size sets all of them, and undo takes back the whole pattern.
    let s = app.act(Command::Undo);
    assert_eq!(sketch_of(&s)["areas"], 1);

    // Rectangular pattern, with the circle picked beforehand.
    app.act(tool("select"));
    app.click(on_bed(20.0, 3.0), false);
    let mut set = sketch_of(&s)["settings"].clone();
    set["count"] = 3.into();
    set["count2"] = 2.into();
    app.act(draw!("do": "settings", "settings": set));
    app.act(tool("rows"));
    app.shot("41-sketch-rows");
    let s = app.act(draw!("do": "enter"));
    assert_eq!((s.warning.clone(), &sketch_of(&s)["areas"]), (None, &6.into()));
    app.act(Command::Undo);

    // Mirror across the green axis.
    app.click(on_bed(20.0, 3.0), false);
    app.act(tool("mirror"));
    let s = app.click(on_bed(0.0, 30.0), false);
    assert_eq!((s.warning.clone(), &sketch_of(&s)["areas"]), (None, &2.into()));

    // Copy one circle and paste it with a click.
    app.click(on_bed(20.0, 3.0), false);
    app.act(draw!("do": "copy"));
    let s = app.act(draw!("do": "paste"));
    assert_eq!(sketch_of(&s)["tool"], "paste");
    app.point(Phase::Hover, on_bed(0.0, 25.0), false);
    let s = app.click(on_bed(5.0, 25.0), false);
    assert_eq!((&sketch_of(&s)["areas"], &sketch_of(&s)["tool"]), (&3.into(), &"select".into()));

    // A freehand loop closes itself.
    app.act(tool("freehand"));
    let ring = |i: usize| {
        let a = i as f32 / 40.0 * std::f32::consts::TAU;
        on_bed(-10.0 + 9.0 * a.cos(), -20.0 + 6.0 * a.sin() + 0.8 * (3.0 * a).sin())
    };
    app.point(Phase::Hover, ring(0), false);
    app.point(Phase::Down, ring(0), false);
    (1..40).for_each(|i| app.point(Phase::Move, ring(i), false));
    app.shot("42-freehand");
    app.point(Phase::Up, ring(39), false);
    let s = app.settle();
    assert_eq!((s.warning.clone(), &sketch_of(&s)["areas"]), (None, &4.into()));
    // A curve pulled by its points, finished with Return.
    app.act(tool("control"));
    for (x, y) in [(10.0, -20.0), (25.0, -30.0), (30.0, -12.0), (40.0, -22.0)] {
        app.click(on_bed(x, y), false);
    }
    let s = app.act(draw!("do": "enter"));
    assert_eq!(s.warning, None);
    app.act(tool("addPoint"));
    let s = app.click(on_bed(27.0, -21.0), false);
    assert_eq!(s.warning, None, "a point goes on the curve");
    app.shot("43-free-curves");
    no_problems(&app.act(make!("do": "finish")));
}

#[test]
fn sketching_with_symmetry() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.act(Command::StartSketch { on: "bed".into() });
    app.act(draw!("do": "symmetry", "x": true, "y": true, "turns": 1));
    app.act(draw!("do": "tool", "tool": "circle"));
    app.click(on_bed(20.0, 15.0), false);
    app.point(Phase::Hover, on_bed(24.0, 15.0), false);
    app.shot("44-symmetry-preview");
    let s = app.click(on_bed(24.0, 15.0), false);
    assert_eq!((s.warning.clone(), &sketch_of(&s)["areas"]), (None, &4.into()));
    // Dragging one center moves the others.
    app.act(draw!("do": "tool", "tool": "select"));
    app.drag(on_bed(20.0, 15.0), on_bed(25.0, 10.0));
    app.shot("45-symmetry-dragged");
    // Deleting one deletes its images.
    app.click(on_bed(29.0, 10.0), false);
    let s = app.act(draw!("do": "delete"));
    assert_eq!(sketch_of(&s)["areas"], 0);
    // Five turns, and a mirror in each.
    app.act(draw!("do": "symmetry", "x": true, "y": false, "turns": 5));
    app.act(draw!("do": "tool", "tool": "spline"));
    for (x, y) in [(5.0, 0.0), (15.0, 6.0), (28.0, 0.0)] {
        app.click(on_bed(x, y), false);
    }
    let s = app.act(draw!("do": "enter"));
    assert_eq!((s.warning.clone(), &sketch_of(&s)["areas"]), (None, &5.into()));
    app.shot("46-petals");
    // Trimming and rounding reach every image too.
    let s = app.act(make!("do": "finish"));
    no_problems(&s);
}

#[test]
fn sculpting_with_symmetry() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let a = app.add(Kind::Cylinder, Some(at(30.0, 0.0, 0.0)), 0);
    for (k, v) in [("width", 60.0), ("depth", 60.0)] {
        app.set(a, k, v);
    }
    app.send(Command::Sculpt { triangles: 200_000 });
    let s = app.until("sculpting", |s| s.sculpting);
    let top = 20.0;
    app.send(Command::Brush { tool: "draw".into(), radius: 5.0, strength: 1.0, color: 1 });
    app.send(Command::SculptSymmetry { mirror: [true, false, false], turns: 6, axis: 2, center: "middle".into() });
    assert_eq!(s.warning, None);
    app.drag(at(42.0, 3.0, top), at(52.0, 6.0, top));
    app.point(Phase::Hover, at(42.0, 3.0, top), false);
    app.shot("47-sculpt-symmetry");
    app.send(Command::SculptSymmetry { mirror: [false, true, false], turns: 1, axis: 2, center: "origin".into() });
    app.send(Command::Brush { tool: "grab".into(), radius: 8.0, strength: 1.0, color: 1 });
    app.drag(at(30.0, -22.0, top), at(30.0, -22.0, top + 12.0));
    app.shot("48-sculpt-grab");
    let s = app.act(Command::LeaveSculpt);
    no_problems(&s);
}

fn sign(action: serde_json::Value, gesture: u64) -> Command {
    serde_json::from_value(serde_json::json!({ "type": "sign", "action": action, "gesture": gesture })).unwrap()
}

#[test]
fn a_sign_from_text_to_export() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    // Nothing is made until there is something to put on the sign.
    let s = app.act(sign(json!({"do": "open", "step": null}), 0));
    assert!(s.sign.is_some() && s.steps.is_empty() && !s.can_undo);
    let s = app.act(sign(json!({"do": "addText"}), 0));
    no_problems(&s);
    assert_eq!((s.steps.len(), s.bodies.len()), (1, 1));
    let art = json(&s)["sign"]["sign"]["art"][0]["id"].as_u64().unwrap();
    let mut text = json(&s)["sign"]["sign"]["art"][0]["source"].clone();
    text["text"] = "OAK 7".into();
    let s = app.act(sign(json!({"do": "setText", "art": art, "text": text}), 1));
    let own = |s: &State| s.sign.as_ref().unwrap().segments.iter().filter(|x| x.spot.0 as u64 == art).cloned().collect::<Vec<_>>();
    assert_eq!(own(&s).len(), 4);
    app.shot("sign-1-text");

    // Typing on is one step to undo.
    text["text"] = "OAK 78".into();
    app.act(sign(json!({"do": "setText", "art": art, "text": text}), 1));
    let s = app.act(Command::Undo);
    assert_eq!(json(&s)["sign"]["sign"]["art"][0]["source"]["text"], "Text");
    app.act(Command::Redo);

    // One letter gets its own height and colour, the other artwork the same by colour.
    let s = app.act(sign(json!({"do": "pick", "spots": [[art, 0, 0]], "extend": false}), 0));
    assert_eq!(s.sign.as_ref().unwrap().picked.len(), 1);
    app.act(sign(json!({"do": "height", "height": {"mm": 3}}), 0));
    let s = app.act(sign(json!({"do": "color", "color": 1}), 0));
    let first = own(&s).into_iter().find(|x| x.spot.1 == 0).unwrap();
    assert_eq!((first.raise, first.color), (3.0, 1));
    let s = app.act(sign(json!({"do": "colorHeight", "color": 7, "height": {"mm": 1.6}}), 0));
    assert_eq!(own(&s).iter().filter(|x| x.raise == 1.6).count(), 4);
    app.act(sign(json!({"do": "plate", "plate": {"kind": "outline", "fit": true, "margin": 4, "thickness": 2, "color": 3, "border": 1.2, "borderHeight": 1, "borderColor": 6}}), 0));
    app.act(sign(json!({"do": "edge", "edge": {"round": 0.4}}), 0));
    let s = app.settle();
    no_problems(&s);
    assert!(s.sign.as_ref().unwrap().problem.is_none());
    app.shot("sign-2-colors");

    // Every state tells which outlines belong to it, and they match the segments.
    let lines = serde_json::to_value(s.flat.outlines()).unwrap();
    assert_eq!(lines["revision"], json(&s)["sign"]["revision"]);
    assert_eq!(lines["segments"].as_array().unwrap().len(), s.sign.as_ref().unwrap().segments.len());

    let path = dir.path().join("sign.3mf");
    let s = app.act(Command::Export { path: path.clone(), open: false, selected: false });
    assert!(s.notice.unwrap().starts_with("Saved sign.3mf with 1 part"), "{:?}", s.warning);
    if let Ok(keep) = std::env::var("EKCAD_SHOTS") {
        std::fs::copy(&path, Path::new(&keep).join("sign.3mf")).unwrap();
    }

    // Leaving shows the whole design again, and it can be opened from the timeline.
    let s = app.act(sign(json!({"do": "close"}), 0));
    assert!(s.sign.is_none() && s.selection.len() == 1);
    assert_eq!(s.details.as_ref().unwrap().made_by.as_deref(), Some("sign"));
    let step = s.steps[0].id;
    assert_eq!(s.bodies[0].name, "Sign \"OAK 78\"");
    let s = app.act(Command::EditStep { step });
    assert_eq!(s.sign.unwrap().step, Some(step));
    // Undoing everything leaves the mode open, ready to start again.
    while app.last.can_undo {
        app.act(Command::Undo);
    }
    let s = app.settle();
    assert!(s.steps.is_empty() && s.sign.as_ref().is_some_and(|s| s.step.is_none()));
}

#[test]
fn a_sign_with_the_pointer_and_a_drawing() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.act(sign(json!({"do": "open", "step": null}), 0));
    let file = dir.path().join("a.svg");
    std::fs::write(&file, r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40"><rect width="30" height="40" fill="#d02020"/><rect x="30" width="30" height="40" fill="#2050d0"/><circle cx="30" cy="20" r="10" fill="#fff"/></svg>"##).unwrap();
    app.send(sign(json!({"do": "import", "path": file}), 0));
    let s = app.until("the drawing is there", |s| s.sign.as_ref().is_some_and(|s| s.segments.len() >= 4) && s.busy.is_none());
    no_problems(&s);
    assert_eq!(s.warning, None);
    app.shot("sign-3-drawing");

    // The camera looks at the sign, so its middle is the middle of the view.
    let middle = SIZE / 2.0;
    app.point(Phase::Hover, middle, false);
    let s = app.click(middle, false);
    let picked = s.sign.as_ref().unwrap().picked.clone();
    assert_eq!(picked.len(), 1, "{:?}", s.sign);
    let row = |s: &State| s.sign.as_ref().unwrap().segments.iter().find(|x| x.spot == picked[0]).unwrap().clone();
    assert_eq!((row(&s).color, row(&s).raise), (6, 1.0));
    let before = app.last.can_undo;
    assert!(before);
    // Pull the arrow above it upward.
    let grip = (1..60).map(|i| middle - Vec2::Y * i as f32 * 2.0).find(|p| {
        app.point(Phase::Hover, *p, false);
        let s = app.settle();
        s.sign.as_ref().unwrap().hot.is_none()
    });
    let grip = grip.expect("the arrow is somewhere above the segment");
    let s = app.drag(grip, grip - Vec2::Y * 60.0);
    let high = row(&s).raise;
    assert!(high > 2.0 && (high / 0.2 - (high / 0.2).round()).abs() < 1e-6, "{high}");
    app.shot("sign-4-raised");
    let s = app.act(Command::Undo);
    assert_eq!(row(&s).raise, 1.0);
    // Clicking beside the sign picks nothing.
    let s = app.click(Vec2::new(8.0, 8.0), false);
    assert!(s.sign.as_ref().unwrap().picked.is_empty());

    // The same drawing in a sketch, as real curves that can be extruded.
    app.act(Command::StartSketch { on: "bed".into() });
    app.send(draw(json!({"do": "import", "path": file})));
    let s = app.until("the drawing is in the sketch", |s| s.busy.is_none() && s.sketch.is_some() && !json(s)["sketch"]["picked"].as_u64().unwrap_or(0).eq(&0));
    assert!(s.warning.is_none() && s.sign.is_none());
    app.shot("sketch-import");
    app.act(make(json!({"do": "finish"})));
    let s = app.act(make(json!({"do": "begin", "kind": "extrude", "color": 1})));
    no_problems(&s);

    // A picture that is no picture says so.
    app.act(sign(json!({"do": "open", "step": null}), 0));
    let bad = dir.path().join("b.png");
    std::fs::write(&bad, b"nothing").unwrap();
    app.send(sign(json!({"do": "import", "path": bad}), 0));
    let s = app.until("the picture is refused", |s| s.warning.is_some());
    assert!(s.warning.unwrap().contains("could not be read"));
}

fn mech(action: ekcad_view::engine::MechEdit) -> Command {
    Command::Mechanism { action, gesture: 0 }
}

/// Stage 4a: a gear-driven walking leg runs in 2D and 3D, with collisions shown.
#[test]
fn a_geared_leg_walks() {
    use ekcad_core::mechanism::{End, GearKind, PartRef, Template};
    use ekcad_view::engine::{Hold, MechEdit as E};
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.act(mech(E::Open { step: None }));
    app.send(mech(E::Insert { template: Template::GearedLeg }));
    let ready = |s: &State| s.mechanism.as_ref().is_some_and(|m| !m.working && m.step.is_some());
    app.until("the motion", ready);
    let s = app.settle();
    let m = s.mechanism.clone().unwrap();
    assert!(m.repeats && m.blocked.is_none() && m.hits.is_empty(), "{m:#?}");
    assert_eq!(s.steps.len(), 1);
    let still = app.shot("leg-start");

    // It runs, and the 2D and 3D views follow the same clock.
    app.act(mech(E::Play { on: true }));
    let (a, frames) = (s.bench.now(), std::time::Instant::now());
    let mut seen = 0;
    let mut last = a.time;
    while frames.elapsed() < Duration::from_millis(500) {
        let t = s.bench.now().time;
        seen += (t != last) as usize;
        last = t;
        std::thread::sleep(Duration::from_millis(1));
    }
    eprintln!("{seen} steps in half a second, now at {last:.2} s");
    // GitHub's machines draw slowly, but the clock has to be right there too.
    let enough = if std::env::var_os("CI").is_some() { 3 } else { 20 };
    assert!(seen > enough && last > 0.3 && last < 1.2);
    assert_ne!(s.bench.now().joints, a.joints);
    assert!(app.states.try_iter().count() < 5, "states are not sent for every picture");
    assert_ne!(app.shot("leg-running"), still);
    // Editing goes on meanwhile: changing the speed of the motor and a colour.
    let mut drive = m.mechanism.drives[0].clone();
    drive.rpm = 45.0;
    app.act(mech(E::SetDrive { drive }));
    app.until("the new motion", |s| s.mechanism.as_ref().is_some_and(|m| !m.working && (m.end - 60.0 / 45.0 * 32.0 / 12.0).abs() < 1e-3));
    assert!(app.last.mechanism.as_ref().unwrap().playing);

    // Dragging a pivot while it runs changes it where it is, and it goes on.
    app.act(mech(E::Grab));
    let now = s.bench.now();
    let i = m.mechanism.joints.iter().position(|j| j.trace).unwrap();
    let foot = m.mechanism.joints[i].id;
    let to = glam::DVec2::from(now.joints[i]) + glam::DVec2::new(3.0, -4.0);
    app.act(Command::Mechanism { action: E::Place { joints: vec![(foot, to)], snap: 1.0 }, gesture: 7 });
    let s2 = app.act(mech(E::Release));
    let new = s2.mechanism.unwrap();
    assert!((new.mechanism.joint(foot).unwrap().at - to).length() < 1e-9);
    let other = (i + 1) % 2;
    assert!((new.mechanism.joints[other].at - glam::DVec2::from(now.joints[other])).length() < 1e-9, "the rest stays where it was");
    assert!(new.playing);
    app.act(mech(E::Play { on: false }));
    app.act(Command::Undo);
    app.until("undone", ready);

    // By hand: the small gear is turned and the leg follows, with the same lengths.
    app.act(mech(E::Seek { time: 0.0 }));
    let before = app.settle().mechanism.unwrap().mechanism;
    let small = before.gears.iter().find(|g| g.teeth == 12).unwrap();
    let c = before.joint(before.center(small).unwrap()).unwrap().at;
    app.act(mech(E::Grab));
    for k in 1..=10 {
        let to = c + glam::DVec2::from_angle(k as f64 * 0.12) * 8.0;
        app.send(mech(E::Pull { hold: Hold::Link(small.link, c + glam::DVec2::X * 8.0), to }));
    }
    app.settle();
    let turned = s.bench.now().angles[before.links.iter().position(|l| l.id == small.link).unwrap()];
    assert!((turned - 1.2).abs() < 0.02, "{turned}");
    let after = app.act(mech(E::Release)).mechanism.unwrap().mechanism;
    assert!((after.joint(foot).unwrap().at - before.joint(foot).unwrap().at).length() > 1.0);

    // All on one plane: what touches is found and drawn in red.
    app.until("ready", ready);
    let parts: Vec<PartRef> = after.links.iter().map(|l| PartRef::Link(l.id)).collect();
    app.act(mech(E::Assign { parts, plane: after.planes[0].id }));
    let hit = app.until("touching", |s| s.mechanism.as_ref().is_some_and(|m| !m.working && !m.hits.is_empty())).mechanism.unwrap();
    assert!(hit.hits[0].names.iter().all(|n| !n.is_empty()));
    app.act(mech(E::Seek { time: hit.hits[0].hit.times[0][0] }));
    assert!(s.bench.now().touching.contains(&hit.hits[0].hit.a));
    app.shot("leg-touching");
    app.act(mech(E::Arrange));
    app.until("arranged", |s| s.mechanism.as_ref().is_some_and(|m| !m.working && m.hits.is_empty()));

    // Drawing: a bar from a new pivot on the big wheel to a place, and a gear that snaps.
    let big = after.gears.iter().find(|g| g.teeth == 32).unwrap();
    let c = after.joint(after.center(big).unwrap()).unwrap().at;
    let n = after.links.len();
    app.act(mech(E::AddBar { ends: vec![End::On(big.link, c + glam::DVec2::Y * 12.0), End::At(c + glam::DVec2::new(10.0, 50.0))] }));
    let d = app.act(mech(E::AddGear { at: End::At(c + glam::DVec2::new(0.0, 40.0)), teeth: 20, kind: GearKind::Wheel, snap: 5.0 }));
    let d = d.mechanism.unwrap();
    assert_eq!(d.mechanism.links.len(), n + 2);
    let new = d.mechanism.gears.last().unwrap();
    assert!(d.mechanism.meshed(new.id, big.id));
    assert_eq!(d.picked, vec![PartRef::Gear(new.id)]);

    // Closed, it is a body like any other.
    let s = app.act(mech(E::Close));
    assert!(s.mechanism.is_none());
    assert!(s.bodies.len() > 10 && s.selection.len() == s.bodies.len(), "one body for each piece, all selected");
    app.shot("leg-body");
    let s = app.act(Command::EditStep { step: s.steps[0].id });
    assert_eq!(s.mechanism.unwrap().mechanism.links.len(), n + 2);
}

/// The planes of a mechanism can be changed in the 3D view.
#[test]
fn planes_change_in_the_3d_view() {
    use ekcad_core::mechanism::Template;
    use ekcad_view::engine::MechEdit as E;
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.act(mech(E::Open { step: None }));
    app.act(mech(E::Insert { template: Template::GearedLeg }));
    app.until("the motion", |s| s.mechanism.as_ref().is_some_and(|m| !m.working && m.step.is_some()));
    let m = app.settle().mechanism.unwrap();
    app.shot("planes");
    let plane = m.mechanism.planes[1].clone();
    app.act(mech(E::Pick { parts: vec![], plane: Some(plane.id), extend: false }));
    app.shot("planes-picked");
    // Pull its arrow, found in the picture: the plane gets thicker, in one undo step.
    let arrow = Vec2::new(747.0, 604.0);
    let s = app.drag(arrow, arrow - Vec2::Y * 30.0).mechanism.unwrap();
    let t = s.mechanism.planes[1].thickness;
    assert!(t > plane.thickness + 1.0 && s.mechanism.planes[1].id == plane.id, "{t}");
    app.shot("planes-thicker");
    let s = app.act(Command::Undo).mechanism.unwrap();
    assert_eq!(s.mechanism.planes, m.mechanism.planes);
    // Drag the plane itself above the next one, and then all the way down.
    let spot = Vec2::new(450.0, 465.0);
    let s = app.drag(spot, spot - Vec2::Y * 60.0).mechanism.unwrap();
    let last = s.mechanism.planes.len() - 1;
    assert_eq!(s.mechanism.planes[last].id, plane.id);
    let s = app.act(Command::Undo).mechanism.unwrap();
    assert_eq!(s.mechanism.planes, m.mechanism.planes);
    let s = app.drag(spot, spot + Vec2::Y * 60.0).mechanism.unwrap();
    assert_eq!(s.mechanism.planes[0].id, plane.id);
    // A click goes through to the plane behind.
    let s = app.click(spot, false).mechanism.unwrap();
    assert!(s.plane.is_some() && s.plane != Some(plane.id));
    // A click on a part picks it.
    let s = app.click(Vec2::new(560.0, 400.0), false).mechanism.unwrap();
    app.shot("part-picked");
    assert!(s.plane.is_none() || !s.picked.is_empty(), "{:?} {:?}", s.plane, s.picked);
}

/// Stage 4b: the same leg as real parts, with settings for all and for one.
#[test]
fn a_leg_becomes_parts() {
    use ekcad_core::mechanism::*;
    use ekcad_view::engine::MechEdit as E;
    use serde_json::{Value, json};
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.act(mech(E::Open { step: None }));
    app.act(mech(E::Insert { template: Template::GearedLeg }));
    let ready = |s: &State| s.mechanism.as_ref().is_some_and(|m| !m.working && !m.building && m.step.is_some());
    let now = |app: &mut App| {
        let start = std::time::Instant::now();
        app.until("the pieces", ready);
        eprintln!("pieces after {:?}", start.elapsed());
        app.settle().mechanism.unwrap()
    };
    let m = now(&mut app);
    assert!(m.failed.is_none());
    assert_eq!(m.rows.iter().map(|r| r.pieces.len()).sum::<usize>(), m.mechanism.pieces().len());
    app.act(mech(E::ShowPlanes { on: false }));
    app.shot("parts-start");

    // Global settings change every part, an override only its own.
    let style = Make { tooth: Tooth::Herringbone, wheel: WheelStyle::Spokes, bar_style: BarStyle::Open, texture: Texture::Lines, ..m.mechanism.settings.style };
    app.act(mech(E::Settings { settings: Settings { style, ..m.mechanism.settings } }));
    now(&mut app);
    app.shot("parts-styled");
    let own = |parts: Vec<PartRef>, field: Option<&str>, value: Value| mech(E::Own { parts, field: field.map(Into::into), value });
    let bar = m.mechanism.links.iter().find(|l| m.mechanism.has_bar(l) && m.mechanism.own_gears(l.id).next().is_none()).unwrap().id;
    app.act(own(vec![PartRef::Link(bar)], Some("width"), json!(12)));
    let s = now(&mut app);
    assert_eq!(s.mechanism.link(bar).unwrap().own.width, Some(12.0));
    // The kind of teeth is shared by all gears that mesh, and so is their size.
    let gears: Vec<u32> = m.mechanism.gears.iter().map(|g| g.id).collect();
    app.act(own(vec![PartRef::Gear(gears[1])], Some("module"), json!(2)));
    let s = now(&mut app).mechanism;
    assert!(s.gears.iter().all(|g| g.own.module == Some(2.0)));
    assert!(s.gap(s.gear(gears[0]).unwrap(), s.gear(gears[1]).unwrap()).unwrap().length() < 1e-9);
    app.shot("parts-own");
    app.act(own(vec![PartRef::Gear(gears[1])], Some("module"), Value::Null));
    app.act(own(vec![PartRef::Link(bar)], None, Value::Null));
    let s = now(&mut app).mechanism;
    assert!(s.gears.iter().all(|g| g.own == Own::default()) && s.link(bar).unwrap().own == Own::default());
    // Nonsense is refused and changes nothing.
    let s = app.act(own(vec![PartRef::Link(bar)], Some("width"), json!("wide")));
    assert!(s.warning.is_some() && s.mechanism.unwrap().mechanism.link(bar).unwrap().own.width.is_none());

    // Each piece is a body with a name of its own, also laid out flat.
    app.act(mech(E::Flat { on: true }));
    let m = now(&mut app).mechanism;
    app.act(mech(E::Close));
    let s = app.settle();
    assert_eq!(s.bodies.len(), m.pieces().len());
    assert!(s.bodies.iter().any(|b| b.name == "Base") && s.bodies.iter().any(|b| b.name.starts_with("Cap ")));
    app.act(Command::Fit);
    app.shot("parts-flat");
    // Taking a bar out removes its body, and leaves the others as they are.
    app.act(Command::EditStep { step: s.steps[0].id });
    app.act(mech(E::Remove { parts: vec![PartRef::Link(bar)] }));
    app.act(mech(E::Close));
    let fewer = app.settle();
    assert!(fewer.bodies.len() < s.bodies.len());
    assert!(fewer.bodies.iter().all(|b| s.bodies.iter().any(|a| a.id == b.id && a.name == b.name)));
    app.act(Command::Undo);
    assert_eq!(app.settle().bodies.len(), s.bodies.len());
}

/// Bevel gears and a worm with its wheel, as steps that can be changed.
#[test]
fn pairs_of_gears_in_build_mode() {
    use ekcad_core::pairs::{Pair, PairKind};
    use ekcad_view::engine::PairState;
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let pair = |s: &State| -> PairState { s.details.clone().unwrap().pair.unwrap() };
    for (kind, name) in [(PairKind::Bevel, "bevel"), (PairKind::Worm, "worm")] {
        let s = app.act(Command::Add { what: What::Pair(kind), at: None, color: 0 });
        assert_eq!((s.bodies.len(), s.selection.len()), (2, 2));
        let was = pair(&s);
        assert!(was.facts.len() >= 3);
        app.act(Command::Fit);
        app.shot(&format!("pair-{name}"));

        // Turning is quick, moves both, and is undone in one go.
        let start = std::time::Instant::now();
        let mut last = s.details.clone().unwrap().position;
        for k in 1..=10 {
            let s = app.act(Command::SetPair { step: was.step, pair: Pair { turn: k as f64 * 7.0, ..was.pair }, gesture: 77 });
            last = s.details.unwrap().position;
        }
        eprintln!("{name}: 10 turns in {:?}, now at {last:?}", start.elapsed());
        assert!(start.elapsed().as_secs_f64() < 2.0);
        app.shot(&format!("pair-{name}-turned"));
        assert_eq!(pair(&app.act(Command::Undo)).pair, was.pair);

        // Something impossible is explained, and the last good gears stay.
        let s = app.act(Command::SetPair { step: was.step, pair: Pair { face: 90.0, thickness: 90.0, ..was.pair }, gesture: 0 });
        assert!(s.steps[0].problem.as_ref().unwrap().contains("must be between"), "{:?}", s.steps[0].problem);
        assert_eq!(s.bodies.len(), 2);
        app.act(Command::Undo);

        // Different gears, laid out flat, then saved and opened again.
        let new = Pair { teeth: [was.pair.teeth[0] + 6, was.pair.teeth[1] + 1], flat: true, ..was.pair };
        let s = app.act(Command::SetPair { step: was.step, pair: new, gesture: 0 });
        assert!(s.steps[0].problem.is_none());
        app.act(Command::Fit);
        app.shot(&format!("pair-{name}-flat"));
        let path = dir.path().join(format!("{name}.ekcad"));
        app.act(Command::Save { path: path.clone() });
        app.act(Command::New);
        let s = app.act(Command::Open { path });
        assert_eq!(s.bodies.len(), 2);
        // Either gear leads to the settings of both.
        let first = s.bodies[0].id;
        assert_eq!(pair(&app.select(&[BodyId(first.0, first.1)])).pair, new);
        // One of them can go. The other stays.
        app.act(Command::Delete);
        let s = app.settle();
        assert_eq!(s.bodies.len(), 1);
        app.act(Command::New);
    }
}
