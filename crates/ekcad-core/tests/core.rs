use ekcad_core::brush::{Brush, Grab, Symmetry, Tool, dab, dab_all};
use ekcad_core::export::{Part, write_3mf, write_stl};
use ekcad_core::mesh::{Rgba, SculptMesh, TriMesh};
use ekcad_core::remesh::{RemeshError, remesh, voxel_for_triangles};
use ekcad_core::geom::{Combine, Geom, Part as Body, Placed, Placement, combine};
use ekcad_core::shape::{Kind, Shape};
use ekcad_core::transfer::transfer;
use glam::{DVec3, Vec3};
use std::sync::Arc;
use std::io::{Cursor, Read};

const GREY: Rgba = [200, 200, 200, 255];
const RED: Rgba = [220, 40, 40, 255];

/// A box with rounded corners and a hole: a stand-in for a typical part.
#[derive(Clone, Copy, Debug)]
struct Block {
    width: f64,
    depth: f64,
    height: f64,
    fillet: f64,
    hole: f64,
}
impl Default for Block {
    fn default() -> Self {
        Self { width: 60.0, depth: 40.0, height: 30.0, fillet: 6.0, hole: 14.0 }
    }
}
fn body(shape: &Shape, color: u8, at: DVec3) -> Placed {
    Placed { part: Arc::new(Body::solid(shape.build().unwrap(), Some(color), &[]).unwrap()), place: Placement::at(at) }
}
impl Block {
    fn part(&self) -> Body {
        let plate = Shape { width: self.width, depth: self.depth, height: self.height, detail: self.fillet, ..Shape::new(Kind::Box) };
        let hole = Shape { width: self.hole, height: self.height + 10.0, ..Shape::new(Kind::Cylinder) };
        let inputs = [(body(&plate, 0, DVec3::ZERO), false), (body(&hole, 0, DVec3::Z * -5.0), false)];
        combine(Combine::Subtract, &inputs).unwrap()
    }
    fn volume(&self) -> f64 {
        let Geom::Solid(s) = self.part().geom else { panic!("not a solid") };
        s.into_inner().unwrap().iter().map(|s| s.volume()).sum()
    }
}

fn block_mesh(block: Block, tris: usize) -> (TriMesh, f32) {
    let t = block.part().trimesh().unwrap();
    let h = voxel_for_triangles(&t, tris);
    (remesh(&t, h).unwrap(), h)
}

fn cube(min: Vec3, size: f32, color: Rgba) -> TriMesh {
    let p = (0..8).map(|c| min + Vec3::new((c & 1) as f32, (c >> 1 & 1) as f32, (c >> 2) as f32) * size).collect();
    let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
    TriMesh::new(p, quads.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).collect(), color)
}

fn join(a: &TriMesh, b: &TriMesh) -> TriMesh {
    let mut m = a.clone();
    let n = a.positions.len() as u32;
    m.positions.extend(&b.positions);
    m.rest.extend(&b.rest);
    m.colors.extend(&b.colors);
    m.tris.extend(b.tris.iter().map(|t| t.map(|i| i + n)));
    m
}

/// Asks a separate library whether this is a valid closed solid.
fn manifold_volume(m: &TriMesh) -> f64 {
    let v: Vec<f32> = m.positions.iter().flat_map(|p| p.to_array()).collect();
    let solid = manifold3d::Manifold::from_mesh_f32(&v, 3, m.tris.as_flattened()).expect("not a closed solid");
    solid.status().unwrap();
    solid.volume()
}

fn close(a: f64, b: f64, share: f64) {
    assert!((a - b).abs() <= b.abs() * share, "{a} is not within {}% of {b}", share * 100.0);
}

const DRAW: Brush = Brush { tool: Tool::Draw, radius: 8.0, strength: 0.8, invert: false, color: RED, falloff: ekcad_core::brush::Falloff::Smooth };

fn sculpt_top(m: &mut SculptMesh, x: f32) {
    for _ in 0..8 {
        let hit = m.raycast(Vec3::new(x, 0.0, 100.0), Vec3::NEG_Z).unwrap();
        dab(m, &DRAW, hit.point, Vec3::Z);
    }
}

