//! Looking for molecules, with a server of its own on this computer.

use ekcad_core::chem::{MOST_ATOMS, Source};
use ekcad_view::library::*;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What the server was asked, and how it is feeling.
#[derive(Default)]
struct Book {
    asked: Mutex<Vec<String>>,
    mood: Mutex<&'static str>,
}
impl Book {
    /// The addresses that were asked for since the last time.
    fn new_ones(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().unwrap()).iter().map(|h| h.split(' ').nth(1).unwrap().to_string()).collect()
    }
    fn feel(&self, mood: &'static str) {
        *self.mood.lock().unwrap() = mood;
    }
}

/// Two small amino acids, made up for this test.
const ENTRY: &str = "data_1ABC
_entry.id 1ABC
_struct.entry_id 1ABC
_struct.title 'Two pieces of a chain'
_exptl.entry_id 1ABC
_exptl.method 'X-RAY DIFFRACTION'
loop_
_entity.id
_entity.type
_entity.pdbx_description
1 polymer 'small chain'
loop_
_atom_site.group_PDB
_atom_site.id
_atom_site.type_symbol
_atom_site.label_atom_id
_atom_site.label_alt_id
_atom_site.label_comp_id
_atom_site.label_asym_id
_atom_site.label_entity_id
_atom_site.label_seq_id
_atom_site.Cartn_x
_atom_site.Cartn_y
_atom_site.Cartn_z
_atom_site.occupancy
_atom_site.auth_seq_id
_atom_site.auth_asym_id
_atom_site.pdbx_PDB_model_num
ATOM 1 N N   . GLY A 1 1 0.000 0.000 0.000 1.00 1 A 1
ATOM 2 C CA  . GLY A 1 1 1.458 0.000 0.000 1.00 1 A 1
ATOM 3 C C   . GLY A 1 1 2.009 1.420 0.000 1.00 1 A 1
ATOM 4 O O   . GLY A 1 1 1.251 2.390 0.000 1.00 1 A 1
ATOM 5 N N   . GLY A 1 2 3.332 1.536 0.000 1.00 2 A 1
ATOM 6 C CA  . GLY A 1 2 3.988 2.839 0.000 1.00 2 A 1
ATOM 7 C C   . GLY A 1 2 5.504 2.693 0.000 1.00 2 A 1
ATOM 8 O O   . GLY A 1 2 6.036 1.585 0.000 1.00 2 A 1
#
";

/// Water with its hydrogens, as small molecules come.
const SHAPE: &str = "77
  made by hand

  3  2  0     0  0  0  0  0  0999 V2000
    0.0000    0.0000    0.0000 O   0  0  0  0  0  0  0  0  0  0  0  0
    0.9572    0.0000    0.0000 H   0  0  0  0  0  0  0  0  0  0  0  0
   -0.2400    0.9266    0.1000 H   0  0  0  0  0  0  0  0  0  0  0  0
  1  2  1  0  0  0  0
  1  3  1  0  0  0  0
M  END
> <PUBCHEM_COMPOUND_CID>
77

$$$$
";

