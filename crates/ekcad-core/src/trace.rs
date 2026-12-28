//! Turns a picture into flat areas of a few colours that fit together exactly.

use crate::import::{Import, Item};
use crate::planar::area;
use glam::DVec2;
use std::collections::HashMap;
use std::path::Path;

/// Pictures are reduced to this many dots along the longer side.
const DOTS: u32 = 480;
/// How large a traced picture starts out, in millimetres.
const SIZE: f64 = 80.0;
/// Stands for see-through and left out dots.
const NONE: u8 = 255;

/// Reads a PNG or JPG that is already in memory, no larger than `most` dots.
/// Gives the width, the height, and red, green, blue and opacity of every dot.
pub fn dots(bytes: &[u8], most: u32) -> Result<(usize, usize, Vec<[u8; 4]>), String> {
    let bad = |e: &dyn std::fmt::Display| format!("The picture could not be read: {e}");
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| bad(&e))?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(1 << 30);
    reader.limits(limits);
    let picture = reader.decode().map_err(|e| bad(&e))?;
    let small = if picture.width().max(picture.height()) > most { picture.resize(most, most, image::imageops::FilterType::Triangle) } else { picture };
    let dots = small.to_rgba8();
    Ok((dots.width() as usize, dots.height() as usize, dots.pixels().map(|p| p.0).collect()))
}

/// The same picture as a PNG with at most this many dots along its longer side.
pub fn small_png(bytes: &[u8], most: u32) -> Result<Vec<u8>, String> {
    let (w, h, dots) = dots(bytes, most)?;
    let bad = |e: &dyn std::fmt::Display| format!("The picture could not be written: {e}");
    let image = image::RgbaImage::from_raw(w as u32, h as u32, dots.concat()).ok_or("The picture could not be written.")?;
    let mut out = std::io::Cursor::new(vec![]);
    image.write_to(&mut out, image::ImageFormat::Png).map_err(|e| bad(&e))?;
    Ok(out.into_inner())
}

/// Reads a PNG or JPG and finds its areas. `backdrop` drops the colour around the edge.
pub fn picture(path: &Path, colors: usize, backdrop: bool) -> Result<Import, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let bad = |e: &dyn std::fmt::Display| format!("{name} could not be read: {e}");
    picture_in(&std::fs::read(path).map_err(|e| bad(&e))?, &name, colors, backdrop)
}

/// The same for a picture that is already in memory.
pub fn picture_in(bytes: &[u8], name: &str, colors: usize, backdrop: bool) -> Result<Import, String> {
    let bad = |e: &dyn std::fmt::Display| format!("{name} could not be read: {e}");
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| bad(&e))?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(1 << 30);
    reader.limits(limits);
    let picture = reader.decode().map_err(|e| bad(&e))?;
    let small = if picture.width().max(picture.height()) > DOTS { picture.resize(DOTS, DOTS, image::imageops::FilterType::Triangle) } else { picture };
    let dots = small.to_rgba8();
    let (w, h) = (dots.width() as usize, dots.height() as usize);
    let rgb: Vec<[f32; 3]> = dots.pixels().map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]).collect();
    let clear: Vec<bool> = dots.pixels().map(|p| p[3] < 128).collect();
    let (mut map, palette) = reduce(&rgb, &clear, colors.clamp(1, 8));
    clean(&mut map, w, h);
    if backdrop {
        let mut edge = [0usize; 256];
        (0..w).flat_map(|x| [x, (h - 1) * w + x]).chain((0..h).flat_map(|y| [y * w, y * w + w - 1])).for_each(|i| edge[map[i] as usize] += 1);
        let most = (0..256).max_by_key(|&i| edge[i]).unwrap_or(0) as u8;
        // Only what is connected to the edge, not the same colour further in.
        let mut queue: Vec<usize> =
            (0..w * h).filter(|i| map[*i] == most && (i % w == 0 || i % w == w - 1 || i / w == 0 || i / w == h - 1)).collect();
        queue.iter().for_each(|i| map[*i] = NONE);
        while let Some(i) = queue.pop() {
            for j in beside(i, w, h) {
                if map[j] == most && most != NONE {
                    map[j] = NONE;
                    queue.push(j);
                }
            }
        }
    }
    let scale = SIZE / w.max(h) as f64;
    let mut items = Vec::new();
    for (color, mut loops) in outlines(&map, w, h) {
        loops.iter_mut().flatten().for_each(|p| *p = DVec2::new(p.x - w as f64 / 2.0, h as f64 / 2.0 - p.y) * scale);
        // Turned over, so outsides would run the wrong way round.
        loops.iter_mut().for_each(|l| l.reverse());
        if loops.iter().map(|l| area(l)).sum::<f64>() > 0.0 {
            items.push(Item { color: palette[color as usize], loops });
        }
    }
    if items.is_empty() {
        return Err(format!("{name} has no areas to trace. Try keeping the background, or more colors."));
    }
    Ok(Import { items, ..Default::default() })
}

