//! The SCAD file that is open: its settings on the right, its code beside the
//! 3D view. The shape is made by OpenSCAD in the background. While a folder is
//! on this Mac, the files in it are the true ones, and the design keeps a copy.

use super::*;
use crate::runner::{Ask, Found, News, Ran, Run, Runner, is_at, libraries, path_of};
use ekcad_core::design::{FileBytes, Step, stamp};
use ekcad_core::scad::{Field, LIBRARY, Message, STARTER, Script, Val, lines_as, plain_lines, ups, write_values};
use ekcad_core::system;
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::path::Path;

/// Folders with more than this are not looked through to the end.
const MOST_ENTRIES: usize = 5000;
/// Longer texts are not shown.
const LONGEST_TEXT: usize = 3_000_000;
const PLAIN: &str = "This SCAD file is turned off, or comes after the point the timeline is rolled back to.";

pub(super) struct Scripting {
    /// None until a file is chosen. It is kept when undo takes it away.
    step: Option<StepId>,
    camera: Camera,
    pub follow: bool,
    /// A folder whose main file is still to be chosen.
    chosen: Option<PathBuf>,
    /// The SCAD files in the folder.
    mains: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ScadEdit {
    /// Without a step, the next file makes a new one.
    Open { step: Option<StepId> },
    Close,
    /// A folder, or a file in the folder it needs.
    Choose { path: PathBuf, new: bool },
    /// The file of the folder that is run.
    Main { file: String },
    /// A new file that is only in the design.
    Starter,
    Set { key: String, value: Val },
    /// Back to what the file says. Without a key, all of them.
    Reset { key: Option<String> },
    /// Puts the settings into the text of the file.
    Write,
    /// Texts of files. Whether it worked is told together with the ticket.
    Save { files: Vec<Typed>, ticket: u64 },
    /// Runs it again, also if nothing has changed.
    Run,
    /// The folder or the files of the design may be run.
    Allow,
    /// Uses the folder of this Mac that is called as the one of the design.
    Link,
    /// Puts files that are only in the design into a new folder.
    Extract { path: PathBuf },
    /// Looks for OpenSCAD again.
    Find,
    /// Opens the page with the newest OpenSCAD.
    Get,
}

/// A changed text, and what the file was when the change began.
#[derive(Clone, Debug, Deserialize)]
pub struct Typed {
    pub file: String,
    pub text: String,
    pub base: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScadState {
    pub step: Option<StepId>,
    pub name: String,
    /// The folder. None if the files are only in the design.
    pub folder: Option<String>,
    /// Where the folder was, if it is not on this Mac.
    pub lost: Option<String>,
    /// There is a folder like that, but with something else in it.
    pub other: bool,
    pub main: String,
    pub mains: Vec<String>,
    /// The folder is chosen, but not the file.
    pub choosing: bool,
    pub files: Vec<ScadFile>,
    pub settings: Vec<ScadSetting>,
    /// The settings are those of the text as it is now.
    pub read: bool,
    pub messages: Vec<Message>,
    pub running: bool,
    pub stopped: bool,
    /// The shape is from before the last changes.
    pub stale: bool,
    pub failed: Option<String>,
    /// How long the last run took.
    pub seconds: f32,
    /// It may not run until the user says so.
    pub ask: bool,
    /// Only this file of the folder is asked for, as the folder holds all kinds of things.
    pub alone: bool,
    /// The question is about libraries that came with the design.
    pub brings: bool,
    /// What is wrong with OpenSCAD, if anything.
    pub openscad: Option<String>,
    pub version: Option<String>,
    /// The last texts that were to be saved, and whether they are.
    pub saved: (u64, bool),
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScadFile {
    pub name: String,
    /// Different for every text. In letters, as the interface cannot count that far.
    pub stamp: String,
    pub library: bool,
    /// Whether it can be shown as text.
    pub text: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScadSetting {
    #[serde(flatten)]
    pub field: Field,
    pub value: Val,
}

/// The files of the open script.
#[derive(Clone, Default)]
pub struct Code(Vec<(String, u64, FileBytes)>);
impl PartialEq for Code {
    fn eq(&self, o: &Self) -> bool {
        self.0.len() == o.0.len() && self.0.iter().zip(&o.0).all(|(a, b)| a.0 == b.0 && a.1 == b.1)
    }
}
impl std::fmt::Debug for Code {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Code({} files)", self.0.len())
    }
}
impl Code {
    /// The text of a file and its stamp.
    pub fn read(&self, file: &str) -> Option<(String, String)> {
        let (_, stamp, bytes) = self.0.iter().find(|f| f.0 == file)?;
        Some((plain_lines(&String::from_utf8_lossy(&bytes.0)), letters(*stamp)))
    }
}

fn letters(stamp: u64) -> String {
    format!("{stamp:x}")
}

/// News on its way to the engine.
#[derive(Clone)]
pub struct Told(Arc<std::sync::Mutex<Option<News>>>);
impl Told {
    pub(super) fn new(news: News) -> Self {
        Self(Arc::new(std::sync::Mutex::new(Some(news))))
    }
}
impl std::fmt::Debug for Told {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Told")
    }
}

/// What is kept on this Mac about SCAD files.
#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Trust {
    /// Folders that may be run, and single files in folders for everything.
    folders: Vec<PathBuf>,
    /// Files of designs that may be run, by what is in them.
    files: Vec<String>,
    /// Connections to folders that were made on this Mac.
    links: Vec<u64>,
    /// Another OpenSCAD than the one that is installed.
    openscad: Option<PathBuf>,
}

/// What happened to a script since the design was opened.
#[derive(Default)]
struct Session {
    /// What was run last, whether it worked or not.
    tried: Option<u64>,
    running: Option<u64>,
    /// Run it even if nothing has changed.
    again: bool,
    stopped: bool,
    failed: Option<String>,
    log: Vec<Message>,
    missing: Vec<PathBuf>,
    /// Files that it uses, but that were taken away.
    gone: Vec<PathBuf>,
    seconds: f32,
}

/// What a result took the place of, if nobody asked for it just now.
struct Before {
    rev: u64,
    step: StepId,
    file: Option<FileBytes>,
    mesh: u64,
    made: u64,
}

/// The files themselves are held, so that nothing else can be taken for them.
struct Sum {
    main: String,
    files: Vec<(String, FileBytes)>,
    sum: String,
}

pub(super) struct Scripts {
    runner: Runner,
    sessions: HashMap<StepId, Session>,
    found: Option<Result<Found, String>>,
    /// Came at a moment when the design must not change.
    news: Vec<News>,
    watched: Vec<(PathBuf, u64)>,
    trust: Trust,
    file: PathBuf,
    asked: Option<Instant>,
    main: String,
    saved: (u64, bool),
    before: Vec<Before>,
    /// What the files of a step are, for those that were looked at.
    digests: RefCell<HashMap<(StepId, bool), Sum>>,
}

impl Scripts {
    pub fn start(folder: &Path, tell: impl Fn(News) + Send + 'static) -> Self {
        let file = folder.join("SCAD.json");
        let trust: Trust = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let runner = Runner::start(trust.openscad.clone(), tell);
        Self { runner, sessions: HashMap::new(), found: None, news: vec![], watched: vec![], trust, file, asked: None, main: String::new(), saved: (0, true), before: vec![], digests: RefCell::default() }
    }
    pub fn stop(&mut self) {
        self.runner.ask(Ask::Stop);
        for s in self.sessions.values_mut().filter(|s| s.running.is_some()) {
            (s.running, s.stopped) = (None, true);
        }
    }
    pub fn quit(&self) {
        self.runner.quit();
    }
    /// Another design is open now.
    pub fn forget(&mut self) {
        if self.sessions.values().any(|s| s.running.is_some()) {
            self.runner.ask(Ask::Stop);
        }
        self.sessions.clear();
        self.news.clear();
        self.before.clear();
        self.digests.borrow_mut().clear();
    }
    pub fn is_running(&self) -> bool {
        self.sessions.values().any(|s| s.running.is_some())
    }
    pub fn busy(&self) -> Option<String> {
        self.is_running().then(|| format!("Running {}", self.main))
    }
    /// What to say at the step in the timeline.
    pub fn problem(&self, step: &Step) -> Option<String> {
        let (script, key) = (step.script()?, step.script()?.key());
        let session = self.sessions.get(&step.id).filter(|s| s.tried == Some(key));
        if let Some(failed) = session.and_then(|s| s.failed.as_ref()) {
            return Some(if failed.ends_with('.') { failed.clone() } else { format!("{failed}.") });
        }
        let old = script.mesh != 0 && script.made != key && !self.is_running();
        old.then(|| "Its settings or its code have changed since this shape was made.".into())
    }
    fn libraries(&self) -> Vec<PathBuf> {
        libraries(self.found.as_ref().and_then(|f| f.as_ref().ok()).map(|f| f.program.as_path()))
    }
    fn save_trust(&mut self) {
        let extra = self.trust.files.len().saturating_sub(1000);
        self.trust.files.drain(..extra);
        let _ = serde_json::to_vec_pretty(&self.trust).map(|t| std::fs::write(&self.file, t));
    }
    /// The folder of the script, if it is on this Mac and known to be the same.
    fn linked(&self, s: &Script) -> Option<PathBuf> {
        folder_of(s).filter(|_| self.trust.links.contains(&s.link))
    }
    fn new_link(&mut self) -> u64 {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let link = stamp(format!("{now} {} {}", std::process::id(), self.trust.links.len()).as_bytes()).max(1);
        self.trust.links.push(link);
        self.save_trust();
        link
    }
    /// Stands for the files of a design together, or only for the libraries it
    /// brings. Nobody can make other files that have the same.
    fn digest(&self, step: &Step, script: &Script, only_libraries: bool) -> String {
        let files = || step.kept_files().filter(|f| !only_libraries || f.0.starts_with(LIBRARY));
        let main = if only_libraries { "" } else { script.main.as_str() };
        let mut known = self.digests.borrow_mut();
        let same = |d: &&Sum| d.main == main && files().count() == d.files.len() && files().zip(&d.files).all(|(a, b)| a.0 == b.0 && Arc::ptr_eq(&a.1.0, &b.1.0));
        if let Some(d) = known.get(&(step.id, only_libraries)).filter(same) {
            return d.sum.clone();
        }
        let mut all: Vec<_> = files().collect();
        all.sort_by_key(|f| f.0);
        let mut sum = Sha256::new();
        for part in std::iter::once(main.as_bytes()).chain(all.iter().flat_map(|(n, b)| [n.as_bytes(), &b.0])) {
            sum.update((part.len() as u64).to_le_bytes());
            sum.update(part);
        }
        let sum: String = sum.finalize().iter().map(|b| format!("{b:02x}")).collect();
        let files = files().map(|(n, b)| (n.to_string(), b.clone())).collect();
        known.insert((step.id, only_libraries), Sum { main: main.into(), files, sum: sum.clone() });
        sum
    }
    /// Whether the folder may be run, or the files of the design where there is none.
    fn may_run_files(&self, step: &Step) -> bool {
        let Some(script) = step.script() else { return false };
        match self.linked(script) {
            Some(root) => self.trust.folders.contains(&asked_for(&root, script)),
            None => self.trust.files.contains(&self.digest(step, script, false)),
        }
    }
    /// Whether libraries that came with the design may be used beside a folder.
    fn may_use_libraries(&self, step: &Step) -> bool {
        step.script().is_some_and(|s| self.trust.files.contains(&self.digest(step, s, true)))
    }
    /// A folder is on this Mac, but a library it needs is only in the design.
    fn brings_libraries(&self, step: &Step) -> bool {
        // Before OpenSCAD is found nothing runs, and its own libraries are not known.
        if !matches!(self.found, Some(Ok(_))) || step.script().is_none_or(|s| self.linked(s).is_none()) {
            return false;
        }
        let libs = self.libraries();
        step.kept_files().any(|f| f.0.starts_with(LIBRARY) && path_of(f.0, Path::new("/"), &libs).is_none())
    }
    fn may_run(&self, step: &Step) -> bool {
        self.may_run_files(step) && (!self.brings_libraries(step) || self.may_use_libraries(step))
    }
    fn allow(&mut self, step: &Step) {
        let Some(script) = step.script() else { return };
        if self.may_run(step) {
            return;
        }
        if !self.may_run_files(step) {
            match self.linked(script) {
                Some(root) => self.trust.folders.push(asked_for(&root, script)),
                None => self.trust.files.push(self.digest(step, script, false)),
            }
        }
        if self.brings_libraries(step) && !self.may_use_libraries(step) {
            self.trust.files.push(self.digest(step, script, true));
        }
        self.save_trust();
    }
}

/// Whether a folder is for everything, so that a yes for all of it would be too much.
fn is_broad(root: &Path) -> bool {
    // A folder can be told as itself or as what a link leads to.
    let known = system::broad_folders().iter().any(|f| root == f || system::real(f).is_ok_and(|r| root == r));
    known || root.components().count() < if cfg!(windows) { 4 } else { 3 } || root.parent() == Some(Path::new("/Volumes")) || root == Path::new("/private/tmp")
}

/// What a yes is for: the folder, or only the file in it.
fn asked_for(root: &Path, s: &Script) -> PathBuf {
    if is_broad(root) { root.join(&s.main) } else { root.into() }
}

/// The folder with this name on this Mac, if it has the main file.
fn folder_of(s: &Script) -> Option<PathBuf> {
    let root = s.root.as_ref()?;
    let root = match root.strip_prefix("~/") {
        Some(rest) => std::env::home_dir()?.join(rest),
        None => PathBuf::from(root),
    };
    let root = system::real(&root).ok()?;
    (ups(&s.main) == Some(0) && root.join(&s.main).is_file()).then_some(root)
}

/// Writes a text so that the old one stays whole until the new one is.
fn write_text(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    // A link stays one, and what it leads to is changed.
    let path = system::real(path).unwrap_or(path.into());
    let old = std::fs::metadata(&path).map(|m| m.permissions()).ok();
    if old.as_ref().is_some_and(|p| p.readonly()) {
        return Err(std::io::Error::other("it is locked"));
    }
    let name = format!(".{}.ekcad-{}", path.file_name().unwrap_or_default().to_string_lossy(), std::process::id());
    let new = path.with_file_name(name);
    let Ok(mut file) = std::fs::File::create(&new) else {
        // The folder takes no new files.
        return std::fs::write(&path, bytes);
    };
    let result = std::io::Write::write_all(&mut file, bytes)
        .and_then(|()| old.map_or(Ok(()), |p| std::fs::set_permissions(&new, p)))
        .and_then(|()| file.sync_all())
        .and_then(|()| std::fs::rename(&new, &path));
    if result.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    result
}

/// A folder as it is kept, without the name of the user.
fn shorten(path: &Path) -> String {
    let home = std::env::home_dir().and_then(|h| system::real(&h).ok());
    let short = match home.and_then(|h| path.strip_prefix(h).ok().map(Path::to_path_buf)) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    };
    // Windows understands both, and a design can come to a Mac.
    if cfg!(windows) { short.replace('\\', "/") } else { short }
}

