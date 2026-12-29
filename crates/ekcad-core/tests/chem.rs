//! Reading molecules: mmCIF, PDB and SDF, what holds together, helices and
//! strands, base pairs, and the short form. Every molecule here is made up.
use ekcad_core::chem::{Chem, Fold, Sort, Source, UnitKind};
use glam::Vec3;
use std::fmt::Write;

#[derive(Clone)]
struct A {
    het: bool,
    name: &'static str,
    alt: &'static str,
    comp: &'static str,
    chain: &'static str,
    seq: i32,
    at: Vec3,
    share: f32,
    sign: &'static str,
}
fn a(name: &'static str, comp: &'static str, chain: &'static str, seq: i32, at: [f32; 3]) -> A {
    A { het: false, name, alt: "", comp, chain, seq, at: at.into(), share: 1.0, sign: &name[..1] }
}
fn het(name: &'static str, comp: &'static str, chain: &'static str, seq: i32, at: [f32; 3], sign: &'static str) -> A {
    A { het: true, sign, ..a(name, comp, chain, seq, at) }
}
fn pdb(atoms: &[A]) -> String {
    let mut out = String::new();
    for (i, a) in atoms.iter().enumerate() {
        let name = if a.sign.len() == 2 || a.name.len() == 4 { a.name.to_string() } else { format!(" {}", a.name) };
        let kind = if a.het { "HETATM" } else { "ATOM" };
        writeln!(out, "{kind:<6}{:>5} {name:<4}{:1}{:>3} {:1}{:>4}    {:8.3}{:8.3}{:8.3}{:6.2}{:6.2}          {:>2}", i + 1, a.alt, a.comp, a.chain, a.seq, a.at.x, a.at.y, a.at.z, a.share, 20.0, a.sign).unwrap();
    }
    out
}
/// Columns in an unusual order. Ligands have chains of their own, as in the archive.
fn cif(atoms: &[A]) -> String {
    let mut out = String::from("loop_\n_atom_site.Cartn_z\n_atom_site.label_atom_id\n_atom_site.group_PDB\n_atom_site.auth_seq_id\n_atom_site.Cartn_x\n_atom_site.label_asym_id\n_atom_site.auth_asym_id\n_atom_site.type_symbol\n_atom_site.Cartn_y\n_atom_site.label_comp_id\n_atom_site.occupancy\n_atom_site.label_alt_id\n_atom_site.label_seq_id\n_atom_site.pdbx_PDB_ins_code\n_atom_site.pdbx_PDB_model_num\n");
    for a in atoms {
        let own = if a.het { format!("{}{}", a.chain, a.seq) } else { a.chain.into() };
        let (alt, seq) = (if a.alt.is_empty() { "." } else { a.alt }, if a.het { ".".into() } else { a.seq.to_string() });
        writeln!(out, "{:.3} \"{}\" {} {} {:.3} {own} {} {} {:.3} {} {} {alt} {seq} ? 1", a.at.z, a.name, if a.het { "HETATM" } else { "ATOM" }, a.seq, a.at.x, a.chain, a.sign, a.at.y, a.comp, a.share).unwrap();
    }
    out + "#\n"
}
fn read(text: &str) -> Chem {
    let chem = Chem::parse(text.as_bytes()).unwrap();
    assert_eq!(Chem::read(&chem.bytes()).unwrap(), chem);
    chem
}
fn fails(text: &str) -> String {
    Chem::parse(text.as_bytes()).unwrap_err()
}
/// The bonds of an atom, by names.
fn holds(c: &Chem, name: &str) -> Vec<String> {
    let i = c.atoms.iter().position(|a| a.name == name).unwrap() as u32;
    let mut out: Vec<_> = c.bonds.iter().filter(|b| b.contains(&i)).map(|b| c.atoms[(b[0] + b[1] - i) as usize].name.clone()).collect();
    out.sort();
    out
}
fn shown(c: &Chem) -> Vec<(&str, &str, UnitKind)> {
    c.units.iter().map(|u| (u.key.as_str(), u.shown.as_str(), u.kind)).collect()
}

/// The next atom, from three before it.
fn next(a: Vec3, b: Vec3, c: Vec3, long: f32, angle: f32, turn: f32) -> Vec3 {
    let (angle, turn) = (angle.to_radians(), turn.to_radians());
    let along = (c - b).normalize();
    let up = (b - a).cross(along).normalize();
    c + long * (-angle.cos() * along + angle.sin() * (turn.cos() * up.cross(along) + turn.sin() * up))
}
/// N, CA, C and O of a chain that is wound the same way all along.
fn backbone(count: usize, phi: f32, psi: f32) -> Vec<[Vec3; 4]> {
    let mut out: Vec<[Vec3; 4]> = vec![];
    let mut n = Vec3::ZERO;
    let mut ca = Vec3::new(1.458, 0.0, 0.0);
    let mut c = next(Vec3::new(0.0, 1.0, 0.0), n, ca, 1.525, 111.0, 60.0);
    for _ in 0..count {
        let o = next(n, ca, c, 1.231, 120.1, psi + 180.0);
        out.push([n, ca, c, o]);
        let n2 = next(n, ca, c, 1.329, 117.2, psi);
        let ca2 = next(ca, c, n2, 1.458, 121.7, 180.0);
        (n, ca, c) = (n2, ca2, next(c, n2, ca2, 1.525, 111.0, phi));
    }
    out
}
fn chain(letter: &'static str, bones: &[[Vec3; 4]]) -> Vec<A> {
    bones.iter().enumerate().flat_map(|(i, b)| ["N", "CA", "C", "O"].into_iter().zip(b).map(move |(name, at)| a(name, "ALA", letter, i as i32 + 1, at.to_array()))).collect()
}
/// A short chain, a ligand that touches nothing, zinc and water.
fn mixture() -> Vec<A> {
    let mut all = chain("A", &backbone(3, -60.0, -45.0));
    all.push(het("C1", "EDO", "A", 101, [20.0, 0.0, 0.0], "C"));
    all.push(het("O1", "EDO", "A", 101, [21.4, 0.0, 0.0], "O"));
    all.push(het("C2", "EDO", "A", 101, [19.2, 1.3, 0.0], "C"));
    all.push(het("ZN", "ZN", "A", 102, [21.4, 1.9, 0.0], "ZN"));
    all.push(het("O", "HOH", "A", 201, [30.0, 0.0, 0.0], "O"));
    all
}

