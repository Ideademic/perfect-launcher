//! Horizon's own launcher (`horizon-launcher`, horizon-rust/horizon `launcher/`), kept as a
//! hidden command-line tool for one job: `native-build`, which compiles native mods against
//! the prebuilt game of a Horizon build with Horizon's pinned Rust
//! (docs/modding/src/how-to/native-mods/04-what-the-launcher-does.md).
//!
//! Its window is never opened and nothing of it is registered: only the binary is taken out
//! of its release archive (`Horizon.app/Contents/MacOS/horizon-launcher` on macOS, the one
//! file of the Windows zip and the Linux tar.gz), and it always runs with its data folders
//! inside ours (`HORIZON_LAUNCHER_HOME`, `HORIZON_HOME`, `HORIZON_LAUNCHER_LOCATION_FILE`),
//! so it never reads or changes a Horizon launcher the person installed themselves.
//!
//! ```text
//! horizon/launcher/<version>/horizon-launcher   the tool (+ tool.json)
//! horizon/hl-data/                              its data folder: versions/, native/, rust/, cargo/, settings.json
//! horizon/hl-data/versions/<build id>/          a build of ours, linked file by file, its resources linked to ours
//! horizon/hl-home/                              its game folder: only the native mods of the build under way
//! ```
//!
//! Downloads are checked like the builds: the signed releases list pins every launcher file
//! (`launcher@<version>`), else the release's `SHA256SUMS` must be signed by a Horizon
//! release key for `launcher@<version>`.

use super::builds::BuildRecord;
use super::dist::{self, Kind};
use crate::error::IoCtx;
use crate::http::Http;
use crate::paths::Paths;
use crate::platform::{Arch, Os, Platform};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

const GITHUB_DOWNLOAD: &str = "https://github.com/horizon-rust/horizon/releases/download";
/// Where Horizon publishes every SDK slice (`sdk-<commit>/<file>`), used when the signed
/// releases list doesn't name this computer's slices (Horizon added the macOS ones to the
/// GitHub releases only). Each slice is still checked against the SDK's signed `sdk.json`.
pub const GITHUB_SDK_BASE: &str = GITHUB_DOWNLOAD;
/// Settings this tool keeps in Horizon's launcher (`settings <key> <value>`): English output,
/// which [`parse_step`] reads, and never deleting a version on its own.
const SETTINGS: [(&str, &str); 3] = [("language", "en"), ("prune-old-versions", "off"), ("install-new-versions", "off")];
/// Bumped when [`SETTINGS`] changes, so the settings are written again.
const SETUP_MARK: &str = "perfect-launcher-setup-1";

pub fn dir(paths: &Paths) -> PathBuf { super::root(paths).join("launcher") }
pub fn data_home(paths: &Paths) -> PathBuf { super::root(paths).join("hl-data") }
pub fn game_home(paths: &Paths) -> PathBuf { super::root(paths).join("hl-home") }
fn location_file(paths: &Paths) -> PathBuf { data_home(paths).join("location.json") }

/// The launcher archive Horizon makes for this computer.
pub fn host_asset() -> Option<&'static str> {
    let p = Platform::current();
    match (p.os, p.arch) {
        (Os::MacOs, Arch::Aarch64) => Some("horizon-launcher-macos-arm64.zip"),
        (Os::MacOs, Arch::X86_64) => Some("horizon-launcher-macos-x64.zip"),
        (Os::Windows, Arch::X86_64) => Some("horizon-launcher-windows-x64.zip"),
        (Os::Windows, Arch::Aarch64) => Some("horizon-launcher-windows-arm64.zip"),
        (Os::Linux, Arch::X86_64) => Some("horizon-launcher-linux-x86_64.tar.gz"),
        _ => None,
    }
}

pub fn binary_name() -> &'static str { if cfg!(windows) { "horizon-launcher.exe" } else { "horizon-launcher" } }

/// Whether `entry` (a path inside a launcher archive) is the command-line binary: the
/// executable inside `Horizon.app` on macOS, the file named `horizon-launcher[.exe]` elsewhere.
pub fn is_binary_entry(entry: &str, binary: &str) -> bool {
    let entry = entry.replace('\\', "/");
    let name = entry.rsplit('/').next().unwrap_or(&entry);
    if name != binary { return false; }
    if entry.contains(".app/") { entry.contains(".app/Contents/MacOS/") } else { !entry.split('/').any(|c| c == "..") }
}

