//! The molecule that is open: finding one or reading it from a file, which of
//! its parts are shown, and the settings of the model that is made of it.

use super::objects::ObjectEdit;
use super::*;
use crate::fetch::host;
use crate::library::{Hit, Library, Shelf};
use ekcad_core::chem::{Chem, Source};
use ekcad_core::design::{FileBytes, stamp};
use ekcad_core::molecule::{DATA, Facts, MAKER, MOST_BALLS, MOST_SPHERES, OFF, UnitRow, facts, first_look};
use ekcad_core::object::{Object, Value};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Larger files hold much more than a model can show.
const LARGEST: u64 = 200_000_000;
/// The longest name that a body gets on its own.
const LONGEST: usize = 40;
/// How many molecules are kept ready. Undo often goes back to the one before.
const READY: usize = 4;

pub(super) struct Molecules {
    /// Those that were open here, the newest last. Undo may take one away and bring it back.
    steps: Vec<StepId>,
    camera: Camera,
    pub follow: bool,
    found: Vec<Hit>,
    /// Nothing was found.
    nothing: bool,
    /// What is going on, and how to stop it.
    busy: Option<(u64, String, Arc<AtomicBool>)>,
    /// What came, until the design may change.
    ready: Option<Fresh>,
}
impl Drop for Molecules {
    fn drop(&mut self) {
        self.stop();
    }
}
impl Molecules {
    fn stop(&mut self) {
        self.ready = None;
        if let Some((_, _, stop)) = self.busy.take() {
            stop.store(true, Relaxed);
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum MoleculeEdit {
    /// Without a step, the next molecule makes a new model.
    Open { step: Option<StepId> },
    Close,
    /// The person knows which servers are asked.
    Agree,
    Search { shelf: Shelf, text: String },
    Get { shelf: Shelf, id: String },
    Cancel,
    File { path: PathBuf },
    /// Shows or leaves out a chain or a ligand.
    Unit { key: String, on: bool },
    /// Leaves out all the others.
    Only { key: String },
    /// Shows all of it.
    All,
    Style { action: ObjectEdit },
    Rename { name: String },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MoleculeState {
    pub step: Option<StepId>,
    pub name: String,
    pub style: Option<ObjectState>,
    pub facts: Arc<Facts>,
    pub found: Vec<Hit>,
    pub nothing: bool,
    pub busy: Option<String>,
    pub agreed: bool,
    /// The names of the servers that are asked: for files, for finding entries, for titles and for small molecules.
    pub servers: [String; 4],
    /// Where the open one is from, if that is known.
    pub source: Option<Shelf>,
}

/// A molecule that has just come, and the short form that the design keeps.
pub struct Fresh {
    chem: Chem,
    bytes: Vec<u8>,
}
impl Fresh {
    fn new(chem: Chem) -> Result<Self, String> {
        let bytes = chem.bytes();
        // It is the same from now on as when the design is opened again.
        Ok(Self { chem: Chem::read(&bytes)?, bytes })
    }
}

/// What a thread found out, on its way to the engine.
enum News {
    Busy(String),
    Hits(Result<Vec<Hit>, String>),
    Chem(Result<Fresh, String>),
}
#[derive(Clone)]
pub struct Told(u64, Arc<std::sync::Mutex<Option<News>>>);
impl std::fmt::Debug for Told {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Told")
    }
}

/// Molecules that were read, and what is known about them with certain settings.
/// Both would take too long to work out for every state. They belong to the bytes
/// themselves, as the stamp in a damaged design may be that of another molecule.
#[derive(Default)]
pub(super) struct Known {
    chems: Vec<(Bytes, Option<Arc<Chem>>)>,
    facts: Vec<(Bytes, Object, Arc<Facts>)>,
}
type Bytes = Arc<Vec<u8>>;

/// Whether an object belongs to this mode.
pub(super) fn is_ours(op: &Op) -> bool {
    matches!(op, Op::Object { object } if object.maker == MAKER)
}

/// The title, or as much of it as fits, or else its number.
fn name_of(chem: &Chem) -> String {
    let clean = |t: &str| t.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    let title = clean(&chem.title);
    if title.chars().count() <= LONGEST {
        return [title, clean(&chem.id), "Molecule".into()].into_iter().find(|n| !n.is_empty()).unwrap();
    }
    // Most titles begin with how it was found out, and what it is comes only then.
    let lower = title.to_ascii_lowercase();
    let after = lower.find("structure of ").filter(|i| *i < LONGEST).map_or(0, |i| i + "structure of ".len());
    let after = after + ["the ", "an ", "a "].iter().find(|w| after > 0 && lower[after..].starts_with(**w)).map_or(0, |w| w.len());
    let mut rest = title[after..].chars();
    let title: String = rest.next().into_iter().flat_map(char::to_uppercase).chain(rest).collect();
    if title.chars().count() <= LONGEST {
        return title;
    }
    let short: String = title.chars().take(LONGEST + 1).collect();
    // Whole words, unless there is only one very long one.
    let whole = short.rsplit_once(' ').map(|s| s.0).filter(|s| s.chars().count() > LONGEST / 3).map(String::from);
    let short = whole.unwrap_or_else(|| short.chars().take(LONGEST).collect());
    short.trim_end_matches([' ', ',', ';', ':', '-', '.']).into()
}

/// Whether the style that was chosen for one molecule is good for the next one, too.
/// Balls and sticks of a protein are a lump, and a small molecule has no ribbon.
fn suits(old: Option<&Chem>, chem: &Chem, object: &Object) -> bool {
    let style = |v: Option<&Value>| if let Some(Value::Text(t)) = v { t.clone() } else { String::new() };
    let first = |c: &Chem| style(first_look(c).get("style"));
    let on = |key: &str| object.values.get(key) == Some(&Value::On(true));
    let (now, best, before) = (style(object.values.get("style")), first(chem), old.map(first).unwrap_or_default());
    let count = |all: bool| chem.atoms.iter().filter(|a| all || a.element != 1).count();
    match now.as_str() {
        "surface" => best == now || before != now,
        "tube" | "ribbon" => best == "ribbon" && (!on("sides") || count(false) <= MOST_BALLS),
        // Somebody who wanted to see the atoms of one protein wants it of the next.
        _ => (best == "balls" || best == before) && count(on("hydrogens")) <= if now == "spheres" { MOST_SPHERES } else { MOST_BALLS },
    }
}

/// The setting that leaves out all units but these.
pub(super) fn leave_out(units: &[UnitRow], on: impl Fn(&UnitRow) -> bool) -> Result<Value, String> {
    if !units.iter().any(&on) {
        return Err("At least one part has to stay. Show another one first.".into());
    }
    let off = units.iter().filter(|u| !on(u)).map(|u| u.key.as_str()).collect::<Vec<_>>().join(",");
    if off.len() > 20_000 {
        return Err("These are too many parts to leave out one by one. Open a file that has only what you need.".into());
    }
    Ok(Value::Text(off))
}

impl Engine {
    fn molecule(&self) -> Option<(StepId, &Object)> {
        let steps = &self.molecules.as_ref()?.steps;
        let step = self.design.active().iter().filter(|s| s.alive()).rfind(|s| steps.contains(&s.id))?;
        if let Op::Object { object } = &step.op { Some((step.id, object)) } else { None }
    }
    pub(super) fn molecule_step(&self) -> Option<StepId> {
        self.molecule().map(|m| m.0)
    }

    pub(super) fn open_molecule(&mut self, step: Option<StepId>) {
        self.state.warning = None;
        if step.is_some_and(|id| !self.design.active().iter().any(|s| s.id == id && s.alive() && is_ours(&s.op))) {
            self.state.warning = Some("This molecule is turned off, or comes after the point the timeline is rolled back to.".into());
            return;
        }
        // What was found stays when one goes on with another molecule.
        let (camera, found) = self.molecules.as_mut().map_or((self.camera, vec![]), |m| (m.camera, std::mem::take(&mut m.found)));
        self.state.mode = Mode::Select;
        self.cut = None;
        self.drag = None;
        self.selection.clear();
        let shelves = self.shelves.clone();
        std::thread::spawn(move || shelves.tidy());
        self.molecules = Some(Molecules { steps: step.into_iter().collect(), camera, follow: true, found, nothing: false, busy: None, ready: None });
        self.fit();
    }

    pub(super) fn close_molecule(&mut self) {
        let step = self.molecule_step();
        if let Some(m) = self.molecules.take() {
            self.camera = m.camera;
            self.drag = None;
            self.selection = self.shown.bodies.iter().map(|b| b.id).filter(|id| Some(id.0) == step).collect();
        }
    }

    pub(super) fn molecule_made(&mut self) {
        if self.molecules.as_ref().is_some_and(|m| m.follow) && self.molecule_step().is_some() && self.drag.is_none() {
            self.fit_again();
        }
    }

    // ---- Getting one ----

    /// Does something slow on a thread. Only the newest of them is listened to.
    fn fetch_with(&mut self, says: &str, work: impl FnOnce(&Library, &AtomicBool, &dyn Fn(&str)) -> News + Send + 'static) {
        self.asks += 1;
        let (id, stop, shelves, myself) = (self.asks, Arc::new(AtomicBool::new(false)), self.shelves.clone(), self.myself.clone());
        let Some(m) = &mut self.molecules else { return };
        m.stop();
        m.busy = Some((id, says.into(), stop.clone()));
        std::thread::spawn(move || {
            let send = |n: News| _ = myself.send(Command::Molecular(Told(id, Arc::new(std::sync::Mutex::new(Some(n))))));
            let news = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&shelves, &stop, &|t| send(News::Busy(t.into())))));
            send(news.unwrap_or_else(|_| News::Chem(Err("This molecule could not be read.".into()))));
        });
    }

