//! Molecules as they come from files: atoms, what holds them together, and how
//! they form chains. Reads mmCIF, PDB and SDF, and keeps a short form of its own.

use glam::Vec3;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

/// Where it came from. This decides who is named for it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    /// The Protein Data Bank.
    Entry,
    /// PubChem.
    Compound,
    #[default]
    File,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Atom {
    /// In angstrom.
    pub at: Vec3,
    /// 1 is hydrogen, up to 118.
    pub element: u8,
    /// Such as CA. Empty in small molecules.
    pub name: String,
    pub group: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Amino,
    Nucleic,
    Other,
}

/// A residue, a base, a ligand or a whole small molecule. Its atoms follow each other.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub name: String,
    pub number: i32,
    pub unit: u32,
    pub sort: Sort,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum UnitKind {
    Protein,
    Nucleic,
    Ligand,
    Ion,
    Sugar,
    Small,
}

/// A chain, or one ligand. It can be switched off as a whole. Its groups follow each other.
#[derive(Clone, Debug, PartialEq)]
pub struct Unit {
    /// Short, without commas or spaces, and different for each.
    pub key: String,
    /// Such as "Chain A, hemoglobin subunit alpha" or "Heme".
    pub shown: String,
    pub kind: UnitKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fold {
    Helix,
    Strand,
}

/// Groups of one unit that form a helix or a strand, both ends included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub from: u32,
    pub to: u32,
    pub fold: Fold,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chem {
    pub source: Source,
    /// Such as 1CRN, or the number at PubChem.
    pub id: String,
    pub title: String,
    /// Such as "X-ray diffraction, 1.5 Å". Empty if it is not known.
    pub method: String,
    pub atoms: Vec<Atom>,
    /// Which atoms hold together, the smaller number first, each only once.
    pub bonds: Vec<[u32; 2]>,
    pub groups: Vec<Group>,
    pub units: Vec<Unit>,
    pub runs: Vec<Run>,
    /// Groups of DNA or RNA whose bases face each other.
    pub rungs: Vec<[u32; 2]>,
    /// What was left out while reading, in whole sentences.
    pub notes: Vec<String>,
}

/// More would take too long, and cannot be seen in a model.
pub const MOST_ATOMS: usize = 250_000;

/// Positions further out than this are a mistake in the file.
const FURTHEST: f32 = 1e5;
const NOT_ONE: &str = "This is not a molecule file. Choose a file in the mmCIF, PDB or SDF format.";

impl Chem {
    /// From the bytes of a file: mmCIF, PDB or SDF, told by what is in it.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.starts_with(&[0x1f, 0x8b]) || bytes.starts_with(b"PK\x03\x04") {
            return Err("This file is compressed. Unpack it first, and then open what was inside.".into());
        }
        let text = String::from_utf8_lossy(bytes);
        let text = text.trim_start_matches('\u{feff}');
        let fourth = text.lines().nth(3).unwrap_or("");
        let counted = || cut(fourth, 0, 3).parse::<u32>().is_ok() && cut(fourth, 3, 6).parse::<u32>().is_ok();
        let chem = if fourth.contains("V3000") {
            return Err("This SDF file is of the newer kind V3000, which cannot be read. Save it as V2000, or as mmCIF or PDB.".into());
        } else if fourth.contains("V2000") || (counted() && text.lines().any(|l| l.starts_with("M  END"))) {
            read_sdf(text)?
        } else if matches!(Cif { text, at: 0 }.next(), Some(Token::Word(w)) if starts(w, "data_")) {
            put_together(read_cif(text)?)?
        } else if text.lines().any(|l| l.starts_with("ATOM") || l.starts_with("HETATM")) {
            put_together(read_pdb(text)?)?
        } else {
            return Err(NOT_ONE.into());
        };
        chem.check().map_err(|_| "This file does not fit together, so it cannot be read.")?;
        Ok(chem)
    }

    /// Which atoms belong to each group.
    pub fn atoms_of(&self) -> Vec<Range<usize>> {
        ranges(self.atoms.iter().map(|a| a.group), self.groups.len())
    }
    /// Which groups belong to each unit.
    pub fn groups_of(&self) -> Vec<Range<usize>> {
        ranges(self.groups.iter().map(|g| g.unit), self.units.len())
    }

    /// Everything that the rest relies on, so that no index needs a second look.
    fn check(&self) -> Result<(), ()> {
        let sure = |ok: bool| if ok { Ok(()) } else { Err(()) };
        let (atoms, groups) = (self.atoms.len() as u32, self.groups.len() as u32);
        sure(!self.atoms.is_empty() && self.atoms.len() <= MOST_ATOMS)?;
        sure(self.atoms.iter().all(|a| a.at.is_finite() && a.at.abs().max_element() <= FURTHEST && (1..=118).contains(&a.element)))?;
        sure(in_turn(self.atoms.iter().map(|a| a.group), self.groups.len()) && in_turn(self.groups.iter().map(|g| g.unit), self.units.len()))?;
        sure(self.bonds.iter().all(|b| b[0] < b[1] && b[1] < atoms) && self.bonds.windows(2).all(|w| w[0] < w[1]))?;
        let mut keys = HashSet::new();
        sure(self.units.iter().all(|u| !u.key.is_empty() && !u.key.contains(|c: char| c == ',' || c.is_whitespace()) && keys.insert(&u.key)))?;
        sure(self.runs.iter().all(|r| r.from <= r.to && r.to < groups && self.groups[r.from as usize].unit == self.groups[r.to as usize].unit))?;
        sure(self.runs.windows(2).all(|w| w[0].to < w[1].from))?;
        let mut faced = HashSet::new();
        sure(self.rungs.iter().all(|r| r[0] < r[1] && r[1] < groups && r.iter().all(|g| self.groups[*g as usize].sort == Sort::Nucleic && faced.insert(*g))))
    }

    /// The short form that a design keeps.
    pub fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.atoms.len() * 16 + self.bonds.len() * 3 + 1000);
        out.extend(MARK);
        out.push(FORM);
        let mut names: Vec<&str> = vec![];
        let mut known: HashMap<&str, u64> = HashMap::new();
        for name in self.atoms.iter().map(|a| a.name.as_str()).chain(self.groups.iter().map(|g| g.name.as_str())) {
            known.entry(name).or_insert_with(|| {
                names.push(name);
                names.len() as u64 - 1
            });
        }
        out.push(self.source as u8);
        [&self.id, &self.title, &self.method].iter().for_each(|t| put_text(&mut out, t));
        put(&mut out, self.notes.len() as u64);
        self.notes.iter().for_each(|t| put_text(&mut out, t));
        put(&mut out, names.len() as u64);
        names.iter().for_each(|t| put_text(&mut out, t));

        put(&mut out, self.units.len() as u64);
        for u in &self.units {
            put_text(&mut out, &u.key);
            put_text(&mut out, &u.shown);
            out.push(u.kind as u8);
        }
        put(&mut out, self.groups.len() as u64);
        self.groups.iter().for_each(|g| put(&mut out, known[g.name.as_str()]));
        self.groups.iter().for_each(|g| put_signed(&mut out, g.number as i64));
        put_steps(&mut out, self.groups.iter().map(|g| g.unit));
        out.extend(self.groups.iter().map(|g| g.sort as u8));

        put(&mut out, self.atoms.len() as u64);
        (0..3).for_each(|i| self.atoms.iter().for_each(|a| out.extend(a.at[i].to_le_bytes())));
        out.extend(self.atoms.iter().map(|a| a.element));
        self.atoms.iter().for_each(|a| put(&mut out, known[a.name.as_str()]));
        put_steps(&mut out, self.atoms.iter().map(|a| a.group));

        for pairs in [&self.bonds, &self.rungs] {
            put(&mut out, pairs.len() as u64);
            put_steps(&mut out, pairs.iter().map(|b| b[0]));
            pairs.iter().for_each(|b| put_signed(&mut out, b[1] as i64 - b[0] as i64));
        }
        put(&mut out, self.runs.len() as u64);
        for r in &self.runs {
            put(&mut out, r.from as u64);
            put(&mut out, r.to as u64);
            out.push(r.fold as u8);
        }
        out
    }

    /// From the short form. Nothing in it is trusted.
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        let bad = "The molecule of this step is damaged. Open or fetch it again.";
        let Some(rest) = bytes.strip_prefix(MARK) else { return Err(bad.into()) };
        match rest.first() {
            Some(&FORM) => {}
            Some(&v) if v > FORM => return Err("This molecule was saved by a newer version of the app. Update the app to use it.".into()),
            _ => return Err(bad.into()),
        }
        let chem = Reader(&rest[1..]).chem().ok_or(bad)?;
        chem.check().map_err(|_| bad)?;
        Ok(chem)
    }
}

/// True if the numbers begin at 0, never go back, and leave none of the `count` out.
fn in_turn(of: impl Iterator<Item = u32>, count: usize) -> bool {
    let mut next = 0;
    for v in of {
        if v == next {
            next += 1;
        } else if next == 0 || v != next - 1 {
            return false;
        }
    }
    next as usize == count
}
fn ranges(of: impl Iterator<Item = u32>, count: usize) -> Vec<Range<usize>> {
    let mut out = vec![0..0; count];
    for (i, v) in of.enumerate() {
        let r = &mut out[v as usize];
        *r = if r.start == r.end { i..i + 1 } else { r.start..i + 1 };
    }
    out
}

// ---- The short form ----

const MARK: &[u8] = b"MOLE";
/// The number of this form. Designs keep it for ever, so an older one must stay readable.
const FORM: u8 = 1;
/// The longest text in it, in bytes.
const TEXT: usize = 4000;