#[test]
fn pdb_and_mmcif_give_the_same() {
    let old = "HEADER    HORMONE                                 01-JAN-00   9XYZ\nTITLE     STRUCTURE OF A SMALL\nTITLE    2 PEPTIDE WITH ZN\nCOMPND    MOL_ID: 1;\nCOMPND   2 MOLECULE: HUMAN INSULIN;\nCOMPND   3 CHAIN: A, B;\nEXPDTA    X-RAY DIFFRACTION\nREMARK   2 RESOLUTION.    1.50 ANGSTROMS.\n".to_string() + &pdb(&mixture()) + "END\n";
    let new = "# made up\ndata_9XYZ\n_entry.id 9XYZ\n_struct.entry_id 9XYZ\n_struct.title\n;Structure of a small\npeptide with ZN\n;\n_exptl.method 'X-RAY DIFFRACTION'\n_refine.ls_d_res_high 1.50\nloop_\n_entity.id\n_entity.pdbx_description\n_entity.type\n1 'human insulin' polymer\n2 1,2-ETHANEDIOL non-polymer\n3 'ZINC ION' non-polymer\n4 water water\nloop_\n_struct_asym.entity_id\n_struct_asym.id\n1 A\n2 A101\n3 A102\n4 A201\n".to_string() + &cif(&mixture());
    let (old, new) = (read(&old), read(&new));
    assert_eq!((old.source, old.id.as_str(), old.title.as_str(), old.method.as_str()), (Source::Entry, "9XYZ", "Structure of a small peptide with ZN", "X-ray diffraction, 1.5 Å"));
    assert_eq!((new.source, new.id.as_str(), new.title.as_str(), new.method.as_str()), (Source::Entry, "9XYZ", "Structure of a small peptide with ZN", "X-ray diffraction, 1.5 Å"));
    assert_eq!((&old.atoms, &old.bonds, &old.groups, &old.runs, &old.notes), (&new.atoms, &new.bonds, &new.groups, &new.runs, &new.notes));
    assert_eq!(old.atoms.len(), 16);
    assert_eq!(old.notes, ["One water molecule was left out."]);
    assert_eq!(shown(&old), [("A", "Chain A, human insulin", UnitKind::Protein), ("EDO-101-A", "EDO 101 (ethylene glycol)", UnitKind::Ligand), ("ZN-102-A", "ZN 102 (zinc)", UnitKind::Ion)]);
    assert_eq!(shown(&new), [("A", "Chain A, human insulin", UnitKind::Protein), ("A101", "EDO 101 (ethylene glycol)", UnitKind::Ligand), ("A102", "ZN 102 (zinc)", UnitKind::Ion)]);
    // 3 residues with 3 bonds each, 2 links between them, 2 in the ligand. Zinc is close to oxygen, but nobody says that it is held.
    assert_eq!(old.bonds.len(), 13);
    assert!(holds(&old, "ZN").is_empty());
    assert_eq!(old.groups.iter().map(|g| g.sort).collect::<Vec<_>>(), [Sort::Amino, Sort::Amino, Sort::Amino, Sort::Other, Sort::Other]);
}

#[test]
fn both_kinds_of_names_and_no_name() {
    let id = |id: &str| read(&format!("data_x\n_entry.id {id}\n{}", cif(&mixture())));
    assert_eq!((id("1crn").source, id("1crn").id), (Source::Entry, "1CRN".to_string()));
    assert_eq!((id("PDB_00001CRN").source, id("PDB_00001CRN").id), (Source::Entry, "pdb_00001crn".to_string()));
    for other in ["AF-P12345-F1", "?", "model", "'it is'", "pdb_é0001crn"] {
        assert_eq!((id(other).source, id(other).id, id(other).title), (Source::File, String::new(), "Molecule".to_string()), "{other}");
    }
}

#[test]
fn only_the_first_model_and_the_likeliest_place() {
    let mut one = mixture();
    for (alt, share, y) in [("A", 0.3, 5.0), ("B", 0.7, 6.0), ("C", 0.7, 6.6)] {
        one.push(A { alt, share, ..het("C3", "EDO", "A", 101, [19.2, y, 0.0], "C") });
    }
    // One place holds two kinds of residue.
    one.push(A { alt: "A", share: 0.5, ..a("CA", "SER", "A", 9, [40.0, 0.0, 0.0]) });
    one.push(A { alt: "B", share: 0.5, ..a("CA", "THR", "A", 9, [40.5, 0.0, 0.0]) });
    let two: Vec<A> = one.iter().map(|a| A { at: a.at + Vec3::splat(0.5), ..a.clone() }).collect();
    let old = read(&format!("MODEL        1\n{}ENDMDL\nMODEL        2\n{}ENDMDL\n", pdb(&one), pdb(&two)));
    let second = cif(&two).lines().filter(|l| l.ends_with("? 1")).fold(String::new(), |t, l| t + &l[..l.len() - 1] + "2\n");
    let new = read(&format!("data_x\n{}{second}", cif(&one).trim_end_matches("#\n")));
    assert_eq!((&old.atoms, &old.bonds, &old.notes), (&new.atoms, &new.bonds, &new.notes));
    assert_eq!(old.atoms.len(), 18);
    assert_eq!(old.atoms.iter().filter(|a| a.name == "C3").map(|a| a.at.y).collect::<Vec<_>>(), [6.0]);
    assert!(old.groups.iter().any(|g| g.name == "SER") && old.groups.iter().all(|g| g.name != "THR"));
    assert_eq!(old.notes, ["The file holds 2 models of the same molecule. Only the first is used.", "One water molecule was left out.", "2 residues are known in more than one place. Only the most likely one is used."]);
}

