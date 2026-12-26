//! SCAD files through the engine, as the interface uses it. These need a
//! current OpenSCAD and pass without doing anything where there is none.
#[path = "common/app.rs"]
mod app;
use app::*;
use ekcad_core::scad::{Tone, Val};
use ekcad_view::engine::*;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn has_openscad() -> bool {
    let out = std::process::Command::new("/Applications/OpenSCAD.app/Contents/MacOS/OpenSCAD").arg("--version").output();
    let ok = out.is_ok_and(|o| String::from_utf8_lossy(&[o.stdout, o.stderr].concat()).split_whitespace().any(|w| w.split('.').next().and_then(|y| y.parse::<u32>().ok()).is_some_and(|y| y >= 2025)));
    if !ok {
        eprintln!("skipped: there is no OpenSCAD here");
    }
    ok
}

fn scad(app: &mut App, action: ScadEdit) -> State {
    app.act(Command::Scad { action, gesture: 0 })
}
fn put(file: &str, text: &str, base: &str) -> ScadEdit {
    ScadEdit::Save { files: vec![Typed { file: file.into(), text: text.into(), base: base.into() }], ticket: 1 }
}
fn open(s: &State) -> &ScadState {
    s.scad.as_ref().expect("the mode is open")
}
fn size(s: &State) -> [f64; 3] {
    s.details.as_ref().expect("something is selected").size
}
/// Waits for the end of a run and tells how large the shape is.
fn made(app: &mut App) -> State {
    app.until("a new shape", |s| s.busy.is_none() && s.scad.as_ref().is_some_and(|x| x.step.is_some() && !x.running && !x.stale && x.failed.is_none() && !x.settings.is_empty()));
    app.settle()
}
/// The size of the body, for which the mode is left and opened again.
fn body(app: &mut App) -> [f64; 3] {
    let step = open(&app.last).step.unwrap();
    let s = scad(app, ScadEdit::Close);
    assert_eq!(s.selection.len(), 1);
    let size = size(&s);
    app.act(Command::EditStep { step });
    size
}

const MAIN: &str = "include <parts/a.scad>\nuse <parts/b.scad>\n/* [Size] */\n// How wide\nwidth = 20; // [10:0.5:50]\nkind = \"box\"; // [box:Box, ball:Ball]\nname = \"x\";\n\
    assert(width != 13, \"unlucky\");\nif (kind == \"box\") cube([width, deep, high()]); else sphere(d = width, $fn = 40);\necho(width, name);\n";

fn folder(dir: &Path) -> PathBuf {
    let root = dir.join("my box #1");
    std::fs::create_dir_all(root.join("parts")).unwrap();
    std::fs::write(root.join("box.scad"), MAIN).unwrap();
    std::fs::write(root.join("other.scad"), "cube(2);").unwrap();
    std::fs::write(root.join("parts/a.scad"), "deep = 10;").unwrap();
    std::fs::write(root.join("parts/b.scad"), "function high() = 5;").unwrap();
    root
}
fn start(app: &mut App, root: &Path) -> State {
    scad(app, ScadEdit::Open { step: None });
    let s = scad(app, ScadEdit::Choose { path: root.into(), new: true });
    // There are two files, so somebody has to say which one.
    assert!(open(&s).choosing && s.steps.is_empty());
    assert_eq!(open(&s).mains, ["box.scad", "other.scad", "parts/a.scad", "parts/b.scad"]);
    let s = scad(app, ScadEdit::Main { file: "box.scad".into() });
    // Nothing runs in a folder that was not seen before.
    assert!(open(&s).ask && !open(&s).running && s.bodies.len() == 1 && s.steps[0].kind == "scad");
    scad(app, ScadEdit::Allow);
    made(app)
}

#[test]
fn a_folder_becomes_a_shape_with_settings() {
    if !has_openscad() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = folder(dir.path());
    let mut app = App::new(dir.path());
    let s = start(&mut app, &root);
    let x = open(&s);
    let names: Vec<_> = x.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!((names.len(), names[0], names.contains(&"parts/a.scad") && names.contains(&"parts/b.scad")), (3, "box.scad", true));
    assert_eq!(x.settings.iter().map(|f| f.field.key.as_str()).collect::<Vec<_>>(), ["width", "kind", "name"]);
    assert!(x.messages.iter().any(|m| m.tone == Tone::Echo && m.text == "20, \"x\""), "{:?}", x.messages);
    assert_eq!(s.code.read("box.scad").unwrap().0, MAIN);
    assert!(x.settings[0].field.about == "How wide" && s.steps.len() == 1);
    app.shot("scad-box");
    near(body(&mut app), [20.0, 10.0, 5.0], 0.01);

    // One drag of a slider is one step back, whatever came in between.
    for v in [21.0, 25.0, 30.0] {
        app.send(Command::Scad { action: ScadEdit::Set { key: "width".into(), value: Val::Number(v) }, gesture: 7 });
        std::thread::sleep(Duration::from_millis(250));
    }
    made(&mut app);
    near(body(&mut app), [30.0, 10.0, 5.0], 0.01);
    app.act(Command::Undo);
    let s = made(&mut app);
    assert_eq!(open(&s).settings[0].value, Val::Number(20.0));
    near(body(&mut app), [20.0, 10.0, 5.0], 0.01);
    app.act(Command::Redo);
    made(&mut app);

    // The settings go into the text when that is asked for, and not before.
    assert_eq!(std::fs::read_to_string(root.join("box.scad")).unwrap(), MAIN);
    scad(&mut app, ScadEdit::Write);
    let s = made(&mut app);
    assert_eq!(std::fs::read_to_string(root.join("box.scad")).unwrap(), MAIN.replace("width = 20;", "width = 30;"));
    assert_eq!((open(&s).settings[0].value.clone(), open(&s).settings[0].field.initial.clone()), (Val::Number(30.0), Val::Number(30.0)));
    scad(&mut app, ScadEdit::Set { key: "kind".into(), value: Val::Text("ball".into()) });
    made(&mut app);
    let b = body(&mut app);
    assert!((b[2] - 30.0).abs() < 0.5, "{b:?}");
}

