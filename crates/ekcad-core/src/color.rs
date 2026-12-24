//! The filament palette. Designs store palette numbers, meshes store the colour.

use crate::mesh::Rgba;

pub const PALETTE: [(&str, Rgba); 8] = [
    ("Light grey", [214, 214, 208, 255]),
    ("Red", [214, 62, 52, 255]),
    ("Yellow", [240, 180, 40, 255]),
    ("Blue", [58, 120, 214, 255]),
    ("Green", [70, 160, 84, 255]),
    ("Orange", [240, 122, 40, 255]),
    ("White", [250, 250, 250, 255]),
    ("Black", [44, 46, 52, 255]),
];

pub fn rgba(index: u8) -> Rgba {
    PALETTE[(index as usize).min(PALETTE.len() - 1)].1
}

/// Marks a colour as put on by hand while sculpting. Only these stay when the
/// original changes, the rest take the original's colour. The mark sits in the
/// alpha channel, which is otherwise always 255.
pub fn painted(c: Rgba) -> Rgba {
    [c[0], c[1], c[2], 254]
}

pub fn is_painted(c: Rgba) -> bool {
    c[3] == 254
}

pub fn nearest(c: Rgba) -> u8 {
    let gap = |p: &Rgba| (0..3).map(|k| (p[k] as i32 - c[k] as i32).pow(2)).sum::<i32>();
    (0..PALETTE.len()).min_by_key(|&i| gap(&PALETTE[i].1)).unwrap() as u8
}
