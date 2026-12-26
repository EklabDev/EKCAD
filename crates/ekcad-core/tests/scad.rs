//! What a design keeps of a SCAD file.
use ekcad_core::design::{Design, FileBytes, Op, Out, stamp};
use ekcad_core::eval::Evaluator;
use ekcad_core::scad::*;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

const PARAM: &str = r#"{"parameters":[
 {"caption":"Width of it","group":"Size","initial":20.0,"max":50.0,"min":10.0,"name":"width","step":0.5,"type":"number"},
 {"group":"Look","initial":"round","name":"kind","options":[{"name":"Round one","value":"round"},{"name":"Square one","value":"square"}],"type":"string"},
 {"group":"Look","initial":true,"name":"on","type":"boolean"},
 {"group":"Look","initial":"abc","maxLength":8,"name":"short","type":"string"},
 {"group":"Look","initial":[1.0,2.0],"max":10.0,"min":0.0,"name":"v2","step":1.0,"type":"number"}],"title":"main"}"#;

fn script() -> Script {
    let mut s = Script { name: "Test".into(), main: "main.scad".into(), ..Default::default() };
    s.take_fields(read_fields(PARAM).unwrap(), 1);
    s
}

#[test]
fn settings_stay_within_what_the_file_allows() {
    let mut s = script();
    assert_eq!(s.parameter_set(), None);
    assert_eq!((s.fields[0].about.as_str(), s.fields[0].group.as_str(), s.fields[0].step), ("Width of it", "Size", Some(0.5)));
    s.set("width", Val::Number(99.0)).unwrap();
    assert_eq!(s.values["width"], Val::Number(50.0));
    s.set("short", Val::Text("a \"long\" text".into())).unwrap();
    assert_eq!(s.values["short"], Val::Text("a \"long\"".into()));
    s.set("v2", Val::List(vec![3.0, -1.0])).unwrap();
    for (key, bad) in [("kind", Val::Text("oval".into())), ("on", Val::Number(1.0)), ("v2", Val::List(vec![1.0])), ("width", Val::Number(f64::NAN)), ("gone", Val::On(true))] {
        assert!(s.set(key, bad).is_err(), "{key}");
    }
    let set: serde_json::Value = serde_json::from_str(&s.parameter_set().unwrap()).unwrap();
    assert_eq!(set["parameterSets"]["ekcad"], serde_json::json!({"width": "50", "short": "a \"long\"", "v2": "[3, 0]"}));
    // The value of the file is no change.
    s.set("width", Val::Number(20.0)).unwrap();
    assert!(!s.values.contains_key("width"));
    // Settings that the file has no more go away.
    s.take_fields(read_fields(PARAM).unwrap().into_iter().filter(|f| f.key != "v2").collect(), 2);
    assert_eq!(s.values.keys().collect::<Vec<_>>(), ["short"]);
}