/// The version of a `launcher@<version>` tag.
pub fn tag_version(tag: &str) -> Option<&str> { tag.strip_prefix("launcher@").filter(|v| !v.is_empty()) }

/// "0.2.109" > "0.2.99": dot-separated numbers compared as numbers.
pub fn newer(a: &str, b: &str) -> bool {
    let parts = |v: &str| v.split(['.', '-']).map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    parts(a) > parts(b)
}

/// The newest launcher the signed list pins for `asset`: (version, tag, file).
pub fn newest_listed<'a>(body: &'a dist::Releases, asset: &str) -> Option<(&'a str, &'a dist::Tag, &'a dist::File)> {
    body.tags.iter().filter_map(|t| Some((tag_version(&t.tag)?, t, t.files.iter().find(|f| f.name == asset)?)))
        .fold(None, |best: Option<(&str, &dist::Tag, &dist::File)>, c| match best { Some(b) if !newer(c.0, b.0) => Some(b), _ => Some(c) })
}

/// `tool.json` beside the binary.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Tool {
    pub version: String,
    /// "signed" (pinned by Horizon's signed releases list) or "github" (signed `SHA256SUMS`).
    pub origin: String,
    pub sha256: String,
    #[serde(skip)]
    pub path: PathBuf,
}

/// The newest tool on this computer.
pub fn installed(paths: &Paths) -> Option<Tool> {
    let mut found: Vec<Tool> = std::fs::read_dir(dir(paths)).into_iter().flatten().flatten().filter_map(|e| {
        let mut t: Tool = serde_json::from_slice(&std::fs::read(e.path().join("tool.json")).ok()?).ok()?;
        t.path = e.path().join(binary_name());
        t.path.is_file().then_some(t)
    }).collect();
    found.sort_by(|a, b| if newer(&a.version, &b.version) { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater });
    found.into_iter().next()
}

/// Make sure the newest launcher Horizon offers is here (the one kept when the list can't be read).
pub async fn ensure(http: &Http, paths: &Paths, log: &(dyn Fn(String) + Sync)) -> Result<Tool> {
    let asset = host_asset().ok_or_else(|| Error::Other(format!("Horizon doesn't make its build tools for {} on this kind of processor, so native mods can't be built here.", super::builds::platform_name())))?;
    let have = installed(paths);
    let listed = match super::lists(paths).refresh(http, Kind::Releases).await {
        Ok(list) => serde_json::from_slice::<dist::Releases>(&list.payload).ok(),
        Err(e) => { log(format!("Horizon's releases list couldn't be read ({e})")); None }
    };
    let pick = listed.as_ref().and_then(|b| newest_listed(b, asset).map(|(v, t, f)| (v.to_string(), t.tag.clone(), f.clone(), b.bases())));
    if let (Some(h), Some((v, ..))) = (&have, &pick) && !newer(v, &h.version) { return Ok(h.clone()); }
    let (version, tag, sha256, size, url, origin) = match pick {
        Some((v, tag, f, bases)) => (v, tag.clone(), f.sha256.clone(), Some(f.size), dist::fill(&bases[0], &tag, &f.name), "signed"),
        None => {
            if let Some(h) = have { return Ok(h); }
            // No signed list: the newest launcher release on GitHub, its checksums signed by a release key.
            let (v, sha) = github_newest(http, asset).await?;
            let tag = format!("launcher@{v}");
            (v, tag.clone(), sha, None, format!("{GITHUB_DOWNLOAD}/{}/{asset}", tag.replace('@', "%40")), "github")
        }
    };
    log(format!("Downloading Horizon's build tools (horizon-launcher {version})"));
    let target = dir(paths).join(&version);
    let downloads = super::root(paths).join("downloads").join(format!("launcher-{version}"));
    std::fs::create_dir_all(&downloads).at(&downloads)?;
    let archive = downloads.join(asset);
    let _ = std::fs::remove_file(&archive);
    let job = crate::download::Job::new(url, archive.clone()).sha256(Some(sha256.clone())).size(size);
    crate::download::download_all(http, vec![job], 1, None).await?;
    let part = target.with_extension("part");
    let _ = std::fs::remove_dir_all(&part);
    std::fs::create_dir_all(&part).at(&part)?;
    let (a, p) = (archive.clone(), part.join(binary_name()));
    tokio::task::spawn_blocking(move || extract_binary(&a, &p)).await.map_err(|e| Error::Other(e.to_string()))??;
    let tool = Tool { version: version.clone(), origin: origin.into(), sha256, path: target.join(binary_name()) };
    let f = part.join("tool.json");
    std::fs::write(&f, serde_json::to_vec_pretty(&tool).unwrap()).at(&f)?;
    let _ = std::fs::remove_dir_all(&target);
    std::fs::rename(&part, &target).at(&target)?;
    let _ = std::fs::remove_dir_all(&downloads);
    // Older copies go: only the newest is ever run.
    for e in std::fs::read_dir(dir(paths)).into_iter().flatten().flatten() {
        if e.path() != target { let _ = std::fs::remove_dir_all(e.path()); }
    }
    log(format!("Horizon's build tools are ready ({tag}, {origin})"));
    Ok(tool)
}

