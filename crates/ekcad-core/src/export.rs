//! STL, 3MF, GLB and STEP writers.

use crate::color::{self, Filament, PALETTE};
use crate::geom::{Geom, Placed, from_kernel, world_solids};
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
pub fn write_3mf(parts: &[Part], filaments: &[Filament], out: impl Write + Seek) -> io::Result<()> {
    let filaments = color::complete(filaments);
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
    for c in used.iter().map(|&c| filaments[c as usize].color) {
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

/// GLB for game engines: metres, y up, one mesh per part, colours at the corners.
pub fn write_glb(parts: &[Part], filaments: &[Filament], out: &mut impl Write) -> io::Result<()> {
    let filaments = color::complete(filaments);
    let mut data: Vec<u8> = Vec::new();
    let (mut views, mut reads, mut meshes, mut nodes) = (vec![], vec![], vec![], vec![]);
    for (n, part) in parts.iter().enumerate() {
        let m = part.mesh;
        // The format wants colours as linear light.
        let linear = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        let look: Vec<[u8; 4]> = filaments.iter().map(|f| {
            let [r, g, b] = f.color.map(|v| (linear(v) * 255.0).round() as u8);
            [r, g, b, 255]
        }).collect();
        // Corners keep their own normal where the surface has an edge.
        let (positions, tris, paint) = m.weld();
        let flat: Vec<glam::Vec3> = tris.par_iter().map(|t| {
            let [a, b, c] = t.map(|i| positions[i as usize]);
            (b - a).cross(c - a)
        }).collect();
        let mut around = vec![Vec::new(); positions.len()];
        tris.iter().enumerate().for_each(|(t, tri)| tri.iter().for_each(|&i| around[i as usize].push(t)));
        let mut ids: std::collections::HashMap<(u32, [i32; 3], u8), u32> = std::collections::HashMap::new();
        let (mut spots, mut normals, mut colors, mut index) = (Vec::<[f32; 3]>::new(), Vec::<[f32; 3]>::new(), Vec::<[u8; 4]>::new(), Vec::<u32>::new());
        for (t, tri) in tris.iter().enumerate() {
            let own = flat[t].normalize_or_zero();
            let c = color::nearest(paint[t]);
            for &i in tri {
                let normal = around[i as usize].iter().filter(|&&o| flat[o].normalize_or_zero().dot(own) > 0.82).map(|&o| flat[o]).sum::<glam::Vec3>().normalize_or(glam::Vec3::Z);
                let key = (i, (normal * 500.0).round().as_ivec3().to_array(), c);
                index.push(*ids.entry(key).or_insert_with(|| {
                    let p = positions[i as usize] / 1000.0;
                    spots.push([p.x, p.z, -p.y]);
                    normals.push([normal.x, normal.z, -normal.y]);
                    colors.push(look[c as usize]);
                    spots.len() as u32 - 1
                }));
            }
        }
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        spots.iter().for_each(|p| (0..3).for_each(|k| (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]))));
        let first = reads.len();
        for (bytes, target) in [
            (bytemuck::cast_slice::<_, u8>(&spots), 34962),
            (bytemuck::cast_slice(&normals), 34962),
            (bytemuck::cast_slice(&colors), 34962),
            (bytemuck::cast_slice(&index), 34963),
        ] {
            views.push(serde_json::json!({ "buffer": 0, "byteOffset": data.len(), "byteLength": bytes.len(), "target": target }));
            data.extend_from_slice(bytes);
        }
        reads.push(serde_json::json!({ "bufferView": first, "componentType": 5126, "count": spots.len(), "type": "VEC3", "min": lo, "max": hi }));
        reads.push(serde_json::json!({ "bufferView": first + 1, "componentType": 5126, "count": spots.len(), "type": "VEC3" }));
        reads.push(serde_json::json!({ "bufferView": first + 2, "componentType": 5121, "normalized": true, "count": spots.len(), "type": "VEC4" }));
        reads.push(serde_json::json!({ "bufferView": first + 3, "componentType": 5125, "count": index.len(), "type": "SCALAR" }));
        meshes.push(serde_json::json!({ "name": part.name, "primitives": [{ "attributes": { "POSITION": first, "NORMAL": first + 1, "COLOR_0": first + 2 }, "indices": first + 3, "material": 0 }] }));
        nodes.push(serde_json::json!({ "name": part.name, "mesh": n }));
    }
    let json = serde_json::json!({
        "asset": { "version": "2.0", "generator": "EKCAD" },
        "scene": 0,
        "scenes": [{ "nodes": (0..parts.len()).collect::<Vec<_>>() }],
        "nodes": nodes,
        "meshes": meshes,
        "materials": [{ "pbrMetallicRoughness": { "metallicFactor": 0.0, "roughnessFactor": 0.7 } }],
        "accessors": reads,
        "bufferViews": views,
        "buffers": [{ "byteLength": data.len() }],
    });
    let mut text = serde_json::to_vec(&json)?;
    text.resize(text.len().next_multiple_of(4), b' ');
    data.resize(data.len().next_multiple_of(4), 0);
    let total = u32::try_from(28 + text.len() + data.len()).map_err(|_| io::Error::other("the file would be too large"))?;
    for v in [0x4654_6C67u32, 2, total, text.len() as u32, 0x4E4F_534A] {
        out.write_all(&v.to_le_bytes())?;
    }
    out.write_all(&text)?;
    out.write_all(&(data.len() as u32).to_le_bytes())?;
    out.write_all(&0x004E_4942u32.to_le_bytes())?;
    out.write_all(&data)
}

/// STEP with the exact solids. Meshes have no place in it.
pub fn write_step(parts: &[Placed], filaments: &[Filament], out: &mut impl Write) -> Result<(), String> {
    let filaments = color::complete(filaments);
    let mut solids = Vec::new();
    for p in parts {
        if !matches!(p.part.geom, Geom::Solid(_)) {
            return Err("STEP files hold exact solids only. Leave out meshes and sculpted bodies, or export 3MF.".into());
        }
        let mut list = world_solids(p);
        for c in list.iter_mut().flat_map(|s| s.colormap_mut().values_mut()) {
            let [r, g, b] = filaments[(from_kernel(Some(c)) as usize).min(filaments.len() - 1)].color.map(|v| v as f32 / 255.0);
            *c = cadrum::Color { r, g, b };
        }
        solids.extend(list);
    }
    cadrum::Solid::write_step(&solids, out, cadrum::Step::default()).map_err(|e| format!("The STEP file could not be written: {e}"))
}