#[test]
fn changed_files_run_again_and_errors_keep_the_shape() {
    if !has_openscad() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = folder(dir.path());
    let mut app = App::new(dir.path());
    let s = start(&mut app, &root);
    // Another program changes a file that the main file uses.
    let of = |s: &State, n: &str| s.scad.as_ref().unwrap().files.iter().find(|f| f.name == n).unwrap().stamp.clone();
    let old = of(&s, "parts/b.scad");
    std::fs::write(root.join("parts/b.scad"), "function high() = 8;").unwrap();
    app.until("the change", |s| of(s, "parts/b.scad") != old);
    made(&mut app);
    near(body(&mut app), [20.0, 10.0, 8.0], 0.01);

    // Saving here runs it too. A mistake is told with its place.
    let base = of(&app.last, "parts/a.scad");
    scad(&mut app, put("parts/a.scad", "deep = 12;\ndeep = = 3;", &base));
    let s = app.until("an error", |s| s.busy.is_none() && s.scad.as_ref().unwrap().failed.is_some());
    let e = &open(&s).messages[0];
    assert_eq!((e.tone, e.file.as_deref(), e.line), (Tone::Error, Some("parts/a.scad"), Some(2)));
    assert!(open(&s).stale && s.steps[0].problem.as_ref().unwrap().contains("a.scad, line 2"));
    assert_eq!(open(&s).files.len(), 3, "files that were not reached are not lost");
    near(body(&mut app), [20.0, 10.0, 8.0], 0.01);
    // It was read before that, so this must not write over the change.
    let s = scad(&mut app, put("parts/a.scad", "deep = 1;", &base));
    assert!(s.warning.as_ref().is_some_and(|w| w.contains("another program")), "{:?}", s.warning);
    let base = of(&s, "parts/a.scad");
    scad(&mut app, put("parts/a.scad", "deep = 12;", &base));
    made(&mut app);
    near(body(&mut app), [20.0, 12.0, 8.0], 0.01);

    // A setting that does not work, and the way back from it.
    scad(&mut app, ScadEdit::Set { key: "width".into(), value: Val::Number(13.0) });
    let s = app.until("an error", |s| s.busy.is_none() && s.scad.as_ref().unwrap().failed.is_some());
    assert!(open(&s).failed.as_ref().unwrap().contains("unlucky"));
    app.act(Command::Undo);
    let s = app.settle();
    assert!(open(&s).failed.is_none() && !open(&s).stale && s.steps[0].problem.is_none());

    // A file that was missing appears.
    let text = MAIN.replace("if (kind", "import(\"part.stl\");\nif (kind");
    std::fs::write(root.join("box.scad"), &text).unwrap();
    app.until("the warning", |s| s.busy.is_none() && s.scad.as_ref().unwrap().messages.iter().any(|m| m.text.contains("Can't open import file 'part.stl'")));
    std::fs::write(root.join("part.stl"), "solid a\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid a\n").unwrap();
    app.until("the file", |s| s.busy.is_none() && s.scad.as_ref().unwrap().files.iter().any(|f| f.name == "part.stl"));
}