/// The newest `launcher@` release on GitHub with `asset`, and the asset's SHA-256 from its signed `SHA256SUMS`.
async fn github_newest(http: &Http, asset: &str) -> Result<(String, String)> {
    #[derive(Deserialize)]
    struct Rel { tag_name: String, #[serde(default)] draft: bool }
    let url = "https://api.github.com/repos/horizon-rust/horizon/releases?per_page=60";
    let list: Vec<Rel> = serde_json::from_slice(&http.get_bytes(url).await?).map_err(|source| Error::Json { what: "Horizon's releases".into(), source })?;
    let mut versions: Vec<String> = list.into_iter().filter(|r| !r.draft).filter_map(|r| tag_version(&r.tag_name).map(String::from)).collect();
    versions.sort_by(|a, b| if newer(a, b) { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater });
    let v = versions.into_iter().next().ok_or_else(|| Error::Other("Horizon's build tools couldn't be found on GitHub.".into()))?;
    let tag = format!("launcher@{v}");
    let base = format!("{GITHUB_DOWNLOAD}/{}", tag.replace('@', "%40"));
    let sums = http.get_bytes(&format!("{base}/SHA256SUMS")).await?;
    let sig = http.get_bytes(&format!("{base}/SHA256SUMS.sig")).await?;
    let listed = dist::verify_sums(&tag, &sums, &String::from_utf8_lossy(&sig))
        .map_err(|e| Error::Other(format!("Horizon's build tools couldn't be checked ({e}), so they weren't downloaded.")))?;
    let sha = listed.into_iter().find(|(n, _)| n == asset).map(|(_, h)| h)
        .ok_or_else(|| Error::Other(format!("Horizon's build tools have no {asset} in their signed checksums.")))?;
    Ok((v, sha))
}

/// Copy the command-line binary out of a launcher archive (zip or tar.gz) to `to`, executable.
pub fn extract_binary(archive: &Path, to: &Path) -> Result<()> {
    let bad = |m: String| Error::Archive { path: archive.to_path_buf(), msg: m };
    let name = archive.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let file = std::fs::File::open(archive).at(archive)?;
    let binary = to.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| binary_name().to_string());
    let mut found = false;
    if name.ends_with(".zip") {
        let mut z = zip::ZipArchive::new(file).map_err(|e| bad(e.to_string()))?;
        let entry = z.file_names().flatten().map(|n| n.to_string()).find(|n| is_binary_entry(n, &binary));
        if let Some(entry) = entry {
            let mut e = z.by_name(&entry).map_err(|e| bad(e.to_string()))?;
            let mut out = std::fs::File::create(to).at(to)?;
            std::io::copy(&mut e, &mut out).at(to)?;
            found = true;
        }
    } else {
        let mut t = tar::Archive::new(flate2::read::GzDecoder::new(file));
        for entry in t.entries().map_err(|e| bad(e.to_string()))? {
            let mut entry = entry.map_err(|e| bad(e.to_string()))?;
            let path = entry.path().map_err(|e| bad(e.to_string()))?.to_string_lossy().to_string();
            if entry.header().entry_type().is_file() && is_binary_entry(&path, &binary) {
                let mut out = std::fs::File::create(to).at(to)?;
                std::io::copy(&mut entry, &mut out).at(to)?;
                found = true;
                break;
            }
        }
    }
    if !found { return Err(bad(format!("it has no {binary}"))); }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o755)).at(to)?;
    }
    Ok(())
}

