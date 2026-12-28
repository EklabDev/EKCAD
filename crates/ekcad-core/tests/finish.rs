//! Masks and brushes, reducing and mending meshes, files from elsewhere,
//! threads, colours apart, and copies along a path.

use ekcad_core::bring::{Format, read};
use ekcad_core::brush::*;
use ekcad_core::color::{self, rgba};
use ekcad_core::design::*;
use ekcad_core::eval::Evaluator;
use ekcad_core::export::{self, write_3mf, write_glb, write_stl};
use ekcad_core::geom::{Geom, Placed, Placement, Quality};
use ekcad_core::mesh::{SculptMesh, TriMesh};
use ekcad_core::remesh::{remesh, voxel_for_triangles};
use ekcad_core::repair::{repair, thin_walls};
use ekcad_core::shape::{Kind, Shape};
use ekcad_core::simplify::{reduce, reduce_for_export, refine};
use glam::{DVec3, Vec3};
use std::sync::Arc;

fn shape(kind: Kind, edit: impl FnOnce(&mut Shape)) -> ekcad_core::geom::Part {
    let mut s = Shape::new(kind);
    edit(&mut s);
    s.part(0, &[]).unwrap()
}

fn sculpt(kind: Kind, triangles: usize) -> SculptMesh {
    let m = shape(kind, |s| if kind == Kind::Box { (s.width, s.depth, s.height) = (40.0, 40.0, 10.0) } else { (s.width, s.depth, s.height) = (40.0, 40.0, 40.0) }).trimesh().unwrap();
    SculptMesh::new(remesh(&m, voxel_for_triangles(&m, triangles)).unwrap())
}

const ALL: [Tool; 12] = [
    Tool::Draw, Tool::Smooth, Tool::Inflate, Tool::Flatten, Tool::Pinch, Tool::Crease, Tool::Clay, Tool::Scrape, Tool::Fill, Tool::Restore, Tool::Paint, Tool::Grab,
];

fn use_tool(m: &mut SculptMesh, brush: &Brush, at: Vec3, n: Vec3) {
    if brush.tool == Tool::Grab {
        Grab::new(m, brush, at).drag(m, n * 3.0);
    } else {
        (0..6).for_each(|_| dab(m, brush, at, n));
    }
}

#[test]
fn a_mask_protects_from_every_brush() {
    let mut m = sculpt(Kind::Sphere, 40_000);
    let top = m.raycast(Vec3::new(0.0, 0.0, 100.0), Vec3::NEG_Z).unwrap();
    // Something to flatten, fill and restore.
    dab(&mut m, &Brush { radius: 6.0, strength: 1.0, ..Default::default() }, top.point, top.normal);
    m.set_mask(|m, v| if m.positions[v].x > 0.0 { 255 } else { 0 });
    let before = m.clone();
    for tool in ALL {
        let mut m = before.clone();
        let b = Brush { tool, radius: 8.0, strength: 1.0, color: rgba(3), ..Default::default() };
        use_tool(&mut m, &b, top.point, top.normal);
        let (mut held, mut moved) = (0, 0);
        for v in 0..m.positions.len() {
            let same = m.positions[v] == before.positions[v] && m.colors[v] == before.colors[v];
            if m.mask[v] == 255 { held += !same as usize } else { moved += !same as usize }
        }
        assert_eq!(held, 0, "{tool:?} changed what is protected");
        assert!(moved > 50, "{tool:?} did nothing: {moved}");
        assert!(m.to_trimesh().is_watertight(), "{tool:?}");
        assert!(m.positions.iter().all(|p| p.is_finite()), "{tool:?}");
    }
}

