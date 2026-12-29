//! Models of molecules: balls, sticks, tubes, ribbons and surfaces, joined to
//! one closed body that can be printed or cast, with a loop for a chain.

use crate::chem::{Atom, Chem, Fold, Grid, Sort, Source, UnitKind};
use crate::color;
use crate::geom::{Part, from_manifold, to_manifold};
use crate::mesh::TriMesh;
use crate::object::{Given, Maker, Object, Preset, Setting, Value, Values};
use glam::{DMat3, DVec2, DVec3, Vec3};
use manifold3d::Manifold;
use rayon::prelude::*;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::f64::consts::{PI, TAU};
use std::sync::LazyLock;

pub const MAKER: &str = "molecule";
/// The setting that holds which molecule it is.
pub const DATA: &str = "data";
/// The setting with the keys of the units that are left out, with commas.
pub const OFF: &str = "off";

pub fn maker() -> Maker {
    let (size, look, thick, joined, ring, color) = ("Size", "Look", "Thickness", "Joining", "Loop", "Colors");
    let atoms: &[&str] = &["balls", "sticks", "spheres", "surface"];
    let backbone: &[&str] = &["tube", "ribbon"];
    Maker {
        key: MAKER,
        name: "Molecule",
        about: "A protein, DNA or a small molecule as a model, a pendant or an earring",
        place: "",
        settings: vec![
            Setting::data(DATA, "Molecule"),
            Setting { group: String::new(), ..Setting::text("", OFF, "Left out", "", 20_000) },
            Setting::length(size, "size", "Longest side", "40", [5.0, 300.0]),
            Setting::choice(size, "pose", "Turned", &[("tall", "Longest way up"), ("lying", "Lying flat"), ("file", "As in the file")]),
            Setting::angle(size, "turn", "Around the upright axis", "0", [-360.0, 360.0]),
            Setting::choice(look, "style", "Style", &[("balls", "Balls and sticks"), ("sticks", "Sticks"), ("spheres", "Spheres"), ("tube", "Tube"), ("ribbon", "Ribbon"), ("surface", "Surface")]),
            Setting::switch(look, "hydrogens", "Hydrogen atoms", false).when("style", atoms),
            Setting::switch(look, "sides", "Side chains", false).when("style", backbone),
            Setting::length(thick, "least", "Nothing thinner than", "1", [0.4, 5.0]),
            Setting::amount(thick, "ball", "Balls", "1", [0.3, 3.0], "×").when("style", &["balls"]),
            Setting::amount(thick, "stick", "Sticks", "1", [0.3, 4.0], "×").when("style", &["balls", "sticks", "tube", "ribbon"]),
            Setting::amount(thick, "tube", "Tube", "1", [0.3, 4.0], "×").when("style", backbone),
            Setting::amount(thick, "wide", "Width of the ribbon", "1", [0.4, 2.5], "×").when("style", &["ribbon"]),
            Setting::amount(thick, "smooth", "Smoother", "1", [0.0, 3.0], "").when("style", &["surface"]),
            Setting::switch(joined, "struts", "Struts between loose parts", true),
            Setting::length(joined, "strut", "Thickness of the struts", "1.2", [0.4, 10.0]).when_on("struts"),
            Setting::switch(ring, "loop", "Loop for a chain", true),
            Setting::length(ring, "hole", "Opening", "4", [1.0, 20.0]).when_on("loop"),
            Setting::length(ring, "wire", "Thickness", "1.4", [0.6, 10.0]).when_on("loop"),
            Setting::angle(ring, "loopTurn", "Turned by", "0", [-360.0, 360.0]).when_on("loop"),
            Setting::choice(color, "colorBy", "Colors", &[("element", "By element"), ("chain", "By chain"), ("one", "One color")]),
            Setting::color(color, "color", "Color", 0, &["Molecule"]).when("colorBy", &["one"]),
            // Black is usual, but on a dark screen one hardly sees its shape.
            Setting::color(color, "carbon", "Carbon", 0, &["Molecule"]).when("colorBy", &["element", "chain"]),
        ],
        presets: vec![
            Preset::new("Pendant to cast", &[("size", "30".into()), ("least", "1".into()), ("struts", Value::On(true)), ("loop", Value::On(true)), ("colorBy", "one".into())]),
            Preset::new("Earring", &[("size", "18".into()), ("least", "0.8".into()), ("struts", Value::On(true)), ("loop", Value::On(true)), ("hole", "2.5".into()), ("wire", "1".into()), ("colorBy", "one".into())]),
            Preset::new("Model to print", &[("size", "100".into()), ("least", "1.6".into()), ("struts", Value::On(true)), ("loop", Value::On(false)), ("colorBy", "chain".into())]),
        ],
        pieces: |_| vec!["Molecule"],
        build,
    }
}

/// The most atoms that are drawn one by one, and the most links of chains.
/// Above these it would take too long.
pub const MOST_BALLS: usize = 6_000;
pub const MOST_SPHERES: usize = 8_000;
pub const MOST_LINKS: usize = 8_000;

/// The settings that suit a molecule when it is new. Every one of them can be built.
pub fn first_look(chem: &Chem) -> Values {
    let sort = |a: &Atom| chem.groups[a.group as usize].sort;
    let links = chem.groups.iter().filter(|g| g.sort != Sort::Other).count();
    let others = chem.atoms.iter().filter(|a| a.element != 1 && sort(a) == Sort::Other).count();
    let rungs = chem.groups.iter().any(|g| g.sort == Sort::Nucleic);
    let long = chem.units.iter().any(|u| matches!(u.kind, UnitKind::Protein | UnitKind::Nucleic)) && links >= 4;
    let style = match long {
        true if links <= MOST_LINKS && others <= MOST_BALLS / 2 => "ribbon",
        false if chem.atoms.len() <= MOST_BALLS => "balls",
        _ => "surface",
    };
    // Large enough that its parts stay apart, as long as one can still hold it in a hand.
    let b = Vec3::splat(f32::MAX);
    let (low, high) = chem.atoms.iter().fold((b, -b), |(l, h), a| (l.min(a.at), h.max(a.at)));
    let span = (high - low).max_element().max(0.0) as f64;
    let apart = match style { "ribbon" if rungs => 0.42, "ribbon" => 0.26, "balls" => 1.0, _ => 0.0 };
    let size = ((span * apart / 5.0).ceil() * 5.0).clamp(40.0, 120.0);
    [
        ("style", style.into()),
        ("hydrogens", Value::On(!long)),
        ("sides", Value::On(false)),
        ("size", format!("{size}").as_str().into()),
        ("loop", Value::On(size <= 80.0)),
        ("colorBy", if long { "chain" } else { "element" }.into()),
    ].into_iter().map(|(k, v): (&str, Value)| (k.to_string(), v)).collect()
}