/// The environment the tool runs with: its data and game folders inside ours.
pub fn env(paths: &Paths) -> Vec<(&'static str, OsString)> {
    vec![
        ("HORIZON_LAUNCHER_HOME", data_home(paths).into_os_string()),
        ("HORIZON_HOME", game_home(paths).into_os_string()),
        ("HORIZON_LAUNCHER_LOCATION_FILE", location_file(paths).into_os_string()),
    ]
}

/// A command for the tool: its folders ours, no console window, nothing read from the terminal.
pub fn command(tool: &Tool, paths: &Paths) -> tokio::process::Command {
    let mut c = super::builds::command(&tool.path);
    for (k, v) in env(paths) { c.env(k, v); }
    // Never an SDK mirror or list host the person set for their own Horizon.
    c.env_remove("HORIZON_SDK_BASE").env_remove("HORIZON_DIST").env_remove("HORIZON_LAUNCHER_DEVELOPER_OFFLINE");
    c.current_dir(data_home(paths)).stdin(std::process::Stdio::null()).kill_on_drop(true);
    c
}

/// Write [`SETTINGS`] into the tool's settings once.
pub async fn setup(tool: &Tool, paths: &Paths) -> Result<()> {
    let mark = data_home(paths).join(SETUP_MARK);
    if mark.is_file() { return Ok(()); }
    std::fs::create_dir_all(game_home(paths)).at(game_home(paths))?;
    std::fs::create_dir_all(data_home(paths)).at(data_home(paths))?;
    for (k, v) in SETTINGS {
        let out = command(tool, paths).args(["settings", k, v]).output().await
            .map_err(|e| Error::Other(format!("Horizon's build tools couldn't be started: {e}")))?;
        if !out.status.success() {
            return Err(Error::Other(format!("Horizon's build tools refused a setting: {}", String::from_utf8_lossy(&out.stderr).trim())));
        }
    }
    std::fs::write(&mark, b"").at(&mark)?;
    Ok(())
}

/// Lay out build `build` as an installed version of the tool (`versions/<id>/`), each file
/// linked to ours (copied where links can't be made), its prepared resources linked to ours
/// (`.local/horizon-client/<minecraft>`). Horizon reads both and never changes them.
pub fn install_base(paths: &Paths, build: &BuildRecord) -> Result<String> {
    let id = build.id.clone();
    let dest = data_home(paths).join("versions").join(&id);
    let resources = super::prepared_dir(paths, &id);
    let link = dest.join(".local").join("horizon-client").join(&build.minecraft);
    let ready = dest.join(".installed").is_file() && std::fs::read_link(&link).is_ok_and(|t| t == resources) || (cfg!(windows) && dest.join(".installed").is_file() && link.join("horizon-resources.json").is_file());
    if ready { return Ok(id); }
    let part = dest.with_extension("part");
    let _ = std::fs::remove_dir_all(&part);
    link_tree(&build.dir(paths), &part)?;
    let _ = std::fs::remove_file(part.join("build.json"));
    let l = part.join(".local").join("horizon-client").join(&build.minecraft);
    std::fs::create_dir_all(l.parent().unwrap()).at(&l)?;
    link_dir(&resources, &l)?;
    std::fs::write(part.join(".installed"), b"").at(&part)?;
    if dest.exists() { remove_tree(&dest); }
    std::fs::rename(&part, &dest).at(&dest)?;
    Ok(id)
}

/// Remove a folder that may hold a directory link, without following it into ours.
fn remove_tree(p: &Path) {
    let link = p.join(".local");
    if link.exists() { let _ = std::fs::remove_dir_all(&link); }
    let _ = std::fs::remove_dir_all(p);
}

fn link_tree(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to).at(to)?;
    for e in std::fs::read_dir(from).at(from)?.flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        let t = e.file_type().at(&src)?;
        if t.is_dir() { link_tree(&src, &dst)?; }
        else if std::fs::hard_link(&src, &dst).is_err() { std::fs::copy(&src, &dst).at(&dst)?; }
    }
    Ok(())
}