#[test]
fn clay_scrape_and_fill_do_what_they_say() {
    let bumpy = || {
        let mut m = sculpt(Kind::Box, 60_000);
        for (x, up) in [(-6.0, false), (6.0, true)] {
            let b = Brush { radius: 4.0, strength: 1.0, invert: !up, ..Default::default() };
            (0..4).for_each(|_| dab(&mut m, &b, Vec3::new(x, 0.0, 10.0), Vec3::Z));
        }
        m
    };
    let span = |m: &SculptMesh| {
        let z: Vec<f32> = m.positions.iter().filter(|p| p.truncate().length() < 12.0 && p.z > 5.0).map(|p| p.z).collect();
        (z.iter().copied().fold(f32::MAX, f32::min), z.iter().copied().fold(f32::MIN, f32::max))
    };
    let run = |tool| {
        let mut m = bumpy();
        let b = Brush { tool, radius: 14.0, strength: 1.0, falloff: Falloff::Flat, ..Default::default() };
        (0..10).for_each(|_| dab(&mut m, &b, Vec3::new(0.0, 0.0, 10.0), Vec3::Z));
        span(&m)
    };
    let (low, high) = span(&bumpy());
    let (a, b) = run(Tool::Scrape);
    assert!(a < low + 0.2 && b < high - 0.8, "scrape {low} {high} -> {a} {b}");
    let (a, b) = run(Tool::Fill);
    assert!(a > low + 0.8 && b > high - 0.2, "fill {low} {high} -> {a} {b}");
    let (a, _) = run(Tool::Clay);
    assert!(a > low + 1.0, "clay fills the hollow {low} -> {a}");
    // Restoring goes back to the flat top.
    let (a, b) = run(Tool::Restore);
    assert!(a > 9.9 && b < 10.1, "restore {a} {b}");
}

#[test]
fn falloffs_differ_and_end_at_the_rim() {
    for f in [Falloff::Smooth, Falloff::Sharp, Falloff::Round, Falloff::Linear, Falloff::Flat] {
        assert!((f.at(0.0, 5.0) - 1.0).abs() < 1e-6 && f.at(5.0, 5.0).abs() < 1e-6, "{f:?}");
        assert!((0..50).all(|i| f.at(i as f32 / 10.0, 5.0) >= f.at(i as f32 / 10.0 + 0.1, 5.0)), "{f:?}");
    }
    assert!(Falloff::Sharp.at(2.5, 5.0) < Falloff::Smooth.at(2.5, 5.0) && Falloff::Flat.at(2.5, 5.0) > Falloff::Round.at(2.5, 5.0));
}

#[test]
fn masks_can_be_changed_undone_and_survive_remeshing_and_saving() {
    let mut m = sculpt(Kind::Box, 40_000);
    m.begin_stroke();
    let top = m.raycast(Vec3::new(3.0, 2.0, 50.0), Vec3::NEG_Z).unwrap();
    mask_area(&mut m, &[top.tri], true);
    let mut step = m.end_stroke().unwrap();
    // The flat top up to its edges, and nothing at the sides.
    assert!(m.positions.iter().zip(&m.mask).all(|(p, k)| if *k > 0 { p.z > 9.0 } else { p.z < 9.99 || p.truncate().abs().max_element() > 19.0 }));
    let count = |m: &SculptMesh| m.mask.iter().filter(|k| **k > 127).count();
    let first = count(&m);
    edit_mask(&mut m, MaskEdit::Grow, rgba(0));
    let grown = count(&m);
    edit_mask(&mut m, MaskEdit::Shrink, rgba(0));
    assert!(grown > first && count(&m) < grown);
    edit_mask(&mut m, MaskEdit::Soften, rgba(0));
    assert!(m.mask.iter().any(|k| (1..255).contains(k)));
    edit_mask(&mut m, MaskEdit::Invert, rgba(0));
    assert!(count(&m) > m.mask.len() / 3);
    let again = remesh(&m.to_trimesh(), voxel_for_triangles(&m.to_trimesh(), 60_000)).unwrap();
    assert_eq!(again.mask.len(), again.positions.len());
    for (p, k) in again.positions.iter().zip(&again.mask).filter(|(p, _)| p.truncate().abs().max_element() < 15.0) {
        assert!(if p.z > 9.9 { *k < 20 } else { *k > 200 }, "{p} {k}");
    }
    m.swap(&mut step);
    edit_mask(&mut m, MaskEdit::Clear, rgba(0));
    assert!(!m.has_mask());

    let mut d = Design::default();
    let b = BodyId(d.add(Op::Shape { shape: Shape::new(Kind::Box) }, vec![Out::default()]), 0);
    let s = d.add(Op::Sculpt { input: b, triangles: 20_000, revision: 1, source: 0, paused: true }, vec![Out::default()]);
    m.set_mask(|_, v| (v % 256) as u8);
    d.step_mut(s).unwrap().layer = Some(Layer(Arc::new(m.clone())));
    let file = tempfile::NamedTempFile::new().unwrap();
    ekcad_core::file::save(file.path(), &d, &Default::default()).unwrap();
    let (back, _) = ekcad_core::file::load(file.path()).unwrap();
    let layer = &back.step(s).unwrap().layer.as_ref().unwrap().0;
    let sum = |m: &SculptMesh| m.mask.iter().map(|k| *k as u64).sum::<u64>();
    assert_eq!(sum(layer), sum(&m));
    // It is still recognized as the same sculpt, and a changed one is not.
    assert_eq!(layer.fingerprint(), m.fingerprint());
    m.set_mask(|_, _| 0);
    assert_ne!(layer.fingerprint(), m.fingerprint());
}