/// The keys of the units that are left out.
pub fn left_out(object: &Object) -> Vec<&str> {
    match object.values.get(OFF) {
        Some(Value::Text(t)) => t.split(',').filter(|k| !k.is_empty()).collect(),
        _ => vec![],
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Facts {
    pub rows: Vec<(String, String)>,
    /// Who should be named, and what is known about the rights.
    pub credits: Vec<String>,
    pub units: Vec<UnitRow>,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnitRow {
    pub key: String,
    pub shown: String,
    pub kind: UnitKind,
    pub atoms: usize,
    pub on: bool,
}

/// What the interface shows about a molecule. Quick, and does not build it.
pub fn facts(chem: &Chem, object: &Object) -> Facts {
    let off: HashSet<&str> = left_out(object).into_iter().collect();
    let mut atoms = vec![0; chem.units.len()];
    chem.atoms.iter().for_each(|a| atoms[chem.groups[a.group as usize].unit as usize] += 1);
    let units: Vec<UnitRow> = chem.units.iter().zip(atoms).map(|(u, atoms)| UnitRow { key: u.key.clone(), shown: u.shown.clone(), kind: u.kind, atoms, on: !off.contains(u.key.as_str()) }).collect();
    let part = |on: usize, all: usize| if on == all { count(all) } else { format!("{} of {}", count(on), count(all)) };
    let on: usize = units.iter().filter(|u| u.on).map(|u| u.atoms).sum();
    let chains = units.iter().filter(|u| is_chain(u.kind));
    let mut rows = vec![];
    let mut row = |name: &str, value: String| if !value.is_empty() { rows.push((name.to_string(), value)) };
    row("Name", chem.title.clone());
    row(if chem.source == Source::Compound { "PubChem CID" } else { "ID" }, chem.id.clone());
    row("Atoms", part(on, chem.atoms.len()));
    let all = chains.clone().count();
    row("Chains", if all == 0 { String::new() } else { part(chains.filter(|u| u.on).count(), all) });
    row("Method", chem.method.clone());
    let credits = match chem.source {
        Source::Entry if !chem.id.is_empty() => {
            let id = chem.id.to_uppercase();
            // The longer names of 2027 do not have an address of this form.
            let place = if id.len() == 4 { format!(" doi.org/10.2210/pdb{id}/pdb") } else { String::new() };
            let dot = if chem.title.ends_with('.') { "" } else { "." };
            let title = if chem.title.is_empty() { ".".into() } else { format!(": {}{dot}", chem.title) };
            vec![format!("Protein Data Bank, entry {}{title}{place}", if id.len() == 4 { &id } else { &chem.id }), "The data is free for any use (CC0). Please name the entry if you show or sell the piece.".into()]
        }
        Source::Compound => vec![
            format!("PubChem, CID {}. Its shape was calculated there.", chem.id),
            "Whoever supplied the data to PubChem may claim rights to it. Check that before you sell the piece.".into(),
        ],
        _ => vec![],
    };
    Facts { rows, credits, units }
}

fn is_chain(kind: UnitKind) -> bool {
    matches!(kind, UnitKind::Protein | UnitKind::Nucleic)
}
/// Such as 12,345.
fn count(n: usize) -> String {
    let t = n.to_string();
    let mut out = String::new();
    for (i, c) in t.chars().enumerate() {
        if i > 0 && (t.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}
fn trimmed(v: f64) -> String {
    let t = if v < 0.1 { format!("{v:.3}") } else { format!("{v:.2}") };
    t.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn build(g: &Given) -> Result<(Vec<Part>, Vec<String>), String> {
    let chem = Chem::read(g.data(DATA)?)?;
    model(&chem, g).map(|(part, notes)| (vec![part], notes))
}

/// The body for a molecule, and what is worth knowing about it.
pub fn model(chem: &Chem, g: &Given) -> Result<(Part, Vec<String>), String> {
    let plan = Plan::new(chem, g)?;
    let mut notes = vec![];
    let (first, cores, scale) = if plan.style == "surface" { surface(&plan)? } else { drawn(&plan)? };
    notes.push(format!("At this size 1 Å is {} mm.", trimmed(scale)));
    notes.extend(plan.melted(scale));

    let mut body = first;
    if g.on("struts") {
        let r = (g.number("strut") / 2.0).max(plan.least / 2.0);
        let mut added = 0;
        // One round is enough, unless a strut misses by a hair.
        for _ in 0..3 {
            let pieces = pieces(&body);
            if pieces.len() < 2 {
                // Only the crumbs are gone.
                body = pieces.into_iter().next().unwrap_or(body);
                break;
            }
            let list = struts(&pieces, &cores);
            added += list.len();
            let made: Vec<Shape> = list.into_iter().flat_map(|[a, b]| [Shape::Stick { ends: [a, b], r, colors: [plan.plain; 2] }, Shape::Ball { at: a, r: r * 1.03, color: plan.plain }, Shape::Ball { at: b, r: r * 1.03, color: plan.plain }]).collect();
            body = body.union(&join(&made)?);
        }
        if added > 0 {
            notes.push(format!("{added} strut{} added to hold loose parts together. {} not part of the molecule.", if added == 1 { " was" } else { "s were" }, if added == 1 { "It is" } else { "They are" }));
        }
        if pieces(&body).len() > 1 {
            notes.push("Some parts are still loose. Make the struts thicker.".into());
        }
    } else {
        let list = pieces(&body);
        let pieces = list.len();
        body = Manifold::batch_union(&list);
        if pieces > 1 {
            notes.push(format!("These are {} separate pieces. Switch on the struts to hold them together, or switch off some of the parts.", count(pieces)));
        }
    }
    if plan.gaps > 0 {
        notes.push(format!("{} of the chains, because the file has no atoms there.", if plan.gaps == 1 { "There is a gap in one".into() } else { format!("There are {} gaps in some", plan.gaps) }));
    }
    if g.on("loop") {
        let wire = g.number("wire").max(plan.least);
        let (list, stem) = hanger(&from_manifold(&body)?, &cores, g.number("hole"), wire, g.number("loopTurn"), plan.plain)?;
        body = Manifold::batch_union(&[vec![body], list].concat());
        if stem > (g.number("size") / 4.0).max(6.0) {
            notes.push(format!("The loop stands on a stem {} mm long, so that the piece hangs straight. Turn the loop or the molecule for a shorter one.", stem.round()));
        }
    }
    let mut mesh = filled(from_manifold(&body)?);
    let b = mesh.bounds();
    let shift = Vec3::new(-b.center().x, -b.center().y, -b.min.z);
    mesh.positions.iter_mut().for_each(|p| *p += shift);
    mesh.rest = mesh.positions.clone();
    if plan.style == "surface" {
        let (share, _) = crate::repair::thin_walls(&mesh, plan.least as f32);
        if share > 0.01 {
            notes.push(format!("About {} % of the surface is thinner than {} mm. Make it larger or smoother there, or use spheres.", (share * 100.0).ceil(), trimmed(plan.least)));
        }
    }
    notes.extend(chem.notes.iter().cloned());
    Ok((Part::smooth(mesh)?, notes))
}

// ---- What to draw ----

/// How far an atom reaches when nothing holds it, in angstrom.
fn reach(element: u8) -> f64 {
    match element {
        1 => 1.1,
        2 => 1.4,
        5 => 1.92,
        7 => 1.55,
        8 => 1.52,
        9 => 1.47,
        11 => 2.27,
        12 => 1.73,
        14 => 2.1,
        15 | 16 => 1.8,
        17 => 1.75,
        19 => 2.75,
        20 => 2.31,
        29 | 30 => 1.4,
        34 => 1.9,
        35 => 1.85,
        53 => 1.98,
        _ => 1.7,
    }
}
fn element_color(element: u8) -> u8 {
    match element {
        1 => 6,
        7 => 3,
        8 => 1,
        9 | 17 | 35 | 53 | 85 => 4,
        15 => 5,
        16 => 2,
        _ => 0,
    }
}
/// Chains take these in turn. Black comes last, as one sees little of its shape.
const CHAINS: [u8; 8] = [3, 1, 2, 4, 5, 6, 0, 7];

/// A place on the middle line of a chain, in angstrom.
struct Spot {
    at: DVec3,
    /// Across the band. The third direction is the way it is thick.
    side: DVec3,
    up: DVec3,
    /// How much of a band it is here, from 0 for a round tube to 1.
    band: f64,
    /// How wide the band is here: 1 is as wide as usual, and the tip of an arrow 0.
    wide: f64,
    /// The most half of its width can be in angstrom, or it would fold where the line bends sideways.
    most: f64,
}
/// One stretch of a chain without a gap.
struct Line {
    spots: Vec<Spot>,
    /// The spots at which a new piece starts. Every piece is a body of its own at first.
    cuts: Vec<usize>,
    color: u8,
    nucleic: bool,
    /// Where sticks end in it.
    holds: Vec<DVec3>,
}

struct Plan<'a> {
    chem: &'a Chem,
    style: &'a str,
    size: f64,
    least: f64,
    ball: f64,
    stick: f64,
    tube: f64,
    wide: f64,
    smooth: f64,
    /// For the loop, the struts and whatever has no color of its own.
    plain: u8,
    carbon: u8,
    by: &'a str,
    /// Where every atom is once the molecule is turned, in angstrom.
    at: Vec<DVec3>,
    /// The atoms that are drawn as such.
    atoms: Vec<u32>,
    bonds: Vec<[u32; 2]>,
    lines: Vec<Line>,
    /// More sticks that go to the middle line of a chain, such as the rungs of DNA.
    links: Vec<([DVec3; 2], [u8; 2], bool)>,
    gaps: usize,
}

impl<'a> Plan<'a> {
    fn new(chem: &'a Chem, g: &'a Given) -> Result<Self, String> {
        let style = g.text("style");
        let factor = |key: &str| Some(g.number(key)).filter(|v| *v > 0.0).unwrap_or(1.0);
        let off: HashSet<&str> = g.text(OFF).split(',').collect();
        let on: Vec<bool> = chem.units.iter().map(|u| !off.contains(u.key.as_str())).collect();
        let unit = |a: u32| chem.groups[chem.atoms[a as usize].group as usize].unit as usize;
        let mut shown: Vec<u32> = (0..chem.atoms.len() as u32).filter(|a| on[unit(*a)]).collect();
        if shown.is_empty() {
            return Err("Everything is switched off. Switch on at least one chain or part.".into());
        }
        let backbone = matches!(style, "tube" | "ribbon");
        if (backbone || !g.on("hydrogens")) && shown.iter().any(|a| chem.atoms[*a as usize].element != 1) {
            shown.retain(|a| chem.atoms[*a as usize].element != 1);
        }
        let by = g.text("colorBy");
        let mut plan = Self {
            chem, style, by,
            size: g.number("size"),
            least: g.number("least"),
            ball: factor("ball"),
            stick: factor("stick"),
            tube: factor("tube"),
            wide: factor("wide"),
            smooth: g.number("smooth"),
            plain: if by == "one" { g.color("color") } else { 0 },
            carbon: g.color("carbon"),
            at: vec![],
            atoms: vec![],
            bonds: vec![],
            lines: vec![],
            links: vec![],
            gaps: 0,
        };
        plan.turn(&shown, g.text("pose"), g.number("turn"));
        if backbone {
            plan.trace(&shown, &on, g.on("sides"))?;
        } else {
            plan.atoms = shown;
        }
        let (most, name) = match style {
            "surface" => (usize::MAX, ""),
            "spheres" => (MOST_SPHERES, "Spheres"),
            "balls" => (MOST_BALLS, "Balls and sticks"),
            "sticks" => (MOST_BALLS, "Sticks"),
            _ => (MOST_BALLS, "Side chains and small parts"),
        };
        if plan.atoms.len() > most {
            let n = count(plan.atoms.len());
            return Err(if backbone {
                format!("{name} would be {n} atoms here, and at most {} can be drawn. Switch off the side chains or some of the parts, or choose the surface.", count(most))
            } else {
                format!("This has {n} atoms. {name} work up to {}. Choose the {}, or switch off some of the parts.", count(most), if chem.units.iter().any(|u| is_chain(u.kind)) { "ribbon, the tube or the surface" } else { "surface" })
            });
        }
        let drawn: HashSet<u32> = plan.atoms.iter().copied().collect();
        plan.bonds = chem.bonds.iter().filter(|b| b.iter().all(|a| drawn.contains(a))).copied().collect();
        Ok(plan)
    }

    /// Turns it the way it was asked for. It is never mirrored: that would be another molecule.
    fn turn(&mut self, shown: &[u32], pose: &str, angle: f64) {
        let at = |a: usize| self.chem.atoms[a].at.as_dvec3();
        let middle = shown.iter().map(|a| at(*a as usize)).sum::<DVec3>() / shown.len() as f64;
        let mut turned = DMat3::IDENTITY;
        if pose != "file" {
            let mut m = [[0.0; 3]; 3];
            for a in shown {
                let d = (at(*a as usize) - middle).to_array();
                (0..9).for_each(|i| m[i / 3][i % 3] += d[i / 3] * d[i % 3]);
            }
            let axes = axes(m);
            // One end of an axis is as good as the other. The first atom that is not in the middle
            // decides, so that it does not jump.
            let sure = |d: DVec3| {
                let far = |a: &u32| (at(*a as usize) - middle).dot(d);
                let most = shown.iter().map(|a| far(a).abs()).fold(0.0, f64::max);
                if shown.iter().map(far).find(|v| v.abs() > most * 0.5).is_some_and(|v| v < 0.0) { -d } else { d }
            };
            let (long, next) = (sure(axes[0]), sure(axes[1]));
            turned = if pose == "lying" { DMat3::from_cols(long, next, long.cross(next)) } else { DMat3::from_cols(next, long.cross(next), long) }.transpose();
        }
        let turned = DMat3::from_rotation_z(angle.to_radians()) * turned;
        self.at = (0..self.chem.atoms.len()).map(|a| turned * (at(a) - middle)).collect();
    }

    fn chain_color(&self, unit: usize) -> u8 {
        let before = self.chem.units[..unit].iter().filter(|u| is_chain(u.kind)).count();
        CHAINS[before % CHAINS.len()]
    }
    fn atom_color(&self, a: u32) -> u8 {
        let atom = &self.chem.atoms[a as usize];
        let unit = self.chem.groups[atom.group as usize].unit as usize;
        match self.by {
            "one" => self.plain,
            // Small parts would only take away the colors of the chains.
            "chain" if is_chain(self.chem.units[unit].kind) => self.chain_color(unit),
            _ if atom.element == 6 => self.carbon,
            _ => element_color(atom.element),
        }
    }

    /// The middle lines of all chains, what is drawn beside them, and the rungs between them.
    fn trace(&mut self, shown: &[u32], on: &[bool], sides: bool) -> Result<(), String> {
        let chem = self.chem;
        let mut atoms: Vec<Vec<u32>> = vec![vec![]; chem.groups.len()];
        shown.iter().for_each(|a| atoms[chem.atoms[*a as usize].group as usize].push(*a));
        let named = |g: usize, names: &[&str]| names.iter().find_map(|n| atoms[g].iter().copied().find(|a| plain_name(&chem.atoms[*a as usize].name) == *n));
        let place = |a: u32| self.at[a as usize];
        let nucleic = |g: usize| chem.groups[g].sort == Sort::Nucleic;
        // The groups of each stretch, and where the line goes through them.
        let mut stretches: Vec<Vec<(usize, DVec3)>> = vec![];
        let mut gaps = 0;
        // True if it is too far from the one before.
        let follow = |stretches: &mut Vec<Vec<(usize, DVec3)>>, g: usize, p: DVec3| {
            let far = if nucleic(g) { 8.5 } else { 4.6 };
            match stretches.last_mut() {
                Some(s) if chem.groups[s[0].0].unit == chem.groups[g].unit && nucleic(s[0].0) == nucleic(g) => {
                    if s[s.len() - 1].1.distance(p) <= far {
                        s.push((g, p));
                        return false;
                    }
                    stretches.push(vec![(g, p)]);
                    true
                }
                _ => {
                    stretches.push(vec![(g, p)]);
                    false
                }
            }
        };
        for (g, group) in chem.groups.iter().enumerate() {
            let unit = group.unit as usize;
            if !on[unit] || !is_chain(chem.units[unit].kind) {
                continue;
            }
            // Fused to one with its neighbors, as where some proteins glow. The line goes through it,
            // and its atoms are drawn as well.
            let fused = ["CA1", "CA3", "C3"].map(|n| named(g, &[n]).filter(|a| chem.atoms[*a as usize].element == 6));
            if let (Sort::Other, [Some(a), Some(b), Some(_)], Some(_)) = (group.sort, fused, named(g, &["N1", "N"])) {
                gaps += follow(&mut stretches, g, place(a)) as usize;
                gaps += follow(&mut stretches, g, place(b)) as usize;
                continue;
            }
            let start = if nucleic(g) { named(g, &["P", "O5'", "C5'", "C4'", "C3'", "C1'"]) } else if group.sort == Sort::Amino || named(g, &["N"]).is_some() { named(g, &["CA"]) } else { None };
            let Some(p) = start.map(place) else { continue };
            gaps += follow(&mut stretches, g, p) as usize;
        }
        // One link alone has no direction. Its atoms are drawn instead.
        stretches.retain(|s| s.len() > 1);
        let all: usize = stretches.iter().map(Vec::len).sum();
        if all > MOST_LINKS {
            return Err(format!("The chains have {} links. Tubes and ribbons work up to {}. Choose the surface, or switch off some of the chains.", count(all), count(MOST_LINKS)));
        }
        self.gaps = gaps;
        let steps = if all > 4000 { 4 } else if all > 1500 { 6 } else { 8 };
        let ribbon = self.style == "ribbon";
        let mut anchors: HashMap<usize, DVec3> = HashMap::new();
        for s in &stretches {
            let g0 = s[0].0;
            let unit = chem.groups[g0].unit as usize;
            let color = if self.by == "chain" { self.chain_color(unit) } else { self.plain };
            let mut points: Vec<DVec3> = s.iter().map(|p| p.1).collect();
            let mut bands: Vec<Band> = vec![];
            if nucleic(g0) {
                let ends = named(s[s.len() - 1].0, &["O3'", "C3'"]).map(place).filter(|p| p.distance(points[points.len() - 1]) > 1.0);
                points.extend(ends);
                if ribbon {
                    // Flat on the cylinder around the helix, so the bases are straight behind it.
                    let inward = |g: usize| {
                        let base: Vec<DVec3> = atoms[g].iter().filter(|a| !plain_name(&chem.atoms[**a as usize].name).ends_with('\'') && !matches!(chem.atoms[**a as usize].name.as_str(), "P" | "OP1" | "OP2" | "OP3" | "O1P" | "O2P")).map(|a| place(*a)).collect();
                        (!base.is_empty()).then(|| base.iter().sum::<DVec3>() / base.len() as f64)
                    };
                    let ways: Vec<Option<DVec3>> = (0..points.len()).map(|i| Some(inward(s[i.min(s.len() - 1)].0)? - points[i])).collect();
                    if let Some(any) = ways.iter().flatten().next() {
                        let mut last = *any;
                        let ups: Vec<DVec3> = ways.iter().map(|w| { last = w.unwrap_or(last).normalize_or(DVec3::Z); last }).collect();
                        let across: Vec<DVec3> = (0..points.len()).map(|i| (points[(i + 1).min(points.len() - 1)] - points[i.saturating_sub(1)]).cross(ups[i])).collect();
                        bands.push(Band { from: 0, to: points.len() - 1, fold: None, sides: soft(aligned(across), 2) });
                    }
                }
            } else {
                if ribbon {
                    // Runs of the whole file, cut to this stretch.
                    let mut taken = vec![false; s.len()];
                    for r in &chem.runs {
                        if (r.to as usize) < g0 || r.from as usize > s[s.len() - 1].0 {
                            continue;
                        }
                        let from = s.partition_point(|p| p.0 < r.from as usize);
                        let to = s.partition_point(|p| p.0 <= r.to as usize);
                        // Files may give the same strand once for each sheet.
                        let Some(from) = (from..to).find(|i| !taken[*i]) else { continue };
                        let to = (from..to).find(|i| taken[*i]).unwrap_or(to) - 1;
                        if to < from + if r.fold == Fold::Helix { 3 } else { 2 } {
                            continue;
                        }
                        taken[from..=to].fill(true);
                        bands.push(Band { from, to, fold: Some(r.fold), sides: vec![] });
                    }
                    bands.sort_by_key(|b| b.from);
                }
                let raw = points.clone();
                let near = |p: &[DVec3], i: usize| if i == 0 || i + 1 == p.len() { p[i] } else { (p[i - 1] + p[i] * 2.0 + p[i + 1]) / 4.0 };
                let in_band = |i: usize, fold: Fold| bands.iter().any(|b| b.fold == Some(fold) && (b.from..=b.to).contains(&i));
                // A strand goes up and down from link to link. The band lies in the middle of that.
                points = (0..raw.len()).map(|i| if ribbon && !in_band(i, Fold::Helix) { near(&raw, i) } else { raw[i] }).collect();
                for _ in 0..2 {
                    points = (0..raw.len()).map(|i| if in_band(i, Fold::Strand) { near(&points, i) } else { points[i] }).collect();
                }
                for b in &mut bands {
                    b.sides = if b.fold == Some(Fold::Helix) {
                        // The way the line bends points to the axis, and two such ways give its direction.
                        let bend = |i: usize| { let i = i.clamp(1, raw.len() - 2); raw[i - 1] - raw[i] * 2.0 + raw[i + 1] };
                        let own = (b.from.max(1)..b.to.min(raw.len() - 2)).map(|i| bend(i).cross(bend(i + 1)).normalize_or_zero()).collect::<Vec<_>>();
                        (b.from..=b.to).map(|i| {
                            let near = |j: usize| (j + b.from.max(1)).abs_diff(i) <= 3;
                            own.iter().enumerate().filter(|(j, _)| near(*j)).map(|o| *o.1).sum::<DVec3>()
                        }).collect()
                    } else {
                        // The oxygens of a sheet point along it, by turns to one side and the other.
                        let across = |i: usize| {
                            let way = (raw[(i + 1).min(raw.len() - 1)] - raw[i.saturating_sub(1)]).normalize_or_zero();
                            let oxygen = named(s[i].0, &["O"]).zip(named(s[i].0, &["C"])).map(|(o, c)| place(o) - place(c));
                            let bend = { let i = i.clamp(1, raw.len() - 2); raw[i - 1] - raw[i] * 2.0 + raw[i + 1] };
                            oxygen.map_or(way.cross(bend), |o| o.reject_from_normalized(way)).normalize_or_zero()
                        };
                        let list = aligned((b.from..=b.to).map(across).collect());
                        soft(list, 3)
                    };
                    // Short helices may be bent, and the band should not twist where they are.
                    b.sides = soft(aligned(std::mem::take(&mut b.sides)), if b.fold == Some(Fold::Helix) { 4 } else { 0 });
                }
            }
            // Where a helix is half way between two links. A curve through the links alone has corners.
            let arc = |i: usize| {
                let whole = ribbon && !nucleic(g0) && bands.iter().any(|b| b.fold == Some(Fold::Helix) && b.from <= i && i < b.to) && i > 0 && i + 2 < points.len();
                let bend = |i: usize| points[i - 1] - points[i] * 2.0 + points[i + 1];
                whole.then(|| (points[i] + points[i + 1]) / 2.0 - (bend(i) + bend(i + 1)) * 0.1183)
            };
            let curve = Curve::new(&points, arc);
            let mut holds = vec![];
            for (i, (g, _)) in s.iter().enumerate().filter(|(_, p)| nucleic(g0) || chem.groups[p.0].sort == Sort::Amino || named(p.0, &["CA"]).is_some()) {
                // The sugar is half way to the next link.
                let u = if nucleic(*g) && i + 1 < points.len() { i as f64 + 0.5 } else { i as f64 };
                holds.push(curve.at(u).0);
                anchors.insert(*g, curve.at(u).0);
            }
            let (spots, cuts) = curve.spots(&bands, steps);
            self.lines.push(Line { spots, cuts, color, nucleic: nucleic(g0), holds });
        }

        // Whatever is not on a line is drawn with its atoms, and so are side chains that hold something.
        let group = |a: u32| chem.atoms[a as usize].group as usize;
        let is_core = |a: u32| {
            let n = &chem.atoms[a as usize].name;
            nucleic(group(a)) || matches!(n.as_str(), "N" | "C" | "O" | "OXT")
        };
        let mut with: HashSet<usize> = if sides { anchors.keys().copied().filter(|g| !nucleic(*g)).collect() } else { HashSet::new() };
        for [a, b] in &chem.bonds {
            for (a, b) in [(*a, *b), (*b, *a)] {
                if !anchors.contains_key(&group(a)) && anchors.contains_key(&group(b)) && !is_core(b) && on[chem.groups[group(a)].unit as usize] {
                    with.insert(group(b));
                }
            }
        }
        let drawn: Vec<u32> = shown.iter().copied().filter(|a| !anchors.contains_key(&group(*a)) || with.contains(&group(*a)) && !is_core(*a)).collect();
        let set: HashSet<u32> = drawn.iter().copied().collect();
        let mut links = vec![];
        let back = |a: u32| if self.by == "chain" { self.chain_color(chem.groups[group(a)].unit as usize) } else { self.plain };
        for a in drawn.iter().filter(|a| anchors.contains_key(&group(**a)) && chem.atoms[**a as usize].name == "CA") {
            links.push(([place(*a), anchors[&group(*a)]], [self.atom_color(*a); 2], false));
        }
        for [a, b] in &chem.bonds {
            for (a, b) in [(*a, *b), (*b, *a)] {
                if set.contains(&a) && !set.contains(&b) && group(a) != group(b) && on[chem.groups[group(b)].unit as usize] && let Some(p) = anchors.get(&group(b)) {
                    links.push(([place(a), *p], [self.atom_color(a), back(b)], false));
                }
            }
        }

        // The rungs.
        let base_color = |g: usize| match self.by {
            "one" => self.plain,
            "chain" => self.chain_color(chem.groups[g].unit as usize),
            _ => match chem.groups[g].name.chars().last() {
                Some('A') => 4,
                Some('T' | 'U') => 1,
                Some('G') => 2,
                Some('C') => 3,
                _ => 0,
            },
        };
        let mut paired = HashSet::new();
        for [a, b] in chem.rungs.iter().map(|r| r.map(|g| g as usize)) {
            if let (Some(p), Some(q)) = (anchors.get(&a), anchors.get(&b)) && paired.insert(a) & paired.insert(b) {
                links.push(([*p, *q], [base_color(a), base_color(b)], true));
            }
        }
        for (g, p) in anchors.iter().filter(|(g, _)| nucleic(**g) && !paired.contains(*g)) {
            let tip = if named(*g, &["N9"]).is_some() { named(*g, &["N1"]) } else { named(*g, &["N3"]) };
            if let Some(t) = tip {
                links.push(([*p, place(t)], [base_color(*g); 2], true));
            }
        }
        // The map above has no order, but the same molecule should always give the same body.
        links.sort_by(|a, b| a.0[0].to_array().partial_cmp(&b.0[0].to_array()).unwrap_or(std::cmp::Ordering::Equal));
        self.links = links;
        self.atoms = drawn;
        Ok(())
    }

    fn stick_radius(&self, scale: f64) -> f64 {
        (if self.style == "sticks" { 0.25 } else { 0.17 } * scale * self.stick).max(self.least / 2.0)
    }
    fn rung_radius(&self, scale: f64) -> f64 {
        (0.5 * scale * self.stick).max(self.least / 2.0)
    }
    /// Half the width and half the thickness of a chain at one of its spots.
    fn section(&self, line: &Line, s: &Spot, scale: f64) -> [f64; 2] {
        let floor = self.least / 2.0;
        if self.style == "tube" {
            return [(if line.nucleic { 1.2 } else { 0.9 } * scale * self.tube).max(floor); 2];
        }
        let round = (0.45 * scale * self.tube).max(floor);
        // A little more, as the straight pieces of a bent band are closer to each other.
        let thick = (if line.nucleic { 0.6 } else { 0.42 } * scale * self.tube).max(floor) * 1.03;
        let wide = (if line.nucleic { 2.0 } else { 1.6 } * scale * self.wide).max(thick);
        let wide = round + (wide - round) * s.wide;
        let half = round + (thick - round) * s.band;
        [(round + (wide - round) * s.band).min(s.most * scale).max(half), half]
    }

    /// Everything as simple shapes in mm, and places that are surely inside of them.
    fn shapes(&self, scale: f64) -> (Vec<Shape<'_>>, Vec<(DVec3, f64)>) {
        let mut out = vec![];
        let mut cores = vec![];
        let r = self.stick_radius(scale);
        let bonded: HashSet<u32> = self.bonds.iter().flatten().copied().collect();
        let open = self.style != "spheres";
        for a in &self.atoms {
            let own = reach(self.chem.atoms[*a as usize].element) * scale;
            let chain = !self.lines.is_empty() && self.chem.groups[self.chem.atoms[*a as usize].group as usize].sort != Sort::Other;
            let ball = match self.style {
                // Side chains are only sticks, and their first atom hides in the band.
                "tube" | "ribbon" if chain => r * if self.chem.atoms[*a as usize].name == "CA" { 0.95 } else { 1.04 },
                "spheres" => own.max(self.least / 2.0),
                "sticks" if bonded.contains(a) => r * 1.04,
                _ => (0.26 * own * self.ball).max(r * 1.4),
            };
            let at = self.at[*a as usize] * scale;
            cores.push((at, ball));
            out.push(Shape::Ball { at, r: ball, color: self.atom_color(*a) });
        }
        if open {
            out.extend(self.bonds.iter().map(|b| Shape::Stick { ends: b.map(|a| self.at[a as usize] * scale), r, colors: b.map(|a| self.atom_color(a)) }));
        }
        for (ends, colors, rung) in &self.links {
            let r = if *rung { self.rung_radius(scale) } else { r };
            let ends = ends.map(|p| p * scale);
            out.push(Shape::Stick { ends, r, colors: *colors });
            // Both may end in the open.
            out.push(Shape::Ball { at: ends[1], r: r * 1.03, color: colors[1] });
            cores.extend((0..=6).map(|i| (ends[0].lerp(ends[1], i as f64 / 6.0), r)));
        }
        for line in &self.lines {
            let sections: Vec<[f64; 2]> = line.spots.iter().map(|s| self.section(line, s, scale)).collect();
            for (i, from) in line.cuts.iter().enumerate() {
                let to = line.cuts.get(i + 1).copied().unwrap_or(line.spots.len() - 1);
                if *from < to {
                    out.push(Shape::Sweep { spots: &line.spots[*from..=to], sections: sections[*from..=to].to_vec(), scale, color: line.color });
                }
            }
            // A flat end stays flat.
            for i in [0, line.spots.len() - 1].into_iter().filter(|i| line.spots[*i].band < 0.5) {
                out.push(Shape::Ball { at: line.spots[i].at * scale, r: sections[i][1] * 1.02, color: line.color });
            }
            cores.extend(line.spots.iter().zip(&sections).step_by(2).map(|(s, w)| (s.at * scale, w[1])));
        }
        (out, cores)
    }

    /// Sticks for the places where parts that nothing holds together only graze each other.
    /// There the neck would be thinner than anything may be. They stay inside of both parts.
    fn necks(&self, shapes: &[Shape], scale: f64) -> Vec<Shape<'static>> {
        // Whatever ends at the same place belongs together.
        let mut ids: HashMap<[u64; 3], u32> = HashMap::new();
        let mut up: Vec<u32> = vec![];
        let mut same = |a: DVec3, b: DVec3| {
            let [a, b] = [a, b].map(|p| {
                let id = *ids.entry((p + 0.0).to_array().map(f64::to_bits)).or_insert(up.len() as u32);
                if id as usize == up.len() {
                    up.push(id);
                }
                top(&mut up, id)
            });
            up[b as usize] = a;
            a
        };
        self.bonds.iter().for_each(|b| _ = same(self.at[b[0] as usize] * scale, self.at[b[1] as usize] * scale));
        for line in &self.lines {
            line.holds.iter().for_each(|p| _ = same(line.spots[0].at * scale, *p * scale));
        }
        let own: Vec<u32> = shapes.iter().map(|s| same(s.ends()[0], s.ends()[1])).collect();
        let own: Vec<u32> = own.into_iter().map(|i| top(&mut up, i)).collect();
        let mut sizes: BTreeMap<u32, usize> = BTreeMap::new();
        own.iter().for_each(|o| *sizes.entry(*o).or_default() += 1);
        if sizes.len() < 2 {
            return vec![];
        }
        // Each contact has a side that is not in the largest part.
        let main = sizes.into_iter().max_by_key(|s| s.1).map_or(0, |s| s.0);

        let kit = Kit::new(shapes.len());
        let bones: Vec<Vec<Bone>> = shapes.par_iter().map(|s| s.bones(&kit)).collect();
        let all: Vec<(usize, &Bone)> = bones.iter().enumerate().flat_map(|(i, b)| b.iter().map(move |b| (i, b))).collect();
        let most = |of: fn(&Bone) -> f64| all.iter().map(|b| of(b.1)).fold(0.0, f64::max);
        let far = most(|b| b.outer) * 2.0 + most(|b| b.ends[0].distance(b.ends[1]));
        let middle = |b: &Bone| ((b.ends[0] + b.ends[1]) / 2.0).as_vec3();
        let grid = Grid::new(far as f32 * 1.001, all.iter().enumerate().map(|(i, b)| (i as u32, middle(b.1))));
        // For each two shapes the best contact: how wide its neck is, where, and the places inside.
        let mut found: Vec<(f64, DVec3, [DVec3; 2], [usize; 2])> = shapes.par_iter().enumerate().filter(|(i, _)| own[*i] != main).flat_map_iter(|(i, _)| {
            let mut best: BTreeMap<usize, (f64, DVec3, [DVec3; 2])> = BTreeMap::new();
            for a in &bones[i] {
                for (j, b) in grid.near(middle(a)).map(|k| all[k as usize]) {
                    if own[i] == own[j] || (own[j] != main && j < i) {
                        continue;
                    }
                    let [p, q] = closest(a.ends, b.ends);
                    let d = p.distance(q);
                    if d >= a.outer + b.outer {
                        continue;
                    }
                    // Where the two skins meet, seen from the first. Outside of that one is deep in the other.
                    let x = (d * d + a.r * a.r - b.r * b.r) / (2.0 * d);
                    let neck = if x > 0.0 && x < d { 2.0 * (a.r * a.r - x * x).max(0.0).sqrt() } else { (2.0 * a.r.min(b.r)).max(self.least) };
                    if best.get(&j).is_none_or(|b| neck > b.0) {
                        best.insert(j, (neck, if x > 0.0 && x < d { p.lerp(q, x / d) } else { p }, [p, q]));
                    }
                }
            }
            best.into_iter().map(move |(j, (neck, at, ends))| (neck, at, ends, [i, j]))
        }).collect();
        found.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.3.cmp(&b.3)));
        // The sound ones come first. What lies within a sound one needs nothing.
        let mut sound: HashMap<[u32; 2], Vec<(DVec3, f64)>> = HashMap::new();
        let mut out = vec![];
        for (neck, at, ends, of) in found {
            let mut two = of.map(|i| own[i]);
            two.sort_unstable();
            let list = sound.entry(two).or_default();
            if list.iter().any(|(p, r)| p.distance_squared(at) < r * r) {
                continue;
            }
            list.push((at, neck.max(self.least) / 2.0));
            if neck < self.least * 0.99 {
                out.push(Shape::Stick { ends, r: self.least / 2.0, colors: [0, 1].map(|k| shapes[of[k]].color(ends[k])) });
            }
        }
        out
    }

    /// Says so if parts that should be apart run into each other, and what would help.
    fn melted(&self, scale: f64) -> Option<String> {
        // How far apart things are in angstrom, and how thick they are in mm.
        let (what, apart, thick): (_, _, Box<dyn Fn(f64) -> f64>) = match self.style {
            "balls" | "sticks" if !self.bonds.is_empty() => {
                let mut long: Vec<f64> = self.bonds.iter().map(|b| self.at[b[0] as usize].distance(self.at[b[1] as usize])).collect();
                long.sort_by(f64::total_cmp);
                ("Neighboring atoms", long[long.len() / 2] * 0.72, Box::new(|scale| self.stick_radius(scale) * 2.0))
            }
            _ if self.links.iter().any(|l| l.2) => ("The rungs", 3.3, Box::new(|scale| self.rung_radius(scale) * 2.0 + 0.2)),
            "tube" | "ribbon" if !self.lines.is_empty() => {
                let most = |scale| self.lines.iter().flat_map(|l| l.spots.iter().filter(|s| s.wide <= 1.0).map(move |s| self.section(l, s, scale)[0])).fold(0.0, f64::max);
                ("The turns of a helix", 5.0, Box::new(move |scale| most(scale) * 2.0 + 0.1))
            }
            _ => return None,
        };
        if apart * scale >= thick(scale) {
            return None;
        }
        // Whether a larger one would help, or it is only drawn too thick. What is set thick grows with it.
        let floor = self.least + 0.2;
        let fits = |size: f64| { let s = scale * size / self.size; apart * s >= thick(s).max(floor) };
        Some(if thick(scale) > floor * 1.05 || !fits(1e6) {
            format!("{what} run into each other. Make the parts thinner{}.", if self.style == "ribbon" { " or the ribbon narrower" } else { "" })
        } else {
            let larger = (1..=60).map(|i| i as f64 * 5.0).find(|size| fits(*size)).map_or("Choose".into(), |size| format!("Make it at least {size} mm long, allow thinner parts, or choose"));
            format!("{what} run into each other at this size. {larger} the surface{}.", if matches!(self.style, "balls" | "sticks") && self.chem.units.iter().any(|u| is_chain(u.kind)) { " or the ribbon" } else { "" })
        })
    }
}

/// Old files write a star for the dash in names of sugar atoms.
fn plain_name(name: &str) -> std::borrow::Cow<'_, str> {
    if name.contains('*') { name.replace('*', "'").into() } else { name.into() }
}

/// The three directions in which something is spread, the longest first.
fn axes(mut m: [[f64; 3]; 3]) -> [DVec3; 3] {
    let mut v = DMat3::IDENTITY.to_cols_array_2d();
    for _ in 0..30 {
        for (p, q) in [(0, 1), (0, 2), (1, 2)] {
            if m[p][q].abs() < 1e-12 * (m[0][0] + m[1][1] + m[2][2]).max(1e-300) {
                continue;
            }
            let t = (m[q][q] - m[p][p]) / (2.0 * m[p][q]);
            let t = if t < 0.0 { -1.0 } else { 1.0 } / (t.abs() + (t * t + 1.0).sqrt());
            let c = 1.0 / (t * t + 1.0).sqrt();
            let s = t * c;
            for row in &mut m {
                (row[p], row[q]) = (c * row[p] - s * row[q], s * row[p] + c * row[q]);
            }
            for k in 0..3 {
                (m[p][k], m[q][k]) = (c * m[p][k] - s * m[q][k], s * m[p][k] + c * m[q][k]);
            }
            let (a, b) = (DVec3::from(v[p]), DVec3::from(v[q]));
            (v[p], v[q]) = ((a * c - b * s).to_array(), (a * s + b * c).to_array());
        }
    }
    let mut order = [0, 1, 2];
    order.sort_by(|a, b| m[*b][*b].total_cmp(&m[*a][*a]));
    order.map(|i| DVec3::from(v[i]).normalize_or(DVec3::AXES[i]))
}

// ---- Lines through chains ----

/// Links from..=to that are drawn flat.
struct Band {
    from: usize,
    to: usize,
    /// Nothing for DNA, which is flat from end to end.
    fold: Option<Fold>,
    /// Across the band, for each link.
    sides: Vec<DVec3>,
}

/// The same directions, none of them turned around against the one before.
fn aligned(mut list: Vec<DVec3>) -> Vec<DVec3> {
    for i in 1..list.len() {
        if list[i].dot(list[i - 1]) < 0.0 {
            list[i] = -list[i];
        }
        if list[i].length_squared() < 1e-12 {
            list[i] = list[i - 1];
        }
    }
    list
}
fn soft(mut list: Vec<DVec3>, times: usize) -> Vec<DVec3> {
    list.iter_mut().for_each(|v| *v = v.normalize_or_zero());
    for _ in 0..times {
        let at = |i: usize| list[i.min(list.len() - 1)];
        list = (0..list.len()).map(|i| (at(i.saturating_sub(1)) + at(i) * 2.0 + at(i + 1)).normalize_or_zero()).collect();
    }
    list
}

/// A curve through points without any corner, not even in how it bends.
struct Curve {
    /// Two for each link.
    pull: Vec<DVec3>,
}
impl Curve {
    /// `half` gives the place after a point, half way to the next, where that is known better.
    fn new(points: &[DVec3], half: impl Fn(usize) -> Option<DVec3>) -> Self {
        let rough = Self { pull: Self::pulls(points) };
        let all: Vec<DVec3> = (0..points.len() * 2 - 1).map(|i| if i % 2 == 0 { points[i / 2] } else { half(i / 2).unwrap_or_else(|| rough.along(i as f64 / 2.0).0) }).collect();
        Self { pull: Self::pulls(&all) }
    }
    fn pulls(points: &[DVec3]) -> Vec<DVec3> {
        // pull[i-1] + 4 pull[i] + pull[i+1] = 6 points[i], with straight ends.
        let n = points.len();
        let mut pull = points.to_vec();
        let mut c = vec![0.0; n];
        for i in 1..n.saturating_sub(1) {
            let m = 4.0 - c[i - 1];
            c[i] = 1.0 / m;
            pull[i] = (points[i] * 6.0 - pull[i - 1]) / m;
        }
        for i in (1..n.saturating_sub(1)).rev() {
            let next = pull[i + 1];
            pull[i] -= next * c[i];
        }
        pull
    }
    /// The place and the direction at u, which counts the links.
    fn at(&self, u: f64) -> (DVec3, DVec3) {
        self.along(u * 2.0)
    }
    fn along(&self, u: f64) -> (DVec3, DVec3) {
        let n = self.pull.len();
        let i = (u.floor().max(0.0) as usize).min(n.saturating_sub(2));
        let f = u - i as f64;
        let p = |k: isize| {
            let k = i as isize + k;
            if k < 0 { self.pull[0] * 2.0 - self.pull[1] } else if k as usize >= n { self.pull[n - 1] * 2.0 - self.pull[n - 2] } else { self.pull[k as usize] }
        };
        let (a, b, c, d) = (p(-1), p(0), p(1), p(2));
        let e = 1.0 - f;
        let at = (a * e.powi(3) + b * (3.0 * f.powi(3) - 6.0 * f * f + 4.0) + c * (3.0 * e.powi(3) - 6.0 * e * e + 4.0) + d * f.powi(3)) / 6.0;
        let way = (d - a) * f * f / 2.0 + (b - c) * 1.5 * f * f + (a - b * 2.0 + c) * f + (c - a) / 2.0;
        (at, way.normalize_or(DVec3::Z))
    }

    fn spots(&self, bands: &[Band], steps: usize) -> (Vec<Spot>, Vec<usize>) {
        let last = self.pull.len() / 2;
        // At the end of the whole line there is no room to reach over.
        let end = |b: &Band| (b.to as f64 + OVER).min(last as f64);
        /// How far a band reaches over its last links, and how long it takes to get wide.
        const OVER: f64 = 0.45;
        const GROW: f64 = 0.8;
        const ARROW: f64 = 1.5;
        let mut us: Vec<f64> = (0..=last * steps).map(|i| i as f64 / steps as f64).collect();
        let base = |b: &Band| end(b) - ARROW;
        for b in bands.iter().filter(|b| b.fold == Some(Fold::Strand)) {
            // The back of the arrow is steep.
            let at = base(b);
            us.retain(|u| (u - at).abs() > 0.06);
            us.extend([at - 0.02, at + 0.02]);
        }
        us.sort_by(f64::total_cmp);
        let mut spots = vec![];
        let mut fixed = vec![];
        for u in &us {
            let (at, way) = self.at(*u);
            let ease = |x: f64| { let x = x.clamp(0.0, 1.0); x * x * (3.0 - 2.0 * x) };
            let mut spot = Spot { at, side: DVec3::ZERO, up: way, band: 0.0, wide: 1.0, most: f64::MAX };
            let own = bands.iter().find(|b| b.fold.is_none() || (b.from as f64 - OVER..=end(b)).contains(u));
            if let Some(b) = own {
                let x = (u - b.from as f64).clamp(0.0, (b.to - b.from) as f64);
                let i = (x as usize).min(b.sides.len().saturating_sub(2));
                let next = b.sides[(i + 1).min(b.sides.len() - 1)];
                let side = b.sides[i].lerp(next, ease(x - i as f64)).reject_from_normalized(way);
                spot.band = match b.fold {
                    None => 1.0,
                    // The end of a chain is no reason to get narrow.
                    _ if b.from == 0 => 1.0,
                    _ => ease((u - b.from as f64 + OVER) / GROW),
                };
                // Where the line runs along that way it says nothing, and a narrow end may turn.
                if side.length() > 0.45 && spot.band >= 0.5 {
                    spot.side = side.normalize();
                }
                match b.fold {
                    Some(Fold::Helix) if b.to < last => spot.band *= ease((b.to as f64 + OVER - u) / GROW),
                    Some(Fold::Strand) if *u > base(b) => spot.wide = 1.75 * ((end(b) - u) / ARROW).clamp(0.0, 1.0),
                    _ => {}
                }
            }
            fixed.push(spot.side != DVec3::ZERO);
            spots.push(spot);
        }
        // Round parts turn with the line, and as little as they can to meet the next band.
        let mut from = None;
        for i in 0..spots.len() {
            let way = spots[i].up;
            let before = if i == 0 { way.any_orthonormal_vector() } else { spots[i - 1].side };
            let moved = before.reject_from_normalized(way).normalize_or(way.any_orthonormal_vector());
            if !fixed[i] {
                spots[i].side = moved;
                continue;
            }
            if spots[i].side.dot(moved) < 0.0 {
                spots[i].side = -spots[i].side;
            }
            if i > 0 && !fixed[i - 1] {
                let angle = moved.cross(spots[i].side).dot(way).atan2(moved.dot(spots[i].side));
                let start = from.map_or(0, |f: usize| f + 1);
                for (j, spot) in spots.iter_mut().enumerate().take(i).skip(start) {
                    let part = from.map_or(1.0, |f| (j - f) as f64 / (i - f) as f64);
                    let (sin, cos) = (angle * part).sin_cos();
                    spot.side = spot.side * cos + spot.up.cross(spot.side) * sin;
                }
            }
            from = Some(i);
        }
        // What is left of sudden turns is spread out.
        for _ in 0..steps * 3 {
            let old: Vec<DVec3> = spots.iter().map(|s| s.side).collect();
            for i in 1..spots.len() - 1 {
                spots[i].side = (old[i - 1] + old[i] * 2.0 + old[i + 1]).reject_from_normalized(spots[i].up).normalize_or(old[i]);
            }
        }
        for i in 1..spots.len() - 1 {
            let (a, b) = (&spots[i - 1], &spots[i + 1]);
            let bend = (b.up - a.up).dot(spots[i].side).abs() / a.at.distance(b.at).max(1e-6);
            spots[i].most = 0.8 / bend.max(1e-6);
        }
        // It gets narrow and wide again bit by bit.
        for i in 1..spots.len() {
            spots[i].most = spots[i].most.min(spots[i - 1].most + 2.5 * (us[i] - us[i - 1]));
        }
        for i in (0..spots.len() - 1).rev() {
            spots[i].most = spots[i].most.min(spots[i + 1].most + 2.5 * (us[i + 1] - us[i]));
        }
        spots.iter_mut().for_each(|s| s.up = s.up.cross(s.side));
        let mut cuts = vec![0];
        for (i, u) in us.iter().enumerate().skip(1) {
            if u.floor() > us[cuts[cuts.len() - 1]].floor() && i + 1 < us.len() {
                cuts.push(i);
            }
        }
        (spots, cuts)
    }
}

// ---- Simple shapes ----

enum Shape<'a> {
    Ball { at: DVec3, r: f64, color: u8 },
    /// Each half has a color of its own.
    Stick { ends: [DVec3; 2], r: f64, colors: [u8; 2] },
    Sweep { spots: &'a [Spot], sections: Vec<[f64; 2]>, scale: f64, color: u8 },
}

/// Points around a flat or round section. Corners stand out a little, so that
/// its sides are not closer to each other than they should be. The flat sides
/// have two more points each, as a band that winds is not flat from edge to edge.
const AROUND: usize = ROUND + 4;
const ROUND: usize = 16;
fn ring(s: &Spot, [wide, thick]: [f64; 2], scale: f64) -> [DVec3; AROUND] {
    let r = thick / (PI / ROUND as f64).cos();
    let corner = |i: usize| {
        let (sin, cos) = ((i as f64 + 0.5) / ROUND as f64 * TAU).sin_cos();
        s.at * scale + s.side * (r * cos + (wide - thick).max(0.0) * cos.signum()) + s.up * r * sin
    };
    const HALF: usize = AROUND / 2;
    const LAST: usize = ROUND / 4;
    std::array::from_fn(|i| {
        let (half, i) = (i / HALF * ROUND / 2, i % HALF);
        match i {
            0..LAST => corner(half + i),
            LAST | 5 => corner(half + LAST - 1).lerp(corner(half + LAST), (i + 1 - LAST) as f64 / 3.0),
            _ => corner(half + i - 2),
        }
    })
}

/// A straight line inside a shape, and how far the shape reaches around it.
struct Bone {
    ends: [DVec3; 2],
    r: f64,
    /// With the corners, which stand out a little.
    outer: f64,
}
/// The places where two straight lines are closest to each other.
fn closest([a, b]: [DVec3; 2], [c, d]: [DVec3; 2]) -> [DVec3; 2] {
    let (u, v, w) = (b - a, d - c, a - c);
    let (uu, vv, uv) = (u.dot(u), v.dot(v), u.dot(v));
    let part = |x: f64, of: f64| if of > 0.0 { (x / of).clamp(0.0, 1.0) } else { 0.0 };
    let cross = uu * vv - uv * uv;
    let s = part(uv * v.dot(w) - vv * u.dot(w), if cross > 1e-12 * uu * vv { cross } else { 0.0 });
    let t = part(uv * s + v.dot(w), vv);
    [a + u * part(uv * t - u.dot(w), uu), c + v * t]
}

impl Shape<'_> {
    /// The places at which others hold on to it.
    fn ends(&self) -> [DVec3; 2] {
        match self {
            Shape::Ball { at, .. } => [*at; 2],
            Shape::Stick { ends, .. } => *ends,
            Shape::Sweep { spots, scale, .. } => [spots[0].at * *scale, spots[spots.len() - 1].at * *scale],
        }
    }
    fn color(&self, at: DVec3) -> u8 {
        match self {
            Shape::Ball { color, .. } | Shape::Sweep { color, .. } => *color,
            Shape::Stick { ends, colors, .. } => colors[(at.distance(ends[1]) < at.distance(ends[0])) as usize],
        }
    }
    fn bones(&self, kit: &Kit) -> Vec<Bone> {
        match self {
            Shape::Ball { at, r, .. } => vec![Bone { ends: [*at; 2], r: *r, outer: r / flat_of_ball(kit.corners(*r)) }],
            Shape::Stick { ends: [a, b], r, .. } => {
                // Short ones, as only close ones are compared.
                let n = (a.distance(*b) / (r * 4.0)).ceil().clamp(1.0, 100.0);
                let outer = r / (PI / kit.corners(*r) as f64).cos();
                (0..n as usize).map(|i| Bone { ends: [i, i + 1].map(|i| a.lerp(*b, i as f64 / n)), r: *r, outer }).collect()
            }
            Shape::Sweep { spots, sections, scale, .. } => {
                // Several side by side make up a band.
                let half = |[wide, thick]: [f64; 2]| (wide - thick).max(0.0);
                spots.windows(2).zip(sections.windows(2)).flat_map(|(s, w)| {
                    let r = w[0][1].min(w[1][1]);
                    let n = (half(w[0]).max(half(w[1])) * 2.0 / r).ceil() as usize;
                    (0..=n).map(move |i| {
                        let part = if n == 0 { 0.0 } else { i as f64 / n as f64 * 2.0 - 1.0 };
                        Bone { ends: [0, 1].map(|k| s[k].at * *scale + s[k].side * (half(w[k]) * part)), r, outer: r / (PI / ROUND as f64).cos() }
                    })
                }).collect()
            }
        }
    }
    fn middle(&self) -> DVec3 {
        match self {
            Shape::Ball { at, .. } => *at,
            Shape::Stick { ends, .. } => (ends[0] + ends[1]) / 2.0,
            Shape::Sweep { spots, scale, .. } => spots[spots.len() / 2].at * *scale,
        }
    }
    fn bounds(&self, kit: &Kit) -> [DVec3; 2] {
        match self {
            Shape::Ball { at, r, .. } => {
                let r = DVec3::splat(r / flat_of_ball(kit.corners(*r)));
                [*at - r, *at + r]
            }
            Shape::Stick { ends: [a, b], r, .. } => {
                let d = (*b - *a).normalize_or(DVec3::Z);
                let out = (DVec3::ONE - d * d).max(DVec3::ZERO).map(f64::sqrt) * *r;
                [a.min(*b) - out, a.max(*b) + out]
            }
            Shape::Sweep { spots, sections, scale, .. } => {
                let all = spots.iter().zip(sections).flat_map(|(s, w)| ring(s, *w, *scale));
                all.fold([DVec3::INFINITY, DVec3::NEG_INFINITY], |[l, h], p| [l.min(p), h.max(p)])
            }
        }
    }
}

