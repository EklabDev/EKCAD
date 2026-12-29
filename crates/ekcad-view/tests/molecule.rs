//! The molecule mode through the engine, with files made here and a server on this computer.
#[path = "common/app.rs"]
mod app;
use app::*;
use ekcad_core::design::{FileBytes, Op};
use ekcad_core::object::Value;
use ekcad_view::engine::*;
use ekcad_view::library::Shelf;
use serde_json::{Value as Json, json};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Two short helices beside each other, and a ring that lies between them.
fn pdb() -> String {
    // Of each atom: how far from the axis, its angle, and its height.
    const RESIDUE: [(&str, &str, f64, f64, f64); 5] = [("N", "N", 1.55, -28.0, -0.9), ("CA", "C", 2.28, 0.0, 0.0), ("C", "C", 1.66, 26.0, 1.1), ("O", "O", 2.0, 23.5, 2.3), ("CB", "C", 3.3, -22.0, -0.3)];
    let mut out = String::from("HEADER    TEST PROTEIN                            01-JAN-26   9TST              \nTITLE     TWO SMALL HELICES                                                     \n");
    for (chain, a, b) in [('A', 1, 12), ('B', 1, 12)] {
        out += &format!("HELIX  {:>3} {:>3} ALA {chain} {a:>4}  ALA {chain} {b:>4}  1{:>36}     \n", if chain == 'A' { 1 } else { 2 }, chain, 12);
    }
    let mut n = 0;
    let mut atom = |kind: &str, name: &str, group: &str, chain: char, number: i32, p: [f64; 3], element: &str| {
        n += 1;
        format!("{kind:<6}{n:>5} {:<4} {group:>3} {chain}{number:>4}    {:>8.3}{:>8.3}{:>8.3}  1.00 10.00          {element:>2}  \n", format!(" {name}"), p[0], p[1], p[2])
    };
    for (chain, x) in [('A', 0.0), ('B', 14.0)] {
        for i in 0..12 {
            for (name, element, r, angle, z) in RESIDUE {
                let a = f64::to_radians(angle + 100.0 * i as f64);
                out += &atom("ATOM", name, "ALA", chain, i + 1, [x + r * a.cos(), r * a.sin(), z + 1.5 * i as f64], element);
            }
        }
    }
    for i in 0..6 {
        let a = f64::to_radians(60.0 * i as f64);
        out += &atom("HETATM", &format!("C{}", i + 1), "RNG", 'A', 101, [7.0 + 1.44 * a.cos(), 1.44 * a.sin(), 8.0 + if i % 2 == 0 { 0.25 } else { -0.25 }], "C");
    }
    out + "END\n"
}

/// A ring of six carbons with an oxygen.
fn sdf(title: &str) -> String {
    let mut out = format!("{title}\n  TEST    3D\n\n  7  7  0     0  0  0  0  0  0999 V2000\n");
    let mut put = |p: [f64; 3], e: &str| out += &format!("{:>10.4}{:>10.4}{:>10.4} {e:<3} 0  0  0  0  0  0  0  0  0  0  0  0\n", p[0], p[1], p[2]);
    for i in 0..6 {
        let a = f64::to_radians(60.0 * i as f64);
        put([1.44 * a.cos(), 1.44 * a.sin(), if i % 2 == 0 { 0.25 } else { -0.25 }], "C");
    }
    put([2.75, 0.0, 0.7], "O");
    for i in 0..6 {
        out += &format!("{:>3}{:>3}  1  0\n", i + 1, (i + 1) % 6 + 1);
    }
    out + "  1  7  1  0\nM  END\n$$$$\n"
}

fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, text).unwrap();
    path
}
fn act(app: &mut App, action: MoleculeEdit) -> MoleculeState {
    app.act(Command::Molecule { action, gesture: 0 }).molecule.expect("the mode is open")
}
fn close(app: &mut App) -> State {
    let s = app.act(Command::Molecule { action: MoleculeEdit::Close, gesture: 0 });
    assert!(s.molecule.is_none());
    s
}
fn set(app: &mut App, key: &str, value: Value) -> MoleculeState {
    act(app, MoleculeEdit::Style { action: ObjectEdit::Set { key: key.into(), value } })
}
fn text<'a>(m: &'a MoleculeState, key: &str) -> &'a str {
    match m.style.as_ref().unwrap().settings.iter().find(|s| s.setting.key == key).unwrap().value.as_ref().unwrap() {
        Value::Text(t) => t,
        v => panic!("{key} is {v:?}"),
    }
}
/// The keys that are shown.
fn shown(m: &MoleculeState) -> Vec<String> {
    m.facts.units.iter().filter(|u| u.on).map(|u| u.key.clone()).collect()
}
/// Sends something slow, and waits for what comes of it.
fn slow(app: &mut App, action: MoleculeEdit) -> State {
    app.settle();
    app.send(Command::Molecule { action, gesture: 0 });
    // It may be over before one sees it, but never before the answer to this.
    app.settle();
    app.until("an answer", |s| s.molecule.as_ref().is_some_and(|m| m.busy.is_none()));
    app.settle()
}
fn open(dir: &Path) -> App {
    let mut app = App::new(dir);
    let m = act(&mut app, MoleculeEdit::Open { step: None });
    assert!(m.step.is_none() && m.style.is_none() && !m.agreed && m.facts.units.is_empty());
    let s = slow(&mut app, MoleculeEdit::File { path: write(dir, "two.pdb", &pdb()) });
    assert!(s.warning.is_none(), "{:?}", s.warning);
    app
}
fn fine(s: &State) {
    assert!(s.warning.is_none() && s.steps.iter().all(|s| s.problem.is_none()), "{:?} {:?}", s.warning, s.steps.iter().map(|s| &s.problem).collect::<Vec<_>>());
}
fn dyed(png: &[u8], like: impl Fn([u8; 3]) -> bool) -> usize {
    image::load_from_memory(png).unwrap().to_rgb8().pixels().filter(|p| like(p.0)).count()
}

#[test]
fn a_file_becomes_a_model() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    fine(&app.last);
    let s = app.last.clone();
    let m = s.molecule.clone().unwrap();
    assert_eq!((s.steps.len(), s.bodies.len(), s.steps[0].kind.as_str()), (1, 1, "object-molecule"));
    assert!(m.name.to_lowercase().contains("two small helices"), "{}", m.name);
    assert!(s.bodies[0].name == m.name && s.steps[0].name == m.name);
    assert_eq!((m.source, m.servers[0].as_str()), (Some(Shelf::Entries), "files.rcsb.org"));
    assert!(!m.facts.rows.is_empty() && m.facts.units.len() == 3 && shown(&m).len() == 3, "{:?}", m.facts);
    app.shot("molecule");

    // Parts can be left out, each with one step back.
    let keys = shown(&m);
    let m = act(&mut app, MoleculeEdit::Unit { key: keys[1].clone(), on: false });
    assert_eq!(shown(&m), [keys[0].clone(), keys[2].clone()]);
    fine(&app.last);
    assert_eq!(shown(app.act(Command::Undo).molecule.as_ref().unwrap()), keys);
    assert_eq!(shown(app.act(Command::Redo).molecule.as_ref().unwrap()).len(), 2);
    let m = act(&mut app, MoleculeEdit::Unit { key: keys[1].clone(), on: true });
    assert_eq!((shown(&m), text(&m, "off")), (keys.clone(), ""));
    let m = act(&mut app, MoleculeEdit::Only { key: keys[0].clone() });
    assert_eq!(shown(&m), keys[..1]);
    fine(&app.last);
    // The last one stays, and what is not there does nothing.
    let m = act(&mut app, MoleculeEdit::Unit { key: keys[0].clone(), on: false });
    assert_eq!(shown(&m), keys[..1]);
    assert!(app.last.warning.as_ref().unwrap().contains("At least one"));
    for action in [MoleculeEdit::Only { key: "nobody".into() }, MoleculeEdit::Unit { key: "nobody".into(), on: false }] {
        assert_eq!(shown(&act(&mut app, action)), keys[..1]);
    }
    assert_eq!(shown(&act(&mut app, MoleculeEdit::All)), keys);

    // Undo past its beginning leaves the mode open, and redo brings it back.
    while app.last.can_undo {
        app.act(Command::Undo);
    }
    assert!(app.last.molecule.as_ref().unwrap().step.is_none() && app.last.bodies.is_empty());
    while app.last.can_redo {
        app.act(Command::Redo);
    }
    assert_eq!(shown(app.last.molecule.as_ref().unwrap()), keys);
}

