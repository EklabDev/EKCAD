//! Sculpting a head touches only its outer skin.

use ekcad_core::design::{Design, Op, Out};
use ekcad_core::eval::Evaluator;
use ekcad_core::object::Value;
use std::sync::Arc;
use ekcad_core::brush::{Brush, Tool, dab};
use ekcad_core::geom::Part;
use ekcad_core::guard::renew;
use ekcad_core::heads::Head;
use ekcad_core::mesh::SculptMesh;
use glam::Vec3;

fn parts(style: &str, more: &[(&str, Value)]) -> Vec<(u8, Arc<Part>)> {
    let mut head = Head::default();
    head.style.set("style", Value::Text(style.into())).unwrap();
    more.iter().for_each(|(k, v)| head.style.set(k, v.clone()).unwrap());
    let mut d = Design::default();
    d.add(Op::Head { head }, vec![Out::default()]);
    d.fit_copies();
    let e = Evaluator::default().run(&d);
    e.bodies.into_iter().map(|b| (b.id.1, b.part)).collect()
}

/// Presses and pulls all over, from the outside.
fn work(m: &mut SculptMesh) -> usize {
    let b = m.bounds();
    let (mid, far) = (b.center(), b.size().length());
    let mut hits = 0;
    for i in 0..400 {
        let (z, a) = (1.0 - (i as f32 + 0.5) / 200.0, i as f32 * 2.399_963);
        let r = (1.0 - z * z).sqrt();
        let d = Vec3::new(a.cos() * r, a.sin() * r, z);
        let Some(h) = m.raycast(mid + d * far, -d) else { continue };
        hits += 1;
        let tool = [Tool::Draw, Tool::Smooth, Tool::Crease, Tool::Flatten, Tool::Inflate][i % 5];
        let brush = Brush { tool, radius: 14.0, strength: 1.0, invert: i % 3 > 0, ..Default::default() };
        (0..6).for_each(|_| dab(m, &brush, h.point, h.normal));
    }
    hits
}

fn check(style: &str) {
    for (slot, part) in parts(style, &[]) {
        let Some(keep) = &part.keep else { continue };
        let base = part.trimesh().unwrap();
        let start = std::time::Instant::now();
        let mut m = renew(&base, keep, 60_000, None).0.guarded(keep);
        let took = start.elapsed();
        let guard = m.guard.clone().unwrap();
        let free = guard.free.iter().filter(|f| **f > 0.0).count();
        println!("{style} {slot}: {} points, {free} free, {took:?}", m.positions.len());
        assert!(free > 1000, "{style} {slot} has {free} free points");
        assert!(work(&mut m) > 200);
        let moved = (0..m.positions.len()).filter(|v| m.positions[*v].distance(m.rest[*v]) > 0.2).count();
        assert!(moved > free / 10, "{style} {slot}: only {moved} of {free} moved");
        for v in 0..m.positions.len() {
            assert!(guard.free[v] > 0.0 || m.positions[v] == m.rest[v], "{style} {slot}: a fixed point moved");
        }
        let Some(middle) = keep.middle else { continue };
        // The wall, measured from the inside straight through to the outside.
        let still = SculptMesh::new(base.clone());
        let (mut thin, mut seen) = (f32::MAX, 0);
        for i in 0..4000 {
            let (z, a) = (1.0 - (i as f32 + 0.5) / 2000.0, i as f32 * 2.399_963);
            let r = (1.0 - z * z).sqrt();
            let d = Vec3::new(a.cos() * r, a.sin() * r, z);
            let (Some(was), Some(inn)) = (still.raycast(middle, d), m.raycast(middle, d)) else { continue };
            assert!((was.distance - inn.distance).abs() < 0.05, "{style} {slot}: the inside moved by {}", was.distance - inn.distance);
            let from = |s: &SculptMesh| s.raycast(middle + d * (inn.distance + 0.05), d).map(|h| h.distance);
            if let (Some(before), Some(now)) = (from(&still), from(&m)) {
                if before > keep.least + 0.3 && before < 12.0 {
                    thin = thin.min(now - keep.least);
                    seen += 1;
                }
            }
        }
        println!("  {seen} places, thinnest {thin:+.2} from the least");
        assert!(seen > 300 && thin > -0.35, "{style} {slot}: {seen} places, {thin}");
    }
}

#[test]
fn an_anime_head_keeps_its_inside() {
    check("anime");
}
#[test]
fn a_furry_head_keeps_its_inside() {
    check("furry");
}
#[test]
fn a_doll_head_keeps_its_inside() {
    check("doll");
}

#[test]
fn sculpting_stays_when_a_setting_changes() {
    let front = |more: &[(&str, Value)]| parts("anime", more).into_iter().find(|p| p.0 == 0).unwrap().1;
    let (one, two) = (front(&[]), front(&[("mouthWide", Value::Text("130".into()))]));
    let keep = one.keep.as_ref().unwrap();
    let mut m = renew(&one.trimesh().unwrap(), keep, 60_000, None).0.guarded(keep);
    // A bump on the forehead.
    let h = m.raycast(Vec3::new(0.0, -300.0, m.bounds().max.z * 0.45), Vec3::Y).unwrap();
    let brush = Brush { tool: Tool::Draw, radius: 15.0, strength: 1.0, ..Default::default() };
    (0..6).for_each(|_| dab(&mut m, &brush, h.point, h.normal));
    let out = |m: &SculptMesh| m.raycast(Vec3::new(h.point.x, -300.0, h.point.z), Vec3::Y).unwrap().point.y;
    let raised = h.point.y - out(&m);
    assert!(raised > 2.0, "{raised}");
    let keep = two.keep.as_ref().unwrap();
    let (new, report) = renew(&two.trimesh().unwrap(), keep, 60_000, Some(&m));
    let still = h.point.y - out(&new);
    assert!((still - raised).abs() < 0.5, "{raised} became {still}");
    assert!(report.kept > 100);
    // All that is fixed is where the new shape has it. The points are counted in another order
    // now, so one right at the border may differ in its last digit.
    let new = new.guarded(keep);
    let g = new.guard.clone().unwrap();
    assert!((0..new.rest.len()).all(|v| g.free[v] > 0.0 || new.positions[v].distance(new.rest[v]) < 1e-4));
}
