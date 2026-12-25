//! One body for every colour of a painted shape, for printing them separately.

use crate::bring::append;
use crate::color;
use crate::geom::{from_manifold, to_manifold};
use crate::mesh::{Rgba, TriMesh};
use crate::simplify::{compact, paint_faces};
use glam::Vec3;
use std::collections::HashMap;

/// Cuts painted areas out of the body, `depth` deep. The first colour keeps
/// everything else. A colour without anything left gives None.
pub fn split(mesh: &TriMesh, colors: &[u8], depth: f64) -> Result<(Vec<Option<TriMesh>>, Option<String>), String> {
    if !(depth > 0.0 && depth.is_finite()) {
        return Err("The depth must be above 0 mm.".into());
    }
    if colors.is_empty() {
        return Err("Nothing is painted here.".into());
    }
    let (positions, tris, paint) = mesh.weld();
    let paint: Vec<u8> = paint.iter().map(|c| color::nearest(*c)).collect();
    let mut normals = vec![Vec3::ZERO; positions.len()];
    for t in &tris {
        let [a, b, c] = t.map(|i| positions[i as usize]);
        // Weighted by angle, so that corners lean evenly to all sides.
        let n = (b - a).cross(c - a).normalize_or_zero();
        for k in 0..3 {
            let [p, q, r] = [0, 1, 2].map(|j| positions[t[(k + j) % 3] as usize]);
            normals[t[k] as usize] += n * (q - p).angle_between(r - p).max(1e-4);
        }
    }
    normals.iter_mut().for_each(|n| *n = n.normalize_or_zero());

    // Separate pieces of a single colour go over whole.
    let piece = pieces(positions.len(), &tris);
    let mut only: HashMap<u32, Option<u8>> = HashMap::new();
    for (t, c) in tris.iter().zip(&paint) {
        let e = only.entry(piece[t[0] as usize]).or_insert(Some(*c));
        if *e != Some(*c) {
            *e = None;
        }
    }
    let whole = |t: usize| only[&piece[tris[t][0] as usize]];
    let pick = |want: &dyn Fn(usize) -> bool| {
        let list: Vec<[u32; 3]> = (0..tris.len()).filter(|&t| want(t)).map(|t| tris[t]).collect();
        compact(TriMesh::new(positions.clone(), list, color::rgba(0)))
    };
    let mixed = pick(&|t| whole(t).is_none());
    let mut rest = if mixed.tris.is_empty() { None } else { Some(to_manifold(&mixed)?) };
    let body = rest.clone();
    let mut out: Vec<Option<TriMesh>> = Vec::new();
    for (n, &c) in colors.iter().enumerate() {
        let mut m = pick(&|t| whole(t) == Some(c));
        if n > 0
            && let (Some(body), Some(left)) = (&body, &rest)
        {
            let area: Vec<[u32; 3]> = (0..tris.len()).filter(|&t| whole(t).is_none() && paint[t] == c).map(|t| tris[t]).collect();
            if !area.is_empty() {
                let slab = to_manifold(&thicken(&positions, &normals, &area, depth as f32))
                    .map_err(|_| "This paint has an outline that cannot be cut out. Smooth its border, or remesh first.")?;
                // Where two colours reach the same place, the first one gets it.
                let cut = left.intersection(&body.intersection(&slab));
                append(&mut m, &from_manifold(&cut)?);
                rest = Some(left.difference(&slab));
            }
        }
        out.push(Some(m));
    }
    if let (Some(rest), Some(Some(first))) = (rest, out.first_mut()) {
        append(first, &from_manifold(&rest)?);
    }
    let mut out: Vec<Option<TriMesh>> = out.into_iter().map(|m| m.filter(|m| !m.tris.is_empty())).collect();
    for (m, c) in out.iter_mut().zip(colors) {
        if let Some(m) = m {
            let all: Vec<Rgba> = vec![color::rgba(*c); m.tris.len()];
            *m = paint_faces(m, &all);
        }
    }
    let gone = out.iter().filter(|m| m.is_none()).count();
    Ok((out, (gone > 0).then(|| "Some colors are no longer on this body.".into())))
}

fn pieces(count: usize, tris: &[[u32; 3]]) -> Vec<u32> {
    let mut to: Vec<u32> = (0..count as u32).collect();
    fn root(to: &mut [u32], mut i: u32) -> u32 {
        while to[i as usize] != i {
            to[i as usize] = to[to[i as usize] as usize];
            i = to[i as usize];
        }
        i
    }
    for t in tris {
        for k in [1, 2] {
            let (a, b) = (root(&mut to, t[0]), root(&mut to, t[k]));
            to[a as usize] = b;
        }
    }
    (0..count as u32).map(|i| root(&mut to, i)).collect()
}

/// A closed slab around an area of the surface: a little above it, `depth` below.
fn thicken(positions: &[Vec3], normals: &[Vec3], area: &[[u32; 3]], depth: f32) -> TriMesh {
    // Where the area only touches itself in a point, that point is there twice.
    let mut at_edge: HashMap<(u32, u32), usize> = HashMap::new();
    for (t, tri) in area.iter().enumerate() {
        (0..3).for_each(|k| _ = at_edge.insert((tri[k], tri[(k + 1) % 3]), t));
    }
    let mut ids = vec![[u32::MAX; 3]; area.len()];
    let mut from: Vec<u32> = Vec::new();
    for t in 0..area.len() {
        for k in 0..3 {
            if ids[t][k] != u32::MAX {
                continue;
            }
            let v = area[t][k];
            let new = from.len() as u32;
            from.push(v);
            // Go around the vertex in both directions, as far as the area does.
            let mut open = vec![t];
            while let Some(t) = open.pop() {
                let k = area[t].iter().position(|i| *i == v).unwrap();
                if ids[t][k] == new {
                    continue;
                }
                ids[t][k] = new;
                let (next, last) = (area[t][(k + 1) % 3], area[t][(k + 2) % 3]);
                open.extend(at_edge.get(&(next, v)));
                open.extend(at_edge.get(&(v, last)));
            }
        }
    }
    let n = from.len() as u32;
    let mut out = TriMesh::default();
    let lift = (depth * 0.05).clamp(0.01, 0.1);
    out.positions.extend(from.iter().map(|&v| positions[v as usize] + normals[v as usize] * lift));
    out.positions.extend(from.iter().map(|&v| positions[v as usize] - normals[v as usize] * depth));
    for (t, tri) in area.iter().enumerate() {
        let [a, b, c] = ids[t];
        out.tris.extend([[a, b, c], [a + n, c + n, b + n]]);
        for k in 0..3 {
            if !at_edge.contains_key(&(tri[(k + 1) % 3], tri[k])) {
                let (a, b) = (ids[t][k], ids[t][(k + 1) % 3]);
                out.tris.extend([[a, a + n, b + n], [a, b + n, b]]);
            }
        }
    }
    out.rest = out.positions.clone();
    out.colors = vec![color::rgba(0); out.positions.len()];
    out
}
