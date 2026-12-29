//! How long a click on a large mesh takes to make a flat face.
//! cargo run --release -p ekcad-core --example patch_speed
use ekcad_core::{geom::Part, mesh::TriMesh, patch::{Mark, UNEVEN}};
use glam::Vec3;
use std::time::Instant;

fn main() {
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1e3;
    for (n, wave) in [(290usize, 0.0f32), (290, 2.0), (650, 0.0), (650, 2.0)] {
        // Six squares of n by n, bent into waves or not.
        let mut m = TriMesh::default();
        for k in 0..6 {
            let p = |i: usize, j: usize| {
                let (x, y) = (i as f32 * 60.0 / n as f32, j as f32 * 60.0 / n as f32);
                Vec3::new(x, y, k as f32 * 10.0 + wave * (x * 0.3).sin() * (y * 0.2).cos())
            };
            for i in 0..n {
                for j in 0..n {
                    for t in [[p(i, j), p(i + 1, j), p(i + 1, j + 1)], [p(i, j), p(i + 1, j + 1), p(i, j + 1)]] {
                        let l = m.positions.len() as u32;
                        m.positions.extend(t);
                        m.colors.extend([[0; 4]; 3]);
                        m.tris.push([l, l + 1, l + 2]);
                    }
                }
            }
        }
        m.rest = m.positions.clone();
        let part = Part::mesh(m, None).unwrap();
        let from = Vec3::new(20.2, 31.3, 90.0);
        let t = Instant::now();
        part.hit(from, Vec3::NEG_Z);
        let first = ms(t);
        let t = Instant::now();
        let (d, _, tri) = part.hit(from, Vec3::NEG_Z).unwrap();
        let hit = ms(t);
        let mark = Mark::new(&part, from + Vec3::NEG_Z * d, UNEVEN, None);
        let t = Instant::now();
        let p = part.patch_at(tri, &mark).unwrap();
        let face = ms(t);
        println!("{:9} triangles, wave {wave}: ray {first:6.1} and then {hit:5.2} ms, face of {:7} {:6.1} ms", part.tris.len(), p.tris.len(), face);
    }
}