fn beside(i: usize, w: usize, h: usize) -> impl Iterator<Item = usize> {
    let (x, y) = (i % w, i / w);
    [(x > 0).then(|| i - 1), (x + 1 < w).then_some(i + 1), (y > 0).then(|| i.wrapping_sub(w)), (y + 1 < h).then_some(i + w)].into_iter().flatten()
}

/// Gives every dot one of a few colours that suit the picture.
fn reduce(rgb: &[[f32; 3]], clear: &[bool], colors: usize) -> (Vec<u8>, Vec<[u8; 3]>) {
    let far = |a: &[f32; 3], b: &[f32; 3]| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>();
    let seen: Vec<&[f32; 3]> = rgb.iter().zip(clear).filter(|d| !d.1).map(|d| d.0).step_by((rgb.len() / 20_000).max(1)).collect();
    if seen.is_empty() {
        return (vec![NONE; rgb.len()], vec![]);
    }
    // Start with the most common colour, then the ones least like those so far.
    let mut count: HashMap<[u8; 3], (usize, [f32; 3])> = HashMap::new();
    for c in &seen {
        let e = count.entry(c.map(|v| v as u8 / 24)).or_default();
        e.0 += 1;
        (0..3).for_each(|k| e.1[k] += c[k]);
    }
    let mut bins: Vec<(usize, [f32; 3])> = count.into_values().map(|(n, s)| (n, s.map(|v| v / n as f32))).collect();
    bins.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.partial_cmp(&b.1).unwrap()));
    let mut centers = vec![bins[0].1];
    while centers.len() < colors.min(bins.len()) {
        // Blends at soft edges are rare; weigh by how common a colour is.
        let score = |b: &(usize, [f32; 3])| centers.iter().map(|c| far(c, &b.1)).fold(f32::MAX, f32::min) * (b.0 as f32).sqrt();
        let next = bins.iter().max_by(|a, b| score(a).total_cmp(&score(b))).unwrap();
        if score(next) < 1.0 {
            break;
        }
        centers.push(next.1);
    }
    let nearest = |c: &[f32; 3], centers: &[[f32; 3]]| (0..centers.len()).min_by(|&a, &b| far(c, &centers[a]).total_cmp(&far(c, &centers[b]))).unwrap();
    for _ in 0..12 {
        let mut sums = vec![([0f32; 3], 0f32); centers.len()];
        for c in &seen {
            let s = &mut sums[nearest(c, &centers)];
            (0..3).for_each(|k| s.0[k] += c[k]);
            s.1 += 1.0;
        }
        centers.iter_mut().zip(sums).filter(|s| s.1.1 > 0.0).for_each(|(c, s)| *c = s.0.map(|v| v / s.1));
    }
    let map = rgb.iter().zip(clear).map(|(c, clear)| if *clear { NONE } else { nearest(c, &centers) as u8 }).collect();
    (map, centers.into_iter().map(|c| c.map(|v| v.round() as u8)).collect())
}

/// Smooths ragged borders and gives specks the colour around them.
fn clean(map: &mut [u8], w: usize, h: usize) {
    for _ in 0..2 {
        let old = map.to_vec();
        for i in 0..map.len() {
            let (x, y) = (i % w, i / w);
            if x == 0 || y == 0 || x + 1 == w || y + 1 == h {
                continue;
            }
            let mut n = [0u8; 256];
            (0..3).flat_map(|a| (0..3).map(move |b| (y + a - 1) * w + x + b - 1)).for_each(|j| n[old[j] as usize] += 1);
            if let Some(most) = (0..256).find(|&c| n[c] >= 6) {
                map[i] = most as u8;
            }
        }
    }
    let least = (map.len() / 12_000).max(6);
    let mut seen = vec![false; map.len()];
    for i in 0..map.len() {
        if seen[i] {
            continue;
        }
        let (mut patch, mut around) = (vec![i], [0usize; 256]);
        seen[i] = true;
        let mut k = 0;
        while k < patch.len() {
            for j in beside(patch[k], w, h) {
                if map[j] != map[i] {
                    around[map[j] as usize] += 1;
                } else if !seen[j] {
                    seen[j] = true;
                    patch.push(j);
                }
            }
            k += 1;
        }
        if patch.len() < least
            && let Some(most) = (0..256).filter(|c| around[*c] > 0).max_by_key(|&c| around[c])
        {
            patch.into_iter().for_each(|j| map[j] = most as u8);
        }
    }
}

