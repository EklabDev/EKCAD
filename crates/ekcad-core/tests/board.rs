//! Boards from KiCad, and from the files a factory gets.

use ekcad_core::board::*;
use ekcad_core::layouts;
use ekcad_core::planar::{area, bounds};
use glam::DVec2;
use std::f64::consts::PI;
use std::io::Write;

// ---- Small boards ----

fn v(x: f64, y: f64) -> DVec2 {
    DVec2::new(x, y)
}

fn pcb(inside: &str) -> String {
    format!("(kicad_pcb (version 20240108) (generator \"pcbnew\")\n(general (thickness 1.6))\n{inside})\n")
}

fn edge(shape: &str) -> String {
    format!("({shape} (stroke (width 0.05) (type default)) (layer \"Edge.Cuts\"))\n")
}

fn rect(a: DVec2, b: DVec2) -> String {
    edge(&format!("gr_rect (start {} {}) (end {} {})", a.x, a.y, b.x, b.y))
}

fn footprint(name: &str, reference: &str, layer: &str, at: &str, inside: &str) -> String {
    format!("(footprint \"{name}\" (layer \"{layer}\") (at {at})\n(property \"Reference\" \"{reference}\" (at 0 -8 0) (layer \"F.SilkS\"))\n{inside})\n")
}

fn hole(kind: &str, x: f64, y: f64, size: f64) -> String {
    format!("(pad \"\" {kind} circle (at {x} {y}) (size {size} {size}) (drill {size}) (layers \"*.Cu\" \"*.Mask\"))\n")
}

/// The holes of a switch, with y to the front as in KiCad.
const MX: [(f64, f64, f64); 5] = [(0.0, 0.0, 4.0), (-5.08, 0.0, 1.75), (5.08, 0.0, 1.75), (-3.81, -2.54, 1.5), (2.54, -5.08, 1.5)];
const HOTSWAP: [(f64, f64, f64); 5] = [(0.0, 0.0, 4.0), (-5.08, 0.0, 1.75), (5.08, 0.0, 1.75), (-3.81, -2.54, 3.05), (2.54, -5.08, 3.05)];
const CHOC: [(f64, f64, f64); 5] = [(0.0, 0.0, 3.43), (-5.5, 0.0, 1.7), (5.5, 0.0, 1.7), (0.0, 5.9, 1.27), (-5.0, 3.8, 1.27)];
const CHOC2: [(f64, f64, f64); 4] = [(0.0, 0.0, 5.0), (5.0, -5.15, 1.0), (0.0, 5.9, 1.0), (-5.0, 3.8, 1.0)];

fn switch(name: &str, reference: &str, layer: &str, at: &str, holes: &[(f64, f64, f64)]) -> String {
    footprint(name, reference, layer, at, &holes.iter().map(|(x, y, d)| hole("np_thru_hole", *x, *y, *d)).collect::<String>())
}

/// A drill file with these holes around places with an angle, y to the back.
fn drill(groups: &[(DVec2, f64, &[(f64, f64, f64)])]) -> String {
    let (mut tools, mut out): (Vec<f64>, _) = (vec![], String::new());
    let mut body = String::new();
    for (at, turn, holes) in groups {
        for (x, y, d) in *holes {
            let n = tools.iter().position(|t| t == d).unwrap_or_else(|| {
                tools.push(*d);
                tools.len() - 1
            });
            let p = *at + DVec2::from_angle(turn.to_radians()).rotate(v(*x, -*y));
            body += &format!("T{}\nX{:.3}Y{:.3}\n", n + 1, p.x, p.y);
        }
    }
    out += "M48\nMETRIC\n";
    tools.iter().enumerate().for_each(|(i, t)| out += &format!("T{}C{t:.3}\n", i + 1));
    out + "%\nG90\nG05\n" + &body + "M30\n"
}

fn gerber(body: &str) -> String {
    format!("G04 #@! TF.FileFunction,Profile,NP*\n%FSLAX46Y46*%\n%MOMM*%\nG01*\n%ADD10C,0.05*%\nD10*\n{body}M02*\n")
}

fn path(points: &[(f64, f64)]) -> String {
    let at = |p: &(f64, f64)| format!("X{}Y{}", (p.0 * 1e6).round() as i64, (p.1 * 1e6).round() as i64);
    points.iter().enumerate().map(|(i, p)| format!("{}{}*\n", at(p), if i == 0 { "D02" } else { "D01" })).collect()
}

const BOX: [(f64, f64); 5] = [(0.0, 0.0), (100.0, 0.0), (100.0, 60.0), (0.0, 60.0), (0.0, 0.0)];

fn files(list: &[(&str, &str)]) -> Result<Board, String> {
    from_gerbers(list.iter().map(|(n, t)| (n.to_string(), t.to_string())).collect())
}

fn with_box(drills: &str) -> Board {
    files(&[("a-Edge_Cuts.gm1", &gerber(&path(&BOX))), ("a.drl", drills)]).unwrap()
}

fn close(a: DVec2, b: DVec2) -> bool {
    a.distance(b) < 0.02
}
fn whole(b: &Board) -> f64 {
    b.outline.iter().map(|l| area(l)).sum()
}
fn has(b: &Board, p: DVec2) -> bool {
    b.outline.iter().flatten().any(|q| q.distance(p) < 0.02)
}

// ---- KiCad ----

#[test]
fn outline_from_any_shapes() {
    // An arc in the old and in the new way, and lines in any order and direction.
    let old = "(gr_arc (start 100 90) (end 100 80) (angle 90) (layer Edge.Cuts) (width 0.05))\n";
    let new = edge("gr_arc (start 100 80) (mid 107.0710678 82.9289322) (end 110 90)");
    let rest = edge("gr_line (start 80 100) (end 80 80)") + &edge("gr_line (start 110 90) (end 110 100)") + &edge("gr_line (start 100 80) (end 80 80)") + &edge("gr_line (start 80 100) (end 110 100)");
    for arc in [old, &new] {
        let b = from_kicad(&pcb(&(rest.clone() + arc))).unwrap();
        assert_eq!(b.outline.len(), 1);
        assert!((whole(&b) - (600.0 - 100.0 + 25.0 * PI)).abs() < 0.1, "{}", whole(&b));
        assert!(b.outline[0].iter().filter(|p| p.x > 100.01 && p.y > -89.99).all(|p| (p.distance(v(100.0, -90.0)) - 10.0).abs() < 0.01));
    }
    // The old way turns to the left as well.
    let b = from_kicad(&pcb(&format!("{}{}{}", "(gr_arc (start 200 90) (end 200 80) (angle -90) (layer Edge.Cuts) (width 0.05))", edge("gr_line (start 200 80) (end 200 90)"), edge("gr_line (start 200 90) (end 190 90)")))).unwrap();
    assert!((whole(&b) - 25.0 * PI).abs() < 0.1 && has(&b, v(200.0 - 50f64.sqrt(), -90.0 + 50f64.sqrt())));
    // Shapes with an arc in them, and free curves.
    let b = from_kicad(&pcb(&edge("gr_poly (pts (xy 0 0) (xy 20 0) (arc (start 20 10) (mid 25 15) (end 20 20)) (xy 0 20))"))).unwrap();
    assert!(has(&b, v(25.0, -15.0)) && !has(&b, v(20.0, -15.0)));
    let b = from_kicad(&pcb(&(edge("gr_curve (pts (xy 0 0) (xy 0 -20) (xy 30 -20) (xy 30 0))") + &edge("gr_line (start 30 0) (end 0 0)")))).unwrap();
    assert!((bounds(&b.outline[0]).unwrap()[1].y - 15.0).abs() < 0.01 && (whole(&b) - 360.0).abs() < 0.2);
}

#[test]
fn cutouts_and_several_boards() {
    let b = from_kicad(&pcb(
        &(rect(v(0.0, 0.0), v(50.0, 30.0))
            + &rect(v(20.0, 0.5), v(30.0, 6.0))
            + &edge("gr_circle (center 5 25) (end 5 23.4)")
            + &edge("gr_circle (center 40 20) (end 45 20)")
            + &rect(v(60.0, 0.0), v(90.0, 30.0))),
    ))
    .unwrap();
    assert_eq!(b.outline.len(), 4);
    assert!((whole(&b) - (1500.0 - 55.0 - 25.0 * PI + 900.0)).abs() < 0.2);
    assert_eq!(b.outline.iter().filter(|l| area(l) > 0.0).count(), 2);
    assert_eq!(b.holes.len(), 1);
    assert!(close(b.holes[0].at, v(5.0, -25.0)) && (b.holes[0].size - 3.2).abs() < 1e-3 && b.holes[0].kind == HoleKind::Mount);
    // A cutout that touches the edge in one corner does not take the board away.
    let b = from_kicad(&pcb(&(rect(v(0.0, 0.0), v(50.0, 30.0)) + &edge("gr_poly (pts (xy 0 0) (xy 10 5) (xy 5 10))")))).unwrap();
    assert!(whole(&b) > 1400.0);
}

#[test]
fn gaps_in_the_outline() {
    let with = |gap: f64| {
        let lines = [(0.0, 0.0, 40.0, 0.0), (40.0, 0.0, 40.0, 30.0), (40.0, 30.0, 0.0, 30.0), (0.0, 30.0, 0.0, gap)];
        let all: String = lines.iter().map(|(a, b, c, d)| edge(&format!("gr_line (start {a} {b}) (end {c} {d})"))).collect();
        // Twice the same line, and the mark of a cut.
        from_kicad(&pcb(&(all + &edge("gr_line (start 40 0) (end 0 0)") + &edge("gr_line (start 10 5) (end 10 25)"))))
    };
    for gap in [0.0, 0.003, 0.03, 0.049] {
        let b = with(gap).unwrap();
        assert!(b.outline.len() == 1 && (whole(&b) - 1200.0).abs() < 1.0);
    }
    let e = with(2.0).unwrap_err();
    assert!(e.contains("open at x 0.00, y") && e.contains("2.00 mm"), "{e}");
}

