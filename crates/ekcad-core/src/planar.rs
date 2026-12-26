//! Splits flat areas that overlap in any way into separate cells. Neighbours
//! share the very same points along their border, so nothing built on the cells
//! can have a gap or an overlap.

use glam::DVec2;
use manifold3d::{CrossSection, FillRule, JoinType, triangulate_polygons};
use std::collections::{HashMap, HashSet};

/// Closed outlines. Outsides run counterclockwise and holes clockwise.
pub type Loops = Vec<Vec<DVec2>>;

// ---- Working on whole areas ----

pub fn section(loops: &Loops) -> CrossSection {
    section_with(loops, FillRule::NonZero)
}
fn section_with(loops: &Loops, rule: FillRule) -> CrossSection {
    let plain: Vec<Vec<[f64; 2]>> = loops.iter().filter(|l| l.len() > 2).map(|l| l.iter().map(|p| p.to_array()).collect()).collect();
    CrossSection::from_polygons_with_fill_rule(&plain, rule)
}
pub fn loops_of(s: &CrossSection) -> Loops {
    s.to_polygons().into_iter().map(|l| l.into_iter().map(DVec2::from_array).collect()).collect()
}

/// Puts outlines from anywhere into order: crossings resolved, directions set.
pub fn tidy(loops: &Loops, even_odd: bool) -> Loops {
    loops_of(&section_with(loops, if even_odd { FillRule::EvenOdd } else { FillRule::NonZero }).simplify(1e-3))
}

/// Grows an area, or shrinks it if `by` is negative. Corners can stay sharp.
pub fn grow(s: &CrossSection, by: f64, sharp: bool) -> CrossSection {
    // Enough sides for a smooth corner of this size.
    let sides = (by.abs().sqrt() * 32.0).clamp(16.0, 128.0) as i32;
    s.offset(by, if sharp { JoinType::Miter } else { JoinType::Round }, 4.0, sides)
}

pub fn area(l: &[DVec2]) -> f64 {
    (0..l.len()).map(|i| l[i].perp_dot(l[(i + 1) % l.len()])).sum::<f64>() / 2.0
}

pub fn inside(p: DVec2, loops: &Loops) -> bool {
    let mut odd = false;
    for l in loops {
        for (i, a) in l.iter().enumerate() {
            let b = l[(i + 1) % l.len()];
            if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
                odd = !odd;
            }
        }
    }
    odd
}

/// The smallest and the largest corner.
pub fn bounds<'a>(points: impl IntoIterator<Item = &'a DVec2>) -> Option<[DVec2; 2]> {
    points.into_iter().map(|p| [*p; 2]).reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])])
}

/// Covers an area with triangles between its own points. The numbers count
/// through all loops in order.
pub fn triangles(loops: &Loops) -> Vec<[u32; 3]> {
    let plain: Vec<Vec<[f64; 2]>> = loops.iter().map(|l| l.iter().map(|p| p.to_array()).collect()).collect();
    let mut out = triangulate_polygons(&plain, 1e-9).unwrap_or_default();
    let all: Vec<DVec2> = loops.iter().flatten().copied().collect();
    // All or none are turned. Points in one row give triangles without an area,
    // and one of them turned alone would not fit its neighbours any more.
    let twice: f64 = out.iter().map(|t| t.map(|i| all[i as usize])).map(|[a, b, c]| (b - a).perp_dot(c - a)).sum();
    if twice < 0.0 {
        out.iter_mut().for_each(|t| t.swap(1, 2));
    }
    out
}

// ---- Splitting ----

/// Points sit on a grid this fine, in steps per millimetre.
const GRID: f64 = 1000.0;
type Spot = [i64; 2];

fn minus(a: Spot, b: Spot) -> Spot {
    [a[0] - b[0], a[1] - b[1]]
}
fn cross(a: Spot, b: Spot) -> i64 {
    a[0] * b[1] - a[1] * b[0]
}
fn dot(a: Spot, b: Spot) -> i64 {
    a[0] * b[0] + a[1] * b[1]
}