/// The outlines of each connected patch. Borders are smoothed once and then used
/// from both sides, so neighbours still fit.
fn outlines(map: &[u8], w: usize, h: usize) -> Vec<(u8, Vec<Vec<DVec2>>)> {
    let dot = |x: i32, y: i32| if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 { NONE } else { map[y as usize * w + x as usize] };
    type P = (i32, i32);
    // The sides of dots where the colour changes, between corners.
    let differs = |a: P, b: P| -> bool {
        if a.1 == b.1 {
            let x = a.0.min(b.0);
            dot(x, a.1 - 1) != dot(x, a.1)
        } else {
            let y = a.1.min(b.1);
            dot(a.0 - 1, y) != dot(a.0, y)
        }
    };
    let ways = |p: P| -> Vec<P> { [(1, 0), (0, 1), (-1, 0), (0, -1)].map(|d| (p.0 + d.0, p.1 + d.1)).into_iter().filter(|q| q.0 >= 0 && q.1 >= 0 && q.0 <= w as i32 && q.1 <= h as i32 && differs(p, *q)).collect() };
    let corner = |p: P| p == (0, 0) || p == (w as i32, 0) || p == (0, h as i32) || p == (w as i32, h as i32);
    let mut smooth: HashMap<(P, P), usize> = HashMap::new();
    let mut lines: Vec<Vec<DVec2>> = Vec::new();
    let mut follow = |from: P, to: P, smooth: &mut HashMap<(P, P), usize>| {
        if smooth.contains_key(&(from, to)) || smooth.contains_key(&(to, from)) {
            return;
        }
        let mut run = vec![from, to];
        while run[run.len() - 1] != from {
            let at = run[run.len() - 1];
            let next = ways(at);
            if next.len() != 2 || corner(at) {
                break;
            }
            let last = run[run.len() - 2];
            run.push(if next[0] == last { next[1] } else { next[0] });
        }
        run.windows(2).for_each(|s| _ = smooth.insert((s[0], s[1]), lines.len()));
        lines.push(soften(&run));
    };
    let all: Vec<P> = (0..=h as i32).flat_map(|y| (0..=w as i32).map(move |x| (x, y))).collect();
    for p in all.iter().filter(|p| ways(**p).len() > 2 || corner(**p)) {
        ways(*p).into_iter().for_each(|q| follow(*p, q, &mut smooth));
    }
    for p in &all {
        ways(*p).into_iter().for_each(|q| follow(*p, q, &mut smooth));
    }

    // Walk around each patch, with the patch on the right as seen on the page.
    let mut used: HashMap<(P, P), bool> = HashMap::new();
    let mut found: Vec<(u8, Vec<Vec<DVec2>>)> = Vec::new();
    let mut patch = vec![usize::MAX; map.len()];
    for i in 0..map.len() {
        if patch[i] != usize::MAX || map[i] == NONE {
            continue;
        }
        let mut list = vec![i];
        patch[i] = found.len();
        let mut k = 0;
        while k < list.len() {
            for j in beside(list[k], w, h) {
                if map[j] == map[i] && patch[j] == usize::MAX {
                    patch[j] = found.len();
                    list.push(j);
                }
            }
            k += 1;
        }
        let own = |x: i32, y: i32| x >= 0 && y >= 0 && x < w as i32 && y < h as i32 && patch[y as usize * w + x as usize] == found.len();
        // The dot on the right of a step.
        let right = |a: P, b: P| match (b.0 - a.0, b.1 - a.1) {
            (1, 0) => own(a.0, a.1),
            (-1, 0) => own(b.0, b.1 - 1),
            (0, 1) => own(a.0 - 1, a.1),
            _ => own(b.0, b.1),
        };
        let mut loops = Vec::new();
        for d in &list {
            let (x, y) = ((d % w) as i32, (d / w) as i32);
            for (a, b) in [((x, y), (x + 1, y)), ((x + 1, y), (x + 1, y + 1)), ((x + 1, y + 1), (x, y + 1)), ((x, y + 1), (x, y))] {
                if !differs(a, b) || used.contains_key(&(a, b)) {
                    continue;
                }
                let mut walk = vec![a];
                let (mut p, mut q) = (a, b);
                while used.insert((p, q), true).is_none() {
                    walk.push(q);
                    let d = (q.0 - p.0, q.1 - p.1);
                    // The sharpest right turn keeps patches that only touch at a corner apart.
                    let turns = [(-d.1, d.0), d, (d.1, -d.0)].map(|t| (q.0 + t.0, q.1 + t.1));
                    let Some(next) = turns.into_iter().find(|n| ways(q).contains(n) && right(q, *n)) else { break };
                    (p, q) = (q, next);
                }
                loops.push(join(&walk, &smooth, &lines));
            }
        }
        found.push((map[i], loops));
    }
    found
}