#[test]
fn edges_inside_turned_footprints() {
    // Corners come first, then the turn.
    let f = "(fp_rect (start 0 2) (end 10 4) (stroke (width 0.05) (type solid)) (layer \"Edge.Cuts\"))\n";
    let b = from_kicad(&pcb(&footprint("Cutout", "X1", "F.Cu", "100 50 30", f))).unwrap();
    for (x, y) in [(110.660, 48.464), (102.0, 53.464), (101.0, 51.732), (109.660, 46.732)] {
        assert!(has(&b, v(x, -y)), "{x} {y} {:?}", b.outline);
    }
    // Nothing is mirrored on the back, and an old arc turns with its footprint.
    let f = "(fp_arc (start 0 0) (end 5 0) (angle 90) (layer Edge.Cuts) (width 0.1))(fp_line (start 0 5) (end 0 0) (layer Edge.Cuts) (width 0.1))(fp_line (start 0 0) (end 5 0) (layer Edge.Cuts) (width 0.1))";
    let b = from_kicad(&pcb(&format!("(module Shape (layer B.Cu) (tedit 5A) (at 50 50 90) (fp_text reference X1 (at 0 0) (layer B.SilkS)){f})"))).unwrap();
    assert!(has(&b, v(50.0, -45.0)) && has(&b, v(55.0, -50.0)) && has(&b, v(50.0 + 12.5f64.sqrt(), -50.0 + 12.5f64.sqrt())));
}

#[test]
fn switches_with_their_middle_and_turn() {
    let keys = switch("Keys:SW_Hotswap_Kailh_MX_1.00u", "S1", "F.Cu", "50 50", &HOTSWAP)
        + &switch("Keys:SW_MX_PCB_1.00u", "S2", "F.Cu", "69.05 50 90", &MX)
        + &switch("Keys:MX_2.00u_90deg", "S3", "F.Cu", "88.1 59.525", &MX)
        + &switch("Keys:SW_choc_v1_1.00u", "S4", "B.Cu", "107.15 50 200", &CHOC)
        // This one counts from its first pin.
        + &switch("Keys:SW_Cherry_MX_1.00u_PCB", "S5", "F.Cu", "50 90 90", &MX.map(|(x, y, d)| (x - 2.54, y + 5.08, d)))
        + &switch("Unknown:Thing", "K6", "F.Cu", "69.05 90 17.3", &MX)
        + &footprint("Keys:Stabilizer_Cherry_MX_2.00u", "ST1", "F.Cu", "10 10", &hole("np_thru_hole", 0.0, 0.0, 4.0));
    let b = from_kicad(&pcb(&(rect(v(0.0, 0.0), v(150.0, 120.0)) + &keys))).unwrap();
    assert_eq!(b.switches.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["S1", "S2", "S3", "S4", "S5", "K6"]);
    let s = &b.switches;
    assert!(s[0].hotswap && !s[1].hotswap && s[0].kind == SwitchKind::Mx && s[3].kind == SwitchKind::Choc);
    assert_eq!((s[1].turn, s[1].raw_turn), (0.0, 90.0));
    assert_eq!((s[2].size, s[2].stabilizer.is_some()), (v(1.0, 2.0), true));
    assert_eq!((s[3].turn, s[3].raw_turn), (20.0, 20.0));
    // The offset (-2.54, 5.08) in KiCad, turned by 90 degrees.
    assert!(close(s[4].at, v(55.08, -92.54)), "{:?}", s[4].at);
    assert!(!b.sure && (s[5].turn - 17.3).abs() < 1e-9);
    assert!(b.holes.is_empty() && b.parts.is_empty(), "{:?} {:?}", b.holes, b.parts);

    // The same keys as from the layout reader, but only those that are on.
    let text = pcb(&(0..5).map(|i| switch("K:MX_1.00u", &format!("S{i}"), "F.Cu", &format!("{} 50", 50.0 + 19.05 * i as f64), &MX)).collect::<String>());
    let mut b = from_kicad(&text).unwrap();
    assert!(b.sure);
    assert_eq!(b.keys().unwrap(), layouts::from_board(&text).unwrap());
    b.switches[0].on = false;
    assert_eq!(b.keys().unwrap().len(), 4);
}

#[test]
fn parts_with_plugs() {
    let pins = |mirror: f64| -> String {
        (0..24).map(|i| {
            let (x, y) = if i < 12 { (-7.62, -13.97 + 2.54 * i as f64) } else { (7.62, 13.97 - 2.54 * (i - 12) as f64) };
            format!("(pad \"{}\" thru_hole circle (at {x} {}) (size 1.7 1.7) (drill 1.09) (layers \"*.Cu\"))\n", i + 1, y * mirror)
        }).collect()
    };
    let court = "(fp_rect (start -9 -18) (end 9 16) (stroke (width 0.05) (type solid)) (layer \"F.CrtYd\"))\n";
    let usb: String = (0..12).map(|i| format!("(pad \"A{i}\" smd rect (at {} -4) (size 0.3 1.1) (layers \"F.Cu\"))\n", i as f64 * 0.5 - 2.75)).collect();
    let usb = usb + "(pad \"S1\" thru_hole oval (at -4.3 0 90) (size 1 1.6) (drill oval 0.6 1.2))(pad \"\" np_thru_hole circle (at 2.9 -2.6) (size 0.65 0.65) (drill 0.65))(fp_line (start -4.5 -3.7) (end 4.5 3.7) (layer \"F.Fab\"))";
    let smd = "(pad \"1\" smd rect (at -1 0) (size 1 1))(pad \"2\" smd rect (at 1 0) (size 1 1))";
    let through = "(pad \"1\" thru_hole rect (at 0 0) (size 1.6 1.6) (drill 0.8))(pad \"2\" thru_hole oval (at 7.62 0) (size 1.6 1.6) (drill 0.8))";
    let b = from_kicad(&pcb(
        &(rect(v(0.0, 0.0), v(200.0, 100.0))
            + &footprint("MCU:Arduino_Pro_Micro", "U1", "F.Cu", "20 40 90", &(pins(1.0) + court))
            + &footprint("MCU:ProMicro", "U2", "B.Cu", "100 40", &pins(-1.0))
            + &footprint("Connector_USB:USB_C_Receptacle_HRO_TYPE-C-31-M-12", "J1", "F.Cu", "150 5 180", &usb)
            + &footprint("Button_Switch_SMD:SW_SPST_TL3342_H4.3mm", "SW1", "B.Cu", "150 50", smd)
            + &footprint("Button_Switch_SMD:SW_SPDT_PCM12", "SW2", "F.Cu", "170 50", smd)
            + &footprint("Connector_JST:JST_PH_S2B-PH-K_1x02", "J2", "F.Cu", "170 70", through)
            + &footprint("Diode_THT:D_DO-35_SOD27_P7.62mm", "D1", "B.Cu", "150 70 90", through)
            + &footprint("Resistor_SMD:R_0603_1608Metric", "R1", "B.Cu", "150 80", smd)
            + &footprint("Diode_SMD:D_SOD-123", "D2", "B.Cu", "150 85", smd)
            + &footprint("Capacitor_SMD:C_0402", "C1", "B.Cu", "150 90", smd)),
    ))
    .unwrap();
    let part = |n: &str| b.parts.iter().find(|p| p.name == n);
    let u = part("U1").unwrap();
    assert_eq!((u.what, u.size, u.turn), (PartKind::Controller, v(18.0, 34.0), 90.0));
    let plug = u.plug.unwrap();
    assert!(close(plug.at, v(2.0, -40.0)) && close(plug.way, v(-1.0, 0.0)), "{plug:?}");
    assert!(close(u.at, v(19.0, -40.0)));
    // On the back it was flipped, and its plug is in front.
    let u = part("U2").unwrap();
    assert!(u.back && close(u.plug.unwrap().way, v(0.0, -1.0)));
    let j = part("J1").unwrap();
    assert!(j.what == PartKind::Usb && close(j.plug.unwrap().way, v(0.0, 1.0)) && close(j.plug.unwrap().at, v(150.0, -1.3)), "{j:?}");
    assert_eq!(part("SW1").map(|p| (p.what, p.high, p.back)), Some((PartKind::Button, 4.3, true)));
    assert_eq!(part("SW2").unwrap().what, PartKind::Switch);
    assert_eq!(part("J2").unwrap().what, PartKind::Battery);
    assert_eq!(part("D1").map(|p| (p.what, p.high)), Some((PartKind::Other, 2.0)));
    assert!(["R1", "D2", "C1"].iter().all(|n| part(n).is_none()));
    // Low ones are kept apart, for what lies on the board itself.
    let low = b.low.as_ref().unwrap();
    assert_eq!(low.iter().map(|p| (p.name.as_str(), p.high, p.back)).collect::<Vec<_>>(), [("R1", 1.0, true), ("D2", 1.2, true), ("C1", 1.0, true)]);
    assert!(close(low[1].at, v(150.0, -85.0)) && low[1].size.x > 2.0);
    // Only the peg of the plug is a hole.
    assert_eq!(b.holes.len(), 1);
    assert_eq!(b.holes[0].kind, HoleKind::Other);
}

#[test]
fn screw_holes_by_footprint() {
    let ring: String = (0..8).map(|i| DVec2::from_angle(i as f64 * PI / 4.0) * 2.4).map(|p| hole("thru_hole", p.x, p.y, 0.5)).collect();
    let b = from_kicad(&pcb(
        &(rect(v(0.0, 0.0), v(100.0, 100.0))
            + &footprint("MountingHole:MountingHole_3.2mm_M3", "H1", "F.Cu", "5 5", &hole("np_thru_hole", 0.0, 0.0, 3.2))
            + &footprint("MountingHole:MountingHole_2.2mm_M2_Pad_Via", "H2", "F.Cu", "95 5", &(hole("thru_hole", 0.0, 0.0, 2.2) + &ring))
            + &footprint("Mine:Thing", "X1", "F.Cu", "5 95", &hole("np_thru_hole", 0.0, 0.0, 2.7))
            // The hole of the first one is drawn as well.
            + &edge("gr_circle (center 5 5) (end 6.6 5)")),
    ))
    .unwrap();
    assert_eq!(b.holes.iter().map(|h| (h.size, h.kind)).collect::<Vec<_>>(), [(3.2, HoleKind::Mount), (2.2, HoleKind::Mount), (2.7, HoleKind::Mount)]);
    assert!(b.parts.is_empty());
}

