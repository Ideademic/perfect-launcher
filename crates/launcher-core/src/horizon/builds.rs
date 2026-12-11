//! Horizon's game builds: which ones are offered for this computer (Horizon's
//! signed releases list first, GitHub's releases as a fallback), downloading one
//! (checked against the signed list's SHA-256, or against a `SHA256SUMS` signed
//! by a Horizon release key), unpacking it into `horizon/builds/<id>/`, and asking
//! it what it supports (`--launch-api`). Every build downloaded is kept, so an
//! instance never loses its game when Horizon's servers drop an old Nightly.

use super::dist::{self, Kind};
use crate::error::IoCtx;
use crate::http::Http;
use crate::paths::Paths;
use crate::platform::{Arch, Os, Platform};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const GITHUB_RELEASES: &str = "https://api.github.com/repos/horizon-rust/horizon/releases?per_page=60";
const GITHUB_DOWNLOAD: &str = "https://github.com/horizon-rust/horizon/releases/download";

/// The archive of a build for this computer, when Horizon makes one.
pub fn host_asset() -> Option<&'static str> {
    let p = Platform::current();
    match (p.os, p.arch) {
        (Os::MacOs, Arch::Aarch64) => Some("horizon-macos-arm64.zip"),
        (Os::MacOs, Arch::X86_64) => Some("horizon-macos-x64.zip"),
        (Os::Windows, Arch::X86_64) => Some("horizon-windows-x64.zip"),
        (Os::Windows, Arch::Aarch64) => Some("horizon-windows-arm64.zip"),
        (Os::Linux, Arch::X86_64) => Some("horizon-linux-x86_64.tar.gz"),
        _ => None,
    }
}

/// "this Mac", "this PC", "this computer": for sentences about builds for this platform.
pub fn platform_name() -> &'static str {
    match Platform::current().os { Os::MacOs => "macOS", Os::Windows => "Windows", Os::Linux => "Linux" }
}

pub fn exe(name: &str) -> String { if cfg!(windows) { format!("{name}.exe") } else { name.to_string() } }

/// `build.json`, written once a build is unpacked and has answered `--launch-api`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildRecord {
    pub id: String,
    pub title: String,
    /// The release tag it was downloaded from.
    pub tag: String,
    /// "signed" (Horizon's signed releases list) or "github".
    pub origin: String,
    #[serde(default)]
    pub commit: Option<String>,
    #[serde(default)]
    pub date: String,
    pub minecraft: String,
    pub java_major: u32,
    /// `horizon-client --launch-api`.
    pub client_api: serde_json::Value,
    /// `horizon-prepare --launch-api`.
    pub prepare_api: serde_json::Value,
    #[serde(default)]
    pub downloaded: Option<chrono::DateTime<chrono::Utc>>,
}

impl BuildRecord {
    pub fn dir(&self, paths: &Paths) -> PathBuf { super::build_dir(paths, &self.id) }
    pub fn client(&self, paths: &Paths) -> PathBuf { self.dir(paths).join(exe("horizon-client")) }
    pub fn preparer(&self, paths: &Paths) -> PathBuf { self.dir(paths).join(exe("horizon-prepare")) }
    /// Option names a `--launch-api` reply lists.
    pub fn options(api: &serde_json::Value) -> Vec<String> {
        api.get("options").and_then(|o| o.as_array()).map(|a| a.iter().filter_map(|o| o.get("name")?.as_str().map(String::from)).collect()).unwrap_or_default()
    }
    pub fn client_options(&self) -> Vec<String> { Self::options(&self.client_api) }
    pub fn prepare_options(&self) -> Vec<String> { Self::options(&self.prepare_api) }
    /// What the client loads (`content` of its reply).
    pub fn content(&self) -> super::registry::Support { super::registry::Support::from_api(&self.client_api) }
}

pub fn read_record(paths: &Paths, id: &str) -> Option<BuildRecord> {
    super::check_build_id(id).ok()?;
    let r: BuildRecord = serde_json::from_slice(&std::fs::read(super::build_dir(paths, id).join("build.json")).ok()?).ok()?;
    r.client(paths).is_file().then_some(r)
}

/// Every build on this computer, newest first.
pub fn installed(paths: &Paths) -> Vec<BuildRecord> {
    let mut v: Vec<BuildRecord> = std::fs::read_dir(super::builds_dir(paths)).into_iter().flatten().flatten()
        .filter_map(|e| read_record(paths, &e.file_name().to_string_lossy())).collect();
    v.sort_by(|a, b| (&b.date, &b.id).cmp(&(&a.date, &a.id)));
    v
}