/// Small numbers take one byte, larger ones more.
fn put(out: &mut Vec<u8>, mut v: u64) {
    while v >= 128 {
        out.push(v as u8 | 128);
        v >>= 7;
    }
    out.push(v as u8);
}
fn put_signed(out: &mut Vec<u8>, v: i64) {
    put(out, ((v << 1) ^ (v >> 63)) as u64);
}
fn put_text(out: &mut Vec<u8>, text: &str) {
    let text = &text[..text.floor_char_boundary(TEXT)];
    put(out, text.len() as u64);
    out.extend(text.as_bytes());
}
/// Each as the difference from the one before, which is nearly always small.
fn put_steps(out: &mut Vec<u8>, of: impl Iterator<Item = u32>) {
    of.fold(0, |last, v| {
        put_signed(out, v as i64 - last);
        v as i64
    });
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn number(&mut self) -> Option<u64> {
        let mut v = 0;
        for shift in (0..63).step_by(7) {
            let b = self.byte()?;
            v |= ((b & 127) as u64) << shift;
            if b < 128 {
                return Some(v);
            }
        }
        None
    }
    fn signed(&mut self) -> Option<i64> {
        self.number().map(|v| (v >> 1) as i64 ^ -((v & 1) as i64))
    }
    /// How many follow. Each takes at least `size` bytes, so a false number cannot ask for much memory.
    fn count(&mut self, most: usize, size: usize) -> Option<usize> {
        let n = usize::try_from(self.number()?).ok()?;
        (n <= most && n <= self.0.len() / size).then_some(n)
    }
    fn text(&mut self) -> Option<String> {
        let n = self.count(TEXT, 1)?;
        String::from_utf8(self.take(n)?.to_vec()).ok()
    }
    fn steps(&mut self, n: usize) -> Option<Vec<u32>> {
        let mut last = 0i64;
        (0..n)
            .map(|_| {
                last = last.checked_add(self.signed()?)?;
                u32::try_from(last).ok()
            })
            .collect()
    }
    fn pairs(&mut self, most: usize) -> Option<Vec<[u32; 2]>> {
        let n = self.count(most, 2)?;
        self.steps(n)?.into_iter().map(|a| Some([a, u32::try_from(self.signed()?.checked_add(a as i64)?).ok()?])).collect()
    }
    fn chem(&mut self) -> Option<Chem> {
        let source = [Source::Entry, Source::Compound, Source::File].into_iter().find({
            let b = self.byte()?;
            move |s| *s as u8 == b
        })?;
        let (id, title, method) = (self.text()?, self.text()?, self.text()?);
        let n = self.count(100, 1)?;
        let notes = (0..n).map(|_| self.text()).collect::<Option<_>>()?;
        let n = self.count(MOST_ATOMS, 1)?;
        let names: Vec<String> = (0..n).map(|_| self.text().filter(|t| t.len() <= 64)).collect::<Option<_>>()?;
        let name = |r: &mut Self| names.get(usize::try_from(r.number()?).ok()?).cloned();

        let n = self.count(MOST_ATOMS, 3)?;
        let units = (0..n)
            .map(|_| {
                let (key, shown, kind) = (self.text()?, self.text()?, self.byte()?);
                let kinds = [UnitKind::Protein, UnitKind::Nucleic, UnitKind::Ligand, UnitKind::Ion, UnitKind::Sugar, UnitKind::Small];
                Some(Unit { key, shown, kind: kinds.into_iter().find(|k| *k as u8 == kind)? })
            })
            .collect::<Option<_>>()?;

        let n = self.count(MOST_ATOMS, 4)?;
        let called: Vec<String> = (0..n).map(|_| name(self)).collect::<Option<_>>()?;
        let numbers: Vec<i32> = (0..n).map(|_| i32::try_from(self.signed()?).ok()).collect::<Option<_>>()?;
        let of = self.steps(n)?;
        let sorts = self.take(n)?;
        let groups = called.into_iter().zip(numbers).zip(of).zip(sorts).map(|(((name, number), unit), sort)| Some(Group { name, number, unit, sort: [Sort::Amino, Sort::Nucleic, Sort::Other].into_iter().find(|s| *s as u8 == *sort)? })).collect::<Option<_>>()?;

        let n = self.count(MOST_ATOMS, 15)?;
        let places = self.take(n * 12)?;
        let along = |i: usize, axis: usize| f32::from_le_bytes(places[(axis * n + i) * 4..][..4].try_into().unwrap());
        let elements = self.take(n)?;
        let called: Vec<String> = (0..n).map(|_| name(self)).collect::<Option<_>>()?;
        let of = self.steps(n)?;
        let atoms = called.into_iter().zip(of).enumerate().map(|(i, (name, group))| Atom { at: Vec3::new(along(i, 0), along(i, 1), along(i, 2)), element: elements[i], name, group }).collect();

        let (bonds, rungs) = (self.pairs(MOST_BONDS)?, self.pairs(MOST_ATOMS)?);
        let n = self.count(MOST_ATOMS, 3)?;
        let runs = (0..n)
            .map(|_| {
                let (from, to) = (u32::try_from(self.number()?).ok()?, u32::try_from(self.number()?).ok()?);
                Some(Run { from, to, fold: [Fold::Helix, Fold::Strand].into_iter().find({
                    let b = self.byte()?;
                    move |f| *f as u8 == b
                })? })
            })
            .collect::<Option<_>>()?;
        self.0.is_empty().then_some(Chem { source, id, title, method, atoms, bonds, groups, units, runs, rungs, notes })
    }
}
const MOST_BONDS: usize = MOST_ATOMS * 8;
/// In one residue or ligand. The largest have a few hundred.
const MOST_COMP_BONDS: usize = 4000;

// ---- What the formats have in common ----

/// The signs of the elements. Hydrogen is the first.
pub const SYMBOLS: [&str; 118] = [
    "H", "He", "Li", "Be", "B", "C", "N", "O", "F", "Ne", "Na", "Mg", "Al", "Si", "P", "S", "Cl", "Ar", "K", "Ca", "Sc", "Ti", "V", "Cr", "Mn", "Fe", "Co", "Ni", "Cu", "Zn", "Ga", "Ge", "As", "Se", "Br", "Kr", "Rb", "Sr", "Y", "Zr", "Nb", "Mo", "Tc", "Ru", "Rh", "Pd", "Ag", "Cd", "In", "Sn", "Sb", "Te", "I",
    "Xe", "Cs", "Ba", "La", "Ce", "Pr", "Nd", "Pm", "Sm", "Eu", "Gd", "Tb", "Dy", "Ho", "Er", "Tm", "Yb", "Lu", "Hf", "Ta", "W", "Re", "Os", "Ir", "Pt", "Au", "Hg", "Tl", "Pb", "Bi", "Po", "At", "Rn", "Fr", "Ra", "Ac", "Th", "Pa", "U", "Np", "Pu", "Am", "Cm", "Bk", "Cf", "Es", "Fm", "Md", "No", "Lr", "Rf",
    "Db", "Sg", "Bh", "Hs", "Mt", "Ds", "Rg", "Cn", "Nh", "Fl", "Mc", "Lv", "Ts", "Og",
];
/// Heavy hydrogen has signs of its own.
fn element_of(sign: &str) -> Option<u8> {
    if ["D", "T"].iter().any(|h| h.eq_ignore_ascii_case(sign)) {
        return Some(1);
    }
    SYMBOLS.iter().position(|s| s.eq_ignore_ascii_case(sign)).map(|i| i as u8 + 1)
}

/// How far an atom reaches to a bonded neighbor, in angstrom, from Cordero et
/// al. 2008. Metals have none here: only the file can say what they hold on to.
fn reach(element: u8) -> Option<f32> {
    Some(match element {
        1 => 0.31,
        5 => 0.84,
        6 => 0.76,
        7 => 0.71,
        8 => 0.66,
        9 => 0.57,
        14 => 1.11,
        15 => 1.07,
        16 => 1.05,
        17 => 1.02,
        32 | 34 | 35 => 1.20,
        33 => 1.19,
        52 => 1.38,
        53 => 1.39,
        _ => return None,
    })
}

/// Columns of a line, counted from 0. Nothing if the line is shorter.
fn cut(line: &str, from: usize, to: usize) -> &str {
    line.get(from..to.min(line.len())).unwrap_or("").trim()
}
fn starts(text: &str, with: &str) -> bool {
    text.get(..with.len()).is_some_and(|t| t.eq_ignore_ascii_case(with))
}
fn place(x: &str, y: &str, z: &str) -> Option<Vec3> {
    let at = Vec3::new(x.parse().ok()?, y.parse().ok()?, z.parse().ok()?);
    (at.is_finite() && at.abs().max_element() <= FURTHEST).then_some(at)
}
/// At most so many letters, on one line.
fn short(text: &str, most: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    if text.chars().count() <= most { text } else { text.chars().take(most - 1).chain(['…']).collect() }
}
/// Short words that are no abbreviations. After those of the first list A is a word too, and not a letter.
const JOINING: [&str; 16] = ["OF", "THE", "AND", "FOR", "TO", "IN", "WITH", "BY", "FROM", "AT", "ON", "AN", "OR", "AS", "IS", "VIA"];
const PLAIN: [&str; 38] = [
    "ONE", "TWO", "SIX", "TEN", "ITS", "ARE", "WAS", "HAS", "NOT", "BUT", "NON", "PER", "ALL", "ANY", "HOW", "WHY", "NEW", "OLD", "LOW", "BIG", "KEY", "DUE", "OUT", "OFF", "USE", "ION", "GAS", "ICE", "RED", "EGG", "HEN", "RAT", "PIG", "COW", "DOG", "EYE", "END", "BOX",
];
/// Older files are written in capitals only. Abbreviations stay as they are.
fn calm(text: &str) -> String {
    if text.chars().any(char::is_lowercase) {
        return text.into();
    }
    let mut after_small = false;
    let mut word = |w: &str| {
        // "OF A NEW" has the small word, "CHAIN A" the letter.
        let small = JOINING.contains(&w) || (w == "A" && after_small);
        after_small = small;
        if small || PLAIN.contains(&w) || (w.len() > 3 && w.contains(['A', 'E', 'I', 'O', 'U', 'Y'])) { w.to_lowercase() } else { w.into() }
    };
    text.split_inclusive(|c: char| !c.is_alphabetic()).map(|part| match part.char_indices().next_back() {
        Some((i, c)) if !c.is_alphabetic() => word(&part[..i]) + &part[i..],
        _ => word(part),
    }).collect()
}
fn upper_first(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map(|c| c.to_uppercase().chain(letters).collect()).unwrap_or_default()
}
fn method_of(way: &str, resolution: &str) -> String {
    let way = upper_first(&calm(&short(way, 80))).replace("X-RAY", "X-ray");
    match resolution.parse::<f32>() {
        Ok(r) if r.is_finite() && r > 0.0 && r < 100.0 && !way.is_empty() => format!("{way}, {} Å", (r * 100.0).round() / 100.0),
        _ => way,
    }
}
/// The archive's names: 1CRN, and the longer pdb_00001crn.
fn entry_id(id: &str) -> Option<String> {
    let id = id.trim();
    if id.len() == 12 && starts(id, "pdb_") && id[4..].bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Some(id.to_lowercase());
    }
    (id.len() == 4 && id.as_bytes()[0].is_ascii_digit() && id.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| id.to_uppercase())
}
fn thousands(n: usize) -> String {
    let digits = n.to_string();
    digits.char_indices().flat_map(|(i, c)| (i > 0 && (digits.len() - i) % 3 == 0).then_some(',').into_iter().chain([c])).collect()
}
fn check_count(n: usize) -> Result<(), String> {
    if n > MOST_ATOMS { Err(format!("This molecule has {} atoms, and {} is the most that can be used. Choose a smaller one, or a file with only some of its chains.", thousands(n), thousands(MOST_ATOMS))) } else { Ok(()) }
}

