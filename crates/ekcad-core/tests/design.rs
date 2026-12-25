use ekcad_core::brush::{Brush, Tool, dab};
use ekcad_core::color::rgba;
use ekcad_core::design::{BodyId, Design, Layer, Op, Out};
use ekcad_core::eval::{Evaluated, Evaluator, source_of};
use ekcad_core::file::{load, save};
use ekcad_core::geom::{Combine, Cut, FaceRef, Geom, Placement};
use ekcad_core::mesh::SculptMesh;
use ekcad_core::shape::{FONTS, Kind, Shape};
use glam::{DQuat, DVec3, Vec3};
use std::f64::consts::PI;
use std::sync::Arc;

fn close(a: f64, b: f64, share: f64) {
    assert!((a - b).abs() <= b.abs() * share, "{a} is not within {}% of {b}", share * 100.0);
}
fn boxed(w: f64, d: f64, h: f64) -> Shape {
    Shape { width: w, depth: d, height: h, ..Shape::new(Kind::Box) }
}
fn add(d: &mut Design, shape: Shape, at: DVec3, color: u8) -> BodyId {
    let out = Out { place: Placement::at(at), color: Some(color), ..Default::default() };
    BodyId(d.add(Op::Shape { shape }, vec![out]), 0)
}
fn join(d: &mut Design, kind: Combine, inputs: &[BodyId]) -> BodyId {
    BodyId(d.add(Op::Combine { kind, inputs: inputs.to_vec() }, vec![Out::default()]), 0)
}
fn sculpt(d: &mut Design, input: BodyId, triangles: usize) -> BodyId {
    BodyId(d.add(Op::Sculpt { input, triangles, revision: 0, source: 0, paused: false }, vec![Out::default()]), 0)
}
/// Volume, after checking that the body is a closed solid.
fn volume(e: &Evaluated, id: BodyId) -> f64 {
    let m = e.body(id).unwrap_or_else(|| panic!("no body {id:?}: {:?}", e.problems)).part.trimesh().unwrap();
    assert!(m.is_watertight(), "{id:?} has open edges");
    m.volume()
}
fn finished(e: &Evaluated) -> Vec<BodyId> {
    e.bodies.iter().filter(|b| !b.used).map(|b| b.id).collect()
}
fn has_color(e: &Evaluated, id: BodyId, c: u8) -> bool {
    e.body(id).unwrap().part.trimesh().unwrap().colors.iter().any(|v| v[..3] == rgba(c)[..3])
}
const CUT: Cut = Cut { axis: 2, offset: 10.0, pegs: false, peg_size: 4.0, clearance: 0.15 };

#[test]
fn every_shape_has_the_right_volume_and_stands_on_the_plane() {
    let hexagon = 6.0 * 0.5 * 100.0 * (PI / 3.0).sin();
    let expected = [
        8000.0,
        PI * 100.0 * 20.0,
        4.0 / 3.0 * PI * 1000.0,
        PI * 100.0 * 20.0 / 3.0,
        2.0 * PI * PI * 9.0 * 9.0,
        4000.0,
        8000.0 / 3.0,
        hexagon * 20.0,
        PI * (100.0 - 49.0) * 20.0,
    ];
    let (mut d, mut e) = (Design::default(), Evaluator::default());
    let ids: Vec<_> = Kind::ALL.iter().map(|k| add(&mut d, Shape::new(*k), DVec3::ZERO, 0)).collect();
    let r = e.run(&d);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    for (id, want) in ids.iter().zip(expected) {
        close(volume(&r, *id), want, 0.01);
    }
    for id in &ids {
        let b = r.body(*id).unwrap().part.bounds;
        // A screw hole goes down from the face it is put on.
        let foot = if Kind::ALL[id.0 as usize - 1] == Kind::ScrewHole { b.min.z + 12.0 } else { b.min.z };
        assert!(foot.abs() < 1e-3, "{id:?} {b:?}");
        // Sizes are exact for round shapes too. Only a prism's corners may miss an axis.
        if (1..=3).contains(&id.0) {
            assert!((b.size() - 20.0).abs().max_element() < 1e-3, "{id:?} {:?}", b.size());
        }
        assert!(volume(&r, *id) > 0.0);
    }
}