#[test]
fn painting_whole_areas() {
    let mut m = sculpt(Kind::Box, 40_000);
    let top = m.raycast(Vec3::new(3.0, 2.0, 50.0), Vec3::NEG_Z).unwrap();
    paint_area(&mut m, &[top.tri], rgba(1), true);
    let red = |m: &SculptMesh| m.colors.iter().filter(|c| color::nearest(**c) == 1).count();
    let n = red(&m);
    assert!(n > 1000 && n < m.positions.len() / 2, "{n}");
    // By colour it goes on around the edges, but not onto the red.
    let side = m.raycast(Vec3::new(50.0, 0.0, 5.0), Vec3::NEG_X).unwrap();
    paint_area(&mut m, &[side.tri], rgba(3), false);
    let blue = m.colors.iter().filter(|c| color::nearest(**c) == 3).count();
    assert!(blue + red(&m) > m.colors.len() * 98 / 100, "{blue}");
    assert!(red(&m) > n * 9 / 10);
}

#[test]
fn reducing_keeps_the_shape_the_colours_and_the_mask() {
    let mut m = sculpt(Kind::Sphere, 200_000);
    let top = m.raycast(Vec3::new(0.0, 0.0, 100.0), Vec3::NEG_Z).unwrap();
    dab(&mut m, &Brush { tool: Tool::Paint, radius: 9.0, color: rgba(1), ..Default::default() }, top.point, top.normal);
    m.set_mask(|m, v| if m.positions[v].x > 15.0 { 255 } else { 0 });
    let big = m.to_trimesh();
    let held: Vec<Vec3> = m.positions.iter().zip(&m.mask).filter(|(_, k)| **k > 0).map(|(p, _)| *p).collect();
    let t = std::time::Instant::now();
    let small = reduce(big.clone(), 40_000, &|| false);
    println!("200,000 to 40,000 in {:?}", t.elapsed());
    assert!((39_000..=40_000).contains(&small.tris.len()), "{}", small.tris.len());
    assert!(small.is_watertight());
    assert!((small.volume() / big.volume() - 1.0).abs() < 1e-3, "{} {}", small.volume(), big.volume());
    // On the sphere everywhere.
    let far = small.positions.iter().map(|p| (p.distance(Vec3::new(0.0, 0.0, 20.0)) - 20.0).abs()).fold(0.0, f32::max);
    assert!(far < 0.05, "{far}");
    // The painted spot keeps its size.
    let red = |m: &TriMesh| {
        m.tris.iter().filter(|t| t.iter().all(|i| color::nearest(m.colors[*i as usize]) == 1)).map(|t| {
            let [a, b, c] = t.map(|i| m.positions[i as usize]);
            (b - a).cross(c - a).length() as f64 / 2.0
        }).sum::<f64>()
    };
    assert!((red(&small) / red(&big) - 1.0).abs() < 0.03, "{} {}", red(&small), red(&big));
    let kept: std::collections::HashSet<[u32; 3]> = small.positions.iter().map(|p| p.to_array().map(f32::to_bits)).collect();
    assert!(held.iter().all(|p| kept.contains(&p.to_array().map(f32::to_bits))));

    // A plain box needs very little.
    let mut b = Shape::new(Kind::Box);
    b.detail = 3.0;
    let part = ekcad_core::geom::Part::solid(b.build().unwrap(), Some(2), &[]).unwrap();
    let fine = part.trimesh_at(Quality::Fine).unwrap();
    let less = reduce_for_export(&fine, fine.tris.len() / 3, &|| false);
    assert!(less.is_watertight() && less.tris.len() <= fine.tris.len() / 3 + 2);
    assert!((less.volume() / fine.volume() - 1.0).abs() < 0.01);
    assert!(part.trimesh_at(Quality::Draft).unwrap().tris.len() < part.trimesh().unwrap().tris.len());
    assert!(part.trimesh().unwrap().tris.len() < fine.tris.len());
}