/// Part of the plane that carries one label.
#[derive(Clone, Debug)]
pub struct Cell {
    pub label: usize,
    /// The outside first, then the holes, as point numbers.
    pub loops: Vec<Vec<u32>>,
    pub area: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub points: Vec<DVec2>,
    pub cells: Vec<Cell>,
    /// Which cell is on the left when walking from one point to the next.
    pub left: HashMap<(u32, u32), usize>,
}

/// A border with what is on its left and right.
type Border = (u32, u32, Option<usize>, Option<usize>);

/// Cuts the plane along all outlines. Every cell gets the number of the last
/// area that covers it. Slivers join the neighbour they touch most.
pub fn split(areas: &[Loops]) -> Plan {
    let mut spots: Vec<Spot> = Vec::new();
    let mut ids: HashMap<Spot, u32> = HashMap::new();
    let mut spot = |s: Spot, spots: &mut Vec<Spot>| {
        *ids.entry(s).or_insert_with(|| {
            spots.push(s);
            spots.len() as u32 - 1
        })
    };
    // For every edge from a lower to a higher number: which areas start on its left.
    let mut edges: HashMap<(u32, u32), Vec<(u32, i32)>> = HashMap::new();
    for (n, loops) in areas.iter().enumerate() {
        for l in loops {
            let l: Vec<u32> = l.iter().map(|p| spot([(p.x * GRID).round() as i64, (p.y * GRID).round() as i64], &mut spots)).collect();
            for (i, &a) in l.iter().enumerate() {
                put(&mut edges, a, l[(i + 1) % l.len()], &[(n as u32, 1)]);
            }
        }
    }
    // Rounding a crossing to the grid can make a new one, so look again.
    for _ in 0..40 {
        edges.retain(|_, w| !w.is_empty());
        let mut list: Vec<(u32, u32)> = edges.keys().copied().collect();
        list.sort_unstable();
        let cuts = cuts(&list, &spots);
        if cuts.is_empty() {
            break;
        }
        for (e, mut at) in cuts {
            let (a, b) = list[e];
            let winding = edges.remove(&(a, b)).unwrap_or_default();
            let (from, along) = (spots[a as usize], minus(spots[b as usize], spots[a as usize]));
            at.sort_unstable();
            at.dedup();
            let mut way: Vec<(i64, u32)> = at.into_iter().map(|s| (dot(minus(s, from), along), spot(s, &mut spots))).collect();
            way.sort_unstable();
            let mut last = a;
            for p in way.into_iter().map(|w| w.1).chain([b]) {
                put(&mut edges, last, p, &winding);
                last = p;
            }
        }
    }
    edges.retain(|_, w| !w.is_empty());
    let mut list: Vec<((u32, u32), Vec<(u32, i32)>)> = edges.into_iter().collect();
    list.sort_unstable_by_key(|e| e.0);

    // Walk outward from the open plane, and count what covers each face.
    let pairs: Vec<(u32, u32)> = list.iter().map(|e| e.0).collect();
    let faces = faces(&pairs, &spots);
    let mut at_face: Vec<Vec<usize>> = vec![vec![]; faces.loops.len() + 1];
    for (h, f) in faces.left.iter().enumerate() {
        at_face[*f].push(h);
    }
    let mut cover: Vec<Option<Vec<(u32, i32)>>> = vec![None; faces.loops.len() + 1];
    let open = faces.loops.len();
    cover[open] = Some(vec![]);
    let mut queue = vec![open];
    while let Some(f) = queue.pop() {
        let own = cover[f].clone().unwrap_or_default();
        for &h in &at_face[f] {
            let other = faces.left[h ^ 1];
            if cover[other].is_none() {
                // Going across the edge to its other side.
                let sign = if h % 2 == 0 { -1 } else { 1 };
                let mut next = own.clone();
                list[h / 2].1.iter().for_each(|&(n, w)| add(&mut next, n, w * sign));
                cover[other] = Some(next);
                queue.push(other);
            }
        }
    }
    let mut label: Vec<Option<usize>> =
        cover.into_iter().map(|c| c.unwrap_or_default().iter().map(|c| c.0 as usize).max()).collect();

    // Slivers come from outlines that almost meet. No printer could make them.
    let long = |h: usize| {
        let (a, b) = pairs[h / 2];
        let d = minus(spots[a as usize], spots[b as usize]);
        (dot(d, d) as f64).sqrt()
    };
    let mut order: Vec<usize> = (0..open).collect();
    order.sort_by(|a, b| faces.area[*a].total_cmp(&faces.area[*b]));
    for f in order {
        let around: f64 = at_face[f].iter().map(|h| long(*h)).sum();
        if faces.area[f] >= 0.01 * GRID * GRID && 2.0 * faces.area[f] / around >= 0.02 * GRID {
            continue;
        }
        let mut shared: HashMap<Option<usize>, f64> = HashMap::new();
        at_face[f].iter().for_each(|h| *shared.entry(label[faces.left[h ^ 1]]).or_default() += long(*h));
        if let Some(best) = shared.into_iter().max_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0))) {
            label[f] = best.0;
        }
    }
    let borders: Vec<Border> = pairs
        .iter()
        .enumerate()
        .map(|(e, &(a, b))| (a, b, label[faces.left[e * 2]], label[faces.left[e * 2 + 1]]))
        .collect();
    build(&borders, &spots)
}