#[test]
fn text_works_in_every_font_with_holes_and_lines() {
    for font in FONTS {
        let shape = Shape { text: "BOi&8é\nok".into(), font: font.into(), ..Shape::new(Kind::Text) };
        let mut d = Design::default();
        let id = add(&mut d, shape, DVec3::ZERO, 0);
        let e = Evaluator::default().run(&d);
        assert!(volume(&e, id) > 100.0, "{font}");
    }
    let height = |t: &str| {
        let s = Shape { text: t.into(), detail: 10.0, ..Shape::new(Kind::Text) };
        ekcad_core::geom::Part::solid(s.build().unwrap(), None, &[]).unwrap().bounds.size()
    };
    close(height("H").y as f64, 10.0, 0.01);
    assert!(Shape { text: " ".into(), ..Shape::new(Kind::Text) }.build().is_err());
}

#[test]
fn impossible_sizes_explain_themselves() {
    let e = Shape { detail: 12.0, ..boxed(20.0, 20.0, 20.0) }.build().err().unwrap();
    assert!(e.contains("corner radius"), "{e}");
    for (kind, field, v) in [
        (Kind::Box, "width", 0.0),
        (Kind::Sphere, "width", f64::NAN),
        (Kind::Tube, "detail", 10.0),
        (Kind::Torus, "detail", 12.0),
        (Kind::Prism, "detail", 2.0),
        (Kind::Cylinder, "height", 1e9),
    ] {
        let mut s = Shape::new(kind);
        s.set(field, v);
        assert!(s.build().is_err(), "{kind:?} {field} {v}");
    }
}

#[test]
fn combining_gives_exact_volumes_and_keeps_colors() {
    let mut d = Design::default();
    let a = add(&mut d, boxed(20.0, 20.0, 20.0), DVec3::ZERO, 1);
    let b = add(&mut d, boxed(20.0, 20.0, 20.0), DVec3::new(10.0, 0.0, 0.0), 3);
    let mut e = Evaluator::default();
    for (kind, want) in [(Combine::Group, 12000.0), (Combine::Subtract, 4000.0), (Combine::Intersect, 4000.0)] {
        let mut d = d.clone();
        let g = join(&mut d, kind, &[a, b]);
        let r = e.run(&d);
        close(volume(&r, g), want, 1e-4);
        assert_eq!(finished(&r), [g]);
        assert!(has_color(&r, g, 1), "{kind:?}");
        if kind == Combine::Group {
            assert!(has_color(&r, g, 3));
        }
    }
    // A hole cuts through everything else in its group.
    d.out_mut(b).unwrap().hole = true;
    let g = join(&mut d, Combine::Group, &[b, a]);
    let r = e.run(&d);
    close(volume(&r, g), 4000.0, 1e-4);
    assert!(!has_color(&r, g, 3), "a hole must not leave its own colour");
    // Recolouring the group wins over the colours it was made from.
    d.out_mut(g).unwrap().color = Some(4);
    let r = e.run(&d);
    assert!(has_color(&r, g, 4) && !has_color(&r, g, 1));
}

#[test]
fn solids_and_meshes_combine() {
    let mut d = Design::default();
    let a = add(&mut d, boxed(20.0, 20.0, 20.0), DVec3::ZERO, 1);
    let m = sculpt(&mut d, a, 60_000);
    let b = add(&mut d, boxed(20.0, 20.0, 20.0), DVec3::new(10.0, 0.0, 0.0), 3);
    let mut e = Evaluator::default();
    for (kind, want) in [(Combine::Group, 12000.0), (Combine::Subtract, 4000.0), (Combine::Intersect, 4000.0)] {
        let mut d = d.clone();
        let g = join(&mut d, kind, &[m, b]);
        let r = e.run(&d);
        close(volume(&r, g), want, 0.01);
        assert!(!r.body(g).unwrap().part.is_solid());
        assert!(has_color(&r, g, 1));
        assert!(r.body(m).is_some() && r.body(b).is_some(), "the originals are kept");
    }
}

#[test]
fn moving_turning_and_scaling_reach_the_result() {
    let mut d = Design::default();
    let a = add(&mut d, boxed(10.0, 20.0, 30.0), DVec3::ZERO, 0);
    let b = add(&mut d, boxed(10.0, 10.0, 10.0), DVec3::new(100.0, 0.0, 0.0), 0);
    d.out_mut(a).unwrap().place =
        Placement { pos: DVec3::new(5.0, 0.0, 0.0), rot: DQuat::from_rotation_y(PI / 2.0), scale: 2.0 };
    let g = join(&mut d, Combine::Group, &[a, b]);
    let r = Evaluator::default().run(&d);
    close(volume(&r, g), 6000.0 * 8.0 + 1000.0, 1e-3);
    let bounds = r.body(g).unwrap().part.bounds;
    assert!(bounds.min.abs_diff_eq(Vec3::new(5.0, -20.0, -10.0), 1e-3), "{bounds:?}");
    assert!(bounds.max.abs_diff_eq(Vec3::new(105.0, 20.0, 10.0), 1e-3), "{bounds:?}");
}