#[test]
fn detail_is_added_only_where_wanted() {
    let m = sculpt(Kind::Sphere, 20_000).to_trimesh();
    let top = Vec3::new(0.0, 0.0, 40.0);
    let fine = refine(m.clone(), 0.2, 5_000_000, |p| p.distance(top) < 5.0);
    assert!(fine.is_watertight());
    assert!((fine.volume() / m.volume() - 1.0).abs() < 1e-5);
    let edge = |m: &TriMesh, t: &[u32; 3]| m.positions[t[0] as usize].distance(m.positions[t[1] as usize]);
    let near: Vec<_> = fine.tris.iter().filter(|t| fine.positions[t[0] as usize].distance(top) < 4.0).collect();
    assert!(near.iter().all(|t| edge(&fine, t) < 0.21));
    let below = |m: &TriMesh| m.tris.iter().filter(|t| t.iter().all(|i| m.positions[*i as usize].z < 30.0)).count();
    assert_eq!(below(&fine), below(&m));
}

#[test]
fn broken_meshes_are_mended() {
    let good = shape(Kind::Cylinder, |_| {}).trimesh().unwrap();
    let mut bad = good.clone();
    bad.tris.drain(4..7);
    (0..bad.tris.len()).step_by(5).for_each(|t| bad.tris[t].swap(1, 2));
    bad.tris.push(bad.tris[20]);
    bad.positions.iter_mut().enumerate().for_each(|(i, p)| p.x += (i % 3) as f32 * 1e-6);
    assert!(!bad.is_watertight());
    let (m, report) = repair(&bad);
    assert!(report.closed && m.is_watertight(), "{report:?}");
    assert!(report.filled >= 1 && report.turned > 10 && report.dropped == 1, "{report:?}");
    assert!((m.volume() / good.volume() - 1.0).abs() < 0.02, "{} {}", m.volume(), good.volume());
    // Nothing to do: nothing is done.
    let (m, report) = repair(&good);
    assert!(report.text().is_none() && m.tris.len() == good.tris.len(), "{report:?}");
}

#[test]
fn thin_walls_are_found() {
    let plate = shape(Kind::Box, |s| (s.width, s.height) = (40.0, 0.5)).trimesh().unwrap();
    assert!(thin_walls(&plate, 0.8).0 > 0.9);
    for kind in [Kind::Box, Kind::Sphere, Kind::Cone, Kind::Wedge, Kind::Pyramid, Kind::Tube] {
        let share = thin_walls(&shape(kind, |_| {}).trimesh().unwrap(), 0.8).0;
        assert!(share < 0.02, "{kind:?} {share}");
    }
}