#[test]
fn solid_has_exact_dimensions_and_a_closed_mesh() {
    let b = Block::default();
    let corner_loss = (4.0 - std::f64::consts::PI) * b.fillet * b.fillet;
    let hole = std::f64::consts::PI * (b.hole / 2.0).powi(2);
    close(b.volume(), (b.width * b.depth - corner_loss - hole) * b.height, 1e-6);
    let mesh = b.part().trimesh().unwrap();
    assert!(mesh.is_watertight());
    close(mesh.volume(), b.volume(), 0.002);
    assert!((mesh.bounds().size() - Vec3::new(60.0, 40.0, 30.0)).abs().max_element() < 1e-3);
}

#[test]
fn remesh_is_closed_accurate_and_close_to_target() {
    for target in [20_000, 200_000] {
        let (m, _) = block_mesh(Block::default(), target);
        assert!(m.is_watertight());
        let exact = Block::default().volume();
        close(m.volume(), exact, 0.01);
        close(manifold_volume(&m), exact, 0.01);
        close(m.tris.len() as f64, target as f64, 0.1);
    }
}

#[test]
fn remesh_fuses_overlapping_shapes_and_keeps_colours() {
    let both = join(&cube(Vec3::ZERO, 10.0, GREY), &cube(Vec3::splat(5.0), 10.0, RED));
    let m = remesh(&both, 0.2).unwrap();
    assert!(m.is_watertight());
    close(manifold_volume(&m), 2000.0 - 125.0, 0.01);
    for (p, c) in m.positions.iter().zip(&m.colors) {
        if p.max_element() < 4.5 {
            assert_eq!(*c, GREY);
        }
        if p.min_element() > 10.5 {
            assert_eq!(*c, RED);
        }
    }
}

#[test]
fn remesh_survives_awkward_contacts() {
    // Cubes touching at one corner, along one edge, and nearly touching.
    for offset in [Vec3::splat(10.0), Vec3::new(10.0, 10.0, 0.0), Vec3::new(10.05, 0.0, 0.0)] {
        for h in [0.37, 0.5, 1.0] {
            let m = remesh(&join(&cube(Vec3::ZERO, 10.0, GREY), &cube(offset, 10.0, GREY)), h).unwrap();
            assert!(m.is_watertight(), "offset {offset}, voxel {h}");
        }
    }
}

#[test]
fn remesh_refuses_bad_requests() {
    assert_eq!(remesh(&TriMesh::default(), 1.0).err(), Some(RemeshError::Empty));
    assert_eq!(remesh(&cube(Vec3::ZERO, 10.0, GREY), 0.001).err(), Some(RemeshError::TooFine));
}

#[test]
fn a_dab_is_local_and_undo_is_exact() {
    let mut m = SculptMesh::new(block_mesh(Block::default(), 200_000).0);
    let before = m.positions.clone();
    m.take_dirty();
    m.begin_stroke();
    sculpt_top(&mut m, -20.0);
    let mut step = m.end_stroke().unwrap();
    let after = m.positions.clone();

    let dirty = m.take_dirty().len();
    assert!(dirty > 0 && dirty < m.patches.len() / 2, "{dirty} of {} patches", m.patches.len());
    for (a, b) in before.iter().zip(&after) {
        assert!(a == b || (a.truncate().distance(glam::Vec2::new(-20.0, 0.0)) <= 8.01 && b.z >= a.z));
    }
    // Normals refreshed only around the brush must match a full recalculation.
    let normals = m.normals.clone();
    let full = SculptMesh::new(m.to_trimesh());
    assert_eq!(full.normals.len(), normals.len());
    let hit = m.raycast(Vec3::new(-20.0, 0.0, 100.0), Vec3::NEG_Z).unwrap();
    let hit2 = full.raycast(Vec3::new(-20.0, 0.0, 100.0), Vec3::NEG_Z).unwrap();
    assert!(hit.point.distance(hit2.point) < 1e-4 && hit.normal.distance(hit2.normal) < 1e-3);

    m.swap(&mut step);
    assert!(m.positions == before, "undo");
    m.swap(&mut step);
    assert!(m.positions == after && m.normals.iter().zip(&normals).all(|(a, b)| a.distance(*b) < 1e-4), "redo");
}

