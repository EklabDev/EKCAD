//! Marks on pictures, and the settings that follow from them.

use ekcad_core::design::{Design, FileBytes, Op, Out};
use ekcad_core::eval::Evaluator;
use ekcad_core::formula::{Names, evaluate};
use ekcad_core::heads::Head;
use ekcad_core::like::{Sheet, follow, off, on_head};
use ekcad_core::object::Value;
use glam::DVec2;

fn head(change: &[(&str, &str)]) -> Head {
    let mut h = Head::default();
    change.iter().for_each(|(k, v)| h.style.set(k, Value::Text((*v).into())).unwrap());
    h
}
fn values(h: &Head) -> Vec<f64> {
    h.style.formulas().into_iter().map(|f| evaluate(f, &Names::default()).unwrap()).collect()
}
fn number(h: &Head, key: &str) -> f64 {
    let s = h.style.maker().unwrap().settings.iter().find(|s| s.key == key).unwrap().clone();
    let Some(Value::Text(t)) = h.style.value(&s) else { panic!() };
    t.parse().unwrap()
}
/// A picture of a head, taken from somewhere, with all marks on it.
fn photo(of: &Head, side: bool, at: DVec2, width: f64, flipped: bool) -> Sheet {
    let v = values(of);
    let mut s = Sheet::new(side, "photo.png".into(), 1, 1.4, of, &v);
    (s.at, s.width, s.flipped) = (at, width, flipped);
    s.marks = on_head(of, &v, side).unwrap().into_iter().map(|p| Some(s.on_picture(p))).collect();
    // How it lies is not known.
    (s.at, s.width) = (DVec2::new(3.0, -8.0), 210.0);
    s
}

const WANTED: [(&str, &str, &[(&str, &str)]); 3] = [
    ("anime", "", &[("eyeWide", "112"), ("eyeTall", "85"), ("eyeTilt", "6"), ("mouthWide", "120"), ("smile", "3"), ("jaw", "108"), ("nose", "135"), ("noseUp", "3"), ("profile", "4")]),
    ("doll", "", &[("eyeWide", "90"), ("eyeTall", "118"), ("mouthWide", "80"), ("chin", "96"), ("nose", "70"), ("profile", "-4")]),
    ("furry", "", &[("eyeWide", "108"), ("eyeTilt", "-5"), ("eyeTall", "120"), ("jaw", "94")]),
];

#[test]
fn settings_come_back_from_the_marks() {
    for (style, _, change) in WANTED {
        let change: Vec<_> = change.iter().copied().chain([("style", style)]).collect();
        let model = head(&change);
        let mut h = head(&[("style", style)]);
        h.sheets = vec![photo(&model, false, DVec2::new(20.0, 5.0), 480.0, false), photo(&model, true, DVec2::new(-30.0, 9.0), 350.0, true)];
        let v = values(&h);
        let start = std::time::Instant::now();
        follow(&mut h, &v).unwrap();
        let (mean, far, name) = off(&h, &values(&h)).unwrap();
        println!("{style}: {mean:.2} mm on average, {far:.2} at {name}, {:?}", start.elapsed());
        for (k, w) in &change[..change.len() - 1] {
            println!("  {k}: {} for {w}", number(&h, k));
        }
        assert!(mean < 0.5 && far < 1.5, "{style}: {mean} {far} {name}");
        for (k, w) in &change[..change.len() - 1] {
            let (got, want) = (number(&h, k), w.parse::<f64>().unwrap());
            assert!((got - want).abs() < 5.0, "{style} {k}: {got} instead of {want}");
        }
    }
}