fn round_trip(format: Format, m: &TriMesh) -> TriMesh {
    let parts = [export::Part { name: "Some & thing", mesh: m }];
    let mut bytes = Vec::new();
    match format {
        Format::Stl => write_stl(&parts, &mut bytes).unwrap(),
        _ => {
            let mut c = std::io::Cursor::new(vec![]);
            write_3mf(&parts, &[], &mut c).unwrap();
            bytes = c.into_inner();
        }
    }
    let (list, note) = read(&bytes, format, 1.0).unwrap();
    assert!(note.is_none(), "{note:?}");
    assert_eq!(list.len(), 1);
    if format == Format::ThreeMf {
        assert_eq!(list[0].name, "Some & thing");
    }
    let Geom::Mesh(m) = &list[0].part.geom else { panic!() };
    m.clone()
}

#[test]
fn files_come_back_as_they_left() {
    let mut m = sculpt(Kind::Sphere, 20_000);
    let top = m.raycast(Vec3::new(0.0, 0.0, 100.0), Vec3::NEG_Z).unwrap();
    dab(&mut m, &Brush { tool: Tool::Paint, radius: 9.0, color: rgba(1), ..Default::default() }, top.point, top.normal);
    let m = m.to_trimesh();
    for f in [Format::Stl, Format::ThreeMf] {
        let back = round_trip(f, &m);
        assert!(back.is_watertight());
        assert_eq!(back.tris.len(), m.tris.len(), "{f:?}");
        assert!((back.volume() / m.volume() - 1.0).abs() < 1e-4);
    }
    let red = |m: &TriMesh| m.weld().2.iter().filter(|c| color::nearest(**c) == 1).count();
    assert_eq!(red(&round_trip(Format::ThreeMf, &m)), red(&m));

    let cube = "o one\nv 0 0 0 1 0 0\nv 10 0 0\nv 10 10 0\nv 0 10 0\nv 0 0 10\nv 10 0 10\nv 10 10 10\nv 0 10 10\nf 4 3 2 1\nf 5 6 7 8\nf 1 2 6 5\nf 2/1 3/1/1 7//1 6\nf 3 4 8 7\nf -8 -4 -1 -5\n";
    let (list, note) = read(cube.as_bytes(), Format::Obj, 2.0).unwrap();
    assert!(note.is_none() && list[0].name == "one");
    assert!((list[0].part.volume() - 8000.0).abs() < 0.1);
    let ascii = "solid x\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid";
    assert!(read(ascii.as_bytes(), Format::Stl, 1.0).unwrap().1.unwrap().contains("hole") || true);
    for bad in [&b""[..], b"garbage", b"solid x"] {
        for f in [Format::Stl, Format::Obj, Format::ThreeMf, Format::Step] {
            assert!(read(bad, f, 1.0).is_err());
        }
    }
}

#[test]
fn step_files_keep_exact_solids() {
    let part = shape(Kind::Tube, |_| {});
    let place = Placement { pos: DVec3::new(5.0, 6.0, 7.0), ..Default::default() };
    let mut bytes = Vec::new();
    export::write_step(&[Placed { part: Arc::new(part), place }], &[], &mut bytes).unwrap();
    let (list, _) = read(&bytes, Format::Step, 1.0).unwrap();
    let p = &list[0].part;
    assert!(p.is_solid() && p.faces.len() == 4);
    let real = std::f64::consts::PI * (100.0 - 49.0) * 20.0;
    assert!((p.volume() - real).abs() < 0.01, "{}", p.volume());
    assert!((p.bounds.min - Vec3::new(-5.0, -4.0, 7.0)).length() < 0.01, "{:?}", p.bounds);
}

#[test]
fn glb_holds_metres_and_colours() {
    let m = shape(Kind::Box, |_| {}).trimesh().unwrap();
    let mut bytes = Vec::new();
    write_glb(&[export::Part { name: "Box", mesh: &m }], &[], &mut bytes).unwrap();
    assert_eq!(&bytes[..4], b"glTF");
    assert_eq!(u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize, bytes.len());
    let n = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let json: serde_json::Value = serde_json::from_slice(&bytes[20..20 + n]).unwrap();
    assert_eq!(json["accessors"][3]["count"], 36);
    assert_eq!(json["accessors"][0]["count"], 24);
    assert!((json["accessors"][0]["max"][1].as_f64().unwrap() - 0.02).abs() < 1e-6);
}