    pub(super) fn molecular(&mut self, Told(id, news): Told) {
        let Some(m) = self.molecules.as_mut().filter(|m| m.busy.as_ref().is_some_and(|b| b.0 == id)) else { return };
        let failed = match news.lock().unwrap().take() {
            None => return,
            Some(News::Busy(text)) => return m.busy.as_mut().unwrap().1 = text,
            Some(News::Chem(Ok(fresh))) => return m.ready = Some(fresh),
            Some(News::Hits(Ok(list))) => {
                (m.nothing, m.found) = (list.is_empty(), list);
                None
            }
            Some(News::Hits(Err(e)) | News::Chem(Err(e))) => Some(e),
        };
        m.busy = None;
        if let Some(e) = failed.filter(|e| !e.is_empty()) {
            self.state.warning = Some(e);
        }
    }

    /// The design must not change under somebody who is in the middle of something.
    pub(super) fn tick_molecule(&mut self) {
        if self.molecules.as_ref().is_none_or(|m| m.ready.is_none()) || self.drag.is_some() || self.holding || self.is_halfway() {
            return;
        }
        let fresh = self.molecules.as_mut().and_then(|m| (m.busy = None, m.ready.take()).1);
        fresh.into_iter().for_each(|f| self.put_chem(f));
    }