/// Balls and sticks are made once for each color, and then only moved.
struct Kit {
    most: usize,
}
impl Kit {
    fn new(shapes: usize) -> Self {
        Self { most: match shapes { 0..400 => 48, 400..1500 => 32, 1500..4000 => 20, _ => 16 } }
    }
    /// How many corners go around something of this radius.
    fn corners(&self, r: f64) -> usize {
        ((r * TAU / 0.25 / 4.0).ceil() as usize * 4).clamp(16, self.most)
    }

    fn make(&self, shapes: &[Shape]) -> Result<Vec<Manifold>, String> {
        let mut balls: HashMap<(usize, u8), (Manifold, f64)> = HashMap::new();
        let mut sticks: HashMap<(usize, [u8; 2]), Manifold> = HashMap::new();
        for s in shapes {
            match s {
                Shape::Ball { r, color, .. } => _ = balls.entry((self.corners(*r), *color)).or_insert_with_key(|(n, c)| (tinted(Manifold::sphere(1.0, *n as i32), *c), flat_of_ball(*n))),
                Shape::Stick { r, colors, .. } => {
                    let key = (self.corners(*r), *colors);
                    if let std::collections::hash_map::Entry::Vacant(e) = sticks.entry(key) {
                        e.insert(unit_stick(key.0, key.1)?);
                    }
                }
                _ => {}
            }
        }
        shapes.par_iter().filter_map(|s| match s {
            Shape::Ball { at, r, color } => {
                let (ball, flat) = &balls[&(self.corners(*r), *color)];
                let r = r / flat;
                Some(Ok(ball.transform(&[r, 0.0, 0.0, 0.0, r, 0.0, 0.0, 0.0, r, at.x, at.y, at.z])))
            }
            Shape::Stick { ends: [a, b], r, colors } => {
                let long = a.distance(*b);
                if long < 1e-6 {
                    return None;
                }
                let d = (*b - *a) / long;
                let x = d.any_orthonormal_vector() * *r;
                let (y, z) = (d.cross(x), d * long);
                Some(Ok(sticks[&(self.corners(*r), *colors)].transform(&[x.x, x.y, x.z, y.x, y.y, y.z, z.x, z.y, z.z, a.x, a.y, a.z])))
            }
            Shape::Sweep { spots, sections, scale, color } => Some(sweep(spots, sections, *scale, *color)),
        }).collect()
    }
}

