//! Heights of the ground from map tiles: which tiles an area needs, and the
//! even grid of heights that comes out of them. In a tile, each pixel holds a
//! height as a color.

use crate::land::{Area, Heights};
use image::RgbImage;
pub use image::RgbImage as Picture;
use rayon::prelude::*;
use std::collections::HashMap;
use std::f64::consts::PI;

/// A tile: how close, then how many from the west and from the north.
pub type Tile = (u32, u32, u32);

/// The most tiles for one area.
const MOST: u32 = 16;
/// Heights along the longest side.
const GRID: usize = 280;

/// Where a place is on the square map of the web, from 0 to 1 each way.
pub fn on_map(lat: f64, lon: f64) -> [f64; 2] {
    let y = lat.to_radians().tan().asinh();
    [(lon / 360.0 + 0.5).clamp(0.0, 1.0 - 1e-12), (0.5 - y / PI / 2.0).clamp(0.0, 1.0 - 1e-12)]
}

/// The tiles for an area, as close as a model needs it but no closer than `deepest`.
pub fn tiles(area: &Area, pixels: u32, deepest: u32) -> Vec<Tile> {
    let across = (area.east - area.west) / 360.0;
    let want = GRID as f64 / across / pixels as f64;
    let mut z = (want.log2().ceil().max(0.0) as u32).min(deepest);
    loop {
        let n = (1u32 << z) as f64;
        let (a, b) = (on_map(area.north, area.west), on_map(area.south, area.east));
        let [x0, y0, x1, y1] = [a[0], a[1], b[0], b[1]].map(|v| (v * n) as u32);
        if z == 0 || (x1 - x0 + 1) * (y1 - y0 + 1) <= MOST {
            return (y0..=y1).flat_map(|y| (x0..=x1).map(move |x| (z, x, y))).collect();
        }
        z -= 1;
    }
}

fn metres(p: [u8; 3]) -> f32 {
    p[0] as f32 * 256.0 + p[1] as f32 + p[2] as f32 / 256.0 - 32768.0
}

/// Reads a tile, which has to be a PNG.
pub fn picture(bytes: &[u8]) -> Result<Picture, String> {
    let read = image::load_from_memory_with_format(bytes, image::ImageFormat::Png);
    read.map(|p| p.to_rgb8()).map_err(|_| "The server for heights sent something else.".into())
}

/// Brings tiles, all equally close, into one grid over the area. An error if too much is missing.
pub fn heights(area: &Area, got: &HashMap<Tile, RgbImage>) -> Result<Heights, String> {
    let Some((&(z, ..), first)) = got.iter().next() else { return Err("There are no heights for this area.".into()) };
    let side = first.width();
    if side == 0 || got.iter().any(|(t, i)| t.0 != z || i.dimensions() != (side, side)) {
        return Err("The server for heights sent something else.".into());
    }
    let n = (1u64 << z) as f64 * side as f64;
    let pixel = |x: i64, y: i64| -> Option<f32> {
        let s = side as i64;
        let tile = got.get(&(z, u32::try_from(x.div_euclid(s)).ok()?, u32::try_from(y.div_euclid(s)).ok()?))?;
        Some(metres(tile.get_pixel(x.rem_euclid(s) as u32, y.rem_euclid(s) as u32).0)).filter(|m| (-11_000.0..9_000.0).contains(m))
    };
    let size = area.size();
    let step = size.max_element() / (GRID - 1) as f64;
    let (across, up) = ((size.x / step).round() as usize + 1, (size.y / step).round() as usize + 1);
    let (across, up) = (across.max(2), up.max(2));
    let rows: Vec<Vec<Option<f32>>> = (0..up).into_par_iter().map(|j| {
        (0..across).map(|i| {
            let [u, v] = [i as f64 / (across - 1) as f64, j as f64 / (up - 1) as f64];
            let p = on_map(area.south + (area.north - area.south) * v, area.west + (area.east - area.west) * u);
            // Heights are those in the middle of each pixel.
            let (x, y) = (p[0] * n - 0.5, p[1] * n - 0.5);
            let (fx, fy) = ((x - x.floor()) as f32, (y - y.floor()) as f32);
            let mut sum = (0.0, 0.0);
            for (dx, dy, w) in [(0, 0, (1.0 - fx) * (1.0 - fy)), (1, 0, fx * (1.0 - fy)), (0, 1, (1.0 - fx) * fy), (1, 1, fx * fy)] {
                if let Some(m) = pixel(x.floor() as i64 + dx, y.floor() as i64 + dy) {
                    sum = (sum.0 + m * w, sum.1 + w);
                }
            }
            (sum.1 > 0.2).then(|| sum.0 / sum.1)
        }).collect()
    }).collect();
    let mut all: Vec<Option<f32>> = rows.into_iter().flatten().collect();
    let gone = all.iter().filter(|m| m.is_none()).count();
    if gone * 5 > all.len() {
        return Err("There are no heights for most of this area.".into());
    }
    // Small gaps are closed from their edges.
    while all.iter().any(|m| m.is_none()) {
        let old = all.clone();
        for j in 0..up {
            for i in 0..across {
                if old[j * across + i].is_none() {
                    let near = (j.saturating_sub(1)..=(j + 1).min(up - 1)).flat_map(|b| (i.saturating_sub(1)..=(i + 1).min(across - 1)).map(move |a| b * across + a));
                    let near: Vec<f32> = near.filter_map(|k| old[k]).collect();
                    all[j * across + i] = (!near.is_empty()).then(|| near.iter().sum::<f32>() / near.len() as f32);
                }
            }
        }
    }
    let mut out = Heights { across, up, metres: all.into_iter().flatten().collect() };
    // Where the grid is finer than what was measured, the steps in between are rounded off.
    let source = 40_075_016.7 * area.middle()[0].to_radians().cos() / n;
    if source > step {
        blur(&mut out, source / step);
    }
    out.metres.iter_mut().for_each(|m| *m = (*m * 100.0).round() / 100.0);
    Ok(out)
}