#[test]
fn quotes_and_odd_tables() {
    let text = "data_x\n_struct.title \"5'-end of 'it' # not a comment\"\n_cell.length_a 1\nloop_\n_other.a\n_other.b\n'loop_' \"_atom_site.x\"\n;\ndata_y ; loop_\n;\n2 # a comment\n".to_string() + &cif(&mixture()).replace("_atom_site.Cartn_x", "_ATOM_SITE.cartn_X");
    let c = read(&text);
    assert_eq!((c.title.as_str(), c.atoms.len()), ("5'-end of 'it' # not a comment", 16));
    assert_eq!(read(&text.replace('\n', "\r\n")).atoms, c.atoms);
    // One atom, written as pairs.
    let c = read("data_x\n_atom_site.id 1\n_atom_site.type_symbol FE\n_atom_site.label_atom_id FE\n_atom_site.label_comp_id FE\n_atom_site.label_asym_id A\n_atom_site.Cartn_x 1.0\n_atom_site.Cartn_y -2.5\n_atom_site.Cartn_z 3e0\n");
    assert_eq!((c.atoms.len(), c.atoms[0].element, c.atoms[0].at), (1, 26, Vec3::new(1.0, -2.5, 3.0)));
    assert_eq!(shown(&c), [("A", "FE (iron)", UnitKind::Small)]);
}

#[test]
fn bonds_from_the_file_and_by_distance() {
    let list = "loop_\n_chem_comp_bond.comp_id\n_chem_comp_bond.atom_id_1\n_chem_comp_bond.atom_id_2\nALA N CA\nALA CA C\nALA C O\nALA CA CB\nEDO C1 O1\nEDO C1 C2\n";
    let text = cif(&mixture());
    assert_eq!(read(&format!("data_x\n{list}{text}")).bonds, read(&format!("data_x\n{text}")).bonds);
    // What the file says counts, even where the distance would say something else.
    let c = read(&format!("data_x\n{}{text}", list.replace("EDO C1 O1", "EDO C2 O1")));
    assert_eq!((holds(&c, "O1"), holds(&c, "C1")), (vec!["C2".to_string()], vec!["C2".to_string()]));

    let link = |kind: &str, near: &str| read(&format!("data_x\nloop_\n_struct_conn.conn_type_id\n_struct_conn.ptnr1_label_asym_id\n_struct_conn.ptnr1_auth_seq_id\n_struct_conn.ptnr1_label_atom_id\n_struct_conn.ptnr1_symmetry\n_struct_conn.ptnr2_label_asym_id\n_struct_conn.ptnr2_auth_seq_id\n_struct_conn.ptnr2_label_atom_id\n_struct_conn.ptnr2_symmetry\n{kind} A101 101 O1 1_555 A102 102 ZN {near}\n{text}"));
    assert_eq!(holds(&link("metalc", "1_555"), "ZN"), ["O1"]);
    assert!(holds(&link("metalc", "2_655"), "ZN").is_empty(), "the other one is in the next cell of the crystal");
    assert!(holds(&link("hydrog", "1_555"), "ZN").is_empty());
    let old = pdb(&mixture());
    assert_eq!(holds(&read(&format!("{old}CONECT   14   16\n")), "ZN"), ["O1"]);
    let row = "LINK         O1  EDO A 101                ZN    ZN A 102     1555   1555  1.90\n";
    assert_eq!(holds(&read(&format!("{row}{old}")), "ZN"), ["O1"]);
    assert_eq!(read(&format!("{old}CONECT    1   16\nCONECT  999    1\nCONECT*****    1\n")).bonds, read(&old).bonds, "too far, and not there");
}

#[test]
fn close_atoms() {
    let mut all = vec![a("CA", "CYS", "A", 1, [0.0; 3]), a("SG", "CYS", "A", 1, [1.81, 0.0, 0.0]), a("SG", "CYS", "B", 7, [2.5, 1.95, 0.0])];
    // Hydrogen between two atoms belongs to the nearer one only.
    all.extend([het("O1", "LIG", "C", 1, [20.0, 0.0, 0.0], "O"), het("H1", "LIG", "C", 1, [20.95, 0.0, 0.0], "H"), het("O2", "LIG", "C", 1, [22.05, 0.0, 0.0], "O"), het("H2", "LIG", "C", 1, [21.4, 0.6, 0.0], "H")]);
    let c = read(&pdb(&all));
    assert_eq!(c.bonds, [[0, 1], [1, 2], [3, 4], [5, 6]]);
    // Two ligands that are there in turn, at the same place.
    let turn = [A { alt: "A", ..het("C1", "AAA", "A", 1, [0.0; 3], "C") }, A { alt: "B", ..het("C1", "BBB", "A", 2, [1.5, 0.0, 0.0], "C") }];
    assert!(read(&pdb(&turn)).bonds.is_empty());
    let heap = vec![a("CA", "ALA", "A", 1, [0.0; 3]); 200];
    assert!(fails(&pdb(&heap)).contains("same place"));
}

#[test]
fn chains_ligands_and_sugars() {
    let bones = backbone(4, -60.0, -45.0);
    // A changed residue and a cap are written apart, but hold on to the chain.
    let mut all = chain("A", &bones);
    all[0..4].iter_mut().for_each(|a| (a.het, a.comp) = (true, "MSE"));
    all.drain(13..16);
    (all[12].het, all[12].comp) = (true, "NH2");
    all.extend(chain("B", &bones).into_iter().map(|a| A { at: a.at + Vec3::X * 50.0, ..a }));
    for c in ["A", "B"] {
        let x = if c == "A" { 90.0 } else { 100.0 };
        all.push(het("FE", "HEM", c, 142, [x, 0.0, 0.0], "FE"));
        all.push(het("NA", "HEM", c, 142, [x, 2.0, 0.0], "N"));
    }
    all.push(het("C1", "NAG", "A", 200, [0.0, 90.0, 0.0], "C"));
    all.push(het("O4", "NAG", "A", 200, [1.4, 90.0, 0.0], "O"));
    all.push(het("C1", "BMA", "A", 201, [2.0, 91.2, 0.0], "C"));
    all.push(het("CA", "CA", ",", 1, [0.0, 0.0, 90.0], "CA"));
    // On its own, and not a part of a chain.
    all.extend(chain("A", &bones[..1]).into_iter().map(|a| A { het: true, seq: 300, at: a.at + Vec3::Y * 40.0, ..a }));
    let c = read(&pdb(&all));
    assert_eq!(
        shown(&c),
        [
            ("A", "Chain A, protein", UnitKind::Protein),
            ("B", "Chain B, protein", UnitKind::Protein),
            ("HEM-142-A", "HEM 142 in chain A (heme)", UnitKind::Ligand),
            ("HEM-142-B", "HEM 142 in chain B (heme)", UnitKind::Ligand),
            ("NAG-200-A", "Sugar chain NAG 200 to BMA 201", UnitKind::Sugar),
            ("CA-1-_", "CA 1 (calcium)", UnitKind::Ion),
            ("ALA-300-A", "ALA 300", UnitKind::Ligand),
        ]
    );
    assert_eq!(c.groups.iter().filter(|g| g.unit == 0).map(|g| g.name.as_str()).collect::<Vec<_>>(), ["MSE", "ALA", "ALA", "NH2"]);
    assert!(c.atoms_of().iter().all(|r| !r.is_empty()) && c.groups_of().iter().all(|r| !r.is_empty()));
}