/// Everything that is joined with others needs a color first, or it would turn black.
fn tinted(m: Manifold, c: u8) -> Manifold {
    let c = color::rgba(c);
    m.set_properties(3, |new, _, _| (0..3).for_each(|k| new[k] = c[k] as f64))
}
/// How far the flat places of a ball with corners at 1 are from its middle.
fn flat_of_ball(corners: usize) -> f64 {
    static FLAT: LazyLock<Vec<f64>> = LazyLock::new(|| (0..=12).map(|n| {
        let (v, w, t) = Manifold::sphere(1.0, n.max(1) * 4).to_mesh_f64();
        let p = |i: u64| DVec3::from_slice(&v[i as usize * w..]);
        t.chunks_exact(3).map(|t| {
            let [a, b, c] = [p(t[0]), p(t[1]), p(t[2])];
            (b - a).cross(c - a).normalize_or_zero().dot(a)
        }).fold(1.0, f64::min).max(0.5)
    }).collect());
    FLAT[(corners / 4).min(12)]
}
/// From 0 to 1 along z, with its flat sides 1 away from the middle.
fn unit_stick(n: usize, colors: [u8; 2]) -> Result<Manifold, String> {
    let r = 1.0 / (PI / n as f64).cos();
    let mut m = TriMesh::default();
    for (z, c) in [(0.0, colors[0]), (0.5, colors[0]), (0.5, colors[1]), (1.0, colors[1])] {
        for i in 0..n {
            let (s, k) = (i as f64 / n as f64 * TAU).sin_cos();
            m.positions.push(DVec3::new(k * r, s * r, z).as_vec3());
            m.colors.push(color::rgba(c));
        }
    }
    let n = n as u32;
    for i in 0..n {
        let j = (i + 1) % n;
        for low in [0, 2 * n] {
            m.tris.extend([[low + i, low + j, low + n + j], [low + i, low + n + j, low + n + i]]);
        }
        if i > 0 && j > 0 {
            m.tris.extend([[0, j, i], [3 * n, 3 * n + i, 3 * n + j]]);
        }
    }
    to_manifold(&m)
}

