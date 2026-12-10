//! Instance shortcuts that launch through Perfect Launcher.
//!
//! A shortcut runs Perfect Launcher with `--launch <instance id>`. When the app
//! isn't running it starts and launches the instance once the UI is ready; when
//! it is, tauri-plugin-single-instance hands the arguments to the running app
//! (a Unix socket in /tmp on macOS, a named mutex/window message on Windows; no
//! network, no URL scheme) and the new process exits.
//!
//! - macOS: a tiny `<name>.app` (in ~/Applications or on the Desktop) whose
//!   executable is a shell script running `open -n -b <our bundle id> --args --launch <id>`.
//!   `-n` makes a new process so the arguments arrive; single-instance forwards them.
//! - Windows: a `.lnk` (Desktop or Start menu) to our exe with `--launch <id>`,
//!   created through PowerShell's WScript.Shell.
//!
//! Created paths are remembered in `instances/<id>/.perfectlauncher/shortcuts.json`
//! and deleted with the instance.

use base64::Engine as _;
use launcher_core::instance::Instance;
use launcher_core::paths::Paths;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::{Emitter, Manager, State};

use crate::AppState;

type Res<T> = Result<T, String>;

// ---------- launch requests ----------

/// Instance ids asked for with `--launch`, waiting for the UI to pick them up.
#[derive(Default)]
pub struct LaunchRequests(Mutex<Vec<String>>);

impl LaunchRequests {
    /// Seeded with this process's own `--launch` argument, if any.
    pub fn from_args(args: impl IntoIterator<Item = String>) -> Self {
        LaunchRequests(Mutex::new(launch_arg(args).into_iter().collect()))
    }
}

/// The value of `--launch <id>` or `--launch=<id>`.
pub fn launch_arg(args: impl IntoIterator<Item = String>) -> Option<String> {
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        if a == "--launch" { return it.next().filter(|v| !v.trim().is_empty()); }
        if let Some(v) = a.strip_prefix("--launch=") { return Some(v.to_string()).filter(|v| !v.trim().is_empty()); }
    }
    None
}

/// Called in the running app when another copy was started (by a shortcut, or by hand).
pub fn on_second_instance(app: &tauri::AppHandle, argv: Vec<String>) {
    if let Some(id) = launch_arg(argv) {
        eprintln!("[Perfect Launcher] launch request from a shortcut: {id}");
        app.state::<LaunchRequests>().0.lock().unwrap().push(id);
        let _ = app.emit("launch-request", ());
    }
    // Come forward so the launch progress (or a "no longer exists" message) is seen.
    // With "Hide while playing" the window hides again once the game starts.
    crate::window::show_main(app);
}

/// Pending launch requests; the UI calls this on start and on each "launch-request" event.
#[tauri::command]
pub fn take_launch_requests(r: State<'_, LaunchRequests>) -> Vec<String> {
    let ids = std::mem::take(&mut *r.0.lock().unwrap());
    if !ids.is_empty() { eprintln!("[Perfect Launcher] launching from a shortcut: {}", ids.join(", ")); }
    ids
}

// ---------- creating shortcuts ----------

#[derive(Serialize)]
pub struct Destination { id: &'static str, label: &'static str }

#[derive(Serialize)]
pub struct ShortcutOptions {
    destinations: Vec<Destination>,
    /// Size of the square PNG the UI should render the instance icon at.
    icon_size: u32,
}

#[tauri::command]
pub fn shortcut_options() -> ShortcutOptions {
    if cfg!(target_os = "macos") {
        ShortcutOptions { destinations: vec![
            Destination { id: "applications", label: "Applications folder" },
            Destination { id: "desktop", label: "Desktop" },
        ], icon_size: 1024 }
    } else if cfg!(windows) {
        ShortcutOptions { destinations: vec![
            Destination { id: "desktop", label: "Desktop" },
            Destination { id: "start-menu", label: "Start menu" },
        ], icon_size: 256 }
    } else {
        ShortcutOptions { destinations: vec![
            Destination { id: "applications", label: "Applications menu" },
            Destination { id: "desktop", label: "Desktop" },
        ], icon_size: 256 }
    }
}

