//! Models of places, from a town that is made up here.

use ekcad_core::geom::{Combine, Geom, Part, Placed, Placement, combine};
use ekcad_core::land::{Area, Heights, Kind, Land, Relation, Raw, Tags, Way, osm_file, overpass, question, things};
use ekcad_core::maps::{Built, LAYERS, Map, build};
use ekcad_core::object::Value;
use glam::DVec2;
use std::sync::Arc;

fn area() -> Area {
    Area::around(48.0, 11.0, DVec2::new(1000.0, 800.0))
}
fn tags(l: &[(&str, &str)]) -> Tags {
    l.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}
fn way(id: i64, t: &[(&str, &str)], line: &[[f64; 2]]) -> Way {
    Way { id, tags: tags(t), line: line.iter().map(|p| area().degrees(DVec2::from_array(*p))).collect() }
}
fn ring(id: i64, t: &[(&str, &str)], [x, y]: [f64; 2], [w, d]: [f64; 2]) -> Way {
    way(id, t, &[[x, y], [x + w, y], [x + w, y + d], [x, y + d], [x, y]])
}

/// Houses along two streets, a lake with an island, a wood, a railway and a hill.
fn town() -> Land {
    let mut ways = vec![
        way(1, &[("highway", "primary")], &[[-600.0, 0.0], [0.0, 10.0], [600.0, -30.0]]),
        way(2, &[("highway", "residential")], &[[0.0, -500.0], [0.0, 10.0], [50.0, 500.0]]),
        way(3, &[("highway", "footway")], &[[-300.0, -300.0], [-50.0, -200.0]]),
        way(4, &[("railway", "rail")], &[[-500.0, -390.0], [500.0, -60.0]]),
        way(5, &[("highway", "primary"), ("tunnel", "yes")], &[[-600.0, 300.0], [600.0, 300.0]]),
        way(6, &[("waterway", "river")], &[[300.0, -500.0], [320.0, 500.0]]),
        ring(7, &[("landuse", "forest")], [-480.0, 120.0], [300.0, 400.0]),
        // Two towers on one outline that they make up.
        ring(20, &[("building", "yes"), ("height", "10")], [100.0, 60.0], [60.0, 30.0]),
        ring(21, &[("building:part", "yes"), ("height", "60")], [100.0, 60.0], [30.0, 30.0]),
        ring(22, &[("building:part", "yes"), ("height", "30"), ("roof:shape", "pyramidal"), ("roof:height", "9")], [130.0, 60.0], [30.0, 30.0]),
        // Too narrow to print.
        ring(23, &[("building", "shed")], [200.0, 200.0], [1.0, 6.0]),
    ];
    for i in 0..12 {
        let roof = ["flat", "gabled", "hipped", "dome"][i % 4];
        ways.push(ring(100 + i as i64, &[("building", "house"), ("roof:shape", roof), ("building:levels", "3")], [-420.0 + 32.0 * i as f64, 20.0], [20.0, 14.0]));
    }
    let edge = |x: f64, y: f64| area().degrees(DVec2::new(x, y));
    // The shore of the lake comes in two halves, the second one the wrong way round.
    let lake = Relation {
        id: 1,
        tags: tags(&[("type", "multipolygon"), ("natural", "water")]),
        ways: vec![
            (50, "outer".into(), vec![edge(-250.0, -200.0), edge(-250.0, -100.0), edge(-120.0, -100.0)]),
            (51, "outer".into(), vec![edge(-250.0, -200.0), edge(-120.0, -200.0), edge(-120.0, -100.0)]),
            (52, "inner".into(), vec![edge(-200.0, -160.0), edge(-170.0, -160.0), edge(-170.0, -140.0), edge(-200.0, -140.0), edge(-200.0, -160.0)]),
        ],
    };
    let list = things(Raw { ways, relations: vec![lake], missing: 0 }, &area());
    let (across, up) = (101, 81);
    let hill = |i: usize, j: usize| {
        let p = DVec2::new(i as f64 * 10.0 - 500.0, j as f64 * 10.0 - 400.0);
        (520.0 + 60.0 * (-(p - DVec2::new(-300.0, 250.0)).length_squared() / 20_000.0).exp() + p.x * 0.01) as f32
    };
    let metres = (0..up).flat_map(|j| (0..across).map(move |i| (i, j))).map(|(i, j)| hill(i, j)).collect();
    Land { area: area(), taken: "2026-12-26".into(), heights: Some(Heights { across, up, metres }), heights_by: "Heights: a made up hill".into(), missing: 0, things: list }
}

fn made(land: &Land, set: &[(&str, Value)]) -> Built {
    let mut map = Map::default();
    for (k, v) in set {
        map.style.set(k, v.clone()).unwrap();
    }
    let values: Vec<f64> = map.style.formulas().iter().map(|f| f.parse().unwrap()).collect();
    build(&map, &values, Some(&land.bytes())).unwrap()
}

