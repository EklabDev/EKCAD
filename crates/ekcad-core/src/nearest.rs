//! Nearest-point search over a fixed set of points (a k-d tree in one array).

use crate::mesh::Aabb;
use glam::Vec3;

pub struct Nearest {
    /// Point, original index, split axis. The middle of each range is its root.
    nodes: Vec<(Vec3, u32, u8)>,
}

impl Nearest {
    pub fn new(points: &[Vec3]) -> Self {
        let mut nodes: Vec<_> = points.iter().enumerate().map(|(i, &p)| (p, i as u32, 0)).collect();
        build(&mut nodes);
        Self { nodes }
    }

    pub fn find(&self, p: Vec3) -> Option<usize> {
        let mut best = (f32::INFINITY, None);
        search(&self.nodes, p, &mut best);
        best.1
    }
}

fn build(n: &mut [(Vec3, u32, u8)]) {
    if n.len() < 2 {
        return;
    }
    let axis = Aabb::of(n.iter().map(|k| k.0)).size().max_position();
    let mid = n.len() / 2;
    n.select_nth_unstable_by(mid, |a, b| a.0[axis].total_cmp(&b.0[axis]));
    n[mid].2 = axis as u8;
    let (l, r) = n.split_at_mut(mid);
    if l.len() > 10_000 {
        rayon::join(|| build(l), || build(&mut r[1..]));
    } else {
        build(l);
        build(&mut r[1..]);
    }
}

fn search(n: &[(Vec3, u32, u8)], p: Vec3, best: &mut (f32, Option<usize>)) {
    if n.is_empty() {
        return;
    }
    let mid = n.len() / 2;
    let (q, id, axis) = n[mid];
    let d = q.distance_squared(p);
    if d < best.0 {
        *best = (d, Some(id as usize));
    }
    let side = p[axis as usize] - q[axis as usize];
    let (near, far) = if side < 0.0 { (&n[..mid], &n[mid + 1..]) } else { (&n[mid + 1..], &n[..mid]) };
    search(near, p, best);
    if side * side < best.0 {
        search(far, p, best);
    }
}