#[test]
fn chains_without_a_letter() {
    let (one, mut two) = (chain("", &backbone(3, -60.0, -45.0)), chain("", &backbone(3, -60.0, -45.0)));
    two.iter_mut().for_each(|a| a.at.x += 40.0);
    let c = read(&format!("{}TER\n{}", pdb(&one), pdb(&two)));
    assert_eq!(shown(&c), [("chain", "Protein", UnitKind::Protein), ("chain.2", "Protein (2)", UnitKind::Protein)]);
    // With a letter and numbers that go on, it is only a gap.
    two.iter_mut().for_each(|a| (a.chain, a.seq) = ("Q", a.seq + 9));
    let one: Vec<A> = one.into_iter().map(|a| A { chain: "Q", ..a }).collect();
    assert_eq!(read(&format!("{}TER\n{}", pdb(&one), pdb(&two))).units.len(), 1);
}

#[test]
fn elements_without_their_column() {
    let bare = |line: &str| read(&(line.to_string() + "\n")).atoms[0].element;
    assert_eq!(bare("ATOM      1  CA  ALA A   1       0.000   0.000   0.000"), 6);
    assert_eq!(bare("ATOM      1 HG21 VAL A   1       0.000   0.000   0.000"), 1);
    assert_eq!(bare("ATOM      1 1HB  VAL A   1       0.000   0.000   0.000"), 1);
    assert_eq!(bare("HETATM    1 CA    CA A   1       0.000   0.000   0.000"), 20);
    assert_eq!(bare("HETATM    1 FE   HEM A   1       0.000   0.000   0.000"), 26);
    assert_eq!(bare("HETATM    1  NA  HEM A   1       0.000   0.000   0.000"), 7);
    assert_eq!(bare("HETATM    1 CL1  LIG A   1       0.000   0.000   0.000"), 17);
    assert_eq!(bare("HETATM    1  C1  478   200      11.169  14.977   2.445  1.00 29.50   1  1XXX1704"), 6);
}

#[test]
fn numbers_with_too_many_digits() {
    let c = read("ATOM  99999  CA  ALA A9999       0.000   0.000   0.000\nATOM  A0000  CA  ALA AA000       9.000   0.000   0.000\nATOM  *****  CA  ALA Aa000      18.000   0.000   0.000\nATOM  100002  CA ALA A****      27.000   0.000   0.000\nATOM  éé     CA  ALA A   é      36.000   0.000   0.000\n");
    assert_eq!(c.groups.iter().map(|g| g.number).collect::<Vec<_>>()[..4], [9999, 10000, 1_223_056, 0]);
}

#[test]
fn helices_and_strands_from_the_backbone() {
    let coil = chain("A", &backbone(14, -62.0, -42.0));
    let c = read(&pdb(&coil));
    assert_eq!(c.runs.len(), 1);
    assert_eq!((c.runs[0].fold, c.runs[0].from <= 1, c.runs[0].to >= 12), (Fold::Helix, true, true));
    // What the file says wins, helices over strands, and a strand that is listed twice counts once.
    let rows = "HELIX    1   1 ALA A    3  ALA A    6  1                                   4\nSHEET    1   A 2 ALA A   5  ALA A   9  0\nSHEET    1   B 2 ALA A   8  ALA A  11  0\nSHEET    1   B 2 ALA Z   8  ALA Z  11  0\nSHEET    1   B 2 ALA A  13  ALA A  99  0\n";
    let c = read(&(rows.to_string() + &pdb(&coil)));
    assert_eq!(c.runs.iter().map(|r| (r.from, r.to, r.fold)).collect::<Vec<_>>(), [(2, 5, Fold::Helix), (6, 10, Fold::Strand), (12, 13, Fold::Strand)]);
    let table = "loop_\n_struct_conf.conf_type_id\n_struct_conf.beg_label_asym_id\n_struct_conf.beg_auth_seq_id\n_struct_conf.end_label_asym_id\n_struct_conf.end_auth_seq_id\nHELX_P A 3 A 6\nTURN_P A 7 A 8\n_struct_sheet_range.beg_label_asym_id A\n_struct_sheet_range.beg_auth_seq_id 5\n_struct_sheet_range.end_label_asym_id A\n_struct_sheet_range.end_auth_seq_id 11\n";
    let c = read(&format!("data_x\n{table}{}", cif(&coil)));
    assert_eq!(c.runs.iter().map(|r| (r.from, r.to, r.fold)).collect::<Vec<_>>(), [(2, 5, Fold::Helix), (6, 10, Fold::Strand)]);

    // A stretched chain is flat. Turned half around in its plane, it runs back beside itself.
    let flat = backbone(9, 180.0, 180.0);
    let along = (flat[8][1] - flat[0][1]).normalize();
    let mid = &flat[4];
    let side = ((mid[3] - mid[2]) - along * (mid[3] - mid[2]).dot(along)).normalize();
    // N and O of the middle residue face O and N of the other one, 2.9 apart.
    let turned = (mid[0] + mid[3]) / 2.0 + side * 1.45;
    let back = |p: Vec3| p - 2.0 * ((p - turned).dot(along) * along + (p - turned).dot(side) * side);
    let other: Vec<[Vec3; 4]> = flat.iter().map(|b| b.map(back)).collect();
    let pair: Vec<A> = chain("A", &flat).into_iter().chain(chain("B", &other)).collect();
    let c = read(&pdb(&pair));
    assert_eq!(c.runs.iter().map(|r| (c.groups[r.from as usize].unit, r.fold)).collect::<Vec<_>>(), [(0, Fold::Strand), (1, Fold::Strand)]);
    assert!(c.runs.iter().all(|r| r.to - r.from >= 5), "{:?}", c.runs);

    assert!(read(&pdb(&chain("A", &flat))).runs.is_empty(), "one strand alone holds nothing");
    let thin: Vec<A> = coil.into_iter().filter(|a| a.name == "CA").collect();
    let c = read(&pdb(&thin));
    assert!(c.runs.is_empty() && c.units[0].kind == UnitKind::Protein);
}