/// All SCAD files in a folder, those at the top first.
fn scad_files(root: &Path) -> Vec<String> {
    let (mut out, mut left) = (Vec::new(), MOST_ENTRIES);
    let mut open = std::collections::VecDeque::from([(root.to_path_buf(), String::new(), 0)]);
    while let Some((dir, name, depth)) = open.pop_front() {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if left == 0 {
                break;
            }
            left -= 1;
            let own = e.file_name().to_string_lossy().into_owned();
            let Ok(kind) = e.path().metadata() else { continue };
            if own.starts_with('.') || own == "node_modules" {
                continue;
            }
            let link = e.file_type().is_ok_and(|t| t.is_symlink());
            if kind.is_dir() && !link && depth < 8 {
                open.push_back((e.path(), format!("{name}{own}/"), depth + 1));
            } else if kind.is_file() && own.to_lowercase().ends_with(".scad") {
                out.push(format!("{name}{own}"));
            }
        }
    }
    out.sort_by_key(|n| (n.matches('/').count(), n.to_lowercase()));
    out
}

fn is_text(b: &[u8]) -> bool {
    b.len() < LONGEST_TEXT && !b.contains(&0) && std::str::from_utf8(b).is_ok()
}

fn main_stamp(s: &Script) -> Option<u64> {
    s.files.iter().find(|f| f.path == s.main).map(|f| f.stamp)
}

