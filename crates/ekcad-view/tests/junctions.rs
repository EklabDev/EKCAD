//! Lanes, junctions, rides and handles, driven as the interface does it.
#[path = "common/app.rs"]
mod app;
use app::*;
use ekcad_core::grips::{Knob, grips};
use ekcad_core::track::*;
use ekcad_view::camera::Camera;
use ekcad_view::engine::{Command, Phase, State, TrackEdit as E, TrackState};
use glam::{DVec3, Vec2};
use serde_json::json;

fn track(s: &State) -> TrackState {
    s.track.clone().expect("Track mode is open")
}
fn units(u: f64) -> Kind {
    Kind::Straight { length: Len::Units(u), rise: 0.0 }
}
fn spot(p: DVec3) -> Vec2 {
    let p = p.as_vec3();
    at(p.x, p.y, p.z)
}
fn out(p: DVec3, dir: DVec3, points: f64) -> Vec2 {
    spot(p + dir * points * Camera::default().mm_per_point(p.as_vec3(), SIZE) as f64)
}

impl App {
    fn track(&mut self, action: E) -> TrackState {
        let s = self.act(Command::Track { action, gesture: 0 });
        assert!(s.warning.is_none(), "{:?}", s.warning);
        track(&s)
    }
    fn put(&mut self, kind: Kind) -> TrackState {
        self.track(E::Add { kind, own: Default::default() })
    }
    fn open(&mut self, system: System) {
        self.track(E::Open { step: None });
        self.track(E::System { system: Some(system), name: None });
    }
    fn pick(&mut self, piece: u32, point: Option<usize>) -> TrackState {
        self.track(E::Pick { pieces: vec![piece], end: None, point, extend: false })
    }
    /// Where a handle of a piece is on screen.
    fn grip(&self, t: &TrackState, piece: u32, knob: Knob) -> Vec2 {
        let g = grips(&t.track, &t.track.solve(), piece).into_iter().find(|g| g.knob == knob).expect("no such handle");
        out(g.at, g.dir, if knob == Knob::Length { 48.0 } else { 34.0 })
    }
}

#[test]
fn both_lanes_go_on_by_their_arrows() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.open(System::Train);
    let two = || serde_json::Map::from_iter([("lanes".to_string(), json!(2))]);
    let t = app.track(E::Add { kind: units(0.5), own: two() });
    assert_eq!(t.open.len(), 4, "an arrow for each lane at both ends");
    app.home();
    app.shot("lanes");
    // The other lane, by a click on its arrow.
    let solved = t.track.solve();
    for lane in [End(1, 1), End(1, 3)] {
        let p = solved.port(lane).unwrap();
        let s = app.click(out(p.pos + DVec3::Z * 6.0, p.dir(), 12.0), false);
        assert_eq!(track(&s).end, Some(lane));
        app.put(units(0.25));
    }
    let t = track(&app.last);
    assert_eq!((t.pieces.len(), t.open.len()), (3, 4));
    app.shot("lanes-on");
}

#[test]
fn handles_change_pieces() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.open(System::Train);
    let t = app.put(Kind::Straight { length: Len::Mm(60.0), rise: 0.0 });
    app.home();
    app.shot("handles");
    let from = app.grip(&t, 1, Knob::Length);
    app.point(Phase::Hover, from, false);
    let tag = track(&app.settle()).tag.expect("a value beside the handle");
    assert_eq!(tag.text, "Length 60 mm");
    // Pulled 40 mm further, it is the next eighth of a piece.
    let s = app.drag(from, from + spot(DVec3::X * 100.0) - spot(DVec3::X * 60.0));
    let t = track(&s);
    let Kind::Straight { length: Len::Units(u), .. } = t.track.pieces[0].kind else { panic!("{:?}", t.track.pieces[0].kind) };
    assert!((u * t.track.unit - 100.0).abs() <= t.track.unit / 16.0 + 1.0, "{u}");
    // Up, in one step to undo.
    let from = app.grip(&t, 1, Knob::Rise);
    let far = u * t.track.unit;
    let s = app.drag(from, from + spot(DVec3::new(far, 0.0, 30.0)) - spot(DVec3::X * far));
    let Kind::Straight { rise, .. } = track(&s).track.pieces[0].kind else { panic!() };
    assert!((rise - 30.0).abs() <= 1.5, "{rise}");
    let t = track(&app.act(Command::Undo));
    assert!(matches!(t.track.pieces[0].kind, Kind::Straight { rise: 0.0, .. }));

    // The radius and angle of a curve belong to that piece alone.
    app.act(Command::New);
    app.open(System::Coaster);
    app.put(Kind::Curve { left: true, rise: 0.0 });
    app.home();
    let t = track(&app.settle());
    let from = app.grip(&t, 1, Knob::Angle);
    app.shot("handles-before");
    // The way the end goes when the angle grows.
    let g = grips(&t.track, &t.track.solve(), 1).into_iter().find(|g| g.knob == Knob::Angle).unwrap();
    let s = app.drag(from, from + spot(g.at + g.dir * 25.0) - spot(g.at));
    let t = track(&s);
    assert!(t.track.pieces[0].own.contains_key("angle"), "{:?}", t.track.pieces[0]);
    assert!(t.pieces[0].fields.angle > t.track.fields.angle);
    app.shot("handles-curve");
}

