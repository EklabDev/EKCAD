//! Asks the servers for maps, heights and places. Nothing is sent before the
//! person has agreed to it once. Each question is asked by the `curl` of the
//! system, one at a time where the servers want that, and answers are kept for a
//! while, so that the same is not asked twice.

use ekcad_core::design::stamp;
use ekcad_core::land::{Area, Heights, Land, overpass, question, things};
use ekcad_core::terrain::{self, Picture, Tile};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// Where to ask. All of them can be changed, because such servers come and go.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Servers {
    /// Answers questions in the Overpass language.
    pub map: String,
    /// Finds places by their names, like Nominatim.
    pub search: String,
    /// Pictures of the map, with {z}, {x} and {y}.
    pub tiles: String,
    /// Heights as pictures, and where to ask if those fail.
    pub heights: String,
    pub other_heights: String,
}
impl Default for Servers {
    fn default() -> Self {
        Self {
            map: "https://overpass.private.coffee/api/interpreter".into(),
            search: "https://nominatim.openstreetmap.org/search".into(),
            tiles: "https://tile.openstreetmap.org/{z}/{x}/{y}.png".into(),
            heights: "https://tiles.mapterhorn.com/{z}/{x}/{y}.webp".into(),
            other_heights: "https://s3.amazonaws.com/elevation-tiles-prod/terrarium/{z}/{x}/{y}.png".into(),
        }
    }
}
impl Servers {
    pub fn check(&self) -> Result<(), String> {
        for (name, url, tile) in [("the map", &self.map, false), ("finding places", &self.search, false), ("pictures of the map", &self.tiles, true), ("heights", &self.heights, true), ("other heights", &self.other_heights, true)] {
            if !is_address(url) {
                return Err(format!("The address for {name} has to start with https:// and have no spaces."));
            }
            if tile && !["{z}", "{x}", "{y}"].iter().all(|k| url.contains(k)) {
                return Err(format!("The address for {name} needs {{z}}, {{x}} and {{y}}."));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// The person knows that these servers are asked, and what they want in return.
    agreed: bool,
    servers: Servers,
}

const HEIGHTS_BY: &str = "Heights: © Mapterhorn and its sources, mapterhorn.com/attribution. Partly produced using Copernicus WorldDEM-30 © DLR e.V. 2010-2014 and © Airbus Defence and Space GmbH 2014-2018 provided under COPERNICUS by the European Union and ESA; all rights reserved";
const OTHER_HEIGHTS_BY: &str = "Heights: Terrain Tiles on AWS, with data from ArcticDEM, Geoscience Australia, data.gv.at, the Canadian open government, EU-DEM (Copernicus), ETOPO1 (NOAA), INEGI, LINZ, Kartverket, the UK Environment Agency, and 3DEP, GMTED2010 and SRTM courtesy of the U.S. Geological Survey. All credits: github.com/tilezen/joerd/blob/master/docs/attribution.md";

pub(crate) const DAY: u64 = 86_400;
/// The least time between two searches, for all of EKCAD together.
const PAUSE: Duration = Duration::from_millis(1100);
/// How long a server that said it is busy is left alone.
pub(crate) const REST: Duration = Duration::from_secs(31);

pub(crate) fn is_address(url: &str) -> bool {
    let rest = url.strip_prefix("https://").or(url.strip_prefix("http://"));
    rest.is_some_and(|r| !r.is_empty()) && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Servers want to know which program asks. A test says that it is one.
pub(crate) fn agent() -> String {
    std::env::var("EKCAD_AGENT").unwrap_or_else(|_| format!("EKCAD/{} (desktop app for 3D models)", env!("CARGO_PKG_VERSION")))
}

/// The name of the server in an address.
pub(crate) fn host(url: &str) -> &str {
    url.split('/').nth(2).unwrap_or("the server")
}

/// A folder that keeps answers for a while, so that the same is not asked twice.
pub(crate) struct Store(pub PathBuf);
impl Store {
    fn place_of(&self, key: &str) -> PathBuf {
        self.0.join(format!("{:016x}", stamp(key.as_bytes())))
    }
    /// An answer from before, and when it came.
    pub fn known(&self, key: &str, days: u64) -> Option<(Vec<u8>, SystemTime)> {
        let path = self.place_of(key);
        let when = path.metadata().ok()?.modified().ok()?;
        let age = SystemTime::now().duration_since(when).unwrap_or_default();
        (age.as_secs() < days * DAY).then(|| Some((std::fs::read(path).ok()?, when))).flatten()
    }
    pub fn remember(&self, key: &str, bytes: &[u8]) {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let path = self.place_of(key);
        let _ = std::fs::create_dir_all(path.parent().unwrap());
        // Two may write the same at once, and one could be interrupted.
        let partial = path.with_extension(format!("{}-{}", std::process::id(), COUNT.fetch_add(1, Relaxed)));
        if std::fs::write(&partial, bytes).and_then(|()| std::fs::rename(&partial, &path)).is_err() {
            let _ = std::fs::remove_file(partial);
        }
    }
    /// Lets go of what nobody has asked for in a long time.
    pub fn tidy(&self) {
        let Ok(list) = std::fs::read_dir(&self.0) else { return };
        for f in list.flatten() {
            let age = f.metadata().and_then(|m| m.modified()).ok().and_then(|t| SystemTime::now().duration_since(t).ok());
            if age.is_some_and(|a| a.as_secs() > 60 * DAY) {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
}

/// Why `curl` has no answer. What to say about it depends on who asked.
#[derive(Debug)]
pub(crate) enum Silence {
    Stopped,
    /// 404 or 204: there is nothing like that.
    Missing(u32),
    /// 403 or 406: the server does not want to answer.
    Refused(u32),
    Busy,
    /// It cannot be reached, or takes too long.
    Away,
    TooLarge,
    /// Any other number that is not a good one.
    Status(u32),
    /// The network could not be used at all.
    Network(String),
    /// What `curl` said about it.
    Other(String),
}

/// Asks one question. Whether the person has agreed to that is for the caller to know,
/// and also whether to `follow` a server that points to another address.
pub(crate) fn curl(agent: &str, url: &str, form: Option<&str>, follow: bool, most: u64, seconds: u64, stop: &AtomicBool) -> Result<Vec<u8>, Silence> {
    if stop.load(Relaxed) {
        return Err(Silence::Stopped);
    }
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let failed = |e: std::io::Error| Silence::Network(e.to_string());
    let out = std::env::temp_dir().join(format!("ekcad-map-{}-{}", std::process::id(), COUNT.fetch_add(1, Relaxed)));
    #[cfg(windows)]
    let mut c = ekcad_core::system::quiet(ekcad_core::system::own_program(r"System32\curl.exe"));
    #[cfg(not(windows))]
    let mut c = ekcad_core::system::quiet("/usr/bin/curl");
    // First of all: no settings of the person's own.
    c.args(["--disable", "--silent", "--show-error", "--proto", "=https,http", "--connect-timeout", "15"]);
    // The one of Windows cannot unpack answers, so it must not ask for packed ones.
    if cfg!(not(windows)) {
        c.arg("--compressed");
    }
    if follow {
        c.args(["--location", "--max-redirs", "3", "--proto-redir", "=https,http"]);
    }
    c.args(["--max-time", &seconds.to_string(), "--max-filesize", &most.to_string(), "--user-agent", agent, "--write-out", "%{http_code}"]);
    c.arg("--output").arg(&out);
    if form.is_some() {
        c.args(["--data-urlencode", "data@-"]);
    }
    c.args(["--globoff", "--url", url]);
    c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = c.spawn().map_err(failed)?;
    if let (Some(mut pipe), Some(f)) = (child.stdin.take(), form) {
        let _ = pipe.write_all(f.as_bytes());
    }
    let ended = loop {
        match child.try_wait() {
            Ok(Some(_)) => break true,
            Ok(None) if stop.load(Relaxed) => break false,
            Ok(None) => std::thread::sleep(Duration::from_millis(15)),
            Err(_) => break false,
        }
    };
    if !ended {
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_file(&out);
        return Err(Silence::Stopped);
    }
    let told = child.wait_with_output();
    // Without a stated length, only now it is known how much there is.
    let bytes = if out.metadata().is_ok_and(|m| m.len() > most) { None } else { std::fs::read(&out).ok() };
    let _ = std::fs::remove_file(&out);
    let told = told.map_err(failed)?;
    match (told.status.code(), String::from_utf8_lossy(&told.stdout).trim().parse::<u32>().unwrap_or(0)) {
        (Some(0), 200) => bytes.ok_or(Silence::TooLarge),
        (Some(0), code @ (404 | 204)) => Err(Silence::Missing(code)),
        (Some(0), code @ (403 | 406)) => Err(Silence::Refused(code)),
        (Some(0), 429 | 502 | 503 | 504) => Err(Silence::Busy),
        (Some(0), code) => Err(Silence::Status(code)),
        (Some(6 | 7 | 28 | 35), _) => Err(Silence::Away),
        (Some(63), _) => Err(Silence::TooLarge),
        _ => Err(Silence::Other(String::from_utf8_lossy(&told.stderr).trim().into())),
    }
}

/// Why there is no answer.
#[derive(Debug)]
enum Trouble {
    Stopped,
    /// The server has nothing like that.
    Missing,
    Busy,
    /// It cannot be reached.
    Away(String),
    Other(String),
}
type Got<T> = Result<T, Trouble>;

pub struct Fetcher {
    folder: PathBuf,
    store: Store,
    kept: Mutex<Kept>,
    agent: String,
    /// When the last search went out. Whoever holds it is the only one to search.
    searched: Mutex<Option<Instant>>,
    /// The same for questions about the map, and until when to leave the server alone.
    asking: Mutex<Option<Instant>>,
    /// How often in a row there was no picture, and until when none is asked for.
    refused: Mutex<(u32, Option<Instant>)>,
}

/// A place that a search found.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    pub name: String,
    pub at: [f64; 2],
    pub area: Area,
}

impl Fetcher {
    pub fn new(folder: &Path) -> Self {
        let kept = std::fs::read(folder.join("Maps.json")).ok().and_then(|b| serde_json::from_slice::<Kept>(&b).ok()).filter(|k| k.servers.check().is_ok()).unwrap_or_default();
        Self { folder: folder.into(), store: Store(folder.join("Map cache")), kept: Mutex::new(kept), agent: agent(), searched: Mutex::new(None), asking: Mutex::new(None), refused: Mutex::default() }
    }
    fn kept(&self) -> Kept {
        self.kept.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    pub fn agreed(&self) -> bool {
        self.kept().agreed
    }
    pub fn servers(&self) -> Servers {
        self.kept().servers
    }
    fn keep(&self, new: Kept) -> Result<(), String> {
        std::fs::write(self.folder.join("Maps.json"), serde_json::to_vec_pretty(&new).unwrap()).map_err(|e| format!("This could not be kept: {e}"))?;
        *self.kept.lock().unwrap_or_else(|e| e.into_inner()) = new;
        Ok(())
    }
    pub fn agree(&self) -> Result<(), String> {
        self.keep(Kept { agreed: true, ..self.kept() })
    }
    /// Uses other servers. Whether to ask them at all has to be said again.
    pub fn use_servers(&self, servers: Servers) -> Result<(), String> {
        servers.check()?;
        let old = self.kept();
        self.keep(Kept { agreed: old.agreed && old.servers == servers, servers })
    }

    // ---- What was asked before ----

    #[cfg(test)]
    fn place_of(&self, key: &str) -> PathBuf {
        self.store.place_of(key)
    }
    fn known(&self, key: &str, days: u64) -> Option<(Vec<u8>, SystemTime)> {
        self.store.known(key, days)
    }
    fn remember(&self, key: &str, bytes: &[u8]) {
        self.store.remember(key, bytes)
    }
    /// Lets go of what nobody has asked for in a long time.
    pub fn tidy(&self) {
        self.store.tidy()
    }

    // ---- Asking ----

    /// The answer to one question, or why there is none.
    fn ask(&self, url: &str, form: Option<&str>, most: u64, seconds: u64, stop: &AtomicBool) -> Got<Vec<u8>> {
        if !self.agreed() {
            return Err(Trouble::Other("Maps are not switched on yet.".into()));
        }
        let host = host(url);
        curl(&self.agent, url, form, true, most, seconds, stop).map_err(|s| match s {
            Silence::Stopped => Trouble::Stopped,
            // Some servers for pictures refuse what they do not have.
            Silence::Missing(_) | Silence::Refused(403) if form.is_none() => Trouble::Missing,
            Silence::Refused(_) => Trouble::Other(format!("{host} does not want to be asked by EKCAD. Another server can be set below the map.")),
            Silence::Busy => Trouble::Busy,
            Silence::Away => Trouble::Away(format!("{host} cannot be reached. Are you online?")),
            Silence::TooLarge => Trouble::Other(format!("{host} sent more than fits. Choose a smaller area.")),
            Silence::Missing(code) | Silence::Status(code) => Trouble::Other(format!("{host} answered with error {code}.")),
            Silence::Network(e) => Trouble::Other(format!("The network could not be used: {e}")),
            Silence::Other(e) => Trouble::Other(format!("{host} could not be asked: {e}")),
        })
    }

    /// One picture of the map, as it is.
    pub fn tile(&self, (z, x, y): Tile) -> Option<Vec<u8>> {
        if z > 19 || x >= 1 << z || y >= 1 << z {
            return None;
        }
        let url = tile_url(&self.servers().tiles, (z, x, y));
        if let Some((b, _)) = self.known(&url, 7) {
            return Some(b);
        }
        let refused = || self.refused.lock().unwrap_or_else(|e| e.into_inner());
        if refused().1.is_some_and(|until| until > Instant::now()) {
            return None;
        }
        let got = self.ask(&url, None, 2_000_000, 20, &AtomicBool::new(false));
        {
            // A server that says no is left alone, for longer each time.
            let mut r = refused();
            match &got {
                Ok(_) => *r = (0, None),
                Err(Trouble::Away(_) | Trouble::Stopped) => {}
                Err(t) => {
                    r.0 += if matches!(t, Trouble::Busy) { 3 } else { 1 };
                    if r.0 >= 3 {
                        r.1 = Some(Instant::now() + REST * (r.0 / 3).min(20));
                    }
                }
            }
        }
        let bytes = got.ok()?;
        // A page that says sorry is not a picture.
        if !bytes.starts_with(&[0x89, b'P', b'N', b'G']) && !bytes.starts_with(&[0xff, 0xd8]) {
            return None;
        }
        self.remember(&url, &bytes);
        Some(bytes)
    }

    pub fn search(&self, text: &str, stop: &AtomicBool) -> Result<Vec<Place>, String> {
        let text: String = text.trim().chars().filter(|c| !c.is_control()).take(200).collect();
        if text.is_empty() {
            return Ok(vec![]);
        }
        let base = self.servers().search;
        let url = format!("{base}{}format=jsonv2&limit=6&q={}", if base.contains('?') { "&" } else { "?" }, escaped(&text));
        let bytes = match self.known(&url, 30) {
            Some((b, _)) => b,
            None => {
                // One after the other, with a pause in between, even if it is typed quickly.
                let mut last = self.searched.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(wait) = last.and_then(|l| PAUSE.checked_sub(l.elapsed())) {
                    std::thread::sleep(wait);
                }
                let got = self.ask(&url, None, 2_000_000, 20, stop);
                *last = Some(Instant::now());
                let bytes = got.map_err(|t| said(t, "The search is busy. Try again in a minute."))?;
                // What cannot be read is not kept.
                places(&bytes)?;
                self.remember(&url, &bytes);
                bytes
            }
        };
        places(&bytes)
    }

    /// All that is known about an area. `tell` hears what it is doing.
    pub fn land(&self, area: &Area, stop: &AtomicBool, tell: &dyn Fn(&str)) -> Result<Land, String> {
        area.check()?;
        tell("Getting streets and buildings");
        let ask = question(area);
        let server = self.servers().map;
        let key = format!("{server} {ask}");
        let (raw, when) = match self.known(&key, 14) {
            Some((b, when)) => (overpass(&b)?, when),
            None => {
                let mut until = self.asking.lock().unwrap_or_else(|e| e.into_inner());
                if until.is_some_and(|u| u > Instant::now()) {
                    return Err("The map server is busy. Try again in half a minute.".into());
                }
                let mut got = self.ask(&server, Some(&ask), 300_000_000, 150, stop);
                if matches!(got, Err(Trouble::Busy)) {
                    // It wants half a minute of peace, also from whoever stops this and
                    // asks again. After that once more, and no further.
                    *until = Some(Instant::now() + REST);
                    tell("The map server is busy. Trying again in half a minute");
                    let start = Instant::now();
                    while start.elapsed() < REST && !stop.load(Relaxed) {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    tell("Getting streets and buildings");
                    got = if stop.load(Relaxed) { Err(Trouble::Stopped) } else { self.ask(&server, Some(&ask), 300_000_000, 150, stop) };
                    if matches!(got, Err(Trouble::Busy)) {
                        *until = Some(Instant::now() + REST);
                    }
                }
                let bytes = got.map_err(|t| said(t, "The map server is too busy now. Try again later, or choose a smaller area."))?;
                *until = None;
                let raw = overpass(&bytes)?;
                self.remember(&key, &bytes);
                (raw, SystemTime::now())
            }
        };
        let things = things(raw, area);
        if stop.load(Relaxed) {
            return Err(String::new());
        }
        tell("Getting the heights of the ground");
        let (heights, heights_by) = match self.heights(area, stop) {
            Ok((h, by)) => (Some(h), by),
            // Without them the ground is flat, and the model says so.
            Err(Trouble::Stopped) => return Err(String::new()),
            Err(_) => (None, String::new()),
        };
        Ok(Land { area: *area, taken: day(when), heights, heights_by, missing: 0, things })
    }

    pub fn heights_of(&self, area: &Area, stop: &AtomicBool) -> Option<(Heights, String)> {
        self.heights(area, stop).ok()
    }

    fn heights(&self, area: &Area, stop: &AtomicBool) -> Got<(Heights, String)> {
        let servers = self.servers();
        let own = Servers::default();
        let credit = |url: &str| -> String {
            if url == own.heights { HEIGHTS_BY.into() } else if url == own.other_heights { OTHER_HEIGHTS_BY.into() } else { format!("Heights: {}", url.split('/').nth(2).unwrap_or(url)) }
        };
        // Always all from one server, because each measures in its own way.
        let mut last = Trouble::Missing;
        for (url, pixels, deepest, everywhere) in [(&servers.heights, 512, 16, 12), (&servers.other_heights, 256, 15, 15)] {
            let mut deep = deepest;
            loop {
                let list = terrain::tiles(area, pixels, deep);
                let z = list[0].0;
                match self.height_tiles(url, &list, stop) {
                    Ok(got) => match terrain::heights(area, &got) {
                        Ok(h) => return Ok((h, credit(url))),
                        Err(e) => last = Trouble::Other(e),
                    },
                    Err(Trouble::Stopped) => return Err(Trouble::Stopped),
                    // Close up there are heights only for some countries.
                    Err(Trouble::Missing) if z > everywhere => {
                        deep = z - 1;
                        continue;
                    }
                    Err(t) => last = t,
                }
                break;
            }
        }
        Err(last)
    }

    fn height_tiles(&self, url: &str, list: &[Tile], stop: &AtomicBool) -> Got<HashMap<Tile, Picture>> {
        let one = |t: &Tile| -> Got<(Tile, Picture)> {
            let at = tile_url(url, *t);
            let bytes = match self.known(&at, 60) {
                Some((b, _)) => b,
                None => {
                    let b = as_png(self.ask(&at, None, 8_000_000, 40, stop)?)?;
                    self.remember(&at, &b);
                    b
                }
            };
            let picture = terrain::picture(&bytes).map_err(Trouble::Other)?;
            Ok((*t, picture))
        };
        // The first one tells whether there is anything this close.
        let mut got = HashMap::from([one(&list[list.len() / 2])?]);
        for some in list.chunks(4) {
            let made: Vec<Got<(Tile, Picture)>> = std::thread::scope(|s| {
                let all: Vec<_> = some.iter().filter(|t| !got.contains_key(*t)).map(|t| s.spawn(|| one(t))).collect();
                all.into_iter().map(|h| h.join().unwrap_or(Err(Trouble::Missing))).collect()
            });
            for m in made {
                let (t, p) = m?;
                got.insert(t, p);
            }
        }
        Ok(got)
    }
}

fn said(t: Trouble, busy: &str) -> String {
    match t {
        // Whoever stopped it knows.
        Trouble::Stopped => String::new(),
        Trouble::Busy => busy.into(),
        Trouble::Missing => "The server has nothing there.".into(),
        Trouble::Away(e) | Trouble::Other(e) => e,
    }
}

/// A day as it is written, where the computer is.
#[cfg(windows)]
fn day(when: SystemTime) -> String {
    let here = time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC);
    let day = time::OffsetDateTime::from(when).to_offset(here).date();
    format!("{:04}-{:02}-{:02}", day.year(), u8::from(day.month()), day.day())
}
#[cfg(not(windows))]
fn day(when: SystemTime) -> String {
    let seconds = when.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs();
    let out = std::process::Command::new("/bin/date").args(["-r", &seconds.to_string(), "+%Y-%m-%d"]).output();
    out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default()
}

fn tile_url(url: &str, (z, x, y): Tile) -> String {
    url.replace("{z}", &z.to_string()).replace("{x}", &x.to_string()).replace("{y}", &y.to_string())
}

pub(crate) fn escaped(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn places(bytes: &[u8]) -> Result<Vec<Place>, String> {
    #[derive(Deserialize)]
    struct Found {
        display_name: String,
        lat: String,
        lon: String,
        /// South, north, west and east.
        boundingbox: Option<[String; 4]>,
    }
    let list: Vec<Found> = serde_json::from_slice(bytes).map_err(|_| "The search sent something that is not a list of places.")?;
    let number = |t: &String| t.parse::<f64>().ok().filter(|v| v.is_finite());
    Ok(list.into_iter().filter_map(|f| {
        let at = [number(&f.lat)?, number(&f.lon)?];
        let area = f.boundingbox.and_then(|b| Some(Area { south: number(&b[0])?, north: number(&b[1])?, west: number(&b[2])?, east: number(&b[3])? }));
        Some(Place { name: f.display_name.chars().take(300).collect(), at, area: area.unwrap_or(Area { south: at[0], north: at[0], west: at[1], east: at[1] }) })
    }).collect())
}

/// Windows has no program for this kind of picture.
#[cfg(windows)]
fn as_png(bytes: Vec<u8>) -> Got<Vec<u8>> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return Ok(bytes);
    }
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(&bytes), image::ImageFormat::WebP);
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(8192), Some(8192));
    reader.limits(limits);
    let mut out = std::io::Cursor::new(vec![]);
    let made = reader.decode().and_then(|p| p.to_rgb8().write_to(&mut out, image::ImageFormat::Png));
    made.map_err(|_| Trouble::Other("The server for heights sent something else.".into()))?;
    Ok(out.into_inner())
}

/// The Mac itself reads the kind of picture that EKCAD cannot.
#[cfg(not(windows))]
fn as_png(bytes: Vec<u8>) -> Got<Vec<u8>> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return Ok(bytes);
    }
    let bad = |_| Trouble::Other("The server for heights sent something else.".into());
    if !bytes.starts_with(b"RIFF") {
        return Err(bad(()));
    }
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let base = std::env::temp_dir().join(format!("ekcad-tile-{}-{}", std::process::id(), COUNT.fetch_add(1, Relaxed)));
    let (from, to) = (base.with_extension("webp"), base.with_extension("png"));
    let made = std::fs::write(&from, &bytes).map_err(|_| ()).and_then(|()| {
        let done = std::process::Command::new("/usr/bin/sips").args(["-s", "format", "png"]).arg(&from).arg("--out").arg(&to).stdout(Stdio::null()).stderr(Stdio::null()).status();
        done.ok().filter(|s| s.success()).and_then(|_| std::fs::read(&to).ok()).ok_or(())
    });
    let _ = std::fs::remove_file(from);
    let _ = std::fs::remove_file(to);
    made.map_err(bad)
}

/// The same, for whoever draws the map.
#[derive(Clone)]
pub struct Atlas(pub Option<Arc<Fetcher>>);
impl std::fmt::Debug for Atlas {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Atlas")
    }
}
impl Default for Atlas {
    fn default() -> Self {
        Self(None)
    }
}
impl PartialEq for Atlas {
    fn eq(&self, other: &Self) -> bool {
        self.0.is_some() == other.0.is_some()
    }
}
impl Atlas {
    /// A picture of the map that a web page can show.
    pub fn tile(&self, z: u32, x: u32, y: u32) -> Option<String> {
        let bytes = self.0.as_ref()?.tile((z, x, y))?;
        let kind = if bytes[0] == 0xff { "jpeg" } else { "png" };
        Some(format!("data:image/{kind};base64,{}", crate::engine::base64(&bytes)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_are_checked_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let f = Fetcher::new(dir.path());
        assert!(!f.agreed() && f.tile((3, 1, 1)).is_none() && f.tile((3, 9, 1)).is_none());
        assert!(f.search("Bern", &AtomicBool::new(false)).unwrap_err().contains("not switched on"));
        f.agree().unwrap();
        assert!(Fetcher::new(dir.path()).agreed());
        for bad in ["file:///etc/passwd", "https://", "https://a b", "overpass"] {
            assert!(f.use_servers(Servers { map: bad.into(), ..Default::default() }).is_err(), "{bad}");
        }
        assert!(f.use_servers(Servers { tiles: "https://a/b.png".into(), ..Default::default() }).is_err());
        // Another server is another question to the person.
        f.use_servers(Servers { map: "http://localhost:1/x".into(), ..Default::default() }).unwrap();
        assert!(!f.agreed() && Fetcher::new(dir.path()).servers().map.ends_with(":1/x"));
    }

    #[test]
    fn places_are_read() {
        let found = places(br#"[{"display_name":"Bern","lat":"46.9","lon":"7.4","boundingbox":["46.8","47.0","7.3","7.5"]},{"display_name":"x","lat":"no","lon":"7"}]"#).unwrap();
        assert_eq!((found.len(), found[0].area.north, found[0].area.west), (1, 47.0, 7.3));
        assert!(places(b"<html>").is_err());
        assert_eq!(escaped("Z\u{fc}rich & 1"), "Z%C3%BCrich%20%26%201");
        assert_eq!(tile_url("a/{z}/{x}/{y}", (3, 2, 1)), "a/3/2/1");
    }

    #[test]
    fn a_server_that_says_no_is_left_alone() {
        use std::io::Read;
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let asked = std::sync::Arc::new(AtomicU64::new(0));
        let count = asked.clone();
        std::thread::spawn(move || {
            for s in server.incoming().flatten() {
                let mut s = s;
                let _ = s.read(&mut [0; 4096]);
                count.fetch_add(1, Relaxed);
                let _ = s.write_all(b"HTTP/1.1 429 No\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let f = Fetcher::new(dir.path());
        let own = Servers { tiles: format!("http://127.0.0.1:{port}/{{z}}/{{x}}/{{y}}"), map: format!("http://127.0.0.1:{port}/map"), ..Default::default() };
        f.use_servers(own).unwrap();
        f.agree().unwrap();
        assert!((0..4).all(|x| f.tile((3, x, 1)).is_none()));
        assert_eq!(asked.load(Relaxed), 1);
        // Whoever stops while it rests cannot ask again at once either.
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let other = stop.clone();
        std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(700)); other.store(true, Relaxed); });
        let area = Area::around(48.0, 11.0, glam::DVec2::splat(500.0));
        assert_eq!(f.land(&area, &stop, &|_| {}).unwrap_err(), "");
        assert!(f.land(&area, &AtomicBool::new(false), &|_| {}).unwrap_err().contains("half a minute"));
        assert_eq!(asked.load(Relaxed), 2);
    }

    #[test]
    fn old_answers_get_no_younger() {
        let dir = tempfile::tempdir().unwrap();
        let f = Fetcher::new(dir.path());
        f.remember("a", b"1");
        let old = SystemTime::now() - Duration::from_secs(10 * DAY);
        std::fs::File::options().write(true).open(f.place_of("a")).unwrap().set_modified(old).unwrap();
        assert!(f.known("a", 7).is_none());
        let (_, when) = f.known("a", 14).unwrap();
        assert!(day(when) < day(SystemTime::now()) && day(when).len() == 10);
    }
}