fn answer(path: &str, mood: &str) -> (u32, String) {
    let row = |id: &str, title: &str, atoms: usize| format!("{{\"rcsb_id\":\"{id}\",\"struct\":{{\"title\":\"{title}\"}},\"rcsb_entry_info\":{{\"resolution_combined\":[1.5],\"deposited_atom_count\":{atoms},\"experimental_method\":\"X-ray\"}}}}");
    match mood {
        "busy" => return (503, String::new()),
        "closed" => return (403, "<html>No</html>".into()),
        "page" => return (200, "<!DOCTYPE html><html><body>Please sign in to this network</body></html>".into()),
        "strange" => return (400, "{}".into()),
        "moved" => return (302, String::new()),
        "slow" => std::thread::sleep(Duration::from_secs(20)),
        _ => (),
    }
    if path.starts_with("/search") {
        // Twice nothing, in the two ways that a server can say so.
        if path.contains("nowhere") { return (204, String::new()) }
        (200, "{\"total_count\":3,\"result_set\":[{\"identifier\":\"2XYZ\",\"score\":1.0},{\"identifier\":\"1ABC\",\"score\":0.5},{\"identifier\":\"9GON\",\"score\":0.4}]}".into())
    } else if path.starts_with("/about") {
        // In another order than asked, with one that is missing.
        let all: Vec<String> = [("1ABC", 8), ("2XYZ", MOST_ATOMS + 1)].iter().filter(|e| path.contains(e.0)).map(|e| row(e.0, &format!("Title of {}", e.0), e.1)).collect();
        (200, format!("{{\"data\":{{\"entries\":[null{}{}]}}}}", if all.is_empty() { "" } else { "," }, all.join(",")))
    } else if path == "/files/1ABC.cif" {
        (200, ENTRY.into())
    } else if path.starts_with("/pug/compound/") && path.contains("/property/") {
        let one = |cid: u32, title: &str, formula: &str| (200, format!("{{\"PropertyTable\":{{\"Properties\":[{{\"CID\":{cid},\"MolecularFormula\":\"{formula}\",\"Title\":\"{title}\",\"HeavyAtomCount\":1}}]}}}}"));
        match path.split_once('?').unwrap().1 {
            "name=water%2Fice%20%26%20co" | "cid=77" => one(77, "Water", "H2O"),
            "name=salt" | "cid=88" => one(88, "Table salt", "ClNa"),
            _ => (404, "{\"Fault\":{\"Code\":\"PUGREST.NotFound\"}}".into()),
        }
    } else if path == "/pug/compound/cid/77/SDF?record_type=3d" {
        (200, SHAPE.into())
    } else {
        (404, "<html>Not here</html>".into())
    }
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
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = s.read(&mut buffer).unwrap_or(0);
                    if n == 0 { return }
                    got.extend_from_slice(&buffer[..n]);
                }
                let head = String::from_utf8_lossy(&got).to_string();
                let path = head.split(' ').nth(1).unwrap_or("").to_string();
                book.asked.lock().unwrap().push(head);
                let mood = *book.mood.lock().unwrap();
                let (code, body) = answer(&path, mood);
                // The same computer by another name is another server.
                let other = if code == 302 { format!("Location: http://localhost:{port}/elsewhere\r\n") } else { String::new() };
                let _ = write!(s, "HTTP/1.1 {code} X\r\n{other}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", if code == 204 { 0 } else { body.len() });
            });
        }
    });
    port
}