fn shortcuts_file(paths: &Paths, id: &str) -> PathBuf {
    paths.instance_dir(id).join(".perfectlauncher").join("shortcuts.json")
}

fn load_list(paths: &Paths, id: &str) -> Vec<PathBuf> {
    std::fs::read(shortcuts_file(paths, id)).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default()
}

fn remember(paths: &Paths, id: &str, path: &Path) {
    let mut list = load_list(paths, id);
    if !list.iter().any(|p| p == path) { list.push(path.to_path_buf()); }
    let f = shortcuts_file(paths, id);
    if let Some(dir) = f.parent() { let _ = std::fs::create_dir_all(dir); }
    let _ = std::fs::write(f, serde_json::to_vec_pretty(&list).unwrap());
}

/// Delete the shortcuts made for instance `id` (called before the instance is deleted).
/// Only ones that still launch exactly this instance: a copied list, or a
/// shortcut since replaced by someone else's file, is left alone.
pub fn remove_all(paths: &Paths, id: &str) {
    for p in load_list(paths, id) {
        if is_ours(&p, id) {
            let _ = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
        }
    }
}

const SHORTCUT_ID_PREFIX: &str = "com.ideademic.perfect-launcher.shortcut.";

/// Whether `p` is a shortcut this feature made for instance `id`: our .app
/// bundle naming that instance, or a .lnk to our program with `--launch <id>`.
fn is_ours(p: &Path, id: &str) -> bool {
    match p.extension().and_then(|e| e.to_str()) {
        Some("app") => {
            let plist = std::fs::read_to_string(p.join("Contents/Info.plist")).unwrap_or_default();
            plist.contains(SHORTCUT_ID_PREFIX) && plist_instance(&plist).as_deref() == Some(id)
        }
        #[cfg(windows)]
        Some("lnk") => win::lnk_launches(p, id),
        Some("desktop") => std::fs::read_to_string(p).is_ok_and(|t| linux::entry_instance(&t).as_deref() == Some(id)),
        _ => false,
    }
}

/// The `PerfectLauncherInstance` value of a shortcut's Info.plist.
fn plist_instance(plist: &str) -> Option<String> {
    let rest = plist.split("<key>PerfectLauncherInstance</key>").nth(1)?;
    let v = rest.trim_start().strip_prefix("<string>")?.split("</string>").next()?;
    Some(v.replace("&quot;", "\"").replace("&gt;", ">").replace("&lt;", "<").replace("&amp;", "&"))
}

/// `<dir>/<name><ext>`, or `<name> (2)<ext>` and so on when that's taken by
/// something that isn't this instance's own shortcut.
fn free_path(dir: &Path, name: &str, ext: &str, id: &str) -> PathBuf {
    let mut p = dir.join(format!("{name}{ext}"));
    let mut n = 2;
    while p.exists() && !is_ours(&p, id) {
        p = dir.join(format!("{name} ({n}){ext}"));
        n += 1;
    }
    p
}

/// A file name from the instance name: no path separators or characters Windows forbids.
fn file_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { ' ' } else { c }).collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s.trim_matches('.').trim().to_string();
    if s.is_empty() { "Minecraft".into() } else { s }
}

/// Create a shortcut for instance `id` at `destination` (see `shortcut_options`).
/// `icon_png` is the instance icon rendered by the UI, base64; the app's icon is used without it.
/// Returns the path of the shortcut.
#[tauri::command]
pub fn create_shortcut(app: tauri::AppHandle, s: State<'_, Arc<AppState>>, id: String, destination: String, icon_png: Option<String>) -> Res<String> {
    let inst = Instance::load(&s.paths, &id).map_err(|_| "That instance no longer exists.".to_string())?;
    let png = icon_png.and_then(|b| base64::engine::general_purpose::STANDARD.decode(b.trim()).ok())
        .filter(|b| b.starts_with(b"\x89PNG\r\n\x1a\n"));
    let path = platform_create(&app, &s.paths, &inst, &destination, png.as_deref())?;
    remember(&s.paths, &inst.id, &path);
    Ok(path.display().to_string())
}