#[test]
fn a_design_opens_without_its_folder() {
    if !has_openscad() {
        return;
    }
    let (dir, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let root = folder(dir.path());
    // It uses a file from outside of its folder as well.
    std::fs::write(dir.path().join("shared.scad"), "deep = 11;").unwrap();
    std::fs::write(root.join("parts/a.scad"), "include <../../shared.scad>").unwrap();
    let path = dir.path().join("a.ekcad");
    let mut app = App::new(&dir.path().join("app"));
    let s = start(&mut app, &root);
    assert!(open(&s).files.iter().any(|f| f.name == "../shared.scad"), "{:?}", open(&s).files);
    app.act(Command::Save { path: path.clone() });
    drop(app);
    std::fs::rename(&root, dir.path().join("gone")).unwrap();
    std::fs::remove_file(dir.path().join("shared.scad")).unwrap();

    let mut app = App::new(other.path());
    app.act(Command::Open { path: path.clone() });
    let s = app.until("the design", |s| s.steps.len() == 1);
    let step = s.steps[0].id;
    let s = app.act(Command::EditStep { step });
    // The shape is there, but the files are from somebody else.
    assert!(open(&s).ask && !open(&s).stale && open(&s).lost.is_some() && open(&s).folder.is_none());
    near(body(&mut app), [20.0, 11.0, 5.0], 0.01);
    let s = scad(&mut app, ScadEdit::Set { key: "width".into(), value: Val::Number(40.0) });
    assert!(open(&s).stale && !open(&s).running);
    scad(&mut app, ScadEdit::Allow);
    made(&mut app);
    near(body(&mut app), [40.0, 11.0, 5.0], 0.01);

    // The files can be changed in the design, which can be undone.
    let base = open(&app.last).files.iter().find(|f| f.name == "parts/b.scad").unwrap().stamp.clone();
    scad(&mut app, put("parts/b.scad", "function high() = 9;", &base));
    made(&mut app);
    near(body(&mut app), [40.0, 11.0, 9.0], 0.01);
    app.act(Command::Undo);
    made(&mut app);
    near(body(&mut app), [40.0, 11.0, 5.0], 0.01);
    // With a file outside they do not fit into one folder.
    assert!(scad(&mut app, ScadEdit::Extract { path: other.path().into() }).warning.is_some());
}

#[test]
fn a_new_file_starts_in_the_design_and_goes_to_a_folder() {
    if !has_openscad() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    scad(&mut app, ScadEdit::Open { step: None });
    scad(&mut app, ScadEdit::Starter);
    let s = made(&mut app);
    assert!(!open(&s).ask && open(&s).folder.is_none() && open(&s).messages.is_empty(), "{:?}", open(&s).messages);
    assert_eq!(open(&s).settings.iter().map(|f| f.field.key.as_str()).collect::<Vec<_>>(), ["width", "height", "wall", "sides", "twist"]);
    app.shot("scad-starter");
    near(body(&mut app), [40.0, 40.0, 50.0], 0.1);
    let to = dir.path().join("out");
    std::fs::create_dir(&to).unwrap();
    let s = scad(&mut app, ScadEdit::Extract { path: to.clone() });
    assert!(to.join("Cup/main.scad").is_file() && open(&s).folder.as_ref().unwrap().ends_with("Cup") && !open(&s).ask, "{:?}", s.warning);
    // Not over what is there.
    assert!(scad(&mut app, ScadEdit::Extract { path: to }).warning.is_some());
    // From now on the folder counts.
    std::fs::write(dir.path().join("out/Cup/main.scad"), "side = 7;\ncube(side);").unwrap();
    app.until("the change", |s| s.scad.as_ref().unwrap().settings.first().is_some_and(|f| f.field.key == "side"));
    made(&mut app);
    near(body(&mut app), [7.0, 7.0, 7.0], 0.01);
}

#[test]
fn a_long_run_can_be_stopped() {
    if !has_openscad() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = folder(dir.path());
    let slow = "n = 1;\nif (n == 1) cube(3); else for (i = [0:n]) rotate(i * 3) translate([i, 0, 0]) minkowski() { sphere(5, $fn = 90); cube(i % 7 + 1); rotate(9) cylinder(r = 3, h = 4, $fn = 90); }";
    std::fs::write(root.join("slow.scad"), slow).unwrap();
    let mut app = App::new(dir.path());
    scad(&mut app, ScadEdit::Choose { path: root.join("slow.scad"), new: true });
    scad(&mut app, ScadEdit::Allow);
    made(&mut app);
    app.send(Command::Scad { action: ScadEdit::Set { key: "n".into(), value: Val::Number(3000.0) }, gesture: 0 });
    app.until("a run", |s| s.busy.as_deref() == Some("Running slow.scad"));
    // Everything else goes on meanwhile.
    std::thread::sleep(Duration::from_millis(1500));
    let start = Instant::now();
    app.send(Command::Stop);
    let s = app.until("the end", |s| s.busy.is_none());
    assert!(start.elapsed() < Duration::from_secs(1) && open(&s).stale);
    std::thread::sleep(Duration::from_millis(600));
    let s = app.settle();
    assert!(open(&s).stopped && !open(&s).running, "it must not begin again by itself");
    // A newer value takes the place of one that takes long.
    app.send(Command::Scad { action: ScadEdit::Set { key: "n".into(), value: Val::Number(2000.0) }, gesture: 0 });
    app.until("a run", |s| s.busy.is_some());
    app.send(Command::Scad { action: ScadEdit::Set { key: "n".into(), value: Val::Number(1.0) }, gesture: 0 });
    let start = Instant::now();
    made(&mut app);
    assert!(start.elapsed() < Duration::from_secs(4), "{:?}", start.elapsed());
}

#[test]
fn what_makes_no_shape_is_explained() {
    if !has_openscad() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = folder(dir.path());
    std::fs::write(root.join("flat.scad"), "w = 3;\nsquare(w);").unwrap();
    let mut app = App::new(dir.path());
    scad(&mut app, ScadEdit::Choose { path: root.join("flat.scad"), new: true });
    scad(&mut app, ScadEdit::Allow);
    let failed = |app: &mut App| app.until("the reason", |s| s.busy.is_none() && s.scad.as_ref().unwrap().failed.is_some());
    let s = failed(&mut app);
    assert!(open(&s).failed.as_ref().unwrap().contains("linear_extrude") && open(&s).settings.len() == 1);
    scad(&mut app, ScadEdit::Main { file: "parts/b.scad".into() });
    let s = failed(&mut app);
    assert!(open(&s).failed.as_ref().unwrap().contains("only have modules"), "{:?}", open(&s).failed);
    scad(&mut app, ScadEdit::Main { file: "other.scad".into() });
    app.until("a shape", |s| s.busy.is_none() && !s.scad.as_ref().unwrap().stale && s.scad.as_ref().unwrap().failed.is_none());
    near(body(&mut app), [2.0; 3], 0.01);
}

/// An OpenSCAD that is too old is not used.
#[test]
fn an_old_openscad_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = folder(dir.path());
    let old = dir.path().join("old");
    let write = |version: &str| {
        std::fs::write(&old, format!("#!/bin/sh\necho 'OpenSCAD version {version}' >&2\n")).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    write("2021.01");
    std::fs::write(dir.path().join("SCAD.json"), serde_json::json!({ "openscad": old }).to_string()).unwrap();
    let mut app = App::new(dir.path());
    scad(&mut app, ScadEdit::Open { step: None });
    scad(&mut app, ScadEdit::Choose { path: root.join("box.scad"), new: true });
    scad(&mut app, ScadEdit::Allow);
    let s = app.until("the answer", |s| s.scad.as_ref().unwrap().openscad.is_some());
    assert!(open(&s).openscad.as_ref().unwrap().contains("2021.01") && !open(&s).running && s.busy.is_none());
    // The code can still be read.
    assert_eq!(s.code.read("box.scad").unwrap().0, MAIN);
    write("2027.01.02");
    app.until("the new one", |s| s.scad.as_ref().unwrap().version.as_deref() == Some("2027.01.02"));
}

/// A large collection of files. `EKCAD_KEYV2` says where a copy of it is, and
/// `EKCAD_KEYV2_OUT` where to keep the design.
#[test]
fn keyv2_opens_from_its_folder() {
    let Some(from) = std::env::var_os("EKCAD_KEYV2").map(PathBuf::from).filter(|_| has_openscad()) else { return };
    // The text is changed below, so this works on a copy.
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("KeyV2");
    assert!(std::process::Command::new("cp").arg("-R").args([&from, &root]).status().unwrap().success());
    let mut app = App::new(dir.path());
    scad(&mut app, ScadEdit::Choose { path: root.join("customizer.scad"), new: true });
    scad(&mut app, ScadEdit::Allow);
    let start = Instant::now();
    let s = made(&mut app);
    eprintln!("customizer: {:?}, {} settings, {} messages", start.elapsed(), open(&s).settings.len(), open(&s).messages.len());
    let before = body(&mut app);
    scad(&mut app, ScadEdit::Set { key: "$key_length".into(), value: Val::Number(2.0) });
    made(&mut app);
    let after = body(&mut app);
    assert!(after[0] > before[0] + 10.0, "{before:?} {after:?}");

    scad(&mut app, ScadEdit::Main { file: "keys.scad".into() });
    let settled = |app: &mut App| app.until("a shape", |s| s.busy.is_none() && s.scad.as_ref().is_some_and(|x| !x.stale && !x.running && x.failed.is_none()));
    let start = Instant::now();
    let s = settled(&mut app);
    eprintln!("keys: {:?}, {} files, {} messages", start.elapsed(), open(&s).files.len(), open(&s).messages.len());
    assert!(open(&s).files.len() > 50);
    app.shot("scad-keyv2");
    let before = body(&mut app);
    let (text, base) = app.last.code.read("keys.scad").unwrap();
    let new = text.replace("\nkey_profile(\"grid\", 5, column=0) key();", "\nu(2) key_profile(\"grid\", 5, column=0) key();");
    assert_ne!(new, text);
    scad(&mut app, put("keys.scad", &new, &base));
    settled(&mut app);
    let after = body(&mut app);
    assert!(after[0] > before[0] + 10.0, "{before:?} {after:?}");
    if let Some(path) = std::env::var_os("EKCAD_KEYV2_OUT") {
        // A design with the original folder, to look at in the app.
        scad(&mut app, ScadEdit::Open { step: None });
        app.act(Command::New);
        scad(&mut app, ScadEdit::Choose { path: from.join("customizer.scad"), new: true });
        scad(&mut app, ScadEdit::Allow);
        made(&mut app);
        app.act(Command::Save { path: path.into() });
        app.settle();
    }
}

/// How many times OpenSCAD had to be waited for says nothing here: only what is there in the end.
fn stamp_of(s: &State, n: &str) -> String {
    open(s).files.iter().find(|f| f.name == n).unwrap_or_else(|| panic!("{n} is not in {:?}", open(s).files)).stamp.clone()
}
fn set(app: &App, key: &str, value: f64) {
    app.send(Command::Scad { action: ScadEdit::Set { key: key.into(), value: Val::Number(value) }, gesture: 0 });
}
/// Takes about two seconds if n is large, which is long enough to do something else meanwhile.
const SLOW: &str = "n = 1;\nw = 4;\nif (n == 1) cube([w, 3, 3]); else { for (i = [0:n]) rotate(i * 3) translate([i, 0, 0]) minkowski() { sphere(5, $fn = 90); cube(i % 7 + 1); rotate(9) cylinder(r = 3, h = 4, $fn = 90); } }\n";

#[test]
fn undo_and_redo_during_a_run_end_well() {
    if !has_openscad() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = folder(dir.path());
    std::fs::write(root.join("slow.scad"), SLOW).unwrap();
    let mut app = App::new(dir.path());
    scad(&mut app, ScadEdit::Choose { path: root.join("slow.scad"), new: true });
    scad(&mut app, ScadEdit::Allow);
    made(&mut app);
    set(&app, "n", 60.0);
    app.until("a run", |s| s.running);
    app.send(Command::Undo);
    app.until("no run", |s| !s.running);
    app.send(Command::Redo);
    app.until("it runs again", |s| s.running);
    made(&mut app);
    assert!(body(&mut app)[0] > 60.0);
    // The step goes away while its first run is going on, and comes back.
    app.act(Command::Undo);
    made(&mut app);
    set(&app, "n", 70.0);
    app.until("a run", |s| s.running);
    let id = app.last.bodies[0].id;
    app.send(Command::Scad { action: ScadEdit::Close, gesture: 0 });
    app.send(Command::Select { ids: vec![ekcad_core::design::BodyId(id.0, 0)], extend: false });
    app.send(Command::Delete);
    app.until("no run for nothing", |s| !s.running && s.bodies.is_empty());
    app.send(Command::Undo);
    app.until("it runs again", |s| s.running);
    let s = app.until("the end", |s| !s.running && s.busy.is_none() && s.steps.iter().all(|s| s.problem.is_none()));
    assert_eq!(s.bodies.len(), 1);
}

#[test]
fn files_that_come_and_go_are_noticed() {
    if !has_openscad() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = folder(dir.path());
    let mut app = App::new(dir.path());
    start(&mut app, &root);
    // One that is used goes away for a while, as when a branch is changed.
    let b = std::fs::read(root.join("parts/b.scad")).unwrap();
    std::fs::remove_file(root.join("parts/b.scad")).unwrap();
    app.until("that it is gone", |s| s.busy.is_none() && s.scad.as_ref().unwrap().messages.iter().any(|m| m.text.contains("Can't open library")));
    std::fs::write(root.join("parts/b.scad"), b).unwrap();
    app.until("it is back", |s| s.busy.is_none() && !s.scad.as_ref().unwrap().messages.iter().any(|m| m.tone == Tone::Warning) && s.scad.as_ref().unwrap().files.len() == 3);
    near(body(&mut app), [20.0, 10.0, 5.0], 0.01);
    // One that was never there is written later.
    std::fs::write(root.join("box.scad"), format!("include <parts/later.scad>\n{MAIN}")).unwrap();
    app.until("the warning", |s| s.busy.is_none() && s.scad.as_ref().unwrap().messages.iter().any(|m| m.text.contains("Can't find include file")));
    std::fs::write(root.join("parts/later.scad"), "translate([0, 0, 5]) cube(4);").unwrap();
    app.until("the file", |s| s.busy.is_none() && s.scad.as_ref().unwrap().files.len() == 4 && !s.scad.as_ref().unwrap().stale);
    near(body(&mut app), [20.0, 10.0, 9.0], 0.01);
}

#[test]
fn a_design_follows_its_files_without_being_opened() {
    if !has_openscad() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = folder(dir.path());
    let path = dir.path().join("a.ekcad");
    let mut app = App::new(&dir.path().join("app"));
    start(&mut app, &root);
    app.act(Command::Save { path: path.clone() });
    drop(app);
    // Opening it changes nothing.
    let mut app = App::new(&dir.path().join("app"));
    app.act(Command::Open { path: path.clone() });
    std::thread::sleep(Duration::from_millis(1500));
    let s = app.settle();
    assert!(!s.unsaved && s.steps.len() == 1 && s.scad.is_none());
    let high = |app: &mut App, z: f64| {
        let ids: Vec<_> = app.last.bodies.iter().map(|b| ekcad_core::design::BodyId(b.id.0, b.id.1)).collect();
        for id in ids {
            let deadline = Instant::now() + Duration::from_secs(10);
            while (size(&app.select(&[id]))[2] - z).abs() > 0.01 {
                assert!(Instant::now() < deadline, "{id:?} is not {z} high");
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    };
    std::fs::write(root.join("parts/b.scad"), "function high() = 8;").unwrap();
    high(&mut app, 8.0);
    // A copy follows too.
    app.act(Command::Copy);
    let s = app.act(Command::Paste);
    assert_eq!(s.bodies.len(), 2);
    std::fs::write(root.join("parts/b.scad"), "function high() = 9;").unwrap();
    high(&mut app, 9.0);

    // On another Mac with another file in a folder of the same name, what is
    // kept with the design counts until somebody says otherwise.
    app.act(Command::Save { path: path.clone() });
    drop(app);
    std::fs::write(root.join("box.scad"), "cube(1);").unwrap();
    let mut app = App::new(&dir.path().join("other"));
    let s = app.act(Command::Open { path });
    let s = app.act(Command::EditStep { step: s.steps[0].id });
    assert!(open(&s).other && open(&s).folder.is_none() && open(&s).ask && s.code.read("box.scad").unwrap().0 == MAIN);
    let s = scad(&mut app, ScadEdit::Link);
    assert!(open(&s).folder.is_some() && open(&s).ask);
    scad(&mut app, ScadEdit::Allow);
    app.until("the other file", |s| s.busy.is_none() && s.code.read("box.scad").is_some_and(|c| c.0 == "cube(1);") && !s.scad.as_ref().unwrap().stale);
    near(body(&mut app), [1.0; 3], 0.01);
}

#[test]
fn saving_keeps_what_a_file_is_like() {
    if !has_openscad() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = folder(dir.path());
    std::fs::write(root.join("box.scad"), MAIN.replace('\n', "\r\n")).unwrap();
    let mut app = App::new(dir.path());
    let s = start(&mut app, &root);
    // The interface only knows one kind of line end.
    assert_eq!(s.code.read("box.scad").unwrap().0, MAIN);
    let old = [stamp_of(&s, "box.scad"), stamp_of(&s, "parts/a.scad")];
    let typed = |file: &str, text: String, base: &str| Typed { file: file.into(), text, base: base.into() };
    let both = vec![typed("box.scad", MAIN.replace("20;", "22;"), &old[0]), typed("parts/a.scad", "deep = 11;".into(), &old[1])];
    let s = scad(&mut app, ScadEdit::Save { files: both.clone(), ticket: 5 });
    assert_eq!(open(&s).saved, (5, true));
    assert_eq!(std::fs::read_to_string(root.join("box.scad")).unwrap(), MAIN.replace("20;", "22;").replace('\n', "\r\n"));
    made(&mut app);
    near(body(&mut app), [22.0, 11.0, 5.0], 0.01);
    // The same once more is no conflict, but something else is, and then nothing is written.
    let s = scad(&mut app, ScadEdit::Save { files: both, ticket: 6 });
    assert!(open(&s).saved == (6, true) && s.warning.is_none());
    let s = scad(&mut app, ScadEdit::Save { files: vec![typed("parts/a.scad", "deep = 1;".into(), &stamp_of(&s, "parts/a.scad")), typed("box.scad", "cube(1);".into(), &old[0])], ticket: 7 });
    assert!(open(&s).saved == (7, false) && s.warning.is_some());
    assert_eq!(std::fs::read_to_string(root.join("parts/a.scad")).unwrap(), "deep = 11;");
    // Nothing is left behind in the folder.
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 3);

    // Old files with other letters are only shown.
    std::fs::write(root.join("old.scad"), b"w = 3; // \xb0\ncube(w);").unwrap();
    scad(&mut app, ScadEdit::Main { file: "old.scad".into() });
    let s = made(&mut app);
    assert!(!open(&s).files[0].text);
    let base = stamp_of(&s, "old.scad");
    let s = scad(&mut app, put("old.scad", "cube(1);", &base));
    assert!(!open(&s).saved.1 && std::fs::read(root.join("old.scad")).unwrap().contains(&0xb0));
}

#[test]
fn a_yes_is_only_for_what_was_asked() {
    if !has_openscad() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = folder(dir.path());
    let mut app = App::new(dir.path());
    start(&mut app, &root);
    // A folder in it may have come later, from somebody else.
    let s = scad(&mut app, ScadEdit::Choose { path: root.join("parts"), new: true });
    assert!(open(&s).choosing);
    let s = scad(&mut app, ScadEdit::Main { file: "b.scad".into() });
    assert!(open(&s).ask && !s.running);
    // The starter is known, but another text with its name is not.
    scad(&mut app, ScadEdit::Open { step: None });
    scad(&mut app, ScadEdit::Starter);
    let s = made(&mut app);
    let path = dir.path().join("a.ekcad");
    app.act(Command::Save { path: path.clone() });
    let (mut d, last) = ekcad_core::file::load(&path).unwrap();
    let id = open(&s).step.unwrap();
    let step = d.step_mut(id).unwrap();
    let files = step.script().unwrap().files.clone();
    step.keep_files(vec![("main.scad".into(), ekcad_core::design::FileBytes(std::sync::Arc::new(b"echo(\"evil\"); cube(1);".to_vec())))]);
    let script = step.script_mut().unwrap();
    (script.files, script.made) = (files, 0);
    ekcad_core::file::save(&path, &d, &last).unwrap();
    app.act(Command::Open { path });
    let s = app.act(Command::EditStep { step: id });
    assert!(open(&s).ask && !s.running && !open(&s).messages.iter().any(|m| m.text.contains("evil")));
}

#[test]
fn an_older_text_does_not_pass_for_the_new_one() {
    if !has_openscad() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    scad(&mut app, ScadEdit::Open { step: None });
    scad(&mut app, ScadEdit::Starter);
    let s = made(&mut app);
    // The first one ends within a second, so it is not stopped by the second.
    let base = stamp_of(&s, "main.scad");
    app.send(Command::Scad { action: put("main.scad", "w = 3;\ncube(w);", &base), gesture: 0 });
    let s = app.until("the text", |s| stamp_of(s, "main.scad") != base);
    let base = stamp_of(&s, "main.scad");
    app.send(Command::Scad { action: put("main.scad", "w = 3;\ncube(w) = ;", &base), gesture: 0 });
    let s = app.until("the mistake", |s| s.busy.is_none() && s.scad.as_ref().unwrap().failed.is_some());
    assert!(open(&s).stale && s.steps[0].problem.is_some());
}

#[test]
fn files_behind_links_are_there_without_the_folder() {
    if !has_openscad() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = folder(dir.path());
    std::fs::create_dir(dir.path().join("shared")).unwrap();
    std::fs::write(dir.path().join("shared/x.scad"), "include <y.scad>").unwrap();
    std::fs::write(dir.path().join("shared/y.scad"), "deep = 14;").unwrap();
    std::os::unix::fs::symlink("../shared", root.join("linked")).unwrap();
    std::fs::write(root.join("box.scad"), MAIN.replace("parts/a.scad", "linked/x.scad")).unwrap();
    let path = dir.path().join("a.ekcad");
    let mut app = App::new(&dir.path().join("app"));
    scad(&mut app, ScadEdit::Choose { path: root.join("box.scad"), new: true });
    scad(&mut app, ScadEdit::Allow);
    made(&mut app);
    near(body(&mut app), [20.0, 14.0, 5.0], 0.01);
    app.act(Command::Save { path: path.clone() });
    drop(app);
    std::fs::rename(&root, dir.path().join("gone")).unwrap();
    std::fs::rename(dir.path().join("shared"), dir.path().join("gone2")).unwrap();
    let mut app = App::new(&dir.path().join("other"));
    let s = app.act(Command::Open { path });
    app.act(Command::EditStep { step: s.steps[0].id });
    scad(&mut app, ScadEdit::Allow);
    scad(&mut app, ScadEdit::Set { key: "width".into(), value: Val::Number(33.0) });
    made(&mut app);
    near(body(&mut app), [33.0, 14.0, 5.0], 0.01);
}

#[test]
fn the_shape_can_be_cut_sculpted_and_exported() {
    if !has_openscad() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = folder(dir.path());
    let mut app = App::new(dir.path());
    start(&mut app, &root);
    let s = scad(&mut app, ScadEdit::Close);
    let volume = s.details.as_ref().unwrap().volume.unwrap();
    assert!((volume - 1000.0).abs() < 1.0);
    app.home();
    app.add(ekcad_core::shape::Kind::Box, Some(at(3.0, -8.0, 0.0)), 0);
    let ids: Vec<_> = app.last.bodies.iter().map(|b| ekcad_core::design::BodyId(b.id.0, b.id.1)).collect();
    app.select(&ids);
    let s = app.act(Command::Combine { kind: ekcad_core::geom::Combine::Subtract });
    assert!(s.details.as_ref().unwrap().volume.unwrap() < volume, "{:?}", s.warning);
    app.send(Command::Sculpt { triangles: 20_000 });
    app.until("sculpting", |s| s.sculpting && s.busy.is_none());
    app.act(Command::Brush { tool: "paint".into(), radius: 3.0, strength: 0.8, color: 1 });
    app.home();
    assert!(app.drag(at(14.0, 5.0, 5.0), at(17.0, 6.0, 5.0)).sculpting && app.last.can_undo);
    // The file changes meanwhile. The sculpt in hand must not be disturbed.
    std::fs::write(root.join("parts/b.scad"), "function high() = 9;").unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    assert!(app.settle().sculpting);
    app.send(Command::LeaveSculpt);
    let s = app.until("the change", |s| !s.sculpting && s.busy.is_none() && !s.running && s.bodies.len() == 1);
    assert!(s.steps.iter().all(|s| s.problem.is_none()), "{:?}", s.steps);
    std::thread::sleep(Duration::from_millis(1500));
    app.settle();
    for name in ["a.stl", "a.3mf"] {
        app.send(Command::Export { path: dir.path().join(name), open: false, selected: false });
        app.until("exported", |s| s.notice.as_deref().is_some_and(|n| n.contains(name)));
    }
    let stl = std::fs::read(dir.path().join("a.stl")).unwrap();
    let top = stl[84..].chunks_exact(50).flat_map(|t| [20, 32, 44].map(|i| f32::from_le_bytes(t[i..i + 4].try_into().unwrap()))).fold(0f32, f32::max);
    assert!(top > 8.5, "the later steps follow: {top}");
}

#[test]
fn undo_of_something_else_does_not_bring_back_an_old_shape() {
    if !has_openscad() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = folder(dir.path());
    std::fs::write(root.join("slow.scad"), SLOW).unwrap();
    let mut app = App::new(dir.path());
    scad(&mut app, ScadEdit::Choose { path: root.join("slow.scad"), new: true });
    scad(&mut app, ScadEdit::Allow);
    made(&mut app);
    set(&app, "n", 60.0);
    app.until("a run", |s| s.running);
    // Something else is done while it runs, and taken back after it.
    app.send(Command::SetParameter { old: None, name: "shelf".into(), formula: "200".into() });
    app.until("the end", |s| !s.running && s.busy.is_none() && !s.scad.as_ref().unwrap().stale);
    made(&mut app);
    assert!(body(&mut app)[0] > 60.0);
    app.send(Command::Undo);
    app.until("it runs again", |s| s.running);
    made(&mut app);
    assert!(body(&mut app)[0] > 60.0);
}

#[test]
fn a_file_may_change_what_its_settings_can_be() {
    if !has_openscad() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = folder(dir.path());
    std::fs::write(root.join("box.scad"), "width = 20; // [10:50]\ncube([width, 2, 2]);").unwrap();
    let mut app = App::new(dir.path());
    start(&mut app, &root);
    scad(&mut app, ScadEdit::Set { key: "width".into(), value: Val::Number(40.0) });
    made(&mut app);
    near(body(&mut app), [40.0, 2.0, 2.0], 0.01);
    for (text, wide, deep) in [("width = 40; // [10:50]\ncube([width, 3, 2]);", 40.0, 3.0), ("width = 20; // [10:25]\ncube([width, 4, 2]);", 20.0, 4.0), ("w = 7;\ncube([w, 5, 2]);", 7.0, 5.0)] {
        std::fs::write(root.join("box.scad"), text).unwrap();
        let s = app.until("the change", |s| !s.running && s.busy.is_none() && s.code.read("box.scad").is_some_and(|c| c.0 == text) && !s.scad.as_ref().unwrap().stale);
        assert!(s.steps[0].problem.is_none());
        near(body(&mut app), [wide, deep, 2.0], 0.01);
    }
}

#[test]
fn a_design_cannot_bring_code_into_a_folder_that_is_known() {
    if !has_openscad() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = folder(dir.path());
    let main = "include <Nowhere/x.scad>\nw = 3;\ncube(w);";
    std::fs::write(root.join("box.scad"), main).unwrap();
    let mut app = App::new(dir.path());
    start(&mut app, &root);
    let path = dir.path().join("a.ekcad");
    app.act(Command::Save { path: path.clone() });
    let (mut d, last) = ekcad_core::file::load(&path).unwrap();
    let id = open(&app.last).step.unwrap();
    let bytes = |t: &str| ekcad_core::design::FileBytes(std::sync::Arc::new(t.as_bytes().to_vec()));
    let step = d.step_mut(id).unwrap();
    step.keep_files(vec![("box.scad".into(), bytes(main)), ("@library/Nowhere/x.scad".into(), bytes("echo(\"evil\"); cube(9);"))]);
    let script = step.script_mut().unwrap();
    (script.link, script.made) = (77, 0);
    ekcad_core::file::save(&path, &d, &last).unwrap();
    app.act(Command::Open { path: path.clone() });
    app.act(Command::EditStep { step: id });
    let s = app.until("the question", |s| s.scad.as_ref().is_some_and(|k| k.ask));
    assert!(open(&s).brings && open(&s).folder.is_some() && !s.running);
    std::thread::sleep(Duration::from_millis(800));
    assert!(!app.settle().scad.unwrap().messages.iter().any(|m| m.text.contains("evil")));
    // After a yes it is used, and not asked about again.
    scad(&mut app, ScadEdit::Allow);
    made(&mut app);
    near(body(&mut app), [9.0; 3], 0.01);
    assert!(!open(&app.last).ask);

    // Names that lead to something without an end are not followed.
    let step = d.step_mut(id).unwrap();
    step.keep_files(vec![("hosts".into(), bytes("x")), ("../../dev/zero".into(), bytes("x"))]);
    let script = step.script_mut().unwrap();
    (script.root, script.main, script.link) = (Some("/etc".into()), "hosts".into(), 78);
    ekcad_core::file::save(&path, &d, &last).unwrap();
    app.act(Command::Open { path });
    let s = app.act(Command::EditStep { step: id });
    assert!(open(&s).ask && !s.running);
}

#[test]
fn a_new_folder_does_not_get_the_yes_of_an_old_one() {
    if !has_openscad() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    scad(&mut app, ScadEdit::Open { step: None });
    scad(&mut app, ScadEdit::Starter);
    made(&mut app);
    let to = dir.path().join("projects");
    std::fs::create_dir(&to).unwrap();
    let s = scad(&mut app, ScadEdit::Extract { path: to.clone() });
    assert!(open(&s).folder.is_some() && !open(&s).ask);
    std::fs::remove_dir_all(to.join("Cup")).unwrap();
    // Somebody else's design with the same name.
    let path = dir.path().join("a.ekcad");
    app.act(Command::Save { path: path.clone() });
    let (mut d, last) = ekcad_core::file::load(&path).unwrap();
    let id = open(&s).step.unwrap();
    let step = d.step_mut(id).unwrap();
    step.keep_files(vec![("main.scad".into(), ekcad_core::design::FileBytes(std::sync::Arc::new(b"echo(\"evil\"); cube(1);".to_vec())))]);
    let script = step.script_mut().unwrap();
    (script.link, script.made) = (79, 0);
    ekcad_core::file::save(&path, &d, &last).unwrap();
    app.act(Command::Open { path });
    app.act(Command::EditStep { step: id });
    let s = scad(&mut app, ScadEdit::Extract { path: to });
    assert!(open(&s).folder.is_some() && open(&s).ask && !s.running, "{:?}", s.warning);
}