#[test]
fn it_looks_as_one_likes() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    for style in ["tube", "sticks", "balls", "ribbon", "spheres", "surface"] {
        let m = set(&mut app, "style", style.into());
        assert_eq!(text(&m, "style"), style);
        fine(&app.last);
        app.shot(&format!("molecule-{style}"));
    }
    // A slider that is dragged is one step back.
    let size = text(app.last.molecule.as_ref().unwrap(), "size").to_string();
    for v in ["21", "22", "23"] {
        app.act(Command::Molecule { action: MoleculeEdit::Style { action: ObjectEdit::Set { key: "size".into(), value: v.into() } }, gesture: 7 });
    }
    assert_eq!(text(app.last.molecule.as_ref().unwrap(), "size"), "23");
    assert_eq!(text(app.act(Command::Undo).molecule.as_ref().unwrap(), "size"), size);

    // The molecule itself is no setting.
    let m = set(&mut app, "data", Value::Picture { name: "x".into(), stamp: 1 });
    assert!(app.last.warning.is_some() && m.facts.units.len() == 3);
    act(&mut app, MoleculeEdit::Style { action: ObjectEdit::Picture { key: "data".into(), path: dir.path().join("two.pdb") } });
    assert!(app.last.warning.is_some());

    let m = act(&mut app, MoleculeEdit::Rename { name: "  Mine ".into() });
    assert!(m.name == "Mine" && app.last.bodies[0].name == "Mine");
    assert_eq!(act(&mut app, MoleculeEdit::Rename { name: " ".into() }).name, "Mine");

    // Closed, it is a body like any other.
    let s = close(&mut app);
    assert!(s.molecule.is_none() && s.selection.len() == 1);
    assert_eq!(s.details.as_ref().unwrap().made_by.as_deref(), Some("molecule"));
    let step = s.steps[0].id;
    let red = |p: [u8; 3]| p[0] as i32 > 90 + p[1].max(p[2]) as i32;
    app.act(Command::SetColor { color: 1 });
    app.select(&[]);
    let painted = app.shot("molecule-painted");
    assert!(dyed(&painted, red) > 1000, "{} red dots", dyed(&painted, red));
    fine(&app.last);
    // Colors that are chosen in the mode count more than the paint.
    let m = app.act(Command::EditStep { step }).molecule.unwrap();
    assert_eq!((m.step, m.name.as_str()), (Some(step), "Mine"));
    let other = if text(&m, "colorBy") == "chain" { "element" } else { "chain" };
    set(&mut app, "colorBy", other.into());
    close(&mut app);
    app.select(&[]);
    let plain = app.shot("molecule-unpainted");
    assert!(dyed(&plain, red) * 2 < dyed(&painted, red), "{} red dots", dyed(&plain, red));
}

