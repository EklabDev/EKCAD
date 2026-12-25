//! Track mode, driven as the interface does it.
#[path = "common/app.rs"]
mod app;
use app::*;
use ekcad_core::shape::Kind as Shape;
use ekcad_core::track::{Connector, End, Fork, Kind, Len, Point, Slot, System};
use ekcad_view::engine::{Command, State, TrackEdit as E, TrackState};
use glam::{DVec3, Vec2};

fn track(s: &State) -> TrackState {
    s.track.clone().expect("Track mode is open")
}
fn units(u: f64) -> Kind {
    Kind::Straight { length: Len::Units(u), rise: 0.0 }
}
fn left() -> Kind {
    Kind::Curve { left: true, rise: 0.0 }
}

impl App {
    fn track(&mut self, action: E) -> State {
        self.act(Command::Track { action, gesture: 0 })
    }
    fn put(&mut self, kind: Kind) -> TrackState {
        let s = self.track(E::Add { kind, own: Default::default() });
        assert!(s.warning.is_none(), "{:?}", s.warning);
        track(&s)
    }
    fn system(&mut self, system: System) {
        self.track(E::System { system: Some(system), name: None });
    }
}

#[test]
fn a_toy_train_circuit_with_a_junction() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let s = app.track(E::Open { step: None });
    assert!(track(&s).pieces.is_empty() && s.steps.is_empty());
    app.system(System::Train);
    // Pieces go on one after the other, without picking anything.
    app.put(units(1.0));
    for _ in 0..3 {
        app.put(left());
    }
    app.put(Kind::Junction { fork: Fork::Right, length: Len::Units(1.0), switch: true });
    // The next piece goes on the way straight on.
    let t = app.put(units(0.5));
    assert_eq!(t.pieces.len(), 6);
    assert_eq!(t.open.len(), 3, "{:?}", t.open);
    let s = app.track(E::Pick { pieces: vec![5], end: Some(End(5, 2)), point: None, extend: false });
    assert_eq!(track(&s).end, Some(End(5, 2)));
    let t = app.put(Kind::Buffer { length: Len::Units(0.5) });
    assert_eq!(t.open.len(), 2);
    assert!(t.problem.is_none(), "{:?}", t.problem);
    app.shot("track-train");

    // The rest of the circuit is filled in, bent if need be.
    app.track(E::Pick { pieces: vec![], end: Some(End(6, 1)), point: None, extend: false });
    let s = app.track(E::CloseGap { bent: true });
    let t = track(&s);
    assert!(t.open.is_empty() && t.problem.is_none(), "{:?} {:?}", t.open, t.problem);
    app.shot("track-closed");
    let s = app.act(Command::Undo);
    assert_eq!(track(&s).open.len(), 2);
    let s = app.act(Command::Redo);
    assert!(track(&s).open.is_empty());

    // One field for one piece, then for all. The piece keeps its own.
    app.track(E::Own { pieces: vec![1], field: Some("connector".into()), value: serde_json::json!("puzzle") });
    let mut f = t.track.fields.clone();
    f.connector = Connector::Clip;
    let s = app.track(E::Fields { fields: f });
    let t = track(&s);
    assert_eq!((t.pieces[0].fields.connector, t.pieces[1].fields.connector), (Connector::Puzzle, Connector::Clip));
    let s = app.track(E::Own { pieces: vec![1], field: None, value: serde_json::Value::Null });
    assert_eq!(track(&s).pieces[0].fields.connector, Connector::Clip);

    // A car, a flat layout, a parts list.
    app.track(E::FitVehicle);
    let s = app.track(E::Flat { on: true });
    let t = track(&s);
    assert!(t.facts.rows.iter().any(|r| r.count == 3 && r.name.contains("Curve")), "{:?}", t.facts.rows);
    assert!(t.track.slots.contains(&Some(Slot::Vehicle)) && t.track.slots.contains(&Some(Slot::Switch(5))));
    app.shot("track-flat");

    // Leaving, saving, opening, going back to it, exporting.
    let s = app.track(E::Close);
    assert!(s.track.is_none() && s.steps.len() == 1);
    assert_eq!(s.selection.len(), s.bodies.len());
    let path = dir.path().join("train.ekcad");
    app.act(Command::Save { path: path.clone() });
    app.act(Command::New);
    let s = app.act(Command::Open { path });
    assert!(s.warning.is_none(), "{:?}", s.warning);
    let step = s.steps[0].id;
    let s = app.act(Command::EditStep { step });
    assert_eq!(track(&s).pieces.len(), t.pieces.len());
    let out = dir.path().join("train.3mf");
    let s = app.act(Command::Export { path: out.clone(), open: false, selected: false });
    assert!(s.warning.is_none() && out.exists(), "{:?}", s.warning);

    // Taking a piece out of the middle leaves the rest standing.
    let s = app.track(E::Remove { pieces: vec![3] });
    assert_eq!(track(&s).pieces.len(), t.pieces.len() - 1);
    // Without any piece left the mode stays open.
    let all = track(&s).pieces.iter().map(|p| p.id).collect();
    let s = app.track(E::Remove { pieces: all });
    assert!(track(&s).pieces.is_empty() && s.bodies.is_empty() && track(&s).problem.is_none());
    let t = app.put(units(1.0));
    assert_eq!(t.pieces.len(), 1);
}

