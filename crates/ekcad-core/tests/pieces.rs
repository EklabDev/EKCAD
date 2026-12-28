//! Taking a body apart where it does not hang together.

use ekcad_core::bring::{Format, read};
use ekcad_core::geom::Part;
use ekcad_core::mesh::TriMesh;
use ekcad_core::pieces::split;
use glam::{DVec3, Vec3};

/// A closed box. Turned inward it is a hollow.
fn cube(at: Vec3, size: f32, inward: bool) -> Vec<[Vec3; 3]> {
    let p = |i: usize| at + Vec3::new((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32) * size;
    let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
    quads.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).map(|t| if inward { [t[0], t[2], t[1]] } else { t }).map(|t| t.map(p)).collect()
}

fn mesh(list: Vec<[Vec3; 3]>, color: impl Fn(usize) -> [u8; 4]) -> Part {
    let mut m = TriMesh::default();
    for (i, t) in list.iter().enumerate() {
        m.positions.extend(t);
        m.colors.extend([color(i); 3]);
        m.tris.push([0, 1, 2].map(|k| (i * 3 + k) as u32));
    }
    m.rest = m.positions.clone();
    Part::mesh(m, None).unwrap()
}

fn volumes(parts: &[Part]) -> Vec<f64> {
    parts.iter().map(|p| p.volume().round()).collect()
}

#[test]
fn an_stl_with_copies_becomes_single_objects() {
    let list: Vec<_> = (0..12).flat_map(|i| cube(Vec3::new((i % 4) as f32 * 15.0, (i / 4) as f32 * 15.0, 0.0), 10.0, false)).collect();
    let mut stl = vec![0u8; 80];
    stl.extend((list.len() as u32).to_le_bytes());
    for t in &list {
        stl.extend([0u8; 12]);
        t.iter().flat_map(|p| p.to_array()).for_each(|v| stl.extend(v.to_le_bytes()));
        stl.extend([0u8; 2]);
    }
    let (bodies, _) = read(&stl, Format::Stl, 1.0).unwrap();
    assert_eq!(bodies.len(), 1);
    let (parts, count) = split(&bodies[0].part, 200).unwrap();
    assert_eq!((parts.len(), count), (12, 12));
    assert!(parts.iter().all(|p| p.trimesh().unwrap().is_watertight() && (p.volume() - 1000.0).abs() < 0.1));
    // In the order of the file, and where they were.
    assert_eq!(parts[5].bounds.min.round(), Vec3::new(15.0, 15.0, 0.0));
    // Too many: the last body holds the rest.
    let (parts, count) = split(&bodies[0].part, 5).unwrap();
    assert_eq!((volumes(&parts), count), (vec![1000.0, 1000.0, 1000.0, 1000.0, 8000.0], 12));
}

#[test]
fn hollows_stay_with_what_is_around_them() {
    // A hollow box with a loose cube in it, which is hollow too, and one inside out next to it.
    let all = [
        cube(Vec3::splat(6.0), 8.0, false),
        cube(Vec3::splat(8.0), 4.0, true),
        cube(Vec3::splat(2.0), 16.0, true),
        cube(Vec3::ZERO, 20.0, false),
        cube(Vec3::new(40.0, 0.0, 0.0), 10.0, true),
    ];
    let (parts, count) = split(&mesh(all.concat(), |_| [200; 4]), 200).unwrap();
    assert_eq!(count, 3);
    assert_eq!(volumes(&parts), [512.0 - 64.0, 8000.0 - 4096.0, 1000.0]);
}

#[test]
fn touching_is_not_joined_and_paint_stays() {
    // Two cubes with one edge in common, and a third with one corner.
    let all = [cube(Vec3::ZERO, 10.0, false), cube(Vec3::new(10.0, 10.0, 0.0), 10.0, false), cube(Vec3::new(-10.0, -10.0, -10.0), 10.0, false)];
    let (parts, count) = split(&mesh(all.concat(), |t| ekcad_core::color::rgba(if t < 6 { 1 } else { 3 })), 200).unwrap();
    assert_eq!((count, volumes(&parts)), (3, vec![1000.0; 3]));
    assert_eq!(parts[0].colors().unwrap().len(), 2);
    assert_eq!(parts[1].colors().unwrap(), [3]);
}

#[test]
fn solids_stay_exact() {
    use cadrum::Solid;
    let two = vec![Solid::cube(DVec3::ZERO, DVec3::splat(10.0)), Solid::cylinder(4.0, DVec3::Z * 8.0).translate(DVec3::X * 30.0)];
    let (parts, count) = split(&Part::solid(two, Some(2), &[]).unwrap(), 200).unwrap();
    assert_eq!((parts.len(), count), (2, 2));
    assert!(parts.iter().all(|p| p.is_solid() && p.main_color() == 2));
}

#[test]
fn a_large_file_is_quick() {
    // About a million triangles in 150 objects.
    let ball = {
        let (n, m) = (82, 41);
        let p = |i: usize, j: usize| {
            let (a, b) = ((i % n) as f32 / n as f32 * std::f32::consts::TAU, j as f32 / m as f32 * std::f32::consts::PI);
            if j == 0 { Vec3::Z * 5.0 } else if j == m { Vec3::Z * -5.0 } else { Vec3::new(a.cos() * b.sin(), a.sin() * b.sin(), b.cos()) * 5.0 }
        };
        let quads = (0..n).flat_map(|i| (0..m).map(move |j| (i, j)));
        quads.flat_map(|(i, j)| {
            let [a, b, c, d] = [p(i, j), p(i, j + 1), p(i + 1, j + 1), p(i + 1, j)];
            [(j + 1 < m).then_some([a, b, c]), (j > 0).then_some([a, c, d])]
        }).flatten().collect::<Vec<_>>()
    };
    let list: Vec<_> = (0..150).flat_map(|i| {
        let by = Vec3::new((i % 15) as f32, (i / 15) as f32, 0.0) * 12.0;
        ball.iter().map(move |t| t.map(|p| p + by)).collect::<Vec<_>>()
    }).collect();
    let part = mesh(list, |_| [200; 4]);
    let start = std::time::Instant::now();
    let (parts, count) = split(&part, 200).unwrap();
    println!("{} triangles in {:?}", part.tris.len(), start.elapsed());
    assert_eq!((parts.len(), count), (150, 150));
    assert!(start.elapsed().as_secs_f64() < 8.0);
}
