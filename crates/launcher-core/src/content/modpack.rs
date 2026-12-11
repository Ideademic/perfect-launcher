//! Modpacks: import Modrinth `.mrpack` and CurseForge modpack zips, and update
//! an instance to another version of its pack.
//!
//! An import records what the pack put where in
//! `instances/<id>/.perfectlauncher/pack.json` (outside the game dir, so it's
//! never exported): the pack's content files and every override file with its
//! SHA-1 as written. An update uses that to tell the pack's files from the
//! person's own, and to see which config files they changed.

use super::export::{PackMeta, PackSource, META_FILE};
use super::{curseforge, is_disabled, modrinth, Content, FileRef, Installed, Kind, Manifest, Source};
use crate::download::{download_all, download_each, Job};
use crate::error::IoCtx;
use crate::instance::{Instance, Loader, LoaderKind};
use crate::paths::{ensure_parent, Paths};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Debug, serde::Serialize)]
pub struct Imported {
    pub instance: Instance,
    /// Files the pack needs that the author only allows from their site: (name, page).
    pub manual: Vec<(String, String)>,
    /// Files that couldn't be downloaded (a private source without a key, a dead link).
    /// The instance is made anyway; these wait in `.perfectlauncher/pending.json`.
    pub pending: Vec<Pending>,
    /// Custom sources the pack's files come from that aren't in Settings → Sources.
    pub missing_sources: Vec<PackSource>,
    /// What changed on the way in, as sentences (a Horizon build this computer can't get).
    #[serde(default)]
    pub notes: Vec<String>,
}

/// A pack file that couldn't be downloaded during an import, kept so it can
/// be tried again (after adding its source or an API key) or removed.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Pending {
    /// Game-dir relative.
    pub path: String,
    pub urls: Vec<String>,
    #[serde(default)]
    pub sha1: Option<String>,
    #[serde(default)]
    pub sha512: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    /// The custom source the pack says the file is from.
    #[serde(default)]
    pub source: Option<PackSource>,
    /// Why the download failed, as a sentence.
    pub error: String,
    /// A Horizon registry file (project, version): checked against the registry once downloaded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub horizon: Option<(String, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

/// `instances/<id>/.perfectlauncher/pending.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PendingList { pub items: Vec<Pending> }

impl PendingList {
    fn file(paths: &Paths, inst: &Instance) -> PathBuf { paths.instance_dir(&inst.id).join(".perfectlauncher").join("pending.json") }
    pub fn load(paths: &Paths, inst: &Instance) -> Self {
        std::fs::read(Self::file(paths, inst)).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default()
    }
    pub fn save(&self, paths: &Paths, inst: &Instance) -> Result<()> {
        let f = Self::file(paths, inst);
        if self.items.is_empty() { let _ = std::fs::remove_file(&f); return Ok(()); }
        ensure_parent(&f).at(&f)?;
        std::fs::write(&f, serde_json::to_vec_pretty(self).unwrap()).at(&f)
    }
    /// Forget a pending file (the person gave up on it).
    pub fn remove(paths: &Paths, inst: &Instance, path: &str) -> Result<()> {
        let mut l = Self::load(paths, inst);
        l.items.retain(|p| p.path != path);
        l.save(paths, inst)
    }
}

/// Why a pack file didn't download, as a sentence.
fn download_problem(e: &Error, from: Option<&PackSource>) -> String {
    let src = from.map(|s| format!(" from {}", s.name)).unwrap_or_default();
    match e {
        Error::Status { status: 401 | 403, .. } => format!("The download{src} was refused. It may need an API key."),
        Error::Status { status: 404, .. } if from.is_some() => format!("The file{src} wasn't found. If the source is private, it needs an API key."),
        Error::Status { status: 404, .. } => "The file isn't at its download link any more.".into(),
        Error::Checksum { .. } => "The downloaded file isn't the one the pack lists (its checksum differs).".into(),
        e => format!("Couldn't download it{src}: {e}"),
    }
}

type Zip = zip::ZipArchive<std::fs::File>;

fn open_zip(path: &Path) -> Result<Zip> {
    let f = std::fs::File::open(path).at(path)?;
    zip::ZipArchive::new(f).map_err(|e| Error::Archive { path: path.into(), msg: e.to_string() })
}

fn read_entry(z: &mut Zip, name: &str, path: &Path) -> Result<Vec<u8>> {
    let mut e = z.by_name(name).map_err(|_| Error::Archive { path: path.into(), msg: format!("{name} is missing; is this really a modpack?") })?;
    let mut v = vec![];
    e.read_to_end(&mut v).at(path)?;
    Ok(v)
}

pub(crate) fn safe_rel(p: &str) -> bool {
    !p.starts_with('/') && !p.contains('\\') && !p.split('/').any(|c| c == ".." || c.is_empty()) && !p.contains(':')
}

fn sha1_of(r: &mut impl Read) -> std::io::Result<String> {
    use sha1::Digest as _;
    let mut h = sha1::Sha1::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 { break; }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

/// SHA-1 of a file in the game dir, None when it isn't there (or is a folder).
fn disk_sha1(game: &Path, rel: &str) -> Option<String> {
    if !safe_rel(rel) { return None; }
    crate::download::sha1_file(&game.join(rel)).ok().map(|h| h.to_lowercase())
}

// ---------- what an import recorded ----------

/// A file the pack put in the game dir.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PackEntry {
    /// Game-dir relative, as the pack names it (without ".disabled").
    pub path: String,
    #[serde(default)]
    pub sha1: Option<String>,
    /// The file's project on the pack's platform, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// Where `project` is, when it isn't the record's `files_source`
    /// (a custom source's file in a Modrinth pack).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
}

/// `instances/<id>/.perfectlauncher/pack.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackRecord {
    /// Where the pack came from; None for a pack file the person picked.
    #[serde(default)]
    pub source: Option<Source>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub version_id: Option<String>,
    #[serde(default)]
    pub version_name: Option<String>,
    /// The platform the pack's content files are from.
    pub files_source: Source,
    /// Content the pack downloads (mods, resource packs, ...).
    pub files: Vec<PackEntry>,
    /// Override files as written, with their SHA-1, to spot later edits.
    pub overrides: Vec<PackEntry>,
}

impl PackRecord {
    fn file(paths: &Paths, inst: &Instance) -> PathBuf { paths.instance_dir(&inst.id).join(".perfectlauncher").join("pack.json") }
    pub fn load(paths: &Paths, inst: &Instance) -> Option<Self> {
        std::fs::read(Self::file(paths, inst)).ok().and_then(|d| serde_json::from_slice(&d).ok())
    }
    pub fn save(&self, paths: &Paths, inst: &Instance) -> Result<()> {
        let f = Self::file(paths, inst);
        ensure_parent(&f).at(&f)?;
        std::fs::write(&f, serde_json::to_vec_pretty(self).unwrap()).at(&f)
    }
}

// ---------- the pack's own content ----------
//
// What a modpack (from a source) put in the content folders is the pack's:
// it updates with the pack only (never one by one), can be disabled but not
// removed, and installing another version of one of its projects keeps the
// pack's file (disabled) and adds the person's own copy beside it
// (`Installed::over_pack`). Not to be confused with `Installed::locked`,
// which pins one item's version (pack updates respect it too).

/// The sentence for trying to remove one of the pack's files.
pub const CANT_REMOVE: &str = "That came with the modpack, so it can't be removed. Disable it instead.";

/// Content folders whose files (directly inside) count as content when a pack's overrides put them there.
const CONTENT_DIRS: [&str; 4] = ["mods/", "resourcepacks/", "shaderpacks/", "datapacks/"];

/// What the instance's pack put in its content folders, as their current paths
/// (with ".disabled" when disabled), from pack.json and the manifest: the pack's
/// files and override files directly in a content folder. Empty for instances
/// not from a pack on a source, or without a pack.json (imported before it existed).
pub fn pack_content_paths(paths: &Paths, inst: &Instance) -> Vec<String> {
    if inst.source.as_deref().and_then(parse_source).is_none() { return vec![]; }
    let Some(r) = PackRecord::load(paths, inst) else { return vec![] };
    let manifest = Manifest::load(paths, inst);
    let game = inst.game_dir(paths);
    let content_override = |o: &&PackEntry| CONTENT_DIRS.iter().any(|d| o.path.strip_prefix(d).is_some_and(|rest| !rest.is_empty() && !rest.contains('/')));
    let mut out = std::collections::BTreeSet::new();
    for e in r.files.iter().chain(r.overrides.iter().filter(content_override)) {
        let off = format!("{}.disabled", e.path);
        // Like `plan_files`: the item at that path (maybe disabled), else the same project (not the person's own copy).
        let item = manifest.items.iter().find(|i| i.path == e.path || i.path == off).or_else(|| {
            let p = e.project.as_deref().filter(|p| !p.is_empty())?;
            let source = e.source.as_ref().unwrap_or(&r.files_source);
            manifest.items.iter().find(|i| &i.source == source && i.project_id == p && i.kind == Kind::of_path(&e.path) && !i.over_pack)
        });
        match item {
            Some(i) => { out.insert(i.path.clone()); }
            None => {
                if let Some(p) = [&e.path, &off].into_iter().find(|p| safe_rel(p) && game.join(p).is_file()) { out.insert(p.clone()); }
            }
        }
    }
    out.into_iter().collect()
}

/// [`pack_content_paths`] as a set.
pub fn pack_paths(paths: &Paths, inst: &Instance) -> HashSet<String> {
    pack_content_paths(paths, inst).into_iter().collect()
}

/// Refuse removing any of `rel` that's one of the pack's own files.
pub fn check_removable(paths: &Paths, inst: &Instance, rel: &[String]) -> Result<()> {
    let pack = pack_paths(paths, inst);
    if rel.iter().any(|p| pack.contains(p)) { Err(Error::Other(CANT_REMOVE.into())) } else { Ok(()) }
}

/// A pack version on a platform.
#[derive(Debug, Clone)]
pub struct Origin { pub source: Source, pub project: String, pub version_id: String, pub version_name: String }

impl Origin {
    /// `Instance::source`: "modrinth:<project>:<version>", "curseforge:<project>:<file>"
    /// or "custom:<source id>:<project>:<version>".
    fn tag(&self) -> String { format!("{}:{}:{}", self.source.key(), self.project, self.version_id) }
}

/// Read `Instance::source`: (source, project, version if recorded).
pub fn parse_source(s: &str) -> Option<(Source, String, Option<String>)> {
    let (source, rest) = match s.split_once(':')? {
        ("modrinth", rest) => (Source::Modrinth, rest),
        ("curseforge", rest) => (Source::CurseForge, rest),
        ("custom", rest) => {
            let (id, rest) = rest.split_once(':')?;
            (Source::parse(&format!("custom:{id}"))?, rest)
        }
        _ => return None,
    };
    let mut it = rest.splitn(2, ':');
    let project = it.next().filter(|p| !p.is_empty())?.to_string();
    let version = it.next().filter(|v| !v.is_empty()).map(String::from);
    Some((source, project, version))
}