/// Two strands of flat bases, one step above the other and turned.
fn ladder(steps: i32) -> Vec<A> {
    let large = [("N1", 0.0, -1.45), ("C2", 1.21, -2.15), ("N3", 1.21, -3.55), ("C4", 0.0, -4.25), ("C5", -1.21, -3.55), ("C6", -1.21, -2.15), ("N9", 0.7, -5.5)];
    let small = [("N3", 0.0, 1.45), ("C4", -1.21, 2.15), ("C5", -1.21, 3.55), ("C6", 0.0, 4.25), ("N1", 1.21, 3.55), ("C2", 1.21, 2.15)];
    let base = |chain, seq, step: i32, big: bool| {
        let turn = glam::Quat::from_rotation_z((step as f32 * 36.0).to_radians());
        let (comp, atoms) = if big { ("DA", &large[..]) } else { ("DT", &small[..]) };
        atoms.iter().map(|(n, x, y)| a(n, comp, chain, seq, (turn * Vec3::new(*x, *y, step as f32 * 3.4)).to_array())).collect::<Vec<_>>()
    };
    let up = (0..steps).flat_map(|i| base("A", i + 1, i, i % 2 == 0));
    up.chain((0..steps).rev().flat_map(|i| base("B", steps - i, i, i % 2 == 1))).collect()
}

#[test]
fn bases_that_face_each_other() {
    let c = read(&pdb(&ladder(6)));
    assert_eq!(c.rungs, [[0, 11], [1, 10], [2, 9], [3, 8], [4, 7], [5, 6]]);
    assert_eq!(shown(&c), [("A", "Chain A, DNA", UnitKind::Nucleic), ("B", "Chain B, DNA", UnitKind::Nucleic)]);
    assert_eq!(read(&format!("data_x\n{}", cif(&ladder(6)))).rungs, c.rungs);
    // Folded back on itself, it is one chain.
    let one: Vec<A> = ladder(6).into_iter().map(|a| if a.chain == "B" { A { chain: "A", seq: a.seq + 10, ..a } } else { a }).collect();
    assert_eq!(read(&pdb(&one)).rungs, c.rungs);
    let half: Vec<A> = ladder(6).into_iter().filter(|a| a.chain == "A").collect();
    assert!(read(&pdb(&half)).rungs.is_empty());
    // Tipped over, they do not face each other.
    let tipped: Vec<A> = ladder(1).into_iter().map(|a| if a.chain == "B" { A { at: Vec3::new(a.at.x, 1.45, a.at.y - 1.45), ..a } } else { a }).collect();
    assert!(read(&pdb(&tipped)).rungs.is_empty());
}

#[test]
fn unusual_pairs_and_older_names() {
    // G and U are shifted against each other. Two hydrogen bonds hold them.
    let shifted: Vec<A> = ladder(1)
        .into_iter()
        .map(|a| if a.chain == "A" { A { comp: "G", ..a } } else { A { comp: "U", at: a.at + Vec3::new(-2.2, 0.0, 0.0), ..a } })
        .chain([a("O6", "G", "A", 1, [-2.3, -1.55, 0.0]), a("O2", "U", "B", 1, [0.1, 1.45, 0.0]), a("O2*", "G", "A", 1, [2.0, -7.0, 0.0]), a("O2*", "U", "B", 1, [2.0, 7.0, 0.0])])
        .collect();
    let c = read(&pdb(&shifted));
    assert_eq!((c.rungs.as_slice(), c.units[0].shown.as_str()), (&[[0, 1]][..], "Chain A, RNA"));
    assert!(c.atoms.iter().any(|a| a.name == "O2'"));

    // Too far for that, so the file has to name them, and twice.
    let apart: Vec<A> = ladder(1).into_iter().map(|a| if a.chain == "B" { A { at: a.at + Vec3::Y * 2.0, ..a } } else { a }).collect();
    let named = |rows: &str| read(&format!("data_x\nloop_\n_struct_conn.conn_type_id\n_struct_conn.ptnr1_label_asym_id\n_struct_conn.ptnr1_auth_seq_id\n_struct_conn.ptnr1_label_atom_id\n_struct_conn.ptnr2_label_asym_id\n_struct_conn.ptnr2_auth_seq_id\n_struct_conn.ptnr2_label_atom_id\n{rows}{}", cif(&apart))).rungs;
    assert!(named("hydrog A 1 N1 B 1 N3\n").is_empty());
    assert_eq!(named("hydrog A 1 N1 B 1 N3\nhydrog A 1 N6 B 1 O4\n"), [[0, 1]]);
}

#[test]
fn what_mmcif_says_about_chains() {
    let mut all = ladder(1);
    all.push(het("C1", "NAG", "C", 1, [30.0, 0.0, 0.0], "C"));
    all.push(het("C1", "MAN", "C", 2, [39.0, 0.0, 0.0], "C"));
    let atoms = cif(&all).replace(" C1 C ", " S C ").replace(" C2 C ", " S C ");
    let about = "data_x\nloop_\n_entity.id\n_entity.type\n_entity.pdbx_description\n1 polymer \"DNA (5'-D(*AP*T)-3')\"\n2 branched 'two sugars'\nloop_\n_struct_asym.id\n_struct_asym.entity_id\nA 1\nB 1\nS 2\n_pdbx_struct_assembly_gen.assembly_id 1\n_pdbx_struct_assembly_gen.oper_expression";
    let c = read(&format!("{about} 1\n{atoms}"));
    assert_eq!(shown(&c), [("A", "Chain A, DNA", UnitKind::Nucleic), ("B", "Chain B, DNA", UnitKind::Nucleic), ("S", "Sugar chain NAG 1 to MAN 2", UnitKind::Sugar)]);
    assert!(c.notes.is_empty());
    assert!(read(&format!("{about} 1,2\n{atoms}")).notes[0].starts_with("In nature several copies"));
    let whole = "REMARK 350 BIOMOLECULE: 1\nREMARK 350   BIOMT1   1  1.000000  0.000000  0.000000        0.00000\n";
    assert!(read(&(whole.to_string() + &pdb(&all))).notes.is_empty());
    assert_eq!(read(&(whole.to_string() + &whole.replace("BIOMOLECULE: 1", "").replace("BIOMT1   1", "BIOMT1   2") + &pdb(&all))).notes.len(), 1);
}