#[test]
fn settings_are_written_into_the_text() {
    let text = "// width = 3;\nwidth = 20 ; // [10:50]\ninclude <a=b;c.scad>\n/* on = true; */ on=true;\nname = \"é; \\\" = x\"; v=[1, 2,3];\n\
        w2 = width * 2; module m(width = 5) { width = 7; on = false; }\nfunction f(a) = a == 1 ? 2 : 3;\nif (on) { width = 1; } neg = -4 /* less */;\n$fn = 12;\nwidth = 30;";
    let values: BTreeMap<String, Val> = [
        ("width", Val::Number(12.5)),
        ("on", Val::On(false)),
        ("name", Val::Text("a\"b\\ü".into())),
        ("v", Val::List(vec![4.0, 5.5, -6.0])),
        ("neg", Val::Number(-0.1)),
        ("$fn", Val::Number(64.0)),
    ]
    .map(|(k, v)| (k.to_string(), v))
    .into();
    let (new, left) = write_values(text, &values);
    assert!(left.is_empty());
    assert_eq!(
        new,
        "// width = 3;\nwidth = 12.5 ; // [10:50]\ninclude <a=b;c.scad>\n/* on = true; */ on=false;\nname = \"a\\\"b\\\\ü\"; v=[4, 5.5, -6];\n\
        w2 = width * 2; module m(width = 5) { width = 7; on = false; }\nfunction f(a) = a == 1 ? 2 : 3;\nif (on) { width = 1; } neg = -0.1 /* less */;\n$fn = 64;\nwidth = 12.5;"
    );
    // What is worked out is not overwritten.
    let both = [("w2".to_string(), Val::Number(1.0)), ("neg".to_string(), Val::Number(1.0))].into();
    let (new, left) = write_values(text, &both);
    assert!(left == ["w2"] && new.contains("neg = 1 /* less */") && new.contains("w2 = width * 2"));
    // All of these are settings for OpenSCAD too.
    let forms = "\u{feff}a = 0xFF;b = (4);c=-(4);d = [1, 2, /*x, */ 3];e = \"/* \\\" */\";f = - 4;";
    let all: BTreeMap<String, Val> = ["a", "b", "c", "d", "e", "f"].map(|k| (k.to_string(), Val::Number(1.0))).into();
    assert_eq!(write_values(forms, &all), ("\u{feff}a = 1;b = 1;c=1;d = 1;e = 1;f = 1;".into(), vec![]));
    for no in ["inf", "(1) + (2)", "[a]", "\"a\", \"b\"", "1 + 2", "-x", "nan"] {
        assert_eq!(write_values(&format!("a = {no};"), &[("a".to_string(), Val::Number(1.0))].into()).1, ["a"], "{no}");
    }
    // Odd and broken texts must not break anything.
    for odd in ["", "a", "a =", "a = \"x", "a = 1", "/* a = 1;", "é = 1; ü", "use <", "a = \"\\", ")]} a = 1;", "\"é\\é\" b"] {
        let _ = write_values(odd, &[("a".to_string(), Val::Number(1.0))].into());
    }
}

#[test]
fn what_openscad_says_is_understood() {
    let log = "ECHO: \"a\", 1\nGeometries in cache: 1\nWARNING: Ignoring unknown module 'foo' in file sub/b.scad, line 2\nWARNING: Ignoring unknown module 'foo' in file sub/b.scad, line 2\n\
        WARNING: Can't find include file 'no/such.scad'. in file t.scad, line 1\nWARNING: Can't open import file '/x/zz.stl', import() at line 2\nDEPRECATED: Old in file t.scad, line 9\n\
        ERROR: Assertion '(1 == 2)' failed: \"no good\" in file t.scad, line 1\nTRACE: called by 'assert' in file t.scad, line 1\nERROR: Current top level object is empty.\n";
    let all = read_log(log);
    let short: Vec<_> = all.iter().map(|m| (m.tone, m.file.as_deref(), m.line)).collect();
    use Tone::*;
    assert_eq!(short, [(Error, Some("t.scad"), Some(1)), (Trace, Some("t.scad"), Some(1)), (Warning, Some("sub/b.scad"), Some(2)), (Warning, Some("t.scad"), Some(1)), (Warning, None, None), (Echo, None, None), (Old, Some("t.scad"), Some(9))]);
    assert_eq!((all[0].text.as_str(), all[3].text.as_str()), ("Assertion '(1 == 2)' failed: \"no good\"", "Can't find include file 'no/such.scad'"));
    let many: String = (0..500).map(|i| format!("ECHO: {i}\n")).collect();
    let many = read_log(&many);
    assert_eq!((many.len(), many[100].text.as_str()), (101, "400 more like these"));

    let missing = read_missing("WARNING: Can't find include file 'no/such.scad'. in file sub/t.scad, line 1\nWARNING: Can't open library 'M/y.scad'. in file t.scad, line 4\n");
    assert_eq!(missing, [("M/y.scad".into(), Some("t.scad".into())), ("no/such.scad".into(), Some("sub/t.scad".into()))]);
    assert_eq!((lines_as("a\nb\n", "x\r\ny\r\nz"), lines_as("a\r\nb", "x\ny"), plain_lines("a\r\nb\rc")), ("a\r\nb\r\n".into(), "a\nb".into(), "a\nb\nc".into()));

    let deps = read_deps("../m.stl: \\\n\t/a/my\\ dir/x$h#.scad \\\n\tmain.scad");
    assert_eq!(deps, [Path::new("/a/my dir/x$h#.scad"), Path::new("main.scad")]);
}