/// Show a shortcut in Finder / Explorer.
#[tauri::command]
pub fn reveal_shortcut(path: String) -> Res<()> {
    let p = PathBuf::from(&path);
    if !p.exists() { return Err("That shortcut isn't there any more.".into()); }
    tauri_plugin_opener::reveal_item_in_dir(&p).map_err(|e| format!("Couldn't show the shortcut: {e}"))
}

#[cfg(target_os = "macos")]
fn platform_create(app: &tauri::AppHandle, _paths: &Paths, inst: &Instance, destination: &str, png: Option<&[u8]>) -> Res<PathBuf> {
    let home = app.path().home_dir().map_err(|_| "Couldn't find your home folder.".to_string())?;
    let dir = match destination {
        "applications" => home.join("Applications"),
        "desktop" => app.path().desktop_dir().unwrap_or_else(|_| home.join("Desktop")),
        _ => return Err("Unknown shortcut location.".into()),
    };
    let bundle_id = app.config().identifier.clone();
    mac::create_app(&dir, inst, &bundle_id, png)
}

#[cfg(windows)]
fn platform_create(app: &tauri::AppHandle, paths: &Paths, inst: &Instance, destination: &str, png: Option<&[u8]>) -> Res<PathBuf> {
    let dir = match destination {
        "desktop" => app.path().desktop_dir().map_err(|_| "Couldn't find your Desktop.".to_string())?,
        "start-menu" => app.path().data_dir().map_err(|_| "Couldn't find the Start menu.".to_string())?
            .join("Microsoft").join("Windows").join("Start Menu").join("Programs"),
        _ => return Err("Unknown shortcut location.".into()),
    };
    win::create_lnk(&dir, paths, inst, png)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn platform_create(app: &tauri::AppHandle, paths: &Paths, inst: &Instance, destination: &str, png: Option<&[u8]>) -> Res<PathBuf> {
    let home = app.path().home_dir().map_err(|_| "Couldn't find your home folder.".to_string())?;
    let dir = match destination {
        "applications" => std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(".local/share")).join("applications"),
        "desktop" => app.path().desktop_dir().unwrap_or_else(|_| home.join("Desktop")),
        _ => return Err("Unknown shortcut location.".into()),
    };
    linux::create_entry(&dir, paths, inst, png, destination == "desktop")
}

/// Linux: a freedesktop `.desktop` entry that runs Perfect Launcher with `--launch <id>`.
/// Compiled everywhere so its text handling is tested on every platform.
#[allow(dead_code)]
pub(crate) mod linux {
    use super::*;

    const KEY: &str = "X-PerfectLauncher-Instance=";

    /// The instance a .desktop entry we made launches.
    pub fn entry_instance(text: &str) -> Option<String> {
        text.lines().find_map(|l| l.strip_prefix(KEY)).map(|v| v.trim().to_string())
    }

    /// Quote one argument for a desktop entry's Exec key (spec: double quotes, with \\ " ` $ escaped),
    /// then escape backslashes again for the string value itself.
    fn exec_arg(s: &str) -> String {
        let mut q = String::from("\"");
        for c in s.chars() {
            if matches!(c, '"' | '`' | '$' | '\\') { q.push('\\'); }
            q.push(c);
        }
        q.push('"');
        q.replace('\\', "\\\\")
    }

    /// One line of a desktop entry value: no newlines, and `%` doubled where Exec would expand it.
    fn value(s: &str) -> String { s.replace(['\n', '\r'], " ") }

