//! Takes a body apart where it does not hang together, such as a file with
//! several copies of a model in one mesh.

use crate::geom::{Geom, Part};
use crate::mesh::{Rgba, TriMesh};
use crate::simplify::paint_faces;
use glam::{DVec3, Vec3};
use rayon::prelude::*;
use std::collections::HashMap;

/// More pieces than this stay together in the last one.
pub const MOST: usize = 200;

/// Every piece as a part of its own, in the order they have in the body. If there are more
/// than `most`, the smallest ones are together in the last part. The second value is how
/// many pieces there really are.
pub fn split(part: &Part, most: usize) -> Result<(Vec<Part>, usize), String> {
    let most = most.max(1);
    if let Geom::Solid(s) = &part.geom {
        let solids = s.lock().unwrap().clone();
        let sizes: Vec<f64> = solids.iter().map(|s| s.volume().abs()).collect();
        let mut groups: Vec<Vec<_>> = vec![];
        let to = places(&sizes, most);
        for (s, to) in solids.into_iter().zip(&to) {
            groups.resize_with(groups.len().max(to + 1), Vec::new);
            groups[*to].push(s);
        }
        let parts = groups.into_iter().map(|g| Part::solid(g, None, &[])).collect::<Result<_, _>>()?;
        return Ok((parts, sizes.len()));
    }
    let (meshes, count) = split_mesh(&part.trimesh()?, most);
    Ok((meshes.into_iter().map(|m| Part::mesh(m, None)).collect::<Result<_, _>>()?, count))
}

/// Which part each piece goes to.
fn places(sizes: &[f64], most: usize) -> Vec<usize> {
    if sizes.len() <= most {
        return (0..sizes.len()).collect();
    }
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by(|a, b| sizes[*b].total_cmp(&sizes[*a]).then(a.cmp(b)));
    let mut large = vec![false; sizes.len()];
    order[..most - 1].iter().for_each(|i| large[*i] = true);
    let mut next = 0;
    large.into_iter().map(|l| if l { next += 1; next - 1 } else { most - 1 }).collect()
}

fn top(up: &mut [u32], mut i: u32) -> u32 {
    while up[i as usize] != i {
        up[i as usize] = up[up[i as usize] as usize];
        i = up[i as usize];
    }
    i
}

/// A surface that hangs together.
struct Shell {
    tris: Vec<u32>,
    min: Vec3,
    max: Vec3,
    volume: f64,
}

fn split_mesh(mesh: &TriMesh, most: usize) -> (Vec<TriMesh>, usize) {
    let (positions, tris, paint) = mesh.weld();
    let shells = shells(&positions, &tris);
    // A surface that faces inward is a hollow, and belongs to the smallest shell around it.
    let mut outer: Vec<usize> = (0..shells.len()).filter(|i| shells[*i].volume >= 0.0).collect();
    outer.sort_by(|a, b| shells[*a].volume.total_cmp(&shells[*b].volume));
    let owner: Vec<usize> = (0..shells.len()).into_par_iter().map(|i| {
        let s = &shells[i];
        if s.volume >= 0.0 {
            return i;
        }
        let p = positions[tris[s.tris[0] as usize][0] as usize];
        let around = |o: &&usize| {
            let o = &shells[**o];
            o.volume >= -s.volume && o.min.cmple(s.min).all() && o.max.cmpge(s.max).all() && is_inside(p, o, &positions, &tris)
        };
        outer.iter().find(around).copied().unwrap_or(i)
    }).collect();
    let real: Vec<usize> = (0..shells.len()).filter(|i| owner[*i] == *i).collect();
    let sizes: Vec<f64> = real.iter().map(|i| shells[*i].volume.abs()).collect();
    let mut to = vec![0; shells.len()];
    real.iter().zip(places(&sizes, most)).for_each(|(i, t)| to[*i] = t);
    let mut lists: Vec<(Vec<[u32; 3]>, Vec<Rgba>)> = vec![Default::default(); real.len().min(most)];
    for (i, s) in shells.iter().enumerate() {
        let list = &mut lists[to[owner[i]]];
        // Nothing is around it, so it is only inside out.
        let turn = s.volume < 0.0 && owner[i] == i;
        for t in &s.tris {
            let [a, b, c] = tris[*t as usize];
            list.0.push(if turn { [a, c, b] } else { [a, b, c] });
            list.1.push(paint[*t as usize]);
        }
    }
    let make = |(list, paint): (Vec<[u32; 3]>, Vec<Rgba>)| {
        // Only its own points, so that many pieces do not each go through all of them.
        let mut ids: HashMap<u32, u32> = HashMap::with_capacity(list.len() / 2 + 3);
        let mut own = vec![];
        let list = list.into_iter().map(|t| t.map(|v| *ids.entry(v).or_insert_with(|| {
            own.push(positions[v as usize]);
            own.len() as u32 - 1
        }))).collect();
        paint_faces(&TriMesh::new(own, list, [0; 4]), &paint)
    };
    (lists.into_par_iter().map(make).collect(), real.len())
}