fn not_text(file: &str) -> String {
    format!("{file} is not saved as UTF-8 text, so it cannot be changed here without damage.")
}

impl Engine {
    fn script(&self) -> Option<(&Step, &Script)> {
        let step = self.scripting.as_ref()?.step?;
        let step = self.design.active().iter().find(|s| s.id == step && s.alive())?;
        Some((step, step.script()?))
    }
    pub(super) fn scad_step(&self) -> Option<StepId> {
        self.script().map(|s| s.0.id)
    }

    pub(super) fn open_scad(&mut self, step: Option<StepId>) {
        self.state.warning = None;
        if step.is_some_and(|id| !self.design.active().iter().any(|s| s.id == id && s.alive() && s.script().is_some())) {
            self.state.warning = Some(PLAIN.into());
            return;
        }
        let camera = self.scripting.as_ref().map_or(self.camera, |s| s.camera);
        self.state.mode = Mode::Select;
        self.cut = None;
        self.drag = None;
        self.selection.clear();
        self.scripting = Some(Scripting { step, camera, follow: true, chosen: None, mains: vec![] });
        self.list_mains();
        if let Some(step) = step {
            // What stood in the way before may be gone now.
            let s = self.scripts.sessions.entry(step).or_default();
            if s.running.is_none() {
                (s.tried, s.stopped) = (None, false);
            }
            self.fit();
        }
        self.find_openscad(true);
    }