    /// Makes a model of it, or puts it in the place of the one that is open.
    fn put_chem(&mut self, Fresh { chem, bytes }: Fresh) {
        let (name, stamp, place) = (name_of(&chem), stamp(&bytes), self.plane);
        let old = self.molecule().map(|(step, o)| (step, o.clone()));
        let look = first_look(&chem);
        let mut new = old.as_ref().map(|o| o.1.clone()).unwrap_or_else(|| Object::new(MAKER).expect("it is in the list"));
        if old.is_none() {
            new.apply(&look);
        }
        let _ = new.set(DATA, Value::Picture { name: name.clone(), stamp });
        let _ = new.set(OFF, "".into());
        let before = old.as_ref().and_then(|o| self.chem_of(o.0));
        if old.is_some() && !suits(before.as_deref(), &chem, &new) {
            let of_look = |k: &str| new.maker().is_some_and(|m| m.settings.iter().any(|s| s.key == k && s.group == "Look"));
            let look = look.into_iter().filter(|(k, _)| of_look(k)).collect();
            new.apply(&look);
        }
        // A name that somebody typed stays.
        let was = old.as_ref().and_then(|o| if let Some(Value::Picture { name, .. }) = o.1.values.get(DATA) { Some(name.clone()) } else { None });
        let bytes = Arc::new(bytes);
        keep(&mut self.known.borrow_mut().chems, (bytes.clone(), Some(Arc::new(chem))));
        let mut made = 0;
        self.change(|d, s| {
            let step = old.map_or_else(|| d.add(Op::Object { object: new.clone() }, vec![Out { place, ..Default::default() }]), |o| o.0);
            if let Some(step) = d.step_mut(step) {
                step.op = Op::Object { object: new };
                step.file = Some(FileBytes(bytes));
                step.outs.iter_mut().filter(|o| o.name.is_empty() || Some(&o.name) == was.as_ref()).for_each(|o| o.name = name.clone());
            }
            d.fit_copies();
            s.clear();
            made = step;
        });
        if let Some(m) = &mut self.molecules {
            if !m.steps.contains(&made) {
                m.steps.push(made);
            }
            m.follow = true;
        }
    }

