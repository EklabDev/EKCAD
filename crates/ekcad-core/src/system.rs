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
    fn long_windows_paths_are_told_the_usual_way() {
        assert_eq!(usual(r"\\?\C:\Users\me\a.scad").as_deref(), Some(r"C:\Users\me\a.scad"));
        assert_eq!(usual(r"\\?\UNC\server\share\a.scad").as_deref(), Some(r"\\server\share\a.scad"));
        assert_eq!(usual(r"\\?\Volume{1}\a"), None);
        assert_eq!(usual(&format!(r"\\?\C:\{}", "a".repeat(300))), None);
    }
}