fn size(p: &Part) -> f64 {
    let Geom::Mesh(m) = &p.geom else { panic!("a map is a mesh") };
    // Every edge is walked once each way, or the body has a hole.
    let mut sides = std::collections::HashMap::new();
    let key = |i: u32| m.positions[i as usize].to_array().map(f32::to_bits);
    for t in &m.tris {
        for k in 0..3 {
            *sides.entry((key(t[k]), key(t[(k + 1) % 3]))).or_insert(0i32) += 1;
        }
    }
    let open = sides.iter().filter(|((a, b), n)| a != b && sides.get(&(*b, *a)) != Some(n)).count();
    assert_eq!(open, 0, "{open} open edges");
    m.tris.iter().map(|t| t.map(|i| m.positions[i as usize].as_dvec3())).map(|[a, b, c]| a.dot(b.cross(c)) / 6.0).sum()
}

fn check(b: Built) -> Vec<Option<Arc<Part>>> {
    let parts: Vec<Option<Arc<Part>>> = b.parts.into_iter().map(|p| p.map(Arc::new)).collect();
    let sizes: Vec<f64> = parts.iter().flatten().map(|p| size(p)).collect();
    assert!(sizes.iter().all(|s| *s > 0.0));
    let all: Vec<_> = parts.iter().flatten().map(|p| (Placed { part: p.clone(), place: Placement::default() }, false)).collect();
    if all.len() > 1 {
        let whole = size(&combine(Combine::Group, &all).unwrap());
        let sum: f64 = sizes.iter().sum();
        assert!((whole - sum).abs() < sum * 1e-4, "they overlap: {whole} of {sum}");
    }
    parts
}

#[test]
fn a_town_becomes_bodies_that_fit() {
    let land = town();
    let of = |k: Kind| land.things.iter().filter(|t| t.kind == k).count();
    assert_eq!((of(Kind::Building), of(Kind::Road), of(Kind::Path), of(Kind::Rail), of(Kind::Water), of(Kind::Green)), (15, 2, 1, 1, 2, 1));
    let b = made(&land, &[]);
    assert!(b.notes.iter().any(|n| n.starts_with("1 buildings are too narrow")), "{:?}", b.notes);
    println!("{:?}", b.facts);
    assert!(b.facts.credits.len() == 2 && b.facts.credits[0].contains("OpenStreetMap"));
    let parts = check(b);
    let there: Vec<&str> = LAYERS.iter().zip(&parts).filter(|p| p.1.is_some()).map(|p| *p.0).collect();
    assert_eq!(there, ["Ground", "Green", "Water", "Railways", "Roads", "Buildings"]);
    let ground = parts[0].as_ref().unwrap().bounds;
    assert!(ground.min.z.abs() < 5e-3 && (ground.size().x - 150.0).abs() < 0.01 && (ground.size().y - 120.0).abs() < 0.01, "{ground:?}");
    // The tower is 60 m high at 0.15 mm for a metre, and stands on the ground.
    let tower = parts[6].as_ref().unwrap().bounds.max.z;
    assert!((9.0 + 3.0..9.0 + 8.0).contains(&tower), "{tower}");
    if let Some(dir) = std::env::var_os("EKCAD_SHOTS") {
        for (n, p) in LAYERS.iter().zip(&parts).filter_map(|(n, p)| Some((n, p.as_ref()?))) {
            let Geom::Mesh(m) = &p.geom else { continue };
            println!("{n}: {} triangles, {:?}", m.tris.len(), p.bounds);
        }
        _ = dir;
    }
}

#[test]
fn shapes_and_layers_can_be_chosen() {
    let land = town();
    for (shape, wide) in [("round", 80.0), ("hexagon", 80.0)] {
        let parts = check(made(&land, &[("shape", shape.into()), ("size", "80".into()), ("paths", Value::On(true))]));
        let b = parts[0].as_ref().unwrap().bounds;
        assert!((b.size().x - wide).abs() < 0.05 && parts[3].is_some());
        assert!(parts.iter().flatten().all(|p| p.bounds.max.x <= b.max.x + 1e-3 && p.bounds.min.y >= b.min.y - 1e-3));
    }
    let off = |k: &'static str| (k, Value::On(false));
    let parts = check(made(&land, &[off("hills"), off("buildings"), off("roads"), off("rails"), off("water"), off("green"), off("credit")]));
    assert!(parts[1..].iter().all(|p| p.is_none()));
    // A flat plate of just the least thickness.
    assert!((size(parts[0].as_ref().unwrap()) - 150.0 * 120.0 * 3.0).abs() < 1.0);
    // Round ones too, with nothing but the ground, and on a steep slope.
    let slope = |i: usize| (i / 101) as f32 * 9.0;
    let steep = Land { heights: Some(Heights { across: 101, up: 81, metres: (0..101 * 81).map(slope).collect() }), ..land.clone() };
    for shape in ["round", "hexagon"] {
        for l in [Land { heights: None, ..land.clone() }, steep.clone()] {
            let b = made(&l, &[("shape", shape.into())]);
            let size = b.facts.rows.iter().find(|r| r.0 == "Size").unwrap().1.clone();
            assert_eq!(size, if shape == "round" { "150 × 150 mm" } else { "150 × 130 mm" });
            assert!(check(b)[0].as_ref().unwrap().bounds.size().z > 2.999);
        }
        let b = made(&land, &[("shape", shape.into()), off("hills")]);
        check(b);
    }
    // Without heights it says so.
    let b = made(&Land { heights: None, ..land.clone() }, &[]);
    assert!(b.notes.iter().any(|n| n.contains("so it is flat")));
    check(b);
}