/// A directory link: a symlink on macOS and Linux, a junction on Windows (no privilege needed).
fn link_dir(target: &Path, link: &Path) -> Result<()> {
    #[cfg(unix)]
    { std::os::unix::fs::symlink(target, link).at(link) }
    #[cfg(windows)]
    {
        if std::os::windows::fs::symlink_dir(target, link).is_ok() { return Ok(()); }
        let mut c = std::process::Command::new("cmd");
        use std::os::windows::process::CommandExt;
        c.creation_flags(crate::platform::CREATE_NO_WINDOW).arg("/C").arg("mklink").arg("/J").arg(link).arg(target);
        let out = c.output().at(link)?;
        if out.status.success() { Ok(()) } else { Err(Error::Other(format!("The prepared resources couldn't be linked for Horizon's build tools: {}", String::from_utf8_lossy(&out.stdout).trim()))) }
    }
}

/// Put exactly `mods` (paths of `.hmod` files, by mod id) in the tool's game folder, each
/// turned on: what `native-build` builds when no folder is named.
pub fn stage_mods(paths: &Paths, mods: &[(String, PathBuf)]) -> Result<()> {
    let home = game_home(paths);
    let dir = home.join(super::hmod::NATIVE_DIR);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).at(&dir)?;
    let mut lines = vec![];
    for (id, path) in mods {
        if !super::hmod::valid_id(id) { continue; }
        let to = dir.join(format!("{id}.hmod"));
        std::fs::copy(path, &to).at(&to)?;
        lines.push(format!("mod.{id}:true"));
    }
    let f = home.join(super::hmod::MODS_FILE);
    std::fs::write(&f, lines.join("\n") + "\n").at(&f)
}

/// `native-build`'s arguments: the tool's own instance (its game folder is [`game_home`]),
/// on base `base`, with the person's consent already asked for by Perfect Launcher.
pub fn native_build_args(base: &str) -> Vec<String> {
    ["native-build", "--instance", "horizon", "--version", base, "--trust-native-code"].iter().map(|s| s.to_string()).collect()
}

/// What one line of `native-build`'s standard error says (its English wording, see
/// `launcher/src/native_mods.rs` `Step::label`).
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Downloading Horizon's Rust toolchain (once): percent.
    Rust(f64),
    /// Downloading the build's mod tools (SDK slices): MB done of MB.
    Tools(u64, u64),
    /// The mod tools were kept from an earlier build.
    ToolsKept,
    /// Checking the mods against the build.
    Checking,
    /// Compiling mod `id`, `done` of `total`.
    Compiling { id: String, done: u64, total: u64 },
    Install,
    /// A mod was left out of the build: the sentence.
    LeftOut(String),
    /// The build ended: seconds.
    Done(u64),
    /// Anything else (also logged).
    Other(String),
}

impl Step {
    /// How far the whole build is (0 to 1), when the line says. Horizon fetches the build's
    /// mod tools first, then its Rust (the first build's biggest download), then compiles.
    pub fn fraction(&self) -> Option<f64> {
        match self {
            Step::Tools(d, t) if *t > 0 => Some(0.05 + 0.25 * (*d as f64 / *t as f64).min(1.0)),
            Step::ToolsKept => Some(0.30),
            Step::Rust(p) => Some(0.30 + 0.35 * (p / 100.0)),
            Step::Compiling { done, total, .. } if *total > 0 => Some(0.65 + 0.30 * ((*done as f64 - 1.0).max(0.0) / *total as f64)),
            Step::Install => Some(0.96),
            Step::Done(_) => Some(1.0),
            _ => None,
        }
    }
}

fn number_after<'a>(s: &'a str, prefix: &str) -> Option<&'a str> { s.split_once(prefix).map(|(_, r)| r) }

