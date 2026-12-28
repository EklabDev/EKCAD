//! Building with blocks.
use ekcad_core::blocks::*;
use glam::DVec3;

fn block(at: [i32; 3], key: &str, turn: u8) -> Block {
    Block { at, form: Form::named(key).unwrap(), turn, color: 1 }
}
fn volume(list: &[Block]) -> f64 {
    let (part, ..) = build(&Blocks { size: 1.0, list: list.to_vec(), ..Default::default() }).unwrap();
    let m = part.trimesh().unwrap();
    assert!(m.is_watertight(), "{list:?}");
    m.volume()
}

#[test]
fn every_shape_is_closed_and_fits_its_formula() {
    for f in Form::all() {
        let v = volume(&[Block { at: [0; 3], form: f, turn: 0, color: 0 }]);
        // The same shape by counting points of a fine grid.
        let seen = hits(f);
        assert!((v - seen).abs() < 0.02, "{}: {v} and {seen}", f.key());
        assert_eq!(serde_json::from_str::<Form>(&serde_json::to_string(&f).unwrap()).unwrap(), f);
    }
    assert!(serde_json::from_str::<Form>("\"shield\"").is_err());
}
/// How much is below the first side that rays from above meet.
fn hits(f: Form) -> f64 {
    let n = 60;
    let mut sum = 0.0;
    for i in 0..n {
        for j in 0..n {
            let p = DVec3::new((i as f64 + 0.51) / n as f64, (j as f64 + 0.52) / n as f64, 2.0);
            if let Some((_, far, _)) = hit(&[Block { at: [0; 3], form: f, turn: 0, color: 0 }], p, DVec3::NEG_Z) {
                sum += 2.0 - far;
            }
        }
    }
    sum / (n * n) as f64
}

#[test]
fn halves_of_a_cube_fill_it() {
    for (a, b) in [("slope", "slope"), ("corner", "inner"), ("hip", "valley"), ("smallslope", "bevel"), ("lowslope", "highslope"), ("lowhip", "highvalley"), ("highhip", "lowvalley"), ("roundedge", "cove"), ("roundcorner", "coveinner"), ("roundvalley", "covecorner"), ("half", "half"), ("quarter", "threequarter"), ("beam", "step")] {
        let first = block([0; 3], a, 0);
        let list = [first];
        let yard = Yard::new(&list);
        let good: Vec<u8> = (0..TURNS).filter(|t| yard.fits(&block([0; 3], b, *t))).collect();
        assert!(!good.is_empty(), "{a} and {b}");
        let full = good.iter().map(|t| volume(&[first, block([0; 3], b, *t)])).fold(0.0, f64::max);
        assert!((full - 1.0).abs() < 2e-3, "{a} and {b}: {full}");
        let pair = [first, block([0; 3], b, good[0])];
        assert_eq!(Yard::new(&pair).pieces(), 1, "{a} and {b}");
    }
}

#[test]
fn turning_and_mirrors() {
    // Every turn undoes another one, and a mirror undoes itself.
    for f in Form::all() {
        for turn in 0..TURNS {
            let b = Block { at: [3, -2, 0], form: f, turn, color: 2 };
            for k in 0..3 {
                let there = b.mirrored(k, 1);
                assert_eq!(there.mirrored(k, 1).tidy(), b.tidy(), "{} {turn} {k}", f.key());
                let (v, w) = (preview(&[b]), preview(&[there]));
                let side = |m: &ekcad_core::mesh::TriMesh, s: f32| { let c = m.bounds(); if s > 0.0 { c.max[k] } else { 1.0 - c.min[k] } };
                assert!((side(&v, 1.0) - side(&w, -1.0)).abs() < 1e-5, "{} {turn} {k}", f.key());
            }
        }
    }
    let up = |d: DVec3| way(upright(d)) * DVec3::Z;
    for d in [DVec3::X, DVec3::NEG_X, DVec3::Y, DVec3::NEG_Y, DVec3::Z, DVec3::NEG_Z] {
        assert!(up(d).abs_diff_eq(d, 1e-9));
        assert!((0..4).fold(0, |t, _| after(t, about(d, 1))) == 0);
    }
    assert_eq!(upright(DVec3::Z), 0);
}

#[test]
fn what_holds_together() {
    let (cube, slope) = (|x, y, z| block([x, y, z], "cube", 0), |t| block([0, 1, 0], "slope", t));
    let pieces = |l: &[Block]| Yard::new(l).pieces();
    assert_eq!(pieces(&[cube(0, 0, 0), cube(1, 0, 0)]), 1);
    // Only an edge, or nothing at all.
    assert_eq!(pieces(&[cube(0, 0, 0), cube(1, 1, 0)]), 2);
    // A slope holds with its back and its bottom, not where it is thin.
    assert_eq!(pieces(&[cube(0, 0, 0), slope(0)]), 1);
    assert_eq!(pieces(&[cube(0, 0, 0), slope(2)]), 2);
    // Half blocks on the floor do not reach the block above them.
    assert_eq!(pieces(&[block([0; 3], "half", 0), cube(0, 0, 1)]), 2);
    let list = [cube(0, 0, 0)];
    assert!(!Yard::new(&list).fits(&block([0; 3], "plate", 0)) && !Yard::new(&list).fits(&cube(FAR + 1, 0, 0)));
    // Where only an edge is shared the mesh is still closed.
    assert!((volume(&[cube(0, 0, 0), cube(1, 1, 0), cube(1, 0, 1)]) - 3.0).abs() < 1e-5);
}

#[test]
fn rays_find_the_right_side() {
    let list = [block([0; 3], "cube", 0), block([0, 0, 1], "slope", 0)];
    let (i, far, n) = hit(&list, DVec3::new(0.5, 0.5, 9.0), DVec3::NEG_Z).unwrap();
    assert!(i == 1 && (far - 7.5).abs() < 1e-5 && n.abs_diff_eq(DVec3::new(0.0, 0.5f64.sqrt(), 0.5f64.sqrt()), 1e-5), "{far} {n}");
    let (i, _, n) = hit(&list, DVec3::new(0.5, 9.0, 0.5), DVec3::NEG_Y).unwrap();
    assert!(i == 0 && n.abs_diff_eq(DVec3::Y, 1e-6));
    assert!(hit(&list, DVec3::new(0.5, 9.0, 0.5), DVec3::Y).is_none());
}

#[test]
fn large_models_are_quick() {
    // A solid ball of blocks of three colors, with slopes on top of a plate.
    let mut list = vec![];
    for x in -11..11i32 { for y in -11..11i32 { for z in 0..11i32 {
        if x * x + y * y + z * z < 118 { list.push(Block { color: (z % 3) as u8, ..block([x, y, z], "cube", 0) }); }
    } } }
    let forms: Vec<Form> = Form::all().collect();
    for i in 0..1200 { list.push(Block { at: [30 + i % 40, i / 40, 0], form: forms[i as usize % 32], turn: (i % 24) as u8, color: 4 }); }
    let count = facts(&list);
    let start = std::time::Instant::now();
    let (part, note) = build(&Blocks { list, ..Default::default() }).unwrap();
    let took = start.elapsed();
    println!("{} blocks, {} triangles, {:?}", count.count, part.tris.len(), took);
    assert!(count.count > 2500 && note.is_some() && part.trimesh().unwrap().is_watertight());
    assert!(took.as_secs() < 5);
}