impl Plan {
    /// Joins neighbours that get the same new label, and drops cells without one.
    pub fn relabel(&self, label: impl Fn(usize) -> Option<usize>) -> Self {
        let mut borders: Vec<Border> = Vec::new();
        for (&(a, b), &c) in &self.left {
            let other = self.left.get(&(b, a));
            if other.is_none() || a < b {
                borders.push((a, b, label(c), other.and_then(|o| label(*o))));
            }
        }
        borders.sort_unstable();
        let spots: Vec<Spot> = self.points.iter().map(|p| [(p.x * GRID).round() as i64, (p.y * GRID).round() as i64]).collect();
        build(&borders, &spots)
    }

    pub fn loops(&self, cell: usize) -> Loops {
        self.cells[cell].loops.iter().map(|l| l.iter().map(|p| self.points[*p as usize]).collect()).collect()
    }

    pub fn find(&self, p: DVec2) -> Option<usize> {
        (0..self.cells.len()).find(|&c| inside(p, &self.loops(c)))
    }
}

fn build(borders: &[Border], spots: &[Spot]) -> Plan {
    let borders: Vec<&Border> = borders.iter().filter(|b| b.2 != b.3).collect();
    let pairs: Vec<(u32, u32)> = borders.iter().map(|b| (b.0, b.1)).collect();
    let faces = faces(&pairs, spots);
    let mut plan = Plan { points: spots.iter().map(|s| DVec2::new(s[0] as f64, s[1] as f64) / GRID).collect(), ..Default::default() };
    let mut number = vec![None; faces.loops.len()];
    let mut labels = vec![None; faces.loops.len()];
    for (h, &f) in faces.left.iter().enumerate().filter(|(_, f)| **f < faces.loops.len()) {
        labels[f] = if h % 2 == 0 { borders[h / 2].2 } else { borders[h / 2].3 };
    }
    for (f, loops) in faces.loops.iter().enumerate() {
        let Some(label) = labels[f] else { continue };
        number[f] = Some(plan.cells.len());
        plan.cells.push(Cell { label, loops: loops.clone(), area: faces.area[f] / GRID / GRID });
    }
    for (h, &f) in faces.left.iter().enumerate() {
        if let Some(Some(c)) = number.get(f) {
            let (a, b) = pairs[h / 2];
            plan.left.insert(if h % 2 == 0 { (a, b) } else { (b, a) }, *c);
        }
    }
    plan
}

fn add(list: &mut Vec<(u32, i32)>, n: u32, w: i32) {
    match list.iter().position(|e| e.0 == n) {
        Some(i) => {
            list[i].1 += w;
            if list[i].1 == 0 {
                list.swap_remove(i);
            }
        }
        None => list.push((n, w)),
    }
}

fn put(edges: &mut HashMap<(u32, u32), Vec<(u32, i32)>>, a: u32, b: u32, winding: &[(u32, i32)]) {
    if a != b {
        let (key, sign) = if a < b { ((a, b), 1) } else { ((b, a), -1) };
        let list = edges.entry(key).or_default();
        winding.iter().for_each(|&(n, w)| add(list, n, w * sign));
    }
}

