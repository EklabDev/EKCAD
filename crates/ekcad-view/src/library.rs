//! Asks the Protein Data Bank and PubChem for molecules. Nothing is sent before
//! the person has agreed to it once, and only what was typed or chosen is sent.
//! A yes to the servers for maps does not count here.

use crate::fetch::{REST, Silence, Store, agent, curl, escaped, host, is_address};
use ekcad_core::chem::{Chem, MOST_ATOMS, Source};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Where to look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Shelf {
    /// Proteins, DNA and RNA, from the Protein Data Bank.
    #[default]
    Entries,
    /// Small molecules, from PubChem.
    Compounds,
}

/// Something that a search found.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub shelf: Shelf,
    pub id: String,
    pub title: String,
    /// Such as "X-ray diffraction, 1.5 Å" or a formula.
    pub note: String,
    /// Only for entries. The formula of a small molecule already tells it.
    pub atoms: Option<usize>,
}

/// Where to ask. Nothing in the interface changes these, but the file that keeps them can.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Servers {
    /// The files of the entries, with {id}.
    pub files: String,
    /// Finds entries by words.
    pub search: String,
    /// Titles, methods and sizes of entries.
    pub about: String,
    /// Everything about small molecules.
    pub compounds: String,
}
impl Default for Servers {
    fn default() -> Self {
        Self {
            files: "https://files.rcsb.org/download/{id}.cif".into(),
            search: "https://search.rcsb.org/rcsbsearch/v2/query".into(),
            about: "https://data.rcsb.org/graphql".into(),
            compounds: "https://pubchem.ncbi.nlm.nih.gov/rest/pug".into(),
        }
    }
}
impl Servers {
    pub fn check(&self) -> Result<(), String> {
        for (name, url) in [("files", &self.files), ("finding entries", &self.search), ("titles", &self.about), ("small molecules", &self.compounds)] {
            if !is_address(url) {
                return Err(format!("The address for {name} has to start with https:// and have no spaces."));
            }
        }
        if !self.files.contains("{id}") {
            return Err("The address for files needs {id}.".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Kept {
    /// The person knows that these servers are asked.
    agreed: bool,
    servers: Servers,
    /// Which servers that was about. If somebody changes the addresses in the file, the yes is over.
    agreed_to: Servers,
}

/// The least time between two questions, whichever server they go to.
const PAUSE: Duration = Duration::from_millis(250);
/// How many entries a search shows.
const ROWS: usize = 10;

/// How much an answer may be, how long it may take, and for how many days it is kept.
struct Limits {
    most: u64,
    seconds: u64,
    days: u64,
}
const SHORT: Limits = Limits { most: 2_000_000, seconds: 20, days: 7 };
const SHAPE: Limits = Limits { most: 2_000_000, seconds: 20, days: 30 };
const ENTRY: Limits = Limits { most: 120_000_000, seconds: 90, days: 30 };

pub struct Library {
    folder: PathBuf,
    store: Store,
    kept: Mutex<Kept>,
    agent: String,
    /// When the next question may go out.
    next: Mutex<Option<Instant>>,
    /// Servers that said they are busy, and until when they are left alone.
    resting: Mutex<HashMap<String, Instant>>,
    /// What searches found, for its title and size.
    seen: Mutex<HashMap<(Shelf, String), Hit>>,
}

fn open<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Library {
    pub fn new(folder: &Path) -> Self {
        let mut kept = std::fs::read(folder.join("Molecules.json")).ok().and_then(|b| serde_json::from_slice::<Kept>(&b).ok()).filter(|k| k.servers.check().is_ok()).unwrap_or_default();
        kept.agreed &= kept.agreed_to == kept.servers;
        Self { folder: folder.into(), store: Store(folder.join("Molecule cache")), kept: Mutex::new(kept), agent: agent(), next: Mutex::default(), resting: Mutex::default(), seen: Mutex::default() }
    }
    pub fn agreed(&self) -> bool {
        open(&self.kept).agreed
    }
    pub fn servers(&self) -> Servers {
        open(&self.kept).servers.clone()
    }
    fn keep(&self, new: Kept) -> Result<(), String> {
        std::fs::write(self.folder.join("Molecules.json"), serde_json::to_vec_pretty(&new).unwrap()).map_err(|e| format!("This could not be kept: {e}"))?;
        *open(&self.kept) = new;
        Ok(())
    }
    pub fn agree(&self) -> Result<(), String> {
        let servers = self.servers();
        self.keep(Kept { agreed: true, agreed_to: servers.clone(), servers })
    }
    /// Uses other servers. Whether to ask them at all has to be said again.
    pub fn use_servers(&self, servers: Servers) -> Result<(), String> {
        servers.check()?;
        let old = open(&self.kept).clone();
        self.keep(Kept { agreed: old.agreed && old.servers == servers, servers, ..old })
    }
    /// Lets go of what nobody has asked for in a long time.
    pub fn tidy(&self) {
        self.store.tidy()
    }

    // ---- Asking ----

    /// The answer to one question, from before if there is one. Only what `read`
    /// understands is kept, so that a page that says sorry does not stay.
    fn ask<T>(&self, url: &str, limits: &Limits, stop: &AtomicBool, read: impl Fn(&[u8]) -> Result<T, String>) -> Result<T, Silence> {
        if stop.load(Relaxed) {
            return Err(Silence::Stopped);
        }
        if let Some(t) = self.store.known(url, limits.days).and_then(|(b, _)| read(&b).ok()) {
            return Ok(t);
        }
        if !self.agreed() {
            return Err(Silence::Other("Looking for molecules on the internet is not switched on yet. Agree to it first, or open a file instead.".into()));
        }
        let server = host(url).to_string();
        let rests = || open(&self.resting).get(&server).is_some_and(|until| *until > Instant::now());
        if rests() {
            return Err(Silence::Busy);
        }
        // Each question takes the next free moment, and waits for it without holding up the others.
        let turn = {
            let mut next = open(&self.next);
            let turn = next.map_or(Instant::now(), |n| n.max(Instant::now()));
            *next = Some(turn + PAUSE);
            turn
        };
        while Instant::now() < turn {
            if stop.load(Relaxed) {
                return Err(Silence::Stopped);
            }
            std::thread::sleep(turn.saturating_duration_since(Instant::now()).min(Duration::from_millis(15)));
        }
        // Another question may have found it busy in the meantime.
        if rests() {
            return Err(Silence::Busy);
        }
        // Only the servers that were agreed to are asked, wherever they point.
        let got = curl(&self.agent, url, None, false, limits.most, limits.seconds, stop);
        if matches!(got, Err(Silence::Busy)) {
            open(&self.resting).insert(server.clone(), Instant::now() + REST);
        }
        let bytes = got.map_err(|s| match s {
            Silence::Other(e) => Silence::Other(format!("{server} could not be asked: {e}")),
            s => s,
        })?;
        let read = read(&bytes).map_err(|e| Silence::Other(format!("What {server} sent cannot be used. {e}")))?;
        self.store.remember(url, &bytes);
        Ok(read)
    }

    // ---- Finding ----

    /// An empty list if there is nothing like that. The error is empty if it was stopped.
    pub fn find(&self, shelf: Shelf, text: &str, stop: &AtomicBool) -> Result<Vec<Hit>, String> {
        let text: String = text.trim().chars().filter(|c| !c.is_control()).take(200).collect();
        if text.is_empty() {
            return Ok(vec![]);
        }
        let hits = match shelf {
            Shelf::Entries => match entry_id(&text) {
                Some(id) => match self.entries(&[id], stop)? {
                    // It can also be a word, such as 5HT3 or a year.
                    none if none.is_empty() && text.len() == 4 => self.worded(&text, stop)?,
                    hits => hits,
                },
                None => self.worded(&text, stop)?,
            },
            Shelf::Compounds => self.compounds("name", &text, stop)?,
        };
        let mut seen = open(&self.seen);
        for h in &hits {
            seen.insert((shelf, h.id.clone()), h.clone());
        }
        Ok(hits)
    }

    /// What is known about the entries that fit some words, best first.
    fn worded(&self, text: &str, stop: &AtomicBool) -> Result<Vec<Hit>, String> {
        let ids = self.search(text, stop)?;
        if ids.is_empty() { Ok(vec![]) } else { self.entries(&ids, stop) }
    }

    /// The names of the entries that fit some words, best first.
    fn search(&self, text: &str, stop: &AtomicBool) -> Result<Vec<String>, String> {
        let question = json!({
            "query": { "type": "terminal", "service": "full_text", "parameters": { "value": text } },
            "return_type": "entry",
            "request_options": { "paginate": { "start": 0, "rows": ROWS } },
        });
        let url = with(&self.servers().search, &[("json", &question.to_string())]);
        match self.ask(&url, &SHORT, stop, found) {
            Err(Silence::Missing(_)) => Ok(vec![]),
            Err(Silence::Status(400)) => Err(format!("{} did not understand this. Try plain words, without signs.", host(&url))),
            other => other.map_err(|s| said(s, &url)),
        }
    }

    /// What is known about some entries, in the same order. Those that do not exist are left out.
    fn entries(&self, ids: &[String], stop: &AtomicBool) -> Result<Vec<Hit>, String> {
        let question = format!("{{entries(entry_ids:{}){{rcsb_id struct{{title}} rcsb_entry_info{{resolution_combined deposited_atom_count experimental_method}}}}}}", json!(ids));
        let url = with(&self.servers().about, &[("query", &question)]);
        let hits = match self.ask(&url, &SHORT, stop, about) {
            Err(Silence::Missing(_)) => vec![],
            other => other.map_err(|s| said(s, &url))?,
        };
        Ok(ids.iter().filter_map(|id| hits.iter().find(|h| h.id == *id).cloned()).collect())
    }

    /// Small molecules by "name" or by "cid", the number they have there.
    fn compounds(&self, by: &str, what: &str, stop: &AtomicBool) -> Result<Vec<Hit>, String> {
        // As a value and not in the path, because names have all kinds of signs.
        let url = with(&format!("{}/compound/{by}/property/Title,MolecularFormula/JSON", self.servers().compounds.trim_end_matches('/')), &[(by, what)]);
        match self.ask(&url, &SHORT, stop, properties) {
            Err(Silence::Missing(_)) => Ok(vec![]),
            Err(Silence::Status(400)) => Err(format!("{} did not understand this. Try the usual name, such as caffeine.", host(&url))),
            other => other.map_err(|s| said(s, &url)),
        }
    }

    // ---- Getting ----

    /// Gets one of them. `tell` hears what it is doing.
    pub fn get(&self, shelf: Shelf, id: &str, stop: &AtomicBool, tell: &dyn Fn(&str)) -> Result<Chem, String> {
        let id = match shelf {
            Shelf::Entries => entry_id(id).ok_or("This is not the name of an entry. It has 4 letters and digits, such as 1CRN.")?,
            Shelf::Compounds => compound_id(id).ok_or("This is not the number of a small molecule. Search for its name instead.")?,
        };
        let hit = open(&self.seen).get(&(shelf, id.clone())).cloned();
        let mut chem = match shelf {
            Shelf::Entries => self.entry(&id, hit.as_ref(), stop, tell)?,
            Shelf::Compounds => self.shape(&id, hit.as_ref(), stop, tell)?,
        };
        if stop.load(Relaxed) {
            return Err(String::new());
        }
        chem.source = match shelf {
            Shelf::Entries => Source::Entry,
            Shelf::Compounds => Source::Compound,
        };
        if chem.id.trim().is_empty() {
            chem.id = id.clone();
        }
        // The files of small molecules have only the number, and no name.
        if chem.title.split_whitespace().last().is_none_or(|w| w == id) {
            let hit = match (hit, shelf) {
                (None, Shelf::Compounds) => match self.compounds("cid", &id, stop) {
                    Err(_) if stop.load(Relaxed) => return Err(String::new()),
                    // The shape is there, and good without its name.
                    other => other.unwrap_or_default().into_iter().next(),
                },
                (hit, _) => hit,
            };
            let title = hit.map(|h| h.title).unwrap_or(if chem.title.trim().is_empty() { id } else { chem.title.clone() });
            // The only thing in it is called the same.
            if let [one] = &mut chem.units[..] && one.shown == chem.title {
                one.shown = title.chars().take(90).collect();
            }
            chem.title = title;
        }
        Ok(chem)
    }

    fn entry(&self, id: &str, hit: Option<&Hit>, stop: &AtomicBool, tell: &dyn Fn(&str)) -> Result<Chem, String> {
        if let Some(n) = hit.and_then(|h| h.atoms).filter(|n| *n > MOST_ATOMS) {
            return Err(format!("{id} has {} atoms. EKCAD can use up to {}. Choose a smaller entry.", thousands(n), thousands(MOST_ATOMS)));
        }
        tell(&format!("Getting {id}"));
        let url = self.servers().files.replace("{id}", id);
        self.ask(&url, &ENTRY, stop, |b| { tell("Reading the molecule"); Chem::parse(b) }).map_err(|s| match s {
            Silence::Missing(_) => format!("There is no entry {id} in the Protein Data Bank. Check the letters, or search for a name."),
            s => said(s, &url),
        })
    }

    fn shape(&self, id: &str, hit: Option<&Hit>, stop: &AtomicBool, tell: &dyn Fn(&str)) -> Result<Chem, String> {
        tell(&format!("Getting {}", hit.map_or("the molecule", |h| &h.title)));
        let url = with(&format!("{}/compound/cid/{id}/SDF", self.servers().compounds.trim_end_matches('/')), &[("record_type", "3d")]);
        match self.ask(&url, &SHAPE, stop, |b| { tell("Reading the molecule"); Chem::parse(b) }) {
            // The same answer comes for a number that nothing has, and for a molecule without a shape.
            Err(Silence::Missing(_)) => {
                let known = match hit {
                    Some(h) => Some(h.clone()),
                    None => self.compounds("cid", id, stop)?.into_iter().next(),
                };
                match known {
                    Some(h) => Err(format!("PubChem knows {}, but not its shape in 3D. Large molecules, salts and metals often have none. Choose a similar one, or open a file instead.", h.title)),
                    None => Err(format!("PubChem has no molecule with the number {id}. Search for its name instead.")),
                }
            }
            other => other.map_err(|s| said(s, &url)),
        }
    }
}

/// What to say if there is no answer. Whoever stopped it knows.
fn said(s: Silence, url: &str) -> String {
    let host = host(url);
    match s {
        Silence::Stopped => String::new(),
        Silence::Missing(_) => format!("{host} has nothing like that."),
        Silence::Refused(_) => format!("{host} does not want to be asked by EKCAD now. Try again later, or open a file instead."),
        Silence::Busy => format!("{host} is busy. Try again in half a minute."),
        Silence::Away => format!("{host} cannot be reached, or is too slow. Are you online?"),
        Silence::TooLarge => format!("{host} sent more than fits. Choose a smaller molecule."),
        Silence::Status(300..=399) => format!("{host} points to another address, and EKCAD asks only the servers you agreed to. Try again later, or open a file instead."),
        Silence::Status(code) => format!("{host} answered with error {code}. Try again later, or open a file instead."),
        Silence::Network(e) => format!("The network could not be used: {e}"),
        Silence::Other(e) => e,
    }
}

fn with(base: &str, values: &[(&str, &str)]) -> String {
    let mut url = base.to_string();
    for (key, value) in values {
        url += &format!("{}{key}={}", if url.contains('?') { "&" } else { "?" }, escaped(value));
    }
    url
}

/// An entry's name as it is usually written, if the text is one: 1CRN, or the long
/// form pdb_00001crn. A long one that only wraps a short one becomes the short one.
fn entry_id(text: &str) -> Option<String> {
    let short = |t: &str| t.len() == 4 && t.as_bytes()[0].is_ascii_digit() && t.bytes().all(|b| b.is_ascii_alphanumeric());
    let text = text.trim();
    if short(text) {
        return Some(text.to_ascii_uppercase());
    }
    let text = text.to_ascii_lowercase();
    let rest = text.strip_prefix("pdb_").filter(|r| r.len() == 8 && r.bytes().all(|b| b.is_ascii_alphanumeric()))?;
    Some(rest.strip_prefix("0000").filter(|r| short(r)).map_or(text.clone(), |r| r.to_ascii_uppercase()))
}

fn compound_id(text: &str) -> Option<String> {
    text.trim().parse::<u32>().ok().filter(|n| *n > 0).map(|n| n.to_string())
}

fn thousands(n: usize) -> String {
    let digits = n.to_string();
    digits.bytes().enumerate().map(|(i, b)| if i > 0 && (digits.len() - i).is_multiple_of(3) { format!(",{}", b as char) } else { (b as char).to_string() }).collect()
}

/// One line that can be shown, whatever a server put in it.
fn line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !c.is_control()).take(300).collect()
}

const NO_LIST: &str = "It is not a list of molecules. Try again in a minute.";

fn found(bytes: &[u8]) -> Result<Vec<String>, String> {
    #[derive(Deserialize)]
    struct Answer {
        result_set: Vec<One>,
    }
    #[derive(Deserialize)]
    struct One {
        identifier: String,
    }
    let a: Answer = serde_json::from_slice(bytes).map_err(|_| NO_LIST)?;
    Ok(a.result_set.iter().filter_map(|o| entry_id(&o.identifier)).take(ROWS).collect())
}

fn about(bytes: &[u8]) -> Result<Vec<Hit>, String> {
    #[derive(Deserialize)]
    struct Answer {
        data: Data,
        errors: Option<serde_json::Value>,
    }
    #[derive(Deserialize)]
    struct Data {
        entries: Option<Vec<Option<Entry>>>,
    }
    #[derive(Deserialize)]
    struct Entry {
        rcsb_id: String,
        r#struct: Option<Title>,
        rcsb_entry_info: Option<Info>,
    }
    #[derive(Deserialize)]
    struct Title {
        title: Option<String>,
    }
    #[derive(Default, Deserialize)]
    struct Info {
        resolution_combined: Option<Vec<f64>>,
        deposited_atom_count: Option<usize>,
        experimental_method: Option<String>,
    }
    let a: Answer = serde_json::from_slice(bytes).map_err(|_| NO_LIST)?;
    if a.data.entries.is_none() && a.errors.is_some() {
        return Err(NO_LIST.into());
    }
    Ok(a.data.entries.unwrap_or_default().into_iter().flatten().filter_map(|e| {
        let id = entry_id(&e.rcsb_id)?;
        let info = e.rcsb_entry_info.unwrap_or_default();
        let method = info.experimental_method.map(|m| match m.as_str() {
            "X-ray" => "X-ray diffraction".into(),
            "EM" => "Electron microscopy".into(),
            "Neutron" => "Neutron diffraction".into(),
            _ => line(&m),
        });
        let fine = info.resolution_combined.and_then(|r| r.first().copied()).map(|r| format!("{} Å", (r * 100.0).round() / 100.0));
        let title = e.r#struct.and_then(|s| s.title).map(|t| line(&t)).filter(|t| !t.is_empty()).unwrap_or(id.clone());
        Some(Hit { shelf: Shelf::Entries, id, title, note: method.into_iter().chain(fine).collect::<Vec<_>>().join(", "), atoms: info.deposited_atom_count })
    }).collect())
}

fn properties(bytes: &[u8]) -> Result<Vec<Hit>, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Answer {
        property_table: Table,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Table {
        properties: Vec<Row>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Row {
        #[serde(rename = "CID")]
        cid: u32,
        title: Option<String>,
        molecular_formula: Option<String>,
    }
    let a: Answer = serde_json::from_slice(bytes).map_err(|_| NO_LIST)?;
    // The number 0 stands for nothing.
    Ok(a.property_table.properties.into_iter().filter(|r| r.cid > 0).take(ROWS).map(|r| {
        let title = r.title.map(|t| line(&t)).filter(|t| !t.is_empty()).unwrap_or(format!("Number {}", r.cid));
        Hit { shelf: Shelf::Compounds, id: r.cid.to_string(), title, note: line(&r.molecular_formula.unwrap_or_default()), atoms: None }
    }).collect())
}