const SDF: &str = "702\n  made up of points 3D\n\n  9  8  0     0  0  0  0  0  0999 V2000\n   -1.1712    0.2997    0.0000 O   0  0  0  0  0  0  0  0  0  0  0  0\n   -0.0463   -0.5665    0.0000 C   0  0  0  0  0  0  0  0  0  0  0  0\n    1.2175    0.2668    0.0000 C   0  0  0  0  0  0  0  0  0  0  0  0\n   -0.0958   -1.2120    0.8819 H   0  0  0  0  0  0  0  0  0  0  0  0\n   -0.0952   -1.1938   -0.8946 H   0  0  0  0  0  0  0  0  0  0  0  0\n    2.1050   -0.3720   -0.0177 H   0  0  0  0  0  0  0  0  0  0  0  0\n    1.2426    0.9307   -0.8704 H   0  0  0  0  0  0  0  0  0  0  0  0\n    1.2616    0.9052    0.8886 H   0  0  0  0  0  0  0  0  0  0  0  0\n   -1.1291    0.8364    0.8099 H   0  0  0  0  0  0  0  0  0  0  0  0\n  1  2  1  0  0  0  0\n  1  9  1  0  0  0  0\n  2  3  1  0  0  0  0\n  2  4  1  0  0  0  0\n  2  5  1  0  0  0  0\n  3  6  1  0  0  0  0\n  3  7  1  0  0  0  0\n  3  8  1  0  0  0  0\nM  END\n";

#[test]
fn small_molecules() {
    let c = read(SDF);
    assert_eq!((c.atoms.len(), c.bonds.len(), c.source, c.title.as_str()), (9, 8, Source::File, "702"));
    assert_eq!((c.atoms[0].element, c.atoms[0].at, c.units.len(), c.units[0].kind), (8, Vec3::new(-1.1712, 0.2997, 0.0), 1, UnitKind::Small));
    let c = read(&format!("{SDF}> <PUBCHEM_COMPOUND_CID>\n702\n\n$$$$\n"));
    assert_eq!((c.source, c.id.as_str(), c.title.as_str(), c.notes.len()), (Source::Compound, "702", "Compound 702", 0));
    let c = read(&format!("{SDF}> <PUBCHEM_COMPOUND_CID>\n702\n\n> 25 <PUBCHEM_IUPAC_NAME>\nethanol\n\n$$$$\n{SDF}"));
    assert_eq!((c.title.as_str(), c.units[0].shown.as_str(), c.notes.len()), ("ethanol", "ethanol", 1));

    // Without bonds in the file, distances give the same.
    let lines: Vec<&str> = SDF.lines().collect();
    let none = [&lines[..13], &lines[21..]].concat().join("\n").replace("  9  8  0", "  9  0  0");
    assert_eq!(read(&none).bonds, read(SDF).bonds);

    let line = |l: &str| [l.get(..20).unwrap_or(l), "    0.0000", l.get(30..).unwrap_or("")].concat();
    let flat = SDF.lines().enumerate().fold(String::new(), |t, (i, l)| t + &if (4..13).contains(&i) { line(l) } else { l.into() } + "\n");
    // Benzene is flat in truth, so the file is believed if it says so.
    assert_eq!(read(&flat).atoms.len(), 9);
    assert!(fails(&flat.replace("points 3D", "points 2D")).starts_with("This file has only a flat drawing of the molecule."));
    assert!(fails(&flat.replace("points 3D", "")).contains("flat drawing"));
    assert!(fails(&SDF.replace("V2000", "V3000")).contains("V3000"));
    assert!(fails(&SDF.replace("  3  8  1", "  3 88  1")).contains("not there"));
    assert!(fails(&SDF.replace("  3  8  1", "  0  8  1")).contains("not there"));
    assert!(fails(&SDF.replace("  9  8  0", "  0  0  0")).contains("no atoms"));
    assert!(fails(&SDF.replace("  9  8  0", " 99 98  0")).contains("position") || fails(&SDF.replace("  9  8  0", " 99 98  0")).contains("early"));
    assert_eq!(read(&SDF.replace("0.8099 H ", "0.8099 R#")).bonds.len(), 7);
}

#[test]
fn numbers_that_are_not_numbers() {
    for wrong in ["     NaN", "     inf", "  1e30  ", "  abc   ", "        "] {
        let line = |x: &str| format!("HETATM    1  C1  LIG A   1    {x}   0.000   0.000\n");
        assert!(fails(&line(wrong)).contains("no atoms"), "{wrong}");
        let c = read(&(line(wrong) + &line("   2.000")));
        assert_eq!((c.atoms.len(), c.notes.as_slice()), (1, &["One atom has no usable position and was left out.".to_string()][..]));
        assert!(fails(&SDF.replace("    2.1050", &format!("  {wrong}"))).contains("position"));
    }
    let c = read("HETATM    1  X1  LIG A   1       0.000   0.000   0.000  1.00  0.00           X\nHETATM    2  C1  LIG A   1       0.000   0.000   0.000   NaN  0.00           C\n");
    assert_eq!((c.atoms.len(), c.notes.len()), (1, 1));
}

#[test]
fn other_files() {
    for text in ["", "\n\n\n\n", "<!DOCTYPE html>\n<html>\n<body>Not found</body></html>", "solid x\nendsolid x", "{\"a\": 1}", "data", "é\né\né\né"] {
        assert_eq!(fails(text), "This is not a molecule file. Choose a file in the mmCIF, PDB or SDF format.", "{text}");
    }
    assert!(fails("data_x\nloop_\n").contains("no atoms"));
    assert!(fails("data_x\nloop_\n_atom_site_label\n_atom_site_fract_x\nC1 0.5\n").contains("crystal"));
    assert!(Chem::parse(&[0x1f, 0x8b, 8, 0]).unwrap_err().contains("compressed"));
    let water: Vec<A> = mixture().into_iter().filter(|a| a.comp == "HOH").collect();
    assert!(fails(&pdb(&water)).contains("only water"));
}