/// Boxes in space with what is in them, to find neighbors quickly.
pub(crate) struct Grid {
    size: f32,
    boxes: HashMap<[i32; 3], Vec<u32>>,
}
impl Grid {
    pub(crate) fn new(size: f32, of: impl Iterator<Item = (u32, Vec3)>) -> Self {
        let mut grid = Self { size, boxes: HashMap::new() };
        for (i, p) in of {
            grid.boxes.entry(grid.which(p)).or_default().push(i);
        }
        grid
    }
    fn which(&self, p: Vec3) -> [i32; 3] {
        (p / self.size).floor().as_ivec3().to_array()
    }
    /// All that can be within one size of a box, and some more.
    pub(crate) fn near(&self, p: Vec3) -> impl Iterator<Item = u32> + '_ {
        let [x, y, z] = self.which(p);
        (0..27).filter_map(move |i| self.boxes.get(&[x + i % 3 - 1, y + i / 3 % 3 - 1, z + i / 9 - 1])).flatten().copied()
    }
}

// ---- SDF ----

fn read_sdf(text: &str) -> Result<Chem, String> {
    let mut lines = text.lines();
    let mut head = || lines.next().unwrap_or("");
    let (title, program, _, counts) = (head(), head(), head(), head());
    let (Ok(atoms), Ok(bonds)) = (cut(counts, 0, 3).parse::<usize>(), cut(counts, 3, 6).parse::<usize>()) else {
        return Err("The number of atoms in this SDF file cannot be read.".into());
    };
    if atoms == 0 {
        return Err("There are no atoms in this file.".into());
    }
    let mut chem = Chem::default();
    // Places that are no element, such as those for any remainder, are left out.
    let mut now = vec![];
    for _ in 0..atoms {
        let line = lines.next().ok_or("This SDF file ends too early. Get it again.")?;
        let at = place(cut(line, 0, 10), cut(line, 10, 20), cut(line, 20, 30)).ok_or("An atom in this SDF file has no usable position.")?;
        let element = element_of(cut(line, 31, 34));
        now.push(element.map(|_| chem.atoms.len() as u32));
        if let Some(element) = element {
            chem.atoms.push(Atom { at, element, name: String::new(), group: 0 });
        }
    }
    if chem.atoms.is_empty() {
        return Err("There are no atoms of a known element in this file.".into());
    }
    if chem.atoms.len() < atoms {
        chem.notes.push(match atoms - chem.atoms.len() {
            1 => "One atom is of no known element and was left out.".into(),
            n => format!("{n} atoms are of no known element and were left out."),
        });
    }
    // Some real molecules are flat, and then the file has to say that it means a shape in space.
    let says = cut(program, 20, 22);
    if chem.atoms.len() > 1 && !says.eq_ignore_ascii_case("3D") && chem.atoms.iter().all(|a| a.at.z == 0.0) && (atoms > 3 || says.eq_ignore_ascii_case("2D")) {
        return Err("This file has only a flat drawing of the molecule. Get a file with its 3D shape, or fetch the molecule by its name.".into());
    }
    for _ in 0..bonds {
        let line = lines.next().ok_or("This SDF file ends too early. Get it again.")?;
        let end = |from: usize| cut(line, from, from + 3).parse::<usize>().ok().and_then(|i| now.get(i.wrapping_sub(1)).copied());
        let (Some(a), Some(b)) = (end(0), end(3)) else { return Err("A bond in this SDF file leads to an atom that is not there.".into()) };
        if let (Some(a), Some(b)) = (a, b).to_owned() && a != b {
            chem.bonds.push([a.min(b), a.max(b)]);
        }
    }
    chem.bonds.sort_unstable();
    chem.bonds.dedup();
    if bonds == 0 {
        let alone = vec![""; chem.atoms.len()];
        chem.bonds = near_bonds(&chem.atoms, &alone, true, &chem.bonds, |_, _| false)?;
    }

    let mut fields: HashMap<&str, &str> = HashMap::new();
    let mut more = false;
    while let Some(line) = lines.next() {
        if line.starts_with("$$$$") {
            more = lines.any(|l| !l.trim().is_empty());
            break;
        }
        if let Some((_, rest)) = line.strip_prefix('>').and_then(|l| l.split_once('<'))
            && let Some((name, _)) = rest.split_once('>')
        {
            fields.insert(name, lines.next().unwrap_or("").trim());
        }
    }
    if more {
        chem.notes.push("The file holds several molecules. Only the first is used.".into());
    }
    let number = fields.get("PUBCHEM_COMPOUND_CID").filter(|n| !n.is_empty() && n.len() < 12 && n.bytes().all(|b| b.is_ascii_digit()));
    let named = ["PUBCHEM_IUPAC_TRADITIONAL_NAME", "PUBCHEM_IUPAC_NAME"].iter().filter_map(|k| fields.get(k)).find(|t| !t.is_empty());
    let title = short(named.copied().unwrap_or(title), 300);
    if let Some(n) = number {
        (chem.source, chem.id, chem.method) = (Source::Compound, n.to_string(), "Computed 3D shape".into());
    }
    chem.title = match number {
        Some(n) if title.is_empty() || title == *n => format!("Compound {n}"),
        _ if title.is_empty() => "Molecule".into(),
        _ => title,
    };
    chem.units = vec![Unit { key: "1".into(), shown: short(&chem.title, 90), kind: UnitKind::Small }];
    chem.groups = vec![Group { name: String::new(), number: 1, unit: 0, sort: Sort::Other }];
    Ok(chem)
}

// ---- What mmCIF and PDB have in common ----

struct Row<'a> {
    at: Vec3,
    element: u8,
    name: &'a str,
    /// The letter of an alternative place, or nothing.
    alt: &'a str,
    share: f32,
    comp: &'a str,
    chain: &'a str,
    /// The chain as people call it.
    called: &'a str,
    seq: &'a str,
    ins: &'a str,
    /// Written as something that is not part of a chain.
    apart: bool,
    /// Goes up where a chain ends.
    part: u32,
}
/// A residue: chain, number, and the letter after the number.
type Spot<'a> = (&'a str, &'a str, &'a str);
struct Link<'a> {
    ends: [(Spot<'a>, &'a str, &'a str); 2],
    /// Only a hydrogen bond.
    weak: bool,
}
#[derive(Clone, Copy, PartialEq)]
enum Being {
    Chain,
    Sugars,
    Single,
}

#[derive(Default)]
struct Raw<'a> {
    source: Source,
    id: String,
    title: String,
    method: String,
    rows: Vec<Row<'a>>,
    links: Vec<Link<'a>>,
    /// The file lists everything that is held together across residues.
    links_known: bool,
    /// Numbers of atoms that hold together, and the number of each row.
    pairs: Vec<[&'a str; 2]>,
    serials: HashMap<&'a str, u32>,
    comp_bonds: HashMap<&'a str, Vec<[&'a str; 2]>>,
    runs: Vec<(Fold, Spot<'a>, Spot<'a>)>,
    /// What each chain is, if the file says so.
    beings: HashMap<&'a str, Being>,
    chain_names: HashMap<&'a str, String>,
    comp_names: HashMap<&'a str, String>,
    /// Whether chain names are unique even for ligands, as in mmCIF.
    own_chains: bool,
    water: HashSet<Spot<'a>>,
    placeless: usize,
    nameless: usize,
    models: usize,
    copies: bool,
    cut_off: bool,
}

const WATER: [&str; 9] = ["HOH", "DOD", "WAT", "H2O", "SOL", "TIP", "TIP3", "TIP4", "TP3"];
const AMINO: [&str; 26] = ["ALA", "ARG", "ASN", "ASP", "CYS", "GLN", "GLU", "GLY", "HIS", "ILE", "LEU", "LYS", "MET", "PHE", "PRO", "SER", "THR", "TRP", "TYR", "VAL", "MSE", "SEC", "PYL", "UNK", "ASX", "GLX"];
const SUGARS: [&str; 26] = ["NAG", "NDG", "BMA", "MAN", "FUC", "FUL", "GAL", "GLA", "GLC", "BGC", "SIA", "SLB", "XYP", "XYS", "NGA", "A2G", "BDP", "GCU", "IDS", "SGN", "RAM", "FRU", "RIB", "ARA", "AHR", "GCS"];