/// Where an offered build comes from.
#[derive(Debug, Clone)]
pub enum Origin {
    /// Pinned by the signed releases list: the file's SHA-256 and size are signed.
    Signed { tag: String, file: dist::File, bases: Vec<String> },
    /// A GitHub release: checked against its signed `SHA256SUMS`.
    GitHub { tag: String },
}

#[derive(Debug, Clone)]
pub struct Offered { pub id: String, pub title: String, pub date: String, pub commit: Option<String>, pub origin: Origin }

/// A build in New Instance's list.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BuildItem {
    pub id: String,
    pub title: String,
    pub date: String,
    /// On this computer already.
    pub downloaded: bool,
    /// Still offered by Horizon for this computer.
    pub online: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BuildList {
    /// The Minecraft version the builds are for.
    pub minecraft: String,
    pub builds: Vec<BuildItem>,
    /// Horizon makes builds for this kind of computer at all.
    pub platform_supported: bool,
    /// What couldn't be read (as sentences).
    pub notices: Vec<String>,
}

/// "nightly-<date>-<short commit>" from a Nightly's title ("Nightly 2026-11-22 · f1bb66f · ..."),
/// else the tag itself; None for tags that aren't game builds.
pub fn build_id(tag: &str, title: &str) -> Option<String> {
    if ["launcher@", "sdk-", "snapshot", "mixins", "horizon-mixins"].iter().any(|p| tag.starts_with(p)) { return None; }
    if let Some(rest) = title.strip_prefix("Nightly ") {
        let mut parts = rest.split(" · ").map(str::trim);
        let date = parts.next()?;
        let short = parts.next()?;
        let ok = date.len() == 10 && short.len() >= 7 && short.chars().all(|c| c.is_ascii_hexdigit());
        return ok.then(|| format!("nightly-{date}-{}", short.to_ascii_lowercase()));
    }
    if tag.starts_with("nightly") { return None; }
    super::check_build_id(tag).ok().map(|_| tag.to_string())
}

/// The date in a build id ("nightly-2026-11-22-f1bb66f" → "2026-11-22"), or "".
pub fn date_of(id: &str) -> String {
    id.strip_prefix("nightly-").and_then(|r| r.get(..10)).map(String::from)
        .or_else(|| id.strip_prefix('v').and_then(|r| r.get(..10)).map(|d| d.replace('.', "-")))
        .unwrap_or_default()
}

fn short_commit(id: &str) -> Option<String> {
    id.strip_prefix("nightly-").and_then(|r| r.get(11..)).filter(|s| !s.is_empty()).map(String::from)
}

/// Builds the signed releases list offers for this computer.
pub fn signed_offers(body: &dist::Releases, asset: &str) -> Vec<Offered> {
    body.tags.iter().filter_map(|t| {
        let file = t.files.iter().find(|f| f.name == asset)?.clone();
        let id = build_id(&t.tag, &t.title)?;
        let short = short_commit(&id);
        let commit = short.as_ref().and_then(|s| body.objects.keys().filter_map(|k| k.strip_prefix("horizon@")).find(|c| c.starts_with(s.as_str())).map(String::from)).or(short);
        Some(Offered { date: date_of(&id), title: super::build_label(&id), commit, id, origin: Origin::Signed { tag: t.tag.clone(), file, bases: body.bases() } })
    }).collect()
}