#[test]
fn few_marks_move_the_picture_and_change_nothing() {
    let mut h = head(&[]);
    let mut sheet = photo(&head(&[("eyeWide", "115")]), false, DVec2::ZERO, 400.0, false);
    sheet.marks.iter_mut().skip(2).for_each(|m| *m = None);
    h.sheets = vec![sheet];
    let (v, before) = (values(&h), h.style.clone());
    follow(&mut h, &v).unwrap();
    assert_eq!(h.style, before);
    assert!((h.sheets[0].width - 400.0).abs() < 6.0, "{}", h.sheets[0].width);
    // One alone moves it, but says nothing about its size.
    h.sheets[0].marks[1] = None;
    let wide = h.sheets[0].width;
    h.sheets[0].marks[0] = Some(DVec2::new(0.1, 0.1));
    let v = values(&h);
    follow(&mut h, &v).unwrap();
    assert!((h.sheets[0].width - wide).abs() < 0.1);
    assert!(off(&h, &v).unwrap().1 < 0.1);
}

#[test]
fn odd_marks_stay_within_the_limits() {
    let mut h = head(&[]);
    let mut sheet = photo(&h, false, DVec2::ZERO, 400.0, false);
    for (i, m) in sheet.marks.iter_mut().enumerate() {
        *m = Some(DVec2::new((i as f64 * 0.37).fract(), (i as f64 * 0.71).fract()));
    }
    h.sheets = vec![sheet];
    let v = values(&h);
    follow(&mut h, &v).unwrap();
    for (s, v) in h.style.maker().unwrap().settings.iter().filter_map(|s| if let ekcad_core::object::Kind::Number { least, most, .. } = s.kind { Some((s.key.clone(), (least, most))) } else { None }) {
        let n = number(&h, &s);
        assert!(n >= v.0 - 1e-9 && n <= v.1 + 1e-9, "{s} is {n}");
    }
    assert!(h.sheets[0].width.is_finite());
}

#[test]
fn a_file_keeps_the_pictures() {
    let mut h = head(&[]);
    h.sheets = vec![photo(&h, false, DVec2::ZERO, 400.0, false), photo(&h, true, DVec2::ZERO, 400.0, false)];
    let mut d = Design::default();
    let id = d.add(Op::Head { head: h.clone() }, vec![Out::default()]);
    d.fit_copies();
    let files = [vec![1u8, 2, 3], vec![4u8; 50]];
    d.step_mut(id).unwrap().kept = files.iter().map(|b| FileBytes(std::sync::Arc::new(b.clone()))).collect();
    let mut e = Evaluator::default();
    let made = e.run(&d);
    // Pictures change nothing about the head, so it is not made again.
    let mut plain = d.clone();
    if let Op::Head { head } = &mut plain.step_mut(id).unwrap().op { head.sheets.clear() }
    let again = e.run(&plain);
    assert!(std::sync::Arc::ptr_eq(&made.bodies[0].part, &again.bodies[0].part));
    let path = std::env::temp_dir().join(format!("ekcad-like-{}.ekcad", std::process::id()));
    ekcad_core::file::save(&path, &d, &e.last).unwrap();
    let (back, _) = ekcad_core::file::load(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let step = back.step(id).unwrap();
    assert!(matches!(&step.op, Op::Head { head } if head.sheets == h.sheets));
    assert_eq!(step.kept.iter().map(|f| f.0.to_vec()).collect::<Vec<_>>(), files);
}

#[test]
fn settings_that_no_mark_speaks_of_stay() {
    let h = head(&[("nose", "130"), ("noseUp", "4"), ("mouthWide", "125"), ("jaw", "106")]);
    let mut other = h.clone();
    let mut s = photo(&h, false, DVec2::new(3.0, -8.0), 210.0, false);
    // Only the marks of the eyes.
    let names = s.names();
    s.marks.iter_mut().zip(names).filter(|(_, n)| !n.to_lowercase().contains("eye")).for_each(|(m, _)| *m = None);
    let left = s.marks.iter().flatten().count();
    assert!(left > 2, "{names:?}");
    other.sheets = vec![s];
    let v = values(&other);
    follow(&mut other, &v).unwrap();
    for key in ["nose", "noseUp", "mouthWide", "jaw"] {
        assert_eq!(number(&other, key), number(&h, key), "{key}");
    }
}