#[test]
fn pieces_and_points_by_hand() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.track(E::Open { step: None });
    app.system(System::Train);
    let mm = |v: f64| Kind::Straight { length: Len::Mm(v), rise: 0.0 };
    app.put(mm(60.0));
    app.track(E::Pick { pieces: vec![], end: None, point: None, extend: false });
    app.put(mm(60.0));
    app.track(E::Place { piece: 2, at: DVec3::new(0.0, -70.0, 0.0), yaw: 20.0 });
    app.home();
    app.shot("track-loose");
    // Dragged near the end of the first piece it turns to fit and stays there.
    let from = DVec3::new(0.0, -70.0, 12.0) + DVec3::new(30f64, 0.0, 0.0).rotate_z(20f64.to_radians());
    let s = app.drag(spot(from), spot(from + DVec3::new(62.0, 68.0, 0.0)));
    let t = track(&s);
    assert_eq!(s.notice.as_deref(), Some("Joined"), "{:?}", t.track.pieces);
    assert_eq!(t.open.len(), 2);
    assert!(t.pieces[1].attached);
    app.shot("track-joined");
    // One step back, and it is where it was.
    let t = track(&app.act(Command::Undo));
    assert_eq!((t.open.len(), t.track.pieces[1].at.y), (4, -70.0));
    app.act(Command::Redo);
    // Attached pieces move along with the first.
    app.home();
    let s = app.drag(spot(DVec3::new(90.0, 0.0, 12.0)), spot(DVec3::new(70.0, -30.0, 12.0)));
    let t = track(&s);
    let at = t.track.pieces[0].at;
    assert!((at.x + 20.0).abs() < 1.6 && (at.y + 30.0).abs() < 1.6 && t.open.len() == 2, "{at}");

    // A free path: across, up, and one more point.
    app.act(Command::New);
    app.track(E::Open { step: None });
    app.system(System::Coaster);
    let p = |x: f64, y: f64, z: f64| Point { at: DVec3::new(x, y, z), tilt: None };
    app.put(Kind::Path { points: vec![p(0.0, 0.0, 0.0), p(60.0, 0.0, 10.0), p(100.0, 40.0, 10.0)], closed: false });
    app.track(E::Place { piece: 1, at: DVec3::new(-40.0, -20.0, 15.0), yaw: 0.0 });
    app.track(E::Pick { pieces: vec![1], end: None, point: None, extend: false });
    app.home();
    app.shot("track-path");
    let s = app.drag(spot(DVec3::new(20.0, -20.0, 25.0)), spot(DVec3::new(10.0, -40.0, 25.0)));
    let point = |s: &State, i: usize| match &track(s).track.pieces[0].kind {
        Kind::Path { points, .. } => points[i],
        _ => panic!(),
    };
    let q = point(&s, 1).at;
    assert!(q.distance(DVec3::new(50.0, -20.0, 10.0)) < 1.6, "{q}");
    assert_eq!(track(&s).point, Some(1));
    // By its arrow, straight up.
    let foot = DVec3::new(q.x - 40.0, q.y - 20.0, 25.0);
    let up = spot(foot + DVec3::Z) - spot(foot);
    let grip = spot(foot) + up.normalize() * 30.0;
    let s = app.drag(grip, grip + up * 20.0);
    let r = point(&s, 1).at;
    assert!((r.z - 30.0).abs() < 1.6 && (r.x, r.y) == (q.x, q.y), "{r}");
    let s = app.track(E::AddPoint { piece: 1, index: 1 });
    assert_eq!(track(&s).point, Some(2));
    // The start moves, and the rest stays.
    let was = track(&s).track.pieces[0].at + point(&s, 3).at;
    let s = app.track(E::SetPoint { piece: 1, index: 0, at: DVec3::new(-10.0, 5.0, 0.0), tilt: Some(12.0) });
    assert!((track(&s).track.pieces[0].at + point(&s, 3).at).distance(was) < 1e-9);
    assert_eq!(point(&s, 0).tilt, Some(12.0));
    app.track(E::Pick { pieces: vec![1], end: None, point: Some(2), extend: false });
    app.shot("track-points");
}