    // ---- Changing it ----

    pub(super) fn molecule_with(&mut self, action: MoleculeEdit, gesture: u64) {
        use MoleculeEdit as E;
        let step = self.molecule_step();
        match action {
            E::Open { step } => self.open_molecule(step),
            E::Close => self.close_molecule(),
            E::Agree => {
                if let Err(e) = self.shelves.agree() {
                    self.state.warning = Some(e);
                }
            }
            E::Search { shelf, text } => {
                self.state.warning = None;
                // What was found before does not belong to the new words.
                self.molecules.iter_mut().for_each(|m| {
                    m.nothing = false;
                    m.found.clear();
                });
                if !text.trim().is_empty() {
                    self.fetch_with("Searching", move |l, stop, _| News::Hits(l.find(shelf, text.trim(), stop)));
                } else if let Some(m) = &mut self.molecules {
                    m.stop();
                }
            }
            E::Get { shelf, id } => {
                self.state.warning = None;
                self.fetch_with("Getting the molecule", move |l, stop, tell| News::Chem(l.get(shelf, &id, stop, tell).and_then(Fresh::new)));
            }
            E::Cancel => self.molecules.iter_mut().for_each(|m| m.stop()),
            E::File { path } => {
                self.state.warning = None;
                self.fetch_with("Reading the file", move |_, _, _| News::Chem(from_file(&path).and_then(Fresh::new)));
            }
            E::Unit { key, on } => self.show_units(|u| if u.key == key { on } else { u.on }, Some(&key)),
            E::Only { key } => self.show_units(|u| u.key == key, Some(&key)),
            E::All => self.show_units(|_| true, None),
            E::Style { action } => {
                if let Some(step) = step {
                    self.set_object(step, action, gesture);
                }
            }
            E::Rename { name } => {
                let name: String = name.trim().chars().filter(|c| !c.is_control()).take(80).collect();
                if let Some(step) = step.filter(|_| !name.is_empty()) {
                    self.change(|d, _| {
                        if let Some(o) = d.out_mut(BodyId(step, 0)) {
                            o.name = name;
                        }
                    });
                }
            }
        }
    }

    /// Each of these is one step back. A key that is not there changes nothing.
    fn show_units(&mut self, on: impl Fn(&UnitRow) -> bool, key: Option<&str>) {
        let Some((step, object)) = self.molecule() else { return };
        let facts = self.facts_about(step, object);
        if facts.units.is_empty() || key.is_some_and(|k| !facts.units.iter().any(|u| u.key == k)) {
            return;
        }
        match leave_out(&facts.units, on) {
            Ok(value) => self.set_object(step, ObjectEdit::Set { key: OFF.into(), value }, 0),
            Err(e) => self.state.warning = Some(e),
        }
    }

    /// The same for keys that were written down, as another program does it.
    pub(super) fn tidy_units(&self, step: StepId, object: &mut Object) -> Result<(), String> {
        let units = self.facts_about(step, object).units.clone();
        let text = if let Some(Value::Text(t)) = object.values.get(OFF) { t.clone() } else { String::new() };
        let off: Vec<&str> = text.split(',').map(str::trim).filter(|k| !k.is_empty()).collect();
        if let Some(k) = off.iter().find(|k| !units.iter().any(|u| u.key == **k)) {
            return Err(format!("There is no part with the key {k}. get_details lists them."));
        }
        if units.is_empty() {
            return Ok(());
        }
        object.set(OFF, leave_out(&units, |u| !off.contains(&u.key.as_str()))?)
    }

    // ---- What is known about it ----

    fn chem_of(&self, step: StepId) -> Option<Arc<Chem>> {
        let bytes = &self.design.step(step)?.file.as_ref()?.0;
        let mut known = self.known.borrow_mut();
        if let Some(c) = known.chems.iter().find(|c| Arc::ptr_eq(&c.0, bytes)) {
            return c.1.clone();
        }
        // Files from others may hold anything.
        let read = std::panic::catch_unwind(|| Chem::read(bytes).ok().map(Arc::new)).unwrap_or_default();
        keep(&mut known.chems, (bytes.clone(), read.clone()));
        read
    }

