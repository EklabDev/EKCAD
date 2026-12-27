//! The map mode, with a server of its own on this computer.

#[path = "common/app.rs"]
mod app;
use app::*;
use ekcad_core::land::Area;
use ekcad_core::object::Value;
use ekcad_view::engine::*;
use ekcad_view::fetch::Servers;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

/// What the server was asked, and how it is feeling.
#[derive(Default)]
struct Book {
    asked: Mutex<Vec<String>>,
    tiles: AtomicUsize,
    mood: Mutex<&'static str>,
}

fn area() -> Area {
    Area::around(47.0, 8.0, glam::DVec2::new(900.0, 700.0)).rounded()
}

fn streets() -> String {
    let at = |x: f64, y: f64| { let [lat, lon] = area().degrees(glam::DVec2::new(x, y)); format!("{{\"lat\":{lat},\"lon\":{lon}}}") };
    let way = |id: usize, tags: &str, l: &[(f64, f64)]| format!("{{\"type\":\"way\",\"id\":{id},\"tags\":{{{tags}}},\"geometry\":[{}]}}", l.iter().map(|p| at(p.0, p.1)).collect::<Vec<_>>().join(","));
    let mut all = vec![way(1, "\"highway\":\"primary\"", &[(-600.0, 0.0), (600.0, 40.0)]), way(2, "\"natural\":\"water\"", &[(100.0, 100.0), (300.0, 100.0), (300.0, 250.0), (100.0, 100.0)])];
    for i in 0..8 {
        let x = -350.0 + 80.0 * i as f64;
        all.push(way(10 + i, "\"building\":\"yes\",\"height\":\"25\"", &[(x, -200.0), (x + 50.0, -200.0), (x + 50.0, -150.0), (x, -150.0), (x, -200.0)]));
    }
    format!("{{\"elements\":[{}]}}", all.join(","))
}

fn serve(book: Arc<Book>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            let book = book.clone();
            std::thread::spawn(move || {
                let mut s = s;
                let (mut got, mut buffer) = (vec![], [0; 4096]);
                let end = loop {
                    let n = s.read(&mut buffer).unwrap_or(0);
                    got.extend_from_slice(&buffer[..n]);
                    if let Some(i) = got.windows(4).position(|w| w == b"\r\n\r\n") { break i + 4 }
                    if n == 0 { return }
                };
                let head = String::from_utf8_lossy(&got[..end]).to_string();
                let length = head.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap())).unwrap_or(0);
                while got.len() < end + length {
                    let n = s.read(&mut buffer).unwrap_or(0);
                    if n == 0 { break }
                    got.extend_from_slice(&buffer[..n]);
                }
                let path = head.split(' ').nth(1).unwrap_or("").to_string();
                let is_tile = path.starts_with("/heights") || path.starts_with("/tiles");
                if is_tile { book.tiles.fetch_add(1, Relaxed); } else { book.asked.lock().unwrap().push(format!("{head}{}", String::from_utf8_lossy(&got[end..]))); }
                let mood = *book.mood.lock().unwrap();
                let (code, body): (u32, Vec<u8>) = if mood == "slow" && path == "/map" {
                    std::thread::sleep(std::time::Duration::from_secs(20));
                    (200, vec![])
                } else if mood == "angry" && path == "/map" {
                    (406, vec![])
                } else if path == "/map" {
                    (200, streets().into_bytes())
                } else if path.starts_with("/search") {
                    (200, format!("[{{\"display_name\":\"Town, Country\",\"lat\":\"47\",\"lon\":\"8\",\"boundingbox\":[\"46.9\",\"47.1\",\"7.9\",\"8.1\"]}}]").into_bytes())
                } else if path.starts_with("/heights/") {
                    // Close up there is nothing.
                    let v: Vec<u32> = path.trim_start_matches("/heights/").trim_end_matches(".png").split('/').map(|p| p.parse().unwrap()).collect();
                    if v[0] > 12 { (404, vec![]) } else { (200, tile(v[0], v[1])) }
                } else if path.starts_with("/tiles/") {
                    (200, tile(3, 3))
                } else {
                    (404, vec![])
                };
                let _ = write!(s, "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).and_then(|()| s.write_all(&body));
            });
        }
    });
    port
}

/// Higher towards the east.
fn tile(z: u32, x: u32) -> Vec<u8> {
    let p = image::RgbImage::from_fn(512, 512, |i, _| {
        let share = (x as f64 + i as f64 / 512.0) / (1u32 << z) as f64 - (8.0 / 360.0 + 0.5);
        let m = ((32768.0 + 700.0 + share * 5e6) * 256.0) as u32;
        image::Rgb([(m >> 16) as u8, (m >> 8) as u8, m as u8])
    });
    let mut out = vec![];
    p.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    out
}

