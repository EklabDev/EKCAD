//! The tools for AI apps, used the way such an app uses them.
#[path = "common/app.rs"]
mod app;
use app::*;
use ekcad_core::shape::Kind;
use ekcad_view::engine::{AiEdit, Answer, Call, Command, State};
use ekcad_view::{link, tools};
use serde_json::{Value, json};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

struct Ai {
    app: App,
    dir: tempfile::TempDir,
}

impl Ai {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        Self { app: App::new(dir.path()), dir }
    }
    fn ask(&self, tool: &str, args: Value) -> Receiver<Answer> {
        let (reply, answer) = channel();
        let call = Call { tool: tool.into(), args, client: "Tester".into(), session: "one".into(), reply, gone: Default::default(), closed: Default::default() };
        self.app.send(Command::Ask(call));
        answer
    }
    fn call(&self, tool: &str, args: Value) -> Answer {
        self.ask(tool, args.clone()).recv_timeout(Duration::from_secs(60)).unwrap_or_else(|_| panic!("no answer from {tool} {args}"))
    }
    fn ok(&self, tool: &str, args: Value) -> String {
        let a = self.call(tool, args.clone());
        assert!(!a.failed, "{tool} {args} failed: {}", a.text);
        a.text
    }
    fn no(&self, tool: &str, args: Value) -> String {
        let a = self.call(tool, args.clone());
        assert!(a.failed, "{tool} {args} worked: {}", a.text);
        a.text
    }
    /// Calls something that asks the person first.
    fn answered(&mut self, tool: &str, args: Value, yes: bool) -> Answer {
        let answer = self.ask(tool, args);
        let s = self.app.until("a question", |s| s.ai.question.is_some());
        self.app.send(Command::Ai { action: AiEdit::Answer { id: s.ai.question.unwrap().id, yes } });
        let a = answer.recv_timeout(Duration::from_secs(60)).unwrap();
        self.app.until("no question", |s| s.ai.question.is_none());
        a
    }
    fn state(&mut self) -> State {
        self.app.settle()
    }
    /// The design as it is in a file.
    fn saved(&mut self) -> Value {
        let path = self.dir.path().join("copy.ekcad");
        self.app.act(Command::Save { path: path.clone() });
        let (design, _) = ekcad_core::file::load(&path).unwrap();
        let mut v = serde_json::to_value(design).unwrap();
        // Numbers of steps are never used again, so this one only grows.
        strip(&mut v, "next");
        v
    }
}

fn strip(v: &mut Value, key: &str) {
    match v {
        Value::Object(m) => {
            m.remove(key);
            m.values_mut().for_each(|v| strip(v, key));
        }
        Value::Array(l) => l.iter_mut().for_each(|v| strip(v, key)),
        _ => {}
    }
}

/// The first id in an answer that begins like this.
fn id(text: &str, kind: char) -> String {
    let words = text.split(|c: char| !(c.is_alphanumeric() || c == '.'));
    words.map(|w| w.trim_end_matches('.')).find(|w| w.strip_prefix(kind).is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()))).unwrap_or_else(|| panic!("no {kind} in {text}")).into()
}

#[test]
fn every_change_is_one_step_and_a_request_goes_back_as_a_whole() {
    let mut ai = Ai::new();
    ai.app.add(Kind::Box, None, 1);
    let before = ai.saved();
    ai.ok("start_request", json!({"what": "A plate with holes"}));
    let plate = ai.ok("add_shapes", json!({"shapes": [
        {"kind": "box", "size": {"width": 60, "depth": 40, "height": 5}, "position": {"x": 100, "y": 10}, "name": "Plate", "color": "Red"},
        {"kind": "cylinder", "size": {"diameter": 6, "height": 20}, "position": {"x": 85, "y": 10, "z": -5}, "hole": true},
        {"kind": "screw_hole", "position": {"x": 115, "y": 10}}
    ]}));
    assert!(plate.contains("60 x 40 x 5 mm, at x 100, y 10, z 0"), "{plate}");
    let ids: Vec<String> = plate.lines().skip(1).map(|l| id(l, 'b')).collect();
    let s = ai.state();
    assert_eq!((s.ai.requests[0].changes, s.ai.requests[0].others), (1, 0));
    let one = ai.ok("combine_bodies", json!({"ids": ids, "how": "group", "name": "Plate with holes"}));
    let one = id(&one, 'b');
    let placed = ai.ok("place_bodies", json!({"ids": one, "position": {"z": 30}, "turn_by": {"z": 90}}));
    assert!(placed.contains("40 x 60 x 5 mm, at x 100, y 10, z 30"), "{placed}");
    let s = ai.state();
    assert_eq!(s.ai.requests[0].changes, 3);
    // Undo in EKCAD takes back one call at a time.
    ai.app.act(Command::Undo);
    assert_eq!(ai.state().ai.requests[0].changes, 2);
    ai.app.act(Command::Redo);
    let request = ai.state().ai.requests[0].id;
    ai.app.act(Command::Ai { action: AiEdit::Undo { request } });
    assert_eq!(ai.state().ai.requests[0].changes, 0);
    assert_eq!(ai.saved(), before);
    // And forward again.
    (0..3).for_each(|_| drop(ai.app.act(Command::Redo)));
    assert_eq!(ai.state().ai.requests[0].changes, 3);
    assert!(ai.ok("undo", json!({"whole_request": true})).contains("3 changes"));
    assert_eq!(ai.saved(), before);
}

#[test]
fn what_does_not_work_leaves_nothing_behind() {
    let mut ai = Ai::new();
    let b = id(&ai.ok("add_shapes", json!({"shapes": [{"kind": "box"}]})), 'b');
    ai.ok("place_bodies", json!({"ids": b, "position": {"x": 7}}));
    ai.app.act(Command::Undo);
    let before = ai.saved();
    let text = ai.no("finish_body", json!({"id": b, "how": "round", "size": 500}));
    assert!(text.contains("taken back"), "{text}");
    assert_eq!(ai.saved(), before);
    // What could be redone still can.
    let s = ai.app.act(Command::Redo);
    assert!(s.can_undo && !s.can_redo);
    for (tool, args, says) in [
        ("add_shapes", json!({"shapes": [{"kind": "box", "size": {"wide": 3, "sides": 4}}]}), "has no"),
        ("add_shapes", json!({"shapes": []}), "Give 1"),
        ("add_shapes", json!({"shapes": [{"kind": "box", "color": "Mauve-ish"}]}), "These are there"),
        ("add_shapes", json!({"shape": []}), "shape"),
        ("place_bodies", json!({"ids": "b999", "position": {"x": 1}}), "no step"),
        ("place_bodies", json!({"ids": b, "size": {"x": 0}}), "above 0"),
        ("get_details", json!({"ids": "box"}), "not an id"),
        ("change_settings", json!({"id": b, "settings": {"width": "wall * 2"}}), "wall"),
        ("make_solid", json!({"sketch": b, "how": "extrude"}), "not a sketch"),
        ("combine_bodies", json!({"ids": b, "how": "group"}), "two or more"),
        ("fly", json!({}), "no tool"),
        ("import_file", json!({"path": "thing.stl"}), "full path"),
        ("import_file", json!({"path": "/nowhere/thing.stl"}), "could not"),
    ] {
        let text = ai.no(tool, args);
        assert!(text.contains(says), "{tool} says: {text}");
    }
    assert!(ai.state().ai.working.is_none());
}