/// Where each edge has to be cut, because it crosses or touches something.
fn cuts(edges: &[(u32, u32)], spots: &[Spot]) -> HashMap<usize, Vec<Spot>> {
    let ends = |e: usize| (spots[edges[e].0 as usize], spots[edges[e].1 as usize]);
    let mut out: HashMap<usize, Vec<Spot>> = HashMap::new();
    let used: HashSet<u32> = edges.iter().flat_map(|e| [e.0, e.1]).collect();
    let Some((lo, hi)) = used.iter().map(|p| (spots[*p as usize], spots[*p as usize])).reduce(|a, b| {
        ([0, 1].map(|k| a.0[k].min(b.0[k])), [0, 1].map(|k| a.1[k].max(b.1[k])))
    }) else {
        return out;
    };
    // Only things in the same square of a coarse grid can meet.
    let across = (edges.len() as f64).sqrt().ceil().clamp(1.0, 512.0) as i64;
    let size = ((hi[0] - lo[0]).max(hi[1] - lo[1]) / across + 1).max(4);
    let square = |v: i64, k: usize| (v - lo[k]).div_euclid(size);
    let mut squares: HashMap<(i64, i64), (Vec<usize>, Vec<u32>)> = HashMap::new();
    for e in 0..edges.len() {
        let (a, b) = ends(e);
        let (l, r) = if a[0] <= b[0] { (a, b) } else { (b, a) };
        for i in square(l[0] - 1, 0)..=square(r[0] + 1, 0) {
            // The part of the edge in this column, with a little to spare.
            let y = |x: i64| {
                let t = (x.clamp(l[0], r[0]) - l[0]) as f64 / ((r[0] - l[0]) as f64).max(1.0);
                l[1] as f64 + (r[1] - l[1]) as f64 * t
            };
            let (from, to) = if l[0] == r[0] { (l[1] as f64, r[1] as f64) } else { (y(lo[0] + i * size - 1), y(lo[0] + (i + 1) * size + 1)) };
            for j in square(from.min(to).floor() as i64 - 2, 1)..=square(from.max(to).ceil() as i64 + 2, 1) {
                squares.entry((i, j)).or_default().0.push(e);
            }
        }
    }
    for p in used {
        let s = spots[p as usize];
        if let Some(q) = squares.get_mut(&(square(s[0], 0), square(s[1], 1))) {
            q.1.push(p);
        }
    }
    for (list, points) in squares.values() {
        for (n, &e) in list.iter().enumerate() {
            let (a, b) = ends(e);
            let d = minus(b, a);
            let length = dot(d, d);
            for &p in points {
                let s = spots[p as usize];
                let t = dot(minus(s, a), d);
                if p == edges[e].0 || p == edges[e].1 || t <= 0 || t >= length {
                    continue;
                }
                let off = cross(d, minus(s, a)) as f64;
                if off * off <= 0.51 * length as f64 {
                    out.entry(e).or_default().push(s);
                }
            }
            for &f in &list[n + 1..] {
                let (p, q) = ends(f);
                if a[0].max(b[0]) < p[0].min(q[0]) || p[0].max(q[0]) < a[0].min(b[0]) || a[1].max(b[1]) < p[1].min(q[1]) || p[1].max(q[1]) < a[1].min(b[1]) {
                    continue;
                }
                let g = minus(q, p);
                let side = |v: i64| v.signum();
                let (u, v) = (cross(d, minus(p, a)), cross(d, minus(q, a)));
                let (w, x) = (cross(g, minus(a, p)), cross(g, minus(b, p)));
                if side(u) * side(v) >= 0 || side(w) * side(x) >= 0 {
                    continue;
                }
                let t = w as f64 / (w - x) as f64;
                let s = [0, 1].map(|k| a[k] + (d[k] as f64 * t).round() as i64);
                if s != a && s != b {
                    out.entry(e).or_default().push(s);
                }
                if s != p && s != q {
                    out.entry(f).or_default().push(s);
                }
            }
        }
    }
    out
}

/// The faces between edges that only meet at their ends. Side `2 e` of an edge
/// runs forward and side `2 e + 1` back, each with its face on the left. The
/// open plane around everything has the number after the last face.
struct Faces {
    loops: Vec<Vec<Vec<u32>>>,
    area: Vec<f64>,
    left: Vec<usize>,
}