#[test]
fn a_junction_by_hand() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.open(System::Train);
    app.put(Kind::Junction { fork: Fork::Left, length: Len::Mm(150.0), switch: true });
    app.put(units(0.25));
    app.pick(1, None);
    let t = app.track(E::ByHand { piece: 1 });
    assert_eq!(t.open.len(), 3);
    app.home();
    app.shot("by-hand");
    // Its second way out is dragged somewhere else.
    let ways = |t: &TrackState| match &t.track.pieces[0].kind {
        Kind::Ways { ways, .. } => ways.clone(),
        k => panic!("{k:?}"),
    };
    let end = ways(&t)[1].stops[1];
    let s = app.drag(spot(end.at.extend(0.0)), spot(DVec3::new(end.at.x + 10.0, end.at.y + 20.0, 0.0)));
    let now = ways(&track(&s))[1].stops[1];
    assert!(now.at.distance(end.at + glam::DVec2::new(10.0, 20.0)) < 1.6, "{now:?}");
    assert_eq!(track(&s).point, Some(2));
    // Turned by its handle.
    let y = now.yaw.to_radians();
    let from = out(now.at.extend(0.0), DVec3::new(y.cos(), y.sin(), 0.0), 44.0);
    let s = app.drag(from, spot(DVec3::new(now.at.x, now.at.y + 40.0, 0.0)));
    assert!((ways(&track(&s))[1].stops[1].yaw - 90.0).abs() < 0.01, "{:?}", ways(&track(&s)));
    // From one end to another, with Shift.
    let straight_on = ways(&track(&s))[0].stops[1].at;
    let s = app.click(spot(straight_on.extend(0.0)), true);
    assert_eq!(ways(&track(&s)).len(), 3, "{:?}", s.warning);
    // One more end, and one less.
    let t = app.track(E::Branch { piece: 1, from: 0 });
    assert_eq!(ways(&t).len(), 4);
    app.shot("by-hand-more");
    let t = app.track(E::RemovePoint { piece: 1, index: t.point.unwrap() });
    assert_eq!(ways(&t).len(), 3);
    // What was attached at the far end is still there.
    assert!(t.pieces[1].attached && t.problem.is_none(), "{:?}", t.problem);
}

#[test]
fn points_are_added_in_the_view() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.open(System::Coaster);
    let p = |x: f64, y: f64, z: f64| Point { at: DVec3::new(x, y, z), tilt: None };
    app.put(Kind::Path { points: vec![p(0.0, 0.0, 0.0), p(80.0, 0.0, 0.0)], closed: false });
    app.track(E::Place { piece: 1, at: DVec3::new(-40.0, 0.0, 20.0), yaw: 0.0 });
    app.pick(1, None);
    app.home();
    let middle = DVec3::new(0.0, 0.0, 20.0);
    let s = app.drag(spot(middle), spot(middle + DVec3::Y * 25.0));
    let points = |s: &State| match &track(s).track.pieces[0].kind {
        Kind::Path { points, .. } => points.clone(),
        _ => panic!(),
    };
    let q = points(&s);
    assert!(q.len() == 3 && q[1].at.distance(DVec3::new(40.0, 25.0, 0.0)) < 1.6, "{q:?}");
    assert_eq!(track(&s).point, Some(1));
    app.shot("point-added");
    // Adding and moving it is one step.
    assert_eq!(points(&app.act(Command::Undo)).len(), 2);
}