#[derive(Deserialize)]
struct GhRelease { tag_name: String, #[serde(default)] name: Option<String>, #[serde(default)] draft: bool, #[serde(default)] assets: Vec<GhAsset> }
#[derive(Deserialize)]
struct GhAsset { name: String }

fn github_offers(list: &[GhRelease], asset: &str) -> Vec<Offered> {
    list.iter().filter(|r| !r.draft && r.assets.iter().any(|a| a.name == asset) && r.assets.iter().any(|a| a.name == "SHA256SUMS")).filter_map(|r| {
        let id = build_id(&r.tag_name, r.name.as_deref().unwrap_or(""))?;
        Some(Offered { date: date_of(&id), title: super::build_label(&id), commit: short_commit(&id), id, origin: Origin::GitHub { tag: r.tag_name.clone() } })
    }).collect()
}

/// Every build offered for this computer (signed list first), and what couldn't be read.
pub async fn offered(http: &Http, paths: &Paths) -> (Vec<Offered>, Vec<String>) {
    let Some(asset) = host_asset() else { return (vec![], vec![]) };
    let mut out: Vec<Offered> = vec![];
    let mut notices = vec![];
    let store = super::lists(paths);
    let (signed, gh) = futures::join!(store.refresh(http, Kind::Releases), http.get_json::<Vec<GhRelease>>(GITHUB_RELEASES));
    match signed.and_then(|l| serde_json::from_slice::<dist::Releases>(&l.payload).map_err(|e| Error::Other(format!("Horizon's releases list doesn't read: {e}")))) {
        Ok(body) => out.extend(signed_offers(&body, asset)),
        Err(e) => notices.push(e.to_string()),
    }
    match gh {
        Ok(list) => for o in github_offers(&list, asset) { if !out.iter().any(|x| x.id == o.id) { out.push(o); } },
        Err(e) if out.is_empty() => notices.push(format!("GitHub's list of Horizon releases couldn't be read: {e}")),
        Err(_) => {}
    }
    out.sort_by(|a, b| (&b.date, &b.id).cmp(&(&a.date, &a.id)));
    (out, notices)
}

/// New Instance's list: builds offered now plus every build already downloaded.
pub async fn list(http: &Http, paths: &Paths) -> BuildList {
    let (offers, notices) = offered(http, paths).await;
    let local = installed(paths);
    let mut builds: Vec<BuildItem> = offers.iter().map(|o| BuildItem {
        id: o.id.clone(), title: o.title.clone(), date: o.date.clone(), downloaded: local.iter().any(|l| l.id == o.id), online: true,
    }).collect();
    for l in &local {
        if !builds.iter().any(|b| b.id == l.id) {
            builds.push(BuildItem { id: l.id.clone(), title: l.title.clone(), date: l.date.clone(), downloaded: true, online: false });
        }
    }
    builds.sort_by(|a, b| (&b.date, &b.id).cmp(&(&a.date, &a.id)));
    let minecraft = local.first().map(|l| l.minecraft.clone()).unwrap_or_else(|| super::FALLBACK_MINECRAFT.into());
    BuildList { minecraft, builds, platform_supported: host_asset().is_some(), notices }
}

/// The newest build offered or downloaded, for "a newer Horizon is out".
pub fn newest(list: &BuildList) -> Option<&BuildItem> { list.builds.first() }

/// Make sure build `id` is on this computer, downloading and checking it when it isn't.
pub async fn ensure(http: &Http, paths: &Paths, id: &str, progress: Option<crate::download::ProgressFn>) -> Result<BuildRecord> {
    super::check_build_id(id)?;
    if let Some(r) = read_record(paths, id) { return Ok(r); }
    let asset = host_asset().ok_or_else(|| Error::Other(format!("Horizon doesn't make builds for {} on this kind of processor.", platform_name())))?;
    let (offers, notices) = offered(http, paths).await;
    let Some(o) = offers.into_iter().find(|o| o.id == id) else {
        let why = notices.first().map(|n| format!(" ({n})")).unwrap_or_default();
        return Err(Error::Other(format!("{} isn't on this computer, and Horizon doesn't offer it for {} any more{why}. Pick another build in the instance's settings.", super::build_label(id), platform_name())));
    };
    let downloads = super::root(paths).join("downloads").join(id);
    std::fs::create_dir_all(&downloads).at(&downloads)?;
    let archive = downloads.join(asset);
    let (tag, job) = match &o.origin {
        Origin::Signed { tag, file, bases } => {
            let url = dist::fill(&bases[0], tag, &file.name);
            (tag.clone(), crate::download::Job::new(url, archive.clone()).sha256(Some(file.sha256.clone())).size(Some(file.size)))
        }
        Origin::GitHub { tag } => {
            let sha = github_checked_sum(http, tag, id, asset).await?;
            (tag.clone(), crate::download::Job::new(format!("{GITHUB_DOWNLOAD}/{tag}/{asset}"), archive.clone()).sha256(Some(sha)))
        }
    };
    // A partly downloaded or stale archive is never trusted: always downloaded and checked again.
    let _ = std::fs::remove_file(&archive);
    crate::download::download_all(http, vec![job], 1, progress).await?;
    let dest = super::build_dir(paths, id);
    let staging = dest.with_extension("part");
    let _ = std::fs::remove_dir_all(&staging);
    let a = archive.clone();
    let s = staging.clone();
    tokio::task::spawn_blocking(move || unpack(&a, &s)).await.map_err(|e| Error::Other(e.to_string()))??;
    let _ = std::fs::remove_dir_all(&dest);
    std::fs::rename(&staging, &dest).at(&dest)?;
    let _ = std::fs::remove_dir_all(&downloads);
    let client_api = probe(&dest.join(exe("horizon-client"))).await?;
    let prepare_api = probe(&dest.join(exe("horizon-prepare"))).await?;
    let record = BuildRecord {
        id: id.to_string(), title: o.title, tag, origin: match o.origin { Origin::Signed { .. } => "signed".into(), Origin::GitHub { .. } => "github".into() },
        commit: o.commit, date: o.date,
        minecraft: prepare_api.get("minecraft").and_then(|v| v.as_str()).or(client_api.get("minecraft").and_then(|v| v.as_str())).unwrap_or(super::FALLBACK_MINECRAFT).to_string(),
        java_major: prepare_api.get("java_major").and_then(|v| v.as_u64()).map(|v| v as u32).unwrap_or(super::FALLBACK_JAVA),
        client_api, prepare_api, downloaded: Some(chrono::Utc::now()),
    };
    let f = dest.join("build.json");
    std::fs::write(&f, serde_json::to_vec_pretty(&record).unwrap()).at(&f)?;
    Ok(record)
}

/// The SHA-256 of `asset` in GitHub release `tag`, from its `SHA256SUMS` once a Horizon
/// release key's signature over it checks out: `SHA256SUMS.v2.sig` (signed for the build's
/// own version) or `SHA256SUMS.sig` (signed for the tag, or "nightly" for Nightlies).
async fn github_checked_sum(http: &Http, tag: &str, id: &str, asset: &str) -> Result<String> {
    let get = async |f: &str| http.get_bytes(&format!("{GITHUB_DOWNLOAD}/{tag}/{f}")).await;
    let sums = get("SHA256SUMS").await?;
    let mut verified = None;
    if let Ok(sig) = get("SHA256SUMS.v2.sig").await {
        verified = dist::verify_sums(id, &sums, &String::from_utf8_lossy(&sig)).ok();
    }
    if verified.is_none() && let Ok(sig) = get("SHA256SUMS.sig").await {
        let channel = if tag.starts_with("nightly") { "nightly" } else { tag };
        verified = dist::verify_sums(channel, &sums, &String::from_utf8_lossy(&sig)).ok();
    }
    let listed = verified.ok_or_else(|| Error::Other(format!("{} couldn't be checked: its checksums aren't signed by Horizon, so it wasn't installed.", super::build_label(id))))?;
    listed.into_iter().find(|(n, _)| n == asset).map(|(_, h)| h)
        .ok_or_else(|| Error::Other(format!("{} has no {} in its signed checksums.", super::build_label(id), asset)))
}

/// Unpack a build archive (zip or tar.gz) into `dest`, without its single top folder.
pub fn unpack(archive: &Path, dest: &Path) -> Result<()> {
    let tmp = dest.with_extension("unpack");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).at(&tmp)?;
    let name = archive.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let file = std::fs::File::open(archive).at(archive)?;
    let bad = |m: String| Error::Archive { path: archive.to_path_buf(), msg: m };
    if name.ends_with(".zip") {
        let mut z = zip::ZipArchive::new(file).map_err(|e| bad(e.to_string()))?;
        z.extract(&tmp).map_err(|e| bad(e.to_string()))?;
    } else {
        let mut t = tar::Archive::new(flate2::read::GzDecoder::new(file));
        t.set_preserve_permissions(true);
        for entry in t.entries().map_err(|e| bad(e.to_string()))? {
            let mut entry = entry.map_err(|e| bad(e.to_string()))?;
            // unpack_in refuses paths that leave the folder.
            entry.unpack_in(&tmp).map_err(|e| bad(e.to_string()))?;
        }
    }
    // One top folder ("horizon-macos-arm64/"): its contents are the build.
    let entries: Vec<PathBuf> = std::fs::read_dir(&tmp).at(&tmp)?.flatten().map(|e| e.path()).collect();
    let root = match entries.as_slice() { [only] if only.is_dir() => only.clone(), _ => tmp.clone() };
    let _ = std::fs::remove_dir_all(dest);
    std::fs::rename(&root, dest).at(dest)?;
    let _ = std::fs::remove_dir_all(&tmp);
    #[cfg(unix)]
    for bin in ["horizon-client", "horizon-prepare", "horizon-ctl", "horizon-server"] {
        use std::os::unix::fs::PermissionsExt;
        let p = dest.join(bin);
        if p.is_file() { let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)); }
    }
    if !dest.join(exe("horizon-client")).is_file() || !dest.join(exe("horizon-prepare")).is_file() {
        return Err(bad("it has no horizon-client and horizon-prepare".into()));
    }
    Ok(())
}