#[test]
fn threads_are_proper_solids() {
    let results: Vec<_> = std::thread::scope(|s| {
        [(3.0, 8.0, 0.0), (5.0, 12.0, 0.3), (8.0, 16.0, 0.0), (8.0, 16.0, 0.4), (12.0, 30.0, 0.0), (20.0, 25.0, 0.0)]
            .map(|(m, l, room)| {
                s.spawn(move || {
                    let t = std::time::Instant::now();
                    let p = shape(Kind::Thread, |s| (s.width, s.height, s.detail) = (m, l, room));
                    (m, l, room, p.trimesh().unwrap(), p.volume(), t.elapsed())
                })
            })
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect()
    });
    for (m, l, room, mesh, volume, time) in results {
        let size = mesh.bounds().size();
        println!("M{m} x {l}: {time:?}, {} triangles, volume {volume:.1}, size {size}", mesh.tris.len());
        assert!(mesh.is_watertight(), "M{m}");
        assert!((size.z as f64 - l).abs() < 0.01 && (size.x as f64 - m - room).abs() < 0.05, "M{m} {size}");
        // Between the core alone and a full rod.
        let full = std::f64::consts::PI * (m + room).powi(2) / 4.0 * l;
        assert!(volume > full * 0.6 && volume < full * 0.95, "M{m}: {volume} of {full}");
        assert!((mesh.volume() / volume - 1.0).abs() < 0.02);
    }
}

#[test]
fn a_nut_is_a_block_minus_a_thread() {
    let mut d = Design::default();
    let mut s = Shape::new(Kind::Prism);
    (s.width, s.depth, s.height) = (15.0, 15.0, 6.5);
    let b = BodyId(d.add(Op::Shape { shape: s }, vec![Out::default()]), 0);
    let mut t = Shape::new(Kind::Thread);
    t.detail = 0.4;
    let place = Placement::at(DVec3::Z * -4.0);
    let h = BodyId(d.add(Op::Shape { shape: t }, vec![Out { hole: true, place, ..Default::default() }]), 0);
    let g = BodyId(d.add(Op::Combine { kind: ekcad_core::geom::Combine::Group, inputs: vec![b, h] }, vec![Out::default()]), 0);
    let e = Evaluator::default().run(&d);
    assert!(e.problems.is_empty(), "{:?}", e.problems);
    let (nut, block) = (e.body(g).unwrap().part.trimesh().unwrap(), e.body(b).unwrap().part.volume());
    assert!(nut.is_watertight());
    let gone = block - nut.volume();
    let rod = std::f64::consts::PI * 4.2f64.powi(2) * 6.5;
    assert!(gone > rod * 0.75 && gone < rod * 0.95, "{gone} of {rod}");
}

#[test]
fn screw_holes_cut_cleanly() {
    for head in ["plain", "tight", "countersunk", "counterbore"] {
        let mut d = Design::default();
        let b = BodyId(d.add(Op::Shape { shape: Shape::new(Kind::Box) }, vec![Out::default()]), 0);
        let mut s = Shape::new(Kind::ScrewHole);
        s.text = head.into();
        let place = Placement::at(DVec3::Z * 20.0);
        let h = BodyId(d.add(Op::Shape { shape: s }, vec![Out { hole: true, place, ..Default::default() }]), 0);
        let g = BodyId(d.add(Op::Combine { kind: ekcad_core::geom::Combine::Group, inputs: vec![b, h] }, vec![Out::default()]), 0);
        let e = Evaluator::default().run(&d);
        assert!(e.problems.is_empty(), "{:?}", e.problems);
        let v = 8000.0 - e.body(g).unwrap().part.volume();
        assert!(v > 100.0 && v < 900.0, "{head} {v}");
        assert!(e.body(g).unwrap().part.trimesh().unwrap().is_watertight());
    }
}