#[test]
fn old_and_new_files() {
    let old = "(kicad_pcb (version 20171130) (host pcbnew \"(5.1.9)\")\n(general (thickness 1.2))\n(gr_line (start 0 0) (end 30 0) (layer Edge.Cuts) (width 0.05))(gr_line (start 30 0) (end 30 20) (layer Edge.Cuts) (width 0.05))(gr_line (start 30 20) (end 0 0) (layer Edge.Cuts) (width 0.05) (tstamp 1))\n(module Keys:MX-1U (layer F.Cu) (tedit 0) (at 20 8) (fp_text reference K1 (at 0 0) (layer F.SilkS)) (pad \"\" np_thru_hole circle (at 0 0) (size 4 4) (drill 4) (layers *.Cu)))\n)";
    let b = from_kicad(old).unwrap();
    assert_eq!((b.thickness, b.switches.len(), b.switches[0].name.as_str()), (1.2, 1, "K1"));
    assert!((whole(&b) - 300.0).abs() < 1e-6);
    let new = "(kicad_pcb (version 20241229) (setup (stackup (layer \"F.Cu\" (thickness 0.035)) (layer \"dielectric 1\" (thickness 0.93)) (layer \"B.Cu\" (thickness 0.035))))\n(gr_rect (start 0 0) (end 10 10) (layers \"Edge.Cuts\" \"F.Mask\") (locked yes))\n(embedded_files (file (name \"a\") (data |KLUv/abc+=\nKLUv|))))";
    let b = from_kicad(new).unwrap();
    assert!((b.thickness - 1.0).abs() < 1e-9 && b.outline.len() == 1);
}

// ---- Gerber ----

#[test]
fn a_board_and_its_files_agree() {
    let spots = [(20.0, 20.0, 0.0), (39.05, 20.0, 90.0), (60.0, 35.0, 17.3)];
    let mounts = [(4.0, 4.0), (96.0, 4.0), (96.0, 56.0), (4.0, 56.0)];
    let mut kicad = edge("gr_line (start 0 0) (end 90 0)") + &edge("gr_arc (start 90 0) (mid 97.0710678 2.9289322) (end 100 10)")
        + &edge("gr_line (start 100 10) (end 100 60)") + &edge("gr_line (start 100 60) (end 0 60)") + &edge("gr_line (start 0 60) (end 0 0)");
    kicad += &mounts[1..].iter().map(|(x, y)| edge(&format!("gr_circle (center {x} {y}) (end {} {y})", x + 2.0))).collect::<String>();
    kicad += &footprint("MountingHole:MountingHole_4mm", "H1", "F.Cu", "4 4", &hole("np_thru_hole", 0.0, 0.0, 4.0));
    kicad += &spots.iter().map(|(x, y, t)| switch("K:Hotswap_MX_1.00u", "S", "F.Cu", &format!("{x} {y} {t}"), &HOTSWAP)).collect::<String>();
    let k = from_kicad(&pcb(&kicad)).unwrap();

    let mut lines = path(&[(100.0, -10.0), (100.0, -60.0), (0.0, -60.0), (0.0, 0.0), (90.0, 0.0)]) + "G75*\nG02*\nX100000000Y-10000000I0J-10000000D01*\nG01*\n";
    // Circles come as two halves.
    lines += &mounts[1..].iter().map(|(x, y)| {
        let at = |d: f64| format!("X{}Y{}", ((x + d) * 1e6) as i64, (-y * 1e6) as i64);
        format!("{}D02*\nG75*\nG02*\n{}I-2000000J0D01*\nG01*\n{}D02*\nG75*\nG02*\n{}I2000000J0D01*\nG01*\n", at(2.0), at(-2.0), at(-2.0), at(2.0))
    }).collect::<String>();
    let mut groups: Vec<(DVec2, f64, &[(f64, f64, f64)])> = spots.iter().map(|(x, y, t)| (v(*x, -y), *t, &HOTSWAP[..])).collect();
    groups.push((v(4.0, -4.0), 0.0, &[(0.0, 0.0, 4.0)]));
    let g = files(&[("b-Edge_Cuts.gm1", &gerber(&lines)), ("b.drl", &drill(&groups)), ("b-F_Mask.gts", "%FSLAX46Y46*%\n%MOMM*%\nM02*")]).unwrap();

    assert_eq!((g.name.as_str(), g.sure, k.sure), ("b", false, true));
    assert!((whole(&k) - whole(&g)).abs() < 0.01 && k.outline.len() == 1 && g.outline.len() == 1);
    assert!(k.outline[0].iter().all(|p| has(&g, *p)));
    assert_eq!((k.holes.len(), g.holes.len(), k.switches.len(), g.switches.len()), (4, 4, 3, 3));
    for h in &k.holes {
        assert!(g.holes.iter().any(|o| close(o.at, h.at) && (o.size - h.size).abs() < 0.01 && o.kind == HoleKind::Mount));
    }
    for s in &k.switches {
        let o = g.switches.iter().find(|o| close(o.at, s.at)).unwrap();
        assert!((o.raw_turn - s.raw_turn).abs() < 0.05 && (o.turn - s.turn).abs() < 0.05 && o.hotswap && o.on && o.size == s.size);
    }
}

#[test]
fn ways_to_draw_an_outline() {
    let one = |text: &str| files(&[("x.gko", text)]).unwrap();
    // No D01 after the first, and a line break in the middle of a number.
    let b = one("%FSLAX24Y24*%\r\n%MOIN*%\r\nG01*\r\n%ADD10C,0.01*%\r\nD10*\r\nX0Y0D02*\r\nX39\r\n370D01*\r\nY19685*\r\nX0*\r\nY0*\r\nM02*\r\n");
    assert!((whole(&b) - 100.0 * 50.0).abs() < 1.0, "{}", whole(&b));
    // Zeros at the end left out, and the unit in the old way.
    let b = one("G70*\n%FSTAX24Y24*%\n%ADD10C,0.01*%\nG54D10*\nG01X0Y0D02*\nX04D01*\nY02D01*\nX0D01*\nY0D01*\nM02*\n");
    assert!((whole(&b) - 8.0 * 25.4 * 25.4).abs() < 0.1, "{}", whole(&b));
    // No unit at all, but far too small for mm.
    assert!((whole(&one("%FSLAX24Y24*%\n%ADD10C,0.01*%\nD10*\nG01X0Y0D02*\nX40000D01*\nY20000D01*\nX0D01*\nY0D01*\nM02*\n")) - 8.0 * 25.4 * 25.4).abs() < 0.1);
    // A full circle, whole and as quarters without signs.
    let full = one(&gerber("X30000000Y0D02*\nG75*\nG03*\nX30000000Y0I-30000000J0D01*\n"));
    let quarters = one(&gerber("G74*\nX30000000Y0D02*\nG03*\nX0Y30000000I30000000J0D01*\nX-30000000Y0I0J30000000D01*\nX0Y-30000000I30000000J0D01*\nX30000000Y0I0J30000000D01*\n"));
    for b in [full, quarters] {
        assert!((whole(&b) - 900.0 * PI).abs() < 1.0 && area(&b.outline[0]) > 0.0, "{}", whole(&b));
    }
    // A filled area with a hole that is reached by a cut.
    let cut = [(0.0, 0.0), (50.0, 0.0), (50.0, 40.0), (0.0, 40.0), (0.0, 20.0), (10.0, 20.0), (10.0, 30.0), (30.0, 30.0), (30.0, 10.0), (10.0, 10.0), (10.0, 20.0), (0.0, 20.0), (0.0, 0.0)];
    let b = one(&gerber(&format!("G36*\n{}G37*\n", path(&cut))));
    assert!(b.outline.len() == 2 && (whole(&b) - 1600.0).abs() < 0.1, "{:?}", b.outline);
}

#[test]
fn the_same_holes_in_every_format() {
    let all = |b: &Board| b.holes.iter().map(|h| (h.at, h.size)).collect::<Vec<_>>();
    let head = |unit: &str, tool: &str, body: &str| format!("M48\n; #@! TF.FileFunction,NonPlated,1,2,NPTH\n{unit}\nT1C{tool}\n%\nG90\nG05\nT1\n{body}T0\nM30\n");
    let texts = [
        head("METRIC", "3.200", "X9.66Y6.732\nX90.5Y6.732\nY50.0\n"),
        head("METRIC,LZ", "3.200", "X00966Y006732\nX0905Y006732\nX0905Y05\n"),
        head("METRIC,TZ,000.000", "3.200", "X9660Y6732\nX90500Y6732\nX90500Y50000\n"),
        head("INCH,TZ", "0.1260", "X3803Y2650\nX35630Y2650\nX35630Y19685\n"),
        // No header line says how the numbers are written.
        "M48\nM72\nT01F00S00C0.1260\n%\nT01\nX003803Y00265\nX03563Y00265\nX03563Y019685\nM30\n".into(),
        head("METRIC", "3.200", "G91\nX9.66Y6.732\nX80.84\nY43.268\n"),
        "%FSLAX46Y46*%\n%TF.FileFunction,NonPlated,1,2,NPTH,Drill*%\n%MOMM*%\n%ADD10C,3.2*%\nD10*\nX9660000Y6732000D03*\nX90500000Y6732000D03*\nY50000000D03*\nM02*\n".into(),
    ];
    for t in &texts {
        let b = with_box(t);
        let found = all(&b);
        assert_eq!(found.len(), 3, "{t}");
        for p in [v(9.66, 6.732), v(90.5, 6.732), v(90.5, 50.0)] {
            assert!(found.iter().any(|(q, s)| q.distance(p) < 0.004 && (s - 3.2).abs() < 0.005), "{p} {found:?} {t}");
        }
    }
    // Repeated holes, ten millimeters apart.
    assert_eq!(with_box(&head("METRIC", "3.000", "X10.0Y10.0\nR5X10.0\n")).holes.len(), 6);
}