/// A band or tube along some spots. Its flat ends are exactly those of its neighbors.
fn sweep(spots: &[Spot], sections: &[[f64; 2]], scale: f64, c: u8) -> Result<Manifold, String> {
    let rings: Vec<[DVec3; AROUND]> = spots.iter().zip(sections).map(|(s, w)| ring(s, *w, scale)).collect();
    let way = |i: usize| spots[i].side.cross(spots[i].up);
    // Where it bends so much that one section cuts into the next, it would fold over itself.
    let folded = |i: usize| {
        let (a, b) = (spots[i].at * scale, spots[i + 1].at * scale);
        rings[i + 1].iter().any(|p| (*p - a).dot(way(i)) <= 0.0) || rings[i].iter().any(|p| (*p - b).dot(way(i + 1)) >= 0.0)
    };
    let mut parts = vec![];
    let mut from = 0;
    for i in 0..rings.len() - 1 {
        let bad = folded(i);
        if (bad || i + 2 == rings.len()) && (i > from || !bad) {
            parts.push(tube(&rings[from..=if bad { i } else { i + 1 }], c)?);
        }
        if bad {
            let points: Vec<[f64; 3]> = rings[i].iter().chain(&rings[i + 1]).map(|p| p.as_vec3().as_dvec3().to_array()).collect();
            parts.push(tinted(Manifold::hull_pts(&points), c));
            from = i + 1;
        }
    }
    Ok(if parts.len() == 1 { parts.swap_remove(0) } else { Manifold::batch_union(&parts) })
}
fn tube(rings: &[[DVec3; AROUND]], c: u8) -> Result<Manifold, String> {
    let n = AROUND as u32;
    let points = rings.iter().flatten().map(|p| p.as_vec3()).collect();
    let last = (rings.len() as u32 - 1) * n;
    let mut tris = vec![];
    for i in 0..n {
        let j = (i + 1) % n;
        for low in (0..last).step_by(AROUND) {
            tris.extend([[low + i, low + j, low + n + j], [low + i, low + n + j, low + n + i]]);
        }
        if i > 0 && j > 0 {
            tris.extend([[0, j, i], [last, last + i, last + j]]);
        }
    }
    to_manifold(&TriMesh::new(points, tris, color::rgba(c)))
}