    pub(super) fn close_scad(&mut self) {
        let step = self.scad_step();
        if let Some(s) = self.scripting.take() {
            self.camera = s.camera;
            self.drag = None;
            self.selection = self.shown.bodies.iter().map(|b| b.id).filter(|id| Some(id.0) == step).collect();
        }
    }

    fn find_openscad(&mut self, far: bool) {
        self.scripts.asked = Some(Instant::now());
        self.scripts.runner.ask(Ask::Find { far });
    }

    fn list_mains(&mut self) {
        let root = self.scripting.as_ref().and_then(|s| s.chosen.clone()).or_else(|| self.scripts.linked(self.script()?.1));
        let mains = root.map_or(vec![], |r| scad_files(&r));
        self.scripting.iter_mut().for_each(|s| s.mains = mains.clone());
    }

    /// The shape was rebuilt.
    pub(super) fn scad_made(&mut self) {
        if self.scripting.as_ref().is_some_and(|k| k.follow) && self.script().is_some() && self.drag.is_none() {
            self.fit();
        }
    }

    // ---- Running ----

    pub(super) fn told_scad(&mut self, told: Told) {
        let news = told.0.lock().unwrap().take();
        match news {
            // This does not change the design, so it need not wait.
            Some(News::Found(f)) => {
                if f.is_ok() {
                    self.scripts.sessions.values_mut().filter(|s| s.running.is_none() && !s.stopped).for_each(|s| s.tried = None);
                }
                self.scripts.found = Some(f);
            }
            // The last word about a design that is not open any more.
            Some(News::Ran(r)) if r.family != self.family => {}
            Some(News::Ran(r)) => {
                if let Some(s) = self.scripts.sessions.get_mut(&r.step).filter(|s| s.running == Some(r.key)) {
                    s.running = None;
                }
                self.scripts.news.push(News::Ran(r));
            }
            news => self.scripts.news.extend(news),
        }
    }

    /// The user stopped the rebuild after a new result. Then the old one stays.
    /// Tells whether that was it.
    pub(super) fn keep_old_scad(&mut self, rev: u64) -> bool {
        let mut any = false;
        for old in std::mem::take(&mut self.scripts.before).into_iter().filter(|b| b.rev == rev) {
            let Some(step) = self.design.step_mut(old.step).filter(|s| s.script().is_some()) else { continue };
            step.file = old.file;
            let Some(script) = step.script_mut() else { continue };
            (script.mesh, script.made) = (old.mesh, old.made);
            let key = script.key();
            if let Some(s) = self.scripts.sessions.get_mut(&old.step) {
                (s.tried, s.again, s.stopped) = (Some(key), false, true);
            }
            any = true;
        }
        if any {
            self.touch();
        }
        any
    }

    /// An earlier or later design is there again. Its shapes can be from
    /// before a run that is known here, so that run has to be made again.
    pub(super) fn scad_stepped(&mut self) {
        let over = self.scripts.sessions.values_mut().filter(|s| s.running.is_none() && s.failed.is_none() && !s.stopped);
        over.for_each(|s| s.tried = None);
    }

    /// Changes a step in a way that is part of what was done before, so that it
    /// is undone together with it.
    fn quietly(&mut self, step: StepId, edit: impl FnOnce(&mut Step)) {
        let same_gesture = self.gesture.1 == self.rev;
        let Some(s) = self.design.step_mut(step) else { return };
        let was = s.op.clone();
        let old = s.script().map(|k| Before { rev: 0, step, file: s.file.clone(), mesh: k.mesh, made: k.made });
        edit(s);
        if s.op == was {
            return;
        }
        // What an unfinished rebuild was to show was never seen, so the shape
        // from before it is the one to go back to.
        let unseen = self.shown_rev != self.rev;
        let mut before = std::mem::take(&mut self.scripts.before);
        before.retain(|b| unseen && b.rev == self.rev);
        let new_shape = old.filter(|o| s.script().is_some_and(|k| k.mesh != o.mesh));
        let warning = self.state.warning.clone();
        self.touch();
        self.state.warning = warning;
        if same_gesture {
            self.gesture.1 = self.rev;
        }
        let rev = self.rev;
        let known = before.iter().any(|b| b.step == step);
        before.extend(new_shape.filter(|_| !same_gesture && !known));
        before.iter_mut().for_each(|b| b.rev = rev);
        self.scripts.before = before;
    }