/// Read one line of `native-build`'s standard error.
pub fn parse_step(line: &str) -> Step {
    let l = line.trim();
    let nums = |s: &str| s.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).filter_map(|p| p.parse::<u64>().ok()).collect::<Vec<_>>();
    if l.starts_with("Downloading Rust ") && let Some(rest) = number_after(l, "(once):") {
        return Step::Rust(nums(rest).first().copied().unwrap_or(0) as f64);
    }
    if l.starts_with("Getting the mod tools for ") && let Some((_, rest)) = l.rsplit_once(": ") {
        let n = nums(rest);
        if n.len() >= 2 { return Step::Tools(n[0], n[1]); }
    }
    if l.starts_with("Using the mod tools for ") { return Step::ToolsKept; }
    if l.starts_with("Checking ") && l.ends_with(" mod") || l.starts_with("Checking ") && l.ends_with(" mods") { return Step::Checking; }
    if let Some(rest) = l.strip_prefix("Compiling ") && let Some((id, counts)) = rest.rsplit_once(" (") {
        let n = nums(counts);
        if n.len() == 2 && !id.contains(' ') { return Step::Compiling { id: id.to_string(), done: n[0], total: n[1] }; }
    }
    if l == "Installing the build" { return Step::Install; }
    if l.contains(" was left out") { return Step::LeftOut(l.to_string()); }
    if l.starts_with("Your mods are built") && let Some(rest) = number_after(l, "took ") {
        return Step::Done(nums(rest).first().copied().unwrap_or(0));
    }
    Step::Other(l.to_string())
}

/// The version `native-build` made, from its last words on standard output
/// ("native-<commit>-<key> built and selected for its instance.").
pub fn parse_built(stdout: &str) -> Option<String> {
    stdout.lines().rev().find_map(|l| {
        let tag = l.trim().strip_suffix(" built and selected for its instance.")?;
        (tag.starts_with("native-") && super::check_build_id(tag).is_ok()).then(|| tag.to_string())
    })
}

/// The error `native-build` ended with: its `error:` lines, without the prefix.
pub fn parse_error(stderr_tail: &[String]) -> Option<String> {
    let i = stderr_tail.iter().rposition(|l| l.starts_with("error: "))?;
    let mut text = stderr_tail[i].trim_start_matches("error: ").trim().to_string();
    for l in &stderr_tail[i + 1..] { if !l.trim().is_empty() { text.push('\n'); text.push_str(l.trim()); } }
    Some(text)
}