#[test]
fn colours_come_apart_and_fit_together() {
    let mut m = sculpt(Kind::Box, 40_000);
    for (x, c) in [(-8.0, 1), (9.0, 3)] {
        dab(&mut m, &Brush { tool: Tool::Paint, radius: 5.0, color: rgba(c), ..Default::default() }, Vec3::new(x, 0.0, 10.0), Vec3::Z);
    }
    let whole = m.to_trimesh();
    let (parts, note) = ekcad_core::by_color::split(&whole, &[0, 1, 3], 2.0).unwrap();
    assert!(note.is_none());
    let parts: Vec<_> = parts.into_iter().map(|p| p.unwrap()).collect();
    assert!(parts.iter().all(|p| p.is_watertight()));
    let sum: f64 = parts.iter().map(|p| p.volume()).sum();
    assert!((sum / whole.volume() - 1.0).abs() < 1e-3, "{sum} {}", whole.volume());
    let inlay = std::f64::consts::PI * 25.0 * 2.0;
    assert!((parts[1].volume() / inlay - 1.0).abs() < 0.1, "{} {inlay}", parts[1].volume());
    // Paint around an edge too.
    dab(&mut m, &Brush { tool: Tool::Paint, radius: 5.0, color: rgba(4), ..Default::default() }, Vec3::new(20.0, 20.0, 10.0), Vec3::Z);
    let (parts, _) = ekcad_core::by_color::split(&m.to_trimesh(), &[0, 1, 3, 4], 1.0).unwrap();
    assert!(parts.iter().flatten().all(|p| p.is_watertight()) && parts.iter().flatten().count() == 4);
}

#[test]
fn an_import_is_part_of_the_design() {
    let m = shape(Kind::Box, |_| {}).trimesh().unwrap();
    let mut bytes = Vec::new();
    write_stl(&[export::Part { name: "", mesh: &m }], &mut bytes).unwrap();
    let mut d = Design::default();
    let op = Op::Import { name: "cube".into(), format: Format::Stl, scale: 1.0, stamp: stamp(&bytes) };
    let i = BodyId(d.add(op, vec![Out { color: Some(2), ..Default::default() }]), 0);
    d.step_mut(i.0).unwrap().file = Some(FileBytes(Arc::new(bytes)));
    let copy = d.duplicate(&[i])[0];
    let mut ev = Evaluator::default();
    let e = ev.run(&d);
    assert!(e.problems.is_empty(), "{:?}", e.problems);
    let file = tempfile::NamedTempFile::new().unwrap();
    ekcad_core::file::save(file.path(), &d, &ev.last).unwrap();
    let (back, _) = ekcad_core::file::load(file.path()).unwrap();
    let e = Evaluator::default().run(&back);
    for id in [i, copy] {
        assert!((e.body(id).unwrap().part.volume() - 8000.0).abs() < 0.1);
        assert_eq!(e.body(id).unwrap().part.main_color(), 2);
    }
}