#[test]
fn a_failing_step_keeps_its_last_good_result() {
    let mut d = Design::default();
    let a = add(&mut d, boxed(20.0, 20.0, 20.0), DVec3::ZERO, 0);
    let b = add(&mut d, boxed(10.0, 10.0, 10.0), DVec3::new(0.0, 0.0, 20.0), 0);
    let g = join(&mut d, Combine::Group, &[a, b]);
    let mut e = Evaluator::default();
    close(volume(&e.run(&d), g), 9000.0, 1e-4);
    let set = |d: &mut Design, r: f64| {
        let Op::Shape { shape } = &mut d.step_mut(a.0).unwrap().op else { panic!() };
        shape.detail = r;
    };
    set(&mut d, 15.0);
    let r = e.run(&d);
    assert!(r.problems[&a.0].contains("corner radius") && r.problems.len() == 1);
    close(volume(&r, g), 9000.0, 1e-4);
    set(&mut d, 5.0);
    let r = e.run(&d);
    assert!(r.problems.is_empty());
    close(volume(&r, g), 9000.0 - (4.0 - PI) * 25.0 * 20.0, 1e-3);
}

#[test]
fn timeline_can_be_reordered_suppressed_and_rolled_back() {
    let mut d = Design::default();
    let a = add(&mut d, boxed(20.0, 20.0, 20.0), DVec3::ZERO, 0);
    let b = add(&mut d, boxed(10.0, 10.0, 10.0), DVec3::new(0.0, 0.0, 20.0), 0);
    let g = join(&mut d, Combine::Group, &[a, b]);
    let c = add(&mut d, boxed(5.0, 5.0, 5.0), DVec3::new(50.0, 0.0, 0.0), 0);
    let mut e = Evaluator::default();
    let order = |d: &Design| d.steps.iter().map(|s| s.id).collect::<Vec<_>>();

    d.move_step(c.0, 0);
    assert_eq!(order(&d), [c.0, a.0, b.0, g.0]);
    // A group cannot move ahead of its members, nor a member behind its group.
    d.move_step(g.0, 0);
    assert_eq!(order(&d), [c.0, a.0, b.0, g.0]);
    d.move_step(a.0, 3);
    assert_eq!(order(&d), [c.0, b.0, a.0, g.0]);

    d.step_mut(b.0).unwrap().suppressed = true;
    close(volume(&e.run(&d), g), 8000.0, 1e-4);
    d.step_mut(b.0).unwrap().suppressed = false;
    d.rollback = Some(3);
    assert_eq!(finished(&e.run(&d)), [c, b, a]);
    let new = add(&mut d, boxed(1.0, 1.0, 1.0), DVec3::ZERO, 0);
    assert_eq!(order(&d), [c.0, b.0, a.0, new.0, g.0]);
    assert_eq!(d.rollback, Some(4));
    d.rollback = None;
    assert_eq!(finished(&e.run(&d)), [c, new, g]);
}

#[test]
fn ungroup_and_delete() {
    let mut d = Design::default();
    let a = add(&mut d, boxed(20.0, 20.0, 20.0), DVec3::ZERO, 0);
    let b = add(&mut d, boxed(10.0, 10.0, 10.0), DVec3::new(0.0, 0.0, 20.0), 0);
    let g = join(&mut d, Combine::Group, &[a, b]);
    d.out_mut(g).unwrap().place = Placement::at(DVec3::new(100.0, 0.0, 0.0));
    let mut u = d.clone();
    u.ungroup(g.0);
    let r = Evaluator::default().run(&u);
    assert_eq!(finished(&r), [a, b]);
    assert_eq!(r.body(b).unwrap().place.pos, DVec3::new(100.0, 0.0, 20.0));
    d.remove_body(g);
    assert!(d.steps.is_empty(), "deleting a group deletes what it was made from");
}