#[test]
fn another_molecule_takes_its_place() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let step = app.last.molecule.as_ref().unwrap().step;
    set(&mut app, "size", "33".into());
    set(&mut app, "least", "1.3".into());
    set(&mut app, "colorBy", "one".into());
    set(&mut app, "color", Value::Color(4));
    let key = shown(app.last.molecule.as_ref().unwrap())[0].clone();
    act(&mut app, MoleculeEdit::Only { key });

    let ring = write(dir.path(), "ring.sdf", &sdf("A ring"));
    let s = slow(&mut app, MoleculeEdit::File { path: ring });
    fine(&s);
    let m = s.molecule.unwrap();
    assert_eq!((m.step, m.name.as_str(), s.steps.len(), s.bodies.len()), (step, "A ring", 1, 1));
    // Nobody knows where this one is from.
    assert!(m.source.is_none() && m.facts.credits.is_empty());
    assert_eq!((text(&m, "size"), text(&m, "least"), text(&m, "colorBy"), text(&m, "off")), ("33", "1.3", "one", ""));
    assert!(m.facts.units.len() == 1 && ["balls", "sticks", "spheres", "surface"].contains(&text(&m, "style")), "{:?}", m.facts);
    // One step back.
    let m = app.act(Command::Undo).molecule.unwrap();
    assert!(m.name.to_lowercase().contains("helices") && m.facts.units.len() == 3 && shown(&m).len() == 1);
    assert_eq!(app.act(Command::Redo).molecule.unwrap().name, "A ring");

    // What cannot be read leaves everything as it is.
    let before = app.last.molecule.clone().unwrap();
    let cut: String = pdb().lines().take(3).collect();
    for (name, text) in [("bad.pdb", "hello"), ("cut.pdb", cut.as_str()), ("empty.sdf", "")] {
        let s = slow(&mut app, MoleculeEdit::File { path: write(dir.path(), name, text) });
        assert!(s.warning.as_ref().unwrap().contains(name), "{:?}", s.warning);
        assert_eq!((s.molecule.unwrap(), s.bodies.len()), (before.clone(), 1));
    }
    assert!(slow(&mut app, MoleculeEdit::File { path: dir.path().into() }).warning.unwrap().contains("not a file"));

    // Without a step, the next one is a model of its own. A file without a title lends its name.
    act(&mut app, MoleculeEdit::Open { step: None });
    let s = slow(&mut app, MoleculeEdit::File { path: write(dir.path(), "my ring.sdf", &sdf("")) });
    let m = s.molecule.unwrap();
    assert!(m.step != step && s.steps.len() == 2 && s.bodies.len() == 2);
    assert_eq!(m.name, "my ring");
    // A name that somebody gave it stays.
    act(&mut app, MoleculeEdit::Rename { name: "For Ann".into() });
    let s = slow(&mut app, MoleculeEdit::File { path: dir.path().join("ring.sdf") });
    assert_eq!(s.molecule.unwrap().name, "For Ann");
}