/// What people call the things that are often in files.
fn everyday(comp: &str) -> Option<&'static str> {
    Some(match comp {
        "HEM" | "HEB" | "HEC" => "heme",
        "SO4" => "sulfate",
        "PO4" => "phosphate",
        "NO3" => "nitrate",
        "GOL" => "glycerol",
        "EDO" => "ethylene glycol",
        "PEG" | "PGE" | "PG4" | "1PE" => "polyethylene glycol",
        "ACT" => "acetate",
        "CIT" | "FLC" => "citrate",
        "DMS" => "DMSO",
        "ATP" | "ADP" | "AMP" | "GTP" | "GDP" | "GMP" | "FAD" | "FMN" => return None,
        "NAD" | "NAI" => "NAD",
        "NAP" | "NDP" => "NADP",
        "CLA" => "chlorophyll a",
        "CHL" => "chlorophyll b",
        "RET" => "retinal",
        "BTN" => "biotin",
        "CLR" => "cholesterol",
        "ZN" => "zinc",
        "MG" => "magnesium",
        "CA" => "calcium",
        "NA" => "sodium",
        "K" => "potassium",
        "CL" => "chloride",
        "BR" => "bromide",
        "IOD" => "iodide",
        "F" => "fluoride",
        "FE" | "FE2" => "iron",
        "MN" => "manganese",
        "CU" | "CU1" => "copper",
        "CO" => "cobalt",
        "NI" => "nickel",
        "CD" => "cadmium",
        "HG" => "mercury",
        "NAG" | "NDG" => "N-acetylglucosamine",
        "MAN" | "BMA" => "mannose",
        "FUC" | "FUL" => "fucose",
        "GAL" | "GLA" => "galactose",
        "GLC" | "BGC" => "glucose",
        "SIA" => "sialic acid",
        _ => return None,
    })
}
/// A, DA, ADE and the names that other programs give to the ends, such as DA5.
fn is_base(comp: &str) -> bool {
    let comp = if comp.len() > 1 { comp.trim_end_matches(['3', '5']) } else { comp };
    matches!(comp, "A" | "C" | "G" | "U" | "T" | "I" | "N" | "DA" | "DC" | "DG" | "DT" | "DU" | "DI" | "DN" | "RA" | "RC" | "RG" | "RU" | "ADE" | "GUA" | "CYT" | "THY" | "URA")
}
/// Older files have a star where newer ones have a prime.
fn atom_name(name: &str) -> String {
    name.chars().filter(|c| !c.is_control() && !c.is_whitespace()).take(12).map(|c| if c == '*' { '\'' } else { c }).collect()
}

impl<'a> Raw<'a> {
    /// Takes an atom, unless it is water or cannot be used.
    fn add(&mut self, at: Option<Vec3>, element: Option<u8>, row: Row<'a>) {
        if WATER.contains(&row.comp) {
            self.water.insert((row.chain, row.seq, row.ins));
            return;
        }
        match (at, element) {
            (None, _) => self.placeless += 1,
            (_, None) => self.nameless += 1,
            (Some(at), Some(element)) => self.rows.push(Row { at, element, ..row }),
        }
    }

    /// Rows by residue, each only at its most likely place.
    fn residues(&self, moved: &mut usize) -> Vec<Vec<u32>> {
        let spot = |r: &Row<'a>| ((r.chain, r.seq, r.ins), r.part * !self.own_chains as u32);
        let mut all: Vec<Vec<u32>> = vec![];
        let mut known: HashMap<_, usize> = HashMap::new();
        let mut names = HashSet::new();
        let mut last = usize::MAX;
        for (i, r) in self.rows.iter().enumerate() {
            let new = (all.len(), r.comp, r.name, r.alt);
            let mut at = *known.entry(spot(r)).or_insert(all.len());
            // Numbers begin again in very large files. The same atom a second time is another residue.
            if at != last && at < all.len() && names.contains(&(at, r.comp, r.name, r.alt)) {
                at = all.len();
                known.insert(spot(r), at);
            }
            if at == all.len() {
                all.push(vec![]);
            }
            names.insert((at, new.1, new.2, new.3));
            all[at].push(i as u32);
            last = at;
        }
        let mut out = Vec::with_capacity(all.len());
        for mut rows in all {
            let row = |i: &u32| &self.rows[*i as usize];
            let mut places: BTreeMap<&str, (f32, f32)> = BTreeMap::new();
            for r in rows.iter().map(row).filter(|r| !r.alt.is_empty()) {
                let p = places.entry(r.alt).or_default();
                *p = (p.0 + r.share, p.1 + 1.0);
            }
            let share = |p: &(f32, f32)| p.0 / p.1;
            let best = places.iter().rev().max_by(|a, b| share(a.1).total_cmp(&share(b.1))).map(|p| *p.0);
            *moved += (places.len() > 1) as usize;
            rows.retain(|i| row(i).alt.is_empty() || Some(row(i).alt) == best);
            // Two things may share a number, such as a ligand and a residue without a chain letter.
            while let Some(first) = rows.first() {
                let comp = row(first).comp;
                let (same, rest) = rows.into_iter().partition(|i| row(i).comp == comp);
                out.push(same);
                rows = rest;
            }
        }
        out
    }

    fn find(&self, rows: &[u32], name: &str) -> Option<&Row<'a>> {
        rows.iter().map(|i| &self.rows[*i as usize]).find(|r| r.name == name || (name.ends_with('\'') && r.name.len() == name.len() && r.name.ends_with('*') && r.name[..name.len() - 1] == name[..name.len() - 1]))
    }
    /// Whether the chain goes on from one residue to the next.
    fn goes_on(&self, a: &[u32], b: &[u32]) -> bool {
        STEPS.iter().any(|(from, to, most, own)| matches!((self.find(a, from), self.find(b, to)), (Some(p), Some(q)) if p.chain == q.chain && p.at.distance(q.at) < *most) && self.find(a, own[0]).is_some() && self.find(b, own[1]).is_some())
    }
    fn sort(&self, rows: &[u32]) -> Sort {
        let first = &self.rows[rows[0] as usize];
        let carbon = self.find(rows, "CA").is_some_and(|r| r.element == 6);
        if is_base(first.comp) || ["C1'", "C3'", "C4'"].iter().all(|n| self.find(rows, n).is_some()) {
            Sort::Nucleic
        } else if AMINO.contains(&first.comp) || (carbon && (rows.len() == 1 || (self.find(rows, "N").is_some() && self.find(rows, "C").is_some()))) {
            Sort::Amino
        } else {
            Sort::Other
        }
    }
}
/// The longest links along a chain, in angstrom.
const PEPTIDE: f32 = 1.9;
const PHOSPHATE: f32 = 2.1;
/// What holds one link of a chain to the next, and an atom that each of the two must have.
/// Links that are fused to one, as where some proteins glow, number their atoms: N1, CA1 up to CA3, C3.
const STEPS: [(&str, &str, f32, [&str; 2]); 5] = [
    ("C", "N", PEPTIDE, ["C", "N"]),
    ("C", "N1", PEPTIDE, ["C", "CA1"]),
    ("C3", "N", PEPTIDE, ["CA3", "N"]),
    ("C3", "N1", PEPTIDE, ["CA3", "CA1"]),
    ("O3'", "P", PHOSPHATE, ["O3'", "P"]),
];