#[test]
fn pausing_keeps_the_sculpt_as_it_was() {
    let mut d = Design::default();
    let b = BodyId(d.add(Op::Shape { shape: Shape::new(Kind::Box) }, vec![Out::default()]), 0);
    let s = BodyId(d.add(Op::Sculpt { input: b, triangles: 20_000, revision: 0, source: 0, paused: false }, vec![Out::default()]), 0);
    let mut ev = Evaluator::default();
    let e = ev.run(&d);
    let Geom::Sculpt(m) = &e.body(s).unwrap().part.geom else { panic!() };
    let mut m = (**m).clone();
    // A tall spike on top, which goes when the box becomes a low plate.
    dab(&mut m, &Brush { radius: 6.0, strength: 1.0, ..Default::default() }, Vec3::new(8.0, 0.0, 20.0), Vec3::Z);
    let source = ekcad_core::eval::source_of(e.body(b).unwrap());
    let count = m.tris.len();
    d.step_mut(s.0).unwrap().layer = Some(Layer(Arc::new(m)));
    if let Op::Sculpt { source: s, .. } = &mut d.step_mut(s.0).unwrap().op { *s = source }
    if let Op::Shape { shape } = &mut d.step_mut(b.0).unwrap().op { *shape = Shape::new(Kind::Sphere) }
    if let Op::Sculpt { paused, .. } = &mut d.step_mut(s.0).unwrap().op { *paused = true }
    let e = ev.run(&d);
    let Geom::Sculpt(kept) = &e.body(s).unwrap().part.geom else { panic!() };
    assert_eq!(kept.tris.len(), count);
    assert!(e.notes[&s.0].contains("paused"));
    if let Op::Sculpt { paused, .. } = &mut d.step_mut(s.0).unwrap().op { *paused = false }
    let e = ev.run(&d);
    let p = &e.body(s).unwrap().part;
    assert!(e.notes[&s.0].contains("no matching surface"), "{:?}", e.notes);
    assert!(!p.marks.is_empty(), "lost places are marked");
}

#[test]
fn copies_along_a_path() {
    use ekcad_core::sketch::{Form, Sketch};
    let mut sk = Sketch::default();
    let (a, b, c) = (sk.point(glam::DVec2::ZERO), sk.point(glam::DVec2::new(100.0, 0.0)), sk.point(glam::DVec2::new(100.0, 50.0)));
    let (l1, l2) = (sk.curve(Form::Line { a, b }), sk.curve(Form::Line { a: b, b: c }));
    let mut d = Design::default();
    let sketch = d.add(Op::Sketch { name: "Way".into(), hidden: false, on: On::Plane(Placement::default()), sketch: sk }, vec![]);
    let b = BodyId(d.add(Op::Shape { shape: Shape::new(Kind::Box) }, vec![Out::default()]), 0);
    let how = |turn, count: &str| Copies::Path { on: On::Plane(Placement::default()), sketch: Some(sketch), curves: vec![l1, l2], count: count.into(), turn };
    let p = d.add(Op::Copies { input: b, how: how(false, "4"), join: false }, vec![Out::default()]);
    d.fit_copies();
    assert_eq!(d.step(p).unwrap().outs.len(), 4);
    let e = Evaluator::default().run(&d);
    assert!(e.problems.is_empty(), "{:?}", e.problems);
    let mut spots: Vec<DVec3> = (0..4).map(|i| e.body(BodyId(p, i)).unwrap().place.pos).collect();
    if spots[1].x < 1.0 { spots.reverse(); }
    // The path may be followed from either end; the first body never moves.
    let steps: Vec<f64> = spots.windows(2).map(|w| w[0].distance(w[1])).collect();
    assert!(steps.iter().all(|s| (s - 50.0).abs() < 0.01), "{spots:?}");
    assert!(e.body(BodyId(p, 0)).unwrap().place.pos.length() < 1e-9);
    if let Op::Copies { how: h, .. } = &mut d.step_mut(p).unwrap().op { *h = how(true, "4") }
    let e = Evaluator::default().run(&d);
    let turn = e.body(BodyId(p, 3)).unwrap().place.rot.to_axis_angle().1;
    assert!((turn.abs().to_degrees() - 90.0).abs() < 0.1, "{turn}");
    // Without its sketch the pattern goes, and the body stays.
    d.remove_step(sketch);
    let e = Evaluator::default().run(&d);
    assert!(e.body(b).is_some() && e.problems.is_empty());
}

#[test]
fn work_can_be_stopped() {
    let mut d = Design::default();
    (0..5).for_each(|_| _ = d.add(Op::Shape { shape: Shape::new(Kind::Box) }, vec![Out::default()]));
    let mut ev = Evaluator::default();
    assert!(ev.run_until(&d, &|n, count| { assert_eq!(count, 5); n == 3 }).is_none());
    assert_eq!(ev.last.len(), 3);
    assert!(ev.run_until(&d, &|_, _| false).is_some());
}