/// Numbers that look random and are the same every time.
fn random(seed: &mut u64) -> u64 {
    *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
    *seed >> 33
}

#[test]
fn damaged_files_do_no_harm() {
    let mut all = mixture();
    all.extend(ladder(5).into_iter().map(|a| A { chain: if a.chain == "A" { "C" } else { "D" }, at: a.at + Vec3::Y * 60.0, ..a }));
    let rows = "HEADER    HORMONE                                 01-JAN-00   9XYZ\nCOMPND    MOLECULE: X;\nCOMPND   2 CHAIN: A;\nHELIX    1   1 ALA A    1  ALA A    3  1                                   4\nLINK         O1  EDO A 101                ZN    ZN A 102     1555   1555  1.90\n";
    let files = [rows.to_string() + &pdb(&all) + "CONECT    1    2    3\n", format!("data_x\n_struct.title\n;long\n;\n_entry.id '1abc'\n{}", cif(&all)), format!("{SDF}> <PUBCHEM_COMPOUND_CID>\n702\n\n$$$$\n")];
    let mut seed = 1;
    for file in files.iter().map(|f| f.as_bytes()) {
        assert!(Chem::parse(file).is_ok());
        for end in (0..file.len()).step_by(if file.len() > 5000 { 100 } else { 7 }) {
            let _ = Chem::parse(&file[..end]);
            let _ = Chem::parse(&file[end..]);
        }
        for _ in 0..1500 {
            let mut worse = file.to_vec();
            for _ in 0..1 + random(&mut seed) % 20 {
                let at = random(&mut seed) as usize % worse.len();
                worse[at] = random(&mut seed) as u8;
            }
            if let Ok(c) = Chem::parse(&worse) {
                assert_eq!(Chem::read(&c.bytes()).as_ref(), Ok(&c));
            }
        }
    }
    for n in 0..300 {
        let noise: Vec<u8> = (0..n * 7).map(|_| random(&mut seed) as u8).collect();
        assert!(Chem::parse(&noise).is_err() && Chem::read(&noise).is_err());
    }
}

#[test]
fn the_short_form_trusts_nothing() {
    let mut all = mixture();
    all.extend(ladder(4).into_iter().map(|a| A { chain: if a.chain == "A" { "C" } else { "D" }, at: a.at + Vec3::Y * 60.0, ..a }));
    let c = read(&(String::from("HELIX    1   1 ALA A    1  ALA A    3  1                                   4\n") + &pdb(&all)));
    assert!(!c.runs.is_empty() && !c.rungs.is_empty());
    let whole = c.bytes();
    assert!(whole.len() < pdb(&all).len() / 3);
    for end in 0..whole.len() {
        assert!(Chem::read(&whole[..end]).is_err());
    }
    assert!(Chem::read(&[&whole[..], b"x"].concat()).is_err());
    // Any wrong byte is either refused or gives something that fits together.
    for i in 0..whole.len() {
        for v in [0, 1, 127, 128, 255, whole[i] ^ 1, whole[i].wrapping_add(2)] {
            let mut worse = whole.clone();
            worse[i] = v;
            if let Ok(c) = Chem::read(&worse) {
                assert!(c.atoms.iter().all(|a| a.at.is_finite() && (a.group as usize) < c.groups.len()) && c.bonds.iter().flatten().all(|i| (*i as usize) < c.atoms.len()));
            }
        }
    }
    let mut newer = whole.clone();
    newer[4] = 200;
    assert!(Chem::read(&newer).unwrap_err().contains("newer version"));
    let huge = [&whole[..5], &[2, 0, 0, 0, 0], &[255, 255, 255, 255, 255, 255, 255, 127]].concat();
    assert!(Chem::read(&huge).unwrap_err().contains("damaged"));

    let refused = |change: &dyn Fn(&mut Chem)| {
        let mut worse = c.clone();
        change(&mut worse);
        assert!(Chem::read(&worse.bytes()).is_err());
    };
    refused(&|c| c.atoms.clear());
    refused(&|c| c.atoms[0].at.x = f32::NAN);
    refused(&|c| c.atoms[0].at.x = 2e5);
    refused(&|c| c.atoms[0].element = 0);
    refused(&|c| c.atoms[0].element = 119);
    refused(&|c| c.atoms.swap(0, 5));
    refused(&|c| c.atoms.last_mut().unwrap().group += 1);
    refused(&|c| c.groups.swap(0, 3));
    refused(&|c| c.units[1].key = c.units[0].key.clone());
    refused(&|c| c.units[1].key = "a,b".into());
    refused(&|c| c.bonds.push([5, 100_000]));
    refused(&|c| c.bonds[0] = [1, 1]);
    refused(&|c| c.runs[0].to = 90_000);
    refused(&|c| c.runs[0].to = 4);
    refused(&|c| c.rungs[0] = [0, 1]);
}

#[test]
fn too_many_atoms() {
    let mut text = String::new();
    for i in 0..250_001 {
        let (x, y, z) = (i % 100, i / 100 % 100, i / 10_000);
        writeln!(text, "HETATM{:>5}  C   LIG A{:>4}    {:8.3}{:8.3}{:8.3}", i % 100_000, i / 100 % 10_000, x as f32 * 1.5, y as f32 * 4.0, z as f32 * 4.0).unwrap();
    }
    assert!(fails(&text).contains("250,001 atoms, and 250,000 is the most"), "{}", fails(&text));
    let fits = text.rsplit_once("HETATM").unwrap().0;
    assert_eq!(read(fits).atoms.len(), 250_000);
}

/// Counts what each thread asks for, so that a small file cannot ask for much unseen.
struct Counting;
thread_local!(static ASKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });
unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
        let _ = ASKED.try_with(|a| a.set(a.get() + l.size()));
        unsafe { std::alloc::System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
        unsafe { std::alloc::System.dealloc(p, l) }
    }
}
#[global_allocator]
static COUNTING: Counting = Counting;