#[test]
fn slots_and_routed_cutouts() {
    let head = "M48\n; #@! TF.FileFunction,NonPlated,1,2,NPTH\nMETRIC\nT1C1.000\n%\nG90\nG05\nT1\n";
    let one = with_box(&format!("{head}X20.0Y20.0G85X23.0Y20.0\nM30\n"));
    let routed = with_box(&format!("{head}G00X20.0Y20.0\nM15\nG01X23.0Y20.0\nM16\nG05\nM30\n"));
    let k = from_kicad(&pcb(&(rect(v(0.0, 0.0), v(100.0, 60.0)) + &footprint("X:Y", "J1", "F.Cu", "21.5 40 90", "(pad \"\" np_thru_hole oval (at 0 0 90) (size 1 4) (drill oval 1 4 (offset 3 0)))(pad \"1\" smd rect (at 9 0) (size 1 1))")))).unwrap();
    for b in [one, routed] {
        assert_eq!(b.holes.len(), 1);
        assert!(close(b.holes[0].at, v(21.5, 20.0)) && b.holes[0].size == 1.0 && b.holes[0].kind == HoleKind::Other);
    }
    assert!(k.holes.len() == 1 && close(k.holes[0].at, v(21.5, -40.0)));
    // A closed path takes out a whole piece.
    let b = with_box(&format!("{head}G00X20.0Y20.0\nM15\nG01X30.0Y20.0\nY30.0\nX20.0\nY20.0\nM16\nG05\nM30\n"));
    assert!(b.outline.len() == 2 && (whole(&b) - (6000.0 - 120.0 - PI / 4.0)).abs() < 0.1, "{}", whole(&b));
}

#[test]
fn drills_measured_from_another_place() {
    let spots = [(20.0, 20.0), (80.0, 20.0), (80.0, 45.0), (20.0, 50.0), (33.0, 31.0)];
    let flashes: String = spots.iter().map(|(x, y)| format!("X{}Y{}D03*\n", x * 1e6, y * 1e6)).collect();
    let copper = format!("%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,5*%\nD10*\n{flashes}M02*\n");
    let away: Vec<(DVec2, f64, &[(f64, f64, f64)])> = spots.iter().map(|(x, y)| (v(x - 200.0, y + 35.0), 0.0, &[(0.0, 0.0, 3.2)][..])).collect();
    let b = files(&[("a-Edge_Cuts.gm1", &gerber(&path(&BOX))), ("a-F_Cu.gtl", &copper), ("a.drl", &drill(&away))]).unwrap();
    assert_eq!(b.holes.len(), 5);
    assert!(spots.iter().all(|(x, y)| b.holes.iter().any(|h| close(h.at, v(*x, *y)))));
}

#[test]
fn switches_by_their_holes() {
    let jitter = HOTSWAP.map(|(x, y, d)| (x + 0.05 * (x * 7.0).sin(), y + 0.05 * (y * 5.0).cos() - 0.05, d));
    let back = MX.map(|(x, y, d)| (-x, y, d));
    let low = CHOC.map(|(x, y, d)| (x, y, if d == 1.27 { 3.0 } else if d == 3.43 { 5.0 } else { d }));
    let bare: Vec<_> = MX.iter().copied().filter(|h| h.2 != 1.75).collect();
    let kinds: [(&[(f64, f64, f64)], f64, SwitchKind, bool); 8] = [
        (&MX, 0.0, SwitchKind::Mx, false),
        (&MX, 90.0, SwitchKind::Mx, false),
        (&back, 17.3, SwitchKind::Mx, false),
        (&bare, 270.0, SwitchKind::Mx, false),
        (&jitter, 180.0, SwitchKind::Mx, true),
        (&CHOC, 0.0, SwitchKind::Choc, false),
        (&low, 10.0, SwitchKind::Choc, true),
        (&CHOC2, 0.0, SwitchKind::Choc, false),
    ];
    for (holes, turn, kind, hotswap) in kinds {
        let b = with_box(&drill(&[(v(40.0, 30.0), turn, holes)]));
        assert_eq!(b.switches.len(), 1, "{kind:?} {turn}");
        let s = &b.switches[0];
        // The Choc ones above have their pins at the front.
        let front = if kind == SwitchKind::Choc { 180.0 } else { 0.0 };
        let off = (s.raw_turn - turn - front).rem_euclid(360.0);
        assert!(close(s.at, v(40.0, 30.0)) || close(s.at, v(40.0, 30.05)) || s.at.distance(v(40.0, 30.0)) < 0.08, "{s:?}");
        assert!(off < 1.5 || off > 358.5, "{s:?}");
        assert!(s.kind == kind && s.hotswap == hotswap && s.on && b.holes.is_empty() && !b.sure, "{s:?}");
    }
    // Without pins it is only a guess, next to one that is certain.
    let b = with_box(&drill(&[(v(20.0, 30.0), 0.0, &MX), (v(60.0, 30.0), 0.0, &MX[..3])]));
    assert_eq!(b.switches.iter().map(|s| s.on).collect::<Vec<_>>(), [true, false]);
}

#[test]
fn what_only_looks_like_a_switch() {
    // Four screws, the pins of a controller, and a screw between pins.
    let screws = [(4.0, -4.0, 4.0), (96.0, -4.0, 4.0), (96.0, -56.0, 4.0), (4.0, -56.0, 4.0), (30.0, -30.0, 4.0)];
    let pins: Vec<_> = (0..24).map(|i| (50.0 + (i % 2) as f64 * 15.24, -(15.0 + (i / 2) as f64 * 2.54), 1.0)).collect();
    let b = files(&[
        ("a-Edge_Cuts.gm1", &gerber(&path(&BOX))),
        ("a-NPTH.drl", &drill(&[(DVec2::ZERO, 0.0, &screws)])),
        ("a-PTH.drl", &drill(&[(DVec2::ZERO, 0.0, &pins)])),
    ])
    .unwrap();
    assert!(b.switches.is_empty() && b.holes.len() == 5 && b.holes.iter().all(|h| h.kind == HoleKind::Mount));
}

#[test]
fn controllers_by_their_pins() {
    let pins: Vec<_> = (0..24).map(|i| (if i < 12 { -7.62 } else { 7.62 }, 2.54 * (i % 12) as f64 - 13.97, 1.0)).collect();
    // One row alone is a header, and close rows are a chip.
    let header: Vec<_> = (0..12).flat_map(|i| [(0.0, 2.54 * i as f64, 1.0), (7.62, 2.54 * i as f64, 1.0)]).collect();
    let b = with_box(&drill(&[(v(20.0, 30.0), 0.0, &MX), (v(60.0, 40.0), 90.0, &pins), (v(85.0, 45.0), 0.0, &header)]));
    assert_eq!((b.switches.len(), b.parts.len()), (1, 1), "{:?}", b.parts);
    let p = &b.parts[0];
    assert!(p.what == PartKind::Controller && close(p.at, v(60.0, 40.0)) && p.turn == 90.0 && p.plug.is_none(), "{p:?}");
    // The plate is open above it, and what is not known is told.
    let c = ekcad_core::case::Case::new("A".into(), b);
    let values: Vec<f64> = c.style.formulas().into_iter().map(|f| ekcad_core::formula::evaluate(f, &vec![]).unwrap()).collect();
    let made = ekcad_core::case::build(&c, &values, None, &[]).unwrap();
    assert!(!ekcad_core::planar::inside(c.board.parts[0].at, &made.facts.plate));
    assert!(made.notes.iter().any(|n| n.contains("found by its pins")), "{:?}", made.notes);
}

#[test]
fn stabilizers_and_long_keys() {
    let bar = |s: f64| [(s, -7.0, 3.05), (-s, -7.0, 3.05), (s, 8.24, 4.0), (-s, 8.24, 4.0)];
    let with = |turn: f64, half: f64| {
        let all: Vec<_> = MX.iter().copied().chain(bar(half)).collect();
        with_box(&drill(&[(v(52.0, 30.0), turn, &all)]))
    };
    for (turn, half, size, reach) in [(0.0, 11.9, v(2.0, 1.0), 11.938), (180.0, 50.0, v(6.25, 1.0), 50.0)] {
        // The board is too small for the long one, but its holes count.
        let b = with(turn, half);
        assert_eq!(b.switches.len(), 1);
        assert_eq!((b.switches[0].size, b.switches[0].stabilizer), (size, Some(reach)));
        assert_eq!(b.switches[0].bar, Some(turn));
        assert!(b.holes.is_empty(), "{:?}", b.holes);
    }
    // Turned against its switch.
    let side: Vec<_> = MX.iter().copied().chain(bar(11.9).map(|(x, y, d)| (y, x, d))).collect();
    let b = with_box(&drill(&[(v(50.0, 30.0), 0.0, &side)]));
    assert_eq!((b.switches[0].size, b.switches[0].turn, b.switches.len()), (v(1.0, 2.0), 0.0, 1));
    assert!([90.0, 270.0].contains(&b.switches[0].bar.unwrap()));
    // Without a stabilizer the place between two rows shows a tall key.
    let u = 19.05;
    let b = with_box(&drill(&[(v(30.0, 20.0), 0.0, &MX), (v(30.0, 20.0 + u), 0.0, &MX), (v(30.0 + u, 20.0 + u / 2.0), 0.0, &MX)]));
    let long: Vec<_> = b.switches.iter().filter(|s| s.size != DVec2::ONE).collect();
    assert!(long.len() == 1 && long[0].size == v(1.0, 2.0) && close(long[0].at, v(30.0 + u, 20.0 + u / 2.0)) && long[0].bar.is_none());
    // In KiCad the stabilizer is a part of its own.
    let b = from_kicad(&pcb(&(switch("K:MX_3.00u", "S1", "F.Cu", "50 50", &MX) + &switch("K:MX_Stab_3u", "ST", "F.Cu", "50 50", &bar(19.05))))).unwrap();
    assert!(b.switches.len() == 1 && b.switches[0].stabilizer == Some(19.05) && b.switches[0].bar == Some(0.0) && b.holes.is_empty() && b.parts.is_empty());
}