fn put_together(raw: Raw) -> Result<Chem, String> {
    if raw.rows.is_empty() {
        return Err(if raw.water.is_empty() { "There are no atoms with a usable position in this file." } else { "There is only water in this file, and water is always left out. Choose a file with another molecule." }.into());
    }
    let mut moved = 0;
    let residues = raw.residues(&mut moved);
    check_count(residues.iter().map(Vec::len).sum())?;
    let first = |i: usize| &raw.rows[residues[i][0] as usize];
    let n = residues.len();

    // What belongs to a chain. Where the file does not say it, a residue does if it is
    // written as one, or holds on to one before or after it.
    let mut sorts: Vec<Sort> = residues.iter().map(|r| raw.sort(r)).collect();
    let on: Vec<bool> = (0..n).map(|i| i > 0 && raw.goes_on(&residues[i - 1], &residues[i])).collect();
    let mut chained: Vec<bool> = (0..n)
        .map(|i| {
            let same = |j: usize| sorts.get(j).is_some_and(|s| *s == sorts[i]);
            let held = (on[i] && same(i - 1)) || (i + 1 < n && on[i + 1] && same(i + 1));
            sorts[i] != Sort::Other && ((!first(i).apart && (sorts[i] == Sort::Amino || is_base(first(i).comp))) || held)
        })
        .collect();
    (1..n).for_each(|i| chained[i] |= on[i] && chained[i - 1]);
    (1..n).rev().for_each(|i| chained[i - 1] |= on[i] && chained[i]);
    for i in 0..n {
        if let Some(being) = raw.beings.get(first(i).chain) {
            chained[i] = *being == Being::Chain;
        }
        // An amino acid on its own has no backbone that could be drawn.
        if !chained[i] {
            sorts[i] = Sort::Other;
        }
    }

    // Chains first, then everything else, in the order of the file.
    struct Made<'a> {
        key: String,
        chain: &'a str,
        called: &'a str,
        chained: bool,
        has: Vec<usize>,
    }
    let mut made: Vec<Made> = vec![];
    let mut open: HashMap<(&str, bool), (usize, u32, i32)> = HashMap::new();
    let mut kind_now = Sort::Amino;
    for i in (0..n).filter(|i| chained[*i]) {
        let (r, number) = (first(i), number_of(first(i).seq));
        if sorts[i] != Sort::Other {
            kind_now = sorts[i];
        } else if i + 1 < n && on[i + 1] && sorts[i + 1] != Sort::Other {
            kind_now = sorts[i + 1];
        }
        let bases = !raw.own_chains && kind_now == Sort::Nucleic;
        let at = match open.get(&(r.chain, bases)) {
            // Some files end a chain at every gap. It is another one if the numbers begin again.
            Some((at, part, last)) if raw.own_chains || *part == r.part || (!r.chain.is_empty() && number > *last) => *at,
            _ => {
                made.push(Made { key: if r.chain.is_empty() { "chain".into() } else { r.chain.into() }, chain: r.chain, called: r.called, chained: true, has: vec![] });
                made.len() - 1
            }
        };
        open.insert((r.chain, bases), (at, r.part, number));
        made[at].has.push(i);
    }
    let polymers: HashSet<&str> = made.iter().map(|m| m.chain).collect();
    let single = made.len();
    for i in (0..n).filter(|i| !chained[*i]) {
        let r = first(i);
        let sweet = |j: usize| SUGARS.contains(&first(j).comp) || raw.beings.get(first(j).chain) == Some(&Being::Sugars);
        let close = |j: &usize| residues[i].iter().any(|a| residues[*j].iter().any(|b| raw.rows[*a as usize].at.distance(raw.rows[*b as usize].at) < 1.7));
        if let Some(m) = made[single..].last_mut()
            && sweet(i)
            && m.chain == r.chain
            && m.has.iter().all(|j| sweet(*j))
            && (raw.beings.get(r.chain) == Some(&Being::Sugars) || m.has.iter().rev().take(8).any(close))
        {
            m.has.push(i);
            continue;
        }
        let key = if raw.own_chains && !r.chain.is_empty() && !polymers.contains(r.chain) { r.chain.into() } else { [r.comp, r.seq, r.ins, r.chain].iter().filter(|t| !t.is_empty()).copied().collect::<Vec<_>>().join("-") };
        made.push(Made { key, chain: r.chain, called: r.called, chained: false, has: vec![i] });
    }

    let mut chem = Chem { source: raw.source, id: raw.id.clone(), method: raw.method.clone(), ..Chem::default() };
    let (mut keys, mut turns) = (HashSet::new(), HashMap::new());
    for m in &made {
        let count = |s: Sort| m.has.iter().filter(|i| sorts[**i] == s).count();
        let r = first(m.has[0]);
        let kind = match (count(Sort::Amino), count(Sort::Nucleic)) {
            (0, 0) if SUGARS.contains(&r.comp) || raw.beings.get(m.chain) == Some(&Being::Sugars) => UnitKind::Sugar,
            (0, 0) if m.has.len() == 1 && residues[m.has[0]].len() == 1 => UnitKind::Ion,
            (0, 0) => UnitKind::Ligand,
            (a, b) if a >= b => UnitKind::Protein,
            _ => UnitKind::Nucleic,
        };
        let shown = if m.chained {
            let sugar = m.has.iter().filter(|i| raw.find(&residues[**i], "O2'").is_some()).count();
            let plain = match kind {
                UnitKind::Protein => "protein",
                UnitKind::Nucleic if sugar * 2 > m.has.len() => "RNA",
                UnitKind::Nucleic => "DNA",
                _ => "chain",
            };
            // The whole sequence is written out for DNA, which says little in a list.
            let named = raw.chain_names.get(m.chain).map(|t| calm(&short(t, 90))).filter(|t| !t.is_empty() && !t.contains("5'-") && !t.contains("(*"));
            let named = named.as_deref().unwrap_or(plain);
            if m.called.is_empty() { upper_first(named) } else { format!("Chain {}, {named}", m.called) }
        } else if m.has.len() > 1 {
            let z = first(m.has[m.has.len() - 1]);
            format!("Sugar chain {} {} to {} {}", r.comp, r.seq, z.comp, z.seq)
        } else {
            let named = everyday(r.comp).map(String::from).or_else(|| raw.comp_names.get(r.comp).map(|t| calm(&short(t, 200))).filter(|t| !t.is_empty() && t.len() <= 60 && !t.eq_ignore_ascii_case(r.comp)));
            let called = format!("{} {}{}", if r.comp.is_empty() { "Ligand" } else { r.comp }, r.seq, r.ins);
            named.map_or(called.clone(), |t| format!("{called} ({t})"))
        };
        let key: String = short(&m.key, 40).chars().map(|c| if c == ',' || c.is_whitespace() { '_' } else { c }).collect();
        chem.units.push(Unit { key: only_one(&key, ".", "", &mut keys, &mut turns), shown: short(&shown, 120), kind });
    }
    // The same ligand is often in every chain with the same number.
    let mut times: HashMap<String, usize> = HashMap::new();
    chem.units.iter().for_each(|u| *times.entry(u.shown.clone()).or_default() += 1);
    let (mut seen, mut turns) = (HashSet::new(), HashMap::new());
    for (u, m) in chem.units.iter_mut().zip(&made) {
        if times[&u.shown] > 1 && !m.chained && !m.called.is_empty() {
            let (a, b) = u.shown.split_once(" (").map_or((u.shown.as_str(), String::new()), |(a, b)| (a, format!(" ({b}")));
            u.shown = format!("{a} in chain {}{b}", short(m.called, 10));
        }
        u.shown = only_one(&u.shown, " (", ")", &mut seen, &mut turns);
    }
    if let [unit] = &mut chem.units[..]
        && single == 0
    {
        unit.kind = UnitKind::Small;
    }

    let mut alts = vec![];
    let mut now: HashMap<u32, u32> = HashMap::new();
    let mut spots: HashMap<Spot, u32> = HashMap::new();
    for (unit, m) in made.iter().enumerate() {
        for i in &m.has {
            let (r, group) = (first(*i), chem.groups.len() as u32);
            spots.entry((r.chain, r.seq, r.ins)).or_insert(group);
            chem.groups.push(Group { name: atom_name(r.comp), number: number_of(r.seq), unit: unit as u32, sort: sorts[*i] });
            for row in &residues[*i] {
                let r = &raw.rows[*row as usize];
                now.insert(*row, chem.atoms.len() as u32);
                alts.push(r.alt);
                chem.atoms.push(Atom { at: r.at, element: r.element, name: atom_name(r.name), group });
            }
        }
    }

    chem.bonds = bonds(&raw, &chem, &alts, &now, &spots)?;
    chem.rungs = rungs(&raw, &chem, &spots);
    chem.runs = stated_runs(&raw, &chem, &made.iter().map(|m| m.chain).collect::<Vec<_>>(), &spots);
    if chem.runs.is_empty() {
        chem.runs = folds(&chem);
    }

    let title = upper_first(&calm(&short(&raw.title, 300)));
    chem.title = if !title.is_empty() { title } else if !chem.id.is_empty() { chem.id.clone() } else { "Molecule".into() };
    let mut note = |when: bool, text: String| when.then(|| chem.notes.push(text));
    let several = |n: usize, one: &str, more: &str| if n == 1 { format!("One {one}") } else { format!("{} {more}", thousands(n)) };
    note(raw.models > 1, format!("The file holds {} models of the same molecule. Only the first is used.", thousands(raw.models)));
    note(!raw.water.is_empty(), several(raw.water.len(), "water molecule was left out.", "water molecules were left out."));
    note(moved > 0, several(moved, "residue is", "residues are") + " known in more than one place. Only the most likely one is used.");
    note(raw.placeless > 0, several(raw.placeless, "atom has no usable position and was left out.", "atoms have no usable position and were left out."));
    note(raw.nameless > 0, several(raw.nameless, "atom is of no known element and was left out.", "atoms are of no known element and were left out."));
    note(raw.copies, "In nature several copies of this form a larger whole. The file holds only one, and only this one is used.".into());
    note(raw.cut_off, "The file ends in the middle of a line, so a part of it may be missing.".into());
    Ok(chem)
}

/// Adds a number if there is one of that name already.
fn only_one(name: &str, before: &str, after: &str, seen: &mut HashSet<String>, turns: &mut HashMap<String, usize>) -> String {
    let mut out = name.to_string();
    let turn = turns.entry(out.clone()).or_insert(1);
    while !seen.insert(out.clone()) {
        *turn += 1;
        out = format!("{name}{before}{turn}{after}");
    }
    out
}

