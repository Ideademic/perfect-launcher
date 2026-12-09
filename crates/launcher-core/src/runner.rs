//! Run the game under its own app identity instead of "java".
//!
//! macOS files a process under the bundle its executable sits in, so a game
//! started from the JDK's `bin/java` shows up as "java" (bundle ID
//! `net.java.openjdk.java`) in Screen Time, the Dock and Activity Monitor.
//! We make a tiny `Minecraft (PL).app` whose executable is a symlink to the
//! chosen `java`; running the symlink keeps the game a plain child process
//! (pipes, PID, Rosetta all unchanged) but under our bundle ID.
//!
//! On Windows the same idea is a copy of `javaw.exe` named `Minecraft (PL).exe`
//! next to the original (it finds its DLLs and JRE relative to itself). That
//! needs the Java's `bin` folder to be writable; when it isn't (e.g. a Java in
//! Program Files) we run `javaw.exe` as before.
//!
//! Every step is best effort: on any failure the caller gets the plain `java`.

use crate::paths::Paths;
use std::path::{Path, PathBuf};

pub const NAME: &str = "Minecraft (PL)";
pub const BUNDLE_ID: &str = "com.ideademic.perfect-launcher-runner";

/// The program to run in place of `java`, and whether it's the runner.
pub fn program(paths: &Paths, java: &Path, icon_icns: Option<&[u8]>) -> (PathBuf, bool) {
    match make(paths, java, icon_icns) {
        Ok(p) => (p, true),
        Err(e) => {
            tracing::warn!("couldn't set up the {NAME} runner, using java directly: {e}");
            (java.to_path_buf(), false)
        }
    }
}

#[cfg(target_os = "macos")]
fn make(paths: &Paths, java: &Path, icon_icns: Option<&[u8]>) -> std::io::Result<PathBuf> {
    use sha1::{Digest, Sha1};
    // One bundle per Java, so two instances on different Javas never race on one symlink.
    let key = hex::encode(&Sha1::digest(java.to_string_lossy().as_bytes())[..6]);
    let app = paths.root.join("runner").join(key).join(format!("{NAME}.app"));
    let contents = app.join("Contents");
    let exe = contents.join("MacOS").join(NAME);
    std::fs::create_dir_all(exe.parent().unwrap())?;
    write_if_changed(&contents.join("Info.plist"), info_plist(icon_icns.is_some()).as_bytes())?;
    if let Some(icon) = icon_icns {
        std::fs::create_dir_all(contents.join("Resources"))?;
        write_if_changed(&contents.join("Resources").join("icon.icns"), icon)?;
    }
    if std::fs::read_link(&exe).ok().as_deref() != Some(java) {
        let _ = std::fs::remove_file(&exe);
        std::os::unix::fs::symlink(java, &exe)?;
    }
    Ok(exe)
}

#[cfg(windows)]
fn make(_paths: &Paths, java: &Path, _icon: Option<&[u8]>) -> std::io::Result<PathBuf> {
    let dir = java.parent().ok_or_else(|| std::io::Error::other("java has no folder"))?;
    let exe = dir.join(format!("{NAME}.exe"));
    let same = |a: &Path, b: &Path| -> bool {
        match (std::fs::metadata(a), std::fs::metadata(b)) {
            (Ok(a), Ok(b)) => a.len() == b.len() && a.modified().ok() <= b.modified().ok(),
            _ => false,
        }
    };
    // Refresh the copy when the Java was updated in place.
    if !same(java, &exe) {
        let tmp = dir.join(format!("{NAME}.exe.tmp"));
        std::fs::copy(java, &tmp)?;
        if let Err(e) = std::fs::rename(&tmp, &exe) { let _ = std::fs::remove_file(&tmp); return Err(e); }
    }
    Ok(exe)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn make(_paths: &Paths, _java: &Path, _icon: Option<&[u8]>) -> std::io::Result<PathBuf> {
    Err(std::io::Error::other("not supported on this platform"))
}

#[cfg(target_os = "macos")]
fn write_if_changed(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if std::fs::read(path).ok().as_deref() == Some(data) { return Ok(()); }
    std::fs::write(path, data)
}

#[cfg(any(target_os = "macos", test))]
fn info_plist(icon: bool) -> String {
    let icon = if icon { "\n  <key>CFBundleIconFile</key><string>icon</string>" } else { "" };
    format!(r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>{NAME}</string>
  <key>CFBundleIdentifier</key><string>{BUNDLE_ID}</string>
  <key>CFBundleName</key><string>{NAME}</string>
  <key>CFBundleDisplayName</key><string>{NAME}</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
  <key>NSHighResolutionCapable</key><true/>{icon}
</dict>
</plist>
"#)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plist_has_identity() {
        let p = info_plist(true);
        assert!(p.contains(BUNDLE_ID) && p.contains("public.app-category.utilities") && p.contains("<string>Minecraft (PL)</string>"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn makes_symlinked_bundle() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        let java = dir.path().join("java");
        std::fs::write(&java, b"x").unwrap();
        let (exe, ok) = program(&paths, &java, None);
        assert!(ok);
        assert!(exe.ends_with("Minecraft (PL).app/Contents/MacOS/Minecraft (PL)"));
        assert_eq!(std::fs::read_link(&exe).unwrap(), java);
        // Idempotent.
        assert_eq!(program(&paths, &java, None).0, exe);
    }
}
