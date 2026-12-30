//! The way from an AI app into the running EKCAD: a socket in EKCAD's own
//! folder that only this user can open, and a key that changes with every start.
//! Nothing listens on a network. On Windows, only the user can open that folder.

use crate::engine::{Answer, Call, Command};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;
#[cfg(windows)]
use uds_windows::{UnixListener, UnixStream};

/// Arguments are small. This only keeps mistakes from filling the memory.
const LONGEST: u64 = 4_000_000;
const MOST_AT_ONCE: usize = 32;
/// The system allows 104 letters for the path of a socket.
const LONGEST_PATH: usize = 100;

/// Kept in EKCAD's folder. Only the user can read it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Note {
    pub on: bool,
    key: String,
    socket: Option<PathBuf>,
}

fn note_path(folder: &Path) -> PathBuf {
    folder.join("AI connection.json")
}

impl Note {
    pub fn read(folder: &Path) -> Self {
        std::fs::read(note_path(folder)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    fn write(&self, folder: &Path) -> Result<(), String> {
        let (path, new) = (note_path(folder), folder.join("AI connection.new"));
        let failed = |e: std::io::Error| format!("The AI connection could not be set up: {e}");
        let _ = std::fs::remove_file(&new);
        let mut how = std::fs::OpenOptions::new();
        how.write(true).create_new(true);
        #[cfg(unix)]
        how.mode(0o600);
        let mut file = how.open(&new).map_err(failed)?;
        file.write_all(&serde_json::to_vec_pretty(self).unwrap_or_default()).map_err(failed)?;
        // Windows does not replace a file that is still open.
        drop(file);
        std::fs::rename(&new, &path).map_err(failed)
    }
}

/// What the helper sends: one line for each connection.
#[derive(Serialize, Deserialize)]
pub struct Letter {
    key: String,
    /// Tells one conversation from another.
    pub session: String,
    /// The name of the AI app.
    pub client: String,
    /// Empty to only say hello.
    pub tool: String,
    #[serde(default)]
    pub args: Value,
}

#[derive(Debug, PartialEq)]
pub enum Trouble {
    /// EKCAD is not open.
    Closed,
    /// It is open, but the connection is switched off.
    Off,
    /// It stopped in the middle.
    Lost,
}

/// Sends one call to the running EKCAD and waits for the answer.
pub fn ask(folder: &Path, session: &str, client: &str, tool: &str, args: Value, stop: &AtomicBool) -> Result<Answer, Trouble> {
    let note = Note::read(folder);
    let Some(socket) = note.socket.filter(|_| note.on) else { return Err(Trouble::Off) };
    let mut stream = UnixStream::connect(socket).map_err(|_| Trouble::Closed)?;
    let letter = Letter { key: note.key, session: session.into(), client: client.into(), tool: tool.into(), args };
    let mut line = serde_json::to_vec(&letter).map_err(|_| Trouble::Lost)?;
    line.push(b'\n');
    stream.write_all(&line).map_err(|_| Trouble::Lost)?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
    let (mut all, mut some) = (vec![], [0; 65536]);
    loop {
        match stream.read(&mut some) {
            Ok(0) => break,
            Ok(n) => all.extend(&some[..n]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => {
                // Closing the connection tells EKCAD that nobody waits anymore.
                if stop.load(Relaxed) {
                    return Err(Trouble::Lost);
                }
            }
            Err(_) => return Err(Trouble::Lost),
        }
    }
    serde_json::from_slice(&all).map_err(|_| Trouble::Lost)
}

/// Listens until it is dropped.
pub struct Link {
    socket: PathBuf,
    stop: Arc<AtomicBool>,
}

impl Link {
    pub fn open(folder: &Path, to: Sender<Command>) -> Result<Self, String> {
        let old = Note::read(folder);
        if old.socket.is_some_and(|s| UnixStream::connect(s).is_ok()) {
            return Err("Another EKCAD that is open has the AI connection already. Quit that one, then switch this on again.".into());
        }
        let mut socket = folder.join("ai.sock");
        if socket.as_os_str().len() > LONGEST_PATH {
            socket = std::env::temp_dir().join(format!("ekcad-{}.sock", &secret()?[..12]));
        }
        let _ = std::fs::remove_file(&socket);
        let failed = |e: std::io::Error| format!("The AI connection could not be opened: {e}");
        let listener = UnixListener::bind(&socket).map_err(failed)?;
        #[cfg(unix)]
        std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600)).map_err(failed)?;
        let key = secret()?;
        let link = Self { socket: socket.clone(), stop: Arc::default() };
        Note { on: true, key: key.clone(), socket: Some(socket) }.write(folder)?;
        let stop = link.stop.clone();
        let listen = move || {
            let busy = Arc::new(AtomicUsize::new(0));
            for stream in listener.incoming() {
                if stop.load(Relaxed) {
                    return;
                }
                let Ok(stream) = stream else {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                };
                if busy.load(Relaxed) >= MOST_AT_ONCE {
                    continue;
                }
                busy.fetch_add(1, Relaxed);
                let (key, to, mine, stop) = (key.clone(), to.clone(), busy.clone(), stop.clone());
                let started = std::thread::Builder::new().name("ai call".into()).spawn(move || {
                    let _ = serve(stream, &key, &to, stop);
                    mine.fetch_sub(1, Relaxed);
                });
                if started.is_err() {
                    busy.fetch_sub(1, Relaxed);
                }
            }
        };
        std::thread::Builder::new().name("ai connection".into()).spawn(listen).map_err(failed)?;
        Ok(link)
    }

    /// Remembers that it is off.
    pub fn forget(folder: &Path) -> Result<(), String> {
        if note_path(folder).exists() { Note::default().write(folder) } else { Ok(()) }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        // The listener only looks when somebody comes.
        let _ = UnixStream::connect(&self.socket);
        let _ = std::fs::remove_file(&self.socket);
    }
}

fn secret() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    #[cfg(unix)]
    let read = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes));
    #[cfg(windows)]
    let read = getrandom::fill(&mut bytes);
    read.map_err(|e| format!("No secret key could be made: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Takes the same time whether the first or the last letter is wrong.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

fn serve(stream: UnixStream, key: &str, to: &Sender<Command>, closed: Arc<AtomicBool>) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(20)))?;
    let mut reader = BufReader::new(stream.try_clone()?.take(LONGEST));
    let mut line = String::new();
    reader.read_line(&mut line)?;
    // Without the key there is no answer at all.
    let Some(letter) = serde_json::from_str::<Letter>(&line).ok().filter(|l| same(&l.key, key)) else { return Ok(()) };
    let gone = Arc::new(AtomicBool::new(false));
    let (reply, answer) = channel();
    let call = Call { tool: letter.tool, args: letter.args, client: letter.client, session: letter.session, reply, gone: gone.clone(), closed };
    if to.send(Command::Ask(call)).is_err() {
        return Ok(());
    }
    let mut stream = stream;
    stream.set_read_timeout(Some(Duration::from_millis(1)))?;
    loop {
        match answer.recv_timeout(Duration::from_millis(200)) {
            Ok(a) => return stream.write_all(&serde_json::to_vec(&a).unwrap_or_default()),
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
            // Nothing more comes after the line, except the end.
            Err(RecvTimeoutError::Timeout) => {
                match stream.read(&mut [0; 64]) {
                    Ok(0) => gone.store(true, Relaxed),
                    Ok(_) => {}
                    Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => {}
                    // On Windows, a program that was stopped ends its connections this way.
                    Err(_) => gone.store(true, Relaxed),
                }
            }
        }
    }
}