type Drawn = (Manifold, Vec<(DVec3, f64)>, f64);

/// All styles but the surface. Also gives how many mm an angstrom is.
fn drawn(plan: &Plan) -> Result<Drawn, String> {
    let long = |scale: f64| {
        let shapes = plan.shapes(scale).0;
        let kit = Kit::new(shapes.len());
        let [low, high] = shapes.par_iter().map(|s| s.bounds(&kit)).reduce(|| [DVec3::INFINITY, DVec3::NEG_INFINITY], |a, b| [a[0].min(b[0]), a[1].max(b[1])]);
        (high - low).max_element()
    };
    // Thin parts do not get thinner than they may, so the size does not simply follow the scale.
    let (mut low, mut high) = (0.0, 1.0);
    while long(high) < plan.size {
        low = high;
        high *= 2.0;
    }
    for _ in 0..24 {
        let scale = (low + high) / 2.0;
        if long(scale) < plan.size { low = scale } else { high = scale }
        if high - low < high * 1e-4 {
            break;
        }
    }
    let scale = high;
    if (long(scale) - plan.size).abs() > plan.size * 0.01 {
        return Err(format!("This does not fit into {} mm with parts of {} mm. Make it larger, or allow thinner parts.", trimmed(plan.size), trimmed(plan.least)));
    }
    let (mut shapes, cores) = plan.shapes(scale);
    shapes.extend(plan.necks(&shapes, scale));
    Ok((join(&shapes)?, cores, scale))
}