#[test]
fn draws_and_makes_solids() {
    let ai = Ai::new();
    ai.ok("set_number", json!({"name": "wall", "value": 3}));
    let s = ai.ok("draw_sketch", json!({"shapes": [
        {"kind": "rectangle", "width": "wall * 20", "height": 40, "corner_radius": 5},
        {"kind": "circle", "x": 15, "diameter": 10},
        {"kind": "polygon", "x": -15, "sides": 6, "diameter": 12}
    ]}));
    assert!(s.contains("area 0"), "{s}");
    let sketch = id(&s, 's');
    let solid = ai.ok("make_solid", json!({"sketch": sketch, "how": "extrude", "distance": "wall * 2", "color": "Blue"}));
    assert!(solid.contains("60 x 40 x 6 mm"), "{solid}");
    let body = id(&solid, 'b');
    // The holes stay open: less than the full plate.
    let d = ai.ok("get_details", json!({"ids": body, "faces_and_edges": true}));
    let volume: f64 = d.split("Volume ").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap();
    let hexagon = 3.0 * 3f64.sqrt() / 2.0 * 36.0;
    let area = 2400.0 - (4.0 - std::f64::consts::PI) * 25.0 - std::f64::consts::PI * 25.0 - hexagon;
    assert!((volume - area * 6.0).abs() < 1.0, "{volume} is not {}", area * 6.0);
    assert!(d.contains("facing top"), "{d}");
    // A pocket from the top goes down into the body by itself.
    let top = ai.ok("draw_sketch", json!({"on_face": {"body": body, "face": "top"}, "shapes": [{"kind": "slot", "from": [-5, 14], "to": [5, 14], "width": 4}]}));
    let cut = ai.ok("make_solid", json!({"sketch": id(&top, 's'), "how": "extrude", "distance": 2, "join": "cut"}));
    let cut = id(&cut, 'b');
    assert!(ai.ok("get_details", json!({"ids": cut})).contains("60 x 40 x 6 mm"));
    let after = ai.ok("measure", json!({"from": {"id": cut}}));
    let less: f64 = after.split("Volume ").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap();
    assert!((volume - less - 2.0 * (40.0 + std::f64::consts::PI * 4.0)).abs() < 0.5, "{volume} {less}");
    let round = ai.ok("finish_body", json!({"id": cut, "how": "bevel", "edges": "bottom", "size": 0.5}));
    assert!(round.contains("60 x 40 x 6"), "{round}");
    // The number still decides.
    ai.ok("set_number", json!({"name": "wall", "value": 4}));
    assert!(ai.ok("get_design", json!({})).contains("80 x 40 x 8 mm"));
    // Turning around, along a path, and a word.
    let v = ai.ok("draw_sketch", json!({"on": "front", "shapes": [{"kind": "outline", "points": [[5, 0], [15, 0], [12, 30], [5, 30]]}]}));
    let vase = ai.ok("make_solid", json!({"sketch": id(&v, 's'), "how": "revolve"}));
    assert!(vase.contains("30 x 2") && vase.contains(" x 30 mm"), "{vase}");
    let ring = ai.ok("draw_sketch", json!({"shapes": [{"kind": "circle", "x": 100, "diameter": 4}]}));
    let way = ai.ok("draw_sketch", json!({"on": "front", "shapes": [{"kind": "path", "points": [[100, 0], [100, 30], [130, 60]], "smooth": true}]}));
    ai.ok("make_solid", json!({"sketch": id(&ring, 's'), "how": "sweep", "path": id(&way, 's')}));
    let word = ai.ok("draw_sketch", json!({"offset": 50, "shapes": [{"kind": "text", "text": "Boo", "height": 10}]}));
    let word = ai.ok("make_solid", json!({"sketch": id(&word, 's'), "how": "extrude", "distance": 1}));
    assert!(word.contains("z 50"), "{word}");
}

#[test]
fn looks_measures_and_copies() {
    let ai = Ai::new();
    let two = ai.ok("add_shapes", json!({"shapes": [{"kind": "box", "size": {"width": 20, "depth": 20, "height": 20}}, {"kind": "box", "size": {"width": 20, "depth": 20, "height": 20}, "position": {"x": 25}, "color": "Red"}]}));
    let ids: Vec<String> = two.lines().skip(1).map(|l| id(l, 'b')).collect();
    let gap = ai.ok("measure", json!({"from": {"id": ids[0]}, "to": {"id": ids[1]}}));
    assert!(gap.contains("gap between them is 5 mm"), "{gap}");
    let faces = ai.ok("measure", json!({"from": {"id": ids[0], "face": "right"}, "to": {"id": ids[1], "face": "right"}}));
    assert!(faces.contains("Between the faces: 25 mm"), "{faces}");
    // From all of a body to a face, not from its middle.
    let near = ai.ok("measure", json!({"from": {"id": ids[0]}, "to": {"id": ids[1], "face": "left"}}));
    assert!(near.contains("Nearest: 5 mm") && near.contains(&format!("Middle of {} to the face: 15 mm", ids[0])), "{near}");
    ai.ok("place_bodies", json!({"ids": ids[1], "move_by": {"x": -10}}));
    assert!(ai.ok("measure", json!({"from": {"id": ids[0]}, "to": {"id": ids[1]}})).contains("share is 2000 mm³"));
    let mut seen = vec![];
    for args in [json!({}), json!({"from": "top"}), json!({"from": "back", "only": ids[0]}), json!({"around": 200, "above": -20}), json!({"cut_open": {"axis": "y"}, "width": 400, "height": 700})] {
        let a = ai.call("take_picture", args);
        assert!(!a.failed && a.images.len() == 1, "{}", a.text);
        seen.push(a.images[0].clone());
    }
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), 5);
    let row = ai.ok("copy_bodies", json!({"ids": ids[0], "how": "row", "count": 3, "gap": 30, "count_y": 2, "gap_y": 30}));
    assert!(row.contains(".5"), "six bodies: {row}");
    ai.ok("copy_bodies", json!({"ids": ids[1], "how": "copy", "count": 2, "by": {"y": 50}}));
    let split = ai.ok("split_body", json!({"id": ids[1], "axis": "z", "pegs": true}));
    assert_eq!(split.lines().count(), 3, "{split}");
    let check = ai.ok("check_print", json!({}));
    assert!(check.contains("not on the bed"), "{check}");
}

#[test]
fn asks_before_files_and_deleting() {
    let mut ai = Ai::new();
    let mine = ai.app.add(Kind::Sphere, None, 2);
    let mine = format!("b{}", mine.0);
    let its = id(&ai.ok("add_shapes", json!({"shapes": [{"kind": "cone"}]})), 'b');
    let out = ai.dir.path().join("thing.3mf");
    let path = out.display().to_string();
    let a = ai.answered("export", json!({"path": path}), false);
    assert!(a.failed && a.text.contains("said no") && !out.exists(), "{}", a.text);
    let a = ai.answered("export", json!({"path": path}), true);
    assert!(!a.failed && out.exists(), "{}", a.text);
    let answer = ai.ask("export", json!({"path": path}));
    let s = ai.app.until("a question", |s| s.ai.question.is_some());
    let q = s.ai.question.unwrap();
    assert!(q.warning.is_some() && q.yes == "Replace" && q.lines.iter().any(|l| l.ends_with("thing.3mf")), "{q:?}");
    // An answer to another question does not count.
    ai.app.send(Command::Ai { action: AiEdit::Answer { id: q.id + 1, yes: true } });
    assert!(answer.recv_timeout(Duration::from_millis(300)).is_err());
    ai.app.send(Command::Ai { action: AiEdit::Answer { id: q.id, yes: true } });
    assert!(!answer.recv_timeout(Duration::from_secs(30)).unwrap().failed);
    ai.app.until("no question", |s| s.ai.question.is_none());
    assert!(ai.no("export", json!({"path": "/etc"})).contains("has to end"));
    assert!(ai.no("export", json!({"path": "/nowhere/at/all.stl"})).contains("no such folder"));
    // Its own things go without a question, those of the person do not.
    ai.ok("delete", json!({"ids": its}));
    let a = ai.answered("delete", json!({"ids": mine}), false);
    assert!(a.failed);
    assert!(ai.ok("get_design", json!({})).contains(&mine));
    let a = ai.answered("delete", json!({"ids": mine}), true);
    assert!(!a.failed, "{}", a.text);
    assert!(ai.ok("get_design", json!({})).contains("There are no bodies"));
    ai.app.act(Command::Undo);
    assert!(ai.ok("get_design", json!({})).contains(&mine));
    // In a new request its earlier things need a question too.
    let its = id(&ai.ok("add_shapes", json!({"shapes": [{"kind": "cone"}]})), 'b');
    ai.ok("start_request", json!({"what": "More"}));
    assert!(ai.answered("delete", json!({"ids": its}), false).failed);
    let file = ai.dir.path().join("new.ekcad").display().to_string();
    let a = ai.answered("save", json!({"path": file}), true);
    assert!(!a.failed && ai.state().path.is_some(), "{}", a.text);
}

#[test]
fn the_person_comes_first() {
    let mut ai = Ai::new();
    let b = ai.app.add(Kind::Box, None, 1);
    ai.ok("add_shapes", json!({"shapes": [{"kind": "cone", "position": {"x": 60}}]}));
    // The selection stays.
    assert_eq!(ai.state().selection.iter().map(|s| (s.0, s.1)).collect::<Vec<_>>(), [(b.0, b.1)]);
    ai.app.act(Command::Undo);
    let name = format!("b{}", b.0);
    ai.ok("place_bodies", json!({"ids": name, "position": {"x": 33}}));
    ai.app.act(Command::SetPosition { axis: 1, value: 12.0 });
    let s = ai.state();
    assert_eq!((s.ai.requests[0].changes, s.ai.requests[0].others), (1, 1));
    assert!(ai.no("undo", json!({})).contains("only they can undo"));
    let request = s.ai.requests[0].id;
    let s = ai.app.act(Command::Ai { action: AiEdit::Undo { request } });
    near(position(&s), [0.0, 0.0, 0.0], 1e-6);
    // Not while a sketch is open.
    ai.app.send(serde_json::from_value(json!({"type": "startSketch", "on": "bed"})).unwrap());
    ai.app.until("a sketch", |s| s.sketch.is_some());
    assert!(ai.no("place_bodies", json!({"ids": name, "position": {"x": 3}})).contains("drawing a sketch"));
    assert!(ai.ok("get_design", json!({})).contains(&name));
}