// ---------- reading a pack ----------

struct PackFile {
    path: String, url: Option<String>, urls: Vec<String>, sha1: Option<String>, sha512: Option<String>, size: Option<u64>, page: String, item: Installed,
    /// Horizon's registry pins files by SHA-256.
    sha256: Option<String>,
    /// The custom source the pack says it's from (perfectlauncher.json).
    from: Option<PackSource>,
}
struct Override { path: String, index: usize, sha1: String }
struct Parsed {
    name: String,
    minecraft: String,
    loader: Loader,
    files_source: Source,
    files: Vec<PackFile>,
    overrides: Vec<Override>,
    /// Custom sources the pack names (perfectlauncher.json).
    sources: Vec<PackSource>,
    /// Pack files that arrive turned off (a shared Horizon instance's).
    disabled: Vec<String>,
}

impl Parsed {
    fn entries(&self) -> Vec<PackEntry> {
        self.files.iter().map(|f| PackEntry {
            path: f.path.clone(), sha1: f.sha1.clone(), project: Some(f.item.project_id.clone()).filter(|p| !p.is_empty()),
            source: Some(f.item.source.clone()).filter(|s| s != &self.files_source && !f.item.project_id.is_empty()),
        }).collect()
    }
    fn override_entries(&self) -> Vec<PackEntry> {
        self.overrides.iter().map(|o| PackEntry { path: o.path.clone(), sha1: Some(o.sha1.clone()), project: None, source: None }).collect()
    }
    fn record(&self, origin: Option<&Origin>) -> PackRecord {
        PackRecord {
            source: origin.map(|o| o.source.clone()), project: origin.map(|o| o.project.clone()),
            version_id: origin.map(|o| o.version_id.clone()), version_name: origin.map(|o| o.version_name.clone()),
            files_source: self.files_source.clone(), files: self.entries(), overrides: self.override_entries(),
        }
    }
}

/// Every file under the override folders (later folders win), hashed.
fn list_overrides(z: &mut Zip, prefixes: &[&str], path: &Path) -> Result<Vec<Override>> {
    let mut out: Vec<Override> = vec![];
    let mut pos: HashMap<String, usize> = HashMap::new();
    for prefix in prefixes {
        let prefix = format!("{}/", prefix.trim_end_matches('/'));
        for i in 0..z.len() {
            let mut e = z.by_index(i).map_err(|e| Error::Archive { path: path.into(), msg: e.to_string() })?;
            let Some(name) = e.enclosed_name() else { continue };
            let name = name.to_string_lossy().replace('\\', "/");
            let Some(rel) = name.strip_prefix(&prefix) else { continue };
            if rel.is_empty() || e.is_dir() || rel.split('/').any(|c| c.is_empty() || c == "..") { continue; }
            let o = Override { path: rel.to_string(), index: i, sha1: sha1_of(&mut e).at(path)? };
            match pos.get(&o.path) {
                Some(&n) => out[n] = o,
                None => { pos.insert(o.path.clone(), out.len()); out.push(o); }
            }
        }
    }
    Ok(out)
}