#[test]
fn a_small_file_cannot_ask_for_much() {
    let asked = |text: &str| {
        let before = ASKED.get();
        let _ = Chem::parse(text.as_bytes());
        ASKED.get() - before
    };
    let atoms = cif(&mixture());
    let long = "x ".repeat(100_000);
    let rows: String = (0..2000).map(|i| format!("K{i} 1\n")).collect();
    let n = asked(&format!("data_x\nloop_\n_entity.id\n_entity.type\n_entity.pdbx_description\n1 polymer '{long}'\n2 polymer x\nloop_\n_struct_asym.id\n_struct_asym.entity_id\nA 1\n{rows}{atoms}"));
    assert!(n < 30_000_000, "{n} for one long description");

    let pairs: Vec<A> = (0..2000).flat_map(|i| [0.0, 1.4].map(|x| het(if x == 0.0 { "C1" } else { "O1" }, "LIG", "A", i, [x, (i % 50) as f32 * 5.0, (i / 50) as f32 * 5.0], if x == 0.0 { "C" } else { "O" }))).collect();
    let text = |rows: &str| format!("data_x\nloop_\n_chem_comp_bond.comp_id\n_chem_comp_bond.atom_id_1\n_chem_comp_bond.atom_id_2\n{rows}{}", cif(&pairs));
    let (one, many) = (asked(&text("LIG C1 O1\n")), asked(&text(&"LIG C1 O1\n".repeat(5000))));
    assert!(many < one + 5_000_000, "{many} instead of {one} for a bond that is listed often");
    assert_eq!(read(&text(&"LIG C1 O1\nLIG O1 C1\n".repeat(5000))).bonds.len(), 2000);
}

#[test]
fn numbers_that_wrap_around_are_refused() {
    let c = read(&pdb(&mixture()));
    // The two after it are both 0, so that nothing else is wrong with it.
    let mut worse = c.clone();
    worse.atoms[0].group = u32::MAX;
    assert!(Chem::read(&worse.bytes()).is_err());
    let mut worse = c.clone();
    worse.groups[0].unit = u32::MAX;
    assert!(Chem::read(&worse.bytes()).is_err());
}

/// Six links, the middle two of which are one residue, as in proteins that glow.
fn fused() -> Vec<A> {
    let mut all = chain("A", &backbone(6, -120.0, 130.0));
    for a in all.iter_mut().filter(|a| a.seq == 3 || a.seq == 4) {
        a.name = match (a.seq, a.name) { (3, "N") => "N1", (3, "CA") => "CA1", (3, "C") => "C1", (3, _) => "O1", (_, "N") => "N3", (_, "CA") => "CA3", (_, "C") => "C3", _ => "O3" };
        (a.comp, a.seq) = ("CRO", 3);
    }
    all
}

#[test]
fn a_fused_residue_belongs_to_its_chain() {
    let mut apart = fused();
    apart.iter_mut().filter(|a| a.comp == "CRO").for_each(|a| a.het = true);
    for c in [read(&pdb(&apart)), read(&format!("data_x\n{}", cif(&fused())))] {
        assert_eq!(shown(&c), [("A", "Chain A, protein", UnitKind::Protein)]);
        assert_eq!(c.groups.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["ALA", "ALA", "CRO", "ALA", "ALA"]);
        // 24 atoms in one piece without a ring.
        assert_eq!((c.atoms.len(), c.bonds.len()), (24, 23));
        assert!(holds(&c, "N1").contains(&"C".to_string()) && holds(&c, "C3").contains(&"N".to_string()));
    }
    // The file lists what is linked, and does not name these links.
    let c = read(&format!("data_x\n_struct_conn.conn_type_id disulf\n{}", cif(&fused())));
    assert_eq!(c.bonds.len(), 23);
}

#[test]
fn stated_helices_do_not_depend_on_chance() {
    let bones = backbone(12, 180.0, 180.0);
    let row = "HELIX    1   1 ALA A    3  ALA A    8  1                                   6\n";
    let runs = |atoms: &str| {
        let mut all: Vec<_> = (0..40).map(|_| Chem::parse(format!("{row}{atoms}").as_bytes()).unwrap()).map(|c| c.runs.iter().map(|r| (c.groups[r.from as usize].name.clone(), c.groups[r.from as usize].number, c.groups[r.to as usize].number, r.fold)).collect::<Vec<_>>()).collect();
        all.dedup();
        assert_eq!(all.len(), 1, "{all:?}");
        all.remove(0)
    };
    let expected = [("ALA".to_string(), 3, 8, Fold::Helix)];
    let dna = |by: i32| ladder(9).into_iter().filter(|a| a.chain == "A").map(|a| A { seq: a.seq + by, at: a.at + Vec3::Y * 60.0, ..a }).collect::<Vec<_>>();
    // Protein and DNA with one letter, with numbers of their own and with the same ones.
    assert_eq!(runs(&(pdb(&chain("A", &bones)) + "TER\n" + &pdb(&dna(20)))), expected);
    assert_eq!(runs(&(pdb(&dna(20)) + "TER\n" + &pdb(&chain("A", &bones)))), expected);
    assert_eq!(runs(&(pdb(&dna(0)) + "TER\n" + &pdb(&chain("A", &bones)))), expected);
    // The numbers begin again.
    let second: Vec<A> = chain("A", &bones).into_iter().map(|a| A { at: a.at + Vec3::Y * 40.0, ..a }).collect();
    assert_eq!(runs(&(pdb(&chain("A", &bones)) + "TER\n" + &pdb(&second))), expected);
    // What is stated is not there at all, so the backbone decides.
    let c = read(&(row.replace(" A ", " Z ") + &pdb(&chain("A", &backbone(14, -62.0, -42.0)))));
    assert_eq!(c.runs.iter().map(|r| r.fold).collect::<Vec<_>>(), [Fold::Helix]);
}

#[test]
fn titles_in_capitals() {
    let title = |t: &str| read(&format!("TITLE     {t}\n{}", pdb(&mixture()))).title;
    assert_eq!(title("THE STRUCTURE OF TWO DOMAINS OF AN ATP PUMP"), "The structure of two domains of an ATP pump");
    assert_eq!(title("HOW DNA IS HELD BY RNA AND NOT BY HIV"), "How DNA is held by RNA and not by HIV");
    assert_eq!(title("HEN EGG LYSOZYME AS A NEW ION TRAP, CHAIN A"), "Hen egg lysozyme as a new ion trap, chain A");
    assert_eq!(title("One TWO"), "One TWO");
}