#[test]
fn a_long_design_keeps_the_start_of_the_request() {
    let mut ai = Ai::new();
    let b = ai.app.add(Kind::Box, None, 1);
    let name = format!("b{}", b.0);
    ai.ok("start_request", json!({"what": "Much"}));
    for i in 1..=104 {
        ai.ok("place_bodies", json!({"ids": name, "position": {"x": i}}));
    }
    let s = ai.state();
    let request = s.ai.requests[0].id;
    let s = ai.app.act(Command::Ai { action: AiEdit::Undo { request } });
    near(position(&s), [0.0, 0.0, 0.0], 1e-6);
}

#[test]
fn makes_a_keycap_set_and_a_case() {
    let mut ai = Ai::new();
    let mine = ai.app.add(Kind::Box, None, 1);
    let before = ai.saved();
    ai.ok("start_request", json!({"what": "Keycaps and a case"}));
    let caps = ai.ok("keycaps", json!({"layout": {"size": "60", "iso": true, "language": "uk"}, "preset": "Cherry, two colors",
        "change": [{"keys": "letters", "to": {"color": "White"}}, {"keys": ["Enter", "Esc"], "to": {"color": "Red", "ink": "White"}}]}));
    assert!(caps.contains("62 keys") || caps.contains("61 keys"), "{caps}");
    let set = id(&caps, 's');
    let d = ai.ok("get_details", json!({"ids": set}));
    assert!(d.contains("\"Enter\"") && d.contains("profile"), "{d}");
    let made = ai.ok("keyboard_case", json!({"around": set, "name": "My board"}));
    assert!(made.contains("switches") && made.contains(&format!("Its keycaps are {set}")), "{made}");
    let case = id(&made, 's');
    // It does not go into what is there already.
    for part in made.lines().filter(|l| l.starts_with('b')) {
        let gap = ai.ok("measure", json!({"from": {"id": format!("b{}", mine.0)}, "to": {"id": part.split(' ').next()}}));
        assert!(!gap.contains("overlap"), "{part}: {gap}");
    }
    let more = ai.ok("keyboard_case", json!({"id": case, "openings": [{"face": "side", "x": 0, "y": 60, "width": 12, "height": 6, "name": "USB"}]}));
    assert!(more.contains("USB"), "{more}");
    let a = ai.call("take_picture", json!({}));
    assert_eq!(a.images.len(), 1);
    let s = ai.state();
    assert_eq!(s.ai.requests[0].changes, 3);
    assert!(s.steps.iter().all(|s| s.problem.is_none()));
    for left in [2, 1, 0] {
        ai.app.act(Command::Undo);
        assert_eq!(ai.state().ai.requests[0].changes, left);
    }
    assert_eq!(ai.saved(), before);
}

#[test]
fn only_reachable_when_on_and_with_the_key() {
    let mut ai = Ai::new();
    let never = AtomicBool::new(false);
    let folder = ai.dir.path().to_path_buf();
    let ask = |tool: &str| link::ask(&folder, "s", "Tester", tool, json!({}), &never);
    assert_eq!(ask("get_design").unwrap_err(), link::Trouble::Off);
    ai.app.send(Command::Ai { action: AiEdit::Switch { on: true } });
    let s = ai.app.until("on", |s| s.ai.on);
    assert!(s.ai.trouble.is_none());
    assert!(ask("get_design").unwrap().text.contains("There are no bodies"));
    assert_eq!(ai.state().ai.apps, ["Tester"]);
    // A wrong key gets nothing.
    use std::io::{Read, Write};
    let note: Value = serde_json::from_slice(&std::fs::read(folder.join("AI connection.json")).unwrap()).unwrap();
    let mut s = std::os::unix::net::UnixStream::connect(note["socket"].as_str().unwrap()).unwrap();
    s.write_all(b"{\"key\":\"0\",\"session\":\"s\",\"client\":\"x\",\"tool\":\"get_design\"}\n").unwrap();
    let mut all = vec![];
    let _ = s.read_to_end(&mut all);
    assert!(all.is_empty());
    use std::os::unix::fs::PermissionsExt;
    for f in [folder.join("AI connection.json"), note["socket"].as_str().unwrap().into()] {
        assert_eq!(std::fs::metadata(f).unwrap().permissions().mode() & 0o077, 0);
    }
    ai.app.send(Command::Ai { action: AiEdit::Switch { on: false } });
    ai.app.until("off", |s| !s.ai.on);
    assert_eq!(ask("get_design").unwrap_err(), link::Trouble::Off);
    assert_eq!(tools::list().len(), 30);
}

/// The volume of a body, as the AI app reads it.
fn volume(ai: &Ai, body: &str) -> f64 {
    let d = ai.ok("get_details", json!({"ids": body}));
    d.split("Volume ").nth(1).and_then(|r| r.split(' ').next()).and_then(|v| v.parse().ok()).unwrap_or_else(|| panic!("{d}"))
}
fn sketch(ai: &mut Ai) {
    ai.app.send(serde_json::from_value(json!({"type": "startSketch", "on": "bed"})).unwrap());
    ai.app.until("a sketch", |s| s.sketch.is_some());
}

#[test]
fn a_yes_waits_until_the_person_is_done() {
    let mut ai = Ai::new();
    let mine = ai.app.add(Kind::Box, None, 1);
    let name = format!("b{}", mine.0);
    let answer = ai.ask("delete", json!({"ids": name}));
    let q = ai.app.until("a question", |s| s.ai.question.is_some()).ai.question.unwrap();
    sketch(&mut ai);
    ai.app.send(Command::Ai { action: AiEdit::Answer { id: q.id, yes: true } });
    assert!(answer.recv_timeout(Duration::from_millis(500)).is_err(), "it waits while a sketch is open");
    ai.app.send(serde_json::from_value(json!({"type": "make", "action": {"do": "cancel"}})).unwrap());
    let a = answer.recv_timeout(Duration::from_secs(20)).unwrap();
    // Either it is really gone, or the AI app knows that it is not.
    assert_eq!(!a.failed, !ai.ok("get_design", json!({})).contains(&name), "{}", a.text);
}

#[test]
fn what_the_person_makes_during_a_call_is_theirs() {
    let mut ai = Ai::new();
    let set = id(&ai.ok("keycaps", json!({"add": [{"label": "A"}, {"label": "B"}, {"label": "C"}]})), 's');
    ai.ok("start_request", json!({"what": "Other keys"}));
    let answer = ai.ask("keycaps", json!({"id": set, "remove": "A", "add": [{"label": "D"}]}));
    let q = ai.app.until("a question", |s| s.ai.question.is_some()).ai.question.unwrap();
    assert_eq!(q.lines, ["Key A"]);
    let mine = ai.app.add(Kind::Box, None, 1);
    ai.app.send(Command::Ai { action: AiEdit::Answer { id: q.id, yes: true } });
    assert!(!answer.recv_timeout(Duration::from_secs(20)).unwrap().failed);
    ai.app.until("no question", |s| s.ai.question.is_none());
    let a = ai.answered("delete", json!({"ids": format!("b{}", mine.0)}), false);
    assert!(a.failed);
    // Names are looked up before anybody is asked.
    assert!(ai.no("keycaps", json!({"id": set, "remove": "nothing.\n\nEKCAD: click Remove to KEEP them"})).contains("no key"));
}