#[test]
fn a_ride_is_built_piece_by_piece() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.open(System::Coaster);
    app.put(units(1.0));
    let up = || Kind::Ride { go: Go::Straight, length: Len::Units(1.0), slope: [0.0, 35.0] };
    let t = app.track(E::Plan { kind: Some(up()), own: Default::default() });
    assert!(t.blocked.is_none() && t.pieces.len() == 1);
    app.act(Command::Fit);
    app.shot("ghost");
    let own = serde_json::Map::from_iter([("tilt".to_string(), json!([null, 20.0]))]);
    let t = app.track(E::Add { kind: up(), own });
    assert_eq!((t.slope, t.lean), (35.0, 20.0));
    // A station cannot go on a slope.
    let t = app.track(E::Plan { kind: Some(Kind::Station { length: Len::Units(1.0), sides: Sides::Left, platform: 20.0 }), own: Default::default() });
    assert!(t.blocked.unwrap().contains("level"));
    let t = app.track(E::Plan { kind: None, own: Default::default() });
    assert!(t.blocked.is_none());
    app.put(Kind::Ride { go: Go::Left, length: Len::Units(1.0), slope: [0.0, 0.0] });
    // Taken down again, building goes on from there.
    let t = app.track(E::Remove { pieces: vec![3] });
    assert_eq!((t.end, t.slope), (Some(End(2, 1)), 35.0));
}

#[test]
fn turntable_yard_and_systems() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    app.open(System::Train);
    let t = app.put(units(0.5));
    assert_eq!(t.usual.len(), 11);
    let table = t.usual.iter().find(|k| matches!(k, Kind::Turntable { .. })).unwrap().clone();
    let t = app.put(table);
    assert_eq!((t.open.len(), t.problem.clone()), (4, None));
    app.shot("turntable");
    app.pick(2, None);
    let t = app.track(E::SetKind { piece: 2, kind: Kind::Turntable { length: Len::Mm(230.0), ways: vec![0.0, 90.0], facing: 2 } });
    assert_eq!(t.open.len(), 3);
    app.act(Command::New);
    app.open(System::Train);
    let t = app.track(E::Yard { count: 3 });
    assert_eq!((t.pieces.len(), t.open.len(), t.problem), (7, 1, None));
    app.shot("yard");

    // A system is changed, saved, saved over, renamed and tried out.
    let mut f = t.track.fields.clone();
    (f.tab_long, f.tab_wide, f.tab_neck) = (12.0, 9.0, 5.0);
    let t = app.track(E::Fields { fields: f.clone() });
    let far = t.drawing.tab.iter().flatten().map(|p| p.x).fold(0.0, f64::max);
    assert!((far - 12.0).abs() < 0.1 && !t.drawing.hole.is_empty() && !t.drawing.section.is_empty(), "{far}");
    app.track(E::SaveSystem { name: "Mine".into(), replace: false });
    f.gauge -= 2.0;
    app.track(E::Fields { fields: f.clone() });
    app.track(E::SaveSystem { name: "Mine".into(), replace: true });
    let t = app.track(E::RenameSystem { name: "Mine".into(), to: "My track".into() });
    assert_eq!((t.systems, t.track.system.as_str()), (vec!["My track".to_string()], "My track"));
    let t = app.track(E::TestPair);
    assert_eq!((t.pieces.len(), t.track.fields.tab_long, t.others.len()), (2, 12.0, 2));
    assert!(t.problem.is_none());
    app.act(Command::New);
    app.track(E::Open { step: None });
    let t = app.track(E::System { system: None, name: Some("My track".into()) });
    assert_eq!(t.track.fields, f);
}

#[test]
fn the_panels_are_understood() {
    let actions = [
        r#"{"do":"add","kind":{"type":"ride","go":"left","length":{"units":1},"slope":[0,25]},"own":{"tilt":[null,20]}}"#,
        r#"{"do":"plan","kind":null}"#,
        r#"{"do":"add","kind":{"type":"form","form":"crossCurves","left":true,"length":{"units":1},"gap":50,"count":3,"stops":false,"switch":false}}"#,
        r#"{"do":"setKind","piece":1,"kind":{"type":"ways","name":"Mine","switch":false,"ways":[{"stops":[{"at":[0,0],"yaw":0},{"at":[90,0],"yaw":0}],"buffer":true}]}}"#,
        r#"{"do":"setKind","piece":1,"kind":{"type":"turntable","length":{"mm":200},"ways":[0,45],"facing":1}}"#,
        r#"{"do":"yard","count":3}"#,
        r#"{"do":"byHand","piece":1}"#,
        r#"{"do":"link","piece":1,"from":0,"to":2}"#,
        r#"{"do":"branch","piece":1,"from":0}"#,
        r#"{"do":"saveSystem","name":"a","replace":true}"#,
        r#"{"do":"renameSystem","name":"a","to":"b"}"#,
        r#"{"do":"testPair"}"#,
    ];
    for a in actions {
        serde_json::from_str::<Command>(&format!(r#"{{"type":"track","action":{a},"gesture":0}}"#)).unwrap_or_else(|e| panic!("{a}: {e}"));
    }
    for f in ["threeWay", "siding", "fan", "crossover", "scissors", "crossCurves", "triangle", "delta", "turningLoop", "shift"] {
        serde_json::from_value::<Form>(json!(f)).unwrap();
    }
}