/// Whether Horizon's signed list names this computer's SDK slices for `commit`; when it
/// doesn't, the tool reads them from GitHub ([`GITHUB_SDK_BASE`]).
pub fn list_has_slices(body: &dist::Releases, commit: &str, target: &str) -> bool {
    let tag = format!("sdk-{commit}");
    body.tags.iter().find(|t| t.tag == tag).is_some_and(|t| t.files.iter().any(|f| f.name == format!("runtime-{target}.tar.xz")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_binary_in_each_archive() {
        assert!(is_binary_entry("Horizon.app/Contents/MacOS/horizon-launcher", "horizon-launcher"));
        assert!(!is_binary_entry("Horizon.app/Contents/Resources/horizon-launcher", "horizon-launcher"));
        assert!(is_binary_entry("horizon-launcher.exe", "horizon-launcher.exe"));
        assert!(is_binary_entry("horizon-launcher", "horizon-launcher"));
        assert!(is_binary_entry("horizon-launcher-linux/horizon-launcher", "horizon-launcher"));
        assert!(!is_binary_entry("../horizon-launcher", "horizon-launcher"));
        assert!(!is_binary_entry("horizon-launcher.desktop", "horizon-launcher"));
    }

    #[test]
    fn extracts_only_the_binary() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("horizon-launcher-macos-arm64.zip");
        {
            use std::io::Write;
            let mut z = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            for (f, body) in [("Horizon.app/Contents/Info.plist", "plist"), ("Horizon.app/Contents/MacOS/horizon-launcher", "binary")] {
                z.start_file(f, o).unwrap();
                z.write_all(body.as_bytes()).unwrap();
            }
            z.finish().unwrap();
        }
        let to = dir.path().join("horizon-launcher");
        extract_binary(&zip_path, &to).unwrap();
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "binary");
    }

    #[test]
    fn picks_the_newest_listed_launcher() {
        let body: dist::Releases = serde_json::from_value(serde_json::json!({
            "tags": [
                {"tag": "launcher@0.2.99", "files": [{"name": "horizon-launcher-macos-arm64.zip", "sha256": "a", "size": 1}]},
                {"tag": "launcher@0.2.109", "files": [{"name": "horizon-launcher-macos-arm64.zip", "sha256": "b", "size": 2}]},
                {"tag": "launcher@0.3.0", "files": [{"name": "horizon-launcher-linux-x86_64.tar.gz", "sha256": "c", "size": 3}]},
                {"tag": "nightly-2026-11-22-f1bb66f", "files": [{"name": "horizon-macos-arm64.zip", "sha256": "d", "size": 4}]},
                {"tag": "sdk-f1bb66f353cf67f2aa4665293fc75c8d91186fc7", "files": [{"name": "runtime-x86_64-unknown-linux-gnu.tar.xz", "sha256": "e", "size": 5}]}
            ]
        })).unwrap();
        let (v, t, f) = newest_listed(&body, "horizon-launcher-macos-arm64.zip").unwrap();
        assert_eq!((v, t.tag.as_str(), f.sha256.as_str()), ("0.2.109", "launcher@0.2.109", "b"));
        assert_eq!(newest_listed(&body, "horizon-launcher-linux-x86_64.tar.gz").unwrap().0, "0.3.0");
        assert!(newest_listed(&body, "horizon-launcher-windows-x64.zip").is_none());
        assert!(newer("0.2.109", "0.2.99") && !newer("0.2.99", "0.2.109") && !newer("1.0", "1.0"));
        let c = "f1bb66f353cf67f2aa4665293fc75c8d91186fc7";
        assert!(list_has_slices(&body, c, "x86_64-unknown-linux-gnu"));
        assert!(!list_has_slices(&body, c, "aarch64-apple-darwin"));
    }

    #[test]
    fn runs_inside_our_folders() {
        let paths = Paths::new("/data");
        let e = env(&paths);
        let get = |k: &str| e.iter().find(|(n, _)| *n == k).map(|(_, v)| PathBuf::from(v)).unwrap();
        assert_eq!(get("HORIZON_LAUNCHER_HOME"), PathBuf::from("/data/horizon/hl-data"));
        assert_eq!(get("HORIZON_HOME"), PathBuf::from("/data/horizon/hl-home"));
        assert!(get("HORIZON_LAUNCHER_LOCATION_FILE").starts_with("/data/horizon"));
        assert_eq!(native_build_args("nightly-2026-11-22-f1bb66f"),
            ["native-build", "--instance", "horizon", "--version", "nightly-2026-11-22-f1bb66f", "--trust-native-code"]);
    }

    #[test]
    fn reads_the_build_progress() {
        // The lines of a real build (macro_keys on Nightly 2026-11-22, macOS arm64).
        let lines = ["Checking 1 mod", "Getting the mod tools for the Nov 22 update: 0 of 66 MB", "Getting the mod tools for the Nov 22 update: 65 of 66 MB",
            "Prebuilt game: only the mods compile (optimized)", "Downloading Rust 1.99.1 (once): 0%", "Downloading Rust 1.99.1 (once): 100%",
            "Compiling the mods against the prebuilt game", "Compiling macro_keys (1 of 1)", "Installing the build", "Your mods are built (took 24 s)."];
        let steps: Vec<Step> = lines.iter().map(|l| parse_step(l)).collect();
        assert_eq!(steps[0], Step::Checking);
        assert_eq!(steps[2], Step::Tools(65, 66));
        assert_eq!(steps[5], Step::Rust(100.0));
        assert_eq!(steps[7], Step::Compiling { id: "macro_keys".into(), done: 1, total: 1 });
        assert_eq!(steps[8], Step::Install);
        assert_eq!(steps[9], Step::Done(24));
        assert!(matches!(steps[3], Step::Other(_)));
        assert_eq!(parse_step("Using the mod tools for the Nov 22 update kept from an earlier build"), Step::ToolsKept);
        assert!(matches!(parse_step("veinsweep was left out: made for another Horizon version"), Step::LeftOut(_)));
        let f: Vec<f64> = steps.iter().filter_map(Step::fraction).collect();
        assert!(f.windows(2).all(|w| w[0] <= w[1]), "only forward: {f:?}");
        assert_eq!(f.last(), Some(&1.0));
        assert_eq!(parse_built("native-f1bb66f-b7f1a99a4755 built and selected for its instance.\n").as_deref(), Some("native-f1bb66f-b7f1a99a4755"));
        assert_eq!(parse_built("../x built and selected for its instance."), None);
        let tail = vec!["Checking 1 mod".to_string(), "error: The mod tools were refused: missing SDK assets: x".into()];
        assert_eq!(parse_error(&tail).as_deref(), Some("The mod tools were refused: missing SDK assets: x"));
    }
}
