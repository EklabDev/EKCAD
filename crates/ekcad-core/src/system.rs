//! What differs between a Mac and a Windows PC, apart from the window itself.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

/// This computer, in a sentence.
pub const HERE: &str = if cfg!(windows) { "this PC" } else { "this Mac" };

/// The real place of a file, with all links followed.
pub fn real(path: &Path) -> std::io::Result<PathBuf> {
    let real = path.canonicalize()?;
    #[cfg(windows)]
    if let Some(text) = real.to_str() {
        return Ok(usual(text).map_or(real.clone(), PathBuf::from));
    }
    Ok(real)
}

/// Windows answers with `\\?\C:\…`, which other programs do not understand.
#[cfg(any(windows, test))]
fn usual(text: &str) -> Option<String> {
    // Only this long form can stand for longer paths.
    if text.len() >= 260 {
        return None;
    }
    let rest = text.strip_prefix(r"\\?\")?;
    match rest.strip_prefix(r"UNC\") {
        Some(share) => Some(format!(r"\\{share}")),
        None => (rest.as_bytes().get(1) == Some(&b':')).then(|| rest.to_string()),
    }
}

/// A program that works out of sight. Windows would open a black window for it.
pub fn quiet(program: impl AsRef<OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // CREATE_NO_WINDOW
    command
}

/// A program that belongs to Windows itself.
#[cfg(windows)]
pub fn own_program(name: &str) -> PathBuf {
    std::env::var_os("SystemRoot").map_or(PathBuf::from(r"C:\Windows"), PathBuf::from).join(name)
}

/// Signs that a file cannot have in its name.
pub const NOT_IN_NAMES: &[char] = if cfg!(windows) { &['/', ':', '\\', '"', '?', '*', '<', '>', '|'] } else { &['/', ':'] };
/// Said when a file cannot have the wanted name.
pub const OTHER_NAME: &str = if cfg!(windows) {
    "Choose another name. It cannot be empty, start with a dot, or contain / : \\ \" ? * < > or |, and Windows keeps a few names such as Con and Aux for itself."
} else {
    "Choose another name. It cannot be empty, start with a dot, or contain / or :."
};

/// Whether a file can have this name, with an ending behind it.
pub fn can_be_file(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(NOT_IN_NAMES) && name.len() < 100 && !(cfg!(windows) && is_device(name))
}

/// Windows has kept these names since the days of DOS, with any ending.
fn is_device(name: &str) -> bool {
    let name = name.split('.').next().unwrap_or_default().trim().to_ascii_uppercase();
    let numbered = |of: &str| name.strip_prefix(of).is_some_and(|n| n.len() == 1 && n.bytes().all(|b| b.is_ascii_digit()));
    ["CON", "PRN", "AUX", "NUL"].contains(&name.as_str()) || numbered("COM") || numbered("LPT")
}

/// The folders for everything: the home folder and the usual ones in it. On
/// Windows those can be elsewhere, such as in OneDrive.
pub fn broad_folders() -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::env::home_dir().into_iter().flat_map(|h| ["", "Downloads", "Desktop", "Documents"].map(|n| h.join(n))).chain(std::env::home_dir().map(|h| h.join("Documents/OpenSCAD"))).collect();
    #[cfg(windows)]
    all.extend([dirs::download_dir(), dirs::desktop_dir(), dirs::document_dir()].into_iter().flatten());
    all.extend(documents().map(|d| d.join("OpenSCAD")));
    all
}

/// Where documents are. OpenSCAD looks for its libraries there.
pub fn documents() -> Option<PathBuf> {
    #[cfg(windows)]
    if let Some(moved) = dirs::document_dir() {
        return Some(moved);
    }
    std::env::home_dir().map(|h| h.join("Documents"))
}

/// Opens a page in the browser.
pub fn show_page(url: &str) -> std::io::Result<()> {
    #[cfg(windows)]
    return Command::new(own_program(r"System32\rundll32.exe")).args(["url.dll,FileProtocolHandler", url]).status().map(|_| ());
    #[cfg(not(windows))]
    Command::new("open").arg(url).status().map(|_| ())
}

/// Shows a folder in the Finder or the Explorer.
pub fn show_folder(folder: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    return Command::new(own_program("explorer.exe")).arg(folder).spawn().map(|_| ());
    #[cfg(not(windows))]
    Command::new("open").arg(folder).status().map(|_| ())
}

/// The folders where Windows programs are, the usual one first.
#[cfg(windows)]
pub fn programs() -> Vec<PathBuf> {
    let own = std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Programs"));
    ["ProgramW6432", "ProgramFiles"].iter().filter_map(std::env::var_os).map(PathBuf::from).chain(own).collect()
}

/// Opens a file in Bambu Studio. Says whether that worked.
pub fn open_in_bambu(path: &Path) -> bool {
    #[cfg(windows)]
    return programs().iter().map(|p| p.join(r"Bambu Studio\bambu-studio.exe")).find(|p| p.is_file()).is_some_and(|p| Command::new(p).arg(path).spawn().is_ok());
    #[cfg(not(windows))]
    Command::new("open").args(["-a", "BambuStudio"]).arg(path).status().is_ok_and(|s| s.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_windows_keeps_are_known() {
        assert!(["con", "NUL.old", "com1", "LPT9"].iter().all(|n| is_device(n)));
        assert!(["Cone", "COM", "COM10", "Lid"].iter().all(|n| !is_device(n)));
        assert!(can_be_file("Lid 2") && !can_be_file("a/b") && !can_be_file(".x") && !can_be_file(""));
    }

    #[test]
    fn long_windows_paths_are_told_the_usual_way() {
        assert_eq!(usual(r"\\?\C:\Users\me\a.scad").as_deref(), Some(r"C:\Users\me\a.scad"));
        assert_eq!(usual(r"\\?\UNC\server\share\a.scad").as_deref(), Some(r"\\server\share\a.scad"));
        assert_eq!(usual(r"\\?\Volume{1}\a"), None);
        assert_eq!(usual(&format!(r"\\?\C:\{}", "a".repeat(300))), None);
    }
}
