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
//! On Linux the game runs through a symlink named `Minecraft (PL)` (the process
//! name system monitors show), with `SDL_APP_ID` / `RESOURCE_NAME` set to our id
//! so the window's app id (Wayland) and WM_CLASS (X11) name it, and a hidden
//! `<id>.desktop` entry gives docks and task switchers its name and icon.
//!
//! Every step is best effort: on any failure the caller gets the plain `java`.

use crate::paths::Paths;
use std::path::{Path, PathBuf};

pub const NAME: &str = "Minecraft (PL)";
pub const BUNDLE_ID: &str = "com.ideademic.perfect-launcher-runner";

/// Environment for the game process: on Linux, the window's app id for SDL
/// (Minecraft 1.21.5+, Wayland and X11) and GLFW (older versions, X11 instance name).
pub fn env() -> &'static [(&'static str, &'static str)] {
    if cfg!(target_os = "linux") { &[("SDL_APP_ID", BUNDLE_ID), ("RESOURCE_NAME", BUNDLE_ID)] } else { &[] }
}

/// Minecraft's own icon for the version being launched, from its asset index
/// (`icons/minecraft.icns` on macOS, `icons/icon_256x256.png` on Linux; the
/// snapshot variants for snapshots), so the runner shows the real game icon.
pub fn minecraft_icon(paths: &Paths, r: &crate::install::Resolved) -> Option<Vec<u8>> {
    let file = if cfg!(target_os = "macos") { "minecraft.icns" } else if cfg!(target_os = "linux") { "icon_256x256.png" } else { return None };
    let index = r.assets_index.as_ref()?;
    let snapshot = r.version.kind != "release" && !r.version.kind.is_empty();
    let keys = if snapshot { vec![format!("icons/snapshot/{file}"), format!("icons/{file}")] } else { vec![format!("icons/{file}")] };
    keys.iter().find_map(|k| index.objects.get(k)).and_then(|o| std::fs::read(paths.asset_object(&o.hash)).ok())
}

/// The program to run in place of `java`, and whether it's the runner.
/// `icon` is the app icon: an .icns on macOS, a PNG on Linux, unused on Windows.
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
    let mut changed = write_if_changed(&contents.join("Info.plist"), info_plist(icon_icns.is_some()).as_bytes())?;
    let icns = contents.join("Resources").join("icon.icns");
    match icon_icns {
        Some(icon) => {
            std::fs::create_dir_all(contents.join("Resources"))?;
            changed |= write_if_changed(&icns, icon)?;
        }
        None => { changed |= std::fs::remove_file(&icns).is_ok(); }
    }
    // Make Finder / Screen Time pick up a new icon.
    if changed { let _ = std::process::Command::new("/usr/bin/touch").arg(&app).status(); }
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

#[cfg(target_os = "linux")]
fn make(paths: &Paths, java: &Path, icon_png: Option<&[u8]>) -> std::io::Result<PathBuf> {
    use sha1::{Digest, Sha1};
    // One folder per Java, like macOS. The Java launcher finds its home through
    // /proc/self/exe, which resolves the symlink, so it runs exactly as before.
    let key = hex::encode(&Sha1::digest(java.to_string_lossy().as_bytes())[..6]);
    let dir = paths.root.join("runner").join(key);
    std::fs::create_dir_all(&dir)?;
    let exe = dir.join(NAME);
    if std::fs::read_link(&exe).ok().as_deref() != Some(java) {
        let _ = std::fs::remove_file(&exe);
        std::os::unix::fs::symlink(java, &exe)?;
    }
    // The desktop entry is only for looks; the game runs either way.
    if let Err(e) = desktop_entry(paths, icon_png) { tracing::warn!("couldn't write the {NAME} desktop entry: {e}"); }
    Ok(exe)
}

#[cfg(target_os = "linux")]
fn desktop_entry(paths: &Paths, icon_png: Option<&[u8]>) -> std::io::Result<()> {
    let icon = match icon_png {
        Some(png) => {
            let f = paths.root.join("runner").join("icon.png");
            write_if_changed(&f, png)?;
            f.display().to_string()
        }
        // No Minecraft icon found: leave it to the game window's own icon.
        None => "application-x-executable".into(),
    };
    let apps = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute())
        .or_else(|| dirs::home_dir().map(|h| h.join(".local/share")))
        .ok_or_else(|| std::io::Error::other("no home folder"))?
        .join("applications");
    std::fs::create_dir_all(&apps)?;
    write_if_changed(&apps.join(format!("{BUNDLE_ID}.desktop")), desktop_text(&icon, &launcher_exec()).as_bytes()).map(|_| ())
}

/// The command that opens Perfect Launcher (for the entry's Exec): the AppImage, `flatpak run`, or this program.
#[cfg(target_os = "linux")]
fn launcher_exec() -> String {
    // Exec quoting (desktop entry spec): backslash before " ` $ \\ inside double quotes,
    // then every backslash doubled again because the value is itself an escaped string.
    let quote = |s: &str| {
        let mut q = String::from("\"");
        for c in s.chars() { if matches!(c, '"' | '`' | '$' | '\\') { q.push('\\'); } q.push(c); }
        q.push('"');
        q.replace('\\', "\\\\")
    };
    if let Ok(id) = std::env::var("FLATPAK_ID") { return format!("flatpak run {}", quote(&id)); }
    if let Some(img) = std::env::var_os("APPIMAGE") { return quote(&img.to_string_lossy()); }
    std::env::current_exe().map(|e| quote(&e.to_string_lossy())).unwrap_or_else(|_| "perfect-launcher".into())
}

/// The hidden desktop entry that names and draws the game's window.
#[cfg(any(target_os = "linux", test))]
fn desktop_text(icon: &str, exec: &str) -> String {
    format!("[Desktop Entry]\nType=Application\nName={NAME}\nComment=Minecraft, started by Perfect Launcher\nIcon={icon}\nExec={exec}\n\
        Terminal=false\nNoDisplay=true\nCategories=Game;\nStartupWMClass={BUNDLE_ID}\n")
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
fn make(_paths: &Paths, _java: &Path, _icon: Option<&[u8]>) -> std::io::Result<PathBuf> {
    Err(std::io::Error::other("not supported on this platform"))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
/// Write unless the file already has exactly this content; true when it wrote.
fn write_if_changed(path: &Path, data: &[u8]) -> std::io::Result<bool> {
    if std::fs::read(path).ok().as_deref() == Some(data) { return Ok(false); }
    std::fs::write(path, data).map(|_| true)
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
    #[test]
    fn linux_desktop_entry() {
        let t = desktop_text("/x/icon.png", "\"/a b/PL.AppImage\"");
        assert!(t.contains("Name=Minecraft (PL)\n") && t.contains("NoDisplay=true\n"));
        assert!(t.contains("StartupWMClass=com.ideademic.perfect-launcher-runner\n"));
        assert!(t.contains("Exec=\"/a b/PL.AppImage\"\n"));
        // The Linux process name (comm) keeps only 15 bytes: the whole name fits.
        assert!(NAME.len() <= 15);
    }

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