#[test]
fn it_is_in_the_file_and_can_be_copied() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let key = shown(app.last.molecule.as_ref().unwrap())[2].clone();
    let before = act(&mut app, MoleculeEdit::Unit { key, on: false });
    let step = before.step.unwrap();
    let path = dir.path().join("a.ekcad");
    app.act(Command::Save { path: path.clone() });

    // What was built is in the file, too. If the molecule in it is worth
    // nothing, and there still is a body, nobody has built it again.
    let (mut design, last) = ekcad_core::file::load(&path).unwrap();
    assert!(last.contains_key(&step) && matches!(&design.steps[0].op, Op::Object { .. }));
    design.steps[0].file = Some(FileBytes(Arc::new(b"nonsense".to_vec())));
    let damaged = dir.path().join("b.ekcad");
    ekcad_core::file::save(&damaged, &design, &last).unwrap();
    // Another app, which remembers nothing of the first.
    let other = tempfile::tempdir().unwrap();
    let mut new = App::new(other.path());
    let s = new.act(Command::Open { path: damaged });
    assert_eq!(s.bodies.len(), 1);
    fine(&s);
    let m = new.act(Command::EditStep { step }).molecule.unwrap();
    assert!(m.facts.units.is_empty());
    act(&mut new, MoleculeEdit::All);
    assert_eq!(new.last.bodies.len(), 1);

    let s = new.act(Command::Open { path });
    assert!(s.molecule.is_none() && s.bodies.len() == 1);
    fine(&s);
    let m = new.act(Command::EditStep { step }).molecule.unwrap();
    assert_eq!((&m.facts, &m.name, m.step), (&before.facts, &before.name, before.step));

    // A copy is a molecule of its own.
    close(&mut new);
    new.act(Command::Copy);
    let s = new.act(Command::Paste);
    assert_eq!((s.steps.len(), s.bodies.len()), (2, 2));
    fine(&s);
    let copy = s.steps[1].id;
    let m = new.act(Command::EditStep { step: copy }).molecule.unwrap();
    assert_eq!((m.step, m.facts), (Some(copy), before.facts.clone()));
    let m = act(&mut new, MoleculeEdit::All);
    assert_eq!(shown(&m).len(), 3);
    // Opening the first one from here leaves the second as it is.
    let m = act(&mut new, MoleculeEdit::Open { step: Some(step) });
    assert_eq!(shown(&m).len(), 2);

    // Another mode takes over, and gives way again.
    let s = new.act(Command::Light { action: LightEdit::Open { step: None }, gesture: 0 });
    assert!(s.molecule.is_none() && s.light.is_some());
    let s = new.act(Command::EditStep { step });
    assert!(s.light.is_none() && s.molecule.unwrap().step == Some(step));
    // One that is turned off cannot be opened.
    close(&mut new);
    new.act(Command::Suppress { step, on: true });
    let s = new.act(Command::EditStep { step });
    assert!(s.molecule.is_none() && s.warning.unwrap().contains("turned off"));
}

#[test]
fn a_preset_has_only_the_look() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let key = shown(app.last.molecule.as_ref().unwrap())[0].clone();
    act(&mut app, MoleculeEdit::Only { key });
    set(&mut app, "size", "52".into());
    act(&mut app, MoleculeEdit::Style { action: ObjectEdit::SavePreset { name: "Fifty".into() } });
    let kept: Json = serde_json::from_slice(&std::fs::read(dir.path().join("Presets/molecule/Fifty.json")).unwrap()).unwrap();
    assert!(kept.get("data").is_none() && kept.get("off").is_none() && kept["size"] == "52", "{kept}");
    act(&mut app, MoleculeEdit::Open { step: None });
    let before = slow(&mut app, MoleculeEdit::File { path: write(dir.path(), "ring.sdf", &sdf("A ring")) }).molecule.unwrap();
    let m = act(&mut app, MoleculeEdit::Style { action: ObjectEdit::Preset { name: "Fifty".into(), own: true } });
    assert_eq!((text(&m, "size"), text(&m, "off"), m.facts.units.len()), ("52", "", 1));
    assert_eq!(m.name, before.name);
    for name in m.style.unwrap().presets {
        act(&mut app, MoleculeEdit::Style { action: ObjectEdit::Preset { name: name.into(), own: false } });
        assert_eq!(app.last.molecule.as_ref().unwrap().facts.units.len(), 1);
        fine(&app.last);
    }
}

fn ask(app: &App, tool: &str, args: Json) -> Answer {
    let (reply, answer) = channel();
    app.send(Command::Ask(Call { tool: tool.into(), args, client: "Tester".into(), session: "one".into(), reply, gone: Default::default(), closed: Default::default() }));
    answer.recv_timeout(Duration::from_secs(60)).unwrap()
}