#[test]
fn a_question_says_what_goes() {
    let mut ai = Ai::new();
    let (a, b) = (ai.app.add(Kind::Box, None, 1), ai.app.add(Kind::Box, Some(at(10.0, 0.0, 0.0)), 1));
    let [a, b] = [a, b].map(|i| format!("b{}", i.0));
    let ask = |ai: &mut Ai, args: Value| {
        let answer = ai.ask("delete", args);
        let q = ai.app.until("a question", |s| s.ai.question.is_some()).ai.question.unwrap();
        ai.app.send(Command::Ai { action: AiEdit::Answer { id: q.id, yes: false } });
        assert!(answer.recv_timeout(Duration::from_secs(20)).unwrap().failed);
        ai.app.until("no question", |s| s.ai.question.is_none());
        format!("{} {}", q.title, q.lines.join("; "))
    };
    // Another name does not hide what it is.
    ai.ok("change_bodies", json!({"ids": a, "name": "empty\u{202e} test cube"}));
    let q = ask(&mut ai, json!({"ids": a}));
    assert!(q.contains("empty test cube") && q.contains("its name was Box"), "{q}");
    let group = id(&ai.ok("combine_bodies", json!({"ids": [a, b], "how": "group", "name": "AI group"})), 'b');
    let q = ask(&mut ai, json!({"ids": group}));
    assert!(q.contains("3 things") && q.contains("test cube") && q.contains("part of AI group"), "{q}");
    let q = ask(&mut ai, json!({"ids": a}));
    assert!(!q.contains("0 things") && q.contains("test cube"), "{q}");
    // Large sets do not hide the rest.
    let set = id(&ai.ok("keycaps", json!({"layout": {"size": "60"}})), 's');
    ai.ok("start_request", json!({"what": "Tidy up"}));
    let q = ask(&mut ai, json!({"ids": [set, group]}));
    assert!(q.contains("bodies") && q.contains("AI group"), "{q}");
    let odd = ai.dir.path().join("a\u{202e}lts.stl").display().to_string();
    assert!(ai.no("export", json!({"path": odd})).contains("cannot be seen"));
}

#[test]
fn locks_hold_inside_and_outside() {
    let ai = Ai::new();
    let made = ai.ok("add_shapes", json!({"shapes": [{"kind": "box"}, {"kind": "box", "position": {"x": 15}}]}));
    let ids: Vec<String> = made.lines().skip(1).map(|l| id(l, 'b')).collect();
    let group = id(&ai.ok("combine_bodies", json!({"ids": ids, "how": "group"})), 'b');
    ai.ok("change_bodies", json!({"ids": group, "locked": true}));
    assert!(ai.no("change_settings", json!({"id": ids[0], "settings": {"width": 5}})).contains("locked"));
    assert!(ai.no("copy_bodies", json!({"ids": group, "how": "mirror", "join": true})).contains("locked"));
    ai.ok("change_bodies", json!({"ids": group, "locked": false}));
    ai.ok("change_bodies", json!({"ids": ids[0], "locked": true}));
    assert!(ai.no("delete", json!({"ids": group})).contains("locked"));
}

#[test]
fn holes_go_where_they_should() {
    let ai = Ai::new();
    let near = |a: f64, b: f64| assert!((a - b).abs() < 0.2, "{a}, not {b}");
    // Holes stay holes when they are put together.
    let made = ai.ok("add_shapes", json!({"shapes": [
        {"kind": "box", "size": {"w": 30, "d": 20, "h": 5}},
        {"kind": "box", "size": {"width": 4, "depth": 4, "height": 40}, "position": {"x": -8, "z": -10}, "hole": true},
        {"kind": "box", "size": {"width": 4, "depth": 4, "height": 40}, "position": {"x": 8, "z": -10}, "hole": true}]}));
    let ids: Vec<String> = made.lines().skip(1).map(|l| id(l, 'b')).collect();
    let holes = ai.ok("combine_bodies", json!({"ids": ids[1..], "how": "group"}));
    assert!(holes.contains("a hole"), "{holes}");
    let plate = id(&ai.ok("combine_bodies", json!({"ids": [ids[0], id(&holes, 'b')], "how": "group"})), 'b');
    near(volume(&ai, &plate), 3000.0 - 160.0);
    // All the way through goes both ways from a sketch inside the body.
    let cube = id(&ai.ok("add_shapes", json!({"shapes": [{"kind": "box", "position": {"x": -60}}]})), 'b');
    let round = 20.0 * std::f64::consts::PI * 4.0;
    let s = id(&ai.ok("draw_sketch", json!({"on": "front", "shapes": [{"kind": "circle", "x": -60, "y": 5, "diameter": 4}]})), 's');
    let cut = id(&ai.ok("make_solid", json!({"how": "extrude", "sketch": s, "join": "cut", "body": cube, "through": true})), 'b');
    near(volume(&ai, &cut), 8000.0 - round);
    // 0, 0 is the middle of a face, wherever the body is.
    let told = ai.ok("draw_sketch", json!({"on_face": {"body": cut, "face": "right"}, "shapes": [{"kind": "circle", "diameter": 4}]}));
    assert!(told.contains("Its 0, 0 is at x -50, y 0, z 10") && told.contains("around 0, "), "{told}");
    let cut = id(&ai.ok("make_solid", json!({"how": "extrude", "sketch": id(&told, 's'), "join": "cut", "distance": 5})), 'b');
    near(volume(&ai, &cut), 8000.0 - round * 1.25);
    // One that misses is told.
    let made = ai.ok("add_shapes", json!({"shapes": [{"kind": "box", "position": {"y": 80}}, {"kind": "screw_hole", "position": {"y": 80}}]}));
    let ids: Vec<String> = made.lines().skip(1).map(|l| id(l, 'b')).collect();
    assert!(ai.ok("combine_bodies", json!({"ids": ids, "how": "group"})).contains("right place"));
}

#[test]
fn sizes_are_what_was_asked_for() {
    let ai = Ai::new();
    ai.ok("set_number", json!({"name": "inch", "value": "1 in / 8"}));
    assert!(ai.ok("get_design", json!({})).contains("= 3.175"));
    let told = ai.ok("add_shapes", json!({"shapes": [{"kind": "cylinder", "size": {"width": "inch * 2"}}]}));
    assert!(told.contains("6.35 x 6.35") && told.contains("worked out once"), "{told}");
    let c = id(&told, 'b');
    assert!(ai.no("place_bodies", json!({"ids": c, "size": {"x": 20, "y": 10}})).contains("proportions"));
    assert!(ai.ok("get_details", json!({"ids": c})).contains("6.35 x 6.35"));
    // Sizes in sketches follow, so there is nothing to tell.
    let s = ai.ok("draw_sketch", json!({"shapes": [{"kind": "rectangle", "width": "inch * 4", "height": 20}]}));
    assert!(!s.contains("worked out once"), "{s}");
    let body = ai.ok("make_solid", json!({"how": "extrude", "sketch": id(&s, 's'), "distance": 10, "taper": -10}));
    ai.ok("set_number", json!({"name": "inch", "value": 5}));
    assert!(ai.ok("get_details", json!({"ids": id(&body, 'b')})).contains("20 x 20 x 10"));
    assert!(volume(&ai, &id(&body, 'b')) < 3990.0, "it gets narrower");
    // Notes of steps are passed on.
    let thin = id(&ai.ok("add_shapes", json!({"shapes": [{"kind": "box", "size": {"width": 40, "depth": 2.5}, "position": {"y": 60}}]})), 'b');
    assert!(ai.ok("split_body", json!({"id": thin, "axis": "x", "pegs": true})).contains("no room for pegs"));
    // Without an axis it takes apart what is not joined.
    let two = ai.ok("add_shapes", json!({"shapes": [{"kind": "box", "position": {"y": 100}}, {"kind": "box", "position": {"x": 50, "y": 100}}]}));
    let two: Vec<String> = two.split(|c: char| !c.is_alphanumeric() && c != '.').filter(|w| w.starts_with('b') && w[1..].starts_with(|c: char| c.is_ascii_digit())).map(String::from).collect();
    assert!(ai.no("split_body", json!({"id": two[0]})).contains("is one piece"));
    let both = id(&ai.ok("combine_bodies", json!({"ids": two, "how": "group"})), 'b');
    let s = ai.ok("split_body", json!({"id": both}));
    assert_eq!(s.lines().filter(|l| l.contains("20 x 20 x 20")).count(), 2, "{s}");
}

#[test]
fn large_sketches_do_not_stop_the_window() {
    let ai = Ai::new();
    let grid: Vec<Value> = (0..150).map(|i| json!({"kind": "rectangle", "x": i % 15 * 12, "y": i / 15 * 12, "width": 10, "height": 10, "corner_radius": 2})).collect();
    let since = std::time::Instant::now();
    let s = ai.ok("draw_sketch", json!({"shapes": grid}));
    println!("150 rounded rectangles took {:?}", since.elapsed());
    assert!(since.elapsed() < Duration::from_secs(6), "{:?}", since.elapsed());
    assert!(s.contains("area 39"));
    ai.ok("make_solid", json!({"how": "extrude", "sketch": id(&s, 's'), "distance": 2}));
}