#[test]
fn every_brush_keeps_the_mesh_closed_and_finite() {
    use Tool::{Crease, Draw, Flatten, Inflate, Paint, Pinch, Smooth};
    let start = block_mesh(Block::default(), 50_000).0;
    for tool in [Draw, Smooth, Inflate, Flatten, Pinch, Crease, Paint] {
        let mut m = SculptMesh::new(start.clone());
        sculpt_top(&mut m, -20.0);
        let before = (m.positions.clone(), m.colors.clone());
        for _ in 0..10 {
            let hit = m.raycast(Vec3::new(-18.0, 2.0, 100.0), Vec3::NEG_Z).unwrap();
            dab(&mut m, &Brush { tool, ..DRAW }, hit.point, hit.normal);
        }
        assert!((m.positions.clone(), m.colors.clone()) != before, "{tool:?} did nothing");
        assert!(m.positions.iter().all(|p| p.is_finite()));
        assert!(m.to_trimesh().is_watertight());
    }
    let mut m = SculptMesh::new(start);
    let top = m.raycast(Vec3::new(-20.0, 0.0, 100.0), Vec3::NEG_Z).unwrap();
    let grab = Grab::new(&m, &DRAW, top.point);
    grab.drag(&mut m, Vec3::Z * 3.0);
    grab.drag(&mut m, Vec3::Z * 5.0);
    let z = m.raycast(Vec3::new(-20.0, 0.0, 100.0), Vec3::NEG_Z).unwrap().point.z;
    assert!((z - 35.0).abs() < 0.1, "grab should follow the last position, got {z}");
}

#[test]
fn sculpting_survives_changes_to_the_solid() {
    let base = Block::default();
    let (mesh, _) = block_mesh(base, 100_000);
    let mut old = SculptMesh::new(mesh);
    sculpt_top(&mut old, -20.0);
    let hit = old.raycast(Vec3::new(22.0, 0.0, 100.0), Vec3::NEG_Z).unwrap();
    dab(&mut old, &Brush { tool: Tool::Paint, radius: 4.0, ..DRAW }, hit.point, hit.normal);
    let height = |m: &SculptMesh, x: f32| m.raycast(Vec3::new(x, 0.0, 200.0), Vec3::NEG_Z).unwrap().point.z;
    let bump = height(&old, -20.0) - 30.0;
    assert!(bump > 2.0);
    let reds = |m: &SculptMesh| m.colors.iter().filter(|c| c[..3] == RED[..3]).count();

    // Wider and taller: the bump rides along. Small hole change: it stays put.
    for (changed, x) in [
        (Block { width: 90.0, ..base }, -30.0),
        (Block { height: 45.0, ..base }, -20.0),
        (Block { hole: 16.0, ..base }, -20.0),
    ] {
        let (fresh, h) = block_mesh(changed, 100_000);
        let (mesh, report) = transfer(fresh, &old, h);
        assert!(mesh.is_watertight());
        let new = SculptMesh::new(mesh);
        let got = height(&new, x) - changed.height as f32;
        assert!((got - bump).abs() < 0.3, "{changed:?}: bump {got}, expected {bump}");
        assert!(height(&new, 25.0) - (changed.height as f32) < 0.05);
        assert!(reds(&new) > reds(&old) / 3, "{changed:?} lost its paint");
        assert!(report.kept > report.lost * 10, "{changed:?} {report:?}");
    }
    // Remeshing in between must not make it forget the original surface.
    let t = old.to_trimesh();
    let again = SculptMesh::new(remesh(&t, voxel_for_triangles(&t, 60_000)).unwrap());
    let (fresh, h) = block_mesh(Block { height: 45.0, ..base }, 100_000);
    let new = SculptMesh::new(transfer(fresh, &again, h).0);
    assert!((height(&new, -20.0) - 45.0 - bump).abs() < 0.3);
    // A hole that swallows the bump must say so.
    let (fresh, h) = block_mesh(Block { hole: 38.0, ..base }, 100_000);
    assert!(transfer(fresh, &old, h).1.lost > 0);
}