#[test]
fn names_of_files_cannot_lead_anywhere() {
    assert_eq!(seen_from(Path::new("/a/b/c/x.scad"), Path::new("/a/b")), "c/x.scad");
    assert_eq!(seen_from(Path::new("/a/shared/../lib/x.scad"), Path::new("/a/b/c")), "../../lib/x.scad");
    for (name, up) in [("a.scad", Some(0)), ("a/b c.scad", Some(0)), ("../../a.scad", Some(2)), ("@library/m/x.scad", Some(0))] {
        assert_eq!(ups(name), up, "{name}");
    }
    for bad in ["", "/etc/x", "a/../../x", "..", "../..", "a//b", "./a", "a/..", "@library/../x", "@library//etc/x", "a\0b"] {
        assert_eq!(ups(bad), None, "{bad:?}");
    }
}

#[test]
fn a_design_keeps_the_files_and_the_result() {
    // A small pyramid as OpenSCAD writes it.
    let points = [[0f32, 0., 0.], [10., 0., 0.], [0., 10., 0.], [0., 0., 10.]];
    let mut stl = vec![0u8; 80];
    stl.extend(4u32.to_le_bytes());
    for t in [[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]] {
        stl.extend([0u8; 12]);
        t.iter().flat_map(|i: &usize| points[*i]).for_each(|v| stl.extend(v.to_le_bytes()));
        stl.extend([0u8; 2]);
    }
    let mut d = Design::default();
    let bytes = |t: &[u8]| FileBytes(Arc::new(t.to_vec()));
    let id = d.add(Op::Scad { script: script() }, vec![Out::default()]);
    let s = d.step_mut(id).unwrap();
    s.keep_files(vec![("main.scad".into(), bytes(b"cube(1);")), ("@library/m/x.png".into(), bytes(&[0, 1, 2]))]);
    let e = Evaluator::default().run(&d);
    assert!(e.bodies.is_empty() && e.problems[&id].contains("not made"), "{:?}", e.problems);

    let s = d.step_mut(id).unwrap();
    s.script_mut().unwrap().mesh = stamp(&stl);
    s.file = Some(bytes(&stl));
    let mut ev = Evaluator::default();
    let e = ev.run(&d);
    assert_eq!((e.bodies.len(), e.problems.len(), e.bodies[0].part.is_solid()), (1, 0, false));
    // Settings alone change nothing until there is a new result.
    let part = e.bodies[0].part.clone();
    d.step_mut(id).unwrap().script_mut().unwrap().set("width", Val::Number(33.0)).unwrap();
    assert!(Arc::ptr_eq(&part, &ev.run(&d).bodies[0].part));

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.ekcad");
    ekcad_core::file::save(&path, &d, &ev.last).unwrap();
    let (back, _) = ekcad_core::file::load(&path).unwrap();
    let (old, new) = (d.step(id).unwrap(), back.step(id).unwrap());
    assert_eq!(old.script(), new.script());
    assert!(old.kept_files().zip(new.kept_files()).all(|(a, b)| a.0 == b.0 && a.1.0 == b.1.0) && new.kept.len() == 2);
    assert_eq!(Evaluator::default().run(&back).bodies.len(), 1);
    // What a design says about its files is looked at again.
    d.step_mut(id).unwrap().script_mut().unwrap().files[0].stamp = 77;
    ekcad_core::file::save(&path, &d, &ev.last).unwrap();
    let (honest, _) = ekcad_core::file::load(&path).unwrap();
    assert_eq!(honest.step(id).unwrap().script().unwrap().files[0].stamp, stamp(b"cube(1);"));
    // A copy in another design has its files too.
    let mut other = Design::default();
    other.insert(&back);
    assert_eq!(other.steps[0].kept.len(), 2);
}