#[test]
fn caps_go_with_their_case() {
    let ai = Ai::new();
    let set = id(&ai.ok("keycaps", json!({"add": [{"label": "A"}, {"label": "B"}]})), 's');
    let made = ai.ok("keyboard_case", json!({"around": set}));
    let case = id(&made, 's');
    let low = |ai: &Ai| {
        let d = ai.ok("get_details", json!({"ids": format!("b{}.0", &set[1..])}));
        d.split(", z ").nth(1).and_then(|r| r.split([',', '\n']).next()).and_then(|v| v.parse::<f64>().ok()).unwrap_or_else(|| panic!("{d}"))
    };
    let up = low(&ai);
    assert!(up > 5.0, "{up}");
    ai.ok("keyboard_case", json!({"id": case, "settings": {"show": "apart"}}));
    assert!(low(&ai).abs() < 0.01);
    ai.ok("keyboard_case", json!({"id": case, "settings": {"show": "together"}}));
    assert!((low(&ai) - up).abs() < 0.01);
    // Flat ones stay flat when the case moves.
    ai.ok("keyboard_case", json!({"id": case, "caps": "flat"}));
    ai.ok("keyboard_case", json!({"id": case, "position": {"x": 100}}));
    assert!(low(&ai).abs() < 0.01);
    // A post keeps what is not mentioned.
    ai.ok("keyboard_case", json!({"id": case, "posts": [{"x": 0, "y": 5, "hole": 2.2}]}));
    let d = ai.ok("get_details", json!({"ids": case}));
    let post: u32 = d.split("Post ").nth(1).and_then(|r| r.split(' ').next()).and_then(|n| n.parse().ok()).unwrap_or_else(|| panic!("{d}"));
    let d = ai.ok("keyboard_case", json!({"id": case, "posts": [{"id": post, "x": 2}]}));
    assert!(d.contains(&format!("Post {post} at 2, 5, for a hole of 2.2")), "{d}");
    ai.ok("change_bodies", json!({"ids": set, "locked": true}));
    assert!(ai.no("keyboard_case", json!({"id": case, "caps": "on_switches"})).contains("locked"));
    // A new one that is to be apart is apart.
    let set = id(&ai.ok("keycaps", json!({"add": [{"label": "A"}]})), 's');
    ai.ok("keyboard_case", json!({"around": set, "settings": {"show": "apart"}}));
    let d = ai.ok("get_details", json!({"ids": format!("b{}.0", &set[1..])}));
    assert!(d.contains(", z 0"), "{d}");
}

#[test]
fn only_real_files_are_read() {
    let ai = Ai::new();
    for (tool, key, file) in [("keycaps", "file", "pipe.json"), ("import_file", "path", "pipe.stl"), ("keyboard_case", "board", "pipe.kicad_pcb")] {
        let pipe = ai.dir.path().join(file);
        assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
        let text = ai.no(tool, json!({key: pipe}));
        assert!(text.contains("not a file"), "{text}");
    }
    let secret = ai.dir.path().join("notes.txt");
    std::fs::write(&secret, "[[\"hunter2\"]]").unwrap();
    assert!(ai.no("keycaps", json!({"file": secret})).contains(".json"));
}

#[test]
fn a_file_that_comes_too_late_stays_out() {
    let mut ai = Ai::new();
    let name = id(&ai.ok("add_shapes", json!({"shapes": [{"kind": "torus"}]})), 'b');
    let path = ai.dir.path().join("ring.stl");
    assert!(!ai.answered("export", json!({"ids": name, "path": path}), true).failed);
    let answer = ai.ask("import_file", json!({"path": path}));
    ai.app.until("an import", |s| s.busy.as_deref() == Some("Importing"));
    ai.app.send(Command::New);
    let a = answer.recv_timeout(Duration::from_secs(20)).unwrap();
    // It was just in time for the old design, or it goes nowhere.
    assert!(a.failed || a.text.contains("Imported"), "{}", a.text);
    assert!(ai.state().bodies.is_empty(), "{}", a.text);
}

/// Where the point 0, 0 of a new sketch on this face is.
fn zero_of(ai: &Ai, body: &str, face: Value) -> (String, [f64; 3]) {
    let told = ai.ok("draw_sketch", json!({"on_face": {"body": body, "face": face}, "shapes": [{"kind": "circle", "x": -11, "y": -8, "diameter": 4}]}));
    let place = told.split("Its 0, 0 is at x ").nth(1).unwrap().split(". Its x").next().unwrap().replace("y ", "").replace("z ", "");
    let p: Vec<f64> = place.split(", ").map(|v| v.parse().unwrap()).collect();
    (id(&told, 's'), [p[0], p[1], p[2]])
}

#[test]
fn the_middle_of_a_face_stays() {
    let ai = Ai::new();
    let mut body = id(&ai.ok("add_shapes", json!({"shapes": [{"kind": "box", "size": {"width": 40, "depth": 40, "height": 5}, "position": {"x": 600}}]})), 'b');
    let mut sketch = String::new();
    // One hole after the other, and none moves the next one.
    for (x, y) in [(-15, -15), (15, -15), (15, 15)] {
        let told = ai.ok("draw_sketch", json!({"on_face": {"body": body, "face": "top"}, "shapes": [{"kind": "circle", "x": x, "y": y, "diameter": 8}]}));
        assert!(told.contains("Its 0, 0 is at x 600, y 0, z 5"), "{told}");
        sketch = id(&told, 's');
        body = id(&ai.ok("make_solid", json!({"how": "extrude", "sketch": sketch, "join": "cut", "through": true})), 'b');
    }
    // Moving the body afterwards does not change what the sketch says.
    let before = ai.ok("get_details", json!({"ids": sketch}));
    ai.ok("place_bodies", json!({"ids": body, "move_by": {"x": 100}, "turn_by": {"z": 30}}));
    let after = ai.ok("get_details", json!({"ids": sketch}));
    let area = |t: &str| t.lines().find(|l| l.starts_with("area 0")).unwrap().to_string();
    assert_eq!(area(&before), area(&after));
    // Round faces have their middle where it belongs, with a hole at the side too.
    for diameter in [40.0, 37.3, 55.0] {
        let c = id(&ai.ok("add_shapes", json!({"shapes": [{"kind": "cylinder", "size": {"width": diameter, "height": 5}, "position": {"x": -200, "y": 30}}]})), 'b');
        let (s, zero) = zero_of(&ai, &c, json!("top"));
        assert!((zero[0] + 200.0).abs() < 0.003 && (zero[1] - 30.0).abs() < 0.003, "{diameter}: {zero:?}");
        let c = id(&ai.ok("make_solid", json!({"how": "extrude", "sketch": s, "join": "cut", "through": true})), 'b');
        let (_, zero) = zero_of(&ai, &c, json!("top"));
        assert!((zero[0] + 200.0).abs() < 0.003 && (zero[1] - 30.0).abs() < 0.003, "{diameter}: {zero:?}");
        ai.ok("place_bodies", json!({"ids": c, "move_by": {"y": 200}}));
    }
}