#[test]
fn exports_hold_solids_and_meshes_together() {
    let mut m = SculptMesh::new(block_mesh(Block::default(), 20_000).0);
    let hit = m.raycast(Vec3::new(-20.0, 0.0, 100.0), Vec3::NEG_Z).unwrap();
    dab(&mut m, &Brush { tool: Tool::Paint, ..DRAW }, hit.point, hit.normal);
    let (sculpt, peg) = (m.to_trimesh(), body(&Shape::new(Kind::Cylinder), 1, DVec3::ZERO).part.trimesh().unwrap());
    let parts = [Part { name: "Block <1>", mesh: &sculpt }, Part { name: "Peg", mesh: &peg }];

    let mut stl = Vec::new();
    write_stl(&parts, &mut stl).unwrap();
    let count = sculpt.tris.len() + peg.tris.len();
    assert_eq!(stl.len(), 84 + count * 50);
    assert_eq!(u32::from_le_bytes(stl[80..84].try_into().unwrap()) as usize, count);

    let mut file = Cursor::new(Vec::new());
    write_3mf(&parts, &[], &mut file).unwrap();
    let mut zip = zip::ZipArchive::new(file).unwrap();
    let mut xml = String::new();
    zip.by_name("3D/3dmodel.model").unwrap().read_to_string(&mut xml).unwrap();
    assert_eq!(xml.matches("<triangle ").count(), count);
    // The two overlap, so an assembly holds them together.
    assert_eq!(xml.matches("<object ").count(), 3);
    assert_eq!(xml.matches("<item ").count(), 1);
    assert!(xml.contains("unit=\"millimeter\"") && xml.contains("Block &lt;1&gt;"));
    assert!(xml.contains("pid=\"1\" p1=\"1\""), "painted triangles need their own colour");
}

#[test]
fn brushes_repeat_with_symmetry() {
    let (m, _) = block_mesh(Block::default(), 60_000);
    let flat = SculptMesh::new(m);
    let top = |m: &SculptMesh, x: f32, y: f32| m.raycast(Vec3::new(x, y, 100.0), Vec3::NEG_Z).unwrap().point.z;
    let height = top(&flat, 20.0, 5.0);
    let mirror = MIRROR;
    let count = |mirror, turns| Symmetry { mirror, turns, ..MIRROR }.images().len();
    assert_eq!(count([true, false, false], 1), 2);
    assert_eq!(count([true, true, true], 1), 8);
    // Two mirrors already contain half a turn.
    assert_eq!((count([true, true, false], 2), count([true, false, false], 5)), (4, 10));

    let mut m = flat.clone();
    let hit = m.raycast(Vec3::new(20.0, 5.0, 100.0), Vec3::NEG_Z).unwrap();
    dab_all(&mut m, &DRAW, hit.point, Vec3::Z, &mirror.images());
    assert!(top(&m, 20.0, 5.0) > height + 0.4 && (top(&m, -20.0, 5.0) - top(&m, 20.0, 5.0)).abs() < 0.02);

    // On the mirror itself the surface moves as far as without one.
    let place = Vec3::new(0.0, 14.0, height);
    let (mut one, mut two) = (flat.clone(), flat.clone());
    dab(&mut one, &DRAW, place, Vec3::Z);
    dab_all(&mut two, &DRAW, place, Vec3::Z, &mirror.images());
    let far = one.positions.iter().zip(&two.positions).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max);
    assert!(far < 1e-5, "{far}");

    // Pulling sideways next to the mirror keeps the middle where it is.
    let mut m = flat.clone();
    let grab = Grab::all(&m, &Brush { tool: Tool::Grab, ..DRAW }, Vec3::new(3.0, 14.0, height), &mirror.images());
    let middle: Vec<usize> = (0..m.positions.len()).filter(|&v| m.positions[v].x.abs() < 1e-4).collect();
    grab.drag(&mut m, Vec3::new(4.0, 0.0, 3.0));
    assert!(middle.iter().all(|&v| m.positions[v].x.abs() < 1e-3));
    assert!((top(&m, 5.0, 14.0) - top(&m, -5.0, 14.0)).abs() < 0.05 && top(&m, 0.0, 14.0) > height + 1.0);
}

const MIRROR: Symmetry = Symmetry { center: Vec3::ZERO, rot: glam::Quat::IDENTITY, mirror: [true, false, false], turns: 1, axis: 2 };