#[test]
fn a_coaster_with_supports_and_saved_things() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.track(E::Open { step: None });
    app.system(System::Coaster);
    let p = |x: f64, y: f64, z: f64| Point { at: DVec3::new(x, y, z), tilt: None };
    let points = vec![p(0.0, 0.0, 20.0), p(150.0, 0.0, 90.0), p(270.0, 110.0, 110.0), p(150.0, 230.0, 60.0), p(0.0, 230.0, 30.0), p(-110.0, 115.0, 20.0)];
    let t = app.put(Kind::Path { points, closed: true });
    assert!(t.open.is_empty() && t.problem.is_none(), "{:?}", t.problem);
    app.track(E::FitVehicle);
    let s = app.settle();
    let supports = |s: &State| track(s).track.slots.iter().filter(|s| matches!(s, Some(Slot::Support(..)))).count();
    let n = supports(&s);
    assert!(n >= 8);
    app.shot("track-coaster");
    // Moved and taken away by hand.
    app.track(E::MovePost { piece: 1, index: 2, shift: 12.0, off: false });
    let s = app.track(E::MovePost { piece: 1, index: 3, shift: 0.0, off: true });
    assert_eq!(supports(&s), n - 1);
    let s = app.track(E::ResetPosts);
    assert_eq!(supports(&s), n);

    // Saved as a system, and used in a new design.
    let mut f = track(&s).track.fields.clone();
    f.gauge = 14.0;
    app.track(E::Fields { fields: f });
    let s = app.track(E::SaveSystem { name: "Mini".into(), replace: false });
    assert_eq!(track(&s).systems, ["Mini"]);
    let s = app.track(E::SaveSystem { name: "Mini".into(), replace: false });
    assert!(s.warning.unwrap().contains("already"));
    app.act(Command::New);
    // A piece made from a body, with a third end.
    let body = app.add(Shape::Box, Some(at(0.0, 0.0, 0.0)), 1);
    app.track(E::Open { step: None });
    let s = app.track(E::System { system: None, name: Some("Mini".into()) });
    assert_eq!((track(&s).track.fields.gauge, track(&s).track.system.as_str()), (14.0, "Mini"));
    let s = app.track(E::MakeShape { name: "Tower".into(), body });
    let t = track(&s);
    assert_eq!((t.pieces.len(), t.track.shapes.len()), (1, 1));
    assert!(t.track.shapes[0].mesh.is_empty(), "triangles are not for the interface");
    assert!(t.problem.is_none(), "{:?}", t.problem);
    let mut ports = t.track.shapes[0].ports.clone();
    ports[1].pos.z = 10.0;
    app.track(E::SetShape { name: "Tower".into(), ports });
    app.put(units(0.5));
    app.shot("track-own");
    app.track(E::SaveShape { name: "Tower".into() });
    app.act(Command::New);
    app.track(E::Open { step: None });
    let s = app.track(E::LoadShape { name: "Tower".into() });
    assert_eq!((track(&s).pieces.len(), track(&s).library.len()), (1, 1));
    let s = app.track(E::DropShape { name: "Tower".into() });
    assert!(track(&s).library.is_empty() && track(&s).pieces.len() == 1);
}

#[test]
fn nothing_impossible_gets_in() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.track(E::Open { step: None });
    let t = app.put(units(1.0));
    let mut f = t.track.fields.clone();
    f.radius = 2.0;
    let s = app.track(E::Fields { fields: f });
    assert!(s.warning.is_some() && track(&s).track.fields == t.track.fields);
    let s = app.track(E::Own { pieces: vec![1], field: Some("gauge".into()), value: serde_json::json!(500.0) });
    assert!(s.warning.is_some());
    let s = app.track(E::Own { pieces: vec![99], field: None, value: serde_json::Value::Null });
    assert!(s.warning.is_some());
    let s = app.track(E::SaveSystem { name: "../x".into(), replace: false });
    assert!(s.warning.is_some() && track(&s).systems.is_empty());
    // Undoing the first piece keeps the mode open.
    let s = app.act(Command::Undo);
    assert!(track(&s).pieces.is_empty() && s.steps.is_empty());
}

