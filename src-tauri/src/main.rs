//! The app: one window holding a native 3D view with web panels on top.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(target_os = "macos")]
mod native_view;
#[cfg(windows)]
#[path = "native_view_windows.rs"]
mod native_view;

use ekcad_view::engine::{Catalog, Command, Now, Outlines, Pictures, State, Track};
use ekcad_core::mechanism::Ratio;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;
use std::sync::{Arc, Mutex, OnceLock};
#[cfg(target_os = "macos")]
use tauri::menu::{Menu, MenuItem};
use tauri::{Emitter, Manager};

#[derive(Default, Clone)]
struct Engine {
    inbox: Arc<OnceLock<Result<Sender<Command>, String>>>,
    latest: Arc<Mutex<State>>,
}

/// Commands arrive in batches, in the order the interface made them.
#[tauri::command]
fn send(engine: tauri::State<Engine>, commands: Vec<Command>) -> Result<(), String> {
    match engine.inbox.get() {
        Some(Ok(inbox)) => {
            commands.into_iter().try_for_each(|c| inbox.send(c)).map_err(|_| "The 3D engine has stopped. Restart EKCAD.".into())
        }
        Some(Err(e)) => Err(e.clone()),
        None => Err("starting".into()),
    }
}

#[tauri::command]
fn state(engine: tauri::State<Engine>) -> State {
    engine.latest.lock().unwrap().clone()
}

/// The outlines of the open sign. They are too large to go with every state.
#[tauri::command(async)]
fn outlines(engine: tauri::State<Engine>) -> Outlines {
    let flat = engine.latest.lock().unwrap().flat.clone();
    flat.outlines()
}

/// The picture of the open lithophane, whole and in front of a light.
#[tauri::command(async)]
fn pictures(engine: tauri::State<Engine>) -> Pictures {
    let lit = engine.latest.lock().unwrap().lit.clone();
    lit.pictures()
}

/// The text of one file of the open SCAD script, and its stamp.
#[tauri::command(async)]
fn code(engine: tauri::State<Engine>, file: String) -> Option<(String, String)> {
    let code = engine.latest.lock().unwrap().code.clone();
    code.read(&file)
}

/// A piece of the map, as a picture for the page.
#[tauri::command(async)]
fn map_tile(engine: tauri::State<Engine>, z: u32, x: u32, y: u32) -> Option<String> {
    let atlas = engine.latest.lock().unwrap().atlas.clone();
    atlas.tile(z, x, y)
}

/// Opens one of the pages about the maps or the molecules in the browser. The page cannot ask for others.
#[tauri::command]
fn show_page(page: &str) -> Result<(), String> {
    let url = match page {
        "copyright" => "https://www.openstreetmap.org/copyright",
        "fix" => "https://www.openstreetmap.org/fixthemap",
        "tiles" => "https://operations.osmfoundation.org/policies/tiles/",
        "search" => "https://operations.osmfoundation.org/policies/nominatim/",
        "map" => "https://overpass.private.coffee/",
        "heights" => "https://mapterhorn.com/attribution",
        "proteins" => "https://www.rcsb.org/pages/policies",
        "compounds" => "https://pubchem.ncbi.nlm.nih.gov/docs/about",
        _ => return Err("There is no such page.".into()),
    };
    ekcad_core::system::show_page(url).map_err(|e| e.to_string())
}

/// Where the open mechanism is at this moment.
#[tauri::command]
fn pose(engine: tauri::State<Engine>) -> Now {
    engine.latest.lock().unwrap().bench.now()
}

/// Where the view looks from: yaw and pitch.
#[tauri::command]
fn look(engine: tauri::State<Engine>) -> [f32; 2] {
    engine.latest.lock().unwrap().look.get()
}

/// The ways that marked pivots take.
#[tauri::command]
fn tracks(engine: tauri::State<Engine>) -> Vec<Track> {
    engine.latest.lock().unwrap().bench.tracks().to_vec()
}

/// Tooth counts for a wanted ratio.
#[tauri::command(async)]
fn ratios(target: f64, least: u32, most: u32, stages: usize) -> Vec<Ratio> {
    ekcad_core::mechanism::ratios(target, least, most, stages)
}

/// Finding all fonts takes a moment, so the window must not wait for it.
#[tauri::command(async)]
fn catalog() -> Catalog {
    ekcad_view::engine::catalog()
}