#[test]
fn splitting_makes_two_halves_that_fit() {
    let mut d = Design::default();
    let a = add(&mut d, boxed(60.0, 30.0, 20.0), DVec3::ZERO, 2);
    let plain = d.add(Op::Split { input: a, cut: CUT }, vec![Out::default(); 2]);
    let mut e = Evaluator::default();
    let r = e.run(&d);
    for i in 0..2 {
        close(volume(&r, BodyId(plain, i)), 18000.0, 1e-4);
    }
    d.step_mut(plain).unwrap().op = Op::Split { input: a, cut: Cut { pegs: true, ..CUT } };
    let r = e.run(&d);
    assert!(r.notes.is_empty(), "{:?}", r.notes);
    let (low, high) = (volume(&r, BodyId(plain, 0)), volume(&r, BodyId(plain, 1)));
    let (peg, socket) = (PI * 4.0 * 4.0, PI * 2.15f64.powi(2) * 4.15);
    close(low, 18000.0 + 2.0 * peg, 1e-3);
    close(high, 18000.0 - 2.0 * socket, 1e-3);
    assert!(has_color(&r, BodyId(plain, 0), 2));

    // Too thin for pegs: still split, but say so.
    let thin = add(&mut d, boxed(3.0, 3.0, 20.0), DVec3::ZERO, 0);
    let s = d.add(Op::Split { input: thin, cut: Cut { pegs: true, ..CUT } }, vec![Out::default(); 2]);
    let r = e.run(&d);
    assert!(r.notes[&s].contains("no room for pegs"));
    close(volume(&r, BodyId(s, 0)), 90.0, 1e-4);

    // A cut that misses is a problem, and one half can be deleted alone.
    d.remove_body(BodyId(plain, 1));
    assert_eq!(finished(&e.run(&d)).iter().filter(|b| b.0 == plain).count(), 1);
    d.step_mut(s).unwrap().op = Op::Split { input: thin, cut: Cut { offset: 99.0, ..CUT } };
    assert!(e.run(&d).problems[&s].contains("misses"));
}

#[test]
fn split_works_on_meshes_too() {
    let mut d = Design::default();
    let a = add(&mut d, boxed(40.0, 40.0, 20.0), DVec3::ZERO, 2);
    let m = sculpt(&mut d, a, 50_000);
    let s = d.add(Op::Split { input: m, cut: Cut { pegs: true, ..CUT } }, vec![Out::default(); 2]);
    let r = Evaluator::default().run(&d);
    close(volume(&r, BodyId(s, 0)) + volume(&r, BodyId(s, 1)), 32000.0, 0.01);
}

#[test]
fn face_colors_follow_their_face() {
    let mut d = Design::default();
    let a = add(&mut d, boxed(20.0, 20.0, 20.0), DVec3::ZERO, 0);
    let mut e = Evaluator::default();
    let faces = e.run(&d).body(a).unwrap().part.faces.clone();
    let top = faces.iter().position(|f| f.normal.z > 0.9).unwrap();
    d.out_mut(a).unwrap().faces = vec![(FaceRef::new(&faces, top as u32), 1)];
    let red_is_on_top = |e: &Evaluated, id| {
        let m = e.body(id).unwrap().part.trimesh().unwrap();
        let top = m.bounds().max.z;
        m.positions.iter().zip(&m.colors).filter(|(_, c)| **c == rgba(1)).map(|(p, _)| p.z).collect::<Vec<_>>() == vec![top; 4]
    };
    assert!(red_is_on_top(&e.run(&d), a));
    // Resizing keeps it, rounding corners (which adds faces) keeps it on top.
    let Op::Shape { shape } = &mut d.step_mut(a.0).unwrap().op else { panic!() };
    (shape.width, shape.height) = (50.0, 35.0);
    assert!(red_is_on_top(&e.run(&d), a));
    let Op::Shape { shape } = &mut d.step_mut(a.0).unwrap().op else { panic!() };
    shape.detail = 3.0;
    let r = e.run(&d);
    let m = r.body(a).unwrap().part.trimesh().unwrap();
    assert!(m.positions.iter().zip(&m.colors).all(|(p, c)| *c != rgba(1) || p.z == 35.0) && has_color(&r, a, 1));
    // A hole through the coloured face leaves the rest of it coloured.
    let b = add(&mut d, Shape { width: 6.0, height: 50.0, ..Shape::new(Kind::Cylinder) }, DVec3::Z * -5.0, 0);
    let g = join(&mut d, Combine::Subtract, &[a, b]);
    assert!(has_color(&e.run(&d), g, 1));
}

/// A sculpted, painted box: returns the design and the ids of box and sculpt.
fn sculpted() -> (Design, Evaluator, BodyId, BodyId) {
    let mut d = Design::default();
    let a = add(&mut d, boxed(40.0, 40.0, 20.0), DVec3::ZERO, 0);
    let s = sculpt(&mut d, a, 60_000);
    let mut e = Evaluator::default();
    let r = e.run(&d);
    let Geom::Sculpt(m) = &r.body(s).unwrap().part.geom else { panic!() };
    let mut m: SculptMesh = (**m).clone();
    for (tool, x) in [(Tool::Draw, -10.0), (Tool::Paint, 10.0)] {
        for _ in 0..8 {
            let hit = m.raycast(Vec3::new(x, 0.0, 100.0), Vec3::NEG_Z).unwrap();
            dab(&mut m, &Brush { tool, radius: 5.0, strength: 0.8, color: rgba(1), ..Default::default() }, hit.point, Vec3::Z);
        }
    }
    let from = source_of(r.body(a).unwrap());
    let step = d.step_mut(s.0).unwrap();
    step.op = Op::Sculpt { input: a, triangles: 60_000, revision: 1, source: from, paused: false };
    step.layer = Some(Layer(Arc::new(m)));
    (d, e, a, s)
}