#[test]
fn widths_from_the_distances_in_a_row() {
    let bar = |s: f64| [(s, -7.0, 3.05), (-s, -7.0, 3.05), (s, 8.24, 4.0), (-s, 8.24, 4.0)];
    let rows: [&[f64]; 5] = [
        &[1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 2.0],
        &[1.5, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.5],
        &[1.75, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 2.25],
        &[2.25, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 2.75],
        &[1.25, 1.25, 1.25, 6.25, 1.25, 1.25, 1.25, 1.25],
    ];
    let (mut keys, mut want) = (vec![], vec![]);
    for (r, row) in rows.iter().enumerate() {
        let mut x = 0.0;
        for w in *row {
            let holes: Vec<_> = MX.iter().copied().chain(if *w > 6.0 { bar(50.0).to_vec() } else if *w >= 2.0 { bar(11.938).to_vec() } else { vec![] }).collect();
            keys.push((v((x + w / 2.0) * 19.05, 80.0 - 19.05 * r as f64), 0.0, holes));
            want.push(*w);
            x += w;
        }
    }
    let read = |keys: &[(DVec2, f64, Vec<(f64, f64, f64)>)]| {
        let b = with_box(&drill(&keys.iter().map(|k| (k.0, k.1, &k.2[..])).collect::<Vec<_>>()));
        b.switches.iter().map(|s| s.size.x).collect::<Vec<_>>()
    };
    assert_eq!(read(&keys), want);
    // A column a little apart has keys of 1U.
    let u = 19.05;
    let gap: Vec<_> = (0..3).flat_map(|r| [0.0, 1.0, 2.25].map(|x| (v(20.0 + x * u, 10.0 + r as f64 * u), 0.0, MX.to_vec()))).collect();
    assert!(read(&gap).iter().all(|w| *w == 1.0), "{:?}", read(&gap));
}

#[test]
fn long_keys_whose_names_do_not_say_it() {
    let bar = [(11.938, -7.0, 3.05), (-11.938, -7.0, 3.05), (11.938, 8.24, 4.0), (-11.938, 8.24, 4.0)];
    let sizes = |name: &str, turn: u32| {
        let b = from_kicad(&pcb(&(switch(name, "S1", "F.Cu", "50 50", &MX) + &switch("K:Stabilizer_Cherry_MX_2.00u", "ST", "F.Cu", &format!("50 50 {turn}"), &bar)))).unwrap();
        (b.switches[0].size, b.switches[0].turn, b.switches[0].stabilizer, b.keys().unwrap()[0].size)
    };
    assert_eq!(sizes("K:SW_Cherry_MX_ISOEnter_PCB", 90), (v(1.25, 2.0), 0.0, Some(11.938), v(1.25, 2.0)));
    assert_eq!(sizes("K:SW_MX_HS_CPG151101S11_1u", 90), (v(1.0, 2.0), 0.0, Some(11.938), v(1.0, 2.0)));
    assert_eq!(sizes("K:SW_MX_HS_CPG151101S11_1u", 0), (v(2.0, 1.0), 0.0, Some(11.938), v(2.0, 1.0)));
    assert_eq!(sizes("K:SW_MX_2.25u", 0).0, v(2.25, 1.0));
}

// ---- Choosing files ----

#[test]
fn zips_folders_and_single_files() {
    let dir = tempfile::tempdir().unwrap();
    let outline = gerber(&path(&BOX));
    let holes = drill(&[(v(40.0, 30.0), 0.0, &MX)]);
    let map = gerber(&path(&[(0.0, 0.0), (300.0, 0.0), (300.0, 300.0), (0.0, 0.0)])).replace("Profile,NP", "Drillmap");
    let other = "%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,0.1*%\nD10*\n".to_string() + &path(&[(10.0, 10.0), (20.0, 10.0), (20.0, 20.0), (10.0, 10.0)]) + "M02*\n";
    let plain = outline.replace("G04 #@! TF.FileFunction,Profile,NP*\n", "");
    let set = [("fab/k-Edge_Cuts.gm1", &outline), ("fab/k-drl_map.gbr", &map), ("fab/k.drl", &holes), ("fab/k-User_1.gm2", &other), ("__MACOSX/fab/._k.drl", &map), ("fab/readme.txt", &"Hello".to_string())];
    let zip = |name: &str, set: &[(&str, &String)]| {
        let to = dir.path().join(name);
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&to).unwrap());
        for (n, t) in set {
            zip.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(t.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        to
    };
    let from_zip = read(&zip("k.zip", &set)).unwrap();
    assert_eq!((from_zip.name.as_str(), from_zip.switches.len(), whole(&from_zip).round()), ("k", 1, 6000.0));
    std::fs::create_dir(dir.path().join("fab")).unwrap();
    set.iter().filter(|s| s.0.starts_with("fab")).for_each(|(n, t)| std::fs::write(dir.path().join(n), t).unwrap());
    // Another board in the same folder does not get in the way of one file.
    assert_eq!(read(&dir.path().join("fab")).unwrap(), from_zip);
    std::fs::write(dir.path().join("fab/z-Edge_Cuts.gm1"), &other.replace("%MOMM", "%TF.FileFunction,Profile,NP*%%MOMM")).unwrap();
    std::fs::write(dir.path().join("fab/z.drl"), &holes).unwrap();
    assert_eq!(read(&dir.path().join("fab/k.drl")).unwrap(), from_zip);
    assert!(read(&dir.path().join("fab")).unwrap_err().contains("several boards: k, z"));
    // Names from other programs, and two layers that could be the outline.
    let b = files(&[("Gerber_BoardOutlineLayer.GKO", &plain), ("Drill_PTH_Through.DRL", &holes), ("Gerber_Mechanical.GM2", &other)]).unwrap();
    assert!(whole(&b).round() == 6000.0 && b.switches.len() == 1);
    assert_eq!(whole(&files(&[("b.GM1", &other), ("b.GM3", &plain), ("b.TXT", &holes)]).unwrap()).round(), 6000.0);

    // A KiCad board is the better source.
    let board = pcb(&rect(v(0.0, 0.0), v(10.0, 10.0)));
    std::fs::write(dir.path().join("fab/mine.kicad_pcb"), &board).unwrap();
    assert_eq!((read(&dir.path().join("fab")).unwrap().name.as_str(), read(&zip("m.zip", &[("x/mine.kicad_pcb", &board)])).unwrap().name.as_str()), ("mine", "mine"));

    // A small file that is enormous when unpacked.
    let bomb = dir.path().join("bomb.zip");
    let mut z = zip::ZipWriter::new(std::fs::File::create(&bomb).unwrap());
    z.start_file("a.drl", zip::write::SimpleFileOptions::default()).unwrap();
    let zeros = vec![b'0'; 1 << 20];
    (0..110).for_each(|_| z.write_all(&zeros).unwrap());
    z.finish().unwrap();
    assert!(read(&bomb).unwrap_err().contains("too large"));
    std::fs::write(dir.path().join("no.zip"), "hello").unwrap();
    assert!(read(&dir.path().join("no.zip")).unwrap_err().contains("zip"));
    assert!(read(&dir.path().join("missing.kicad_pcb")).is_err());
}

// ---- Damaged files ----

#[test]
fn helpful_errors() {
    let says = |r: Result<Board, String>, what: &str| {
        let e = r.unwrap_err();
        assert!(e.contains(what), "{e}");
    };
    says(from_kicad("(kicad_pcb (version 20240108) (generator \"pcbnew\"))"), "empty");
    says(from_kicad("(kicad_sch (version 1))"), "schematic");
    says(from_kicad("hello"), "not a KiCad board");
    says(from_kicad("(kicad_pcb (gr_line (start 0 0)"), "cut off");
    says(from_kicad("(kicad_pcb (title \"a"), "cut off");
    says(from_kicad(&format!("(kicad_pcb {}", "(".repeat(100_000))), "damaged");
    says(files(&[]), "no Gerber");
    says(files(&[("a.drl", "Just some text")]), "no Gerber");
    says(files(&[("a.gm1", "%MOMM*%\nX5Y5D02*\nX9Y9D01*\n"), ("a.drl", "M48\n%\n")]), "a.gm1");
    says(files(&[("a.drl", "M48\nMETRIC\nT1C1\n%\nT1\nX1.0Y1.0\nM25\n")]), "repeats");
    says(files(&[("a.drl", "M48\nMETRIC\nT1C1\n%\nT1\nX99999999999.0Y1.0\n")]), "kilometers");
    says(files(&[("a.drl", "M48\nMETRIC\nT1\n%\nT1\nX1.0Y1.0\n")]), "how large");
    // Loops without an end would be here.
    says(files(&[("a.drl", &format!("M48\nMETRIC\nT1C1\n%\nT1\nX0.0Y0.0\n{}", "R4000000000X0.0\n".repeat(20)))]), "too many");
}

#[test]
fn damaged_files_never_stop_the_program() {
    let kicad = pcb(
        &(edge("gr_arc (start 0 0) (mid 5 -2) (end 10 0)") + &edge("gr_line (start 10 0) (end 0 0)")
            + "(gr_arc (start 100 90) (end 100 80) (angle 90) (layer Edge.Cuts))"
            + &edge("gr_curve (pts (xy 0 0) (xy 0 -20) (xy 30 -20) (xy 30 0))")
            + &switch("K:Hotswap_MX_2.00u", "S1", "F.Cu", "50 50 30", &HOTSWAP)
            + &footprint("X:SW_H4.5mm_é", "J1", "B.Cu", "1 2 3", "(pad \"1\" thru_hole oval (at 1 2 3) (size 1 2) (drill oval 1 2 (offset 1 1)))")),
    );
    let lines = gerber(&(path(&BOX) + "G74*\nG02*\nX5000000Y5000000I3000000J1000000D01*\nG36*\nX1Y1D02*\nX9Y9D01*\nX1Y9D01*\nG37*\n" + "%SRX2Y1I60.0J0*%\n%ABD12*%\nX1Y1D02*\nX9Y9D01*\n%AB*%\nD12*\nX5Y5D03*\n%SR*%\n"));
    let holes = drill(&[(v(40.0, 30.0), 12.0, &MX)]) + "G00X1.0Y1.0\nM15\nG03X3.0Y1.0A1.0\nM16\nX1Y1G85X2Y2\nR3X1Y1\n";
    // Always the same numbers, so a failure can be repeated.
    let mut seed = 12345u64;
    let mut random = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let parts: [&[u8]; 14] = [b"(", b")", b"\"", b"*", b"%", b"9999999", b"-", b".", b"\n", b"e99", b"NaN", b"G85", b"\xff", b"0"];
    for _ in 0..3000 {
        let mut damage = |t: &str| {
            let mut b = t.as_bytes().to_vec();
            for _ in 0..1 + random(4) {
                let at = random(b.len());
                match random(4) {
                    0 => b.truncate(at.max(1)),
                    1 => drop(b.remove(at)),
                    _ => {
                        let p = parts[random(parts.len())];
                        b.splice(at..(at + random(3)).min(b.len()), p.iter().copied());
                    }
                }
                if b.is_empty() {
                    b.push(b'(');
                }
            }
            String::from_utf8_lossy(&b).into_owned()
        };
        let _ = from_kicad(&damage(&kicad)).map(|b| b.keys());
        let _ = files(&[("a-Edge_Cuts.gm1", &damage(&lines)), ("a.drl", &damage(&holes))]);
    }
}