/// Triangles that share an edge are in the same shell. Where more than two meet, as when two
/// cubes touch along an edge, they are not, as long as each side is closed there by itself.
fn shells(positions: &[Vec3], tris: &[[u32; 3]]) -> Vec<Shell> {
    let mut edges: Vec<(u32, u32, u32)> = tris.iter().enumerate().flat_map(|(t, tri)| (0..3).map(move |k| {
        let (a, b) = (tri[k], tri[(k + 1) % 3]);
        (a.min(b), a.max(b), t as u32)
    })).collect();
    edges.par_sort_unstable();
    let mut up: Vec<u32> = (0..tris.len() as u32).collect();
    let same = |a: &(u32, u32, u32), b: &(u32, u32, u32)| (a.0, a.1) == (b.0, b.1);
    for e in edges.chunk_by(same).filter(|e| e.len() == 2) {
        let (a, b) = (top(&mut up, e[0].2), top(&mut up, e[1].2));
        up[a as usize] = b;
    }
    let mut odd = vec![];
    for e in edges.chunk_by(same).filter(|e| e.len() > 2) {
        let mut roots: Vec<u32> = e.iter().map(|e| top(&mut up, e.2)).collect();
        roots.sort_unstable();
        if roots.chunk_by(|a, b| a == b).any(|r| r.len() % 2 == 1) {
            odd.push(roots);
        }
    }
    for roots in odd {
        for r in &roots[1..] {
            let (a, b) = (top(&mut up, roots[0]), top(&mut up, *r));
            up[a as usize] = b;
        }
    }
    let mut index = vec![usize::MAX; tris.len()];
    let mut out: Vec<Shell> = vec![];
    for t in 0..tris.len() as u32 {
        let root = top(&mut up, t) as usize;
        if index[root] == usize::MAX {
            index[root] = out.len();
            out.push(Shell { tris: vec![], min: Vec3::INFINITY, max: Vec3::NEG_INFINITY, volume: 0.0 });
        }
        let s = &mut out[index[root]];
        s.tris.push(t);
        for v in tris[t as usize] {
            (s.min, s.max) = (s.min.min(positions[v as usize]), s.max.max(positions[v as usize]));
        }
    }
    out.par_iter_mut().for_each(|s| {
        // From nearby, so that small ones far from the middle are exact too.
        let near = s.min.as_dvec3();
        s.volume = s.tris.iter().map(|t| {
            let [a, b, c] = tris[*t as usize].map(|i| positions[i as usize].as_dvec3() - near);
            a.dot(b.cross(c)) / 6.0
        }).sum();
    });
    out
}

/// Whether the shell goes around a point, by how much of the view from there it takes.
fn is_inside(p: Vec3, s: &Shell, positions: &[Vec3], tris: &[[u32; 3]]) -> bool {
    let all: f64 = s.tris.iter().map(|t| {
        let [a, b, c]: [DVec3; 3] = tris[*t as usize].map(|i| (positions[i as usize] - p).as_dvec3());
        let (la, lb, lc) = (a.length(), b.length(), c.length());
        2.0 * a.dot(b.cross(c)).atan2(la * lb * lc + a.dot(b) * lc + b.dot(c) * la + c.dot(a) * lb)
    }).sum();
    all.abs() > std::f64::consts::TAU
}