#[test]
fn another_program_can_only_change_the_model() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let units = app.last.molecule.as_ref().unwrap().facts.units.clone();
    act(&mut app, MoleculeEdit::Rename { name: "Mine".into() });
    close(&mut app);
    let id = format!("s{}", app.last.steps[0].id);
    let a = ask(&app, "get_details", json!({ "ids": [id] }));
    assert!(!a.failed && units.iter().all(|u| a.text.contains(&format!("{}: {}", u.key, u.shown))) && a.text.contains("Only the person"), "{}", a.text);
    let set = |app: &App, settings: Json| ask(app, "change_settings", json!({ "id": id, "settings": settings }));
    let off = format!("{}, {}", units[0].key, units[1].key);
    let a = set(&app, json!({ "off": off, "size": 30 }));
    assert!(!a.failed && a.text.contains("left out"), "{}", a.text);
    let m = app.act(Command::EditStep { step: app.last.steps[0].id }).molecule.unwrap();
    assert_eq!((shown(&m), text(&m, "size")), (vec![units[2].key.clone()], "30"));
    close(&mut app);
    let all = units.iter().map(|u| u.key.as_str()).collect::<Vec<_>>().join(",");
    for wrong in [json!({ "off": "nobody" }), json!({ "off": all }), json!({ "data": "/tmp/a.pdb" })] {
        let a = set(&app, wrong.clone());
        assert!(a.failed, "{wrong} worked: {}", a.text);
    }
    let a = ask(&app, "add_object", json!({ "kind": "molecule" }));
    assert!(a.failed && a.text.contains("Only the person"), "{}", a.text);
    // Nor a map, for which there is no tool at all.
    let a = ask(&app, "add_object", json!({ "kind": "map" }));
    assert!(a.failed && a.text.contains("Maps mode") && !a.text.contains("keyboard_case"), "{}", a.text);
}

#[test]
fn a_damaged_one_can_be_replaced_by_the_same() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path());
    let step = app.last.molecule.as_ref().unwrap().step.unwrap();
    let path = dir.path().join("a.ekcad");
    app.act(Command::Save { path: path.clone() });
    let (mut design, _) = ekcad_core::file::load(&path).unwrap();
    design.steps[0].file = Some(FileBytes(Arc::new(b"nonsense".to_vec())));
    ekcad_core::file::save(&path, &design, &Default::default()).unwrap();

    let other = tempfile::tempdir().unwrap();
    let mut app = App::new(other.path());
    let s = app.act(Command::Open { path });
    assert!(s.steps[0].problem.as_ref().unwrap().contains("damaged"));
    app.act(Command::EditStep { step });
    let file = dir.path().join("two.pdb");
    let s = slow(&mut app, MoleculeEdit::File { path: file.clone() });
    fine(&s);
    assert_eq!((s.bodies.len(), s.can_undo, s.molecule.unwrap().facts.units.len()), (1, true, 3));
    // The same once more is no change.
    slow(&mut app, MoleculeEdit::File { path: file });
    assert!(!app.act(Command::Undo).can_undo);
}

/// What the server was asked, and whether it takes its time.
#[derive(Default)]
struct Book {
    asked: Mutex<Vec<String>>,
    slow: Mutex<bool>,
}