// ---- Found by reviewers ----

fn lines(list: &[(f64, f64, f64, f64)]) -> String {
    list.iter().map(|(a, b, c, d)| edge(&format!("gr_line (start {a} {b}) (end {c} {d})"))).collect()
}
const FOUR: [(f64, f64, f64, f64); 4] = [(0.0, 0.0, 100.0, 0.0), (100.0, 0.0, 100.0, 60.0), (100.0, 60.0, 0.0, 60.0), (0.0, 60.0, 0.0, 0.0)];

#[test]
fn other_things_from_the_makers_of_switches() {
    let pins = "(pad \"A\" thru_hole rect (at 0 0) (size 2 2) (drill 1))(pad \"B\" thru_hole circle (at 0 5) (size 2 2) (drill 1))(pad \"C\" thru_hole circle (at 0 2.5) (size 2 2) (drill 1))";
    let two = "(pad \"1\" smd rect (at -1 0) (size 1 1))(pad \"2\" smd rect (at 1 0) (size 1 1))";
    // Pin 1 in the first place, and the box around it 2.5 to the left and 4.5 to the front.
    let matias = "(pad \"1\" thru_hole circle (at 0 0) (size 2.5 2.5) (drill 1.5))(pad \"2\" thru_hole circle (at -5 0.5) (size 2.5 2.5) (drill 1.5))(fp_rect (start -11.1 -2.5) (end 6.1 11.5) (layer \"F.Fab\"))";
    let b = from_kicad(&pcb(
        &(footprint("Rotary_Encoder:RotaryEncoder_Alps_EC11E-Switch_Vertical_H20mm", "SW1", "F.Cu", "100 60 90", pins)
            + &footprint("Keys:Encoder_EC11_MX", "SW2", "F.Cu", "150 60", pins)
            + &footprint("Button_Switch_SMD:SW_Push_1P1T-MP_NO_Horizontal_Alps_SKRTLAE010", "SW3", "F.Cu", "100 90", two)
            + &footprint("Button_Switch_Keyboard:SW_Matias_2.00u", "SW4", "F.Cu", "50 60", matias)),
    ))
    .unwrap();
    assert_eq!(b.parts.iter().map(|p| (p.name.as_str(), p.what)).collect::<Vec<_>>(), [("SW1", PartKind::Other), ("SW2", PartKind::Other), ("SW3", PartKind::Button)]);
    let [s] = &b.switches[..] else { panic!("{:?}", b.switches) };
    assert!(s.name == "SW4" && s.kind == SwitchKind::Alps && s.size == v(2.0, 1.0) && close(s.at, v(47.5, -64.5)) && b.sure, "{s:?}");
}

#[test]
fn long_screw_holes_and_modules_with_screw_holes() {
    let oval = "(pad \"1\" thru_hole oval (at 0 0) (size 8 10) (drill oval 4.3 6.2) (layers \"*.Cu\"))";
    let nano = |more: &str| (0..30).map(|i| format!("(pad \"{}\" thru_hole circle (at {} {}) (size 1.6 1.6) (drill 1))", i + 1, if i < 15 { 0.0 } else { 15.24 }, 2.54 * if i < 15 { i } else { 29 - i } as f64)).collect::<String>() + more;
    let b = from_kicad(&pcb(
        &(rect(v(0.0, 0.0), v(200.0, 100.0))
            + &footprint("MountingHole:MountingHole_4.3x6.2mm_M4_Pad", "H1", "F.Cu", "95 20", oval)
            + &footprint("Module:Arduino_Nano_WithMountingHoles", "U1", "F.Cu", "30 40", &nano("(pad \"\" np_thru_hole circle (at 0 -2.54) (size 1.8 1.8) (drill 1.8))"))),
    ))
    .unwrap();
    assert!(b.holes.iter().any(|h| h.kind == HoleKind::Mount && h.size == 4.3 && close(h.at, v(95.0, -20.0))), "{:?}", b.holes);
    // Its pins are counted from the end without the plug.
    let u = b.parts.iter().find(|p| p.name == "U1").unwrap();
    assert!(u.what == PartKind::Controller && close(u.plug.unwrap().way, v(0.0, -1.0)));
    let b = with_box("M48\n; #@! TF.FileFunction,Plated,1,2,PTH\nMETRIC\nT1C4.300\n%\nG05\nT1\nX95.0Y19.05G85X95.0Y20.95\nM30\n");
    assert!(b.holes.len() == 1 && b.holes[0].kind == HoleKind::Mount && b.holes[0].size == 4.3 && close(b.holes[0].at, v(95.0, 20.0)));
}

#[test]
fn the_turn_of_a_switch_comes_from_its_holes() {
    let front = MX.map(|(x, y, d)| (-x, -y, d));
    let b = from_kicad(&pcb(&(switch("K:MX_1.00u", "S1", "F.Cu", "50 50", &front) + &switch("K:MX_1.00u", "S2", "B.Cu", "80 50 197.3", &front)))).unwrap();
    assert_eq!(b.switches.iter().map(|s| s.raw_turn).collect::<Vec<_>>(), [180.0, 197.3 - 180.0]);
    let g = with_box(&drill(&[(v(50.0, 30.0), 0.0, &front)]));
    assert_eq!(g.switches[0].raw_turn, 180.0);
}

#[test]
fn rectangles_with_round_corners() {
    for (r, area) in [(5.0, 6000.0 - (100.0 - 25.0 * PI)), (99.0, 40.0 * 60.0 + 900.0 * PI), (0.0, 6000.0)] {
        let b = from_kicad(&pcb(&edge(&format!("gr_rect (start 100 0) (end 0 60) (radius {r})")))).unwrap();
        assert!(b.outline.len() == 1 && (whole(&b) - area).abs() < 0.6, "{r} {}", whole(&b));
    }
}

#[test]
fn a_single_key_between_shifted_columns() {
    let u = 19.05;
    let at = [(0.0, 0.0), (0.0, u), (2.0 * u, 0.0), (2.0 * u, u), (u, u / 2.0)];
    let b = with_box(&drill(&at.map(|(x, y)| (v(20.0 + x, 15.0 + y), 0.0, &MX[..]))));
    assert!(b.switches.len() == 5 && b.switches.iter().all(|s| s.size == DVec2::ONE && s.stabilizer.is_none()));
}

#[test]
fn plugs_of_more_modules() {
    let pins = |n: usize| (0..n).map(|i| format!("(pad \"{}\" thru_hole circle (at -7.62 {}) (size 1.7 1.7) (drill 1))", i + 1, 2.54 * i as f64)).collect::<String>();
    let both: String = (0..12).map(|i| format!("(pad \"A{i}\" smd rect (at {x} -0.76) (size 0.3 1.1))(pad \"B{i}\" smd rect (at {x} 0.76) (size 0.3 1.1))", x = i as f64 * 0.5 - 2.73)).collect();
    let names = ["Adafruit_QTPY_2040", "Adafruit_Feather", "Maple_Mini", "RP2040_Stamp", "WEMOS_D1_mini_light"];
    let modules: String = names.iter().enumerate().map(|(i, n)| footprint(&format!("M:{n}"), &format!("U{i}"), "F.Cu", &format!("{} 50", 40 * i), &pins(8))).collect();
    let b = from_kicad(&pcb(&(modules + &footprint("Connector_USB:USB_C_Receptacle_G-Switch_GT-USB-7051x", "J1", "F.Cu", "300 50", &both)))).unwrap();
    let ways: Vec<_> = b.parts.iter().map(|p| (p.what, p.plug.map(|p| p.way.y))).collect();
    let c = PartKind::Controller;
    // The last one stands upright, so its cable comes from above.
    assert_eq!(ways, [(c, Some(1.0)), (c, Some(1.0)), (c, Some(1.0)), (c, None), (c, Some(-1.0)), (PartKind::Usb, None)]);
}

#[test]
fn switches_on_the_back_are_seen_from_there() {
    let pins: String = (0..12).map(|i| format!("(pad \"{}\" thru_hole circle (at -7.62 {}) (size 1.7 1.7) (drill 1))(pad \"{}\" thru_hole circle (at 7.62 {}) (size 1.7 1.7) (drill 1))", i + 1, 2.54 * i as f64 - 13.97, 24 - i, 2.54 * i as f64 - 13.97)).collect();
    let flipped = HOTSWAP.map(|(x, y, d)| (x, -y, d));
    let read = |layer: &str, holes: &[(f64, f64, f64)]| {
        let keys: String = [20, 39, 58].iter().map(|x| switch("K:Hotswap_MX_1.00u", "S", layer, &format!("{x} 20"), holes)).collect();
        from_kicad(&pcb(&(rect(v(0.0, 0.0), v(100.0, 40.0)) + &keys + &footprint("M:Pro_Micro", "U1", "F.Cu", "85 18", &pins)))).unwrap()
    };
    let b = read("B.Cu", &flipped);
    assert!(b.switches.iter().any(|s| close(s.at, v(-20.0, -20.0))) && whole(&b) > 0.0, "{:?}", b.switches);
    // The same holes in the mirror are those of a switch from the front.
    assert!(b.switches.iter().all(|s| s.raw_turn == 180.0));
    assert!(b.parts[0].back && close(b.parts[0].at, v(-85.0, -18.0)));
    // With only the sockets on the back, nothing is turned.
    let b = read("B.Cu", &HOTSWAP);
    assert!(b.switches.iter().any(|s| close(s.at, v(20.0, -20.0))) && !b.parts[0].back);
}