/// What is close together is joined first, all over the model at the same time.
fn join(shapes: &[Shape]) -> Result<Manifold, String> {
    let made = Kit::new(shapes.len()).make(shapes)?;
    if made.is_empty() {
        return Err("There is nothing to draw.".into());
    }
    let middles: Vec<DVec3> = shapes.iter().filter(|s| !matches!(s, Shape::Stick { ends, .. } if ends[0].distance(ends[1]) < 1e-6)).map(Shape::middle).collect();
    let (low, high) = middles.iter().fold((DVec3::INFINITY, DVec3::NEG_INFINITY), |(l, h), p| (l.min(*p), h.max(*p)));
    let side = ((high - low).max(DVec3::splat(1.0)).element_product() / (made.len() as f64 / 24.0).max(1.0)).cbrt();
    let mut groups: BTreeMap<[i64; 3], Vec<Manifold>> = BTreeMap::new();
    for (m, p) in made.into_iter().zip(middles) {
        groups.entry(((p - low) / side).floor().to_array().map(|v| v as i64)).or_default().push(m);
    }
    while groups.len() > 1 {
        let done: Vec<([i64; 3], Manifold)> = groups.into_par_iter().map(|(at, list)| {
            let one = Manifold::batch_union(&list);
            // This makes it do the work here, and not all at once in the end.
            let _ = one.num_tri();
            (at, one)
        }).collect();
        groups = BTreeMap::new();
        done.into_iter().for_each(|(at, m)| groups.entry(at.map(|v| v / 2)).or_default().push(m));
    }
    Ok(Manifold::batch_union(&groups.into_values().flatten().collect::<Vec<_>>()))
}

// ---- The surface ----

/// A smooth skin around all atoms. What is hollow inside is filled, as nothing
/// could get out of it.
fn surface(plan: &Plan) -> Result<Drawn, String> {
    let atoms: Vec<(DVec3, f64)> = plan.atoms.iter().map(|a| (plan.at[*a as usize], reach(plan.chem.atoms[*a as usize].element))).collect();
    let (low, high) = atoms.iter().fold((DVec3::INFINITY, DVec3::NEG_INFINITY), |(l, h), (p, r)| (l.min(*p - *r), h.max(*p + *r)));
    let span = high - low;
    const CELLS: f64 = 12e6;
    let step = (span.max_element() / (plan.size / 0.3).clamp(90.0, 170.0)).max((span + 8.0).element_product().cbrt() / CELLS.cbrt());
    // Every atom is a soft ball. The softer, the more they flow together.
    let soft = 2.6 / (1.0 + plan.smooth);
    let atoms: Vec<(DVec3, f64)> = atoms.into_iter().map(|(p, r)| (p, r.max(step * 1.3))).collect();
    const FAR: f64 = 6.0;
    let widest = atoms.iter().map(|a| a.1).fold(0.0, f64::max);
    let cut = (1.0 + FAR / soft).sqrt();
    // Many of them together reach further than one alone.
    let margin = widest * (1.0 + 3.0 / soft).sqrt() + step * 4.0;
    let from = low - margin;
    let n = ((span + margin * 2.0) / step).ceil().to_array().map(|v| v as usize + 1);
    let mut layers: Vec<Vec<u32>> = vec![vec![]; n[2]];
    for (i, (p, r)) in atoms.iter().enumerate() {
        let z = (p.z - from.z) / step;
        let far = r * cut / step;
        for list in &mut layers[(z - far).ceil().max(0.0) as usize..=((z + far) as usize).min(n[2] - 1)] {
            list.push(i as u32);
        }
    }
    let flat = n[0] * n[1];
    let mut field = vec![0f32; flat * n[2]];
    field.par_chunks_mut(flat).zip(&layers).enumerate().for_each(|(z, (layer, list))| {
        for (p, r) in list.iter().map(|i| atoms[*i as usize]) {
            let c = (p - from) / step;
            let dz = (z as f64 - c.z) * step;
            let far = ((r * cut).powi(2) - dz * dz).max(0.0).sqrt() / step;
            let k = soft / (r * r);
            for y in (c.y - far).ceil().max(0.0) as usize..=((c.y + far) as usize).min(n[1] - 1) {
                let dy = (y as f64 - c.y) * step;
                for x in (c.x - far).ceil().max(0.0) as usize..=((c.x + far) as usize).min(n[0] - 1) {
                    let dx = (x as f64 - c.x) * step;
                    layer[y * n[0] + x] += (soft - k * (dx * dx + dy * dy + dz * dz)).exp() as f32;
                }
            }
        }
        // Now it is 0 at the skin and grows inward about as evenly as a distance.
        layer.iter_mut().for_each(|v| *v = v.ln().max(-(FAR as f32)));
    });
    // Whatever cannot be reached from outside is filled.
    let mut outside = vec![false; field.len()];
    let mut next = vec![0usize];
    outside[0] = true;
    while let Some(i) = next.pop() {
        let at = [i % n[0], i / n[0] % n[1], i / flat];
        for (k, by) in [1, n[0], flat].into_iter().enumerate() {
            for j in [(at[k] > 0).then(|| i - by), (at[k] + 1 < n[k]).then(|| i + by)].into_iter().flatten() {
                if !outside[j] && field[j] < 0.0 {
                    outside[j] = true;
                    next.push(j);
                }
            }
        }
    }
    field.par_iter_mut().zip(&outside).for_each(|(v, out)| if !out { *v = v.max(0.3) });
    // Above 0 is inside.
    let value = |x: f64, y: f64, z: f64| {
        let p = ((DVec3::new(x, y, z) - from) / step).max(DVec3::ZERO);
        let i: [usize; 3] = std::array::from_fn(|k| (p[k] as usize).min(n[k] - 2));
        let f = [p.x - i[0] as f64, p.y - i[1] as f64, p.z - i[2] as f64];
        let at = |c: usize| field[i[0] + (c & 1) + (i[1] + (c >> 1 & 1)) * n[0] + (i[2] + (c >> 2)) * flat] as f64;
        (0..8).map(|c| at(c) * (0..3).map(|k| if c >> k & 1 == 1 { f[k] } else { 1.0 - f[k] }).product::<f64>()).sum::<f64>()
    };
    let to = from + DVec3::new((n[0] - 1) as f64, (n[1] - 1) as f64, (n[2] - 1) as f64) * step;
    let edge = step * 1.4;
    let skin = Manifold::from_sdf(value, ((from + step).to_array(), (to - step).to_array()), edge, 0.0, step * 0.05);
    skin.status().map_err(|e| format!("The surface could not be made: {e}"))?;
    let (v, w, t) = skin.to_mesh_f64();
    if t.is_empty() {
        return Err("The surface could not be made. Choose spheres instead.".into());
    }
    let mut points: Vec<DVec3> = v.chunks_exact(w).map(|p| DVec3::new(p[0], p[1], p[2])).collect();
    let side = (widest * cut).max(4.0);
    let cell = |p: DVec3| (p / side).floor().to_array().map(|v| v as i32);
    let mut near: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
    atoms.iter().enumerate().for_each(|(i, a)| near.entry(cell(a.0)).or_default().push(i as u32));
    let around = |p: DVec3| {
        let c = cell(p);
        (0..27).map(move |i| [c[0] + i % 3 - 1, c[1] + i / 3 % 3 - 1, c[2] + i / 9 - 1]).filter_map(|c| near.get(&c)).flatten().map(|i| (*i as usize, atoms[*i as usize]))
    };
    // The grid leaves small steps. Every corner moves to where the skin really is.
    points.par_iter_mut().for_each(|p| for _ in 0..2 {
        let (mut sum, mut slope) = (0.0, DVec3::ZERO);
        for (_, (q, r)) in around(*p) {
            let d = *p - q;
            let k = soft / (r * r);
            if d.length_squared() < (r * cut).powi(2) {
                let v = (soft - k * d.length_squared()).exp();
                sum += v;
                slope -= d * 2.0 * k * v;
            }
        }
        if sum > 0.0 && slope.length_squared() > 1e-12 {
            *p -= (slope * sum.ln() * sum / slope.length_squared()).clamp_length_max(step * 0.3);
        }
    });
    let (low, high) = points.iter().fold((DVec3::INFINITY, DVec3::NEG_INFINITY), |(l, h), p| (l.min(*p), h.max(*p)));
    let scale = plan.size / (high - low).max_element();
    // Each triangle takes the color of the closest atom.
    let colors: Vec<u8> = t.par_chunks_exact(3).map(|t| {
        if plan.by == "one" {
            return plan.plain;
        }
        let p = t.iter().map(|i| points[*i as usize]).sum::<DVec3>() / 3.0;
        let gap = |a: &(usize, (DVec3, f64))| p.distance_squared(a.1.0) / a.1.1.powi(2);
        around(p).min_by(|a, b| gap(a).total_cmp(&gap(b))).map_or(plan.plain, |a| plan.atom_color(plan.atoms[a.0]))
    }).collect();
    // A corner between two colors is there once for each.
    let mut mesh = TriMesh::default();
    let mut new: HashMap<(u64, u8), u32> = HashMap::new();
    for (t, c) in t.chunks_exact(3).zip(&colors) {
        mesh.tris.push([t[0], t[1], t[2]].map(|i| *new.entry((i, *c)).or_insert_with(|| {
            mesh.positions.push((points[i as usize] * scale).as_vec3());
            mesh.colors.push(color::rgba(*c));
            mesh.positions.len() as u32 - 1
        })));
    }
    let cores = atoms.iter().map(|(p, r)| (*p * scale, r * scale)).collect();
    Ok((to_manifold(&mesh)?, cores, scale))
}

// ---- Holding it together ----

/// The parts that do not touch. Joining may leave flat crumbs without any
/// volume, and those do not count.
fn pieces(body: &Manifold) -> Vec<Manifold> {
    let mut all = body.decompose();
    if all.len() > 1 {
        all.retain(|m| m.volume() > 1e-3);
    }
    all
}

