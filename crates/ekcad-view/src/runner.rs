//! Runs SCAD files with the OpenSCAD app of this computer, on a thread of its own,
//! and watches files that a design uses. OpenSCAD is a separate program: it gets
//! a file, and what it writes is read afterwards.

use ekcad_core::design::{FileBytes, StepId, stamp};
use ekcad_core::scad::{Field, LIBRARY, Message, Tone, read_deps, read_fields, read_log, read_missing, seen_from, tidy, ups};
use ekcad_core::system::{quiet, real};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// The first year with the fast way of working and the list of settings.
const OLDEST: u32 = 2025;
/// How often files are looked at.
const LOOK: Duration = Duration::from_millis(400);
/// While its result is wanted no more, a run may still go on for this long.
/// Quick files then follow a slider while it is dragged.
const PATIENCE: Duration = Duration::from_secs(1);
/// Larger files are used, but not kept with the design.
const LARGEST: u64 = 50_000_000;
const MOST_FILES: usize = 3000;
/// A file that prints without end is stopped.
const LONGEST_LOG: u64 = 50_000_000;

pub enum Ask {
    /// Looks for OpenSCAD, in all places if `far`.
    Find { far: bool },
    Run(Box<Run>),
    Stop,
    /// The result for this step is wanted no more.
    Drop(StepId),
    /// All files to look after, with what they were when last read. 0 is a
    /// file that is not there yet.
    Watch(Vec<(PathBuf, u64)>),
}

pub struct Run {
    /// Which design this is about.
    pub family: u64,
    pub step: StepId,
    pub key: u64,
    pub main: String,
    /// The folder on this Mac. Without it the files are written to a new one.
    pub root: Option<PathBuf>,
    /// What the folder is called.
    pub called: String,
    pub files: Vec<(String, FileBytes)>,
    /// Whether libraries among them may be used.
    pub own_libraries: bool,
    pub set: Option<String>,
    /// Which text of the main file its settings were read from.
    pub fields_of: u64,
}