    /// Every SCAD file of the design is looked after, whether it was opened or not.
    fn know_scripts(&mut self) {
        let new: Vec<StepId> = self.design.active().iter().filter(|s| s.alive() && s.script().is_some() && !self.scripts.sessions.contains_key(&s.id)).map(|s| s.id).collect();
        for id in new {
            self.scripts.sessions.insert(id, Session::default());
            let Some(step) = self.design.step(id) else { continue };
            let Some(script) = step.script().filter(|s| s.link != 0 && !self.scripts.trust.links.contains(&s.link)) else { continue };
            // From another Mac, but the same files are here as well.
            // Names from a design can lead to things that have no end, so only
            // files of the right length are read.
            let long = |p: &PathBuf, b: &FileBytes| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() == b.0.len() as u64);
            let same = |root: PathBuf| step.kept_files().filter(|f| !f.0.starts_with(LIBRARY)).all(|(n, b)| path_of(n, &root, &[]).filter(|p| long(p, b)).and_then(|p| std::fs::read(p).ok()).is_some_and(|d| d == **b.0));
            if folder_of(script).is_some_and(same) {
                let link = script.link;
                self.scripts.trust.links.push(link);
                self.scripts.save_trust();
            }
        }
        let allowed = || self.design.active().iter().any(|s| s.alive() && self.scripts.may_run_files(s));
        if self.scripts.asked.is_none() && !self.scripts.sessions.is_empty() && allowed() {
            self.find_openscad(true);
        }
    }

    /// Takes in what happened, and runs what has to be run.
    pub(super) fn tick_scad(&mut self) {
        self.know_scripts();
        // The design must not change under somebody who is working on a copy of it.
        let free = self.drag.is_none() && self.live.is_none() && self.open.is_none() && self.sketching.is_none() && !self.holding && !self.is_halfway();
        if free {
            for news in std::mem::take(&mut self.scripts.news) {
                match news {
                    News::Found(_) => {}
                    News::Ran(r) => self.ran(*r),
                    News::Changed { path, bytes } => self.file_changed(&path, bytes),
                }
            }
        }
        // It may be installed any moment.
        let missing = matches!(self.scripts.found, Some(Err(_)));
        if missing && self.scripting.is_some() && self.scripts.asked.is_none_or(|a| a.elapsed() > Duration::from_secs(4)) {
            self.find_openscad(false);
        }
        let mut watch: Vec<(PathBuf, u64)> = Vec::new();
        let libs = self.scripts.libraries();
        let steps: Vec<StepId> = self.scripts.sessions.keys().copied().collect();
        for id in steps {
            let Some(step) = self.design.active().iter().find(|s| s.id == id && s.alive() && s.script().is_some()) else {
                // It was removed or turned off. If it comes back, it runs again.
                let s = self.scripts.sessions.get_mut(&id).expect("it is one of them");
                s.tried = None;
                if s.running.take().is_some() {
                    self.scripts.runner.ask(Ask::Drop(id));
                }
                continue;
            };
            let Some(script) = step.script() else { continue };
            if !self.scripts.may_run(step) {
                continue;
            }
            let root = self.scripts.linked(script);
            let s = &self.scripts.sessions[&id];
            let absent = |p: &PathBuf| s.missing.contains(p) || s.gone.contains(p);
            if let Some(root) = &root {
                watch.extend(script.files.iter().filter_map(|f| Some((path_of(&f.path, root, &libs)?, f.stamp))).filter(|w| !absent(&w.0)));
            }
            watch.extend(s.missing.iter().chain(&s.gone).map(|p| (p.clone(), 0)));
            let key = script.key();
            if key == script.made && !s.again && s.running.is_some_and(|r| r != key) {
                // Back to what there is a shape for already.
                self.scripts.runner.ask(Ask::Drop(id));
                let s = self.scripts.sessions.get_mut(&id).expect("it was found above");
                (s.running, s.tried) = (None, None);
                continue;
            }
            let wanted = s.again || key != script.made && s.tried != Some(key) && s.running != Some(key);
            if !wanted || !matches!(self.scripts.found, Some(Ok(_))) || !free {
                continue;
            }
            let called = script.root.as_deref().and_then(|r| r.rsplit('/').next()).unwrap_or("files").to_string();
            let run = Run {
                family: self.family,
                step: id,
                own_libraries: root.is_none() || self.scripts.may_use_libraries(step),
                key,
                main: script.main.clone(),
                root,
                called,
                files: step.kept_files().map(|(n, b)| (n.to_string(), b.clone())).collect(),
                set: script.parameter_set(),
                fields_of: script.fields_of,
            };
            self.scripts.main = script.main.clone();
            let s = self.scripts.sessions.get_mut(&id).expect("it was found above");
            (s.tried, s.running, s.again, s.stopped) = (Some(key), Some(key), false, false);
            self.scripts.runner.ask(Ask::Run(Box::new(run)));
        }
        watch.sort();
        watch.dedup();
        if watch != self.scripts.watched {
            self.scripts.watched = watch.clone();
            self.scripts.runner.ask(Ask::Watch(watch));
        }
    }

    fn ran(&mut self, r: Ran) {
        let Some(s) = self.scripts.sessions.get_mut(&r.step) else { return };
        if r.stopped {
            s.stopped = s.running.is_none();
            return;
        }
        // Whatever is not taken over has to be run again.
        let script = self.design.step(r.step).and_then(|s| s.script()).filter(|s| s.main == r.main);
        let Some(script) = script.cloned() else {
            s.tried = s.tried.filter(|t| *t != r.key);
            return;
        };
        let root = self.scripts.linked(&script);
        let from_folder = root.is_some();
        let allowed = self.design.step(r.step).is_some_and(|s| self.scripts.may_run(s));
        // Whether this is about what the step is now, and not about an earlier value.
        let current = script.key() == r.key;
        let s = self.scripts.sessions.get_mut(&r.step).expect("it was found above");
        (s.log, s.missing, s.seconds, s.failed) = (r.log, r.missing, r.seconds, r.failed);
        s.gone.retain(|p| !p.is_file());
        let worked = r.mesh.is_some();
        if let Some(root) = &root {
            // It is used, but it is not there just now.
            let lost = script.files.iter().filter(|o| !o.path.starts_with(LIBRARY) && r.files.iter().all(|n| n.0 != o.path));
            s.missing.extend(lost.filter_map(|o| path_of(&o.path, root, &[])).filter(|p| !p.is_file()));
        }
        s.missing.sort();
        s.missing.dedup();
        let (files, fields, mesh, set, late) = (r.files, r.fields, r.mesh, r.set, r.late);
        self.quietly(r.step, |step| {
            let mut new = files;
            if from_folder && worked {
                step.keep_files(new);
            } else if from_folder {
                // A file that cannot be read to its end does not tell everything it uses.
                let old: Vec<_> = step.kept_files().map(|(n, b)| (n.to_string(), b.clone())).collect();
                new.extend(old.into_iter().filter(|o| new.iter().all(|n| n.0 != o.0)).collect::<Vec<_>>());
                step.keep_files(new);
            }
            let Some(script) = step.script_mut() else { return };
            let main = main_stamp(script);
            if let Some((fields, of)) = fields.filter(|f| Some(f.1) == main) {
                script.take_fields(fields, of);
            }
            if let Some(m) = mesh {
                script.mesh = stamp(&m).max(1);
                // If the settings or files changed since it was started, this is
                // not what it should be yet.
                let same = script.parameter_set() == set && if from_folder { !late } else { current };
                script.made = if same { script.key() } else { 0 };
                step.file = Some(FileBytes(Arc::new(m)));
            }
        });
        let Some(step) = self.design.step(r.step).cloned() else { return };
        if allowed {
            self.scripts.allow(&step);
        }
        let s = self.scripts.sessions.get_mut(&r.step).expect("it was found above");
        if current {
            // New limits in the file can change the settings. Then it runs once more.
            s.tried = step.script().filter(|k| !worked || k.made == k.key()).map(Script::key);
        }
        s.again |= late;
    }

    /// A file on the disk is not what the design has.
    fn file_changed(&mut self, path: &Path, bytes: Option<FileBytes>) {
        let libs = self.scripts.libraries();
        let steps: Vec<StepId> = self.scripts.sessions.keys().copied().collect();
        for id in steps {
            let Some(step) = self.design.step(id) else { continue };
            let Some(script) = step.script() else { continue };
            let root = self.scripts.linked(script);
            let names: Vec<String> = root.map_or(vec![], |root| script.files.iter().map(|f| f.path.clone()).filter(|n| is_at(n, path, &root, &libs)).collect());
            let s = self.scripts.sessions.get_mut(&id).expect("it was found above");
            let absent = s.missing.iter().chain(&s.gone).any(|p| p == path);
            let Some(new) = &bytes else {
                if !names.is_empty() && !absent {
                    s.gone.push(path.into());
                    s.again = true;
                }
                continue;
            };
            // It is there at last, or there again.
            s.again |= absent;
            s.gone.retain(|p| p != path);
            s.missing.retain(|p| p != path);
            if names.is_empty() {
                continue;
            }
            let new = new.clone();
            self.quietly(id, |step| {
                let mut files: Vec<_> = step.kept_files().map(|(n, b)| (n.to_string(), b.clone())).collect();
                files.iter_mut().filter(|f| names.contains(&f.0)).for_each(|f| f.1 = new.clone());
                step.keep_files(files);
            });
        }
    }

    // ---- What the interface asks for ----

    pub(super) fn scad_with(&mut self, action: ScadEdit, gesture: u64) {
        use ScadEdit as E;
        self.state.notice = None;
        match action {
            E::Open { step } => self.open_scad(step),
            E::Close => self.close_scad(),
            E::Choose { path, new } => self.choose_scad(&path, new),
            E::Main { file } => {
                let chosen = self.scripting.as_ref().and_then(|s| s.chosen.clone());
                let root = chosen.or_else(|| self.script().and_then(|s| self.scripts.linked(s.1)));
                let kept = self.script().is_some_and(|s| s.1.files.iter().any(|f| f.path == file));
                match root {
                    Some(root) => self.use_scad(&root, file),
                    None if kept => self.edit_script(0, |s| {
                        (s.main, s.fields, s.fields_of) = (file, vec![], 0);
                        s.values.clear();
                        Ok(())
                    }),
                    None => {}
                }
            }
            E::Starter => {
                self.scripting.is_none().then(|| self.open_scad(None));
                let bytes = FileBytes(Arc::new(if cfg!(windows) { STARTER.replace("Cmd+S", "Ctrl+S").into() } else { STARTER.into() }));
                let script = Script { name: "Cup".into(), main: "main.scad".into(), ..Default::default() };
                let made = self.new_script(script, vec![("main.scad".into(), bytes)]);
                let step = self.design.step(made).cloned();
                step.iter().for_each(|s| self.scripts.allow(s));
            }
            E::Set { key, value } => self.edit_script(gesture, |s| s.set(&key, value)),
            E::Reset { key: Some(key) } => self.edit_script(gesture, |s| Ok(_ = s.values.remove(&key))),
            E::Reset { key: None } => self.edit_script(gesture, |s| Ok(s.values.clear())),
            E::Write => self.write_scad(),
            E::Save { files, ticket } => {
                let result = self.save_scad(files, &[]);
                self.scripts.saved = (ticket, result.is_ok());
                self.state.warning = result.err();
            }
            E::Link => {
                let link = self.scripts.new_link();
                self.edit_script(0, |s| Ok(s.link = link));
                self.list_mains();
            }
            E::Run => {
                if let Some(step) = self.scad_step() {
                    self.scripts.sessions.entry(step).or_default().again = true;
                }
                self.find_openscad(true);
            }
            E::Allow => {
                let step = self.script().map(|s| s.0.clone());
                step.iter().for_each(|s| self.scripts.allow(s));
            }
            E::Extract { path } => self.extract_scad(&path),
            E::Find => self.find_openscad(true),
            E::Get => _ = system::show_page("https://openscad.org/downloads.html#snapshots"),
        }
    }

    fn edit_script(&mut self, gesture: u64, edit: impl FnOnce(&mut Script) -> Result<(), String>) {
        let Some((step, script)) = self.script() else { return };
        let (id, mut new) = (step.id, script.clone());
        if let Err(e) = edit(&mut new) {
            self.state.warning = Some(e);
            return;
        }
        if new == *script {
            return;
        }
        self.state.warning = None;
        let put = |d: &mut Design| _ = d.step_mut(id).and_then(|s| s.script_mut()).map(|s| *s = new);
        if gesture != 0 && self.gesture == (gesture, self.rev) {
            put(&mut self.design);
            self.touch();
        } else {
            self.change(|d, _| put(d));
        }
        self.gesture = (gesture, self.rev);
    }

    /// Adds a step with these files, and opens it.
    fn new_script(&mut self, script: Script, files: Vec<(String, FileBytes)>) -> StepId {
        let place = self.plane;
        let mut made = 0;
        self.change(|d, s| {
            made = d.add(Op::Scad { script }, vec![Out { place, ..Default::default() }]);
            if let Some(s) = d.step_mut(made) {
                s.keep_files(files);
            }
            s.clear();
        });
        self.open_scad(Some(made));
        made
    }

    fn choose_scad(&mut self, path: &Path, new: bool) {
        if self.scripting.is_none() || new {
            self.open_scad(None);
        }
        let Ok(path) = system::real(&path) else {
            self.state.warning = Some(format!("{} cannot be opened.", path.display()));
            return;
        };
        if path.is_file() {
            let (Some(root), Some(file)) = (path.parent(), path.file_name()) else { return };
            return self.use_scad(root, file.to_string_lossy().into_owned());
        }
        let mains = scad_files(&path);
        if mains.is_empty() {
            self.state.warning = Some(format!("There are no SCAD files in {}.", file_name(&path)));
            return;
        }
        // The same files in another place, or a folder with only one to choose.
        let same = self.script().map(|s| s.1.main.clone()).filter(|m| mains.contains(m));
        let top: Vec<_> = mains.iter().filter(|m| !m.contains('/')).collect();
        let only = if mains.len() == 1 { mains.first() } else if top.len() == 1 { top.first().copied() } else { None };
        match same.or(only.cloned()) {
            Some(main) => self.use_scad(&path, main),
            None => self.scripting.iter_mut().for_each(|s| (s.chosen, s.mains) = (Some(path.clone()), mains.clone())),
        }
    }

    /// Makes a step for a file, or lets the open one use it.
    fn use_scad(&mut self, root: &Path, main: String) {
        if ups(&main) != Some(0) {
            return;
        }
        let bytes = match std::fs::metadata(root.join(&main)).and_then(|m| if m.len() < LONGEST_TEXT as u64 { std::fs::read(root.join(&main)) } else { Err(std::io::Error::other("it is too large")) }) {
            Ok(b) => vec![(main.clone(), FileBytes(Arc::new(b)))],
            Err(e) => {
                self.state.warning = Some(format!("{main} could not be read: {e}"));
                return;
            }
        };
        let stem = main.rsplit('/').next().unwrap_or(&main);
        let stem = stem.rsplit_once('.').map_or(stem, |n| n.0);
        let name = if ["main", "index"].contains(&stem) { file_name(root) } else { stem.to_string() };
        let (root, link) = (Some(shorten(root)), self.scripts.new_link());
        self.scripting.iter_mut().for_each(|s| s.chosen = None);
        match self.script().map(|s| (s.0.id, s.1.clone())) {
            None => _ = self.new_script(Script { name, root, link, main, ..Default::default() }, bytes),
            Some((id, old)) => {
                let new = if old.main == main {
                    Script { root, link, ..old }
                } else {
                    // The old shape stays until there is a new one.
                    Script { name, root, link, main, mesh: old.mesh, ..Default::default() }
                };
                self.change(|d, _| {
                    let Some(s) = d.step_mut(id) else { return };
                    s.op = Op::Scad { script: new };
                    s.keep_files(bytes);
                });
                let s = self.scripts.sessions.entry(id).or_default();
                *s = Session { again: true, ..Default::default() };
                self.scripting.iter_mut().for_each(|s| s.follow = true);
                self.list_mains();
            }
        }
    }

    /// Puts the settings into the text of the main file.
    fn write_scad(&mut self) {
        let Some((step, script)) = self.script() else { return };
        let Some((name, bytes)) = step.kept_files().find(|f| f.0 == script.main) else { return };
        let Ok(old) = std::str::from_utf8(&bytes.0) else {
            self.state.warning = Some(not_text(name));
            return;
        };
        let (text, left) = write_values(old, &script.values);
        let written: Vec<String> = script.values.keys().filter(|k| !left.contains(k)).cloned().collect();
        let typed = Typed { file: name.into(), text, base: letters(stamp(&bytes.0)) };
        let result = if written.is_empty() { Ok(()) } else { self.save_scad(vec![typed], &written) };
        let left = (!left.is_empty()).then(|| format!("{} could not be written, as the file works it out or has it elsewhere. It stays a changed setting.", left.join(", ")));
        self.state.warning = result.err().or(left);
    }

    /// Puts new texts into files, in the folder if there is one. All of them or
    /// none. `written` are settings that are in the text now.
    fn save_scad(&mut self, typed: Vec<Typed>, written: &[String]) -> Result<(), String> {
        let (step, script) = self.script().ok_or("There is no SCAD file open.")?;
        let (id, was_allowed, root) = (step.id, self.scripts.may_run(step), self.scripts.linked(script));
        let mut new: Vec<(String, FileBytes, Option<PathBuf>)> = vec![];
        for t in &typed {
            let kept = step.kept_files().find(|f| f.0 == t.file && !t.file.starts_with(LIBRARY));
            let (_, old) = kept.ok_or_else(|| format!("{} is not one of the files that can be changed here.", t.file))?;
            let old = std::str::from_utf8(&old.0).map_err(|_| not_text(&t.file))?;
            let bytes = FileBytes(Arc::new(lines_as(&t.text, old).into_bytes()));
            let path = root.as_ref().and_then(|r| path_of(&t.file, r, &[]));
            let disk = path.as_ref().and_then(|p| std::fs::read(p).ok());
            if disk.is_some_and(|d| letters(stamp(&d)) != t.base && d != **bytes.0) {
                return Err(format!("{} was changed by another program meanwhile. Nothing was saved.", t.file));
            }
            new.push((t.file.clone(), bytes, path));
        }
        for (name, bytes, path) in &new {
            if let Some(p) = path {
                write_text(p, &bytes.0).map_err(|e| format!("{name} could not be saved: {e}"))?;
            }
        }
        let in_folder = root.is_some();
        let edit = |step: &mut Step| {
            let mut files: Vec<_> = step.kept_files().map(|(n, b)| (n.to_string(), b.clone())).collect();
            for f in &mut files {
                if let Some(n) = new.iter().find(|n| n.0 == f.0) {
                    f.1 = n.1.clone();
                }
            }
            step.keep_files(files);
            let Some(script) = step.script_mut() else { return };
            if !in_folder {
                // An old folder that comes back must not take this away again.
                script.root = None;
            }
            script.values.retain(|k, _| !written.contains(k));
        };
        // What is in a folder is not undone with the design.
        if in_folder && written.is_empty() {
            self.quietly(id, edit);
        } else {
            self.change(|d, _| d.step_mut(id).into_iter().for_each(edit));
        }
        if was_allowed && let Some(step) = self.script().map(|s| s.0.clone()) {
            self.scripts.allow(&step);
        }
        self.scripts.sessions.entry(id).or_default().again = true;
        self.state.notice = Some(match &typed[..] {
            [one] => format!("Saved {}", one.file),
            all => format!("Saved {} files", all.len()),
        });
        Ok(())
    }

    fn extract_scad(&mut self, to: &Path) {
        let Some((step, script)) = self.script() else { return };
        let name: String = script.name.chars().map(|c| if c == '\\' || system::NOT_IN_NAMES.contains(&c) { '-' } else { c }).collect();
        let name = name.trim_start_matches('.').trim();
        // Windows leaves these out at the end.
        let name = if cfg!(windows) { name.trim_end_matches(['.', ' ']) } else { name };
        let root = to.join(if name.is_empty() || (cfg!(windows) && !system::can_be_file(name)) { "SCAD" } else { name });
        let files: Vec<_> = step.kept_files().filter(|f| !f.0.starts_with(LIBRARY)).collect();
        let result = if root.exists() {
            Err(format!("There already is {} in this folder. Choose another one.", file_name(&root)))
        } else if files.iter().any(|f| ups(f.0) != Some(0)) {
            Err("These files use others outside of their folder, so they cannot be put into one.".into())
        } else {
            files.iter().try_for_each(|(n, b)| {
                let path = root.join(n);
                std::fs::create_dir_all(path.parent().unwrap_or(&root))?;
                std::fs::write(path, &**b.0)
            })
            .map_err(|e: std::io::Error| format!("The files could not be saved: {e}"))
        };
        let whole: Result<PathBuf, String> = result.and_then(|()| system::real(&root).map_err(|e| e.to_string()));
        match whole {
            Ok(root) => {
                let was_allowed = self.scripts.may_run(step);
                // A yes for an older folder with this name is not about these files.
                self.scripts.trust.folders.retain(|f| !f.starts_with(&root));
                let link = self.scripts.new_link();
                self.edit_script(0, |s| Ok((s.root, s.link) = (Some(shorten(&root)), link)));
                if was_allowed && let Some(step) = self.script().map(|s| s.0.clone()) {
                    self.scripts.allow(&step);
                }
                self.list_mains();
                self.state.notice = Some(format!("Saved the files in {}", file_name(&root)));
            }
            Err(e) => self.state.warning = Some(e),
        }
    }

    // ---- What the interface shows ----

    pub(super) fn scad_state(&self) -> Option<ScadState> {
        let mode = self.scripting.as_ref()?;
        let (openscad, version) = match &self.scripts.found {
            Some(Ok(f)) => (None, Some(f.version.clone())),
            Some(Err(e)) => (Some(e.clone()), None),
            None => (None, None),
        };
        let mut out = ScadState {
            step: None,
            name: String::new(),
            folder: mode.chosen.as_deref().map(shorten),
            lost: None,
            other: false,
            main: String::new(),
            mains: mode.mains.clone(),
            choosing: mode.chosen.is_some(),
            files: vec![],
            settings: vec![],
            read: false,
            messages: vec![],
            running: false,
            stopped: false,
            stale: false,
            failed: None,
            seconds: 0.0,
            ask: false,
            alone: false,
            brings: false,
            openscad,
            version,
            saved: self.scripts.saved,
        };
        let Some((step, script)) = self.script() else { return Some(out) };
        let root = self.scripts.linked(script);
        let here = root.is_some();
        out.other = !here && folder_of(script).is_some();
        out.alone = root.is_some_and(|r| is_broad(&r));
        out.read = main_stamp(script) == Some(script.fields_of);
        out.step = Some(step.id);
        out.name = script.name.clone();
        if !out.choosing {
            out.folder = script.root.clone().filter(|_| here);
        }
        out.lost = script.root.clone().filter(|_| !here);
        out.main = script.main.clone();
        if !here && !out.choosing {
            out.mains = script.files.iter().map(|f| f.path.clone()).filter(|p| p.ends_with(".scad") && !p.starts_with(LIBRARY) && !p.starts_with("..")).collect();
        }
        let file = |f: &ekcad_core::scad::Kept, b: &FileBytes| ScadFile { name: f.path.clone(), stamp: letters(f.stamp), library: f.path.starts_with(LIBRARY), text: is_text(&b.0) };
        out.files = script.files.iter().zip(&step.kept).map(|(f, b)| file(f, b)).collect();
        out.settings = script.fields.iter().map(|f| ScadSetting { value: script.value(f), field: f.clone() }).collect();
        out.ask = !self.scripts.may_run(step);
        out.brings = out.ask && self.scripts.may_run_files(step);
        out.stale = script.mesh != 0 && script.key() != script.made;
        // What was said about other settings or files says nothing about these.
        if let Some(s) = self.scripts.sessions.get(&step.id).filter(|s| s.tried == Some(script.key())) {
            out.messages = s.log.clone();
            (out.running, out.stopped, out.failed, out.seconds) = (s.running.is_some(), s.stopped, s.failed.clone(), s.seconds);
        }
        Some(out)
    }

    pub(super) fn code(&self) -> Code {
        let files = self.script().map(|(step, script)| script.files.iter().zip(&step.kept).map(|(f, b)| (f.path.clone(), f.stamp, b.clone())).collect());
        Code(files.unwrap_or_default())
    }
}
