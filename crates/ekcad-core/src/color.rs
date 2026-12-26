//! The filament palette. Designs store palette numbers, meshes store the colour.

use crate::mesh::Rgba;
use serde::{Deserialize, Serialize};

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

/// The colour without the mark of having been painted.
pub fn base(c: Rgba) -> Rgba {
    [c[0], c[1], c[2], 255]
}

pub fn nearest(c: Rgba) -> u8 {
    let gap = |p: &Rgba| (0..3).map(|k| (p[k] as i32 - c[k] as i32).pow(2)).sum::<i32>();
    (0..PALETTE.len()).min_by_key(|&i| gap(&PALETTE[i].1)).unwrap() as u8
}

/// A spool, as it stands for one number of the palette. Shapes only know the
/// number, so another colour shows everywhere at once.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filament {
    pub name: String,
    pub color: [u8; 3],
    /// In the printer now. Only these are offered for painting.
    pub loaded: bool,
    /// After how many millimetres half of the light is left, if it was measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<f64>,
}

pub fn filaments() -> Vec<Filament> {
    PALETTE.iter().map(|(n, c)| Filament { name: n.to_string(), color: [c[0], c[1], c[2]], loaded: true, light: None }).collect()
}

/// Exactly one filament for each number of the palette.
pub fn complete(list: &[Filament]) -> Vec<Filament> {
    let mut all = filaments();
    all.iter_mut().zip(list).for_each(|(a, f)| *a = f.clone());
    if all.iter().all(|f| !f.loaded) {
        all.iter_mut().for_each(|f| f.loaded = true);
    }
    all
}