pub enum News {
    Found(Result<Found, String>),
    Ran(Box<Ran>),
    /// A file is different now, or gone.
    Changed { path: PathBuf, bytes: Option<FileBytes> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// The program itself.
    pub program: PathBuf,
    pub version: String,
}

pub struct Ran {
    pub family: u64,
    pub step: StepId,
    pub key: u64,
    pub main: String,
    pub set: Option<String>,
    /// An STL file, if there was a shape.
    pub mesh: Option<Vec<u8>>,
    /// The settings and the text they were read from, if that was new.
    pub fields: Option<(Vec<Field>, u64)>,
    pub files: Vec<(String, FileBytes)>,
    /// Files it asked for that are not there.
    pub missing: Vec<PathBuf>,
    pub log: Vec<Message>,
    pub failed: Option<String>,
    pub stopped: bool,
    /// A file was changed meanwhile, so this may not be the result of what it is now.
    pub late: bool,
    pub seconds: f32,
    /// Files that were too large to be kept.
    large: Vec<String>,
}

pub struct Runner {
    asks: Sender<Ask>,
    child: Arc<Mutex<Option<Child>>>,
    over: Arc<AtomicBool>,
}

impl Runner {
    /// `app` is used instead of what is installed, if it is given.
    pub fn start(app: Option<PathBuf>, tell: impl Fn(News) + Send + 'static) -> Self {
        let (asks, inbox) = channel();
        let child = Arc::new(Mutex::new(None));
        let own = child.clone();
        let over = Arc::new(AtomicBool::new(false));
        let ended = over.clone();
        let serve = move || Serving { inbox, tell: Box::new(tell), child: own, over: ended, app, found: None, places: vec![], queue: vec![], watch: HashMap::new(), looked: Instant::now() }.serve();
        std::thread::Builder::new().name("scad".into()).spawn(serve).expect("starting a thread");
        Self { asks, child, over }
    }
    pub fn ask(&self, ask: Ask) {
        let _ = self.asks.send(ask);
    }
    /// EKCAD is about to quit, so nothing may go on running.
    pub fn quit(&self) {
        self.over.store(true, Relaxed);
        if let Some(c) = self.child.lock().unwrap().as_mut() {
            let _ = c.kill();
        }
    }
}

/// Where OpenSCAD looks for libraries.
pub fn libraries(program: Option<&Path>) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::env::var_os("OPENSCADPATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    all.extend(ekcad_core::system::documents().into_iter().map(|d| d.join("OpenSCAD/libraries")));
    all.extend(program.and_then(|p| Some(if cfg!(windows) { p.parent()?.join("libraries") } else { p.parent()?.parent()?.join("Resources/libraries") })));
    all.retain(|p| p.is_absolute());
    // A link can be told as itself or as what it leads to.
    let led: Vec<PathBuf> = all.iter().filter_map(|p| real(p).ok()).filter(|r| !all.contains(r)).collect();
    all.extend(led);
    all
}

/// The names under which a file is kept. One in a library that is inside of the
/// folder has two: other files may ask for it in both ways.
fn names_of(path: &Path, root: &Path, libraries: &[PathBuf]) -> Vec<String> {
    let library = libraries.iter().find(|l| path.starts_with(l) && !root.starts_with(l)).map(|l| format!("{LIBRARY}{}", seen_from(path, l)));
    let own = (library.is_none() || path.starts_with(root)).then(|| seen_from(path, root));
    own.into_iter().chain(library).collect()
}

/// Whether the file that is kept under this name is the one at `path`.
pub fn is_at(name: &str, path: &Path, root: &Path, libraries: &[PathBuf]) -> bool {
    match name.strip_prefix(LIBRARY) {
        Some(rest) => libraries.iter().any(|l| l.join(rest) == path),
        None => tidy(&root.join(name)) == path,
    }
}

/// Links in a folder, with the real places they lead to.
fn links_in(root: &Path) -> Vec<(PathBuf, PathBuf)> {
    let (mut out, mut left, mut open) = (vec![], 5000, vec![(root.to_path_buf(), 0)]);
    while let Some((dir, depth)) = open.pop() {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if left == 0 {
                return out;
            }
            left -= 1;
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_symlink() {
                out.extend(real(&e.path()).ok().map(|real| (e.path(), real)));
            } else if kind.is_dir() && depth < 8 && !e.file_name().to_string_lossy().starts_with('.') && e.file_name() != "node_modules" {
                open.push((e.path(), depth + 1));
            }
        }
    }
    out
}

/// Where a file with this name is.
pub fn path_of(name: &str, root: &Path, libraries: &[PathBuf]) -> Option<PathBuf> {
    ups(name)?;
    match name.strip_prefix(LIBRARY) {
        Some(rest) => libraries.iter().map(|l| l.join(rest)).find(|p| p.is_file()),
        None => Some(tidy(&root.join(name))),
    }
}

struct Seen {
    stamp: u64,
    /// When it was changed and how long it is. None if it is not there.
    state: Option<(SystemTime, u64)>,
    /// It was gone the last time too. Many programs save by putting a new
    /// file in the place of the old one, so one time says nothing.
    gone: bool,
}

struct Serving {
    inbox: Receiver<Ask>,
    tell: Box<dyn Fn(News) + Send>,
    child: Arc<Mutex<Option<Child>>>,
    /// EKCAD quits.
    over: Arc<AtomicBool>,
    app: Option<PathBuf>,
    found: Option<Result<Found, String>>,
    /// Where else OpenSCAD was seen.
    places: Vec<PathBuf>,
    queue: Vec<Run>,
    watch: HashMap<PathBuf, Seen>,
    looked: Instant,
}

/// How a run ended.
enum End {
    Done(bool),
    Stopped,
    /// Something newer has to be run.
    Dropped,
    /// At once, as nothing is to be run any more.
    Unwanted,
    Flooded,
}