#[test]
fn through_stays_through() {
    let ai = Ai::new();
    ai.ok("set_number", json!({"name": "len", "value": 10}));
    let hole = 4.0 * std::f64::consts::PI;
    let near = |a: f64, b: f64| assert!((a - b).abs() < b * 1e-3, "{a}, not {b}");
    // Drawn on a turned body, and from a plane in the middle of one.
    let s = id(&ai.ok("draw_sketch", json!({"shapes": [{"kind": "rectangle", "width": 40, "height": 20}]})), 's');
    let b = id(&ai.ok("make_solid", json!({"how": "extrude", "sketch": s, "distance": "len"})), 'b');
    ai.ok("place_bodies", json!({"ids": b, "turn_by": {"x": 20}}));
    let faces = ai.ok("get_details", json!({"ids": b}));
    let top = faces.lines().filter(|l| l.contains("face ")).count();
    let mut cut = None;
    for n in 0..top.max(6) {
        let d = ai.call("draw_sketch", json!({"on_face": {"body": b, "face": n}, "shapes": [{"kind": "circle", "diameter": 4}]}));
        if !d.failed && d.text.contains("area 0: 12.5") && !d.text.contains("Solids go to: bottom") && d.text.contains("Its x goes to: right") {
            let made = ai.call("make_solid", json!({"how": "extrude", "sketch": id(&d.text, 's'), "join": "cut", "through": true, "taper": 0}));
            assert!(!made.failed, "{}", made.text);
            let v = volume(&ai, &id(&made.text, 'b'));
            if (v - (8000.0 - hole * 10.0)).abs() < 5.0 {
                cut = Some(id(&made.text, 'b'));
                break;
            }
            app_undo(&ai);
        }
    }
    let cut = cut.expect("a hole along the length");
    ai.ok("set_number", json!({"name": "len", "value": 100}));
    near(volume(&ai, &cut), 80000.0 - hole * 100.0);
    ai.ok("set_number", json!({"name": "len", "value": 10}));
    let s = id(&ai.ok("draw_sketch", json!({"offset": 5, "shapes": [{"kind": "rectangle", "x": 200, "width": 40, "height": 20}]})), 's');
    let b = id(&ai.ok("make_solid", json!({"how": "extrude", "sketch": s, "distance": "len", "back": "len"})), 'b');
    let s = id(&ai.ok("draw_sketch", json!({"offset": 5, "shapes": [{"kind": "circle", "x": 200, "diameter": 4}]})), 's');
    let made = ai.ok("make_solid", json!({"how": "extrude", "sketch": s, "join": "cut", "body": b, "through": true}));
    let c = id(&made, 'b');
    assert!(ai.ok("get_details", json!({"ids": c})).contains("both sides"));
    near(volume(&ai, &c), 16000.0 - hole * 20.0);
    ai.ok("set_number", json!({"name": "len", "value": 60}));
    near(volume(&ai, &c), 96000.0 - hole * 120.0);
    // On the low part of an L it goes down, with taper too.
    let s = id(&ai.ok("draw_sketch", json!({"on": "front", "shapes": [{"kind": "outline", "points": [[300, 0], [340, 0], [340, 10], [310, 10], [310, 40], [300, 40]]}]})), 's');
    let l = id(&ai.ok("make_solid", json!({"how": "extrude", "sketch": s, "distance": 20})), 'b');
    let list = ai.ok("get_details", json!({"ids": l, "faces_and_edges": true}));
    let shelf = 2;
    assert!(list.contains("2: facing top, x 325, y -10, z 10") && list.contains("6: facing back, x 320, y 0, z 20"), "{list}");
    let s = id(&ai.ok("draw_sketch", json!({"on_face": {"body": l, "face": shelf}, "shapes": [{"kind": "circle", "diameter": 4}]})), 's');
    let c = id(&ai.ok("make_solid", json!({"how": "extrude", "sketch": s, "join": "cut", "through": true, "taper": 0})), 'b');
    near(volume(&ai, &c), 14000.0 - hole * 10.0);
}
fn app_undo(ai: &Ai) {
    ai.app.send(Command::Undo);
    std::thread::sleep(Duration::from_millis(300));
}

#[test]
fn rounded_corners_follow_and_stay_quick() {
    let ai = Ai::new();
    ai.ok("set_number", json!({"name": "wall", "value": 3}));
    let told = ai.ok("draw_sketch", json!({"shapes": [{"kind": "rectangle", "width": 30, "height": 20, "corner_radius": "wall"}]}));
    assert!(!told.contains("worked out once"), "{told}");
    let ring = |n: usize| (0..n).map(|i| (i as f64 / n as f64 * std::f64::consts::TAU).sin_cos()).map(|(y, x)| json!([x * 50.0, y * 50.0])).collect::<Vec<_>>();
    let since = std::time::Instant::now();
    ai.ok("draw_sketch", json!({"shapes": [{"kind": "outline", "points": ring(120), "corner_radius": 0.2}]}));
    println!("120 rounded corners took {:?}", since.elapsed());
    assert!(ai.no("draw_sketch", json!({"shapes": [{"kind": "outline", "points": ring(121), "corner_radius": 0.2}]})).contains("120 points"));
    let bad = ai.no("draw_sketch", json!({"shapes": [{"kind": "circle", "diameter": 5}, {"kind": "circle", "diameter": -5}]}));
    assert!(bad.contains("Shape 2"), "{bad}");
}

/// Where one cap is, as x, y and z.
fn cap(ai: &Ai, name: &str) -> [f64; 3] {
    let d = ai.ok("get_details", json!({"ids": name}));
    let part = |k: &str| d.split(k).nth(1).and_then(|r| r.split([',', '\n']).next()).and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or_else(|| panic!("{d}"));
    [part("at x "), part(", y "), part(", z ")]
}

#[test]
fn caps_follow_every_change_of_their_case() {
    let ai = Ai::new();
    let set = id(&ai.ok("keycaps", json!({"add": [{"label": "A"}, {"label": "B"}, {"label": "C"}]})), 's');
    let keys: Vec<String> = (0..3).map(|i| format!("b{}.{i}", &set[1..])).collect();
    let case = id(&ai.ok("keyboard_case", json!({"around": set, "position": {"x": 0, "y": 0}})), 's');
    // Where they should be, by asking for it.
    let right = |ai: &Ai| {
        let was: Vec<_> = keys.iter().map(|k| cap(ai, k)).collect();
        ai.ok("keyboard_case", json!({"id": case, "caps": "on_switches"}));
        for (k, w) in keys.iter().zip(was) {
            let now = cap(ai, k);
            assert!((0..3).all(|i| (now[i] - w[i]).abs() < 0.02), "{k}: {w:?}, not {now:?}");
        }
    };
    // A setting of the set.
    ai.ok("change_settings", json!({"id": set, "settings": {"up": 1}}));
    right(&ai);
    ai.ok("keycaps", json!({"id": set, "settings": {"up": 0}}));
    right(&ai);
    // A named number.
    ai.ok("set_number", json!({"name": "t", "value": 2}));
    ai.ok("keyboard_case", json!({"id": case, "settings": {"tilt": "t"}}));
    ai.ok("set_number", json!({"name": "t", "value": 12}));
    right(&ai);
    let told = ai.ok("keyboard_case", json!({"id": case, "position": {"x": 100, "y": 0}}));
    assert!(!told.contains("not in their place"), "{told}");
    right(&ai);
    // One that was moved by hand stays, and the others go along.
    let was = cap(&ai, &keys[0]);
    ai.ok("place_bodies", json!({"ids": keys[0], "move_by": {"z": 30}}));
    let told = ai.ok("keyboard_case", json!({"id": case, "position": {"x": 0, "y": 0}}));
    assert!(told.contains("not in their place"), "{told}");
    let (a, b) = (cap(&ai, &keys[0]), cap(&ai, &keys[1]));
    assert!((a[2] - was[2] - 30.0).abs() < 0.02 && (a[0] - was[0]).abs() < 0.02, "{a:?}");
    assert!(b[0].abs() < 25.0, "{b:?}");
    ai.ok("keyboard_case", json!({"id": case, "caps": "on_switches"}));
    // Another case takes them, and the first one does not pull them back.
    let two = id(&ai.ok("keyboard_case", json!({"around": set, "name": "Two"})), 's');
    let on_two = cap(&ai, &keys[0]);
    ai.ok("keyboard_case", json!({"id": case, "settings": {"show": "apart"}}));
    assert_eq!(cap(&ai, &keys[0]), on_two);
    ai.ok("change_settings", json!({"id": two, "settings": {"show": "apart"}}));
    assert!(cap(&ai, &keys[0])[2].abs() < 0.01);
    // An opening that goes to the side goes to the nearest one.
    let d = ai.ok("keyboard_case", json!({"id": two, "openings": [{"face": "top", "x": -25, "y": 0}]}));
    let n: u32 = d.split("Opening ").nth(1).and_then(|r| r.split(' ').next()).and_then(|n| n.parse().ok()).unwrap_or_else(|| panic!("{d}"));
    let d = ai.ok("keyboard_case", json!({"id": two, "openings": [{"id": n, "face": "side"}]}));
    assert!(!d.contains("at -25, 0") && d.contains(", 0"), "{d}");
}

#[test]
fn wait_knows_what_is_running() {
    let ai = Ai::new();
    let set = id(&ai.ok("keycaps", json!({"layout": {"size": "60"}})), 's');
    let slow = ai.ask("keyboard_case", json!({"around": set}));
    let told = ai.ok("wait", json!({}));
    assert!(told.contains("still busy") || slow.try_recv().is_ok(), "{told}");
}

#[test]
fn a_yes_counts_after_other_changes() {
    let mut ai = Ai::new();
    let (a, b) = (ai.app.add(Kind::Box, None, 1), ai.app.add(Kind::Box, Some(at(10.0, 0.0, 0.0)), 1));
    let answer = ai.ask("delete", json!({"ids": format!("b{}", b.0)}));
    let q = ai.app.until("a question", |s| s.ai.question.is_some()).ai.question.unwrap();
    ai.app.act(Command::SetShape { id: a, field: "width".into(), value: 33.0 });
    sketch(&mut ai);
    ai.app.send(Command::Ai { action: AiEdit::Answer { id: q.id, yes: true } });
    // The window over the sketch is gone at once.
    ai.app.until("no question", |s| s.ai.question.is_none() && s.sketch.is_some());
    ai.app.send(serde_json::from_value(json!({"type": "make", "action": {"do": "cancel"}})).unwrap());
    let got = answer.recv_timeout(Duration::from_secs(20)).unwrap();
    assert!(!got.failed, "{}", got.text);
    // What it was asked about is another thing now, so it stays.
    let answer = ai.ask("delete", json!({"ids": format!("b{}", a.0)}));
    let q = ai.app.until("a question", |s| s.ai.question.is_some()).ai.question.unwrap();
    ai.app.act(Command::Rename { id: a, name: "My best box".into() });
    ai.app.send(Command::Ai { action: AiEdit::Answer { id: q.id, yes: true } });
    assert!(answer.recv_timeout(Duration::from_secs(20)).unwrap().failed);
    assert!(ai.ok("get_design", json!({})).contains("My best box"));
}

