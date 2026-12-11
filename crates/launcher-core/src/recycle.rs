//! Things the person deletes (instances, worlds, screenshots, content files,
//! backups) go to the Trash (macOS) or Recycle Bin (Windows), so a misclick
//! never loses anything. Files the launcher replaces itself (an old mod
//! version after an update) are still removed directly.

use crate::{Error, Result};
use std::path::Path;

/// What the system calls it, for messages: "Trash" or "Recycle Bin".
pub const BIN: &str = if cfg!(windows) { "Recycle Bin" } else { "Trash" };

/// Move a file or folder to the Trash. Nothing there is fine.
pub fn remove(path: &Path) -> Result<()> {
    if std::fs::symlink_metadata(path).is_err() { return Ok(()); }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string());
    put(path).map_err(|e| Error::Other(format!("Couldn't move {name} to the {BIN}: {e}")))
}

// Tests must never fill the real Trash.
#[cfg(not(test))]
fn put(path: &Path) -> std::result::Result<(), String> {
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut ctx = trash::TrashContext::default();
    // The trash crate's macOS default scripts Finder (for "Put Back"), which makes macOS
    // ask to let Perfect Launcher control Finder. NSFileManager moves it without asking.
    #[cfg(target_os = "macos")]
    {
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        ctx.set_delete_method(DeleteMethod::NsFileManager);
    }
    ctx.delete(path).map_err(|e| e.to_string())
}

#[cfg(test)]
fn put(path: &Path) -> std::result::Result<(), String> {
    let r = if std::fs::symlink_metadata(path).map(|m| m.is_dir()).unwrap_or(false) { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
    r.map_err(|e| e.to_string())
}