    /// How to start this copy of Perfect Launcher: the AppImage file, `flatpak run <id>`, or this program.
    pub fn launcher_command() -> Result<Vec<String>, String> {
        if let Ok(id) = std::env::var("FLATPAK_ID") { return Ok(vec!["flatpak".into(), "run".into(), id]); }
        if let Some(img) = std::env::var_os("APPIMAGE") { return Ok(vec![PathBuf::from(img).display().to_string()]); }
        let exe = std::env::current_exe().map_err(|e| format!("Couldn't find Perfect Launcher's program file: {e}"))?;
        Ok(vec![exe.display().to_string()])
    }

    pub fn entry(name: &str, id: &str, command: &[String], icon: &str) -> String {
        let exec = command.iter().map(|a| exec_arg(a)).chain(["--launch".into(), exec_arg(id)]).collect::<Vec<_>>().join(" ").replace('%', "%%");
        format!("[Desktop Entry]\nType=Application\nVersion=1.0\nName={}\nComment=Play {} with Perfect Launcher\nExec={exec}\nIcon={}\nTerminal=false\nCategories=Game;\nStartupNotify=true\n{KEY}{}\n",
            value(name), value(name), value(icon), value(id))
    }

    pub fn create_entry(dir: &Path, paths: &Paths, inst: &Instance, png: Option<&[u8]>, on_desktop: bool) -> Res<PathBuf> {
        std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't create {}: {e}", dir.display()))?;
        let file = super::free_path(dir, &format!("perfect-launcher-{}", file_name(&inst.name).replace(' ', "-")), ".desktop", &inst.id);
        let icon = match png {
            Some(png) => {
                let f = paths.instance_dir(&inst.id).join(".perfectlauncher").join("shortcut.png");
                if let Some(d) = f.parent() { let _ = std::fs::create_dir_all(d); }
                std::fs::write(&f, png).map_err(|e| format!("Couldn't save the shortcut icon: {e}"))?;
                f.display().to_string()
            }
            None => "com.ideademic.perfect-launcher".into(),
        };
        let text = entry(&inst.name, &inst.id, &launcher_command()?, &icon);
        std::fs::write(&file, text).map_err(|e| format!("Couldn't create the shortcut: {e}"))?;
        #[cfg(unix)]
        { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)); }
        // GNOME only runs desktop-folder launchers marked trusted; best effort.
        if on_desktop {
            let _ = std::process::Command::new("gio").arg("set").arg(&file).arg("metadata::trusted").arg("true")
                .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
        }
        Ok(file)
    }
}