/// Where struts have to go so that the pieces become one: always across the
/// smallest gap. Large pieces get more than one, or they could swing.
fn struts(pieces: &[Manifold], cores: &[(DVec3, f64)]) -> Vec<[DVec3; 2]> {
    // The skin closest to a place inside a piece is always its own.
    let side = (cores.iter().map(|c| c.1).sum::<f64>() / cores.len().max(1) as f64).max(0.3) * 2.0;
    let cell = |p: DVec3| (p / side).floor().to_array().map(|v| v as i32);
    let mut skin: HashMap<[i32; 3], Vec<(DVec3, u32)>> = HashMap::new();
    let mut boxes = vec![];
    let mut loners = vec![];
    for (i, m) in pieces.iter().enumerate() {
        let (v, w, _) = m.to_mesh_f64();
        let points = v.chunks_exact(w).map(|p| DVec3::new(p[0], p[1], p[2]));
        let (mut low, mut high) = (DVec3::INFINITY, DVec3::NEG_INFINITY);
        for p in points {
            (low, high) = (low.min(p), high.max(p));
            skin.entry(cell(p)).or_default().push((p, i as u32));
        }
        boxes.push([low, high]);
        loners.push((low + high) / 2.0);
    }
    let size = |i: usize| boxes[i][0].distance(boxes[i][1]);
    let owner = |p: DVec3, r: f64| {
        // It has to lie well inside, or it belongs to something else that is close by.
        let inside: Vec<bool> = boxes.iter().map(|b| (p - r * 0.8).cmpge(b[0]).all() && (p + r * 0.8).cmple(b[1]).all()).collect();
        let c = cell(p);
        let mut best: Option<(f64, u32)> = None;
        for far in 0..if inside.contains(&true) { 200 } else { 0 } {
            for x in -far..=far {
                for y in -far..=far {
                    let edge = i32::abs(x) == far || i32::abs(y) == far;
                    for z in (-far..=far).step_by(if edge || far == 0 { 1 } else { 2 * far as usize }) {
                        for (q, i) in skin.get(&[c[0] + x, c[1] + y, c[2] + z]).into_iter().flatten().filter(|q| inside[q.1 as usize]) {
                            // Two skins may be about as close. Then it is the smaller piece, as a
                            // large one around it would not fit so well.
                            let d = p.distance(*q);
                            let d = if d < r * 1.15 { r * size(*i as usize) / (size(*i as usize) + 1.0) } else { d };
                            if best.is_none_or(|b| d < b.0) {
                                best = Some((d, *i));
                            }
                        }
                    }
                }
            }
            if far as f64 * side >= r * 1.15 && best.is_some_and(|b| b.0 <= far as f64 * side) {
                break;
            }
        }
        best.map(|b| b.1 as usize)
    };
    // More places than this take long and change nothing one could see.
    let skip = cores.len().div_ceil(8000);
    let mut own: Vec<(DVec3, f64, usize)> = cores.par_iter().enumerate().filter_map(|(i, (p, r))| Some((i, *p, *r, owner(*p, *r)?))).filter(|c| c.0 % skip == 0 || size(c.3) < side * 4.0).map(|c| (c.1, c.2, c.3)).collect();
    for (i, p) in loners.iter().enumerate() {
        if !own.iter().any(|c| c.2 == i) {
            own.push((*p, 0.0, i));
        }
    }
    let gap = |a: &(DVec3, f64, usize), b: &(DVec3, f64, usize)| a.0.distance(b.0) - a.1 - b.1;
    let mut part: Vec<usize> = (0..pieces.len()).collect();
    let mut out = vec![];
    let mut left = pieces.len();
    while left > 1 {
        // The way out of each part that is the shortest.
        let ways: Vec<(f64, usize, usize)> = own.par_iter().enumerate().filter_map(|(i, a)| {
            let to = own.iter().enumerate().filter(|(_, b)| part[b.2] != part[a.2]).map(|(j, b)| (gap(a, b), j)).min_by(|x, y| x.0.total_cmp(&y.0))?;
            Some((to.0, i, to.1))
        }).collect();
        let mut best: BTreeMap<usize, (f64, usize, usize)> = BTreeMap::new();
        for w in ways {
            let b = best.entry(part[own[w.1].2]).or_insert(w);
            if w.0 < b.0 {
                *b = w;
            }
        }
        let before = left;
        for (_, i, j) in best.into_values() {
            let (a, b) = (&own[i], &own[j]);
            let (p, q) = (part[a.2], part[b.2]);
            if p == q {
                continue;
            }
            part.iter_mut().for_each(|x| if *x == q { *x = p });
            left -= 1;
            out.push([a.0, b.0]);
            // The next best places, away from the first ones.
            let small = size(a.2).min(size(b.2));
            if small < 8.0 {
                continue;
            }
            let first = gap(a, b).max(0.0);
            let mut used = vec![[a.0, b.0]];
            for _ in 0..2 {
                let free = |p: DVec3, k: usize| used.iter().all(|u| u[k].distance(p) > small * 0.3);
                let ours: Vec<_> = own.iter().filter(|c| c.2 == a.2 && free(c.0, 0)).collect();
                let theirs: Vec<_> = own.iter().filter(|c| c.2 == b.2 && free(c.0, 1)).collect();
                let more = ours.par_iter().filter_map(|x| theirs.iter().map(|y| (gap(x, y), [x.0, y.0])).min_by(|m, n| m.0.total_cmp(&n.0))).min_by(|m, n| m.0.total_cmp(&n.0));
                match more {
                    Some((d, ends)) if d < first * 2.0 + small * 0.15 => used.push(ends),
                    _ => break,
                }
            }
            out.extend(used.into_iter().skip(1));
        }
        if left == before {
            break;
        }
    }
    out
}

/// The one that stands for all that belong together.
fn top(up: &mut [u32], mut i: u32) -> u32 {
    while up[i as usize] != i {
        up[i as usize] = up[up[i as usize] as usize];
        i = up[i as usize];
    }
    i
}

/// Without hollows inside, which would keep resin or plaster in.
fn filled(mut mesh: TriMesh) -> TriMesh {
    let mut ids: HashMap<[u32; 3], u32> = HashMap::with_capacity(mesh.positions.len());
    let id: Vec<u32> = mesh.positions.iter().map(|p| {
        let next = ids.len() as u32;
        *ids.entry((*p + 0.0).to_array().map(f32::to_bits)).or_insert(next)
    }).collect();
    let mut up: Vec<u32> = (0..ids.len() as u32).collect();
    for t in &mesh.tris {
        let [a, b, c] = t.map(|i| top(&mut up, id[i as usize]));
        up[b as usize] = a;
        let c = top(&mut up, c);
        up[c as usize] = a;
    }
    let mut space: HashMap<u32, f64> = HashMap::new();
    let shell: Vec<u32> = mesh.tris.iter().map(|t| {
        let s = top(&mut up, id[t[0] as usize]);
        let [a, b, c] = t.map(|i| mesh.positions[i as usize].as_dvec3());
        *space.entry(s).or_default() += a.dot(b.cross(c));
        s
    }).collect();
    if space.values().any(|v| *v <= 0.0) {
        let mut keep = shell.iter().map(|s| space[s] > 0.0);
        mesh.tris.retain(|_| keep.next().unwrap());
        // Without the corners that nothing uses anymore.
        let mut new = vec![u32::MAX; mesh.positions.len()];
        let (mut positions, mut colors) = (vec![], vec![]);
        for i in mesh.tris.iter_mut().flatten() {
            let old = *i as usize;
            if new[old] == u32::MAX {
                new[old] = positions.len() as u32;
                positions.push(mesh.positions[old]);
                colors.push(mesh.colors[old]);
            }
            *i = new[old];
        }
        (mesh.positions, mesh.colors) = (positions, colors);
    }
    mesh.rest = mesh.positions.clone();
    mesh
}

/// A ring straight above the center of mass, so that the piece hangs as it
/// stands, and how long the stem below it is.
fn hanger(body: &TriMesh, cores: &[(DVec3, f64)], hole: f64, wire: f64, turn: f64, c: u8) -> Result<(Vec<Manifold>, f64), String> {
    let mut center = DVec3::ZERO;
    let mut space = 0.0;
    for t in &body.tris {
        let [a, b, c] = t.map(|i| body.positions[i as usize].as_dvec3());
        let v = a.dot(b.cross(c));
        center += (a + b + c) / 4.0 * v;
        space += v;
    }
    center /= space;
    let (round, around) = (72usize, 24usize);
    // Flat sides neither make the opening smaller nor the wire thinner.
    let thick = wire / 2.0 / (PI / around as f64).cos();
    let free = hole / 2.0 / (PI / round as f64).cos();
    let big = free + thick;
    let outer = big + thick + wire / 2.0;
    let (sin, cos) = turn.to_radians().sin_cos();
    // The opening looks along this, and the ring lies along the other and z.
    let through = DVec3::new(-sin, cos, 0.0);
    let along = DVec3::new(cos, sin, 0.0);
    // The whole way through has to be free.
    let mut z = f64::NEG_INFINITY;
    for t in &body.tris {
        let p = t.map(|i| {
            let p = body.positions[i as usize].as_dvec3();
            DVec2::new((p - center).dot(along), p.z)
        });
        for k in 0..3 {
            let (a, b) = (p[k], p[(k + 1) % 3]);
            if a.x > b.x || b.x < -outer || a.x > outer || a.y.max(b.y) + free < z {
                continue;
            }
            let part = |x: f64| if b.x - a.x < 1e-9 { 0.0 } else { ((x - a.x) / (b.x - a.x)).clamp(0.0, 1.0) };
            // Beside the ring nothing stands higher than its middle, so that a
            // chain or a small ring gets in from the side.
            z = z.max(a.lerp(b, part(-outer)).y).max(a.lerp(b, part(outer)).y);
            if b.x < -free || a.x > free {
                continue;
            }
            let (s, e) = (part(-free), part(free));
            for j in 0..=6 {
                let q = a.lerp(b, s + (e - s) * j as f64 / 6.0);
                z = z.max(q.y + (free * free - q.x * q.x).max(0.0).sqrt());
            }
        }
    }
    if z == f64::NEG_INFINITY {
        z = body.bounds().max.z as f64 + free;
    }
    // A little lower the wire still sinks in, a little higher the opening is surely free.
    let middle = DVec3::new(center.x, center.y, z + 0.02);
    let mut ring = TriMesh::default();
    for i in 0..round {
        let (s, c) = (i as f64 / round as f64 * TAU).sin_cos();
        let out = along * c + DVec3::Z * s;
        for j in 0..around {
            let (s, c) = ((j as f64 + 0.5) / around as f64 * TAU).sin_cos();
            ring.positions.push((middle + out * (big + thick * c) + through * thick * s).as_vec3());
        }
    }
    let at = |i: usize, j: usize| ((i % round) * around + j % around) as u32;
    for i in 0..round {
        for j in 0..around {
            let q = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
            ring.tris.extend([[q[0], q[2], q[1]], [q[0], q[3], q[2]]]);
        }
    }
    ring.colors = vec![color::rgba(c); ring.positions.len()];
    if ring.volume() < 0.0 {
        ring.tris.iter_mut().for_each(|t| t.swap(1, 2));
    }
    let foot = middle - DVec3::Z * big;
    // Down to the closest place inside. Sideways costs more, as it looks odd.
    let cost = |p: DVec3| { let d = p - foot; d.length() + d.truncate().length() * 0.5 };
    let near = |a: &&(DVec3, f64), b: &&(DVec3, f64)| cost(a.0).total_cmp(&cost(b.0));
    // A flat molecule may have nothing below, and its middle may be empty.
    let end = cores.iter().filter(|p| p.0.z < foot.z).min_by(near).or_else(|| cores.iter().min_by(near)).map_or(center, |p| p.0);
    // It gets as thin as what it ends in, and so does not show on the other side.
    let r = wire / 2.0;
    let core = cores.iter().filter(|p| p.0 == end).map(|p| p.1).fold(0.0, f64::max);
    let last = if core > 0.0 { core.min(r) } else { r };
    // Only what one sees of it counts.
    let stem = foot.distance(end) - r - core;
    let ball = Manifold::sphere(1.0, 32);
    let ball = from_manifold(&tinted(ball, c))?;
    let flat = flat_of_ball(32);
    let points: Vec<[f64; 3]> = [(foot, r), (end, last)].iter().flat_map(|(at, r)| ball.positions.iter().map(move |p| (*at + p.as_dvec3() * (*r / flat)).to_array())).collect();
    let list = vec![tinted(Manifold::hull_pts(&points), c), to_manifold(&ring)?];
    Ok((list, stem))
}