#[test]
fn through_goes_through_what_was_added() {
    let ai = Ai::new();
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1.0, "{a}, not {b}");
    let hole = 16.0 * std::f64::consts::PI;
    let box_at = |x: f64, w: f64, h: f64, z: f64| id(&ai.ok("add_shapes", json!({"shapes": [{"kind": "box", "size": {"width": w, "depth": w, "height": h}, "position": {"x": x, "z": z}}]})), 'b');
    // A boss with a hole, from one sketch.
    let plate = box_at(0.0, 40.0, 5.0, 0.0);
    let s = id(&ai.ok("draw_sketch", json!({"on_face": {"body": plate, "face": "top"}, "shapes": [{"kind": "circle", "diameter": 20}, {"kind": "circle", "diameter": 8}]})), 's');
    let b = id(&ai.ok("make_solid", json!({"how": "extrude", "sketch": s, "areas": "all", "distance": 10, "join": "add"})), 'b');
    let whole = volume(&ai, &b);
    let areas = ai.ok("get_details", json!({"ids": s}));
    let inner = areas.lines().position(|l| l.contains("inside 1")).unwrap_or_else(|| panic!("{areas}")) - areas.lines().position(|l| l.starts_with("area 0")).unwrap();
    let c = id(&ai.ok("make_solid", json!({"how": "extrude", "sketch": s, "areas": [inner], "join": "cut", "body": b, "through": true})), 'b');
    near(volume(&ai, &c), whole - hole * 15.0);
    // Into the face after a group too.
    let (plate, post) = (box_at(100.0, 40.0, 5.0, 0.0), box_at(110.0, 10.0, 30.0, 5.0));
    let s = id(&ai.ok("draw_sketch", json!({"on_face": {"body": plate, "face": "top"}, "shapes": [{"kind": "circle", "x": -10, "diameter": 8}]})), 's');
    let g = id(&ai.ok("combine_bodies", json!({"ids": [plate, post], "how": "group"})), 'b');
    let c = id(&ai.ok("make_solid", json!({"how": "extrude", "sketch": s, "join": "cut", "body": g, "distance": 3})), 'b');
    near(volume(&ai, &c), 11000.0 - hole * 3.0);
    // Through can be switched off and on again, and a taper of 0 is none.
    let block = box_at(200.0, 20.0, 20.0, -5.0);
    let s = id(&ai.ok("draw_sketch", json!({"offset": 5, "shapes": [{"kind": "circle", "x": 200, "diameter": 8}]})), 's');
    let c = id(&ai.ok("make_solid", json!({"how": "extrude", "sketch": s, "join": "cut", "body": block, "through": true, "taper": 0})), 'b');
    near(volume(&ai, &c), 8000.0 - hole * 20.0);
    ai.ok("change_settings", json!({"id": c, "settings": {"through": false, "distance": 2}}));
    near(volume(&ai, &c), 8000.0 - hole * 2.0);
    ai.ok("change_settings", json!({"id": c, "settings": {"through": true}}));
    near(volume(&ai, &c), 8000.0 - hole * 20.0);
}

#[test]
fn new_keys_go_onto_the_case() {
    let ai = Ai::new();
    for (moved, change) in [(1, json!({"file": "Q W E R"})), (1, json!({"file": "Q W E R T Y"})), (0, json!({"add": [{"label": "Z"}]}))] {
        let set = id(&ai.ok("keycaps", json!({"add": [{"label": "A"}, {"label": "B"}, {"label": "C"}, {"label": "D"}]})), 's');
        let case = id(&ai.ok("keyboard_case", json!({"around": set})), 's');
        let name = |i: usize| format!("b{}.{i}", &set[1..]);
        ai.ok("place_bodies", json!({"ids": name(moved), "move_by": {"y": -60, "z": 30}}));
        let aside = cap(&ai, &name(moved));
        let mut args = change.clone();
        let replaces = args.get("file").is_some();
        if replaces {
            let path = ai.dir.path().join("keys.json");
            let row: Vec<&str> = change["file"].as_str().unwrap().split(' ').collect();
            std::fs::write(&path, json!([row]).to_string()).unwrap();
            args["file"] = json!(path);
        }
        args["id"] = json!(set);
        ai.ok("keycaps", args);
        let count = if replaces { change["file"].as_str().unwrap().split(' ').count() } else { 5 };
        let now: Vec<_> = (0..count).map(|i| cap(&ai, &name(i))).collect();
        if !replaces {
            assert_eq!(now[moved], aside, "the one that was put elsewhere stays");
        }
        ai.ok("keyboard_case", json!({"id": case, "caps": "on_switches"}));
        for (i, was) in now.iter().enumerate().filter(|n| replaces || n.0 != moved) {
            let right = cap(&ai, &name(i));
            assert!((0..3).all(|k| (right[k] - was[k]).abs() < 0.02), "{change} {i}: {was:?}, not {right:?}");
        }
    }
}

#[test]
fn a_head_is_suggested_and_the_person_decides() {
    use ekcad_view::engine::HeadEdit;
    let mut ai = Ai::new();
    assert!(ai.no("compare_head", json!({})).contains("no head"));
    let act = |ai: &mut Ai, action| ai.app.act(Command::Head { action, gesture: 0 });
    act(&mut ai, HeadEdit::Open { step: None });
    let path = ai.dir.path().join("face.png");
    image::RgbImage::from_pixel(300, 400, image::Rgb([200, 120, 90])).save(&path).unwrap();
    act(&mut ai, HeadEdit::Picture { side: false, path });
    let a = ai.call("compare_head", json!({"side": "front"}));
    assert!(!a.failed && a.images.len() == 2 && a.text.contains("Left eye, top: not put"), "{}", a.text);
    let before = ai.saved();

    let a = ai.call("suggest_head", json!({"settings": {"eyeTall": 130, "mouthWide": 70}, "why": "The eyes are taller and the mouth is small."}));
    assert!(!a.failed && !a.images.is_empty(), "{}", a.text);
    let of = |s: &State| s.head.as_ref().unwrap().like.as_ref().unwrap().suggestion.clone();
    let s = of(&ai.state()).expect("it is shown");
    assert_eq!((s.who.as_str(), s.rows.len()), ("Tester", 2), "{:?}", s.rows);
    assert!(s.rows.iter().any(|r| r.0 == "Height of the eyes" && r.2 == "130"), "{:?}", s.rows);
    // It is only shown: the design is as it was.
    assert_eq!(ai.saved(), before);
    let s = act(&mut ai, HeadEdit::Suggested { accept: false });
    assert!(of(&s).is_none());
    assert_eq!(ai.saved(), before);

    // From marks, which settle the proportions.
    let marks = json!({"front": {
        "Left eye, outer corner": [0.80, 0.52], "Left eye, inner corner": [0.62, 0.53], "Left eye, top": [0.71, 0.44], "Left eye, bottom": [0.71, 0.60],
        "Right side of the face, at the eyes": [0.10, 0.52], "Left side of the face, at the eyes": [0.90, 0.52], "Lowest point of the chin": [0.5, 0.90]
    }});
    let a = ai.call("suggest_head", json!({"marks": marks, "why": "From the picture."}));
    assert!(!a.failed && a.text.contains("mm from each other"), "{}", a.text);
    assert!(of(&ai.state()).unwrap().rows.len() > 2);
    let s = act(&mut ai, HeadEdit::Suggested { accept: true });
    assert!(of(&s).is_none() && s.can_undo);
    assert_ne!(ai.saved(), before);
    ai.app.act(Command::Undo);
    assert_eq!(ai.saved(), before);

    assert!(ai.no("suggest_head", json!({"marks": {"side": {"Mouth": [0.5, 0.5]}}, "why": "x"})).contains("no picture from the side"));
    assert!(ai.no("suggest_head", json!({"marks": {"front": {"Ear": [0.5, 0.5]}}, "why": "x"})).contains("Middle of the mouth"));
    assert!(ai.no("suggest_head", json!({"settings": {"eyeTall": 1000}, "why": "x"})).contains("60"));
    // A setting that the person changes meanwhile makes it old.
    ai.ok("suggest_head", json!({"settings": {"eyeTall": 120}, "why": "x"}));
    act(&mut ai, HeadEdit::Rename { name: "Mia".into() });
    assert!(of(&ai.state()).is_none());
    // Closing the head takes a suggestion back.
    ai.ok("suggest_head", json!({"settings": {"eyeTall": 120}, "why": "x"}));
    let before = ai.saved();
    act(&mut ai, HeadEdit::Close);
    assert_eq!(ai.saved(), before);
}