fn bonds(raw: &Raw, chem: &Chem, alts: &[&str], now: &HashMap<u32, u32>, spots: &HashMap<Spot, u32>) -> Result<Vec<[u32; 2]>, String> {
    let (atoms, of) = (&chem.atoms, chem.atoms_of());
    let find = |g: usize, name: &str| atoms[of[g].clone()].iter().position(|a| a.name == name).map(|i| of[g].start + i);
    let far = |a: usize, b: usize| atoms[a].at.distance(atoms[b].at);
    let mut out: Vec<[u32; 2]> = vec![];
    // Gives how many there are so far.
    let mut hold = |a: usize, b: usize| {
        if a != b {
            out.push([a.min(b) as u32, a.max(b) as u32])
        }
        out.len()
    };
    let crowded = "The atoms in this file are too close together to tell what holds on to what.";

    let comps: HashMap<String, Vec<[String; 2]>> = raw.comp_bonds.iter().map(|(c, b)| (atom_name(c), b.iter().map(|b| b.map(atom_name)).collect())).collect();
    let mut told = vec![false; atoms.len()];
    for (g, group) in chem.groups.iter().enumerate().filter(|(g, _)| of[*g].len() > 1) {
        let Some(list) = comps.get(&group.name) else { continue };
        let here: HashMap<&str, usize> = of[g].clone().map(|i| (atoms[i].name.as_str(), i)).collect();
        for [a, b] in list {
            let ends = (here.get(a.as_str()), here.get(b.as_str()));
            [ends.0, ends.1].into_iter().flatten().for_each(|i| told[*i] = true);
            if let (Some(a), Some(b)) = ends
                && hold(*a, *b) > MOST_BONDS
            {
                return Err(crowded.into());
            }
        }
    }
    // Numbers can be cut off or begin again in large files, so the distance has to make sense too.
    for p in &raw.pairs {
        if let [Some(a), Some(b)] = p.map(|s| raw.serials.get(s).and_then(|r| now.get(r)).map(|i| *i as usize))
            && far(a, b) < 4.0
        {
            hold(a, b);
        }
    }
    for link in raw.links.iter().filter(|l| !l.weak) {
        let end = |(spot, name, alt): &(Spot, &str, &str)| find(*spots.get(spot)? as usize, &atom_name(name)).filter(|i| alt.is_empty() || alts[*i].is_empty() || alts[*i] == *alt);
        if let (Some(a), Some(b)) = (end(&link.ends[0]), end(&link.ends[1]))
            && far(a, b) < 4.0
        {
            hold(a, b);
        }
    }
    for g in (1..chem.groups.len()).filter(|g| chem.groups[*g].unit == chem.groups[g - 1].unit) {
        for (from, to, most, own) in STEPS {
            if let (Some(a), Some(b)) = (find(g - 1, from), find(g, to))
                && far(a, b) < most
                && find(g - 1, own[0]).is_some()
                && find(g, own[1]).is_some()
            {
                hold(a, b);
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    let out = near_bonds(atoms, alts, !raw.links_known, &out, |a, b| told[a] && told[b])?;
    if out.len() > MOST_BONDS { Err(crowded.into()) } else { Ok(out) }
}

/// Adds the bonds that can be told from how close two atoms are. `across` also
/// between groups. `told` are pairs in one group for which the file already said it.
fn near_bonds(atoms: &[Atom], alts: &[&str], across: bool, known: &[[u32; 2]], told: impl Fn(usize, usize) -> bool) -> Result<Vec<[u32; 2]>, String> {
    let grid = Grid::new(3.3, atoms.iter().enumerate().map(|(i, a)| (i as u32, a.at)));
    // Real matter has about four in a box of this size.
    if grid.boxes.values().any(|b| b.len() > 80) {
        return Err("Too many atoms in this file are at the same place, so it cannot be a real molecule.".into());
    }
    let mut out = known.to_vec();
    let mut held = vec![false; atoms.len()];
    known.iter().flatten().for_each(|i| held[*i as usize] = true);
    for (i, a) in atoms.iter().enumerate() {
        let Some(r) = reach(a.element) else { continue };
        let others = grid.near(a.at).map(|j| j as usize).filter_map(|j| {
            let b = &atoms[j];
            let (same, d) = (a.group == b.group, a.at.distance(b.at));
            // Residues that only lie close are not joined, so the measure is stricter between them.
            let most = r + reach(b.element)? + if same { 0.45 } else { 0.25 };
            let apart = !alts[i].is_empty() && !alts[j].is_empty() && alts[i] != alts[j];
            (i != j && b.element != 1 && d > 0.4 && d < most && !apart && (same || (across && a.element != 1)) && !(same && told(i, j))).then_some((j, d))
        });
        if a.element == 1 {
            if !held[i] && let Some((j, _)) = others.min_by(|p, q| p.1.total_cmp(&q.1)) {
                out.push([i.min(j) as u32, i.max(j) as u32]);
            }
        } else {
            out.extend(others.filter(|(j, _)| i < *j).map(|(j, _)| [i as u32, j as u32]));
        }
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

// ---- Bases that face each other ----

fn rungs(raw: &Raw, chem: &Chem, spots: &HashMap<Spot, u32>) -> Vec<[u32; 2]> {
    struct Base {
        group: u32,
        /// With two rings, as A and G.
        large: bool,
        one: Vec3,
        three: Vec3,
        flat: Vec3,
        two: Option<Vec3>,
        six: Option<Vec3>,
    }
    let of = chem.atoms_of();
    let bases: Vec<Base> = (0..chem.groups.len())
        .filter(|g| chem.groups[*g].sort == Sort::Nucleic)
        .filter_map(|g| {
            let find = |name: &str| chem.atoms[of[g].clone()].iter().find(|a| a.name == name).map(|a| a.at);
            let (one, three) = (find("N1")?, find("N3")?);
            Some(Base { group: g as u32, large: find("N9").is_some(), one, three, flat: (three - one).cross(find("C5")? - one).normalize_or_zero(), two: find("O2"), six: find("O6") })
        })
        .collect();
    let grid = Grid::new(5.0, bases.iter().enumerate().filter(|b| !b.1.large).map(|(i, b)| (i as u32, b.three)));
    let mut found = vec![];
    for a in bases.iter().filter(|b| b.large) {
        for b in grid.near(a.one).map(|j| &bases[j as usize]) {
            let (d, way) = (a.one.distance(b.three), (b.three - a.one).normalize_or_zero());
            // G and U are shifted against each other, so two other pairs of atoms meet.
            let shifted = matches!((a.six, b.two), (Some(six), Some(two)) if six.distance(b.three) < 3.4 && two.distance(a.one) < 3.4);
            // Neighbors in a stack are as close, but above each other.
            if (d < 3.5 || (shifted && d < 4.5)) && d > 2.0 && a.flat.dot(b.flat).abs() > 0.7 && way.dot(a.flat).abs() < 0.5 && way.dot(b.flat).abs() < 0.5 {
                found.push((d, [a.group.min(b.group), a.group.max(b.group)]));
            }
        }
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    // Unusual pairs are only taken if the file names two hydrogen bonds for them.
    let mut hints: BTreeMap<[u32; 2], usize> = BTreeMap::new();
    for l in raw.links.iter().filter(|l| l.weak) {
        if let (Some(a), Some(b)) = (spots.get(&l.ends[0].0), spots.get(&l.ends[1].0))
            && a != b
            && [a, b].iter().all(|g| chem.groups[**g as usize].sort == Sort::Nucleic)
        {
            *hints.entry([*a.min(b), *a.max(b)]).or_default() += 1;
        }
    }
    let mut taken = HashSet::new();
    let all = found.into_iter().map(|f| f.1).chain(hints.into_iter().filter(|h| h.1 > 1).map(|h| h.0));
    let mut out: Vec<[u32; 2]> = all.filter(|p| !p.iter().any(|g| taken.contains(g)) && p.iter().all(|g| taken.insert(*g))).collect();
    out.sort_unstable();
    out
}

// ---- Helices and strands ----

/// `letters` are the chains of the units, as the file names them.
fn stated_runs(raw: &Raw, chem: &Chem, letters: &[&str], spots: &HashMap<Spot, u32>) -> Vec<Run> {
    let of = chem.groups_of();
    let amino = |g: usize| chem.groups[g].sort == Sort::Amino;
    // Protein and DNA may share a letter, and so may two chains whose numbers begin again.
    let mut units: HashMap<&str, Vec<usize>> = HashMap::new();
    for (unit, letter) in letters.iter().enumerate().filter(|(u, _)| of[*u].clone().any(amino)) {
        units.entry(letter).or_default().push(unit);
    }
    let runs = raw.runs.iter().filter_map(|(fold, a, b)| {
        let own = |s: &Spot| spots.get(s).map(|g| *g as usize).filter(|g| amino(*g)).map(|g| chem.groups[g].unit as usize);
        own(a).or_else(|| own(b)).into_iter().chain(units.get(a.0)?.iter().copied()).find_map(|unit| {
            // An end may be missing in the model. Then the nearest inside counts.
            let all = of[unit].clone();
            let at = |s: &Spot| spots.get(s).map(|g| *g as usize).filter(|g| all.contains(g));
            let from = at(a).or_else(|| all.clone().find(|g| chem.groups[*g].number >= number_of(a.1)))?;
            let to = at(b).or_else(|| all.clone().rev().find(|g| chem.groups[*g].number <= number_of(b.1)))?;
            (from < to).then_some(Run { from: from as u32, to: to as u32, fold: *fold })
        })
    });
    clean_runs(runs.collect())
}

/// Sorted and never over each other. The same strand is often listed twice, and helices win.
fn clean_runs(mut runs: Vec<Run>) -> Vec<Run> {
    runs.sort_by_key(|r| (r.from, r.to));
    let joined = |fold: Fold| {
        let mut out: Vec<Run> = vec![];
        for r in runs.iter().filter(|r| r.fold == fold) {
            match out.last_mut() {
                Some(last) if r.from <= last.to => last.to = last.to.max(r.to),
                _ => out.push(*r),
            }
        }
        out
    };
    let helices = joined(Fold::Helix);
    let mut out = helices.clone();
    for mut s in joined(Fold::Strand) {
        let first = helices.partition_point(|h| h.to < s.from);
        for h in helices[first..].iter().take_while(|h| h.from <= s.to) {
            if h.from > s.from + 1 {
                out.push(Run { to: h.from - 1, ..s });
            }
            s.from = h.to + 1;
        }
        if s.from < s.to {
            out.push(s);
        }
    }
    out.sort_by_key(|r| r.from);
    out
}

/// Finds helices and strands by the hydrogen bonds of the backbone, as Kabsch
/// and Sander described it in 1983.
fn folds(chem: &Chem) -> Vec<Run> {
    struct Bone {
        n: Vec3,
        ca: Vec3,
        c: Vec3,
        o: Vec3,
    }
    let of = chem.atoms_of();
    let n = chem.groups.len();
    let bones: Vec<Option<Bone>> = (0..n)
        .map(|g| {
            let find = |name: &str| chem.atoms[of[g].clone()].iter().find(|a| a.name == name).map(|a| a.at);
            if chem.groups[g].sort != Sort::Amino {
                return None;
            }
            Some(Bone { n: find("N")?, ca: find("CA")?, c: find("C")?, o: find("O").or_else(|| find("OXT"))? })
        })
        .collect();
    let on: Vec<bool> = (0..n).map(|g| g > 0 && chem.groups[g].unit == chem.groups[g - 1].unit && matches!((&bones[g - 1], &bones[g]), (Some(a), Some(b)) if a.c.distance(b.n) < 2.5)).collect();
    // From one to another along an unbroken chain.
    let whole = |from: usize, to: usize| to < n && (from + 1..=to).all(|g| on[g]);

    let grid = Grid::new(9.0, bones.iter().enumerate().filter_map(|(g, b)| Some((g as u32, b.as_ref()?.ca))));
    // The C=O of the first holds the N-H of the second.
    let mut held: HashSet<(usize, usize)> = HashSet::new();
    for d in (1..n).filter(|d| on[*d] && chem.groups[*d].name != "PRO") {
        let (Some(before), Some(b)) = (&bones[d - 1], &bones[d]) else { continue };
        let h = b.n + (before.c - before.o).normalize_or_zero() * 1.01;
        for a in grid.near(b.ca).map(|a| a as usize).filter(|a| *a != d && a + 1 != d) {
            let Some(q) = &bones[a] else { continue };
            let away = |p: Vec3, q: Vec3| 1.0 / p.distance(q).max(0.5);
            let energy = 0.42 * 0.20 * 332.0 * (away(q.o, b.n) + away(q.c, h) - away(q.o, h) - away(q.c, b.n));
            if energy < -0.5 {
                held.insert((a, d));
            }
        }
    }

    let mut is: Vec<Option<Fold>> = vec![None; n];
    let turn = |i: usize| held.contains(&(i, i + 4)) && whole(i, i + 4);
    for i in (1..n).filter(|i| turn(i - 1) && turn(*i)) {
        is[i..i + 4].fill(Some(Fold::Helix));
    }
    // Two residues side by side, in the same or in opposite directions.
    let mut sides: HashSet<(usize, usize, bool)> = HashSet::new();
    let has = |a: usize, b: usize| held.contains(&(a, b));
    for (a, b) in &held {
        for (i, j) in [(a + 1, *b), (*a, *b), (a + 1, b - 1)] {
            if i == 0 || j == 0 || i.abs_diff(j) < 3 || !whole(i - 1, i + 1) || !whole(j - 1, j + 1) {
                continue;
            }
            if (has(i - 1, j) && has(j, i + 1)) || (has(j - 1, i) && has(i, j + 1)) {
                sides.extend([(i, j, true), (j, i, true)]);
            }
            if (has(i, j) && has(j, i)) || (has(i - 1, j + 1) && has(j - 1, i + 1)) {
                sides.extend([(i, j, false), (j, i, false)]);
            }
        }
    }
    for (i, j, along) in &sides {
        if sides.contains(&(i + 1, if *along { j + 1 } else { j - 1 }, *along)) && on[i + 1] {
            for g in [*i, i + 1] {
                is[g].get_or_insert(Fold::Strand);
            }
        }
    }
    // One residue out of line does not end a strand.
    for g in 1..n.saturating_sub(1) {
        if is[g].is_none() && is[g - 1] == Some(Fold::Strand) && is[g + 1] == Some(Fold::Strand) && whole(g - 1, g + 1) {
            is[g] = Some(Fold::Strand);
        }
    }
    let mut out: Vec<Run> = vec![];
    for g in 0..n {
        let Some(fold) = is[g] else { continue };
        match out.last_mut() {
            Some(r) if r.to as usize + 1 == g && r.fold == fold && on[g] => r.to = g as u32,
            _ => out.push(Run { from: g as u32, to: g as u32, fold }),
        }
    }
    out.retain(|r| r.from < r.to);
    out
}

// ---- PDB ----

/// Where a number has more digits than its columns, letters go on after it:
/// A000 follows 9999, and a000 follows ZZZZ.
fn number_of(text: &str) -> i32 {
    let first = text.bytes().next().unwrap_or(b'0');
    if !first.is_ascii_alphabetic() {
        return text.parse().unwrap_or(0);
    }
    let width = text.len() as u32;
    let mixed = text.bytes().any(|b| b.is_ascii_uppercase()) && text.bytes().any(|b| b.is_ascii_lowercase());
    match i64::from_str_radix(text, 36) {
        Ok(v) if width <= 5 && !mixed => {
            let ten = 10 * 36i64.pow(width - 1);
            let after = if first.is_ascii_lowercase() { 26 * 36i64.pow(width - 1) } else { 0 };
            (v - ten + 10i64.pow(width) + after) as i32
        }
        _ => 0,
    }
}

/// For files that do not name the element. Two letters begin one column earlier than one.
fn guess_element(name: &str, comp: &str) -> Option<u8> {
    let plain = name.trim();
    let letters: String = plain.chars().filter(char::is_ascii_alphabetic).collect();
    let one = || element_of(letters.get(..1)?);
    let two = || element_of(letters.get(..2)?);
    if AMINO.contains(&comp) || is_base(comp) {
        return if comp == "MSE" && starts(&letters, "SE") { two() } else { one() };
    }
    if plain.eq_ignore_ascii_case(comp) {
        return element_of(&letters).or_else(two).or_else(one);
    }
    let early = name.len() > 1 && name.as_bytes()[0].is_ascii_alphabetic() && name.as_bytes()[1].is_ascii_alphabetic();
    // Four letters leave no room to begin later, and these are nearly always hydrogen.
    if early && !(plain.len() == 4 && plain.starts_with('H')) { two().or_else(one) } else { one() }
}

fn read_pdb(text: &str) -> Result<Raw<'_>, String> {
    let mut raw = Raw::default();
    let (mut title, mut about, mut way, mut subject, mut resolution) = (String::new(), String::new(), String::new(), "", "");
    let (mut done, mut part, mut whole, mut end) = (false, 0, 0, 80);
    for line in text.lines() {
        let line = line.get(..end).unwrap_or(line);
        let after = |from: usize| format!(" {}", cut(line, from, 80));
        match cut(line, 0, 6) {
            // Six digits run into the word.
            tag if tag == "ATOM" || tag == "HETATM" || starts(tag, "ATOM") => {
                if done {
                    continue;
                }
                let (name, comp) = (line.get(12..16.min(line.len())).unwrap_or(""), cut(line, 17, 21));
                let element = element_of(cut(line, 76, 78)).or_else(|| guess_element(name, comp));
                let before = raw.rows.len();
                let chain = cut(line, 21, 22);
                raw.add(place(cut(line, 30, 38), cut(line, 38, 46), cut(line, 46, 54)), element, Row { at: Vec3::ZERO, element: 0, name: name.trim(), alt: cut(line, 16, 17), share: cut(line, 54, 60).parse().ok().filter(|s: &f32| s.is_finite()).unwrap_or(1.0), comp, chain, called: chain, seq: cut(line, 22, 26), ins: cut(line, 26, 27), apart: tag == "HETATM", part });
                let serial = cut(line, 6, 11);
                if raw.rows.len() > before && !serial.is_empty() {
                    raw.serials.entry(serial).or_insert(before as u32);
                }
            }
            "TER" => part += 1,
            "MODEL" => raw.models += 1,
            "ENDMDL" | "END" => done |= !raw.rows.is_empty(),
            "CONECT" => {
                let of = cut(line, 6, 11);
                raw.pairs.extend((0..4).map(|i| [of, cut(line, 11 + i * 5, 16 + i * 5)]).filter(|p| !p[1].is_empty()));
            }
            "HELIX" if cut(line, 38, 40) != "10" => raw.runs.push((Fold::Helix, (cut(line, 19, 20), cut(line, 21, 25), cut(line, 25, 26)), (cut(line, 31, 32), cut(line, 33, 37), cut(line, 37, 38)))),
            "SHEET" => raw.runs.push((Fold::Strand, (cut(line, 21, 22), cut(line, 22, 26), cut(line, 26, 27)), (cut(line, 32, 33), cut(line, 33, 37), cut(line, 37, 38)))),
            "LINK" if cut(line, 59, 65) == cut(line, 66, 72) => {
                let side = |from: usize| ((cut(line, from + 9, from + 10), cut(line, from + 10, from + 14), cut(line, from + 14, from + 15)), cut(line, from, from + 4), cut(line, from + 4, from + 5));
                raw.links.push(Link { ends: [side(12), side(42)], weak: false });
            }
            "HEADER" => {
                subject = cut(line, 10, 50);
                if let Some(id) = entry_id(cut(line, 62, 66)) {
                    // Very old files repeat the name and number each line at its end.
                    if cut(line, 72, 76).eq_ignore_ascii_case(&id) {
                        end = 72;
                    }
                    (raw.source, raw.id) = (Source::Entry, id);
                }
            }
            "TITLE" => title += &after(10),
            "COMPND" => about += &after(10),
            "EXPDTA" => way += &after(10),
            "HETNAM" => *raw.comp_names.entry(cut(line, 11, 14)).or_default() += cut(line, 15, 70),
            "REMARK" => match cut(line, 6, 10) {
                "2" if resolution.is_empty() && cut(line, 11, 22) == "RESOLUTION." => resolution = cut(line, 22, 30).split(' ').next().unwrap_or(""),
                "350" if line.contains("BIOMOLECULE:") => whole += 1,
                "350" if whole <= 1 && cut(line, 11, 19) == "BIOMT1" => raw.copies |= cut(line, 19, 23).parse::<u32>().is_ok_and(|n| n > 1),
                _ => {}
            },
            _ => {}
        }
    }
    raw.comp_names.values_mut().for_each(|t| *t = short(t, 200));
    let mut now = String::new();
    let mut named = false;
    for part in about.split(';') {
        match part.split_once(':').map(|(k, v)| (k.trim(), v.trim())) {
            Some(("MOLECULE", name)) => (now, named) = (short(name, 300), true),
            Some(("CHAIN", list)) => list.split(',').map(str::trim).for_each(|c| {
                // The letters have to live as long as the file, so they are looked up in the rows.
                let c = if c == "NULL" { "" } else { c };
                if let Some(r) = raw.rows.iter().find(|r| r.chain == c) {
                    raw.chain_names.insert(r.chain, now.clone());
                }
            }),
            _ => {}
        }
    }
    let about = if named { now } else { about };
    raw.title = [title.as_str(), &about, subject].into_iter().find(|t| !t.trim().is_empty()).unwrap_or("").into();
    raw.method = method_of(way.split(';').next().unwrap_or(""), resolution);
    Ok(raw)
}

// ---- mmCIF ----

enum Token<'a> {
    Word(&'a str),
    /// In quotes or on lines of its own, so it is never a sign of the format.
    Text(&'a str),
}
struct Cif<'a> {
    text: &'a str,
    at: usize,
}
impl<'a> Iterator for Cif<'a> {
    type Item = Token<'a>;
    fn next(&mut self) -> Option<Token<'a>> {
        let b = self.text.as_bytes();
        let until = |from: usize, stop: &dyn Fn(u8) -> bool| (from..b.len()).find(|i| stop(b[*i])).unwrap_or(b.len());
        loop {
            self.at = until(self.at, &|c| !c.is_ascii_whitespace());
            if *b.get(self.at)? != b'#' {
                break;
            }
            self.at = until(self.at, &|c| c == b'\n');
        }
        let from = self.at;
        if b[from] == b';' && (from == 0 || b[from - 1] == b'\n') {
            let end = self.text[from..].find("\n;").map_or(b.len(), |i| from + i);
            self.at = (end + 2).min(b.len());
            return Some(Token::Text(self.text[from + 1..end.max(from + 1)].trim()));
        }
        if matches!(b[from], b'\'' | b'"') {
            // A quote inside a word does not end it.
            let line = until(from, &|c| c == b'\n');
            let end = (from + 1..line).find(|i| b[*i] == b[from] && b.get(i + 1).is_none_or(u8::is_ascii_whitespace)).unwrap_or(line);
            self.at = (end + 1).min(b.len());
            return Some(Token::Text(&self.text[from + 1..end]));
        }
        self.at = until(from, &|c| c.is_ascii_whitespace());
        Some(Token::Word(&self.text[from..self.at]))
    }
}

#[derive(Default)]
struct Table<'a> {
    heads: Vec<&'a str>,
    cells: Vec<&'a str>,
}
impl<'a> Table<'a> {
    fn column(&self, name: &str) -> Option<usize> {
        self.heads.iter().position(|h| h.eq_ignore_ascii_case(name))
    }
    /// One row after another, with a way to get a cell. The first of the names that has something counts.
    fn rows<const N: usize>(&self, names: [&[&str]; N]) -> impl Iterator<Item = [&'a str; N]> + '_ {
        let columns = names.map(|n| n.iter().filter_map(|n| self.column(n)).collect::<Vec<_>>());
        self.cells.chunks_exact(self.heads.len().max(1)).map(move |row| std::array::from_fn(|i| columns[i].iter().map(|c| row[*c]).find(|c| !c.is_empty()).unwrap_or("")))
    }
    fn first(&self, name: &str) -> &'a str {
        self.rows([&[name]]).map(|[c]| c).find(|c| !c.is_empty()).unwrap_or("")
    }
}

const TABLES: [&str; 16] = [
    "_atom_site", "_entry", "_struct", "_exptl", "_refine", "_em_3d_reconstruction", "_entity", "_struct_asym", "_chem_comp", "_chem_comp_bond", "_struct_conn", "_struct_conf", "_struct_sheet_range", "_pdbx_struct_assembly_gen", "_pdbx_struct_oper_list", "_pdbx_database_status",
];

fn tables(text: &str) -> (HashMap<&'static str, Table<'_>>, bool) {
    let mut out: HashMap<&str, Table> = HashMap::new();
    let mut cut_off = false;
    let mut cif = Cif { text, at: 0 };
    let split = |tag: &str| tag.split_once('.').map(|(t, _)| (TABLES.iter().find(|n| n.eq_ignore_ascii_case(t)).copied(), t.len() + 1));
    let value = |t: &Token<'_>| match t {
        Token::Word(w) => !w.starts_with('_') && !["loop_", "data_", "save_"].iter().any(|s| starts(w, s)),
        Token::Text(_) => true,
    };
    let cell = |t| match t {
        Token::Word("?" | ".") => "",
        Token::Word(w) | Token::Text(w) => w,
    };
    let mut next = cif.next();
    while let Some(token) = next.take() {
        next = cif.next();
        let Token::Word(word) = token else { continue };
        if starts(word, "data_") {
            // Only the first part of the file that has atoms.
            if out.get("_atom_site").is_some_and(|t| !t.cells.is_empty()) {
                break;
            }
            out.clear();
        } else if word.eq_ignore_ascii_case("loop_") {
            let mut table = Table::default();
            let mut name = None;
            while let Some(Token::Word(w)) = &next
                && w.starts_with('_')
            {
                let (n, dot) = split(w).unwrap_or((None, 0));
                name = n;
                table.heads.push(&w[dot..]);
                next = cif.next();
            }
            while let Some(t) = next.take_if(|t| value(t)) {
                if name.is_some() {
                    table.cells.push(cell(t));
                }
                next = cif.next();
            }
            if let Some(name) = name {
                cut_off |= table.cells.len() % table.heads.len() != 0;
                out.entry(name).or_insert(table);
            }
        } else if word.starts_with('_')
            && let Some(t) = next.take_if(|t| value(t))
        {
            next = cif.next();
            // A table with one row is written as pairs.
            if let Some((Some(name), dot)) = split(word) {
                let table = out.entry(name).or_default();
                if table.heads.len() == table.cells.len() {
                    table.heads.push(&word[dot..]);
                    table.cells.push(cell(t));
                }
            }
        }
    }
    (out, cut_off)
}

fn read_cif(text: &str) -> Result<Raw<'_>, String> {
    let (tables, cut_off) = tables(text);
    let none = Table::default();
    let table = |name: &str| tables.get(name).unwrap_or(&none);
    let atoms = table("_atom_site");
    if atoms.column("Cartn_x").is_none() || atoms.cells.is_empty() {
        return Err(if text.contains("_atom_site_fract_x") { "This CIF file describes a crystal in shares of its cell, which cannot be read. Save it as PDB, SDF or mmCIF in another program." } else { "There are no atoms in this mmCIF file." }.into());
    }
    let mut raw = Raw { own_chains: true, links_known: tables.contains_key("_struct_conn"), cut_off, ..Raw::default() };
    if let Some(id) = entry_id(table("_entry").first("id")).or_else(|| entry_id(table("_struct").first("entry_id"))) {
        (raw.source, raw.id) = (Source::Entry, id);
    }
    raw.title = table("_struct").first("title").into();
    let resolution = [table("_refine").first("ls_d_res_high"), table("_em_3d_reconstruction").first("resolution")];
    raw.method = method_of(table("_exptl").first("method"), resolution.into_iter().find(|r| !r.is_empty()).unwrap_or(""));

    // Many chains may be of one kind, and each keeps its name.
    let entities: HashMap<&str, (&str, String)> = table("_entity").rows([&["id"], &["type"], &["pdbx_description"]]).map(|[id, kind, about]| (id, (kind, short(about, 90)))).collect();
    let mut chains: HashMap<&str, &str> = table("_struct_asym").rows([&["id"], &["entity_id"]]).map(|[id, entity]| (id, entity)).collect();
    let mut models = HashSet::new();
    let mut model = None;
    let names: [&[&str]; 16] = [
        &["Cartn_x"], &["Cartn_y"], &["Cartn_z"], &["type_symbol"], &["label_atom_id", "auth_atom_id"], &["label_alt_id"], &["occupancy"], &["label_comp_id", "auth_comp_id"], &["label_asym_id", "auth_asym_id"], &["auth_asym_id", "label_asym_id"], &["auth_seq_id", "label_seq_id"], &["pdbx_PDB_ins_code"], &["group_PDB"], &["pdbx_PDB_model_num"], &["label_entity_id"], &["id"],
    ];
    for [x, y, z, sign, name, alt, share, comp, chain, called, seq, ins, kind, of, entity, _] in atoms.rows(names) {
        models.insert(of);
        if *model.get_or_insert(of) != of {
            continue;
        }
        if !entity.is_empty() {
            chains.entry(chain).or_insert(entity);
        }
        let element = if sign.is_empty() { guess_element(&format!(" {name}"), comp) } else { element_of(sign) };
        raw.add(place(x, y, z), element, Row { at: Vec3::ZERO, element: 0, name, alt, share: share.parse().ok().filter(|s: &f32| s.is_finite()).unwrap_or(1.0), comp, chain, called, seq, ins, apart: kind.eq_ignore_ascii_case("HETATM"), part: 0 });
    }
    raw.models = models.len();
    let used: HashSet<&str> = raw.rows.iter().map(|r| r.chain).collect();
    for (chain, entity) in chains.into_iter().filter(|c| used.contains(c.0)) {
        let Some((kind, about)) = entities.get(entity) else { continue };
        match *kind {
            "polymer" => raw.beings.insert(chain, Being::Chain),
            "branched" => raw.beings.insert(chain, Being::Sugars),
            "" => None,
            _ => raw.beings.insert(chain, Being::Single),
        };
        raw.chain_names.insert(chain, about.clone());
    }
    raw.comp_names = table("_chem_comp").rows([&["id"], &["name"]]).map(|[id, name]| (id, short(name, 200))).collect();
    for [comp, a, b] in table("_chem_comp_bond").rows([&["comp_id"], &["atom_id_1"], &["atom_id_2"]]) {
        raw.comp_bonds.entry(comp).or_default().push([a.min(b), a.max(b)]);
    }
    // Each is used for every residue of that kind, so nothing may be in it over and over.
    for list in raw.comp_bonds.values_mut() {
        list.sort_unstable();
        list.dedup();
        list.truncate(MOST_COMP_BONDS);
    }
    let links: [&[&str]; 13] = [
        &["conn_type_id"], &["ptnr1_label_asym_id", "ptnr1_auth_asym_id"], &["ptnr1_auth_seq_id", "ptnr1_label_seq_id"], &["pdbx_ptnr1_PDB_ins_code"], &["ptnr1_label_atom_id"], &["pdbx_ptnr1_label_alt_id"], &["ptnr1_symmetry"], &["ptnr2_label_asym_id", "ptnr2_auth_asym_id"], &["ptnr2_auth_seq_id", "ptnr2_label_seq_id"], &["pdbx_ptnr2_PDB_ins_code"], &["ptnr2_label_atom_id"],
        &["pdbx_ptnr2_label_alt_id"], &["ptnr2_symmetry"],
    ];
    for [kind, c1, s1, i1, a1, l1, m1, c2, s2, i2, a2, l2, m2] in table("_struct_conn").rows(links) {
        let weak = starts(kind, "hydrog");
        // The other end may be in a neighbor in the crystal, which is not here.
        if m1 == m2 && (weak || ["covale", "disulf", "metalc"].iter().any(|k| starts(kind, k))) {
            raw.links.push(Link { ends: [((c1, s1, i1), a1, l1), ((c2, s2, i2), a2, l2)], weak });
        }
    }
    for (name, all) in [("_struct_conf", None), ("_struct_sheet_range", Some(Fold::Strand))] {
        let ends: [&[&str]; 7] = [&["conf_type_id"], &["beg_label_asym_id", "beg_auth_asym_id"], &["beg_auth_seq_id", "beg_label_seq_id"], &["pdbx_beg_PDB_ins_code"], &["end_label_asym_id", "end_auth_asym_id"], &["end_auth_seq_id", "end_label_seq_id"], &["pdbx_end_PDB_ins_code"]];
        for [kind, c1, s1, i1, c2, s2, i2] in table(name).rows(ends) {
            let fold = all.or(if starts(kind, "HELX") && !kind.contains("_PP") { Some(Fold::Helix) } else if starts(kind, "STRN") { Some(Fold::Strand) } else { None });
            if let Some(fold) = fold {
                raw.runs.push((fold, (c1, s1, i1), (c2, s2, i2)));
            }
        }
    }
    // Only the first way in which the parts come together in nature, which is the one that counts.
    let same: HashSet<&str> = table("_pdbx_struct_oper_list").rows([&["id"], &["type"]]).filter(|[_, kind]| starts(kind, "identity")).map(|[id, _]| id).collect();
    let mut whole = table("_pdbx_struct_assembly_gen").rows([&["assembly_id"], &["oper_expression"]]);
    raw.copies = whole.any(|[id, way]| id == "1" && !way.is_empty() && !same.contains(way) && way != "1");
    Ok(raw)
}