fn serve(book: Arc<Book>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let book = book.clone();
            std::thread::spawn(move || {
                let (mut got, mut buffer) = (vec![], [0; 4096]);
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut buffer) {
                        Ok(n) if n > 0 => got.extend_from_slice(&buffer[..n]),
                        _ => return,
                    }
                }
                let head = String::from_utf8_lossy(&got).to_string();
                let path = head.split(' ').nth(1).unwrap_or("").to_string();
                book.asked.lock().unwrap().push(head);
                if *book.slow.lock().unwrap() {
                    std::thread::sleep(Duration::from_secs(20));
                }
                let (code, body) = if path.starts_with("/pug") && path.contains("/property/") {
                    if path.contains("nothing") { (404, String::new()) } else if path.contains("broken") { (500, String::new()) } else { (200, r#"{"PropertyTable":{"Properties":[{"CID":77,"Title":"Ringol","MolecularFormula":"C6O","HeavyAtomCount":7}]}}"#.into()) }
                } else if path.starts_with("/pug") && path.contains("/SDF") {
                    (200, sdf("77"))
                } else {
                    (404, String::new())
                };
                let _ = write!(s, "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    at
}

#[test]
fn nobody_is_asked_before_the_person_agrees() {
    let dir = tempfile::tempdir().unwrap();
    let book = Arc::new(Book::default());
    let at = serve(book.clone());
    let servers = json!({ "servers": { "files": format!("{at}/files/{{id}}.cif"), "search": format!("{at}/search"), "about": format!("{at}/about"), "compounds": format!("{at}/pug") } });
    write(dir.path(), "Molecules.json", &servers.to_string());
    let asked = || book.asked.lock().unwrap().len();
    let mut app = App::new(dir.path());
    let compounds = Shelf::Compounds;
    // A yes to the maps is none to this.
    app.act(Command::Map { action: MapEdit::Open { step: None }, gesture: 0 });
    app.act(Command::Map { action: MapEdit::Agree, gesture: 0 });
    let m = act(&mut app, MoleculeEdit::Open { step: None });
    assert!(!m.agreed && app.last.map.is_none());
    // The person sees who is really asked.
    assert_eq!(m.servers, [&at["http://".len()..]; 4]);
    for action in [MoleculeEdit::Search { shelf: compounds, text: "ringol".into() }, MoleculeEdit::Get { shelf: compounds, id: "77".into() }, MoleculeEdit::Get { shelf: Shelf::Entries, id: "9TST".into() }] {
        let s = slow(&mut app, action);
        assert!(s.warning.is_some() && s.steps.is_empty() && s.molecule.unwrap().found.is_empty());
    }
    assert_eq!(asked(), 0);
    assert!(act(&mut app, MoleculeEdit::Agree).agreed);
    assert_eq!(asked(), 0);

    let m = slow(&mut app, MoleculeEdit::Search { shelf: compounds, text: " ringol ".into() }).molecule.unwrap();
    assert!(!m.nothing && m.found.len() == 1 && m.found[0].title == "Ringol" && m.found[0].id == "77", "{:?}", app.last);
    assert!(book.asked.lock().unwrap().iter().all(|a| !a.contains("two") && a.contains("ringol")));
    let s = slow(&mut app, MoleculeEdit::Get { shelf: compounds, id: "77".into() });
    fine(&s);
    let m = s.molecule.unwrap();
    assert_eq!((m.name.as_str(), s.bodies.len(), m.found.len(), m.source), ("Ringol", 1, 1, Some(compounds)));
    // What was found before does not belong to a search that failed.
    let s = slow(&mut app, MoleculeEdit::Search { shelf: compounds, text: "broken".into() });
    assert!(s.warning.is_some() && s.molecule.unwrap().found.is_empty());
    assert_eq!(slow(&mut app, MoleculeEdit::Search { shelf: compounds, text: "ringol".into() }).molecule.unwrap().found.len(), 1);
    let m = slow(&mut app, MoleculeEdit::Search { shelf: compounds, text: "nothing".into() }).molecule.unwrap();
    assert!(m.nothing && m.found.is_empty() && app.last.warning.is_none(), "{:?}", app.last.warning);
    let m = act(&mut app, MoleculeEdit::Search { shelf: compounds, text: "".into() });
    assert!(!m.nothing && m.busy.is_none());

    // Whatever takes long can be stopped, and the model stays.
    *book.slow.lock().unwrap() = true;
    let m = slow(&mut app, MoleculeEdit::Search { shelf: compounds, text: "ringol".into() }).molecule.unwrap();
    assert_eq!(m.found.len(), 1);
    let m = act(&mut app, MoleculeEdit::Search { shelf: compounds, text: "another".into() });
    assert!(m.busy.is_some() && m.found.is_empty());
    let m = act(&mut app, MoleculeEdit::Cancel);
    assert!(m.busy.is_none() && m.found.is_empty());
    for end in [MoleculeEdit::Cancel, MoleculeEdit::Close] {
        let n = asked();
        app.act(Command::Molecule { action: MoleculeEdit::Get { shelf: compounds, id: "78".into() }, gesture: 0 });
        assert!(app.last.molecule.as_ref().unwrap().busy.is_some());
        let start = Instant::now();
        while asked() == n && start.elapsed().as_secs() < 10 {
            std::thread::sleep(Duration::from_millis(20));
        }
        let start = Instant::now();
        let s = app.act(Command::Molecule { action: end, gesture: 0 });
        assert!(start.elapsed().as_secs() < 5 && s.molecule.is_none_or(|m| m.busy.is_none()) && s.bodies.len() == 1 && s.warning.is_none());
    }
    // The yes is kept.
    let mut app = App::new(dir.path());
    assert!(act(&mut app, MoleculeEdit::Open { step: None }).agreed);
}

/// Shows what becomes of a real file. Only by hand: `EKCAD_MOLECULE=a.cif cargo test … -- --ignored real_file --nocapture`.
/// `EKCAD_KEEP=a.ekcad` keeps the design.
#[test]
#[ignore]
fn real_file() {
    let path = PathBuf::from(std::env::var("EKCAD_MOLECULE").expect("EKCAD_MOLECULE, a file with a molecule"));
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    act(&mut app, MoleculeEdit::Open { step: None });
    let wait = |app: &mut App, what: &str, start: Instant, done: &dyn Fn(&State) -> bool| {
        while !done(&app.last) && start.elapsed().as_secs() < 200 {
            while let Ok(s) = app.states.recv_timeout(Duration::from_millis(50)) {
                app.last = s;
            }
        }
        println!("{what}: {:.2} s", start.elapsed().as_secs_f64());
    };
    let start = Instant::now();
    app.send(Command::Molecule { action: MoleculeEdit::File { path }, gesture: 0 });
    wait(&mut app, "read", start, &|s| s.warning.is_some() || s.molecule.as_ref().unwrap().step.is_some());
    let idle = |s: &State| s.busy.is_none();
    wait(&mut app, "built", start, &idle);
    let m = app.last.molecule.clone().unwrap();
    println!("{:?} {} {:?}\n{:?}\n{:?} {:?}", app.last.warning, m.name, m.facts.rows, m.facts.units.iter().map(|u| (&u.key, &u.shown, u.atoms)).take(12).collect::<Vec<_>>(), app.last.steps.first().map(|s| (&s.problem, &s.note)), m.style.as_ref().map(|s| s.settings.iter().map(|s| format!("{}={:?}", s.setting.key, s.value)).collect::<Vec<_>>().join(" ")));
    app.shot("molecule-real");
    let (Some(step), Some(unit)) = (m.step, m.facts.units.first()) else { return };
    let start = Instant::now();
    app.send(Command::Molecule { action: MoleculeEdit::Rename { name: "Other".into() }, gesture: 0 });
    wait(&mut app, "renamed", start, &|s| s.molecule.as_ref().unwrap().name == "Other" && idle(s));
    if m.facts.units.len() > 1 {
        let start = Instant::now();
        app.send(Command::Molecule { action: MoleculeEdit::Unit { key: unit.key.clone(), on: false }, gesture: 0 });
        wait(&mut app, "one part less", start, &|s| shown(s.molecule.as_ref().unwrap()).len() < m.facts.units.len() && idle(s));
    }
    let path = dir.path().join("a.ekcad");
    app.send(Command::Save { path: path.clone() });
    wait(&mut app, "saved", Instant::now(), &|s| s.path.is_some());
    println!("{} bytes", std::fs::metadata(&path).unwrap().len());
    if let Ok(keep) = std::env::var("EKCAD_KEEP") {
        std::fs::copy(&path, keep).unwrap();
    }
    let start = Instant::now();
    app.send(Command::Open { path });
    wait(&mut app, "opened", start, &|s| s.molecule.is_none() && !s.bodies.is_empty() && idle(s));
    let start = Instant::now();
    app.send(Command::EditStep { step });
    wait(&mut app, "facts are there", start, &|s| s.molecule.as_ref().is_some_and(|m| !m.facts.units.is_empty()));
}