fn act(app: &mut App, action: MapEdit) -> MapState {
    app.act(Command::Map { action, gesture: 0 }).map.expect("the map is open")
}
fn idle(s: &State) -> bool {
    s.map.as_ref().is_some_and(|m| m.busy.is_none())
}

#[test]
fn a_place_becomes_a_model() {
    let dir = tempfile::tempdir().unwrap();
    let book = Arc::new(Book::default());
    let at = format!("http://127.0.0.1:{}", serve(book.clone()));
    let mut app = App::new(dir.path());
    let m = act(&mut app, MapEdit::Open { step: None });
    assert!(!m.agreed && m.step.is_none() && m.area.is_none());
    let servers = Servers { map: format!("{at}/map"), search: format!("{at}/search"), tiles: format!("{at}/tiles/{{z}}/{{x}}/{{y}}.png"), heights: format!("{at}/heights/{{z}}/{{x}}/{{y}}.png"), other_heights: format!("{at}/none/{{z}}/{{x}}/{{y}}.png") };
    assert_eq!(act(&mut app, MapEdit::Servers { servers: servers.clone() }).servers, servers);

    // Before one has agreed, nobody is asked.
    act(&mut app, MapEdit::Area { area: area() });
    app.send(Command::Map { action: MapEdit::Get, gesture: 0 });
    let s = app.until("an answer", |s| s.warning.is_some());
    assert!(s.warning.unwrap().contains("not switched on") && book.asked.lock().unwrap().is_empty());
    assert!(app.last.atlas.tile(3, 1, 1).is_none());
    assert!(act(&mut app, MapEdit::Agree).agreed);
    assert!(app.last.atlas.tile(3, 1, 1).unwrap().starts_with("data:image/png;base64,"));
    app.last.atlas.tile(3, 1, 1);
    assert_eq!(book.tiles.load(Relaxed), 1, "a tile is asked for once");

    app.send(Command::Map { action: MapEdit::Search { text: "Town & more".into() }, gesture: 0 });
    let s = app.until("places", |s| s.map.as_ref().is_some_and(|m| !m.places.is_empty()));
    assert_eq!(s.map.unwrap().places[0].name, "Town, Country");
    assert!(book.asked.lock().unwrap()[0].contains("q=Town%20%26%20more"));

    // Too large an area is not asked for.
    let m = act(&mut app, MapEdit::Area { area: Area { east: 9.0, ..area() } });
    assert!(m.problem.unwrap().contains("12 km"));
    act(&mut app, MapEdit::Get);
    assert!(app.last.warning.is_some());
    act(&mut app, MapEdit::Area { area: area() });
    app.send(Command::Map { action: MapEdit::Get, gesture: 0 });
    app.until("a map", |s| idle(s) && s.map.as_ref().unwrap().step.is_some());
    app.settle();
    let m = app.last.map.clone().unwrap();
    assert!(app.last.warning.is_none() && !m.differs, "{:?}", app.last.warning);
    assert_eq!(app.last.bodies.len(), 4, "{:?}", app.last.bodies.iter().map(|b| &b.name).collect::<Vec<_>>());
    assert!(m.facts.rows.iter().any(|r| r.0 == "Buildings" && r.1 == "8") && m.facts.rows.iter().any(|r| r.0.starts_with("Ground above")), "{:?}", m.facts);
    app.shot("map");
    let asked = book.asked.lock().unwrap().len();
    // The same again comes from what is kept.
    app.send(Command::Map { action: MapEdit::Get, gesture: 0 });
    app.until("the same map", idle);
    app.settle();
    assert_eq!(book.asked.lock().unwrap().len(), asked);

    // Settings change the model without any server.
    let set = |app: &mut App, key: &str, value: Value| act(app, MapEdit::Style { action: ObjectEdit::Set { key: key.into(), value } });
    set(&mut app, "buildings", Value::On(false));
    assert_eq!(app.last.bodies.len(), 3);
    set(&mut app, "size", Value::Text("90".into()));
    app.act(Command::Undo);
    app.act(Command::Undo);
    assert_eq!(app.last.bodies.len(), 4);

    // An unfriendly server is not asked twice, and a slow one can be stopped.
    act(&mut app, MapEdit::Area { area: Area::around(47.01, 8.0, glam::DVec2::splat(500.0)) });
    assert!(app.last.map.as_ref().unwrap().differs);
    *book.mood.lock().unwrap() = "angry";
    app.send(Command::Map { action: MapEdit::Get, gesture: 0 });
    let s = app.until("a refusal", |s| s.warning.is_some());
    assert!(s.warning.unwrap().contains("does not want"));
    assert_eq!(book.asked.lock().unwrap().len(), asked + 1);
    *book.mood.lock().unwrap() = "slow";
    app.send(Command::Map { action: MapEdit::Get, gesture: 0 });
    app.until("asking", |s| !idle(s));
    act(&mut app, MapEdit::Cancel);
    assert!(app.last.map.as_ref().unwrap().busy.is_none() && app.last.bodies.len() == 4);

    // All of it is in the file.
    act(&mut app, MapEdit::Rename { name: "Home".into() });
    let file = dir.path().join("map.ekcad");
    app.act(Command::Save { path: file.clone() });
    let asked = book.asked.lock().unwrap().len();
    let s = app.act(Command::Open { path: file });
    assert!(s.map.is_none() && s.bodies.len() == 4 && s.warning.is_none(), "{:?}", s.warning);
    let step = s.steps[0].id;
    assert_eq!((s.steps[0].name.as_str(), s.steps[0].kind.as_str()), ("Home", "map"));
    let s = app.act(Command::EditStep { step });
    assert_eq!(s.map.unwrap().area, Some(area()));
    assert_eq!(book.asked.lock().unwrap().len(), asked);
    // Undo past its beginning leaves an empty map open.
    app.act(Command::Map { action: MapEdit::Close, gesture: 0 });
    assert!(app.last.map.is_none() && app.last.selection.len() == 4);
}