fn faces(edges: &[(u32, u32)], spots: &[Spot]) -> Faces {
    let from = |h: usize| if h % 2 == 0 { edges[h / 2].0 } else { edges[h / 2].1 };
    let mut out: HashMap<u32, Vec<usize>> = HashMap::new();
    (0..edges.len() * 2).for_each(|h| out.entry(from(h)).or_default().push(h));
    let mut next = vec![0usize; edges.len() * 2];
    for (&v, list) in &mut out {
        let way = |h: usize| minus(spots[from(h ^ 1) as usize], spots[v as usize]);
        let lower = |d: Spot| d[1] < 0 || d[1] == 0 && d[0] < 0;
        list.sort_by(|&g, &h| {
            let (a, b) = (way(g), way(h));
            lower(a).cmp(&lower(b)).then_with(|| 0.cmp(&cross(a, b)))
        });
        for i in 0..list.len() {
            next[list[i] ^ 1] = list[(i + list.len() - 1) % list.len()];
        }
    }
    // Follow the edges around each face.
    let mut walk = vec![usize::MAX; next.len()];
    let mut walks: Vec<(Vec<u32>, i64)> = Vec::new();
    for h in 0..next.len() {
        if walk[h] != usize::MAX {
            continue;
        }
        let (mut points, mut twice, mut at) = (vec![], 0i64, h);
        while walk[at] == usize::MAX {
            walk[at] = walks.len();
            points.push(from(at));
            twice += cross(spots[from(at) as usize], spots[from(at ^ 1) as usize]);
            at = next[at];
        }
        walks.push((points, twice));
    }
    let mut face = vec![usize::MAX; walks.len()];
    let mut all = Faces { loops: vec![], area: vec![], left: vec![] };
    let mut boxes: Vec<(Spot, Spot)> = Vec::new();
    for (n, (points, twice)) in walks.iter().enumerate().filter(|w| w.1.1 > 0) {
        face[n] = all.loops.len();
        all.loops.push(vec![points.clone()]);
        all.area.push(*twice as f64 / 2.0);
        let s = points.iter().map(|p| spots[*p as usize]);
        boxes.push(s.fold(([i64::MAX; 2], [i64::MIN; 2]), |b, s| ([0, 1].map(|k| b.0[k].min(s[k])), [0, 1].map(|k| b.1[k].max(s[k])))));
    }
    // The outer side of anything loose belongs to the smallest face around it.
    let open = all.loops.len();
    let mut holes = Vec::new();
    for (n, (points, _)) in walks.iter().enumerate().filter(|w| w.1.1 <= 0) {
        let own: HashSet<u32> = points.iter().copied().collect();
        let p = points.iter().map(|p| spots[*p as usize]).min().unwrap_or_default();
        let around = (0..open)
            .filter(|&f| boxes[f].0[0] < p[0] && boxes[f].1[0] > p[0] && boxes[f].0[1] <= p[1] && boxes[f].1[1] >= p[1])
            .filter(|&f| all.area[f] > -(walks[n].1 as f64) / 2.0)
            .filter(|&f| holds(&all.loops[f][0], p, spots) && !all.loops[f][0].iter().any(|q| own.contains(q)))
            .min_by(|a, b| all.area[*a].total_cmp(&all.area[*b]));
        face[n] = around.unwrap_or(open);
        holes.push((face[n], n));
    }
    for (f, n) in holes.into_iter().filter(|h| h.0 < open) {
        all.area[f] += walks[n].1 as f64 / 2.0;
        all.loops[f].push(walks[n].0.clone());
    }
    all.left = walk.into_iter().map(|w| face[w]).collect();
    all
}

fn holds(l: &[u32], p: Spot, spots: &[Spot]) -> bool {
    let mut odd = false;
    for (i, a) in l.iter().enumerate() {
        let (a, b) = (spots[*a as usize], spots[l[(i + 1) % l.len()] as usize]);
        if (a[1] > p[1]) != (b[1] > p[1]) {
            // Exact: which side of the edge the point is on.
            let c = cross(minus(b, a), minus(p, a));
            if (c > 0) == (b[1] > a[1]) {
                odd = !odd;
            }
        }
    }
    odd
}