fn write_override(z: &mut Zip, o: &Override, game: &Path, path: &Path) -> Result<()> {
    let mut e = z.by_index(o.index).map_err(|e| Error::Archive { path: path.into(), msg: e.to_string() })?;
    let out = game.join(&o.path);
    if out.is_dir() { return Ok(()); }
    ensure_parent(&out).at(&out)?;
    let mut f = std::fs::File::create(&out).at(&out)?;
    std::io::copy(&mut e, &mut f).at(&out)?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MrIndex { name: String, files: Vec<MrFile>, dependencies: HashMap<String, String> }
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MrFile { path: String, hashes: HashMap<String, String>, env: Option<MrEnv>, downloads: Vec<String>, file_size: Option<u64> }
#[derive(Deserialize)]
struct MrEnv { client: Option<String> }

fn blank_item(source: Source, path: &str) -> Installed {
    Installed {
        source, project_id: String::new(), version_id: String::new(), version_name: String::new(),
        title: path.rsplit('/').next().unwrap_or(path).to_string(), kind: Kind::of_path(path), path: path.to_string(),
        dependency: false, locked: false, icon: None, requires: vec![], over_pack: false,
    }
}

async fn parse_mrpack(c: &Content, z: &mut Zip, file: &Path) -> Result<Parsed> {
    let index: MrIndex = serde_json::from_slice(&read_entry(z, "modrinth.index.json", file)?)
        .map_err(|e| Error::Json { what: "modrinth.index.json".into(), source: e })?;
    let minecraft = index.dependencies.get("minecraft").cloned().ok_or_else(|| Error::Other("The pack doesn't say which Minecraft version it needs.".into()))?;
    let d = &index.dependencies;
    let loader = if let Some(v) = d.get("neoforge") { Loader { kind: LoaderKind::NeoForge, version: Some(v.clone()) } }
        else if let Some(v) = d.get("forge") { Loader { kind: LoaderKind::Forge, version: Some(v.clone()) } }
        else if let Some(v) = d.get("quilt-loader") { Loader { kind: LoaderKind::Quilt, version: Some(v.clone()) } }
        else if let Some(v) = d.get("fabric-loader") { Loader { kind: LoaderKind::Fabric, version: Some(v.clone()) } }
        else { Loader { kind: LoaderKind::Vanilla, version: None } };

    // Perfect Launcher's metadata says which files come from custom sources (and makes a Horizon pack a Horizon instance).
    let meta = read_entry(z, META_FILE, file).ok().and_then(|b| serde_json::from_slice::<PackMeta>(&b).ok());
    let sources = meta.as_ref().map(|m| m.sources.clone()).unwrap_or_default();
    let horizon = meta.and_then(|m| m.horizon);
    let (loader, minecraft) = match &horizon {
        Some(h) => (Loader { kind: LoaderKind::Horizon, version: Some(h.build.clone()) }, if h.minecraft.is_empty() { minecraft } else { h.minecraft.clone() }),
        None => (loader, minecraft),
    };
    let from_of = |path: &str| sources.iter().find(|s| s.files.iter().any(|f| f == path)).cloned();
    let mut files = vec![];
    for f in &index.files {
        if f.env.as_ref().and_then(|e| e.client.as_deref()) == Some("unsupported") { continue; }
        if !safe_rel(&f.path) { continue; }
        let Some(url) = f.downloads.first() else { continue };
        files.push(PackFile {
            path: f.path.clone(), url: Some(url.clone()), urls: f.downloads.clone(), sha1: f.hashes.get("sha1").map(|h| h.to_lowercase()),
            sha512: f.hashes.get("sha512").map(|h| h.to_lowercase()), size: f.file_size,
            page: String::new(), item: blank_item(Source::Modrinth, &f.path), from: from_of(&f.path), sha256: None,
        });
    }
    identify_pack_files(c, &mut files).await;
    // A Horizon instance's registry files: downloaded from the link, checked like a registry install.
    let mut disabled = vec![];
    for h in horizon.iter().flat_map(|h| &h.content) {
        let base = h.path.trim_end_matches(".disabled");
        let folder_ok = ["horizon-mods/", "horizon-native-mods/", "resourcepacks/", "shaderpacks/", "datapacks/"].iter()
            .any(|d| base.strip_prefix(d).is_some_and(|n| !n.is_empty() && !n.contains('/')));
        if !safe_rel(base) || !folder_ok || !(h.url.starts_with("https://") || (cfg!(test) && h.url.starts_with("http://127.0.0.1"))) || !crate::horizon::hmod::valid_id(&h.project) { continue; }
        let path = base.to_string();
        if !h.enabled { disabled.push(path.clone()); }
        let item = Installed { source: Source::Horizon, project_id: h.project.clone(), version_id: h.version.clone(), version_name: h.version.clone(),
            title: if h.title.is_empty() { h.project.clone() } else { h.title.clone() }, ..blank_item(Source::Horizon, &path) };
        files.push(PackFile { path, url: Some(h.url.clone()), urls: vec![h.url.clone()], sha1: Some(h.sha1.to_lowercase()), sha512: None, size: Some(h.size),
            page: format!("{}/{}", crate::horizon::registry::SITE, h.project), item, from: None, sha256: Some(h.sha256.to_lowercase()) });
    }
    let overrides = list_overrides(z, &["overrides", "client-overrides"], file)?;
    Ok(Parsed { name: index.name, minecraft, loader, files_source: Source::Modrinth, files, overrides, sources, disabled })
}

/// Tie a pack's files to their projects (best effort), so they can be
/// updated and recognised across pack versions: each file is looked up on
/// the source the pack names for it first, then on every enabled source in
/// priority order (Modrinth by SHA-1, custom sources by their cached hashes).
async fn identify_pack_files(c: &Content, files: &mut [PackFile]) {
    let hashes: Vec<String> = files.iter().filter_map(|f| f.sha1.clone()).collect();
    let mr = if c.enabled(&Source::Modrinth) { modrinth::identify(&c.http, &hashes).await.ok() } else { None };
    let mut snaps = vec![];
    for cs in c.enabled_custom() {
        if let Ok(s) = c.snapshot(&cs.config.id).await { let ix = s.hashes(); snaps.push((cs.config.source(), s, ix)); }
    }
    let mut seen = HashSet::new();
    for f in files.iter_mut() {
        let mut order: Vec<Source> = c.order.clone();
        if let Some(h) = f.from.as_ref().and_then(|p| c.source_for(p)) { order.retain(|s| s != &h); order.insert(0, h); }
        for src in order {
            let k = match &src {
                Source::Modrinth => f.sha1.as_ref().and_then(|h| mr.as_ref()?.get(h)).map(|k| modrinth::Known {
                    project_id: k.project_id.clone(), version_id: k.version_id.clone(), version_name: k.version_name.clone(), title: k.title.clone(), requires: k.requires.clone(),
                }),
                Source::CurseForge | Source::Horizon => None,
                Source::Custom(_) => snaps.iter().find(|(s, ..)| s == &src)
                    .and_then(|(_, s, ix)| s.known(ix, &[f.sha1.as_deref().unwrap_or(""), f.sha512.as_deref().unwrap_or("")].into_iter().filter(|h| !h.is_empty()).collect::<Vec<_>>())),
            };
            let Some(k) = k else { continue };
            // A pack can list the same project twice; keep one entry per project.
            if !seen.insert((src.clone(), k.project_id.clone())) { break; }
            let i = &mut f.item;
            (i.project_id, i.version_id, i.version_name, i.requires) = (k.project_id, k.version_id, k.version_name, k.requires);
            if !k.title.is_empty() { i.title = k.title; }
            i.source = src;
            break;
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfManifest { name: String, minecraft: CfMc, files: Vec<CfFile>, overrides: Option<String> }
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfMc { version: String, #[serde(default)] mod_loaders: Vec<CfLoader> }
#[derive(Deserialize)]
struct CfLoader { id: String, #[serde(default)] primary: bool }
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfFile { #[serde(rename = "fileID")] file_id: u64, #[serde(default = "yes")] required: bool }
fn yes() -> bool { true }

/// Which folder a CurseForge project's files go in, by its class.
fn cf_kind(class: Option<u32>) -> Kind {
    match class { Some(12) => Kind::ResourcePack, Some(6552) => Kind::Shader, Some(curseforge::DATA_PACKS) => Kind::DataPack, _ => Kind::Mod }
}

async fn parse_curseforge(c: &Content, z: &mut Zip, file: &Path) -> Result<Parsed> {
    let client = c.cf()?;
    let m: CfManifest = serde_json::from_slice(&read_entry(z, "manifest.json", file)?)
        .map_err(|e| Error::Json { what: "manifest.json".into(), source: e })?;
    let primary = m.minecraft.mod_loaders.iter().find(|l| l.primary).or(m.minecraft.mod_loaders.first());
    let loader = match primary.map(|l| l.id.as_str()) {
        Some(id) => {
            let (kind, ver) = id.split_once('-').unwrap_or((id, ""));
            let kind = match kind { "forge" => LoaderKind::Forge, "neoforge" => LoaderKind::NeoForge, "fabric" => LoaderKind::Fabric, "quilt" => LoaderKind::Quilt,
                other => return Err(Error::Other(format!("Unsupported mod loader in pack: {other}"))) };
            // Old NeoForge 1.20.1 packs use "neoforge-1.20.1-47.1.x" (a Forge fork); keep the full string.
            Loader { kind, version: Some(ver.to_string()) }
        }
        None => Loader { kind: LoaderKind::Vanilla, version: None },
    };
    let ids: Vec<u64> = m.files.iter().filter(|f| f.required).map(|f| f.file_id).collect();
    let found = client.files_by_id(&ids).await?;
    // Decide folders from each project's class (mod / resource pack / shader / data pack).
    let class_of = class_lookup(&client, &found.iter().filter_map(|f| f.project_id.parse().ok()).collect::<Vec<u64>>()).await.unwrap_or_default();
    let files = found.into_iter().map(|f| {
        let kind = cf_kind(class_of.get(&f.project_id).copied());
        let path = format!("{}/{}", kind.folder(), f.filename);
        PackFile {
            item: Installed { source: Source::CurseForge, project_id: f.project_id.clone(), version_id: f.version_id.clone(),
                version_name: f.version_name.clone(), title: f.version_name.clone(), kind, path: path.clone(), dependency: false,
                locked: false, icon: None, requires: f.required_deps.clone(), over_pack: false },
            urls: f.url.iter().cloned().collect(), path, url: f.url, sha1: f.sha1.map(|h| h.to_lowercase()), sha512: None, size: f.size, page: f.page, from: None, sha256: None,
        }
    }).collect();
    let overrides = list_overrides(z, &[m.overrides.as_deref().unwrap_or("overrides")], file)?;
    Ok(Parsed { name: m.name, minecraft: m.minecraft.version, loader, files_source: Source::CurseForge, files, overrides, sources: vec![], disabled: vec![] })
}

async fn class_lookup(client: &curseforge::Client<'_>, ids: &[u64]) -> Result<HashMap<String, u32>> {
    let url = "https://api.curseforge.com/v1/mods";
    let resp = client.http.client.post(url).header("x-api-key", client.key).json(&serde_json::json!({ "modIds": ids }))
        .send().await.map_err(|e| crate::http::net_err(url, e))?;
    let r: serde_json::Value = crate::http::Http::check(url, resp).await?.json().await.map_err(|e| crate::http::net_err(url, e))?;
    Ok(r["data"].as_array().map(|a| a.iter().filter_map(|m| Some((m["id"].as_u64()?.to_string(), m["classId"].as_u64()? as u32))).collect()).unwrap_or_default())
}

/// Read a pack file of either format.
async fn parse(c: &Content, file: &Path) -> Result<(Parsed, Zip)> {
    let mut z = open_zip(file)?;
    let mrpack = z.by_name("modrinth.index.json").is_ok();
    let cf = !mrpack && z.by_name("manifest.json").is_ok();
    let p = if mrpack { parse_mrpack(c, &mut z, file).await? }
        else if cf { parse_curseforge(c, &mut z, file).await? }
        else { return Err(Error::Other("That file isn't a Modrinth (.mrpack) or CurseForge modpack.".into())) };
    Ok((p, z))
}

/// A download of a pack file: a custom source's key goes to its own host
/// (the source the pack names first), and CurseForge's CDN wants its key too.
async fn pack_job(c: &Content, f: &PackFile, url: &str, dest: PathBuf) -> Result<Job> {
    // Horizon's registry files: the plain link, never anyone's key.
    if f.item.source == Source::Horizon {
        return Ok(Job::new(url, dest).sha1(f.sha1.clone()).sha256(f.sha256.clone()).size(f.size));
    }
    let hint = f.from.as_ref().and_then(|p| c.source_for(p)).unwrap_or_else(|| f.item.source.clone());
    let (url, headers) = c.authorize(url, Some(&hint)).await?;
    let mut j = Job::new(url.clone(), dest).sha1(f.sha1.clone()).sha512(f.sha512.clone()).size(f.size);
    j.headers = headers;
    if f.item.source == Source::CurseForge && url.contains("forgecdn.net")
        && let Some(k) = &c.curseforge_key { j.headers.push(("x-api-key".into(), k.clone())); }
    Ok(j)
}

fn file_name(path: &str) -> String { path.rsplit('/').next().unwrap_or(path).to_string() }

fn pending_of(f: &PackFile, e: &Error) -> Pending {
    Pending { path: f.path.clone(), urls: f.urls.clone(), sha1: f.sha1.clone(), sha512: f.sha512.clone(), size: f.size, source: f.from.clone(), error: download_problem(e, f.from.as_ref()),
        horizon: (f.item.source == Source::Horizon).then(|| (f.item.project_id.clone(), f.item.version_id.clone())), sha256: f.sha256.clone() }
}

/// Check downloaded Horizon registry files the way a registry install does (size, SHA-256,
/// author signature, not revoked, the file's own manifest): `(index, project, version, path)`.
/// Files that fail are removed; returns (index, why) for each.
async fn check_horizon(c: &Content, files: &[(usize, String, String, PathBuf)]) -> Vec<(usize, Error)> {
    if files.is_empty() { return vec![]; }
    let reg = match c.horizon_registry().await {
        Ok(r) => r,
        Err(e) => {
            for (_, _, _, p) in files { let _ = std::fs::remove_file(p); }
            return files.iter().map(|(n, ..)| (*n, Error::Other(format!("Horizon's registry couldn't be read to check this file ({e})")))).collect();
        }
    };
    let mut bad = vec![];
    for (n, project, version, path) in files {
        if let Err(e) = reg.index.check_file(project, version, path) { let _ = std::fs::remove_file(path); bad.push((*n, e)); }
    }
    bad
}

/// The Horizon build an imported or updated pack plays: the one it names when this computer
/// can have it (downloaded, or offered for it), else the newest one offered (with a note).
async fn horizon_build(c: &Content, paths: &Paths, wanted: &str, keep: Option<&str>) -> (String, Option<String>) {
    use crate::horizon::{build_label, builds};
    if builds::read_record(paths, wanted).is_some() { return (wanted.to_string(), None); }
    let list = builds::list(&c.http, paths).await;
    if list.builds.iter().any(|b| b.id == wanted) { return (wanted.to_string(), None); }
    if let Some(k) = keep { return (k.to_string(), Some(format!("{} isn't available for {}, so this instance stays on {}.", build_label(wanted), builds::platform_name(), build_label(k)))); }
    match builds::newest(&list) {
        Some(b) => (b.id.clone(), Some(format!("{} isn't available for {}, so this instance plays {} instead.", build_label(wanted), builds::platform_name(), build_label(&b.id)))),
        None => (wanted.to_string(), Some(format!("Horizon doesn't offer {} for {}: pick another build in the instance's settings.", build_label(wanted), builds::platform_name()))),
    }
}

// ---------- import ----------

/// Make an instance from a parsed pack. From a site (`origin`), any failed
/// download undoes the import. From a file (or P2P), the instance is made
/// anyway: files that didn't download wait in `pending.json`, so the person
/// can add the source or an API key and try again.
async fn import_parsed(c: &Content, paths: &Paths, mut p: Parsed, mut z: Zip, file: &Path, origin: Option<&Origin>) -> Result<Imported> {
    let mut notes = vec![];
    if p.loader.kind == LoaderKind::Horizon {
        let (build, note) = horizon_build(c, paths, p.loader.version.as_deref().unwrap_or_default(), None).await;
        p.loader.version = Some(build);
        notes.extend(note);
    }
    let mut inst = Instance::new(paths, &p.name, &p.minecraft, p.loader.clone());
    inst.source = origin.map(Origin::tag);
    // Saving first claims the id; a failure below removes the half-made instance again.
    inst.save(paths)?;
    // A pack exported by Perfect Launcher brings its icon (packs from the sites keep the loader badge).
    if origin.is_none() && restore_icon(&mut z, paths, &mut inst) { inst.save(paths)?; }
    let lenient = origin.is_none();
    let r = async {
        let game = inst.game_dir(paths);
        let mut jobs = vec![];
        let mut job_files = vec![];
        let mut manual = vec![];
        let mut pending = vec![];
        for f in &p.files {
            match &f.url {
                Some(url) => match pack_job(c, f, url, game.join(&f.path)).await {
                    Ok(j) => { jobs.push(j); job_files.push(f); }
                    Err(e) if lenient => pending.push(pending_of(f, &e)),
                    Err(e) => return Err(e),
                },
                None => manual.push((file_name(&f.path), f.page.clone())),
            }
        }
        let failed: HashSet<usize> = if lenient {
            let failed = download_each(&c.http, &jobs, 12).await;
            let n: HashSet<usize> = failed.iter().map(|(n, _)| *n).collect();
            for (n, e) in failed { pending.push(pending_of(job_files[n], &e)); }
            n
        } else {
            download_all(&c.http, jobs, 12, None).await?;
            HashSet::new()
        };
        let horizon: Vec<(usize, String, String, PathBuf)> = job_files.iter().enumerate()
            .filter(|(n, f)| f.item.source == Source::Horizon && !failed.contains(n))
            .map(|(n, f)| (n, f.item.project_id.clone(), f.item.version_id.clone(), game.join(&f.path))).collect();
        for (n, e) in check_horizon(c, &horizon).await {
            if !lenient { return Err(e); }
            pending.push(pending_of(job_files[n], &e));
        }
        let waiting: HashSet<&str> = pending.iter().map(|p: &Pending| p.path.as_str()).collect();
        let mut manifest = Manifest { items: p.files.iter().filter(|f| !waiting.contains(f.path.as_str())).map(|f| f.item.clone()).collect() };
        // Files the pack has turned off arrive turned off.
        for i in manifest.items.iter_mut().filter(|i| p.disabled.contains(&i.path)) {
            let off = format!("{}.disabled", i.path);
            if std::fs::rename(game.join(&i.path), game.join(&off)).is_ok() { i.path = off; }
        }
        for o in &p.overrides { write_override(&mut z, o, &game, file)?; }
        manifest.save(paths, &inst)?;
        p.record(origin).save(paths, &inst)?;
        PendingList { items: pending.clone() }.save(paths, &inst)?;
        Ok((manual, pending))
    }.await;
    match r {
        Ok((manual, pending)) => {
            // Files in overrides (a custom source's mods embedded in the pack) are recognised
            // by their hashes, like the person's own files. Best effort.
            if lenient { let _ = c.identify_local(paths, &inst, false).await; }
            super::sync_horizon(paths, &inst);
            let missing_sources = p.sources.iter().filter(|s| c.source_for(s).is_none()).cloned().collect();
            Ok(Imported { instance: inst, manual, pending, missing_sources, notes })
        }
        Err(err) => {
            let _ = std::fs::remove_dir_all(paths.instance_dir(&inst.id));
            Err(err)
        }
    }
}

/// Try the pending downloads of `inst` again (all, or the ones at `only`),
/// e.g. after adding their source or an API key. Downloaded files are
/// tracked (recognised by hash on the enabled sources) and leave the list;
/// returns what's still pending.
pub async fn retry_pending(c: &Content, paths: &Paths, inst: &Instance, only: Option<&[String]>) -> Result<Vec<Pending>> {
    let mut list = PendingList::load(paths, inst);
    let game = inst.game_dir(paths);
    let staging = paths.instance_dir(&inst.id).join(".perfectlauncher").join("staging").join(format!("retry-{}", chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()));
    let mut jobs = vec![];
    let mut tried = vec![];
    for (n, p) in list.items.iter_mut().enumerate() {
        if only.is_some_and(|o| !o.contains(&p.path)) || !safe_rel(&p.path) { continue; }
        let mut item = blank_item(if p.horizon.is_some() { Source::Horizon } else { Source::Modrinth }, &p.path);
        if let Some((project, version)) = &p.horizon { (item.project_id, item.version_id, item.version_name) = (project.clone(), version.clone(), version.clone()); }
        let f = PackFile { path: p.path.clone(), url: p.urls.first().cloned(), urls: p.urls.clone(), sha1: p.sha1.clone(), sha512: p.sha512.clone(),
            size: p.size, page: String::new(), item, from: p.source.clone(), sha256: p.sha256.clone() };
        let Some(url) = f.url.clone() else { continue };
        match pack_job(c, &f, &url, staging.join(format!("{n}-{}", file_name(&p.path)))).await {
            Ok(j) => { jobs.push(j); tried.push(n); }
            Err(e) => p.error = download_problem(&e, p.source.as_ref()),
        }
    }
    let mut failed: HashMap<usize, Error> = download_each(&c.http, &jobs, 8).await.into_iter().collect();
    let horizon: Vec<(usize, String, String, PathBuf)> = tried.iter().enumerate().filter(|(j, _)| !failed.contains_key(j))
        .filter_map(|(j, n)| list.items[*n].horizon.clone().map(|(p, v)| (j, p, v, jobs[j].dest.clone()))).collect();
    failed.extend(check_horizon(c, &horizon).await);
    let mut horizon_done = vec![];
    let mut done = HashSet::new();
    for (j, n) in tried.iter().enumerate() {
        let p = &mut list.items[*n];
        if let Some(e) = failed.get(&j) { p.error = download_problem(e, p.source.as_ref()); continue; }
        let dest = game.join(&p.path);
        if ensure_parent(&dest).is_err() { continue; }
        if dest.is_file() { let _ = std::fs::remove_file(&dest); }
        match std::fs::rename(&jobs[j].dest, &dest) {
            Ok(()) => {
                done.insert(p.path.clone());
                if let Some((project, version)) = &p.horizon {
                    let mut item = blank_item(Source::Horizon, &p.path);
                    (item.project_id, item.version_id, item.version_name, item.title) = (project.clone(), version.clone(), version.clone(), project.clone());
                    horizon_done.push(item);
                }
            }
            Err(e) => p.error = format!("Couldn't put the file in place: {e}"),
        }
    }
    let _ = std::fs::remove_dir_all(&staging);
    if let Some(parent) = staging.parent() { let _ = std::fs::remove_dir(parent); }
    list.items.retain(|p| !done.contains(&p.path));
    list.save(paths, inst)?;
    // Horizon registry files are tracked as such (identify can't tell them by hash).
    if !horizon_done.is_empty() {
        let mut m = Manifest::load(paths, inst);
        for item in horizon_done { m.items.retain(|i| i.path != item.path); m.items.push(item); }
        m.save(paths, inst)?;
        super::sync_horizon(paths, inst);
    }
    // What came in is tracked like any file the person added: identified by hash.
    if !done.is_empty() { let _ = c.identify_local(paths, inst, true).await; }
    Ok(list.items)
}

/// Set `inst`'s icons from a pack's root. Perfect Launcher's metadata
/// (`perfectlauncher.json`, with the picture beside it) is the only source
/// when it's there: the root `icon.png` may just be a rendered symbol for other
/// launchers. Without it, the first of `icon.png`, `overrides/icon.png`,
/// `client-overrides/icon.png` becomes a picture (what Modrinth App reads).
/// Returns whether anything changed.
fn restore_icon(z: &mut Zip, paths: &Paths, inst: &mut Instance) -> bool {
    use crate::instance::is_symbol_icon;
    let mut entry = |name: &str| -> Option<Vec<u8>> {
        let mut e = z.by_name(name).ok()?;
        if e.size() > 4 << 20 { return None; }
        let mut b = vec![];
        e.read_to_end(&mut b).ok()?;
        Some(b)
    };
    let meta: Option<PackMeta> = entry(META_FILE).and_then(|b| serde_json::from_slice(&b).ok());
    let picture_bytes = match &meta {
        Some(m) => m.picture.as_deref().filter(|p| !p.contains(['/', '\\']) && !p.contains("..")).and_then(&mut entry),
        // Like Modrinth App: the first of these is the pack's icon.
        None => ["icon.png", "overrides/icon.png", "client-overrides/icon.png"].into_iter().find_map(&mut entry),
    }.filter(|b| b.starts_with(b"\x89PNG\r\n\x1a\n"));
    let picture = picture_bytes.and_then(|b| {
        let name = format!("icon-{}.png", chrono::Utc::now().timestamp_millis());
        std::fs::write(paths.instance_dir(&inst.id).join(&name), b).ok()?;
        Some(format!("image:{name}"))
    });
    let symbol = meta.as_ref().and_then(|m| m.symbol.clone()).filter(|s| is_symbol_icon(s));
    let shown = match meta.as_ref().map(|m| m.icon.as_str()) {
        Some("symbol") => symbol.clone(),
        Some("picture") | None => picture.clone(),
        _ => None,
    };
    if shown.is_none() && symbol.is_none() && picture.is_none() { return false; }
    inst.icon = shown;
    inst.symbol_icon = symbol;
    inst.picture_icon = picture;
    true
}

/// Download a pack version into the cache; the caller removes it.
async fn download_pack(c: &Content, paths: &Paths, f: &FileRef) -> Result<PathBuf> {
    let url = f.url.clone().ok_or_else(|| Error::Other(format!("The author only allows downloading this pack from {}", f.page)))?;
    let dest = paths.cache().join("modpacks").join(&f.filename);
    download_all(&c.http, vec![c.job(&url, dest.clone(), f).await?], 1, None).await?;
    Ok(dest)
}

/// Install the newest version of a modpack from either site.
pub async fn install_from(c: &Content, paths: &Paths, source: &Source, project: &str) -> Result<Imported> {
    install_version_from(c, paths, source, project, None).await
}

/// Install a specific version of a modpack (the newest when None).
pub async fn install_version_from(c: &Content, paths: &Paths, source: &Source, project: &str, version: Option<&str>) -> Result<Imported> {
    let f = match version {
        Some(v) => c.version_file(source, project, v).await?,
        None => c.versions(source, project, None, Kind::Modpack).await?.into_iter().next()
            .ok_or_else(|| Error::Other("This modpack has no downloadable versions.".into()))?,
    };
    let dest = download_pack(c, paths, &f).await?;
    let origin = Origin { source: source.clone(), project: project.to_string(), version_id: f.version_id.clone(), version_name: f.version_name.clone() };
    let r = async {
        let (p, z) = parse(c, &dest).await?;
        import_parsed(c, paths, p, z, &dest, Some(&origin)).await
    }.await;
    let _ = std::fs::remove_file(&dest);
    r
}

/// Import a pack file the user picked, detecting the format.
pub async fn import_file(c: &Content, paths: &Paths, file: &Path) -> Result<Imported> {
    // Horizon's own modpacks (.hpack) list registry mods only.
    if super::hpack::is_hpack(file) { return super::hpack::import(c, paths, file).await; }
    let (p, z) = parse(c, file).await?;
    import_parsed(c, paths, p, z, file, None).await
}

// ---------- update ----------

/// A modpack instance's pack, and whether a newer version fits it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackStatus {
    pub source: Source,
    pub project: String,
    pub title: String,
    pub icon: Option<String>,
    pub url: String,
    /// The installed version's id, when the instance recorded it.
    pub current_id: Option<String>,
    /// The installed version's name ("" when unknown).
    pub current: String,
    /// The newest version for the instance's loader, when it's newer than the installed one.
    pub latest: Option<FileRef>,
    /// Whether the import kept a list of the pack's files (instances from before that are updated best effort).
    pub recorded: bool,
}

/// What an update did.
#[derive(Debug, Clone, Serialize)]
pub struct PackUpdated {
    pub instance: Instance,
    pub from: String,
    pub to: String,
    /// Pack files downloaded (new or changed).
    pub changed: usize,
    /// Pack files removed because the new version doesn't have them.
    pub removed: Vec<String>,
    /// Config and other override files the person changed, left as they were.
    pub kept_changes: Vec<String>,
    /// Locked items left at their version.
    pub locked: Vec<String>,
    /// Anything else worth saying, as sentences (Minecraft version change, best-effort update).
    pub notes: Vec<String>,
    /// Files the author only allows from their site: (name, page).
    pub manual: Vec<(String, String)>,
}

async fn project_meta(c: &Content, source: &Source, project: &str) -> Result<(String, Option<String>, String)> {
    match source {
        Source::Modrinth => {
            #[derive(Deserialize)] struct P { title: String, slug: String, icon_url: Option<String> }
            let id: String = url::form_urlencoded::byte_serialize(project.as_bytes()).collect();
            let p: P = c.http.get_json(&format!("https://api.modrinth.com/v2/project/{id}")).await?;
            Ok((p.title, p.icon_url.filter(|u| !u.is_empty()), format!("https://modrinth.com/modpack/{}", p.slug)))
        }
        Source::CurseForge => {
            let m = c.cf()?.get::<curseforge::Mod>(&format!("/mods/{project}")).await?.data;
            let url = m.links.and_then(|l| l.website_url).unwrap_or_else(|| format!("https://www.curseforge.com/projects/{project}"));
            Ok((m.name, m.logo.and_then(|l| l.thumbnail_url).filter(|u| !u.is_empty()), url))
        }
        Source::Custom(id) => {
            let snap = c.snapshot(id).await?;
            let hit = snap.project_hit(source, &c.custom_page(id), project)
                .ok_or_else(|| Error::Other(format!("{} doesn't have this modpack any more.", c.name_of(source))))?;
            Ok((hit.title, hit.icon, hit.url))
        }
        Source::Horizon => {
            let reg = c.horizon_registry().await?;
            let p = reg.index.project(project).ok_or_else(|| Error::Other("Horizon's registry doesn't have this modpack any more.".into()))?;
            let hit = reg.index.hit(p);
            Ok((hit.title, hit.icon, hit.url))
        }
    }
}

/// The newest version (list newest first) made for the instance's loader,
/// if it's newer than `current`.
fn newest_compatible<'a>(versions: &'a [FileRef], inst: &Instance, current: Option<&str>) -> Option<&'a FileRef> {
    let slug = super::loader_slug(inst.loader.kind);
    let fits = |f: &FileRef| f.loaders.is_empty() || slug.is_none_or(|l| f.loaders.iter().any(|x| x == l));
    for f in versions {
        if Some(f.version_id.as_str()) == current { return None; }
        if fits(f) { return Some(f); }
    }
    None
}

async fn pack_versions(c: &Content, source: &Source, project: &str) -> Result<Vec<FileRef>> {
    let mut v = c.versions(source, project, None, Kind::Modpack).await?;
    super::sort_newest_first(&mut v);
    Ok(v)
}

/// The pack of a modpack instance and its newest fitting version; None when
/// the instance isn't from a pack on Modrinth or CurseForge.
pub async fn pack_status(c: &Content, paths: &Paths, inst: &Instance) -> Result<Option<PackStatus>> {
    let Some((source, project, current_id)) = inst.source.as_deref().and_then(parse_source) else { return Ok(None) };
    let record = PackRecord::load(paths, inst);
    let (meta, versions) = futures::join!(project_meta(c, &source, &project), pack_versions(c, &source, &project));
    let versions = versions?;
    let (title, icon, url) = meta.unwrap_or_else(|_| (inst.name.clone(), None, String::new()));
    let current = record.as_ref().and_then(|r| r.version_name.clone())
        .or_else(|| current_id.as_ref().and_then(|id| versions.iter().find(|v| &v.version_id == id).map(|v| v.version_name.clone())))
        .unwrap_or_default();
    let latest = newest_compatible(&versions, inst, current_id.as_deref()).cloned();
    Ok(Some(PackStatus { source, project, title, icon, url, current_id, current, latest, recorded: record.is_some() }))
}

/// A content file in the new pack version.
#[derive(Debug, Clone)]
pub(crate) struct NewFile { pub path: String, pub sha1: Option<String>, pub project: Option<String>, pub source: Option<Source> }

#[derive(Debug, Default, PartialEq)]
pub(crate) struct FilePlan {
    /// (new file index, game-dir path): download it there.
    pub download: Vec<(usize, String)>,
    /// (new file index, game-dir path): already there with the right contents.
    pub unchanged: Vec<(usize, String)>,
    /// Current paths of old pack files to delete.
    pub delete: Vec<String>,
    /// Titles of locked items left at their version.
    pub locked: Vec<String>,
}

/// Decide what happens to content files when going from the `old` pack
/// files to the `new` ones. `disk` gives a game-dir file's SHA-1, or None if
/// it isn't there. Files the person added (not in `old`) are left alone;
/// locked items keep their version; disabled pack items stay disabled.
pub(crate) fn plan_files(old: &[PackEntry], new: &[NewFile], manifest: &Manifest, source: &Source, disk: &dyn Fn(&str) -> Option<String>) -> FilePlan {
    // The installed item for a pack path: at that path (maybe disabled), else the same project.
    let find = |path: &str, project: Option<&str>, src: Option<&Source>| -> Option<&Installed> {
        let source = src.unwrap_or(source);
        let off = format!("{path}.disabled");
        // Never the person's own copy of a pack file's project.
        manifest.items.iter().find(|i| (i.path == path || i.path == off) && !i.over_pack).or_else(|| {
            let p = project.filter(|p| !p.is_empty())?;
            manifest.items.iter().find(|i| &i.source == source && i.project_id == p && i.kind == Kind::of_path(path) && !i.over_pack)
        })
    };
    // The person's own copy of a pack file's project (see `Installed::over_pack`).
    let own = |path: &str, project: Option<&str>, src: Option<&Source>| -> Option<&Installed> {
        let source = src.unwrap_or(source);
        let p = project.filter(|p| !p.is_empty())?;
        manifest.items.iter().find(|i| i.over_pack && &i.source == source && i.project_id == p && i.kind == Kind::of_path(path))
    };
    let mut plan = FilePlan::default();
    let mut keep: HashSet<String> = HashSet::new();
    let lock = |plan: &mut FilePlan, keep: &mut HashSet<String>, i: &Installed| {
        if !plan.locked.contains(&i.title) { plan.locked.push(i.title.clone()); }
        keep.insert(i.path.clone());
    };
    for (n, f) in new.iter().enumerate() {
        let item = find(&f.path, f.project.as_deref(), f.source.as_ref());
        if let Some(i) = item.filter(|i| i.locked) { lock(&mut plan, &mut keep, i); continue; }
        let off = format!("{}.disabled", f.path);
        let mine = own(&f.path, f.project.as_deref(), f.source.as_ref());
        let disabled = match (item, mine) {
            // The pack now has the very file the person installed: theirs becomes the pack's (on if either was).
            (i, Some(m)) if m.path.trim_end_matches(".disabled") == f.path => is_disabled(&m.path) && i.is_none_or(|i| is_disabled(&i.path)),
            // While the person's own copy is on, the pack's stays off.
            (_, Some(m)) if !is_disabled(&m.path) => true,
            (Some(i), _) => is_disabled(&i.path),
            (None, _) => disk(&f.path).is_none() && disk(&off).is_some(),
        };
        let dest = if disabled { off } else { f.path.clone() };
        let same = matches!((disk(&dest), &f.sha1), (Some(a), Some(b)) if a.eq_ignore_ascii_case(b));
        if same { plan.unchanged.push((n, dest.clone())); } else { plan.download.push((n, dest.clone())); }
        if let Some(i) = item && i.path != dest { plan.delete.push(i.path.clone()); }
        keep.insert(dest);
    }
    let new_paths: HashSet<&str> = new.iter().map(|f| f.path.as_str()).collect();
    let new_projects: HashSet<&str> = new.iter().filter_map(|f| f.project.as_deref()).filter(|p| !p.is_empty()).collect();
    for o in old {
        if new_paths.contains(o.path.as_str()) || o.project.as_deref().is_some_and(|p| new_projects.contains(p)) { continue; }
        let item = find(&o.path, o.project.as_deref(), o.source.as_ref());
        if let Some(i) = item.filter(|i| i.locked) { lock(&mut plan, &mut keep, i); continue; }
        let off = format!("{}.disabled", o.path);
        let cur = item.map(|i| i.path.clone()).or_else(|| [o.path.clone(), off].into_iter().find(|p| disk(p).is_some()));
        if let Some(p) = cur { plan.delete.push(p); }
    }
    plan.delete.retain(|p| !keep.contains(p));
    plan.delete.sort();
    plan.delete.dedup();
    plan
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct OverridePlan {
    /// Indexes into the new overrides to write.
    pub write: Vec<usize>,
    /// Files the person changed since the pack wrote them: left as they are.
    pub kept: Vec<String>,
    /// Old override files the new version doesn't have, unchanged since written.
    pub delete: Vec<String>,
}

/// Decide what happens to override (config) files. `old` is what the last
/// install wrote, or None when unknown: then every existing file counts as
/// the person's and only missing ones are written.
pub(crate) fn plan_overrides(old: Option<&[PackEntry]>, new: &[PackEntry], disk: &dyn Fn(&str) -> Option<String>) -> OverridePlan {
    let recorded: HashMap<&str, Option<&str>> = old.unwrap_or(&[]).iter().map(|o| (o.path.as_str(), o.sha1.as_deref())).collect();
    let eq = |a: &str, b: Option<&str>| b.is_some_and(|b| a.eq_ignore_ascii_case(b));
    let mut plan = OverridePlan::default();
    for (n, f) in new.iter().enumerate() {
        match disk(&f.path) {
            None => plan.write.push(n),
            Some(cur) if eq(&cur, f.sha1.as_deref()) => {}
            Some(cur) if recorded.get(f.path.as_str()).is_some_and(|h| eq(&cur, *h)) => plan.write.push(n),
            Some(_) => plan.kept.push(f.path.clone()),
        }
    }
    if let Some(old) = old {
        let new_paths: HashSet<&str> = new.iter().map(|f| f.path.as_str()).collect();
        for o in old.iter().filter(|o| !new_paths.contains(o.path.as_str())) {
            if disk(&o.path).is_some_and(|cur| eq(&cur, o.sha1.as_deref())) { plan.delete.push(o.path.clone()); }
        }
    }
    plan
}

/// Pack files of an instance imported before pack.json existed, rebuilt from
/// the version it was installed from.
async fn rebuild_record(c: &Content, paths: &Paths, source: &Source, project: &str, version: &str) -> Result<(Vec<PackEntry>, Vec<PackEntry>)> {
    let f = c.version_file(source, project, version).await?;
    let file = download_pack(c, paths, &f).await?;
    let r = parse(c, &file).await.map(|(p, _)| (p.entries(), p.override_entries()));
    let _ = std::fs::remove_file(&file);
    r
}

fn remove_any(game: &Path, rel: &str) {
    if !safe_rel(rel) { return; }
    let p = game.join(rel);
    match std::fs::symlink_metadata(&p) {
        Ok(m) if m.is_dir() => { let _ = std::fs::remove_dir_all(&p); }
        Ok(_) => { let _ = std::fs::remove_file(&p); }
        Err(_) => {}
    }
}

/// Update a modpack instance to `version` of its pack (the newest fitting
/// one when None). Older versions work too (a downgrade).
pub async fn update_pack(c: &Content, paths: &Paths, inst: &Instance, version: Option<&str>) -> Result<PackUpdated> {
    let (source, project, current_id) = inst.source.as_deref().and_then(parse_source)
        .ok_or_else(|| Error::Other("This instance wasn't installed from a modpack on Modrinth or CurseForge, so it can't be updated.".into()))?;
    let versions = pack_versions(c, &source, &project).await?;
    let target = match version {
        Some(v) => match versions.iter().find(|f| f.version_id == v) { Some(f) => f.clone(), None => c.version_file(&source, &project, v).await? },
        None => newest_compatible(&versions, inst, current_id.as_deref()).cloned()
            .ok_or_else(|| Error::Other("This pack is already up to date.".into()))?,
    };
    let record = PackRecord::load(paths, inst);
    let from = record.as_ref().and_then(|r| r.version_name.clone())
        .or_else(|| current_id.as_ref().and_then(|id| versions.iter().find(|v| &v.version_id == id).map(|v| v.version_name.clone())))
        .unwrap_or_else(|| "an unknown version".into());

    let zip = download_pack(c, paths, &target).await?;
    let site = Site { source: &source, project: &project, current_id: current_id.as_deref(), target: &target };
    let r = apply_update(c, paths, inst, &zip, record, Some(site), from).await;
    let _ = std::fs::remove_file(&zip);
    r
}

/// Update an instance made from a pack file (a pack a friend shared) to the
/// pack in `zip`, the same way as a site update: the person's own content,
/// worlds and edited configs stay. `from` and `to` name the versions.
pub async fn update_from_file(c: &Content, paths: &Paths, inst: &Instance, zip: &Path, from: &str, to: &str) -> Result<PackUpdated> {
    let record = PackRecord::load(paths, inst);
    let mut r = apply_update(c, paths, inst, zip, record, None, from.to_string()).await?;
    r.to = to.to_string();
    Ok(r)
}

/// The site version an update goes to.
struct Site<'a> { source: &'a Source, project: &'a str, current_id: Option<&'a str>, target: &'a FileRef }

async fn apply_update(c: &Content, paths: &Paths, inst: &Instance, zip: &Path, record: Option<PackRecord>, site: Option<Site<'_>>, from: String) -> Result<PackUpdated> {
    let (p, mut z) = parse(c, zip).await?;
    let mut notes = vec![];
    let manifest = Manifest::load(paths, inst);
    let new: Vec<NewFile> = p.files.iter().map(|f| NewFile {
        path: f.path.clone(), sha1: f.sha1.clone(), project: Some(f.item.project_id.clone()).filter(|p| !p.is_empty()), source: Some(f.item.source.clone()),
    }).collect();

    let (old_files, old_overrides) = match record {
        Some(r) => (r.files, Some(r.overrides)),
        None => {
            let rebuilt = match &site {
                Some(Site { source, project, current_id: Some(v), .. }) => rebuild_record(c, paths, source, project, v).await.ok(),
                _ => None,
            };
            match rebuilt {
                Some((files, overrides)) => {
                    notes.push("This instance was installed before Perfect Launcher kept a list of pack files, so the list was rebuilt from the version it was installed from.".into());
                    (files, Some(overrides))
                }
                None => {
                    notes.push("This instance was installed before Perfect Launcher kept a list of pack files, so pack files were matched by name and project, and all your existing config files were kept (only new ones were added).".into());
                    // Unidentified pack files (no project) can only have come from the pack.
                    let paths_new: HashSet<&str> = new.iter().map(|f| f.path.as_str()).collect();
                    let projects_new: HashSet<&str> = new.iter().filter_map(|f| f.project.as_deref()).collect();
                    let files = manifest.items.iter()
                        .filter(|i| i.project_id.is_empty() || projects_new.contains(i.project_id.as_str()) || paths_new.contains(i.path.trim_end_matches(".disabled")))
                        .map(|i| PackEntry { path: i.path.trim_end_matches(".disabled").to_string(), sha1: None, project: Some(i.project_id.clone()).filter(|p| !p.is_empty()), source: Some(i.source.clone()) })
                        .collect();
                    (files, None)
                }
            }
        }
    };

    let game = inst.game_dir(paths);
    let disk = |rel: &str| disk_sha1(&game, rel);
    let plan = plan_files(&old_files, &new, &manifest, &p.files_source, &disk);
    let new_overrides = p.override_entries();
    let oplan = plan_overrides(old_overrides.as_deref(), &new_overrides, &disk);

    // New files first: if a download fails, nothing has been removed yet. A
    // changed file at the same path downloads beside it and replaces it after.
    let staging = paths.instance_dir(&inst.id).join(".perfectlauncher").join("staging")
        .join(format!("pack-{}", chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()));
    let mut jobs = vec![];
    let mut swaps = vec![];
    let mut manual = vec![];
    let mut horizon = vec![];
    for (n, dest) in &plan.download {
        let f = &p.files[*n];
        match &f.url {
            Some(url) => {
                let to = if std::fs::symlink_metadata(game.join(dest)).is_ok() {
                    let tmp = staging.join(format!("{}-{}", swaps.len(), file_name(dest)));
                    swaps.push((tmp.clone(), dest.clone()));
                    tmp
                } else {
                    game.join(dest)
                };
                if f.item.source == Source::Horizon { horizon.push((*n, f.item.project_id.clone(), f.item.version_id.clone(), to.clone())); }
                jobs.push(pack_job(c, f, url, to).await?);
            }
            None => manual.push((file_name(&f.path), f.page.clone())),
        }
    }
    let fresh: Vec<PathBuf> = jobs.iter().map(|j| j.dest.clone()).collect();
    let checked = match download_all(&c.http, jobs, 12, None).await {
        // Horizon's registry files are checked like registry installs before anything is replaced.
        Ok(()) => match check_horizon(c, &horizon).await.into_iter().next() { Some((_, e)) => Err(e), None => Ok(()) },
        Err(e) => Err(e),
    };
    if let Err(err) = checked {
        for f in &fresh { if !f.starts_with(&staging) { let _ = std::fs::remove_file(f); } }
        let _ = std::fs::remove_dir_all(&staging);
        return Err(err);
    }
    let swapped = swaps.iter().try_for_each(|(tmp, dest)| {
        remove_any(&game, dest);
        std::fs::rename(tmp, game.join(dest)).at(game.join(dest))
    });
    let _ = std::fs::remove_dir_all(&staging);
    if let Some(parent) = staging.parent() { let _ = std::fs::remove_dir(parent); }
    swapped?;
    for rel in &plan.delete { remove_any(&game, rel); }
    for &n in &oplan.write { write_override(&mut z, &p.overrides[n], &game, zip)?; }
    for rel in &oplan.delete { remove_any(&game, rel); }

    // The manifest: forget removed files, track the new ones (keeping icons).
    let mut m = manifest;
    let icons: HashMap<(Source, String), Option<String>> = m.items.iter().filter(|i| !i.project_id.is_empty())
        .map(|i| ((i.source.clone(), i.project_id.clone()), i.icon.clone())).collect();
    let gone: HashSet<&str> = plan.delete.iter().map(String::as_str).collect();
    m.items.retain(|i| !gone.contains(i.path.as_str()));
    for (n, dest) in &plan.download {
        let mut item = p.files[*n].item.clone();
        item.path = dest.clone();
        item.icon = icons.get(&(item.source.clone(), item.project_id.clone())).cloned().flatten();
        m.items.retain(|i| i.path != *dest);
        m.items.push(item);
    }
    for (n, dest) in &plan.unchanged {
        // Same file: keep what we know about it, or start tracking it.
        if !m.items.iter().any(|i| i.path == *dest) {
            let mut item = p.files[*n].item.clone();
            item.path = dest.clone();
            m.items.push(item);
        }
    }
    // The person's copies the pack no longer has a file beside are just theirs now.
    let lone: Vec<usize> = (0..m.items.len()).filter(|&n| m.items[n].over_pack && m.partner(&m.items[n].path).is_none()).collect();
    for n in lone { m.items[n].over_pack = false; }
    m.save(paths, inst)?;

    let mut updated = inst.clone();
    if updated.minecraft != p.minecraft {
        notes.push(format!("Minecraft changes from {} to {}. Worlds opened in a newer version can't go back, so back them up before playing.", updated.minecraft, p.minecraft));
    }
    let origin = site.as_ref().map(|s| Origin { source: s.source.clone(), project: s.project.to_string(), version_id: s.target.version_id.clone(), version_name: s.target.version_name.clone() });
    if let Some(o) = &origin { updated.source = Some(o.tag()); }
    updated.minecraft = p.minecraft.clone();
    // A Horizon pack moves the instance to the pack's build when this computer can have it.
    let mut loader = p.loader.clone();
    if loader.kind == LoaderKind::Horizon {
        let keep = inst.loader.version.clone().filter(|_| inst.loader.kind == LoaderKind::Horizon);
        let (build, note) = horizon_build(c, paths, loader.version.as_deref().unwrap_or_default(), keep.as_deref()).await;
        loader.version = Some(build);
        notes.extend(note);
    }
    updated.loader = loader;
    updated.save(paths)?;
    super::sync_horizon(paths, &updated);
    p.record(origin.as_ref()).save(paths, &updated)?;

    Ok(PackUpdated {
        instance: updated, from, to: origin.map(|o| o.version_name).unwrap_or_default(), changed: plan.download.len(),
        removed: plan.delete.iter().map(|r| file_name(r)).collect(), kept_changes: oplan.kept, locked: plan.locked, notes, manual,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_escaping_paths() {
        assert!(safe_rel("mods/a.jar"));
        assert!(!safe_rel("../evil.jar"));
        assert!(!safe_rel("/etc/passwd"));
        assert!(!safe_rel("mods//a.jar"));
        assert!(!safe_rel("C:/x"));
    }

    #[test]
    fn reads_instance_sources() {
        assert_eq!(parse_source("modrinth:1KVo5zza:abc"), Some((Source::Modrinth, "1KVo5zza".into(), Some("abc".into()))));
        assert_eq!(parse_source("curseforge:542763"), Some((Source::CurseForge, "542763".into(), None)));
        assert_eq!(parse_source("file:x"), None);
        assert_eq!(parse_source("modrinth:"), None);
        let o = Origin { source: Source::CurseForge, project: "1".into(), version_id: "2".into(), version_name: "v".into() };
        assert_eq!(parse_source(&o.tag()), Some((Source::CurseForge, "1".into(), Some("2".into()))));
    }

    fn item(path: &str, project: &str, locked: bool) -> Installed {
        Installed { project_id: project.into(), version_id: "v".into(), title: project.to_uppercase(), locked, ..blank_item(Source::Modrinth, path) }
    }
    fn entry(path: &str, sha1: &str, project: &str) -> PackEntry {
        PackEntry { path: path.into(), sha1: Some(sha1.into()), project: Some(project.into()).filter(|p: &String| !p.is_empty()), source: None }
    }
    fn nf(path: &str, sha1: &str, project: &str) -> NewFile {
        NewFile { path: path.into(), sha1: Some(sha1.into()), project: Some(project.into()).filter(|p: &String| !p.is_empty()), source: None }
    }
    fn disk_of(files: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let m: HashMap<String, String> = files.iter().map(|(p, h)| (p.to_string(), h.to_string())).collect();
        move |p: &str| m.get(p).cloned()
    }

    #[test]
    fn pack_files_diff() {
        let old = [
            entry("mods/sodium-1.jar", "s1", "sodium"),
            entry("mods/jei-1.jar", "j1", "jei"),
            entry("mods/dropped.jar", "d1", "dropped"),
            entry("mods/off-1.jar", "o1", "off"),
            entry("mods/locked-1.jar", "l1", "locked"),
            entry("mods/same.jar", "same", "same"),
            entry("resourcepacks/gone.zip", "g1", ""),
        ];
        let manifest = Manifest { items: vec![
            item("mods/sodium-1.jar", "sodium", false),
            item("mods/jei-1.jar", "jei", false),
            item("mods/dropped.jar", "dropped", false),
            item("mods/off-1.jar.disabled", "off", false),
            item("mods/locked-1.jar", "locked", true),
            item("mods/same.jar", "same", false),
            item("mods/mine.jar", "mine", false), // the person's own install
        ] };
        let disk = disk_of(&[
            ("mods/sodium-1.jar", "s1"), ("mods/jei-1.jar", "j1"), ("mods/dropped.jar", "d1"), ("mods/off-1.jar.disabled", "o1"),
            ("mods/locked-1.jar", "l1"), ("mods/same.jar", "same"), ("mods/mine.jar", "m"), ("resourcepacks/gone.zip", "g1"),
        ]);
        let new = [
            nf("mods/sodium-2.jar", "s2", "sodium"),  // updated, new file name
            nf("mods/jei-1.jar", "j2", "jei"),        // same name, new contents
            nf("mods/off-2.jar", "o2", "off"),        // updated while disabled
            nf("mods/locked-2.jar", "l2", "locked"),  // locked: stays at 1
            nf("mods/same.jar", "same", "same"),      // untouched
            nf("mods/new.jar", "n1", "new"),          // added
        ];
        let plan = plan_files(&old, &new, &manifest, &Source::Modrinth, &disk);
        assert_eq!(plan.download, [
            (0, "mods/sodium-2.jar".to_string()), (1, "mods/jei-1.jar".into()), (2, "mods/off-2.jar.disabled".into()), (5, "mods/new.jar".into()),
        ]);
        assert_eq!(plan.unchanged, [(4, "mods/same.jar".to_string())]);
        assert_eq!(plan.delete, ["mods/dropped.jar", "mods/off-1.jar.disabled", "mods/sodium-1.jar", "resourcepacks/gone.zip"]);
        assert_eq!(plan.locked, ["LOCKED"]);
    }

    #[test]
    fn pack_files_locked_item_dropped_from_pack_stays() {
        let old = [entry("mods/a.jar", "a", "a")];
        let manifest = Manifest { items: vec![item("mods/a.jar", "a", true)] };
        let plan = plan_files(&old, &[], &manifest, &Source::Modrinth, &disk_of(&[("mods/a.jar", "a")]));
        assert!(plan.delete.is_empty());
        assert_eq!(plan.locked, ["A"]);
    }

    #[test]
    fn pack_files_user_updated_mod_is_replaced_by_pack_version() {
        // The person updated a pack mod in the launcher (new path, not in the record).
        let old = [entry("mods/x-1.jar", "x1", "x")];
        let manifest = Manifest { items: vec![item("mods/x-3.jar", "x", false)] };
        let disk = disk_of(&[("mods/x-3.jar", "x3")]);
        let plan = plan_files(&old, &[nf("mods/x-2.jar", "x2", "x")], &manifest, &Source::Modrinth, &disk);
        assert_eq!(plan.download, [(0, "mods/x-2.jar".to_string())]);
        assert_eq!(plan.delete, ["mods/x-3.jar"]);
    }

    /// The person's own version of a pack project (`over_pack`).
    fn own(path: &str, project: &str) -> Installed { Installed { over_pack: true, ..item(path, project, false) } }

    #[test]
    fn pack_files_beside_the_persons_own_version() {
        // The pack's x-1 is off because the person installed x-3 themselves.
        let old = [entry("mods/x-1.jar", "x1", "x")];
        let manifest = Manifest { items: vec![item("mods/x-1.jar.disabled", "x", false), own("mods/x-3.jar", "x")] };
        assert_eq!(manifest.shadowed(), HashSet::from(["mods/x-1.jar.disabled".to_string()]));
        let disk = disk_of(&[("mods/x-1.jar.disabled", "x1"), ("mods/x-3.jar", "x3")]);
        // The pack moves to x-2: its file updates but stays off; the person's x-3 is left alone.
        let plan = plan_files(&old, &[nf("mods/x-2.jar", "x2", "x")], &manifest, &Source::Modrinth, &disk);
        assert_eq!(plan.download, [(0, "mods/x-2.jar.disabled".to_string())]);
        assert_eq!(plan.delete, ["mods/x-1.jar.disabled"]);
        // The pack drops x: only its file goes.
        let plan = plan_files(&old, &[], &manifest, &Source::Modrinth, &disk);
        assert_eq!(plan.delete, ["mods/x-1.jar.disabled"]);
        // The pack catches up to the person's very file: theirs becomes the pack's, the old one goes.
        let plan = plan_files(&old, &[nf("mods/x-3.jar", "x3", "x")], &manifest, &Source::Modrinth, &disk);
        assert_eq!(plan.unchanged, [(0, "mods/x-3.jar".to_string())]);
        assert_eq!(plan.delete, ["mods/x-1.jar.disabled"]);
        // With their own copy off (and the pack's back on), the pack's stays on.
        let manifest = Manifest { items: vec![item("mods/x-1.jar", "x", false), own("mods/x-3.jar.disabled", "x")] };
        let disk = disk_of(&[("mods/x-1.jar", "x1"), ("mods/x-3.jar.disabled", "x3")]);
        let plan = plan_files(&old, &[nf("mods/x-2.jar", "x2", "x")], &manifest, &Source::Modrinth, &disk);
        assert_eq!(plan.download, [(0, "mods/x-2.jar".to_string())]);
        assert_eq!(plan.delete, ["mods/x-1.jar"]);
    }

    #[test]
    fn overrides_keep_the_persons_changes() {
        let old = [entry("config/a.toml", "a1", ""), entry("config/b.toml", "b1", ""), entry("config/old.toml", "o1", ""), entry("config/edited-old.toml", "e1", "")];
        let new = [entry("config/a.toml", "a2", ""), entry("config/b.toml", "b2", ""), entry("config/c.toml", "c1", ""), entry("config/same.toml", "s", "")];
        let disk = disk_of(&[
            ("config/a.toml", "a1"),          // untouched: gets the new version
            ("config/b.toml", "mine"),        // edited: kept
            ("config/old.toml", "o1"),        // gone from the pack, untouched: removed
            ("config/edited-old.toml", "e2"), // gone from the pack, edited: kept
            ("config/same.toml", "s"),        // already right
        ]);
        let plan = plan_overrides(Some(&old), &new, &disk);
        assert_eq!(plan, OverridePlan { write: vec![0, 2], kept: vec!["config/b.toml".into()], delete: vec!["config/old.toml".into()] });
        // Without a record every existing file counts as the person's.
        let plan = plan_overrides(None, &new, &disk);
        assert_eq!(plan, OverridePlan { write: vec![2], kept: vec!["config/a.toml".into(), "config/b.toml".into()], delete: vec![] });
    }

    /// Serve files by URL path on localhost.
    use super::super::tests::serve;

    fn sha1_hex(b: &[u8]) -> String { sha1_of(&mut &b[..]).unwrap() }

    /// A .mrpack with `files` (path, url name, body) and `overrides` (path, body).
    fn make_pack(dir: &Path, name: &str, mc: &str, base: &str, files: &[(&str, &str, &[u8])], overrides: &[(&str, &[u8])]) -> PathBuf {
        use crate::content::export::{write_mrpack, PackFile, PackIndex};
        let game = dir.join(format!("{name}-src"));
        for (p, b) in overrides {
            std::fs::create_dir_all(game.join(p).parent().unwrap()).unwrap();
            std::fs::write(game.join(p), b).unwrap();
        }
        let index = PackIndex {
            format_version: 1, game: "minecraft".into(), version_id: name.into(), name: "Pack".into(),
            files: files.iter().map(|(p, u, b)| PackFile {
                path: p.to_string(), hashes: HashMap::from([("sha1".into(), sha1_hex(b))]),
                env: HashMap::new(), downloads: vec![format!("{base}/{u}")], file_size: b.len() as u64,
            }).collect(),
            dependencies: HashMap::from([("minecraft".into(), mc.into()), ("fabric-loader".into(), "0.16.14".into())]),
        };
        let out = dir.join(format!("{name}.mrpack"));
        let ov: Vec<String> = overrides.iter().map(|(p, _)| p.to_string()).collect();
        write_mrpack(&out, &index, &game, &ov, &[]).unwrap();
        out
    }

    #[tokio::test]
    async fn update_replaces_pack_files_and_keeps_the_persons() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path().join("data"));
        let base = serve(HashMap::from([
            ("a1".to_string(), b"a one".to_vec()), ("a2".into(), b"a two".to_vec()),
            ("b1".into(), b"b one".to_vec()), ("b2".into(), b"b two".to_vec()), ("c".into(), b"c".to_vec()),
        ]));
        let v1 = make_pack(dir.path(), "v1", "1.21.1", &base,
            &[("mods/a-1.jar", "a1", b"a one"), ("mods/b.jar", "b1", b"b one"), ("mods/gone.jar", "c", b"c")],
            &[("config/x.toml", b"x1"), ("config/y.toml", b"y1"), ("config/old.toml", b"o")]);
        let v2 = make_pack(dir.path(), "v2", "1.21.4", &base,
            &[("mods/a-2.jar", "a2", b"a two"), ("mods/b.jar", "b2", b"b two")],
            &[("config/x.toml", b"x2"), ("config/y.toml", b"y2"), ("config/z.toml", b"z")]);

        let c = Content::new(crate::http::Http::new(), None);
        let mut inst = import_file(&c, &paths, &v1).await.unwrap().instance;
        inst.source = Some("modrinth:proj:v1".into());
        inst.save(&paths).unwrap();
        let game = inst.game_dir(&paths);
        // The person edits a config, disables a pack mod and adds their own.
        std::fs::write(game.join("config/y.toml"), b"mine").unwrap();
        Manifest::set_enabled(&paths, &inst, "mods/b.jar", false).unwrap();
        std::fs::write(game.join("mods/own.jar"), b"own").unwrap();
        // The pack's content (not the person's own file): it can't be removed, theirs can.
        assert_eq!(pack_content_paths(&paths, &inst), ["mods/a-1.jar", "mods/b.jar.disabled", "mods/gone.jar"]);
        assert!(check_removable(&paths, &inst, &["mods/own.jar".into(), "mods/b.jar.disabled".into()]).is_err());
        assert!(check_removable(&paths, &inst, &["mods/own.jar".into()]).is_ok());
        // Only an instance from a pack on a source has pack content.
        assert!(pack_content_paths(&paths, &Instance { source: None, ..inst.clone() }).is_empty());

        let target = FileRef { source: Source::Modrinth, project_id: "proj".into(), version_id: "v2".into(), version_name: "2.0".into(),
            filename: "v2.mrpack".into(), url: None, sha1: None, size: None, required_deps: vec![], page: String::new(),
            published: String::new(), game_versions: vec![], loaders: vec![], sha512: None, external_deps: vec![], sha256: None, native: false };
        let r = apply_update(&c, &paths, &inst, &v2, PackRecord::load(&paths, &inst), Some(Site { source: &Source::Modrinth, project: "proj", current_id: Some("v1"), target: &target }), "1.0".into())
            .await.unwrap();

        let read = |p: &str| std::fs::read(game.join(p)).ok();
        assert_eq!(read("mods/a-1.jar"), None);
        assert_eq!(read("mods/gone.jar"), None);
        assert_eq!(read("mods/a-2.jar").as_deref(), Some(&b"a two"[..]));
        assert_eq!(read("mods/b.jar"), None, "stays disabled");
        assert_eq!(read("mods/b.jar.disabled").as_deref(), Some(&b"b two"[..]));
        assert_eq!(read("mods/own.jar").as_deref(), Some(&b"own"[..]));
        assert_eq!(read("config/x.toml").as_deref(), Some(&b"x2"[..]));
        assert_eq!(read("config/y.toml").as_deref(), Some(&b"mine"[..]));
        assert_eq!(read("config/z.toml").as_deref(), Some(&b"z"[..]));
        assert_eq!(read("config/old.toml"), None);
        assert_eq!(r.kept_changes, ["config/y.toml"]);
        assert_eq!(r.removed, ["a-1.jar", "gone.jar"]);
        assert_eq!((r.from.as_str(), r.to.as_str(), r.changed), ("1.0", "2.0", 2));
        assert!(r.notes.iter().any(|n| n.contains("1.21.1 to 1.21.4")));
        assert_eq!(r.instance.source.as_deref(), Some("modrinth:proj:v2"));
        assert_eq!(Instance::load(&paths, &inst.id).unwrap().minecraft, "1.21.4");
        let mut tracked: Vec<String> = Manifest::load(&paths, &inst).items.into_iter().map(|i| i.path).collect();
        tracked.sort();
        assert_eq!(tracked, ["mods/a-2.jar", "mods/b.jar.disabled"]);
        let rec = PackRecord::load(&paths, &inst).unwrap();
        assert_eq!(rec.version_name.as_deref(), Some("2.0"));
        assert_eq!(rec.overrides.len(), 3);
        // The new version's files are the pack's content now.
        assert_eq!(pack_content_paths(&paths, &r.instance), ["mods/a-2.jar", "mods/b.jar.disabled"]);
    }

    #[tokio::test]
    async fn failed_downloads_leave_things_as_they_were() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path().join("data"));
        let base = serve(HashMap::from([("a1".to_string(), b"a one".to_vec()), ("b1".into(), b"b one".to_vec())]));
        // "missing" isn't served, so its checksum fails.
        let broken = make_pack(dir.path(), "broken", "1.21.1", &base, &[("mods/a.jar", "a1", b"a one"), ("mods/m.jar", "missing", b"m")], &[]);
        let c = Content::new(crate::http::Http::new(), None);
        // From a file, the instance is made anyway: the broken download waits to be tried again.
        let imp = import_file(&c, &paths, &broken).await.unwrap();
        assert_eq!(imp.pending.iter().map(|p| p.path.as_str()).collect::<Vec<_>>(), ["mods/m.jar"]);
        assert!(imp.pending[0].error.contains("checksum"), "{}", imp.pending[0].error);
        assert!(imp.instance.game_dir(&paths).join("mods/a.jar").exists() && !imp.instance.game_dir(&paths).join("mods/m.jar").exists());
        let m = Manifest::load(&paths, &imp.instance);
        assert_eq!(m.items.iter().map(|i| i.path.as_str()).collect::<Vec<_>>(), ["mods/a.jar"]);
        // Removing it forgets it.
        PendingList::remove(&paths, &imp.instance, "mods/m.jar").unwrap();
        assert!(PendingList::load(&paths, &imp.instance).items.is_empty());
        std::fs::remove_dir_all(paths.instance_dir(&imp.instance.id)).unwrap();

        let v1 = make_pack(dir.path(), "v1", "1.21.1", &base, &[("mods/b.jar", "b1", b"b one")], &[]);
        let inst = import_file(&c, &paths, &v1).await.unwrap().instance;
        // v2 changes b.jar (same path) to a file that can't be downloaded.
        let v2 = make_pack(dir.path(), "v2", "1.21.1", &base, &[("mods/b.jar", "missing", b"b two")], &[]);
        let target = FileRef { source: Source::Modrinth, project_id: "proj".into(), version_id: "v2".into(), version_name: "2.0".into(),
            filename: "v2.mrpack".into(), url: None, sha1: None, size: None, required_deps: vec![], page: String::new(),
            published: String::new(), game_versions: vec![], loaders: vec![], sha512: None, external_deps: vec![], sha256: None, native: false };
        let r = apply_update(&c, &paths, &inst, &v2, PackRecord::load(&paths, &inst), Some(Site { source: &Source::Modrinth, project: "proj", current_id: None, target: &target }), "1.0".into()).await;
        assert!(r.is_err());
        assert_eq!(std::fs::read(inst.game_dir(&paths).join("mods/b.jar")).unwrap(), b"b one");
    }

    /// Export an instance with these icons, import the pack, and return the new instance.
    async fn icon_round_trip(icon: Option<&str>, symbol: Option<&str>, picture: bool) -> (tempfile::TempDir, Paths, Instance) {
        use crate::content::export::{icon_files, write_mrpack, PackIndex};
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().to_path_buf();
        let paths = Paths::new(dir.join("data"));
        let mut a = Instance::new(&paths, "Icons", "1.21.1", Loader { kind: LoaderKind::Vanilla, version: None });
        a.save(&paths).unwrap();
        let png = b"\x89PNG\r\n\x1a\nPICTURE".to_vec();
        if picture {
            std::fs::write(paths.instance_dir(&a.id).join("icon-1.png"), &png).unwrap();
            a.picture_icon = Some("image:icon-1.png".into());
        }
        a.symbol_icon = symbol.map(String::from);
        a.icon = icon.map(String::from);
        let index = PackIndex { format_version: 1, game: "minecraft".into(), version_id: "1".into(), name: "Icons".into(), files: vec![],
            dependencies: HashMap::from([("minecraft".into(), "1.21.1".into())]) };
        let pack = dir.join("icons.mrpack");
        let rendered = b"\x89PNG\r\n\x1a\nSYMBOL".to_vec();
        write_mrpack(&pack, &index, &a.game_dir(&paths), &[], &icon_files(&paths, &a, Some(&rendered))).unwrap();
        // Other launchers get icon.png: the picture, or the rendered symbol.
        let mut z = open_zip(&pack).unwrap();
        let root_icon = read_entry(&mut z, "icon.png", &pack).ok();
        match icon {
            Some(i) if i.starts_with("image:") => assert_eq!(root_icon.as_deref(), Some(&png[..])),
            Some(_) => assert_eq!(root_icon.as_deref(), Some(&rendered[..])),
            None => assert!(root_icon.is_none()),
        }
        let c = Content::new(crate::http::Http::new(), None);
        let b = import_file(&c, &paths, &pack).await.unwrap().instance;
        let b = Instance::load(&paths, &b.id).unwrap();
        (tmp, paths, b)
    }

    #[tokio::test]
    async fn icons_survive_export_and_import() {
        const SYM: &str = "symbol:cookie9:#e0802b:settings";
        // No icon, no symbol: the loader badge.
        let (_t, _, b) = icon_round_trip(None, None, false).await;
        assert_eq!((b.icon, b.symbol_icon, b.picture_icon), (None, None, None));
        // A symbol, no picture: that exact symbol. Our metadata is the only source: the
        // root icon.png (the symbol rendered for other launchers) never becomes a picture.
        let (_t, paths, b) = icon_round_trip(Some(SYM), Some(SYM), false).await;
        assert_eq!((b.icon.as_deref(), b.symbol_icon.as_deref(), b.picture_icon), (Some(SYM), Some(SYM), None));
        let pictures: Vec<_> = std::fs::read_dir(paths.instance_dir(&b.id)).unwrap().flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("icon-")).collect();
        assert!(pictures.is_empty(), "no picture file from the rendered symbol");
        // A picture, no symbol: the picture, with its bytes.
        let (_t, paths, b) = icon_round_trip(Some("image:icon-1.png"), None, true).await;
        let pic = b.picture_icon.clone().unwrap();
        assert_eq!(b.icon.as_deref(), Some(pic.as_str()));
        assert_eq!(b.symbol_icon, None);
        let file = crate::instance::icon_picture_file(&pic).unwrap();
        assert_eq!(std::fs::read(paths.instance_dir(&b.id).join(file)).unwrap(), b"\x89PNG\r\n\x1a\nPICTURE");
        // Both, picture shown: the picture, and the symbol kept for the picker.
        let (_t, _, b) = icon_round_trip(Some("image:icon-1.png"), Some(SYM), true).await;
        assert!(b.icon.as_deref().is_some_and(|i| i.starts_with("image:icon-")));
        assert_eq!(b.symbol_icon.as_deref(), Some(SYM));
        // Both, symbol shown.
        let (_t, _, b) = icon_round_trip(Some(SYM), Some(SYM), true).await;
        assert_eq!(b.icon.as_deref(), Some(SYM));
        assert!(b.picture_icon.is_some());
    }

    #[tokio::test]
    async fn other_launchers_icons_become_pictures() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path().join("data"));
        let png: &[u8] = b"\x89PNG\r\n\x1a\nOVERRIDE";
        let pack = make_pack(dir.path(), "other", "1.21.1", "http://127.0.0.1:9", &[], &[("icon.png", png)]);
        let c = Content::new(crate::http::Http::new(), None);
        let b = import_file(&c, &paths, &pack).await.unwrap().instance;
        let b = Instance::load(&paths, &b.id).unwrap();
        let file = crate::instance::icon_picture_file(b.icon.as_deref().unwrap()).unwrap();
        assert_eq!(std::fs::read(paths.instance_dir(&b.id).join(file)).unwrap(), png);
        assert_eq!(b.symbol_icon, None);
    }

    #[test]
    fn newest_version_for_the_loader() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        let inst = Instance::new(&paths, "P", "1.20.1", Loader { kind: LoaderKind::Forge, version: None });
        let f = |id: &str, loaders: &[&str]| FileRef { source: Source::Modrinth, project_id: "p".into(), version_id: id.into(), version_name: id.into(),
            filename: String::new(), url: None, sha1: None, size: None, required_deps: vec![], page: String::new(), published: String::new(),
            game_versions: vec![], loaders: loaders.iter().map(|s| s.to_string()).collect(), sha512: None, external_deps: vec![], sha256: None, native: false };
        let vs = [f("4", &["neoforge"]), f("3", &["forge"]), f("2", &["forge"]), f("1", &[])];
        assert_eq!(newest_compatible(&vs, &inst, Some("2")).map(|f| f.version_id.as_str()), Some("3"));
        assert!(newest_compatible(&vs, &inst, Some("3")).is_none());
        assert_eq!(newest_compatible(&vs, &inst, None).map(|f| f.version_id.as_str()), Some("3"));
    }
}