/// A command for a Horizon program, without a console window on Windows.
pub fn command(program: &Path) -> tokio::process::Command {
    #[allow(unused_mut)]
    let mut c = tokio::process::Command::new(program);
    #[cfg(windows)]
    c.creation_flags(crate::platform::CREATE_NO_WINDOW);
    c
}

/// `<program> --launch-api`: one JSON object on stdout.
pub async fn probe(program: &Path) -> Result<serde_json::Value> {
    let out = tokio::time::timeout(std::time::Duration::from_secs(60), command(program).arg("--launch-api").current_dir(program.parent().unwrap_or(Path::new("."))).output()).await
        .map_err(|_| Error::Other(format!("{} didn't answer.", program.display())))?
        .map_err(|e| Error::Other(format!("{} couldn't be started: {e}", program.display())))?;
    if !out.status.success() {
        return Err(Error::Other(format!("{} refused --launch-api: {}", program.file_name().unwrap_or_default().to_string_lossy(), String::from_utf8_lossy(&out.stderr).trim())));
    }
    serde_json::from_slice(&out.stdout).map_err(|source| Error::Json { what: format!("{} --launch-api", program.display()), source })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_ids_come_from_titles() {
        assert_eq!(build_id("nightly", "Nightly 2026-11-22 · f1bb66f").as_deref(), Some("nightly-2026-11-22-f1bb66f"));
        assert_eq!(build_id("nightly-2026-12-06-11cd443", "Nightly 2026-12-06 · 11cd443 · legacy (built off GitHub)").as_deref(), Some("nightly-2026-12-06-11cd443"));
        assert_eq!(build_id("launcher@0.2.109", "Horizon launcher 0.2.109"), None);
        assert_eq!(build_id("sdk-f1bb66f353cf67f2aa4665293fc75c8d91186fc7", "Mod SDK for f1bb66f"), None);
        assert_eq!(build_id("v2026.10.12", "Horizon 2026.10.12").as_deref(), Some("v2026.10.12"));
        assert_eq!(build_id("nightly", "Something else"), None);
        assert_eq!(date_of("nightly-2026-11-22-f1bb66f"), "2026-11-22");
        assert_eq!(super::super::build_label("nightly-2026-11-22-f1bb66f"), "Nightly 2026-11-22 · f1bb66f");
    }

    #[test]
    fn signed_offers_need_this_platforms_file() {
        let body: dist::Releases = serde_json::from_value(serde_json::json!({
            "bases": ["https://dl.playhorizon.dev/{tag}/{file}"],
            "objects": {"horizon@f1bb66f353cf67f2aa4665293fc75c8d91186fc7": {"sha256": "00", "size": 1}},
            "tags": [
                {"tag": "nightly-2026-12-06-11cd443", "title": "Nightly 2026-12-06 · 11cd443", "sums": "", "files": [{"name": "horizon-linux-x86_64.tar.gz", "sha256": "aa", "size": 1}]},
                {"tag": "nightly-2026-11-22-f1bb66f", "title": "Nightly 2026-11-22 · f1bb66f", "sums": "", "files": [
                    {"name": "horizon-linux-x86_64.tar.gz", "sha256": "bb", "size": 1}, {"name": "horizon-macos-arm64.zip", "sha256": "cc", "size": 2}]},
                {"tag": "launcher@0.2.109", "title": "Horizon launcher", "sums": "", "files": [{"name": "horizon-macos-arm64.zip", "sha256": "dd", "size": 1}]}
            ]
        })).unwrap();
        let mac = signed_offers(&body, "horizon-macos-arm64.zip");
        assert_eq!(mac.len(), 1);
        assert_eq!(mac[0].id, "nightly-2026-11-22-f1bb66f");
        assert_eq!(mac[0].commit.as_deref(), Some("f1bb66f353cf67f2aa4665293fc75c8d91186fc7"));
        let linux = signed_offers(&body, "horizon-linux-x86_64.tar.gz");
        assert_eq!(linux.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(), ["nightly-2026-12-06-11cd443", "nightly-2026-11-22-f1bb66f"]);
    }

    #[test]
    fn unpacks_without_the_top_folder() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("horizon-macos-arm64.zip");
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            use std::io::Write;
            for f in ["horizon-macos-arm64/horizon-client", "horizon-macos-arm64/horizon-prepare", "horizon-macos-arm64/research-lock.json"] {
                z.start_file(if cfg!(windows) && !f.ends_with(".json") { format!("{f}.exe") } else { f.to_string() }, o).unwrap();
                z.write_all(b"x").unwrap();
            }
            z.finish().unwrap();
        }
        let dest = dir.path().join("builds/b");
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        unpack(&zip_path, &dest).unwrap();
        assert!(dest.join(exe("horizon-client")).is_file() && dest.join("research-lock.json").is_file());
    }
}