/// Rounds off what is smaller than this many steps of the grid.
pub fn blur(h: &mut Heights, by: f64) {
    if by < 0.05 {
        return;
    }
    let reach = (by * 3.0).ceil() as i64;
    let weight: Vec<f64> = (0..=reach).map(|k| (-0.5 * (k as f64 / by).powi(2)).exp()).collect();
    let (nx, ny) = (h.across as i64, h.up as i64);
    for (dx, dy) in [(1, 0), (0, 1)] {
        let old = &h.metres;
        let new = (0..nx * ny).into_par_iter().map(|k| {
            let (i, j) = (k % nx, k / nx);
            let mut sum = (0.0, 0.0);
            for d in -reach..=reach {
                // Beyond the edge it goes on as it does towards it, or slopes would flatten there.
                let (a, b) = (i + d * dx, j + d * dy);
                let (ca, cb) = (a.clamp(0, nx - 1), b.clamp(0, ny - 1));
                let mut m = old[(cb * nx + ca) as usize] as f64;
                if (a, b) != (ca, cb) {
                    let (ra, rb) = ((2 * ca - a).clamp(0, nx - 1), (2 * cb - b).clamp(0, ny - 1));
                    m = 2.0 * m - old[(rb * nx + ra) as usize] as f64;
                }
                let w = weight[d.unsigned_abs() as usize];
                sum = (sum.0 + m * w, sum.1 + w);
            }
            (sum.0 / sum.1) as f32
        });
        h.metres = new.collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec2;

    fn color(m: f64) -> image::Rgb<u8> {
        let v = ((m + 32768.0) * 256.0).round() as u32;
        image::Rgb([(v >> 16) as u8, (v >> 8) as u8, v as u8])
    }

    #[test]
    fn tiles_give_back_a_slope() {
        for (lat, lon, side) in [(47.0, 8.0, 3000.0), (-33.9, 151.2, 900.0), (60.0, -150.0, 12_000.0)] {
            let area = Area::around(lat, lon, DVec2::new(side, side * 0.7));
            let list = tiles(&area, 256, 15);
            assert!(!list.is_empty() && list.len() <= 16, "{}", list.len());
            // It rises towards the north and the east.
            let truth = |la: f64, lo: f64| { let p = area.metres(la, lo); 500.0 + p.x * 0.1 + p.y * 0.2 };
            let mut got = HashMap::new();
            for t in list {
                let n = (1u32 << t.0) as f64;
                got.insert(t, RgbImage::from_fn(256, 256, |x, y| {
                    let (u, v) = ((t.1 as f64 + (x as f64 + 0.5) / 256.0) / n, (t.2 as f64 + (y as f64 + 0.5) / 256.0) / n);
                    color(truth(((0.5 - v) * 2.0 * PI).sinh().atan().to_degrees(), (u - 0.5) * 360.0))
                }));
            }
            let h = heights(&area, &got).unwrap();
            assert!(h.is_whole() && h.across == 280);
            for (u, v) in [(0.5, 0.5), (0.2, 0.9), (0.95, 0.1), (0.0, 0.0), (1.0, 1.0)] {
                let want = 500.0 + (u - 0.5) * side * 0.1 + (v - 0.5) * side * 0.7 * 0.2;
                assert!((h.at(u, v) - want).abs() < side * 0.002, "{lat}: {} for {want}", h.at(u, v));
            }
            // One tile of many that is missing is an error only if it is most of the area.
            if got.len() > 8 {
                let k = *got.keys().next().unwrap();
                got.remove(&k);
                assert!(heights(&area, &got).is_ok());
            }
        }
        assert!(heights(&Area::around(0.0, 0.0, DVec2::splat(500.0)), &HashMap::new()).is_err());
    }
}