#[test]
fn sculpting_follows_the_original() {
    let (mut d, mut e, a, s) = sculpted();
    let top = |e: &Evaluated, x: f32| {
        let Geom::Sculpt(m) = &e.body(s).unwrap().part.geom else { panic!() };
        m.raycast(Vec3::new(x, 0.0, 100.0), Vec3::NEG_Z).unwrap().point.z
    };
    let bump = top(&e.run(&d), -10.0) - 20.0;
    assert!(bump > 1.0);
    // Moving the original carries the sculpt along untouched.
    d.out_mut(a).unwrap().place.pos.x = 7.0;
    let r = e.run(&d);
    assert_eq!(r.body(s).unwrap().place.pos.x, 7.0);
    assert!((top(&r, -10.0) - 20.0 - bump).abs() < 1e-5);
    let Op::Shape { shape } = &mut d.step_mut(a.0).unwrap().op else { panic!() };
    shape.height = 30.0;
    let r = e.run(&d);
    assert!((top(&r, -10.0) - 30.0 - bump).abs() < 0.3);
    assert!(has_color(&r, s, 1));
    // A new colour for the original shows everywhere except on the paint.
    d.out_mut(a).unwrap().color = Some(4);
    let r = e.run(&d);
    assert!(has_color(&r, s, 4) && has_color(&r, s, 1) && !has_color(&r, s, 0));
    // Exports list the body's colour first, even if the paint comes first in the palette.
    let mut file = std::io::Cursor::new(Vec::new());
    let mesh = r.body(s).unwrap().part.trimesh().unwrap();
    ekcad_core::export::write_3mf(&[ekcad_core::export::Part { name: "s", mesh: &mesh }], &[], &mut file).unwrap();
    let mut xml = String::new();
    let mut zip = zip::ZipArchive::new(file).unwrap();
    std::io::Read::read_to_string(&mut zip.by_name("3D/3dmodel.model").unwrap(), &mut xml).unwrap();
    assert!(xml.contains("<m:color color=\"#46A054FF\"/><m:color color=\"#D63E34FF\"/>") && xml.contains("pindex=\"0\""));
}

#[test]
fn files_bring_everything_back() {
    let (mut d, mut e, a, s) = sculpted();
    let b = add(&mut d, Shape::new(Kind::Text), DVec3::new(0.0, 50.0, 0.0), 3);
    let g = join(&mut d, Combine::Group, &[s, b]);
    let before = e.run(&d);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.ekcad");
    save(&path, &d, &e.last).unwrap();
    let (d2, last) = load(&path).unwrap();
    assert_eq!(serde_json::to_string(&d).unwrap(), serde_json::to_string(&d2).unwrap());
    assert!(last.contains_key(&a.0) && last.contains_key(&g.0));
    let after = Evaluator::with(last).run(&d2);
    assert!(after.problems.is_empty(), "{:?}", after.problems);
    for id in [a, s, b, g] {
        close(volume(&after, id), volume(&before, id), 1e-5);
    }
    assert!(has_color(&after, g, 1) && has_color(&after, g, 3));

    std::fs::write(&path, b"not a design").unwrap();
    assert!(load(&path).err().unwrap().contains("not an EKCAD design"));
    assert!(save(&dir.path().join("no/such/folder.ekcad"), &d, &e.last).is_err());
}

#[test]
fn a_part_can_be_copied_into_another_design() {
    let (mut d, mut e, _, s) = sculpted();
    let b = add(&mut d, Shape::new(Kind::Box), DVec3::new(50.0, 0.0, 0.0), 3);
    let g = join(&mut d, Combine::Group, &[s, b]);
    add(&mut d, Shape::new(Kind::Cone), DVec3::ZERO, 3);
    let part = d.extract(&[g]);
    assert_eq!(part.steps.len(), 4);
    let mut other = Design::default();
    add(&mut other, Shape::new(Kind::Box), DVec3::ZERO, 0);
    let new = other.insert(&part);
    assert_eq!(new.len(), 1);
    close(volume(&Evaluator::default().run(&other), new[0]), volume(&e.run(&d), g), 1e-5);
}