#[test]
fn openings_for_more_modules_and_audio() {
    let pins: String = (0..24).map(|i| {
        let (x, y) = if i < 12 { (-7.62, -13.97 + 2.54 * i as f64) } else { (7.62, 13.97 - 2.54 * (i - 12) as f64) };
        format!("(pad \"{}\" thru_hole circle (at {x} {y}) (size 1.7 1.7) (drill 1))", i + 1)
    }).collect();
    let jack = "(pad \"1\" thru_hole circle (at -3 -2) (size 2 2) (drill 1))(pad \"2\" thru_hole circle (at 0 2) (size 2 2) (drill 1))(fp_rect (start -7 -3) (end 7 3) (layer \"F.CrtYd\"))";
    for name in ["WeAct:BlackPill_F411", "M:Waveshare_ESP32-S3-Zero", "M:nRFMicro", "M:Liatris", "M:Frood", "M:Puchi-C", "M:Bit-C_PRO", "M:ESP32-C3-DevKitM-1"] {
        let b = from_kicad(&pcb(&(rect(v(0.0, 0.0), v(100.0, 60.0)) + &footprint(name, "U1", "F.Cu", "80 20", &pins) + &footprint("Connector_Audio:Jack_3.5mm_PJ320A_Horizontal", "J1", "F.Cu", "7 40", jack)))).unwrap();
        let c = ekcad_core::case::Case::new("A".into(), b);
        let found: Vec<_> = c.openings.iter().map(|o| (o.name.as_str(), o.way)).collect();
        assert_eq!(found, [("USB", v(0.0, if name.contains("DevKit") { -1.0 } else { 1.0 })), ("Audio", v(-1.0, 0.0))], "{name}");
        assert!(close(c.openings[1].at, v(-50.0, -10.0)), "{:?}", c.openings[1]);
    }
}

#[test]
fn edges_drawn_more_than_once() {
    let key = switch("K:MX_1.00u", "S1", "F.Cu", "50 30", &MX);
    let halves = |all: &[(f64, f64, f64, f64)]| all.iter().flat_map(|(a, b, c, d)| [(*a, *b, (a + c) / 2.0, (b + d) / 2.0), ((a + c) / 2.0, (b + d) / 2.0, *c, *d)]).collect::<Vec<_>>();
    let part = [(20.0, 0.0, 70.0, 0.0), (50.0, 0.0, 90.0, 0.0)];
    let frame = rect(v(0.0, 0.0), v(100.0, 60.0));
    let ways = [
        lines(&FOUR) + &lines(&halves(&FOUR[..1])),
        lines(&halves(&FOUR[..1])) + &lines(&FOUR),
        lines(&FOUR) + &lines(&halves(&FOUR[1..2])),
        lines(&FOUR) + &lines(&halves(&FOUR)),
        lines(&FOUR) + &lines(&part),
        frame.clone() + &lines(&part),
        frame.clone() + &lines(&halves(&halves(&FOUR[..1]))),
        frame.clone() + &lines(&FOUR),
        frame.clone() + &rect(v(100.0, 60.0), v(0.0, 0.0)),
        rect(v(100.0, 0.0), v(0.0, 60.0)) + &lines(&FOUR),
    ];
    for (i, w) in ways.iter().enumerate() {
        let b = from_kicad(&pcb(&(w.clone() + &key))).unwrap();
        assert!(b.outline.len() == 1 && (whole(&b) - 6000.0).abs() < 1e-6, "{i} {:?}", b.outline);
    }
    // Cutouts, from other corners and as lines.
    let hole = |a, b| rect(v(20.0, 20.0), v(40.0, 40.0)) + &rect(a, b);
    let round = edge("gr_circle (center 30 30) (end 40 30)") + &edge("gr_circle (center 30 30) (end 30 40.001)");
    let ring = lines(&[(20.0, 20.0, 40.0, 20.0), (40.0, 20.0, 40.0, 40.0), (40.0, 40.0, 20.0, 40.0), (20.0, 40.0, 20.0, 20.0)]);
    for (inner, area) in [(hole(v(40.0, 40.0), v(20.0, 20.0)), 400.0), (hole(v(40.0, 20.0), v(20.0, 40.0)), 400.0), (rect(v(20.0, 20.0), v(40.0, 40.0)) + &ring, 400.0), (round, 100.0 * PI)] {
        let b = from_kicad(&pcb(&(frame.clone() + &inner))).unwrap();
        assert!(b.outline.len() == 2 && (whole(&b) - 6000.0 + area).abs() < 0.2, "{}", whole(&b));
    }
    // An open cutout is still said, and so is a curve over other curves.
    let open = |r: Result<Board, String>| r.unwrap_err();
    assert!(open(from_kicad(&pcb(&(frame.clone() + &lines(&[(20.0, 20.0, 40.0, 20.0), (40.0, 20.0, 40.0, 40.0), (40.0, 40.0, 20.0, 40.0), (20.0, 40.0, 20.0, 22.0)]))))).contains("open"));
    let arcs = edge("gr_arc (start 0 0) (mid 10 -10) (end 20 0)") + &edge("gr_arc (start 0 0) (mid 2.9289322 -7.0710678) (end 10 -10)") + &edge("gr_arc (start 10 -10) (mid 17.0710678 -7.0710678) (end 20 0)");
    let r = from_kicad(&pcb(&(arcs + &lines(&[(0.0, 0.0, 20.0, 0.0)]) + &key)));
    assert!(r.is_err() || (whole(&r.unwrap()) - 50.0 * PI).abs() < 0.2);
}

#[test]
fn two_boards_with_both_sides_of_the_line() {
    let ring = |x: f64, by: f64| path(&BOX.map(|(a, b)| (x + if a > 0.0 { a - by } else { by }, if b > 0.0 { b - by } else { by })));
    let b = files(&[("x.gko", &gerber(&(ring(0.0, 0.0) + &ring(0.0, 0.1) + &ring(120.0, 0.0) + &ring(120.0, 0.1))))]).unwrap();
    assert!(b.outline.len() == 2 && (whole(&b) - 12000.0).abs() < 1e-6, "{}", whole(&b));
}

#[test]
fn a_panel_with_many_small_holes() {
    let dots: String = (0..2100).map(|i| edge(&format!("gr_circle (center {} {}) (end {} {})", 5 + i % 90, 5 + i / 90, 5.25 + (i % 90) as f64, 5 + i / 90))).collect();
    let b = from_kicad(&pcb(&(rect(v(0.0, 0.0), v(100.0, 60.0)) + &dots))).unwrap();
    assert_eq!((b.outline.len(), b.holes.len()), (1, 2100));
}

#[test]
fn repeated_and_reused_drawings() {
    let plate = path(&[(0.0, 0.0), (50.0, 0.0), (50.0, 30.0), (0.0, 30.0), (0.0, 0.0)]);
    let b = files(&[("a.gko", &gerber(&format!("%SRX2Y2I60.0J40.0*%\n{plate}%SR*%\n")))]).unwrap();
    assert!(b.outline.len() == 4 && has(&b, v(110.0, 70.0)) && (whole(&b) - 6000.0).abs() < 1e-6);
    // The second one is turned to the left around its corner.
    let b = files(&[("a.gko", &gerber(&format!("%ABD12*%\n{plate}%AB*%\nD12*\nX0Y0D03*\n%LR90*%\nX100000000Y0D03*\n")))]).unwrap();
    assert!(b.outline.len() == 2 && has(&b, v(50.0, 30.0)) && has(&b, v(70.0, 50.0)), "{:?}", b.outline);
    // Each block has ten of the one before it.
    let mut bomb = format!("%ABD100*%\n{plate}%AB*%\n");
    (1..12).for_each(|i| bomb += &format!("%ABD{}*%\nD{}*\n{}%AB*%\n", 100 + i, 99 + i, "X0Y0D03*\n".repeat(10)));
    assert!(files(&[("a.gko", &gerber(&(bomb + "D111*\nX0Y0D03*\n")))]).unwrap_err().contains("too many"));
    assert!(files(&[("a.gko", &gerber(&format!("%SRX60000Y60000I1J1*%\n{plate}%SR*%\n")))]).unwrap_err().contains("too many"));
}

#[test]
fn thickness_beside_gerber_files() {
    let job = "{\"Header\": {}, \"GeneralSpecs\": {\"LayerNumber\": 2, \"BoardThickness\": 1.2}}";
    let set = [("a-Edge_Cuts.gm1", gerber(&path(&BOX))), ("a.drl", drill(&[(v(9.0, 9.0), 0.0, &[(0.0, 0.0, 3.0)])])), ("a-job.gbrjob", job.to_string())];
    let list: Vec<_> = set.iter().map(|(n, t)| (*n, t.as_str())).collect();
    assert_eq!((files(&list).unwrap().thickness, files(&list[..2]).unwrap().thickness), (1.2, 1.6));
    let dir = tempfile::tempdir().unwrap();
    set.iter().for_each(|(n, t)| std::fs::write(dir.path().join(n), t).unwrap());
    assert_eq!((read(dir.path()).unwrap().thickness, read(&dir.path().join("a.drl")).unwrap().thickness), (1.2, 1.2));
}