fn servers(port: u16) -> Servers {
    let at = format!("http://127.0.0.1:{port}");
    Servers { files: format!("{at}/files/{{id}}.cif"), search: format!("{at}/search"), about: format!("{at}/about"), compounds: format!("{at}/pug") }
}
/// A library that asks only this computer, and may.
fn ready(folder: &Path, book: &Arc<Book>) -> Library {
    let l = Library::new(folder);
    l.use_servers(servers(serve(book.clone()))).unwrap();
    l.agree().unwrap();
    l
}
fn go() -> AtomicBool {
    AtomicBool::new(false)
}
fn cached(folder: &Path) -> usize {
    std::fs::read_dir(folder.join("Molecule cache")).map_or(0, |d| d.count())
}
/// What an address asks for, as it was before it was escaped.
fn plain(url: &str) -> String {
    let value = url.split_once('=').unwrap().1.as_bytes();
    let (mut out, mut i) = (vec![], 0);
    while i < value.len() {
        if value[i] == b'%' {
            out.push(u8::from_str_radix(std::str::from_utf8(&value[i + 1..i + 3]).unwrap(), 16).unwrap());
            i += 3;
        } else {
            out.push(value[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

#[test]
fn nobody_is_asked_before_a_yes() {
    let dir = tempfile::tempdir().unwrap();
    let book = Arc::new(Book::default());
    let own = servers(serve(book.clone()));
    // A yes to the servers for maps is another one.
    let maps = ekcad_view::fetch::Fetcher::new(dir.path());
    maps.agree().unwrap();
    std::fs::write(dir.path().join("Molecules.json"), serde_json::json!({ "servers": own }).to_string()).unwrap();
    let l = Library::new(dir.path());
    assert!(maps.agreed() && !l.agreed() && l.servers() == own);
    assert!(l.find(Shelf::Entries, "1abc", &go()).unwrap_err().contains("not switched on"));
    assert!(l.find(Shelf::Compounds, "salt", &go()).unwrap_err().contains("not switched on"));
    assert!(l.get(Shelf::Entries, "1ABC", &go(), &|_| {}).unwrap_err().contains("not switched on"));
    assert!(book.new_ones().is_empty());
    l.agree().unwrap();
    assert!(l.agreed() && Library::new(dir.path()).agreed());
    assert_eq!(l.find(Shelf::Entries, "1abc", &go()).unwrap().len(), 1);

    // Other addresses are another question, also if somebody writes them into the file.
    let other = Servers { search: "http://127.0.0.1:1/x".into(), ..own.clone() };
    let text = std::fs::read_to_string(dir.path().join("Molecules.json")).unwrap();
    let mut file: serde_json::Value = serde_json::from_str(&text).unwrap();
    file["servers"]["search"] = "http://127.0.0.1:1/x".into();
    std::fs::write(dir.path().join("Molecules.json"), file.to_string()).unwrap();
    let changed = Library::new(dir.path());
    assert!(!changed.agreed() && changed.servers() == other);
    l.use_servers(own.clone()).unwrap();
    assert!(l.agreed());
    l.use_servers(other).unwrap();
    assert!(!l.agreed() && !Library::new(dir.path()).agreed());
    // Addresses that cannot be right are not used.
    for bad in ["file:///etc/passwd", "https://", "https://a b/{id}", "https://a/without"] {
        assert!(l.use_servers(Servers { files: bad.into(), ..own.clone() }).is_err(), "{bad}");
        file["servers"]["files"] = bad.into();
        std::fs::write(dir.path().join("Molecules.json"), file.to_string()).unwrap();
        let l = Library::new(dir.path());
        assert!(!l.agreed() && l.servers() == Servers::default(), "{bad}");
    }
}

#[test]
fn entries_are_found() {
    let dir = tempfile::tempdir().unwrap();
    let book = Arc::new(Book::default());
    let l = ready(dir.path(), &book);
    assert!(l.find(Shelf::Entries, "  ", &go()).unwrap().is_empty() && book.new_ones().is_empty());

    // The name of an entry goes straight to what is known about it.
    let hits = l.find(Shelf::Entries, " 1abc ", &go()).unwrap();
    assert_eq!(hits, [Hit { shelf: Shelf::Entries, id: "1ABC".into(), title: "Title of 1ABC".into(), note: "X-ray diffraction, 1.5 Å".into(), atoms: Some(8) }]);
    let asked = book.new_ones();
    assert_eq!(asked.len(), 1);
    assert_eq!(plain(&asked[0]), "{entries(entry_ids:[\"1ABC\"]){rcsb_id struct{title} rcsb_entry_info{resolution_combined deposited_atom_count experimental_method}}}");
    // The long form of the same is the same, and already known.
    assert_eq!(l.find(Shelf::Entries, "PDB_00001abc", &go()).unwrap(), hits);
    assert!(book.new_ones().is_empty());
    // One that only has a long form keeps it.
    assert!(l.find(Shelf::Entries, "pdb_1000abcd", &go()).unwrap().is_empty());
    assert!(plain(&book.new_ones()[0]).contains("[\"pdb_1000abcd\"]"));

    // Words are searched for, whatever is in them, and then one question gets all titles.
    let words = "blue \"} & 100% größe\\";
    let start = Instant::now();
    let hits = l.find(Shelf::Entries, words, &go()).unwrap();
    assert!(start.elapsed() >= Duration::from_millis(250), "there is a pause between two questions");
    assert_eq!(hits.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["2XYZ", "1ABC"], "the best first, and no missing ones");
    let asked = book.new_ones();
    assert_eq!(asked.len(), 2);
    let question: serde_json::Value = serde_json::from_str(&plain(&asked[0])).unwrap();
    assert_eq!(question["query"]["parameters"]["value"], words);
    assert_eq!((&question["query"]["service"], &question["return_type"], &question["request_options"]["paginate"]["rows"]), (&"full_text".into(), &"entry".into(), &10.into()));
    assert!(plain(&asked[1]).contains("[\"2XYZ\",\"1ABC\",\"9GON\"]"));
    assert_eq!(l.find(Shelf::Entries, words, &go()).unwrap(), hits);
    assert!(book.new_ones().is_empty(), "the same is not asked twice");

    // What looks like the name of an entry can be a word, such as 5HT3 or a year.
    let hits = l.find(Shelf::Entries, "9gon", &go()).unwrap();
    assert_eq!(hits.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["2XYZ", "1ABC"]);
    let asked = book.new_ones();
    assert!(plain(&asked[0]).contains("[\"9GON\"]"));
    assert_eq!(serde_json::from_str::<serde_json::Value>(&plain(&asked[1])).unwrap()["query"]["parameters"]["value"], "9gon");

    // Nothing is not an error.
    assert!(l.find(Shelf::Entries, "nowhere", &go()).unwrap().is_empty());
    assert_eq!(book.new_ones().len(), 1);
    // One that is too large is not even asked for.
    let e = l.get(Shelf::Entries, "2xyz", &go(), &|_| {}).unwrap_err();
    assert!(e.contains("250,001") && e.contains("250,000") && book.new_ones().is_empty(), "{e}");
}

#[test]
fn an_entry_is_fetched_once() {
    let dir = tempfile::tempdir().unwrap();
    let book = Arc::new(Book::default());
    let l = ready(dir.path(), &book);
    let told = Mutex::new(vec![]);
    let chem = l.get(Shelf::Entries, "1abc", &go(), &|t| told.lock().unwrap().push(t.to_string())).unwrap();
    assert_eq!((chem.source, chem.id.as_str(), chem.title.as_str(), chem.atoms.len()), (Source::Entry, "1ABC", "Two pieces of a chain", 8));
    assert_eq!(*told.lock().unwrap(), ["Getting 1ABC", "Reading the molecule"]);
    // Only the program says who it is, and nothing about the person or the Mac.
    let head = book.asked.lock().unwrap()[0].clone();
    let names: Vec<String> = head.lines().skip(1).filter_map(|l| Some(l.split_once(':')?.0.to_lowercase())).collect();
    assert!(names.iter().all(|n| ["host", "user-agent", "accept", "accept-encoding"].contains(&n.as_str())), "{head}");
    assert!(!head.contains(dir.path().to_str().unwrap()) && head.contains("EKCAD"));
    assert_eq!(book.new_ones(), ["/files/1ABC.cif"]);
    // Also when EKCAD is opened again.
    assert_eq!(Library::new(dir.path()).get(Shelf::Entries, "pdb_00001abc", &go(), &|_| {}).unwrap(), chem);
    assert!(book.new_ones().is_empty());

    let e = l.get(Shelf::Entries, "9GON", &go(), &|_| {}).unwrap_err();
    assert!(e.contains("no entry 9GON"), "{e}");
    book.new_ones();
    for bad in ["../x", "1AB", "1ABC/..", "hemoglobin", ""] {
        assert!(l.get(Shelf::Entries, bad, &go(), &|_| {}).is_err() && l.get(Shelf::Compounds, bad, &go(), &|_| {}).is_err(), "{bad}");
    }
    assert!(book.new_ones().is_empty());
}

#[test]
fn small_molecules_are_found_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let book = Arc::new(Book::default());
    let l = ready(dir.path(), &book);
    let hits = l.find(Shelf::Compounds, "water/ice & co", &go()).unwrap();
    assert_eq!(hits, [Hit { shelf: Shelf::Compounds, id: "77".into(), title: "Water".into(), note: "H2O".into(), atoms: None }], "the formula tells how many atoms, and the count there leaves out hydrogen");
    // The name is never a part of the path, and only one server hears it.
    assert_eq!(book.new_ones(), ["/pug/compound/name/property/Title,MolecularFormula/JSON?name=water%2Fice%20%26%20co"]);
    let chem = l.get(Shelf::Compounds, "77", &go(), &|_| {}).unwrap();
    assert_eq!((chem.source, chem.id.as_str(), chem.title.as_str(), chem.atoms.len(), chem.bonds.len()), (Source::Compound, "77", "Water", 3, 2));
    assert_eq!(chem.units[0].shown, "Water");
    assert_eq!(book.new_ones(), ["/pug/compound/cid/77/SDF?record_type=3d"]);
    // Without a search before, its name is asked for.
    assert_eq!(Library::new(dir.path()).get(Shelf::Compounds, "77", &go(), &|_| {}).unwrap().title, "Water");
    assert!(book.new_ones()[0].ends_with("?cid=77"));

    // No such name, no such shape and no such number are three things.
    assert!(l.find(Shelf::Compounds, "gibberish", &go()).unwrap().is_empty());
    assert_eq!(l.find(Shelf::Compounds, "salt", &go()).unwrap()[0].title, "Table salt");
    book.new_ones();
    let e = l.get(Shelf::Compounds, "88", &go(), &|_| {}).unwrap_err();
    assert!(e.contains("knows Table salt, but not its shape"), "{e}");
    assert_eq!(book.new_ones(), ["/pug/compound/cid/88/SDF?record_type=3d"], "its name is already known");
    let e = Library::new(dir.path()).get(Shelf::Compounds, "88", &go(), &|_| {}).unwrap_err();
    assert!(e.contains("knows Table salt, but not its shape"), "{e}");
    let e = l.get(Shelf::Compounds, "99", &go(), &|_| {}).unwrap_err();
    assert!(e.contains("no molecule with the number 99"), "{e}");
}

#[test]
fn a_server_can_say_no() {
    let dir = tempfile::tempdir().unwrap();
    let book = Arc::new(Book::default());
    let l = ready(dir.path(), &book);
    // Not allowed is not the same as not there.
    book.feel("closed");
    for e in [l.find(Shelf::Compounds, "salt", &go()).unwrap_err(), l.get(Shelf::Compounds, "88", &go(), &|_| {}).unwrap_err(), l.find(Shelf::Entries, "blue", &go()).unwrap_err(), l.get(Shelf::Entries, "1ABC", &go(), &|_| {}).unwrap_err()] {
        assert!(e.contains("does not want to be asked"), "{e}");
    }
    book.feel("strange");
    assert!(l.find(Shelf::Entries, "blue", &go()).unwrap_err().contains("plain words"));
    assert!(l.get(Shelf::Entries, "1ABC", &go(), &|_| {}).unwrap_err().contains("error 400"));
    // A page of a hotel is not a molecule, and is not kept.
    book.feel("page");
    assert!(l.find(Shelf::Entries, "blue", &go()).unwrap_err().contains("cannot be used"));
    assert!(l.find(Shelf::Compounds, "salt", &go()).unwrap_err().contains("cannot be used"));
    assert!(l.get(Shelf::Entries, "1ABC", &go(), &|_| {}).unwrap_err().contains("cannot be used"));
    assert_eq!(cached(dir.path()), 0);
    book.feel("");
    assert_eq!(l.find(Shelf::Compounds, "salt", &go()).unwrap().len(), 1);
    assert_eq!(cached(dir.path()), 1);

    // A busy one is left alone for a while, but what is known is still there.
    book.feel("busy");
    book.new_ones();
    assert!(l.find(Shelf::Entries, "blue", &go()).unwrap_err().contains("half a minute"));
    book.feel("");
    assert!(l.find(Shelf::Entries, "red", &go()).unwrap_err().contains("half a minute"));
    assert_eq!(book.new_ones().len(), 1);
    assert_eq!(l.find(Shelf::Compounds, "salt", &go()).unwrap().len(), 1);

    // Nobody there at all.
    l.use_servers(servers(1)).unwrap();
    l.agree().unwrap();
    assert!(l.find(Shelf::Entries, "blue", &go()).unwrap_err().contains("Are you online?"));
}

#[test]
fn only_the_servers_agreed_to_are_asked() {
    let dir = tempfile::tempdir().unwrap();
    let book = Arc::new(Book::default());
    let l = ready(dir.path(), &book);
    book.feel("moved");
    for e in [l.find(Shelf::Entries, "blue", &go()).unwrap_err(), l.find(Shelf::Compounds, "salt", &go()).unwrap_err(), l.get(Shelf::Entries, "1ABC", &go(), &|_| {}).unwrap_err(), l.get(Shelf::Compounds, "88", &go(), &|_| {}).unwrap_err()] {
        assert!(e.contains("127.0.0.1") && e.contains("another address"), "{e}");
        assert!(!book.asked.lock().unwrap().iter().any(|h| h.contains("/elsewhere")), "{e}");
    }
    assert_eq!(book.new_ones().len(), 4);
    assert_eq!(cached(dir.path()), 0);
}

#[test]
fn it_can_be_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let book = Arc::new(Book::default());
    let l = ready(dir.path(), &book);
    assert_eq!(l.find(Shelf::Entries, "blue", &AtomicBool::new(true)).unwrap_err(), "");
    assert!(book.new_ones().is_empty());
    book.feel("slow");
    let stop = go();
    let took = std::thread::scope(|s| {
        let asking = s.spawn(|| (l.get(Shelf::Entries, "1ABC", &stop, &|_| {}).unwrap_err(), Instant::now()));
        while book.asked.lock().unwrap().is_empty() && !asking.is_finished() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let start = Instant::now();
        stop.store(true, Relaxed);
        let (e, end) = asking.join().unwrap();
        assert_eq!(e, "");
        end - start
    });
    println!("stopped after {took:?}");
    assert!(took < Duration::from_millis(500), "{took:?}");
    assert_eq!(cached(dir.path()), 0);
}
