//! Measures the core against the targets in REQUIREMENTS.md (no graphics).
//! cargo run --release -p ekcad-core --example speed
use ekcad_core::{brush::*, mesh::*, remesh::*, geom::*, shape::*};
use glam::Vec3;
use std::time::Instant;

fn main() {
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1e3;
    let t = Instant::now();
    let shape = Shape { width: 60.0, depth: 40.0, height: 30.0, detail: 6.0, ..Shape::new(Kind::Box) };
    let base = Part::solid(shape.build().unwrap(), Some(0), &[]).unwrap().trimesh().unwrap();
    println!("solid + tessellate          {:8.1} ms", ms(t));
    for target in [500_000, 1_000_000, 2_000_000] {
        let h = voxel_for_triangles(&base, target);
        let t = Instant::now();
        let first = remesh(&base, h).unwrap();
        println!("\n{} triangles, voxel {h:.3} mm\n  remesh from solid         {:8.1} ms", first.tris.len(), ms(t));
        let t = Instant::now();
        let again = remesh(&first, h).unwrap();
        println!("  remesh dense mesh         {:8.1} ms", ms(t));
        let t = Instant::now();
        let mut m = SculptMesh::new(again);
        println!("  build patches ({:4})      {:8.1} ms", m.patches.len(), ms(t));
        for (radius, tool) in [(3.0, Tool::Draw), (8.0, Tool::Draw), (8.0, Tool::Smooth), (15.0, Tool::Draw)] {
            let brush = Brush { tool, radius, strength: 0.5, invert: false, color: [0; 4] };
            let (mut times, mut bytes) = (Vec::new(), 0);
            m.take_dirty();
            m.begin_stroke();
            for i in 0..120 {
                let x = -24.0 + i as f32 * 0.4;
                let t = Instant::now();
                let hit = m.raycast(Vec3::new(x, 14.0, 100.0), Vec3::NEG_Z).unwrap();
                dab(&mut m, &brush, hit.point, hit.normal);
                for p in m.take_dirty() {
                    bytes += size_of_val(&m.gpu_vertices(m.patches[p].verts.clone())[..]);
                }
                times.push(ms(t));
            }
            let mut step = m.end_stroke().unwrap();
            times.sort_by(f64::total_cmp);
            let u = Instant::now();
            m.swap(&mut step);
            println!(
                "  {:7} brush r={radius:4} mm    {:8.2} ms typical, {:.2} ms worst, {:4} KB per dab, undo {:.1} ms",
                format!("{tool:?}"), times[60], times[119], bytes / 120 / 1024, ms(u)
            );
        }
    }
}