#[test]
fn files_beside_the_chosen_one() {
    let (dir, outline, holes) = (tempfile::tempdir().unwrap(), gerber(&path(&BOX)), drill(&[(v(9.0, 9.0), 0.0, &[(0.0, 0.0, 3.0)])]));
    let slots = drill(&[(v(20.0, 9.0), 0.0, &[(0.0, 0.0, 3.5)])]);
    let put = |list: &[(&str, &str)]| {
        let own = tempfile::tempdir_in(dir.path()).unwrap().keep();
        list.iter().for_each(|(n, t)| std::fs::write(own.join(n), t).unwrap());
        own
    };
    let copper = "%FSLAX46Y46*%\n%MOMM*%\nM02*";
    let altium = put(&[("kb.GKO", &outline), ("kb.GTL", copper), ("kb.GBL", copper), ("kb-RoundHoles.TXT", &holes), ("kb-SlotHoles.TXT", &slots)]);
    for n in ["kb.GKO", "kb-RoundHoles.TXT", "kb.GTL"] {
        assert_eq!(read(&altium.join(n)).unwrap().holes.len(), 2, "{n}");
    }
    // Drill files with any name, but not those of the board beside it.
    let any = put(&[("kb.GKO", &outline), ("kb.GTL", copper), ("holes.TXT", &holes), ("z.GKO", &outline), ("z.TXT", &slots)]);
    let b = read(&any.join("kb.GKO")).unwrap();
    assert!(b.holes.len() == 1 && b.holes[0].size == 3.0);
    // Large files of other programs are not read.
    let other = put(&[("kb.GKO", &outline), ("other.drl", &holes)]);
    for i in 0..3 {
        std::fs::File::create(other.join(format!("log{i}.txt"))).unwrap().set_len(90_000_000).unwrap();
    }
    assert_eq!(read(&other.join("kb.GKO")).unwrap().holes.len(), 1);
}

#[test]
fn zips_with_other_files_and_two_boards() {
    let (dir, outline, holes) = (tempfile::tempdir().unwrap(), gerber(&path(&BOX)), drill(&[(v(9.0, 9.0), 0.0, &[(0.0, 0.0, 3.0)])]));
    let zip = |set: &[(&str, &str)]| {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
        for (n, t) in set {
            zip.start_file(*n, zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored)).unwrap();
            zip.write_all(t.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    };
    let to = dir.path().join("a.zip");
    let mut bytes = zip(&[("a.pdf", "x"), ("a.gko", &outline), ("a.drl", &holes)]);
    // The first file says that it is packed with LZMA, in both places.
    for (sign, at) in [([0x50, 0x4b, 3, 4], 8), ([0x50, 0x4b, 1, 2], 10)] {
        let i = bytes.windows(4).position(|w| w == sign).unwrap();
        bytes[i + at] = 14;
    }
    std::fs::write(&to, bytes).unwrap();
    assert_eq!(read(&to).unwrap().holes.len(), 1);
    std::fs::write(&to, zip(&[("left/kb-Edge_Cuts.gm1", &outline), ("left/kb.drl", &holes), ("right/kb-Edge_Cuts.gm1", &outline), ("right/kb.drl", &holes)])).unwrap();
    assert!(read(&to).unwrap_err().contains("several boards: left/kb, right/kb"));
    // One board may have its drill files in a folder of their own.
    std::fs::write(&to, zip(&[("gerber/kb-Edge_Cuts.gm1", &outline), ("drill/kb.drl", &holes)])).unwrap();
    assert_eq!(read(&to).unwrap().holes.len(), 1);
}

#[test]
fn outlines_and_drills_with_any_name() {
    let (outline, holes) = (gerber(&path(&BOX)), drill(&[(v(9.0, 9.0), 0.0, &[(0.0, 0.0, 3.0)]), (v(90.0, 50.0), 0.0, &[(0.0, 0.0, 3.0)])]));
    let plain = outline.replace("G04 #@! TF.FileFunction,Profile,NP*\n", "");
    let other = outline.replace("Profile,NP", "Other,Mechanical_1");
    // A frame around the drawing, and something small on the board.
    let frame = plain.replace(&path(&BOX), &path(&[(-50.0, -50.0), (200.0, -50.0), (200.0, 200.0), (-50.0, 200.0), (-50.0, -50.0)]));
    let part = plain.replace(&path(&BOX), &path(&[(5.0, 5.0), (20.0, 5.0), (20.0, 20.0), (5.0, 5.0)]));
    for (n, t) in [("pcb.GM1", &other), ("Mechanical 1.gbr", &other), ("board.gbr", &plain), ("Contour.gbr", &plain), ("mill.gbr", &plain), ("x.gbx", &plain)] {
        let b = files(&[("frame.gbr", &frame), ("mark.gbr", &part), (n, t), ("pcb.TXT", &holes)]).unwrap();
        assert!((whole(&b) - 6000.0).abs() < 1e-6 && b.holes.len() == 2, "{n}");
    }
    // Copper is no outline.
    assert!(files(&[("pcb.GTL", &plain), ("pcb.TXT", &holes)]).unwrap().outline.is_empty());
    for n in ["a-non_plated.drl", "a-unplated.drl", "a-Not Plated.drl", "a-NPTH.drl"] {
        let b = files(&[("a.gko", &outline), (n, &drill(&[(v(9.0, 9.0), 0.0, &[(0.0, 0.0, 2.1), (9.0, 0.0, 1.7)])]))]).unwrap();
        assert_eq!(b.holes.iter().map(|h| h.kind).collect::<Vec<_>>(), [HoleKind::Mount, HoleKind::Other], "{n}");
    }
    let dir = tempfile::tempdir().unwrap();
    for n in ["a.tap", "a.ncd", "a.rou", "a.xln"] {
        let own = dir.path().join(&n[2..]);
        std::fs::create_dir(&own).unwrap();
        std::fs::write(own.join("a.gko"), &outline).unwrap();
        std::fs::write(own.join(n), &holes).unwrap();
        assert_eq!(read(&own).unwrap().holes.len(), 2, "{n}");
    }
}

#[test]
fn unusual_drill_files() {
    let head = "M48\n; #@! TF.FileFunction,NonPlated,1,2,NPTH\nMETRIC\nT1C1.000\n%\nG90\nG05\n";
    let at = |t: &str| with_box(t).holes.iter().map(|h| (h.at.x.round(), h.at.y.round())).collect::<Vec<_>>();
    // A place on the line of its tool.
    assert_eq!(at(&format!("{head}T1X10.0Y10.0\nX20.0Y10.0\nM30\n")), [(10.0, 10.0), (20.0, 10.0)]);
    // No end of the header, and line ends of old Macs.
    assert_eq!(at("M48\nMETRIC\nT1C3.2\nG90\nG05\nT1\nX10.0Y10.0\nM30\n"), [(10.0, 10.0)]);
    assert_eq!(at(&format!("{head}T1\nX10.0Y10.0\nX20.0Y10.0\nM30\n").replace('\n', "\r")), [(10.0, 10.0), (20.0, 10.0)]);
    // The router goes down and up on one line with a place, and G05 lifts it.
    assert_eq!(at(&format!("{head}T1\nG00X10.0Y10.0M15\nG01X20.0Y10.0M16\nM30\n")), [(15.0, 10.0)]);
    assert_eq!(at(&format!("{head}T1\nG00X10.0Y10.0\nM15\nG01X20.0Y10.0\nG05\nX50.0Y50.0\nX60.0Y50.0\nM30\n")), [(15.0, 10.0), (50.0, 50.0), (60.0, 50.0)]);
    let e = files(&[("a.gko", &gerber(&path(&BOX))), ("a.drl", &format!("{head}T1\nX10.0Y10.0\nM02X20.0Y0.0\nM30\n"))]).unwrap_err();
    assert!(e.contains("repeats"), "{e}");
    // A percent sign in a comment.
    let b = files(&[("a.gko", &format!("G04 scale 100% ok*\n{}", gerber(&path(&BOX))))]).unwrap();
    assert_eq!(whole(&b).round(), 6000.0);
}

#[test]
fn a_router_around_the_board() {
    let routed = |path: &str| with_box(&format!("M48\n; #@! TF.FileFunction,NonPlated,1,2,NPTH\nMETRIC\nT1C3.200\n%\nG05\nT1\nX50.0Y30.0\nG00X{path}M16\nG05\nM30\n"));
    for p in [
        "-1.6Y-1.6\nM15\nG01X101.6Y-1.6\nX101.6Y61.6\nX-1.6Y61.6\nX-1.6Y-1.6\n",
        "0.0Y0.0\nM15\nG01X100.0Y0.0\nX100.0Y60.0\nX0.0Y60.0\nX0.0Y0.0\n",
        // With a bridge that holds the board.
        "10.0Y-1.6\nM15\nG01X101.6Y-1.6\nX101.6Y61.6\nX-1.6Y61.6\nX-1.6Y-1.6\nX5.0Y-1.6\n",
    ] {
        let b = routed(p);
        assert!(b.outline.len() == 1 && (whole(&b) - 6000.0).abs() < 1e-6 && b.holes.len() == 1, "{} {:?}", whole(&b), b.holes);
    }
}

#[test]
fn numbers_that_cannot_be_on_a_board() {
    for bad in ["nan", "1e400", "-inf", "1e7"] {
        let e = from_kicad(&pcb(&switch("K:MX_1.00u", "S1", "F.Cu", &format!("50 {bad} 90"), &MX))).unwrap_err();
        assert!(e.contains("damaged") && e.contains(bad), "{e}");
        assert!(from_kicad(&pcb(&edge(&format!("gr_line (start {bad} 0 7) (end 1 1)")))).unwrap_err().contains(bad));
    }
}

#[test]
fn crafted_files_stay_small() {
    let circles = "(fp_circle (center 0 0) (end 9000 0) (layer \"Edge.Cuts\"))".repeat(20_000);
    assert!(from_kicad(&pcb(&footprint("A:B", "X1", "F.Cu", "0 0", &circles))).unwrap_err().contains("too large"));
    assert!(from_kicad(&pcb(&format!("(footprint \"A\" {})", "()".repeat(5_000_000)))).unwrap_err().contains("too large"));
    // Copper is not kept at all, however large it is.
    let copper = format!("(zone (filled_polygon (pts {})))", "(xy 1 2)".repeat(1_500_000));
    assert_eq!(from_kicad(&pcb(&(copper + &rect(v(0.0, 0.0), v(9.0, 9.0))))).unwrap().outline.len(), 1);
}
