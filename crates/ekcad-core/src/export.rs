//! STL and 3MF writers.

use crate::color::{self, PALETTE};
use crate::mesh::TriMesh;
use rayon::prelude::*;
use std::fmt::Write as _;
use std::io::{self, Seek, Write};
use zip::write::SimpleFileOptions;

pub struct Part<'a> {
    pub name: &'a str,
    pub mesh: &'a TriMesh,
}

/// Binary STL with all parts together. STL has no standard way to hold colour.
pub fn write_stl(parts: &[Part], out: &mut impl Write) -> io::Result<()> {
    let mut header = [0u8; 80];
    header[..5].copy_from_slice(b"EKCAD");
    out.write_all(&header)?;
    let count: usize = parts.iter().map(|p| p.mesh.tris.len()).sum();
    out.write_all(&(count as u32).to_le_bytes())?;
    for part in parts {
        for t in &part.mesh.tris {
            let [a, b, c] = t.map(|i| part.mesh.positions[i as usize]);
            for v in [(b - a).cross(c - a).normalize_or_zero(), a, b, c] {
                out.write_all(bytemuck::bytes_of(&v))?;
            }
            out.write_all(&[0, 0])?;
        }
    }
    Ok(())
}

/// 3MF in millimetres, one object per part, each triangle one palette colour.
/// Parts that touch go into one assembly, so a slicer keeps them together
/// instead of dropping each to the bed.
pub fn write_3mf(parts: &[Part], out: impl Write + Seek) -> io::Result<()> {
    let mut zip = zip::ZipWriter::new(out);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    zip.start_file("[Content_Types].xml", options)?;
    zip.write_all(br#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/></Types>"#)?;
    zip.start_file("_rels/.rels", options)?;
    zip.write_all(br#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Target="/3D/3dmodel.model" Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/></Relationships>"#)?;
    zip.start_file("3D/3dmodel.model", options)?;
    zip.write_all(br#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="millimeter" xml:lang="en-US" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02" xmlns:m="http://schemas.microsoft.com/3dmanufacturing/material/2015/02" requiredextensions="m">
<metadata name="Application">EKCAD</metadata>
<resources>
<m:colorgroup id="1">"#)?;
    let welded: Vec<_> = parts.iter().map(|p| p.mesh.weld()).collect();
    let colors: Vec<Vec<u8>> = welded.iter().map(|w| w.2.par_iter().map(|c| color::nearest(*c)).collect()).collect();
    // List only colours in use, so the slicer does not ask about the rest.
    let count = |n: usize, c: u8| colors[n].iter().filter(|t| **t == c).count();
    let palette = 0..PALETTE.len() as u8;
    let mains: Vec<u8> =
        (0..parts.len()).map(|n| palette.clone().rev().max_by_key(|&c| count(n, c)).unwrap_or(0)).collect();
    // The bodies' own colours come first. Bambu Studio's command line fails
    // on a file whose first colour is only painted on.
    let mut used: Vec<u8> = Vec::new();
    for c in mains.iter().copied().chain(palette.filter(|c| colors.iter().any(|t| t.contains(c)))) {
        if !used.contains(&c) {
            used.push(c);
        }
    }
    let slot = |c: u8| used.iter().position(|u| *u == c).unwrap_or(0);
    for c in used.iter().map(|&c| color::rgba(c)) {
        write!(zip, "<m:color color=\"#{:02X}{:02X}{:02X}FF\"/>", c[0], c[1], c[2])?;
    }
    zip.write_all(b"</m:colorgroup>\n")?;
    for (n, part) in parts.iter().enumerate() {
        let (positions, tris, _) = &welded[n];
        let main = mains[n];
        writeln!(zip, "<object id=\"{}\" type=\"model\" name=\"{}\" pid=\"1\" pindex=\"{}\"><mesh><vertices>", n + 2, escape(part.name), slot(main))?;
        write_blocks(&mut zip, positions, |s, p| {
            writeln!(s, "<vertex x=\"{:.5}\" y=\"{:.5}\" z=\"{:.5}\"/>", p.x, p.y, p.z)
        })?;
        zip.write_all(b"</vertices><triangles>\n")?;
        let lines: Vec<_> = tris.iter().zip(&colors[n]).collect();
        write_blocks(&mut zip, &lines, |s, (t, c)| {
            write!(s, "<triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"", t[0], t[1], t[2])?;
            if **c != main {
                write!(s, " pid=\"1\" p1=\"{}\"", slot(**c))?;
            }
            s.write_str("/>\n")
        })?;
        zip.write_all(b"</triangles></mesh></object>\n")?;
    }
    let mut items = Vec::new();
    for group in touching(parts) {
        if let [one] = group[..] {
            items.push(one + 2);
            continue;
        }
        let id = parts.len() + 2 + items.len();
        write!(zip, "<object id=\"{id}\" type=\"model\" name=\"{}\"><components>", escape(parts[group[0]].name))?;
        for p in group {
            write!(zip, "<component objectid=\"{}\"/>", p + 2)?;
        }
        zip.write_all(b"</components></object>\n")?;
        items.push(id);
    }
    zip.write_all(b"</resources>\n<build>")?;
    for id in items {
        write!(zip, "<item objectid=\"{id}\"/>")?;
    }
    zip.write_all(b"</build>\n</model>")?;
    zip.finish()?;
    Ok(())
}

/// Parts whose bounding boxes meet, gathered into groups.
fn touching(parts: &[Part]) -> Vec<Vec<usize>> {
    let boxes: Vec<_> = parts.iter().map(|p| p.mesh.bounds()).collect();
    let mut group: Vec<usize> = (0..parts.len()).collect();
    for i in 0..parts.len() {
        for j in 0..i {
            let (a, b) = (&boxes[i], &boxes[j]);
            if (a.min - 0.01).cmple(b.max).all() && (b.min - 0.01).cmple(a.max).all() {
                let (from, to) = (group[i], group[j]);
                group.iter_mut().filter(|g| **g == from).for_each(|g| *g = to);
            }
        }
    }
    let mut out: Vec<Vec<usize>> = Vec::new();
    for i in 0..parts.len() {
        match out.iter_mut().find(|g| group[g[0]] == group[i]) {
            Some(g) => g.push(i),
            None => out.push(vec![i]),
        }
    }
    out
}

/// Formats items as text on all cores, then writes them in order.
fn write_blocks<T: Sync>(
    out: &mut impl Write,
    items: &[T],
    line: impl Fn(&mut String, &T) -> std::fmt::Result + Sync,
) -> io::Result<()> {
    let blocks: Vec<String> = items
        .par_chunks(16_384)
        .map(|chunk| {
            let mut s = String::with_capacity(chunk.len() * 56);
            chunk.iter().for_each(|i| line(&mut s, i).expect("writing to a string cannot fail"));
            s
        })
        .collect();
    blocks.iter().try_for_each(|b| out.write_all(b.as_bytes()))
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