fn spot(p: DVec3) -> Vec2 {
    let p = p.as_vec3();
    at(p.x, p.y, p.z)
}

/// The panels send these words. A typo on either side shows up here.
#[test]
fn the_panels_are_understood() {
    let actions = [
        r#"{"do":"open","step":null}"#,
        r#"{"do":"add","kind":{"type":"straight","length":{"units":1},"rise":0}}"#,
        r#"{"do":"add","kind":{"type":"curve","left":true,"rise":0}}"#,
        r#"{"do":"add","kind":{"type":"helix","left":true,"turns":1,"rise":55}}"#,
        r#"{"do":"add","kind":{"type":"junction","fork":"y","length":{"mm":150},"switch":true}}"#,
        r#"{"do":"add","kind":{"type":"crossing","length":{"units":1},"angle":90}}"#,
        r#"{"do":"add","kind":{"type":"bridge","length":{"units":4},"height":60}}"#,
        r#"{"do":"add","kind":{"type":"station","length":{"units":1},"sides":"both","platform":28}}"#,
        r#"{"do":"add","kind":{"type":"buffer","length":{"units":0.5}}}"#,
        r#"{"do":"add","kind":{"type":"loop","radius":45,"shift":34}}"#,
        r#"{"do":"add","kind":{"type":"corkscrew","length":{"units":2},"radius":25,"left":true}}"#,
        r#"{"do":"add","kind":{"type":"path","closed":false,"points":[{"at":[0,0,0],"tilt":null},{"at":[90,0,0],"tilt":3}]}}"#,
        r#"{"do":"add","kind":{"type":"link","to":[1,0]}}"#,
        r#"{"do":"add","kind":{"type":"own","shape":"Tower"}}"#,
        r#"{"do":"system","system":"boxCoaster","name":null}"#,
        r#"{"do":"system","system":"woodenCoaster","name":null}"#,
        r#"{"do":"own","pieces":[1],"field":"ends","value":["tab",null]}"#,
        r#"{"do":"own","pieces":[1],"field":null,"value":null}"#,
        r#"{"do":"supports","supports":{"on":true,"every":90,"size":7,"plate":0,"color":0}}"#,
        r#"{"do":"vehicle","vehicle":{"on":true,"length":50,"width":30,"height":30,"base":20,"color":1}}"#,
        r#"{"do":"options","bed":256,"numbers":true}"#,
        r#"{"do":"sketches","profile":null,"tab":3}"#,
        r#"{"do":"place","piece":1,"at":[1,2,3],"yaw":90}"#,
        r#"{"do":"closeGap","bent":false}"#,
        r#"{"do":"setPoint","piece":1,"index":0,"at":[1,2,3],"tilt":null}"#,
        r#"{"do":"addPoint","piece":1,"index":0}"#,
        r#"{"do":"movePost","piece":1,"index":0,"shift":2,"off":false}"#,
        r#"{"do":"resetPosts"}"#,
        r#"{"do":"fitVehicle"}"#,
        r#"{"do":"makeShape","name":"Tower","body":[1,0]}"#,
        r#"{"do":"setShape","name":"Tower","ports":[{"pos":[0,0,0],"yaw":180}]}"#,
        r#"{"do":"pick","pieces":[1],"extend":false}"#,
        r#"{"do":"pick","pieces":[1],"point":2,"extend":false}"#,
    ];
    for a in actions {
        let all = format!(r#"{{"type":"track","action":{a},"gesture":0}}"#);
        serde_json::from_str::<Command>(&all).unwrap_or_else(|e| panic!("{a}: {e}"));
    }
    // And the names of fields that the panels read.
    let f = serde_json::to_value(System::Model.fields()).unwrap();
    let mut keys: Vec<&str> = f.as_object().unwrap().keys().map(|k| k.as_str()).collect();
    keys.sort();
    let mut want = ["section", "gauge", "width", "height", "rail", "lanes", "spacing", "connector", "play", "radius", "angle", "autoBank", "bank", "ties", "tieWidth", "ballast", "colors", "tabLong", "tabWide", "tabNeck", "tabThick", "groove"];
    want.sort();
    assert_eq!(keys, want);
}

#[test]
fn a_gap_is_never_inside_one_piece() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.track(E::Open { step: None });
    let t = app.put(Kind::Junction { fork: Fork::Right, length: Len::Units(1.0), switch: true });
    assert_eq!((t.open.len(), t.gap), (3, None));
    assert!(app.track(E::CloseGap { bent: true }).warning.is_some());
}