    /// Works whether or not its mode is open. Empty if the molecule is damaged.
    pub(super) fn facts_about(&self, step: StepId, object: &Object) -> Arc<Facts> {
        let Some(bytes) = self.design.step(step).and_then(|s| s.file.as_ref()).map(|f| f.0.clone()) else { return Arc::default() };
        if let Some(f) = self.known.borrow().facts.iter().find(|f| Arc::ptr_eq(&f.0, &bytes) && f.1 == *object) {
            return f.2.clone();
        }
        let new = Arc::new(self.chem_of(step).map_or_else(Facts::default, |c| facts(&c, object)));
        keep(&mut self.known.borrow_mut().facts, (bytes, object.clone(), new.clone()));
        new
    }

    /// For somebody who cannot see the panel.
    pub(super) fn molecule_text(&self, step: StepId, object: &Object) -> String {
        const MOST: usize = 100;
        let facts = self.facts_about(step, object);
        let mut out: String = facts.rows.iter().map(|(name, value)| format!("{name}: {value}\n")).collect();
        out += "Its parts. Their keys, with commas, go into off to leave them out:\n";
        for u in facts.units.iter().take(MOST) {
            out += &format!("  {}: {}, {} atoms, {}\n", u.key, u.shown, u.atoms, if u.on { "shown" } else { "left out" });
        }
        if facts.units.len() > MOST {
            out += &format!("  and {} more\n", facts.units.len() - MOST);
        }
        facts.credits.iter().for_each(|c| out += &format!("{c}\n"));
        out + "Only the person can choose another molecule, in the Molecule mode.\n"
    }

    pub(super) fn molecule_state(&self) -> Option<MoleculeState> {
        let m = self.molecules.as_ref()?;
        let open = self.molecule();
        let servers = self.shelves.servers();
        Some(MoleculeState {
            step: open.map(|o| o.0),
            name: open.map_or(String::new(), |o| body_name(&self.design, BodyId(o.0, 0))),
            style: open.map(|(step, object)| self.object_state(step, object)),
            facts: open.map_or_else(Arc::default, |(step, object)| self.facts_about(step, object)),
            found: m.found.clone(),
            nothing: m.nothing,
            busy: m.busy.as_ref().map(|b| b.1.clone()),
            agreed: self.shelves.agreed(),
            servers: [&servers.files, &servers.search, &servers.about, &servers.compounds].map(|url| host(url).to_string()),
            source: open.and_then(|(step, _)| self.chem_of(step)).and_then(|c| match c.source {
                Source::Entry => Some(Shelf::Entries),
                Source::Compound => Some(Shelf::Compounds),
                Source::File => None,
            }),
        })
    }
}

/// Puts something last, and lets go of the first if there are too many.
fn keep<T>(list: &mut Vec<T>, new: T) {
    if list.len() >= READY {
        list.remove(0);
    }
    list.push(new);
}
pub(super) type Shared = RefCell<Known>;

fn from_file(path: &Path) -> Result<Chem, String> {
    let bytes = ekcad_core::file::read_plain(path, LARGEST)?;
    let mut chem = Chem::parse(&bytes).map_err(|e| format!("{} could not be opened. {e}", file_name(path)))?;
    // Without a title in it, the name of the file tells more.
    let nameless = |t: &str| t.is_empty() || t == "Molecule";
    if nameless(&chem.title) && chem.id.is_empty() {
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        chem.units.iter_mut().filter(|u| nameless(&u.shown)).for_each(|u| u.shown = name.clone());
        chem.title = name;
    }
    Ok(chem)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bodies_get_short_names() {
        let name = |title: &str, id: &str| name_of(&Chem { title: title.into(), id: id.into(), ..Default::default() });
        assert_eq!(name("  Caffeine\n", "2519"), "Caffeine");
        assert_eq!((name("", "1ABC").as_str(), name("", "").as_str()), ("1ABC", "Molecule"));
        assert_eq!(name("Crystal structure of crambin", ""), "Crystal structure of crambin");
        assert_eq!(name("The crystal structure of a human deoxyhaemoglobin at 1.74 angstroms resolution", ""), "Human deoxyhaemoglobin at 1.74 angstroms");
        assert_eq!(name("Structure of a B-DNA dodecamer. Conformation and dynamics", ""), "B-DNA dodecamer. Conformation and");
        assert_eq!(name(&"ä".repeat(90), "").chars().count(), LONGEST);
        assert_eq!(name(&format!("Crystal structure of {}", "ß".repeat(60)), "").chars().count(), LONGEST);
    }
}