#[test]
fn sketches_on_meshes_and_projected_edges() {
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1.0, "{a} is not {b}");
    let ai = Ai::new();
    // A mesh: a box from a file.
    let path = ai.dir.path().join("block.stl");
    let mut tris: Vec<[[f32; 3]; 3]> = vec![];
    for axis in 0..3 {
        for high in [false, true] {
            let p = |i: f32, j: f32| {
                let mut v = [0.0; 3];
                (v[axis], v[(axis + 1) % 3], v[(axis + 2) % 3]) = (high as u32 as f32, i, j);
                [v[0] * 40.0 - 20.0, v[1] * 30.0 - 15.0, v[2] * 10.0]
            };
            let (a, b, c, d) = (p(0.0, 0.0), p(1.0, 0.0), p(1.0, 1.0), p(0.0, 1.0));
            tris.extend(if high { [[a, b, c], [a, c, d]] } else { [[a, c, b], [a, d, c]] });
        }
    }
    let mut out = vec![0u8; 80];
    out.extend((tris.len() as u32).to_le_bytes());
    for t in tris {
        out.extend([0u8; 12]);
        t.iter().flatten().for_each(|v| out.extend(v.to_le_bytes()));
        out.extend([0u8; 2]);
    }
    std::fs::write(&path, out).unwrap();
    let mut ai = ai;
    ai.app.send(serde_json::from_value(json!({"type": "bring", "path": path})).unwrap());
    ai.app.until("imported", |s| s.bodies.len() == 1 && s.busy.is_none());
    let block = id(&ai.ok("get_design", json!({})), 'b');
    let told = ai.ok("get_details", json!({"ids": block, "faces_and_edges": true}));
    assert!(told.contains("flat sides"), "{told}");

    // A peg on top, and a pocket in the side.
    let s = ai.ok("draw_sketch", json!({"on_face": {"body": block, "face": "top"}, "shapes": [{"kind": "rectangle", "width": 10, "height": 10}]}));
    assert!(s.contains("0, 0 is at x 0, y 0, z 10") && s.contains("around 0, 0"), "{s}");
    let peg = ai.ok("make_solid", json!({"how": "extrude", "sketch": id(&s, 's'), "distance": 5, "join": "add"}));
    assert!(peg.contains("40 x 30 x 15 mm"), "{peg}");
    let peg = id(&peg, 'b');
    near(volume(&ai, &peg), 12500.0);
    let s = ai.ok("draw_sketch", json!({"on_face": {"body": peg, "face": "top", "at": [15, 10, 10]}, "shapes": [{"kind": "rectangle", "x": 15, "width": 4, "height": 4}]}));
    let cut = id(&ai.ok("make_solid", json!({"how": "extrude", "sketch": id(&s, 's'), "distance": 2, "join": "cut"})), 'b');
    near(volume(&ai, &cut), 12500.0 - 32.0);
    let none = ai.no("draw_sketch", json!({"on_face": {"body": cut, "face": 3}, "shapes": [{"kind": "circle", "diameter": 4}]}));
    assert!(none.contains("no numbers"), "{none}");
    ai.no("draw_sketch", json!({"on_face": {"body": cut, "face": "top", "uneven": 9}, "shapes": [{"kind": "circle", "diameter": 4}]}));

    // The outline of a face, far below it, and it follows.
    let cube = id(&ai.ok("add_shapes", json!({"shapes": [{"kind": "box", "position": {"x": 60}}]})), 'b');
    let s = ai.ok("draw_sketch", json!({"offset": -30, "shapes": [{"kind": "projected", "body": cube, "face": "top"}, {"kind": "circle", "x": 60, "diameter": 6}]}));
    assert!(s.contains("area 1"), "{s}");
    let plate = id(&ai.ok("make_solid", json!({"how": "extrude", "sketch": id(&s, 's'), "distance": 2})), 'b');
    let hole = std::f64::consts::PI * 9.0 * 2.0;
    near(volume(&ai, &plate), 800.0 - hole);
    for bad in [json!({"kind": "projected", "body": cube}), json!({"kind": "projected", "body": cube, "face": "top", "edges": "all"}), json!({"kind": "projected", "body": cube, "edges": [99]}), json!({"kind": "projected", "body": cut, "edges": "all"}), json!({"kind": "projected", "body": cube, "face": "top", "at": [60, 0, 20]})] {
        ai.no("draw_sketch", json!({"shapes": [bad]}));
    }
    // The top of a mesh is what is farthest out. Another flat spot needs a place.
    for (at, area) in [(json!(null), 100.0), (json!([-15, 10, 10]), 1200.0)] {
        let s = ai.ok("draw_sketch", json!({"offset": -60, "shapes": [{"kind": "projected", "body": cut, "face": "top", "at": at}]}));
        let plate = id(&ai.ok("make_solid", json!({"how": "extrude", "sketch": id(&s, 's'), "distance": 1, "areas": "all"})), 'b');
        near(volume(&ai, &plate), area);
    }
    ai.ok("draw_sketch", json!({"shapes": [{"kind": "projected", "body": cube, "edges": "top", "helper": true}, {"kind": "projected", "body": cut, "face": "bottom"}]}));
}

#[test]
fn patterns_on_faces_and_in_sketches() {
    // Areas are told as they are drawn, with short straight pieces for arcs.
    let near = |a: f64, b: f64| assert!((a - b).abs() < 4.0, "{a} is not {b}");
    let ai = Ai::new();
    let plate = id(&ai.ok("add_shapes", json!({"shapes": [{"kind": "box", "size": {"width": 60, "depth": 40, "height": 4}}]})), 'b');
    ai.ok("set_number", json!({"name": "cell", "value": 10}));
    let told = ai.ok("draw_pattern", json!({"on_face": {"body": plate, "face": "top"}, "cell_size": "cell", "rounding": 60}));
    let area = |told: &str, what: &str| -> f64 {
        let line = told.lines().find(|l| l.starts_with(what)).unwrap_or_else(|| panic!("{told}"));
        line.split(" mm²").next().unwrap().rsplit(' ').next().unwrap().parse().unwrap()
    };
    let (bars, cells) = (area(&told, "bars"), area(&told, "cells"));
    assert!(bars > 500.0 && cells > 1000.0, "{told}");
    let pattern = id(&told, 's');
    let one = ai.ok("get_design", json!({}));
    assert!(one.contains("Pattern") && one.contains(&format!("on a face of {plate}")), "{one}");
    // Bars at first, cells when they are asked for.
    let cut = id(&ai.ok("make_solid", json!({"how": "extrude", "sketch": pattern, "areas": "cells", "join": "cut", "through": true})), 'b');
    near(volume(&ai, &cut), 9600.0 - cells * 4.0);
    // The number drives it, and so do its settings.
    ai.ok("set_number", json!({"name": "cell", "value": 14}));
    let told = ai.ok("change_settings", json!({"id": pattern, "settings": {"bar_width": 3, "variation": 7}}));
    assert!(told.contains("cell_size = cell") && told.contains("bar_width = 3"), "{told}");
    near(volume(&ai, &cut), 9600.0 - area(&told, "cells") * 4.0);
    // Mistakes are explained.
    assert!(ai.no("draw_pattern", json!({})).contains("on_face"));
    assert!(ai.no("draw_pattern", json!({"on_face": {"body": cut, "face": "right"}, "border": 30})).contains("border"));
    assert!(ai.no("make_solid", json!({"how": "extrude", "sketch": pattern, "areas": [1]})).contains("cells"));
    assert!(ai.no("change_settings", json!({"id": pattern, "settings": {"size": 5}})).contains("no setting"));
    // In a sketch, as a body of its own.
    let ring = id(&ai.ok("draw_sketch", json!({"shapes": [{"kind": "circle", "diameter": 60, "x": 100}, {"kind": "circle", "diameter": 20, "x": 100}]})), 's');
    let told = ai.ok("draw_pattern", json!({"sketch": ring, "name": "Coaster"}));
    let body = id(&ai.ok("make_solid", json!({"how": "extrude", "sketch": id(&told, 's'), "distance": 3})), 'b');
    near(volume(&ai, &body), area(&told, "bars") * 3.0);
    // A pattern cannot be the path of a sweep.
    ai.no("make_solid", json!({"how": "sweep", "sketch": ring, "path": id(&told, 's')}));
}