/// Replaces the steps of a walk with the smoothed lines they belong to.
fn join(walk: &[(i32, i32)], smooth: &HashMap<((i32, i32), (i32, i32)), usize>, lines: &[Vec<DVec2>]) -> Vec<DVec2> {
    let steps: Vec<(usize, bool)> = walk
        .windows(2)
        .map(|s| match smooth.get(&(s[0], s[1])) {
            Some(l) => (*l, true),
            None => (smooth[&(s[1], s[0])], false),
        })
        .collect();
    let mut runs: Vec<(usize, bool)> = steps;
    runs.dedup();
    if runs.len() > 1 && runs[0] == runs[runs.len() - 1] {
        runs.pop();
    }
    let mut out: Vec<DVec2> = Vec::new();
    for (l, forward) in runs {
        let line = &lines[l];
        let points: Vec<DVec2> = if forward { line.clone() } else { line.iter().rev().copied().collect() };
        out.extend(&points[..points.len() - 1]);
    }
    out
}

/// Takes the stairs out of a line along dots. The ends stay where they are.
fn soften(run: &[(i32, i32)]) -> Vec<DVec2> {
    let p: Vec<DVec2> = run.iter().map(|p| DVec2::new(p.0 as f64, p.1 as f64)).collect();
    let n = p.len();
    if n < 4 {
        return p;
    }
    let closed = run[0] == run[n - 1];
    let mut q: Vec<DVec2> = p.windows(2).map(|w| (w[0] + w[1]) / 2.0).collect();
    if closed {
        q.push(q[0]);
    } else {
        q.insert(0, p[0]);
        q.push(p[n - 1]);
    }
    for _ in 0..2 {
        let old = q.clone();
        let m = q.len();
        for i in 1..m - 1 {
            q[i] = old[i] / 2.0 + (old[i - 1] + old[i + 1]) / 4.0;
        }
        if closed {
            q[0] = old[0] / 2.0 + (old[1] + old[m - 2]) / 4.0;
            q[m - 1] = q[0];
        }
    }
    let m = q.len();
    if closed {
        // Two halves, so that there is something to measure from.
        let far = (0..m).max_by(|&a, &b| q[a].distance(q[0]).total_cmp(&q[b].distance(q[0]))).unwrap();
        let mut out = thin(&q[..=far]);
        out.pop();
        out.extend(thin(&q[far..]));
        return if out.len() > 3 { out } else { q };
    }
    thin(&q)
}

/// Drops points that the line hardly needs.
fn thin(q: &[DVec2]) -> Vec<DVec2> {
    let n = q.len();
    if n < 3 {
        return q.to_vec();
    }
    let (a, b) = (q[0], q[n - 1]);
    let d = (b - a).normalize_or_zero();
    let off = |p: DVec2| if d == DVec2::ZERO { p.distance(a) } else { (p - a).perp_dot(d).abs() };
    let k = (1..n - 1).max_by(|&i, &j| off(q[i]).total_cmp(&off(q[j]))).unwrap();
    if off(q[k]) < 0.25 {
        return vec![a, b];
    }
    let mut out = thin(&q[..=k]);
    out.pop();
    out.extend(thin(&q[k..]));
    out
}