#[cfg(any(target_os = "macos", test))]
// Elsewhere it's only compiled for its tests.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) mod mac {
    use super::*;

    /// Quote for /bin/sh.
    fn sh_quote(s: &str) -> String { format!("'{}'", s.replace('\'', "'\\''")) }

    fn xml_escape(s: &str) -> String {
        s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
    }

    /// Bundle ids allow letters, digits, '-' and '.'.
    fn bundle_part(id: &str) -> String {
        let s: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' }).collect();
        if s.is_empty() { "instance".into() } else { s }
    }

    pub fn script(app_bundle_id: &str, instance_id: &str) -> String {
        format!(
            "#!/bin/sh\n# Made by Perfect Launcher: plays this instance through Perfect Launcher.\n\
             exec /usr/bin/open -n -b {} --args --launch {}\n",
            sh_quote(app_bundle_id), sh_quote(instance_id)
        )
    }

    pub fn info_plist(inst: &Instance) -> String {
        format!(r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>{prefix}{bid}</string>
  <key>CFBundleName</key><string>{name}</string>
  <key>CFBundleDisplayName</key><string>{name}</string>
  <key>CFBundleExecutable</key><string>launch</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleShortVersionString</key><string>1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSUIElement</key><true/>
  <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>PerfectLauncherInstance</key><string>{id}</string>
</dict>
</plist>
"#, prefix = SHORTCUT_ID_PREFIX, bid = xml_escape(&bundle_part(&inst.id)), name = xml_escape(&inst.name), id = xml_escape(&inst.id))
    }

    /// Write `<dir>/<instance name>.app`. Replaces this instance's earlier shortcut with that
    /// name; anything else there (another app, another instance's shortcut) gets a " (2)" name instead.
    pub fn create_app(dir: &Path, inst: &Instance, app_bundle_id: &str, png: Option<&[u8]>) -> Res<PathBuf> {
        std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't create {}: {e}", dir.display()))?;
        let app = free_path(dir, &file_name(&inst.name), ".app", &inst.id);
        if app.exists() {
            std::fs::remove_dir_all(&app).map_err(|e| format!("Couldn't replace the old shortcut: {e}"))?;
        }
        let fail = |e: std::io::Error| format!("Couldn't create the shortcut: {e}");
        let contents = app.join("Contents");
        std::fs::create_dir_all(contents.join("MacOS")).map_err(fail)?;
        std::fs::create_dir_all(contents.join("Resources")).map_err(fail)?;
        std::fs::write(contents.join("Info.plist"), info_plist(inst)).map_err(fail)?;
        std::fs::write(contents.join("PkgInfo"), "APPL????").map_err(fail)?;
        let exe = contents.join("MacOS").join("launch");
        std::fs::write(&exe, script(app_bundle_id, &inst.id)).map_err(fail)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).map_err(fail)?;
        }
        let icns = png.and_then(|p| png_to_icns(p).ok()).unwrap_or_else(|| include_bytes!("../icons/icon.icns").to_vec());
        std::fs::write(contents.join("Resources").join("icon.icns"), icns).map_err(fail)?;
        // A fresh modification date makes Finder pick up the icon.
        let _ = std::process::Command::new("/usr/bin/touch").arg(&app).status();
        Ok(app)
    }

    /// PNG -> .icns with sips and iconutil (both ship with macOS).
    fn png_to_icns(png: &[u8]) -> Res<Vec<u8>> {
        let work = std::env::temp_dir().join(format!("pl-icon-{}-{}", std::process::id(), chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)));
        let set = work.join("icon.iconset");
        std::fs::create_dir_all(&set).map_err(|e| e.to_string())?;
        let result = (|| {
            let src = work.join("src.png");
            std::fs::write(&src, png).map_err(|e| e.to_string())?;
            for (size, name) in [(16, "16x16"), (32, "16x16@2x"), (32, "32x32"), (64, "32x32@2x"), (128, "128x128"),
                                 (256, "128x128@2x"), (256, "256x256"), (512, "256x256@2x"), (512, "512x512"), (1024, "512x512@2x")] {
                let ok = std::process::Command::new("/usr/bin/sips")
                    .args(["-s", "format", "png", "-z", &size.to_string(), &size.to_string()])
                    .arg(&src).arg("--out").arg(set.join(format!("icon_{name}.png")))
                    .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
                    .status().map_err(|e| e.to_string())?.success();
                if !ok { return Err("sips failed".to_string()); }
            }
            let out = work.join("icon.icns");
            let ok = std::process::Command::new("/usr/bin/iconutil").args(["-c", "icns"]).arg(&set).arg("-o").arg(&out)
                .stderr(std::process::Stdio::null()).status().map_err(|e| e.to_string())?.success();
            if !ok { return Err("iconutil failed".to_string()); }
            std::fs::read(&out).map_err(|e| e.to_string())
        })();
        let _ = std::fs::remove_dir_all(&work);
        result
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::os::windows::process::CommandExt;

    /// A .ico holding one PNG image (Vista and later read these).
    fn png_ico(png: &[u8]) -> Vec<u8> {
        // Width/height from the PNG header; 0 means 256 (or more).
        let dim = |o: usize| u32::from_be_bytes([png[o], png[o + 1], png[o + 2], png[o + 3]]);
        let (w, h) = if png.len() > 24 { (dim(16), dim(20)) } else { (256, 256) };
        let b = |v: u32| if v >= 256 { 0u8 } else { v as u8 };
        let mut ico = vec![0, 0, 1, 0, 1, 0];
        ico.extend([b(w), b(h), 0, 0, 1, 0, 32, 0]);
        ico.extend((png.len() as u32).to_le_bytes());
        ico.extend(22u32.to_le_bytes());
        ico.extend_from_slice(png);
        ico
    }

    /// What a .lnk points at: (target path, arguments), read through WScript.Shell.
    fn lnk_info(lnk: &Path) -> Option<(String, String)> {
        let script = "$s = (New-Object -ComObject WScript.Shell).CreateShortcut($env:PL_LNK); \
                      [Console]::Out.Write($s.TargetPath + [char]10 + $s.Arguments)";
        let out = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
            .env("PL_LNK", lnk)
            .creation_flags(launcher_core::platform::CREATE_NO_WINDOW)
            .output().ok()?;
        if !out.status.success() { return None; }
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let (target, args) = text.split_once('\n')?;
        Some((target.trim().to_string(), args.trim().to_string()))
    }

    /// A .lnk to Perfect Launcher that launches instance `id`.
    pub fn lnk_launches(lnk: &Path, id: &str) -> bool {
        if !lnk.is_file() { return false; }
        let Some((target, args)) = lnk_info(lnk) else { return false };
        let ours = std::env::current_exe().ok().is_some_and(|exe| {
            let t = Path::new(&target);
            t == exe.as_path() || t.file_name().zip(exe.file_name()).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
        });
        ours && super::launch_arg(args.split_whitespace().map(|a| a.trim_matches('"').to_string())).as_deref() == Some(id)
    }

    pub fn create_lnk(dir: &Path, paths: &Paths, inst: &Instance, png: Option<&[u8]>) -> Res<PathBuf> {
        std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't create {}: {e}", dir.display()))?;
        let exe = std::env::current_exe().map_err(|e| format!("Couldn't find Perfect Launcher's program file: {e}"))?;
        // Never overwrite a shortcut that isn't this instance's own.
        let lnk = super::free_path(dir, &file_name(&inst.name), ".lnk", &inst.id);
        let icon = match png {
            Some(png) => {
                let f = paths.instance_dir(&inst.id).join(".perfectlauncher").join("shortcut.ico");
                if let Some(d) = f.parent() { let _ = std::fs::create_dir_all(d); }
                std::fs::write(&f, png_ico(png)).map_err(|e| format!("Couldn't save the shortcut icon: {e}"))?;
                format!("{},0", f.display())
            }
            None => format!("{},0", exe.display()),
        };
        // Values go in through the environment, so nothing needs escaping in the script.
        let script = "$s = (New-Object -ComObject WScript.Shell).CreateShortcut($env:PL_LNK); \
                      $s.TargetPath = $env:PL_TARGET; $s.Arguments = $env:PL_ARGS; $s.IconLocation = $env:PL_ICON; \
                      $s.WorkingDirectory = $env:PL_DIR; $s.Description = $env:PL_DESC; $s.Save()";
        let out = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
            .env("PL_LNK", &lnk)
            .env("PL_TARGET", &exe)
            .env("PL_ARGS", format!("--launch \"{}\"", inst.id))
            .env("PL_ICON", icon)
            .env("PL_DIR", exe.parent().unwrap_or(Path::new(".")))
            .env("PL_DESC", format!("Play {} with Perfect Launcher", inst.name))
            .creation_flags(launcher_core::platform::CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Couldn't create the shortcut: {e}"))?;
        if !out.status.success() || !lnk.exists() {
            return Err(format!("Couldn't create the shortcut: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        Ok(lnk)
    }
}

#[cfg(test)]
mod linux_tests {
    use super::linux::*;
    #[test]
    fn desktop_entry_quotes_and_names_the_instance() {
        let t = entry("My \"Pack\" 100%", "my-pack", &["/home/a b/Perfect Launcher.AppImage".into()], "/x/icon.png");
        assert!(t.contains("Exec=\"/home/a b/Perfect Launcher.AppImage\" --launch \"my-pack\"\n"), "{t}");
        assert!(t.contains("Name=My \"Pack\" 100%\n"));
        assert_eq!(entry_instance(&t).as_deref(), Some("my-pack"));
        let f = entry("F", "f", &["flatpak".into(), "run".into(), "com.ideademic.PerfectLauncher".into()], "i");
        assert!(f.contains("Exec=\"flatpak\" \"run\" \"com.ideademic.PerfectLauncher\" --launch \"f\""));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_launch_arg() {
        let a = |v: &[&str]| launch_arg(v.iter().map(|s| s.to_string()));
        assert_eq!(a(&["pl", "--launch", "planet-smp"]), Some("planet-smp".into()));
        assert_eq!(a(&["pl", "--launch=x"]), Some("x".into()));
        assert_eq!(a(&["pl", "--launch"]), None);
        assert_eq!(a(&["pl"]), None);
    }

    #[test]
    fn safe_names() {
        assert_eq!(file_name("Planet: SMP / 1.21"), "Planet SMP 1.21");
        assert_eq!(file_name("..."), "Minecraft");
    }

    #[test]
    fn reads_the_instance_from_a_plist() {
        let inst = Instance::new(&Paths::new(std::env::temp_dir()), "A & B", "1.21.4", launcher_core::instance::Loader { kind: launcher_core::instance::LoaderKind::Vanilla, version: None });
        assert_eq!(plist_instance(&mac::info_plist(&inst)).as_deref(), Some(inst.id.as_str()));
        assert_eq!(plist_instance("<plist></plist>"), None);
    }

    #[test]
    fn script_quotes_id() {
        let s = mac::script("com.ideademic.perfect-launcher", "it's");
        assert!(s.contains("open -n -b 'com.ideademic.perfect-launcher' --args --launch 'it'\\''s'"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn makes_app_bundle() {
        let dir = std::env::temp_dir().join(format!("pl-shortcut-test-{}", std::process::id()));
        let inst = Instance::new(&Paths::new(&dir), "Planet <SMP>", "1.21.4", launcher_core::instance::Loader { kind: launcher_core::instance::LoaderKind::Vanilla, version: None });
        // A 1x1 PNG.
        let png = base64::engine::general_purpose::STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==").unwrap();
        let app = mac::create_app(&dir, &inst, "com.ideademic.perfect-launcher", Some(&png)).unwrap();
        assert!(app.ends_with("Planet SMP.app"));
        let plist = std::fs::read_to_string(app.join("Contents/Info.plist")).unwrap();
        assert!(plist.contains("com.ideademic.perfect-launcher.shortcut.planet-smp") && plist.contains("Planet &lt;SMP&gt;"));
        assert!(std::fs::metadata(app.join("Contents/Resources/icon.icns")).unwrap().len() > 0);
        assert!(is_ours(&app, &inst.id));
        assert!(!is_ours(&app, "another-instance"));
        // Making it again replaces it.
        assert_eq!(mac::create_app(&dir, &inst, "com.ideademic.perfect-launcher", None).unwrap(), app);
        // Another instance with the same name gets its own shortcut, and deleting it leaves this one.
        let mut other = inst.clone();
        other.id = "planet-smp-2".into();
        let app2 = mac::create_app(&dir, &other, "com.ideademic.perfect-launcher", None).unwrap();
        assert!(app2.ends_with("Planet SMP (2).app"));
        assert!(is_ours(&app2, "planet-smp-2") && !is_ours(&app2, &inst.id));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