impl Serving {
    fn serve(mut self) {
        loop {
            let first = if self.queue.is_empty() {
                match self.inbox.recv_timeout(LOOK) {
                    Ok(a) => Some(a),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            } else {
                None
            };
            let more: Vec<Ask> = first.into_iter().chain(self.inbox.try_iter()).collect();
            more.into_iter().for_each(|a| _ = self.take(a, None));
            self.look();
            if !self.queue.is_empty() {
                let run = self.queue.remove(0);
                if let Some(ran) = self.run(run) {
                    (self.tell)(News::Ran(Box::new(ran)));
                }
            }
        }
    }

    /// Whether the run of this step that is going on is to stop, and why.
    fn take(&mut self, ask: Ask, running: Option<StepId>) -> Option<End> {
        match ask {
            Ask::Find { far } => {
                let new = find(self.app.as_deref(), far, &mut self.places);
                if self.found.as_ref() != Some(&new) {
                    self.found = Some(new.clone());
                    (self.tell)(News::Found(new));
                }
            }
            Ask::Run(run) => {
                self.queue.retain(|r| r.step != run.step);
                self.queue.push(*run);
            }
            Ask::Stop => {
                self.queue.clear();
                return Some(End::Stopped);
            }
            Ask::Drop(step) => {
                self.queue.retain(|r| r.step != step);
                return (running == Some(step)).then_some(End::Unwanted);
            }
            Ask::Watch(list) => {
                let mut old = std::mem::take(&mut self.watch);
                let mut several: HashMap<PathBuf, HashSet<u64>> = HashMap::new();
                list.iter().for_each(|(p, s)| _ = several.entry(p.clone()).or_default().insert(*s));
                for (path, stamp) in list {
                    // Two steps know different texts of one file, so both are told again what it is.
                    let stamp = if several[&path].len() > 1 { u64::MAX } else { stamp };
                    // What is known already need not be read again.
                    let seen = old.remove(&path).filter(|s| s.stamp == stamp);
                    self.watch.entry(path).or_insert(seen.unwrap_or(Seen { stamp, state: Some((SystemTime::UNIX_EPOCH, u64::MAX)), gone: false }));
                }
            }
        }
        None
    }

    /// Tells about files that are not what they were.
    fn look(&mut self) {
        if self.looked.elapsed() < LOOK {
            return;
        }
        self.looked = Instant::now();
        let mut news = vec![];
        for (path, seen) in &mut self.watch {
            let now = state_of(path);
            if now == seen.state && !seen.gone {
                continue;
            }
            if now.is_none() && !seen.gone && seen.stamp != 0 {
                seen.gone = true;
                continue;
            }
            (seen.state, seen.gone) = (now, false);
            let bytes = now.filter(|n| n.1 <= LARGEST).and_then(|_| std::fs::read(path).ok()).map(|b| FileBytes(Arc::new(b)));
            let new = bytes.as_ref().map_or(0, |b| stamp(&b.0));
            if new != seen.stamp {
                seen.stamp = new;
                news.push(News::Changed { path: path.clone(), bytes });
            }
        }
        news.into_iter().for_each(&self.tell);
    }

    /// Starts a program and waits for it. Its words go to `log`.
    fn wait(&mut self, mut command: Command, log: &Path, step: StepId) -> Result<End, String> {
        let words = File::create(log).map_err(|e| e.to_string())?;
        let more = words.try_clone().map_err(|e| e.to_string())?;
        // Messages must be in English to be understood here.
        command.env("LC_ALL", "en_US.UTF-8").env("LANGUAGE", "en").stdin(Stdio::null()).stdout(more).stderr(words);
        {
            let mut place = self.child.lock().unwrap();
            if self.over.load(Relaxed) {
                return Ok(End::Stopped);
            }
            *place = Some(command.spawn().map_err(|e| format!("OpenSCAD could not be started: {e}"))?);
        }
        let start = Instant::now();
        let end = loop {
            let status = self.child.lock().unwrap().as_mut().expect("it was put there above").try_wait();
            match status {
                Ok(Some(s)) => break End::Done(s.success()),
                Ok(None) => {}
                Err(_) => break End::Done(false),
            }
            let end = match self.inbox.recv_timeout(Duration::from_millis(10)) {
                Ok(a) => self.take(a, Some(step)),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => Some(End::Stopped),
            };
            match end {
                Some(end) => break end,
                None => {}
            }
            // Something newer may also have been asked for while the settings were read.
            if self.queue.iter().any(|r| r.step == step) && start.elapsed() > PATIENCE {
                break End::Dropped;
            }
            if std::fs::metadata(log).is_ok_and(|m| m.len() > LONGEST_LOG) {
                break End::Flooded;
            }
            self.look();
        };
        if let Some(mut c) = self.child.lock().unwrap().take()
            && !matches!(end, End::Done(_))
        {
            let _ = c.kill();
            let _ = c.wait();
        }
        Ok(end)
    }

    fn run(&mut self, run: Run) -> Option<Ran> {
        let start = Instant::now();
        let mut ran = Ran {
            family: run.family,
            step: run.step,
            key: run.key,
            main: run.main.clone(),
            set: run.set.clone(),
            mesh: None,
            fields: None,
            files: vec![],
            missing: vec![],
            log: vec![],
            failed: None,
            stopped: false,
            late: false,
            seconds: 0.0,
            large: vec![],
        };
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let temp = std::env::temp_dir().join(format!("ekcad-scad-{}-{}", std::process::id(), COUNT.fetch_add(1, Relaxed)));
        let result = std::fs::create_dir_all(&temp).map_err(|e| e.to_string()).and_then(|()| self.run_in(&real(&temp).map_err(|e| e.to_string())?, &run, &mut ran));
        let _ = std::fs::remove_dir_all(&temp);
        ran.seconds = start.elapsed().as_secs_f32();
        match result {
            Ok(End::Dropped | End::Unwanted) => return None,
            Ok(End::Stopped) => ran.stopped = true,
            Ok(End::Flooded) => ran.failed = Some("It was stopped because it printed without end.".into()),
            Ok(End::Done(_)) => {}
            Err(e) => ran.failed = Some(e),
        }
        Some(ran)
    }

    fn run_in(&mut self, temp: &Path, run: &Run, ran: &mut Ran) -> Result<End, String> {
        if self.found.is_none() || matches!(&self.found, Some(Ok(f)) if !f.program.exists()) {
            self.take(Ask::Find { far: true }, None);
        }
        let program = match self.found.as_ref().expect("it was looked for above") {
            Ok(f) => f.program.clone(),
            Err(e) => return Err(e.clone()),
        };
        let mut libs = libraries(Some(&program));
        // Libraries of the design are only used where this Mac does not have them.
        let own = run.files.iter().filter(|f| f.0.starts_with(LIBRARY) && run.own_libraries && (run.root.is_none() || path_of(&f.0, temp, &libs).is_none()));
        let own: Vec<_> = own.map(|(n, b)| (n[LIBRARY.len()..].to_string(), b)).collect();
        if own.iter().any(|(n, _)| ups(n) != Some(0)) {
            return Err("This design has a file with a name that cannot be used.".into());
        }
        let lib = temp.join("libraries");
        for (name, bytes) in &own {
            put(&lib.join(name), bytes)?;
        }
        if !own.is_empty() {
            libs.insert(0, lib.clone());
        }
        let root = match &run.root {
            Some(r) => real(r).map_err(|e| format!("{} cannot be opened: {e}", r.display()))?,
            None => {
                let files: Vec<_> = run.files.iter().filter(|f| !f.0.starts_with(LIBRARY)).collect();
                let up = files.iter().map(|f| ups(&f.0)).collect::<Option<Vec<_>>>().ok_or("This design has a file with a name that cannot be used.")?;
                // Deep enough for every file that is outside of the folder.
                let deep = (0..up.into_iter().max().unwrap_or(0)).fold(temp.join("files"), |p, i| p.join(format!("up{i}")));
                let called = if ups(&run.called) == Some(0) && !run.called.contains('/') { run.called.as_str() } else { "files" };
                let root = deep.join(called);
                std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
                for (name, bytes) in files {
                    put(&tidy(&root.join(name)), bytes)?;
                }
                root
            }
        };
        let main = path_of(&run.main, &root, &[]).filter(|m| m.is_file()).ok_or_else(|| format!("{} is not there.", run.main))?;
        let from = main.parent().unwrap_or(&root).to_path_buf();
        let file = format!("./{}", main.file_name().unwrap_or_default().to_string_lossy());
        let started = SystemTime::now();
        let command = || {
            let mut c = quiet(&program);
            c.current_dir(&from);
            if !own.is_empty() {
                let old = std::env::var_os("OPENSCADPATH").unwrap_or_default();
                let all = std::iter::once(lib.clone()).chain(std::env::split_paths(&old));
                c.env("OPENSCADPATH", std::env::join_paths(all).unwrap_or(lib.clone().into()));
            }
            c
        };

        // The settings first: they are quick, and say what the file has on its own.
        let of = stamp(&std::fs::read(&main).map_err(|e| format!("{} could not be read: {e}", run.main))?);
        if of != run.fields_of {
            let mut c = command();
            c.arg("-o").arg(temp.join("settings.param")).arg(&file);
            let end = self.wait(c, &temp.join("log0"), run.step)?;
            if !matches!(end, End::Done(_)) {
                return Ok(end);
            }
            ran.fields = std::fs::read_to_string(temp.join("settings.param")).ok().and_then(|t| read_fields(&t)).map(|f| (f, of));
        }

        let (result, deps) = (temp.join("result.stl"), temp.join("files.d"));
        let mut c = command();
        c.arg("-o").arg(&result).args(["--export-format", "binstl", "-d"]).arg(&deps);
        if let Some(set) = &run.set {
            let path = temp.join("settings.json");
            std::fs::write(&path, set).map_err(|e| e.to_string())?;
            c.arg("-p").arg(path).args(["-P", "ekcad"]);
        }
        c.arg(&file);
        let log = temp.join("log");
        let end = self.wait(c, &log, run.step)?;

        let words = String::from_utf8_lossy(&std::fs::read(&log).unwrap_or_default()).into_owned();
        ran.log = read_log(&words);
        for m in &mut ran.log {
            // From the folder of the main file to the folder of all files.
            m.file = m.file.take().map(|f| names_of(&tidy(&from.join(f)), &root, &libs).swap_remove(0));
            // Where the files of a design were for a moment says nothing.
            for place in [&root, &lib] {
                m.text = m.text.replace(&format!("{}/", place.display()), "");
                if cfg!(windows) {
                    let place = place.display().to_string();
                    m.text = m.text.replace(&format!("{place}\\"), "").replace(&format!("{}/", place.replace('\\', "/")), "");
                }
            }
            m.text = m.text.replace("'./", "'");
        }
        let used = read_deps(&std::fs::read_to_string(&deps).unwrap_or_default());
        let mut total = 0;
        let mut names = HashSet::new();
        let mut all = vec![(run.main.clone(), main.clone())];
        for path in used.into_iter().map(|p| tidy(&from.join(p))) {
            all.extend(names_of(&path, &root, &libs).into_iter().map(|n| (n, path.clone())));
        }
        if run.root.is_some() {
            // OpenSCAD tells where a file really is. Without the folder it is also
            // needed at the place where the other files look for it.
            let links = links_in(&root);
            let through: Vec<_> = all.iter().flat_map(|(_, path)| links.iter().filter_map(|(link, real)| Some(tidy(&link.join(path.strip_prefix(real).ok()?))))).collect();
            all.extend(through.into_iter().map(|p| (seen_from(&p, &root), p)));
        }
        for (name, path) in all {
            if !names.insert(name.clone()) {
                continue;
            }
            let Some((changed, size)) = state_of(&path) else {
                ran.missing.push(path);
                continue;
            };
            ran.late |= run.root.is_some() && changed > started && changed <= SystemTime::now();
            total += size;
            if size > LARGEST || total > 4 * LARGEST || ran.files.len() >= MOST_FILES || ups(&name).is_none() {
                ran.large.push(name);
                continue;
            }
            match std::fs::read(&path) {
                Ok(b) => ran.files.push((name, FileBytes(Arc::new(b)))),
                Err(_) => ran.missing.push(path),
            }
        }
        let real = libs.iter().filter(|l| **l != lib);
        for (name, wanted_by) in read_missing(&words) {
            let beside = wanted_by.map_or(from.clone(), |f| from.join(f).parent().unwrap_or(&from).to_path_buf());
            ran.missing.push(tidy(&beside.join(&name)));
            ran.missing.extend(real.clone().map(|l| tidy(&l.join(&name))));
        }
        if run.root.is_none() {
            // The files of the design are complete, but a library can still come.
            ran.missing.retain(|p| real.clone().any(|l| p.starts_with(l)));
        }
        if !ran.large.is_empty() {
            ran.log.push(Message { tone: Tone::Warning, text: format!("Not kept with the design because of its size or its place: {}", ran.large.join(", ")), file: None, line: None });
        }
        if let End::Done(ok) = end {
            ran.mesh = std::fs::read(&result).ok().filter(|b| ok && b.len() > 84);
            if ran.mesh.is_none() {
                ran.failed = Some(why(&ran.log));
            }
        }
        Ok(end)
    }
}

/// Why there is no shape, in words that help.
fn why(log: &[Message]) -> String {
    let Some(first) = log.iter().find(|m| m.tone == Tone::Error) else {
        return "OpenSCAD ended without a shape.".into();
    };
    if first.text.contains("is not a 3D object") {
        return "This file makes a flat shape. Put linear_extrude() around it to give it a height.".into();
    }
    if first.text.contains("object is empty") {
        return "This file makes no shape. Many files only have modules for other files to use.".into();
    }
    match (&first.file, first.line) {
        (Some(f), Some(l)) => format!("{f}, line {l}: {}", first.text),
        _ => first.text.clone(),
    }
}

fn state_of(path: &Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    Some((m.modified().ok()?, m.len()))
}

fn put(path: &Path, bytes: &FileBytes) -> Result<(), String> {
    let write = || {
        std::fs::create_dir_all(path.parent().expect("it is inside of a folder"))?;
        std::fs::write(path, &**bytes.0)
    };
    write().map_err(|e| format!("The files of the design could not be written: {e}"))
}

/// Runs something short, and does not wait for it for ever.
fn ask_program(program: &Path, args: &[&str]) -> Option<(bool, String)> {
    let mut child = quiet(program).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().ok()?;
    let start = Instant::now();
    while child.try_wait().ok()?.is_none() {
        if start.elapsed() > Duration::from_secs(20) {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let out = child.wait_with_output().ok()?;
    Some((out.status.success(), [out.stdout, out.stderr].map(|b| String::from_utf8_lossy(&b).into_owned()).concat()))
}

/// The version in a text, and as numbers.
fn version_in(text: &str) -> Option<(String, Vec<u32>)> {
    let version = text.split_whitespace().find(|w| w.starts_with(|c: char| c.is_ascii_digit()))?;
    Some((version.into(), version.split(['.', '-']).map_while(|n| n.parse().ok()).collect()))
}

/// Where the program is in the folder of the app.
const PROGRAM: &str = if cfg!(windows) { "openscad.exe" } else { "Contents/MacOS/OpenSCAD" };

/// Signed by those who make OpenSCAD. Anybody can give an app the same name.
const SIGNED: &str = r#"-R=anchor apple generic and certificate leaf[subject.OU] = "28U8KJ6T2P""#;

/// The newest OpenSCAD of this Mac that is new enough. `others` are places
/// outside of the folders for apps. What is there is only run if it is signed.
fn find(app: Option<&Path>, far: bool, others: &mut Vec<PathBuf>) -> Result<Found, String> {
    let places: Vec<PathBuf> = match app {
        Some(a) => vec![a.into()],
        None => {
            #[cfg(windows)]
            let (homes, names) = (ekcad_core::system::programs(), ["OpenSCAD", "OpenSCAD (Nightly)", "OpenSCAD Nightly"]);
            #[cfg(not(windows))]
            let (homes, names) = ([Some(PathBuf::from("/Applications")), std::env::home_dir().map(|h| h.join("Applications"))].into_iter().flatten(), ["OpenSCAD.app", "OpenSCAD-Nightly.app"]);
            homes.into_iter().flat_map(|a| names.map(|n| a.join(n))).collect()
        }
    };
    let is_new = |v: &[u32]| v.first().is_some_and(|y| *y >= OLDEST);
    // The version as numbers and as a text, and the program.
    let mut all: Vec<(Vec<u32>, String, PathBuf)> = vec![];
    for place in places {
        let program = if place.is_dir() { place.join(PROGRAM) } else { place };
        if program.is_file() && let Some((_, said)) = ask_program(&program, &["--version"]) {
            all.extend(version_in(&said).map(|(v, n)| (n, v, program)));
        }
    }
    // Windows has no quick way to tell who made a program, so nothing else is run there.
    if cfg!(not(windows)) && app.is_none() && !all.iter().any(|a| is_new(&a.0)) {
        if far {
            let list = ask_program(Path::new("/usr/bin/mdfind"), &["kMDItemCFBundleIdentifier == 'org.openscad.OpenSCAD'"]).unwrap_or_default().1;
            *others = list.lines().filter(|l| !l.contains("/.Trash/")).map(PathBuf::from).collect();
        }
        for place in others.iter() {
            let (program, info) = (place.join("Contents/MacOS/OpenSCAD"), place.join("Contents/Info.plist"));
            let told = ask_program(Path::new("/usr/bin/plutil"), &["-extract", "CFBundleShortVersionString", "raw", "-o", "-", &info.to_string_lossy()]);
            let Some((true, said)) = told.filter(|_| program.is_file()) else { continue };
            let Some((version, numbers)) = version_in(&said) else { continue };
            if !is_new(&numbers) || ask_program(Path::new("/usr/bin/codesign"), &["--verify", SIGNED, &place.to_string_lossy()]).is_some_and(|a| a.0) {
                all.push((numbers, version, program));
            }
        }
    }
    match all.into_iter().max() {
        Some((n, version, program)) if is_new(&n) => Ok(Found { program, version }),
        Some((_, v, _)) => Err(format!("Your OpenSCAD is version {v}, which is too old. EKCAD needs one from {OLDEST} or later.")),
        None => Err(format!("SCAD files need the free app OpenSCAD, from {OLDEST} or later. It is not on {}.", ekcad_core::system::HERE)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_have_the_names_they_are_asked_for_with() {
        let (root, lib) = (Path::new("/u/OpenSCAD"), vec![PathBuf::from("/u/OpenSCAD/libraries")]);
        let file = Path::new("/u/OpenSCAD/libraries/my/box.scad");
        assert_eq!(names_of(file, root, &lib), ["libraries/my/box.scad", "@library/my/box.scad"]);
        assert_eq!(names_of(file, Path::new("/u/other"), &lib), ["@library/my/box.scad"]);
        assert_eq!(names_of(file, Path::new("/u/OpenSCAD/libraries/my"), &lib), ["box.scad"]);
        assert_eq!(names_of(Path::new("/u/x.scad"), root, &lib), ["../x.scad"]);
        for name in ["libraries/my/box.scad", "@library/my/box.scad"] {
            assert!(is_at(name, file, root, &lib));
        }
        assert!(!is_at("my/box.scad", file, root, &lib));
    }

    #[test]
    fn an_app_that_only_has_the_name_is_not_run() {
        // A folder with an app that says it is OpenSCAD, and would leave a mark.
        let dir = tempfile::tempdir().unwrap();
        let (app, mark) = (dir.path().join("OpenSCAD.app"), dir.path().join("mark"));
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::write(app.join("Contents/Info.plist"), r#"<?xml version="1.0"?><plist version="1.0"><dict><key>CFBundleShortVersionString</key><string>2099.01</string></dict></plist>"#).unwrap();
        let program = app.join("Contents/MacOS/OpenSCAD");
        std::fs::write(&program, format!("#!/bin/sh\ntouch '{}'\necho OpenSCAD version 2099.01\n", mark.display())).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let found = find(None, false, &mut vec![app]);
        assert!(!mark.exists() && found.map_or(true, |f| f.version != "2099.01"));
    }
}