#[test]
fn a_file_becomes_a_model() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    act(&mut app, MapEdit::Open { step: None });
    let (a, path) = (area(), dir.path().join("town.osm"));
    let node = |id: u32, x: f64, y: f64| { let [lat, lon] = a.degrees(glam::DVec2::new(x, y)); format!("<node id=\"{id}\" lat=\"{lat}\" lon=\"{lon}\"/>") };
    std::fs::write(&path, format!("<osm><bounds minlat=\"{}\" minlon=\"{}\" maxlat=\"{}\" maxlon=\"{}\"/>{}{}{}{}<way id=\"1\"><nd ref=\"1\"/><nd ref=\"2\"/><nd ref=\"3\"/><nd ref=\"4\"/><nd ref=\"1\"/><tag k=\"building\" v=\"yes\"/></way></osm>",
        a.south, a.west, a.north, a.east, node(1, 0.0, 0.0), node(2, 60.0, 0.0), node(3, 60.0, 60.0), node(4, 0.0, 60.0))).unwrap();
    app.send(Command::Map { action: MapEdit::File { path }, gesture: 0 });
    app.until("a map", |s| idle(s) && s.map.as_ref().unwrap().step.is_some());
    app.settle();
    assert_eq!(app.last.bodies.len(), 2);
    // Without leave to ask, there are no heights, and it says so.
    assert!(app.last.steps[0].note.as_ref().unwrap().contains("so it is flat"));
    app.act(Command::Undo);
    assert!(app.last.map.as_ref().unwrap().step.is_none() && app.last.bodies.is_empty());
    // It comes back with redo, and is a map of its own.
    app.act(Command::Redo);
    assert_eq!(app.last.bodies.len(), 2);
    std::fs::write(dir.path().join("x.osm"), "hello").unwrap();
    app.send(Command::Map { action: MapEdit::File { path: dir.path().join("x.osm") }, gesture: 0 });
    assert!(app.until("a complaint", |s| s.warning.is_some()).warning.unwrap().contains("not a map"));
}

/// Asks the real servers, once. Only by hand: `cargo test … -- --ignored real_place`.
#[test]
#[ignore]
fn real_place() {
    let folder = std::env::var("EKCAD_MAPS").expect("EKCAD_MAPS, a folder that keeps the answers");
    let mut app = App::new(std::path::Path::new(&folder));
    act(&mut app, MapEdit::Open { step: None });
    act(&mut app, MapEdit::Agree);
    let number = |k: &str, v: f64| std::env::var(k).ok().and_then(|t| t.parse().ok()).unwrap_or(v);
    act(&mut app, MapEdit::Area { area: Area::around(number("LAT", 46.948), number("LON", 7.452), glam::DVec2::splat(number("SIDE", 1200.0))) });
    app.send(Command::Map { action: MapEdit::Get, gesture: 0 });
    let start = std::time::Instant::now();
    while app.last.map.as_ref().unwrap().step.is_none() && app.last.warning.is_none() && start.elapsed().as_secs() < 170 {
        std::thread::sleep(std::time::Duration::from_millis(200));
        app.settle();
    }
    app.settle();
    println!("{:.1} s {:?}\n{:#?}\n{:?}", start.elapsed().as_secs_f64(), app.last.warning, app.last.map.as_ref().unwrap().facts, app.last.steps[0].note);
    app.shot("real");
}