#[test]
fn maps_are_read_from_a_server_or_a_file() {
    let answer = br#"{"elements":[
        {"type":"way","id":1,"tags":{"building":"yes","height":"12"},"geometry":[{"lat":48,"lon":11},{"lat":48,"lon":11.001},{"lat":48.001,"lon":11.001},{"lat":48,"lon":11}]},
        {"type":"relation","id":2,"tags":{"type":"multipolygon","natural":"water"},"members":[{"type":"way","ref":5,"role":"outer","geometry":[{"lat":48,"lon":10.999},null,{"lat":48.001,"lon":10.999},{"lat":48.001,"lon":10.998},{"lat":48,"lon":10.999}]},{"type":"node","ref":6,"role":""}]},
        {"type":"way","id":1,"tags":{"building":"yes"},"geometry":[]}]}"#;
    let list = things(overpass(answer).unwrap(), &area());
    assert_eq!(list.iter().map(|t| (t.kind, t.tall)).collect::<Vec<_>>(), [(Kind::Water, 0.0), (Kind::Building, 12.0)]);
    assert!(overpass(br#"{"elements":[],"remark":"runtime error: Query timed out"}"#).is_err() && overpass(b"<html>").is_err());

    let file = r#"<osm version="0.6"><bounds minlat="47.99" minlon="10.99" maxlat="48.01" maxlon="11.01"/>
        <node id="1" lat="48" lon="11"/><node id="2" lat="48" lon="11.001"/><node id="3" lat="48.001" lon="11.001"/>
        <way id="9"><nd ref="1"/><nd ref="2"/><nd ref="3"/><nd ref="1"/><tag k="building" v="yes"/></way>
        <way id="10"><nd ref="1"/><nd ref="3"/><nd ref="77"/><tag k="highway" v="service"/></way>
        <relation id="4"><member type="way" ref="9" role="outer"/><tag k="type" v="multipolygon"/><tag k="leisure" v="park"/></relation></osm>"#;
    let (raw, area) = osm_file(file).unwrap();
    assert_eq!(area.south, 47.99);
    let kinds: Vec<Kind> = things(raw, &area).iter().map(|t| t.kind).collect();
    assert!(kinds.contains(&Kind::Green) && kinds.contains(&Kind::Building) && kinds.contains(&Kind::Road));
    assert!(osm_file("<gpx/>").is_err() && osm_file("<osm/>").is_err() && osm_file("no").is_err());

    // What is kept is not trusted when it is read again.
    let land = town();
    assert_eq!(Land::read(&land.bytes()).unwrap(), land);
    let bad = Land { heights: Some(Heights { across: 9, up: 9, metres: vec![0.0; 3] }), ..land };
    assert!(Land::read(&bad.bytes()).is_err() && Land::read(b"{}").is_err());

    let q = question(&area);
    assert!(q.contains("[\"building\"](47.990000,10.990000,48.010000,11.010000)") && q.matches('(').count() == q.matches(')').count());
    assert!(!question(&Area::around(48.0, 11.0, DVec2::splat(9000.0))).contains("building"));
}

#[test]
fn a_file_says_what_is_not_in_it() {
    let way = |id: i64, a: i64, b: i64| format!("<way id=\"{id}\"><nd ref=\"{a}\"/><nd ref=\"{b}\"/></way>");
    let members = "<member type=\"way\" ref=\"9\" role=\"outer\"/>".repeat(1000);
    let file = format!(r#"<osm><bounds minlat="47.99" minlon="10.99" maxlat="48.01" maxlon="11.01"/>
        <node id="1" lat="48" lon="11"/><node id="2" lat="48" lon="11.001"/>{}
        <relation id="4">{members}<member type="way" ref="77" role="outer"/><tag k="type" v="multipolygon"/><tag k="natural" v="water"/></relation>
        <relation id="5">{members}<tag k="type" v="route"/></relation></osm>"#, way(9, 1, 2));
    let (raw, _) = osm_file(&file).unwrap();
    assert_eq!((raw.missing, raw.relations.len(), raw.relations[0].ways.len()), (1, 1, 2));
    let b = made(&Land { missing: 1, ..town() }, &[]);
    assert!(b.notes.iter().any(|n| n.contains("reach past this file")));
}

#[test]
fn a_shore_that_ends_just_outside_still_has_a_sea() {
    // It leaves the area and ends 5 m behind its edge.
    let shore = way(1, &[("natural", "coastline")], &[[-505.0, 0.0], [505.0, 0.0]]);
    let list = things(Raw { ways: vec![shore], ..Default::default() }, &area());
    assert!(list.iter().any(|t| t.is_sea()));
}