/// Whose EKCAD is, and what others made that is inside it.
#[tauri::command(async)]
fn licenses() -> [(&'static str, &'static str); 5] {
    [
        ("EKCAD", include_str!("../../LICENSE.md")),
        ("Parts made by others", include_str!("../../licenses/included-parts.txt")),
        ("Open CASCADE: LGPL 2.1", include_str!("../../licenses/OpenCASCADE-LGPL-2.1.txt")),
        ("Open CASCADE: exception", include_str!("../../licenses/OpenCASCADE-exception.txt")),
        ("Using another Open CASCADE", include_str!("../../licenses/changing-the-kernel.md")),
    ]
}

#[derive(serde::Serialize)]
struct AiSetup {
    program: String,
    /// It runs from a place that is gone later: a disk image, or a copy that
    /// the system made because it was just downloaded.
    moves: bool,
}

/// What an AI app has to start.
#[tauri::command]
fn ai_setup() -> Result<AiSetup, String> {
    let program = std::env::current_exe().map_err(|e| e.to_string())?.display().to_string();
    let moves = program.contains("/AppTranslocation/") || program.starts_with("/Volumes/");
    Ok(AiSetup { program, moves })
}

/// Shows the folder with saved parts in the Finder or the Explorer.
#[tauri::command]
fn show_parts(app: tauri::AppHandle) -> Result<(), String> {
    let folder = app.path().app_data_dir().map_err(|e| e.to_string())?.join("Parts");
    ekcad_core::system::show_folder(&folder).map_err(|e| e.to_string())
}

/// Gives the engine time to keep unsaved work before the app goes away.
fn keep_work(engine: &Engine) {
    if let Some(Ok(inbox)) = engine.inbox.get() {
        let (reply, done) = channel();
        if inbox.send(Command::Quit { reply }).is_ok() {
            let _ = done.recv_timeout(Duration::from_secs(15));
        }
    }
}

/// The usual menus of a Mac app, but Undo and Redo go to the design.
/// Windows has no menu bar here: the page takes the keys itself.
#[cfg(target_os = "macos")]
fn menu(app: &tauri::AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::default(app)?;
    for item in menu.items()? {
        let Some(edit) = item.as_submenu().filter(|m| m.text().is_ok_and(|t| t == "Edit")) else { continue };
        // The first two are the ones for text fields.
        edit.remove_at(0)?;
        edit.remove_at(0)?;
        edit.insert(&MenuItem::with_id(app, "undo", "Undo", true, Some("Cmd+Z"))?, 0)?;
        edit.insert(&MenuItem::with_id(app, "redo", "Redo", true, Some("Shift+Cmd+Z"))?, 1)?;
    }
    Ok(menu)
}

/// An AI app started this program to talk to the EKCAD that is open.
fn help_ai() -> Result<(), String> {
    // The same folder that the window uses.
    #[cfg(windows)]
    let all = std::env::var_os("APPDATA").map(std::path::PathBuf::from);
    #[cfg(not(windows))]
    let all = std::env::home_dir().map(|h| h.join("Library/Application Support"));
    ekcad_ai::run(all.ok_or("There is no home folder.")?.join(IDENTIFIER))
}

/// The same as in tauri.conf.json.
const IDENTIFIER: &str = "com.eklab.ekcad";

fn main() {
    if std::env::args().nth(1).is_some_and(|a| a == "--mcp") {
        if let Err(e) = help_ai() {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = builder.menu(menu);
    builder
        .on_menu_event(|app, event| {
            if ["undo", "redo"].contains(&event.id().as_ref()) {
                let _ = app.emit("edit", event.id().as_ref());
            }
        })
        .plugin(tauri_plugin_dialog::init())
        .manage(Engine::default())
        .invoke_handler(tauri::generate_handler![send, state, outlines, pictures, map_tile, show_page, code, pose, look, tracks, ratios, catalog, licenses, ai_setup, show_parts])
        .setup(|app| {
            let window = app.get_webview_window("main").expect("the main window is in tauri.conf.json");
            let engine = app.state::<Engine>().inner().clone();
            let handle = app.handle().clone();
            let folder = app.path().app_data_dir()?;
            let latest = engine.latest.clone();
            let publish = move |s: &State| {
                *latest.lock().unwrap() = s.clone();
                let _ = handle.emit("state", s);
            };
            #[cfg(target_os = "macos")]
            window.with_webview(move |webview| {
                let _ = engine.inbox.set(native_view::attach(webview.inner(), folder, publish));
            })?;
            #[cfg(windows)]
            let _ = engine.inbox.set(native_view::attach(&window, folder, publish));
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("EKCAD could not start")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                keep_work(app.state::<Engine>().inner());
            }
        });
}
