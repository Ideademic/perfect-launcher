//! Export an instance as a Modrinth `.mrpack`.
//!
//! Content is grouped by where it came from. Modrinth and CurseForge items
//! go into `modrinth.index.json` as download links (or are left out);
//! custom source items as links too (public or private: other launchers may
//! not manage private ones), or as files in `overrides/`, or are left out;
//! the person's own (local) files go into `overrides/` or are left out.
//! CurseForge files whose authors block third-party downloads are left out
//! and reported back, never bundled. Custom sources that links point into
//! are named in `perfectlauncher.json` (name and address, never a key) so
//! Perfect Launcher can offer to add them on import.
//!
//! What to include is remembered per instance in
//! `instances/<id>/.perfectlauncher/export.json`, outside the game directory,
//! so it can never end up in a pack itself.

use super::custom::host::HostKind;
use super::{Content, Kind, LocalFile, Manifest, Source};
use crate::error::IoCtx;
use crate::http::Http;
use crate::instance::{Instance, LoaderKind};
use crate::paths::{ensure_parent, Paths};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Top-level entries of the game directory never offered for export:
/// worlds, logs, the content folders (handled item by item) and caches.
const NEVER: &[&str] = &[
    "saves", "logs", "crash-reports", "screenshots", "mods", "resourcepacks", "shaderpacks", "datapacks", "versions", "libraries", "assets",
    "horizon-mods", "horizon-native-mods",
    "natives", "debug", "downloads", ".perfectlauncher", "usercache.json", "usernamecache.json", "realms_persistence.json",
    "command_history.txt", "launcher_profiles.json",
];
/// Top-level entries ticked by default: the usual modpack configuration.
const DEFAULT_ON: &[&str] = &["config", "defaultconfigs", "kubejs", "scripts", "global_packs", "openloader", "paxi"];

/// A config or other override file that can go into the pack.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportFile { pub path: String, pub size: u64, pub selected: bool }

/// What happens to a content item in the pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Choice {
    /// A download link in `modrinth.index.json`.
    Reference,
    /// The file itself, in `overrides/`.
    File,
    /// Left out.
    Skip,
}

/// The section key of the person's own files.
pub const LOCAL: &str = "local";

/// One section of the dialog: a source, or the person's own files.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportSection {
    /// A source key ("modrinth", "custom:<id>", ...) or [`LOCAL`].
    pub key: String,
    pub name: String,
    /// What the section's items get unless changed one by one.
    pub choice: Choice,
    /// The choices this section offers.
    pub choices: Vec<Choice>,
}

/// A content file and what happens to it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportItem {
    pub path: String,
    pub title: String,
    pub kind: Kind,
    /// Its section's key.
    pub section: String,
    pub choice: Choice,
}

/// What the export dialog shows: every candidate, set per the saved choices.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportOptions {
    pub name: String,
    pub version: String,
    pub files: Vec<ExportFile>,
    /// In priority order, the person's own files last; only sections with items.
    pub sections: Vec<ExportSection>,
    pub items: Vec<ExportItem>,
}

/// What the person picked in the dialog.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportSelection {
    pub name: String,
    pub version: String,
    /// Selected override files (game-dir relative).
    pub files: Vec<String>,
    /// Section key → its choice.
    #[serde(default)]
    pub sections: HashMap<String, Choice>,
    /// Content path → its choice.
    #[serde(default)]
    pub items: HashMap<String, Choice>,
    /// Before sections: the local files to include (the rest were left out).
    #[serde(default)]
    pub local: Vec<String>,
}

/// Something left out of the pack, and why.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Skipped { pub title: String, pub reason: String, pub url: Option<String> }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Exported { pub path: String, pub size: u64, pub skipped: Vec<Skipped> }

/// Saved choices. Only differences from the defaults are stored, so files that
/// appear later (a new local mod, a new config) get their default.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Prefs {
    #[serde(default)] excluded: Vec<String>,
    #[serde(default)] included: Vec<String>,
    #[serde(default)] version: Option<String>,
    /// Section choices that differ from the default.
    #[serde(default)] sections: HashMap<String, Choice>,
    /// Item choices that differ from their section's.
    #[serde(default)] items: HashMap<String, Choice>,
}

fn prefs_file(paths: &Paths, inst: &Instance) -> PathBuf { paths.instance_dir(&inst.id).join(".perfectlauncher").join("export.json") }

impl Prefs {
    fn load(paths: &Paths, inst: &Instance) -> Self {
        std::fs::read(prefs_file(paths, inst)).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default()
    }
    fn save(&self, paths: &Paths, inst: &Instance) -> Result<()> {
        let f = prefs_file(paths, inst);
        ensure_parent(&f).at(&f)?;
        std::fs::write(&f, serde_json::to_vec_pretty(self).unwrap()).at(&f)
    }
}

fn top(path: &str) -> &str { path.split('/').next().unwrap_or(path) }
fn default_on(path: &str) -> bool { DEFAULT_ON.contains(&top(path)) }

fn offered_top(name: &str) -> bool {
    !name.starts_with('.') && !NEVER.contains(&name) && !name.ends_with(".log") && !name.starts_with("hs_err_pid")
}

/// Files under `dir` (recursively), as paths relative to `base`, skipping dotfiles.
fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, u64)>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') { continue; }
        let Ok(ft) = e.file_type() else { continue };
        let p = e.path();
        if ft.is_dir() { walk(base, &p, out); }
        else if ft.is_file() {
            let Ok(rel) = p.strip_prefix(base) else { continue };
            let rel = rel.to_string_lossy().replace('\\', "/");
            out.push((rel, e.metadata().map(|m| m.len()).unwrap_or(0)));
        }
    }
}

/// Every config/override file in the game directory that may go into a pack.
fn override_candidates(game: &Path) -> Vec<(String, u64)> {
    let mut out = vec![];
    let Ok(rd) = std::fs::read_dir(game) else { return out };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !offered_top(&name) { continue; }
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() { walk(game, &e.path(), &mut out); }
        else if ft.is_file() { out.push((name, e.metadata().map(|m| m.len()).unwrap_or(0))); }
    }
    out.sort_by_key(|a| a.0.to_lowercase());
    out
}

/// The choices a section offers and its default.
fn section_choices(key: &str) -> (Vec<Choice>, Choice) {
    match key {
        LOCAL => (vec![Choice::File, Choice::Skip], Choice::File),
        k if k.starts_with("custom:") || k == "horizon" => (vec![Choice::Reference, Choice::File, Choice::Skip], Choice::Reference),
        _ => (vec![Choice::Reference, Choice::Skip], Choice::Reference),
    }
}

pub fn options(c: &Content, paths: &Paths, inst: &Instance) -> ExportOptions {
    let prefs = Prefs::load(paths, inst);
    let excluded: HashSet<&str> = prefs.excluded.iter().map(String::as_str).collect();
    let included: HashSet<&str> = prefs.included.iter().map(String::as_str).collect();
    let pick = |p: &str, def: bool| if def { !excluded.contains(p) } else { included.contains(p) };
    let game = inst.game_dir(paths);
    let files = override_candidates(&game).into_iter()
        .map(|(path, size)| ExportFile { selected: pick(&path, default_on(&path)), path, size }).collect();

    let manifest = Manifest::load(paths, inst);
    // A modpack's file the person replaced with their own version is left out unless chosen.
    let shadowed = manifest.shadowed();
    let mut raw: Vec<(String, String, Kind, String)> = manifest.items.iter()
        .filter(|i| safe_rel(&i.path) && game.join(&i.path).exists())
        .map(|i| (i.path.clone(), i.title.clone(), i.kind, i.source.key())).collect();
    raw.extend(manifest.local_files(paths, inst).into_iter().map(|LocalFile { name, kind, path }| (path, name, kind, LOCAL.to_string())));

    // Sections in priority order (sources turned off after), the person's own files last.
    let mut keys: Vec<String> = raw.iter().map(|r| r.3.clone()).collect();
    keys.sort_by_key(|k| (k == LOCAL, Source::parse(k).map(|s| c.priority(&s)).unwrap_or(usize::MAX), k.clone()));
    keys.dedup();
    let sections: Vec<ExportSection> = keys.into_iter().map(|key| {
        let (choices, def) = section_choices(&key);
        let choice = prefs.sections.get(&key).copied().filter(|c| choices.contains(c)).unwrap_or(def);
        let name = if key == LOCAL { "Your own files".into() } else { Source::parse(&key).map(|s| c.name_of(&s)).unwrap_or_else(|| key.clone()) };
        ExportSection { key, name, choice, choices }
    }).collect();
    let items = raw.into_iter().map(|(path, title, kind, section)| {
        let s = sections.iter().find(|s| s.key == section).unwrap();
        // Before sections, a local file left out was in `excluded`.
        let legacy = (section == LOCAL && excluded.contains(path.as_str())).then_some(Choice::Skip)
            .or_else(|| shadowed.contains(&path).then_some(Choice::Skip));
        let choice = prefs.items.get(&path).copied().or(legacy).filter(|c| s.choices.contains(c)).unwrap_or(s.choice);
        ExportItem { path, title, kind, section, choice }
    }).collect();
    ExportOptions { name: inst.name.clone(), version: prefs.version.unwrap_or_else(|| "1.0.0".into()), files, sections, items }
}

/// Every item's choice for `sel`: its own, else its section's, else the saved one.
fn item_choices(opts: &ExportOptions, sel: &ExportSelection) -> HashMap<String, Choice> {
    let legacy = sel.items.is_empty() && sel.sections.is_empty();
    let local: HashSet<&str> = sel.local.iter().map(String::as_str).collect();
    opts.items.iter().map(|i| {
        let s = opts.sections.iter().find(|s| s.key == i.section).unwrap();
        let choice = if legacy && i.section == LOCAL {
            if local.contains(i.path.as_str()) { Choice::File } else { Choice::Skip }
        } else if legacy {
            i.choice
        } else {
            sel.items.get(&i.path).copied().or_else(|| sel.sections.get(&i.section).copied()).unwrap_or(i.choice)
        };
        (i.path.clone(), Some(choice).filter(|c| s.choices.contains(c)).unwrap_or(i.choice))
    }).collect()
}

/// Remember the selection as differences from the defaults. Choices about
/// files that no longer exist are kept, in case they come back.
fn remember(c: &Content, paths: &Paths, inst: &Instance, sel: &ExportSelection) -> Result<()> {
    let opts = options(c, paths, inst);
    let mut prefs = Prefs::load(paths, inst);
    let files: HashSet<&str> = sel.files.iter().map(String::as_str).collect();
    let candidates: Vec<(&str, bool, bool)> = opts.files.iter().map(|f| (f.path.as_str(), default_on(&f.path), files.contains(f.path.as_str()))).collect();
    // Content items are remembered below; drop their old include/exclude entries.
    let present: HashSet<&str> = candidates.iter().map(|c| c.0).chain(opts.items.iter().map(|i| i.path.as_str())).collect();
    prefs.excluded.retain(|p| !present.contains(p.as_str()));
    prefs.included.retain(|p| !present.contains(p.as_str()));
    for (p, def, on) in candidates {
        if def && !on { prefs.excluded.push(p.to_string()); }
        if !def && on { prefs.included.push(p.to_string()); }
    }
    prefs.excluded.sort();
    prefs.included.sort();
    let choices = item_choices(&opts, sel);
    for s in &opts.sections {
        let (_, def) = section_choices(&s.key);
        match sel.sections.get(&s.key).copied().filter(|c| s.choices.contains(c)) {
            Some(c) if c != def => { prefs.sections.insert(s.key.clone(), c); }
            Some(_) => { prefs.sections.remove(&s.key); }
            None => {}
        }
    }
    for i in &opts.items {
        let (_, def) = section_choices(&i.section);
        let section = prefs.sections.get(&i.section).copied().unwrap_or(def);
        match choices.get(&i.path) {
            Some(c) if *c != section => { prefs.items.insert(i.path.clone(), *c); }
            _ => { prefs.items.remove(&i.path); }
        }
    }
    prefs.version = Some(sel.version.clone());
    prefs.save(paths, inst)
}
// ---------- modrinth.index.json ----------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PackIndex {
    pub format_version: u32,
    pub game: String,
    pub version_id: String,
    pub name: String,
    pub files: Vec<PackFile>,
    pub dependencies: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PackFile {
    pub path: String,
    pub hashes: HashMap<String, String>,
    pub env: HashMap<String, String>,
    pub downloads: Vec<String>,
    pub file_size: u64,
}

fn hashes(path: &Path) -> std::io::Result<(String, String, u64)> {
    use sha1::Digest as _;
    let mut f = std::fs::File::open(path)?;
    let mut s1 = sha1::Sha1::new();
    let mut s512 = sha2::Sha512::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 { break; }
        s1.update(&buf[..n]);
        s512.update(&buf[..n]);
        size += n as u64;
    }
    Ok((hex::encode(s1.finalize()), hex::encode(s512.finalize()), size))
}

fn pack_file(path: &str, kind: Kind, sha1: String, sha512: String, size: u64, url: String) -> PackFile {
    let server = if kind == Kind::Mod { "required" } else { "unsupported" };
    PackFile {
        path: path.to_string(),
        hashes: HashMap::from([("sha1".into(), sha1), ("sha512".into(), sha512)]),
        env: HashMap::from([("client".into(), "required".into()), ("server".into(), server.into())]),
        downloads: vec![url],
        file_size: size,
    }
}

/// Modrinth download URLs for files it knows, by SHA-1.
async fn modrinth_urls(http: &Http, sha1s: &[String]) -> Result<HashMap<String, String>> {
    let mut out = HashMap::new();
    if sha1s.is_empty() { return Ok(out); }
    let url = "https://api.modrinth.com/v2/version_files";
    for chunk in sha1s.chunks(500) {
        let resp = http.post(url).json(&serde_json::json!({ "hashes": chunk, "algorithm": "sha1" }))
            .send().await.map_err(|e| crate::http::net_err(url, e))?;
        let r: HashMap<String, super::modrinth::Version> = Http::check(url, resp).await?.json().await.map_err(|e| crate::http::net_err(url, e))?;
        for (hash, v) in r {
            let hash = hash.to_lowercase();
            let file = v.files.iter().find(|f| f.hashes.sha1.as_deref().is_some_and(|h| h.eq_ignore_ascii_case(&hash)));
            if let Some(f) = file { out.insert(hash, f.url.clone()); }
        }
    }
    Ok(out)
}

pub(crate) fn safe_rel(p: &str) -> bool { super::modpack::safe_rel(p) }

/// What goes into the pack.
pub(crate) struct Plan {
    /// Index entries (links).
    pub files: Vec<PackFile>,
    /// Content files to put in `overrides/`.
    pub overrides: Vec<String>,
    pub skipped: Vec<Skipped>,
    /// Custom sources that links point into, for [`META_FILE`].
    pub sources: Vec<PackSource>,
    /// Horizon registry files, for [`META_FILE`].
    pub horizon: Vec<HorizonFile>,
}

/// Decide each content item's place in the pack from `choices` (path →
/// choice; items not in it are left out).
async fn plan(c: &Content, paths: &Paths, inst: &Instance, choices: &HashMap<String, Choice>) -> Result<Plan> {
    let game = inst.game_dir(paths);
    let manifest = Manifest::load(paths, inst);
    struct Item { path: String, title: String, kind: Kind, source: Source, version_id: String, sha1: String, sha512: String, size: u64 }
    let mut out = Plan { files: vec![], overrides: vec![], skipped: vec![], sources: vec![], horizon: vec![] };
    let mut items = vec![];
    for i in &manifest.items {
        if !safe_rel(&i.path) { continue; }
        match choices.get(&i.path) {
            Some(Choice::Reference) => {}
            Some(Choice::File) => { out.overrides.push(i.path.clone()); continue; }
            _ => continue,
        }
        let Ok((sha1, sha512, size)) = hashes(&game.join(&i.path)) else { continue }; // removed by hand
        items.push(Item { path: i.path.clone(), title: i.title.clone(), kind: i.kind, source: i.source.clone(), version_id: i.version_id.clone(), sha1, sha512, size });
    }
    // The person's own files.
    for l in manifest.local_files(paths, inst) {
        if choices.get(&l.path) == Some(&Choice::File) { out.overrides.push(l.path); }
    }

    // Horizon registry items: the registry's own link when it still lists this exact file
    // (the receiver downloads and checks it like a registry install), else the file itself.
    let (horizon, rest): (Vec<Item>, Vec<Item>) = items.into_iter().partition(|i| i.source == Source::Horizon);
    let items = rest;
    if !horizon.is_empty() {
        let reg = c.horizon_registry().await.ok();
        for i in horizon {
            let m = manifest.items.iter().find(|m| m.path == i.path);
            let sha256 = crate::horizon::dist::sha256_file(&game.join(&i.path)).ok();
            let listed = m.zip(reg.as_ref()).and_then(|(m, r)| r.index.version(&m.project_id, &m.version_id).ok())
                .filter(|f| f.sha256.is_some() && f.sha256 == sha256 && f.url.is_some());
            match (listed, m) {
                (Some(f), Some(m)) => out.horizon.push(HorizonFile {
                    path: i.path.trim_end_matches(".disabled").to_string(), project: m.project_id.clone(), version: m.version_id.clone(), title: i.title,
                    url: f.url.unwrap_or_default(), sha256: f.sha256.unwrap_or_default(), sha1: i.sha1, size: i.size, enabled: !super::is_disabled(&i.path),
                }),
                _ => out.overrides.push(i.path),
            }
        }
    }

    // Modrinth and CurseForge items: a Modrinth link when Modrinth has the file.
    let sha1s: Vec<String> = items.iter().filter(|i| !matches!(i.source, Source::Custom(_))).map(|i| i.sha1.clone()).collect();
    let known = modrinth_urls(&c.http, &sha1s).await
        .map_err(|e| Error::Other(format!("Couldn't look the mods up on Modrinth, so the pack wasn't made: {e}")))?;

    // CurseForge files Modrinth doesn't have: ask CurseForge whether the author allows other apps to download them.
    let cf_ids: Vec<u64> = items.iter().filter(|i| i.source == Source::CurseForge && !known.contains_key(&i.sha1))
        .filter_map(|i| i.version_id.parse().ok()).collect();
    let mut cf_urls: HashMap<String, Option<String>> = HashMap::new();
    let mut cf_problem = None;
    if !cf_ids.is_empty() {
        match c.cf() {
            Ok(client) => match client.files_by_id(&cf_ids).await {
                Ok(files) => cf_urls.extend(files.into_iter().map(|f| (f.version_id, f.url))),
                Err(e) => cf_problem = Some(format!("CurseForge couldn't be reached to check download permission ({e})")),
            },
            Err(_) => cf_problem = Some("A CurseForge API key is needed to check whether the author allows other apps to download it".into()),
        }
    }

    for i in items {
        match &i.source {
            Source::Custom(id) => {
                // The source's own link for this exact file (by hash, else by version).
                let snap = c.snapshot(id).await.ok();
                let url = snap.as_ref().and_then(|s| s.url_of(&i.sha1, &i.sha512).or_else(|| {
                    s.version(&i.source, "", &i.version_id).ok().filter(|f| f.sha1.as_deref().is_none_or(|h| h.eq_ignore_ascii_case(&i.sha1))).and_then(|f| f.url)
                }));
                match url {
                    Some(url) => {
                        let cs = c.custom_source(id).ok();
                        let ps = out.sources.iter_mut().find(|s| s.id == *id);
                        match (ps, cs) {
                            (Some(ps), _) => ps.files.push(i.path.clone()),
                            (None, Some(cs)) => out.sources.push(PackSource {
                                id: id.clone(), name: cs.config.name.clone(), url: cs.config.url.clone().unwrap_or_default(),
                                git_ref: cs.config.git_ref.clone(), host: Some(cs.location.kind), files: vec![i.path.clone()],
                            }),
                            (None, None) => {}
                        }
                        out.files.push(pack_file(&i.path, i.kind, i.sha1, i.sha512, i.size, url));
                    }
                    // The source doesn't list this file (any more): ship the file itself.
                    None => out.overrides.push(i.path),
                }
            }
            _ if known.contains_key(&i.sha1) => {
                let url = known[&i.sha1].clone();
                out.files.push(pack_file(&i.path, i.kind, i.sha1, i.sha512, i.size, url));
            }
            // Not on Modrinth under this hash (e.g. an unidentified modpack file): ship the file itself.
            Source::Modrinth => out.overrides.push(i.path),
            // Handled above.
            Source::Horizon => out.overrides.push(i.path),
            Source::CurseForge => {
                let page = format!("https://www.curseforge.com/projects/{}", manifest.items.iter().find(|m| m.path == i.path).map(|m| m.project_id.as_str()).unwrap_or(""));
                match cf_urls.get(&i.version_id) {
                    Some(Some(url)) => out.files.push(pack_file(&i.path, i.kind, i.sha1, i.sha512, i.size, url.clone())),
                    Some(None) => out.skipped.push(Skipped { title: i.title, reason: "The author only allows downloads from CurseForge's website".into(), url: Some(page) }),
                    None => out.skipped.push(Skipped {
                        title: i.title,
                        reason: cf_problem.clone().unwrap_or_else(|| "CurseForge doesn't list this file any more".into()),
                        url: Some(page),
                    }),
                }
            }
        }
    }
    Ok(out)
}

/// Perfect Launcher's own metadata at the root of a pack (outside `overrides/`,
/// so it never lands in the game folder and other launchers ignore it).
pub const META_FILE: &str = "perfectlauncher.json";
/// The instance's picture icon in a pack, next to [`META_FILE`].
pub const META_PICTURE: &str = "perfectlauncher-icon.png";

/// A custom source a pack's links point into: enough to add it on import.
/// Never carries an API key.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PackSource {
    /// Its id where the pack was made (only to tell sources apart in this file).
    pub id: String,
    pub name: String,
    /// The repository address.
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<HostKind>,
    /// Pack paths (`files[].path` in modrinth.index.json) that link into it.
    #[serde(default)]
    pub files: Vec<String>,
}

/// What [`META_FILE`] says about the instance's icon and custom sources.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PackMeta {
    pub version: u32,
    /// The icon shown: "symbol", "picture" or "default" (the loader badge).
    pub icon: String,
    /// The last symbol icon ("symbol:…"), shown or not.
    pub symbol: Option<String>,
    /// [`META_PICTURE`] when the instance has a picture icon, shown or not.
    pub picture: Option<String>,
    /// Custom sources that files in the pack come from.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<PackSource>,
    /// A Horizon instance: its build and its Horizon registry content, which a Modrinth
    /// pack can't say (other launchers see a vanilla pack with the overrides).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub horizon: Option<HorizonPack>,
}

/// What [`META_FILE`] says about a Horizon instance.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct HorizonPack {
    /// The Horizon build it plays ("nightly-2026-11-22-f1bb66f").
    pub build: String,
    pub minecraft: String,
    /// Files from Horizon's registry, downloaded (and checked like a registry install) on import.
    #[serde(default)]
    pub content: Vec<HorizonFile>,
}

/// One registry file of a shared Horizon instance.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HorizonFile {
    /// Game-dir relative, without ".disabled".
    pub path: String,
    pub project: String,
    pub version: String,
    #[serde(default)]
    pub title: String,
    pub url: String,
    pub sha256: String,
    /// For pack updates (they compare SHA-1s).
    pub sha1: String,
    pub size: u64,
    /// Turned on (else it arrives as "*.disabled").
    pub enabled: bool,
}

/// The root files that carry an instance's icon: [`META_FILE`], the picture
/// as [`META_PICTURE`], and `icon.png` for other launchers (the picture, or
/// `symbol_png` — the symbol icon rendered by the UI — when a symbol is shown).
pub fn icon_files(paths: &Paths, inst: &Instance, symbol_png: Option<&[u8]>) -> Vec<(String, Vec<u8>)> {
    root_files(paths, inst, symbol_png, vec![], None)
}

/// [`icon_files`], with the custom sources the pack uses (and a Horizon instance's build and
/// registry content) in [`META_FILE`].
pub fn root_files(paths: &Paths, inst: &Instance, symbol_png: Option<&[u8]>, sources: Vec<PackSource>, horizon: Option<HorizonPack>) -> Vec<(String, Vec<u8>)> {
    use crate::instance::{icon_picture_file, is_symbol_icon};
    let mut i = inst.clone();
    i.remember_icon();
    let is_png = |b: &[u8]| b.starts_with(b"\x89PNG\r\n\x1a\n");
    let picture = i.picture_icon.as_deref().and_then(icon_picture_file)
        .and_then(|f| std::fs::read(paths.instance_dir(&i.id).join(f)).ok()).filter(|b| is_png(b));
    let symbol = i.symbol_icon.clone().filter(|s| is_symbol_icon(s));
    let shown = match i.icon.as_deref() {
        Some(x) if is_symbol_icon(x) => "symbol",
        Some(x) if icon_picture_file(x).is_some() && picture.is_some() => "picture",
        _ => "default",
    };
    let meta = PackMeta { version: 1, icon: shown.into(), symbol, picture: picture.as_ref().map(|_| META_PICTURE.to_string()), sources, horizon };
    let mut out = vec![(META_FILE.to_string(), serde_json::to_vec_pretty(&meta).unwrap())];
    if let Some(p) = &picture { out.push((META_PICTURE.to_string(), p.clone())); }
    match shown {
        "picture" => out.push(("icon.png".into(), picture.unwrap())),
        "symbol" => if let Some(png) = symbol_png.filter(|b| is_png(b)) { out.push(("icon.png".into(), png.to_vec())); },
        _ => {}
    }
    out
}

/// Write the `.mrpack` zip. `overrides` are game-dir relative files or folders;
/// `root` are extra files at the zip's root (see [`icon_files`]).
pub(crate) fn write_mrpack(dest: &Path, index: &PackIndex, game: &Path, overrides: &[String], root: &[(String, Vec<u8>)]) -> Result<u64> {
    use zip::write::SimpleFileOptions;
    ensure_parent(dest).at(dest)?;
    let tmp = dest.with_extension("mrpack.part");
    let zerr = |e: zip::result::ZipError| Error::Archive { path: dest.into(), msg: e.to_string() };
    {
        let f = std::fs::File::create(&tmp).at(&tmp)?;
        let mut z = zip::ZipWriter::new(std::io::BufWriter::new(f));
        let deflate = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored).large_file(true);
        z.start_file("modrinth.index.json", deflate).map_err(zerr)?;
        z.write_all(&serde_json::to_vec_pretty(index).unwrap()).at(&tmp)?;
        for (name, bytes) in root {
            z.start_file(name.as_str(), deflate).map_err(zerr)?;
            z.write_all(bytes).at(&tmp)?;
        }

        let mut seen = HashSet::new();
        let mut files = vec![];
        for o in overrides {
            if !safe_rel(o) { continue; }
            let p = game.join(o);
            if p.is_dir() { walk(game, &p, &mut files); }
            else if p.is_file() { files.push((o.clone(), 0)); }
        }
        for (rel, _) in files {
            if !seen.insert(rel.clone()) { continue; }
            let src = game.join(&rel);
            let Ok(mut input) = std::fs::File::open(&src) else { continue };
            // Jars and zips are already compressed.
            let opts = if rel.ends_with(".jar") || rel.ends_with(".zip") { stored } else { deflate.large_file(true) };
            z.start_file(format!("overrides/{rel}"), opts).map_err(zerr)?;
            std::io::copy(&mut input, &mut z).at(&src)?;
        }
        z.finish().map_err(zerr)?.flush().at(&tmp)?;
    }
    std::fs::rename(&tmp, dest).at(dest)?;
    Ok(std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0))
}

fn dependencies(inst: &Instance) -> Result<HashMap<String, String>> {
    let mut d = HashMap::from([("minecraft".to_string(), inst.minecraft.clone())]);
    let key = match inst.loader.kind {
        LoaderKind::Vanilla => None,
        LoaderKind::Fabric => Some("fabric-loader"),
        LoaderKind::Quilt => Some("quilt-loader"),
        LoaderKind::Forge => Some("forge"),
        LoaderKind::NeoForge => Some("neoforge"),
        // Horizon's build goes in perfectlauncher.json; other launchers see Minecraft alone.
        LoaderKind::Horizon => None,
    };
    if let Some(key) = key {
        let v = inst.loader.version.clone().filter(|v| !v.is_empty())
            .ok_or_else(|| Error::Other("This instance doesn't say which mod loader version it uses, so it can't be exported.".into()))?;
        d.insert(key.to_string(), v);
    }
    Ok(d)
}

/// Remember the selection, then build the pack at `dest`. `symbol_png` is the
/// instance's symbol icon rendered as a PNG (for other launchers' `icon.png`).
pub async fn export_mrpack(c: &Content, paths: &Paths, inst: &Instance, sel: &ExportSelection, dest: &Path, symbol_png: Option<&[u8]>) -> Result<Exported> {
    remember(c, paths, inst, sel)?;
    build(c, paths, inst, sel, dest, symbol_png, &[]).await
}

/// A file or folder of the game folder that can be sent with a shared pack; folders
/// carry their contents in `children` (worlds are whole: `saves` lists them, nothing deeper).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShareEntry {
    /// The path from the game folder: "config", "config/sodium", "options.txt", "saves/My World".
    pub name: String,
    pub folder: bool,
    pub files: usize,
    pub size: u64,
    /// Ticked unless the person chose otherwise (the usual modpack configuration).
    pub default_on: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<ShareEntry>,
}

/// Files (path, size) as a tree of entries under `prefix` ("" or "config/").
fn share_tree(files: &[(String, u64)], prefix: &str) -> Vec<ShareEntry> {
    let mut out: Vec<ShareEntry> = vec![];
    for (path, size) in files.iter().filter(|(p, _)| p.starts_with(prefix)) {
        let rest = &path[prefix.len()..];
        let (first, deeper) = match rest.split_once('/') { Some((f, _)) => (f, true), None => (rest, false) };
        let name = format!("{prefix}{first}");
        match out.iter_mut().find(|e| e.name == name) {
            Some(e) => { e.files += 1; e.size += size; }
            None => out.push(ShareEntry { default_on: default_on(&name), name, folder: deeper, files: 1, size: *size, children: vec![] }),
        }
    }
    for e in out.iter_mut().filter(|e| e.folder) { e.children = share_tree(files, &format!("{}/", e.name)); }
    out.sort_by(|a, b| b.folder.cmp(&a.folder).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    out
}

/// Whether `path` is picked: it, or a folder it's in, is in `picked`.
pub fn share_picked(path: &str, picked: &[String]) -> bool {
    picked.iter().any(|w| path == w || path.strip_prefix(w.as_str()).is_some_and(|r| r.starts_with('/')))
}

/// "saves" or one world ("saves/<name>"), never anything that leaves it.
fn worlds_path(p: &str) -> bool {
    p == SAVES || p.strip_prefix("saves/").is_some_and(|w| !w.is_empty() && !w.contains('/') && w != "." && w != "..")
}

/// Worlds can go with a shared pack only when picked on purpose.
pub const SAVES: &str = "saves";

/// What [`export_shared`] can send besides the content: the folders and files
/// the export dialog offers, by top-level name, plus `saves` when there are worlds.
pub fn share_entries(paths: &Paths, inst: &Instance) -> Vec<ShareEntry> {
    let game = inst.game_dir(paths);
    let mut out = share_tree(&override_candidates(&game), "");
    let saves = game.join(SAVES);
    if saves.is_dir() {
        let mut files = vec![];
        walk(&game, &saves, &mut files);
        // Worlds go whole: "saves" lists each world, nothing inside them.
        if let Some(mut e) = share_tree(&files, "").into_iter().next() {
            e.default_on = false;
            for w in e.children.iter_mut() { w.children.clear(); w.folder = true; w.default_on = false; }
            e.children.retain(|w| worlds_path(&w.name));
            if !e.children.is_empty() { out.push(e); }
        }
    }
    out
}

/// A pack of `inst` to share with friends: content the way the export dialog
/// last chose it (links where possible, the person's own files embedded), plus
/// every file under the top-level `entries` (see [`share_entries`]). Doesn't
/// change the export dialog's remembered choices.
pub async fn export_shared(c: &Content, paths: &Paths, inst: &Instance, version: &str, entries: &[String], dest: &Path, symbol_png: Option<&[u8]>) -> Result<Exported> {
    // A pick inside another pick adds nothing (and would add its files twice).
    let entries: Vec<String> = entries.iter().filter(|e| !entries.iter().any(|o| o != *e && share_picked(e, std::slice::from_ref(o)))).cloned().collect();
    let entries = entries.as_slice();
    let opts = options(c, paths, inst);
    let sel = ExportSelection {
        name: inst.name.clone(), version: version.to_string(),
        files: opts.files.iter().filter(|f| share_picked(&f.path, entries)).map(|f| f.path.clone()).collect(),
        sections: opts.sections.iter().map(|s| (s.key.clone(), s.choice)).collect(),
        items: opts.items.iter().map(|i| (i.path.clone(), i.choice)).collect(),
        local: vec![],
    };
    let game = inst.game_dir(paths);
    let extra: Vec<String> = entries.iter().filter(|e| worlds_path(e) && game.join(e.as_str()).is_dir()).cloned().collect();
    build(c, paths, inst, &sel, dest, symbol_png, &extra).await
}

/// Build the pack at `dest`. `extra` are game-dir folders added as overrides as they are (worlds).
async fn build(c: &Content, paths: &Paths, inst: &Instance, sel: &ExportSelection, dest: &Path, symbol_png: Option<&[u8]>, extra: &[String]) -> Result<Exported> {
    let opts = options(c, paths, inst);
    let choices = item_choices(&opts, sel);
    let deps = dependencies(inst)?;
    let plan = plan(c, paths, inst, &choices).await?;
    // Only paths that are still offered, so a crafted selection can't pull in saves or the launcher's files.
    let allowed: HashSet<&str> = opts.files.iter().map(|f| f.path.as_str()).chain(opts.items.iter().map(|i| i.path.as_str())).collect();
    let mut overrides: Vec<String> = plan.overrides.into_iter().filter(|p| allowed.contains(p.as_str())).collect();
    overrides.extend(sel.files.iter().filter(|p| allowed.contains(p.as_str())).cloned());
    overrides.extend(extra.iter().filter(|p| worlds_path(p)).cloned());
    let name = if sel.name.trim().is_empty() { inst.name.clone() } else { sel.name.trim().to_string() };
    let version = if sel.version.trim().is_empty() { "1.0.0".to_string() } else { sel.version.trim().to_string() };
    let index = PackIndex { format_version: 1, game: "minecraft".into(), version_id: version, name, files: plan.files, dependencies: deps };
    let horizon = (inst.loader.kind == LoaderKind::Horizon).then(|| HorizonPack {
        build: inst.loader.version.clone().unwrap_or_default(), minecraft: inst.minecraft.clone(), content: plan.horizon,
    });
    let size = write_mrpack(dest, &index, &inst.game_dir(paths), &overrides, &root_files(paths, inst, symbol_png, plan.sources, horizon))?;
    Ok(Exported { path: dest.display().to_string(), size, skipped: plan.skipped })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::{Installed, Manifest};
    use crate::instance::Loader;

    fn put(game: &Path, rel: &str, data: &[u8]) {
        std::fs::create_dir_all(game.join(rel).parent().unwrap()).unwrap();
        std::fs::write(game.join(rel), data).unwrap();
    }

    #[test]
    fn share_entries_are_a_tree_and_picks_match_by_path() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        let inst = Instance::new(&paths, "Pack", "1.21.4", Loader { kind: LoaderKind::Fabric, version: Some("0.16.14".into()) });
        inst.save(&paths).unwrap();
        let game = inst.game_dir(&paths);
        for f in ["config/a.toml", "config/sodium/b.json", "config/sodium/deep/c.json", "options.txt", "saves/World/level.dat", "saves/World/region/r.mca", "saves/Other/level.dat"] {
            put(&game, f, b"xy");
        }
        let e = share_entries(&paths, &inst);
        let names: Vec<&str> = e.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["config", "options.txt", "saves"]);
        let config = &e[0];
        assert_eq!((config.files, config.size, config.default_on), (3, 6, true));
        let kids: Vec<(&str, bool)> = config.children.iter().map(|c| (c.name.as_str(), c.folder)).collect();
        assert_eq!(kids, [("config/sodium", true), ("config/a.toml", false)]);
        assert_eq!(config.children[0].children[0].name, "config/sodium/deep");
        // Worlds are listed one by one, with nothing inside.
        let worlds: Vec<(&str, usize, bool)> = e[2].children.iter().map(|w| (w.name.as_str(), w.files, w.children.is_empty())).collect();
        assert_eq!(worlds, [("saves/Other", 1, true), ("saves/World", 2, true)]);

        let picks = vec!["config/sodium".to_string(), "saves/World".to_string()];
        assert!(share_picked("config/sodium/deep/c.json", &picks));
        assert!(!share_picked("config/a.toml", &picks));
        assert!(!share_picked("config/sodium2/x", &picks));
        assert!(worlds_path("saves/World") && worlds_path("saves") && !worlds_path("saves/../config") && !worlds_path("saves/a/b"));
    }

    #[tokio::test]
    async fn shared_packs_carry_only_the_picked_subfolders_and_worlds() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        let inst = Instance::new(&paths, "Pack", "1.21.4", Loader { kind: LoaderKind::Fabric, version: Some("0.16.14".into()) });
        inst.save(&paths).unwrap();
        let game = inst.game_dir(&paths);
        for f in ["config/a.toml", "config/sodium/b.json", "options.txt", "saves/World/level.dat", "saves/Other/level.dat"] { put(&game, f, b"x"); }
        let c = Content::new(Http::new(), None);
        let dest = dir.path().join("p.mrpack");
        // "config/sodium/b.json" is inside "config/sodium": it must not be added twice.
        let picks = ["config/sodium".to_string(), "config/sodium/b.json".to_string(), "saves/World".to_string(), "saves/../config".to_string()];
        export_shared(&c, &paths, &inst, "1", &picks, &dest, None).await.unwrap();
        let mut z = zip::ZipArchive::new(std::fs::File::open(&dest).unwrap()).unwrap();
        let mut names: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().unwrap().to_string()).filter(|n| n.starts_with("overrides/")).collect();
        names.sort();
        assert_eq!(names, ["overrides/config/sodium/b.json", "overrides/saves/World/level.dat"]);
    }

    #[test]
    fn options_offer_config_not_saves_and_remember_exclusions() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        let inst = Instance::new(&paths, "Pack", "1.21.4", Loader { kind: LoaderKind::Fabric, version: Some("0.16.14".into()) });
        inst.save(&paths).unwrap();
        let game = inst.game_dir(&paths);
        for f in ["config/a.toml", "config/sub/b.json", "options.txt", "saves/World/level.dat", "logs/latest.log", "screenshots/x.png",
                  "crash-reports/c.txt", "mods/mine.jar", ".fabric/x", "config/.hidden"] {
            put(&game, f, b"x");
        }
        let c = Content::new(Http::new(), None);
        let o = options(&c, &paths, &inst);
        let files: Vec<(&str, bool)> = o.files.iter().map(|f| (f.path.as_str(), f.selected)).collect();
        assert_eq!(files, [("config/a.toml", true), ("config/sub/b.json", true), ("options.txt", false)]);
        assert_eq!(o.items.len(), 1);
        assert_eq!((o.items[0].section.as_str(), o.items[0].choice), (LOCAL, Choice::File));
        assert_eq!(o.sections.iter().map(|s| s.key.as_str()).collect::<Vec<_>>(), [LOCAL]);

        // Exclude the local mod (an old-style selection) and a config, include options.txt.
        let sel = ExportSelection { name: "Pack".into(), version: "2.0".into(), files: vec!["config/sub/b.json".into(), "options.txt".into()],
            local: vec![], sections: HashMap::new(), items: HashMap::new() };
        remember(&c, &paths, &inst, &sel).unwrap();
        assert!(paths.instance_dir(&inst.id).join(".perfectlauncher/export.json").exists());
        put(&game, "mods/new.jar", b"y");
        let o = options(&c, &paths, &inst);
        assert_eq!(o.version, "2.0");
        let files: Vec<(&str, bool)> = o.files.iter().map(|f| (f.path.as_str(), f.selected)).collect();
        assert_eq!(files, [("config/a.toml", false), ("config/sub/b.json", true), ("options.txt", true)]);
        let local: Vec<(&str, Choice)> = o.items.iter().map(|l| (l.path.as_str(), l.choice)).collect();
        // A local mod added later gets the section's choice.
        assert_eq!(local, [("mods/mine.jar", Choice::Skip), ("mods/new.jar", Choice::File)]);
    }

    #[test]
    fn sections_follow_priority_and_remember_choices() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        let inst = Instance::new(&paths, "Pack", "1.21.4", Loader { kind: LoaderKind::Fabric, version: Some("0.16.14".into()) });
        inst.save(&paths).unwrap();
        let game = inst.game_dir(&paths);
        for f in ["mods/mr.jar", "mods/cf.jar", "mods/friend.jar", "mods/friend2.jar", "mods/mine.jar"] { put(&game, f, b"x"); }
        let item = |source: Source, path: &str| Installed { source, project_id: path.into(), version_id: "v".into(), version_name: "1".into(),
            title: path.into(), kind: Kind::Mod, path: path.into(), dependency: false, locked: false, icon: None, requires: vec![], over_pack: false };
        let friends = Source::Custom("friends".into());
        Manifest { items: vec![item(Source::Modrinth, "mods/mr.jar"), item(Source::CurseForge, "mods/cf.jar"),
            item(friends.clone(), "mods/friend.jar"), item(friends.clone(), "mods/friend2.jar")] }.save(&paths, &inst).unwrap();
        // Priority: the custom source first, then CurseForge, then Modrinth.
        let mut list = vec![crate::content::custom::SourceConfig { id: "friends".into(), name: "Friends' Mods".into(), color: "lavender".into(), enabled: true,
            url: Some("https://github.com/me/friends".into()), git_ref: None, host: None, renamed: false, recolored: false }];
        list.extend(crate::content::custom::builtins().into_iter().rev());
        let c = Content::configured(Http::new(), &list, &HashMap::new(), None);
        let o = options(&c, &paths, &inst);
        let keys: Vec<(&str, &str, Choice)> = o.sections.iter().map(|s| (s.key.as_str(), s.name.as_str(), s.choice)).collect();
        assert_eq!(keys, [("custom:friends", "Friends' Mods", Choice::Reference), ("curseforge", "CurseForge", Choice::Reference),
            ("modrinth", "Modrinth", Choice::Reference), (LOCAL, "Your own files", Choice::File)]);
        assert_eq!(o.sections[0].choices, [Choice::Reference, Choice::File, Choice::Skip]);
        assert_eq!(o.sections[1].choices, [Choice::Reference, Choice::Skip]);

        // Embed the custom source's files, but leave one out; skip CurseForge.
        let sel = ExportSelection { name: "Pack".into(), version: "1".into(), files: vec![], local: vec![],
            sections: HashMap::from([("custom:friends".into(), Choice::File), ("curseforge".into(), Choice::Skip)]),
            items: HashMap::from([("mods/friend2.jar".into(), Choice::Skip), ("mods/mine.jar".into(), Choice::Skip)]) };
        let choices = item_choices(&o, &sel);
        assert_eq!((choices["mods/friend.jar"], choices["mods/friend2.jar"], choices["mods/cf.jar"], choices["mods/mr.jar"], choices["mods/mine.jar"]),
            (Choice::File, Choice::Skip, Choice::Skip, Choice::Reference, Choice::Skip));
        remember(&c, &paths, &inst, &sel).unwrap();
        let o = options(&c, &paths, &inst);
        let got: HashMap<&str, Choice> = o.items.iter().map(|i| (i.path.as_str(), i.choice)).collect();
        assert_eq!(got, HashMap::from([("mods/friend.jar", Choice::File), ("mods/friend2.jar", Choice::Skip), ("mods/cf.jar", Choice::Skip),
            ("mods/mr.jar", Choice::Reference), ("mods/mine.jar", Choice::Skip)]));
        // A choice a section doesn't offer falls back to the section's.
        let bad = ExportSelection { items: HashMap::from([("mods/mr.jar".into(), Choice::File)]), ..sel };
        assert_eq!(item_choices(&o, &bad)["mods/mr.jar"], Choice::Reference);
    }

    /// Serve one file over HTTP on localhost, for the import side of the round trip.
    fn serve(body: Vec<u8>) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { continue };
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf);
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = s.write_all(&body);
            }
        });
        format!("http://127.0.0.1:{port}/sodium.jar")
    }

    #[tokio::test]
    async fn exported_pack_imports() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        let inst = Instance::new(&paths, "Round Trip", "1.21.4", Loader { kind: LoaderKind::Fabric, version: Some("0.16.14".into()) });
        inst.save(&paths).unwrap();
        let game = inst.game_dir(&paths);
        let jar = b"pretend this is sodium".to_vec();
        put(&game, "mods/sodium.jar", &jar);
        put(&game, "mods/mine.jar", b"my own mod");
        put(&game, "resourcepacks/Folder Pack/pack.mcmeta", b"{}");
        put(&game, "datapacks/My DP/pack.mcmeta", b"{}");
        put(&game, "datapacks/dp.zip", b"zip");
        put(&game, "datapacks/readme.txt", b"not a data pack");
        put(&game, "config/sodium.json", b"{\"quality\":1}");
        put(&game, "options.txt", b"fov:90");
        put(&game, "saves/World/level.dat", b"world");
        Manifest { items: vec![Installed {
            source: Source::Modrinth, project_id: "AANobbMI".into(), version_id: "V".into(), version_name: "0.6".into(),
            title: "Sodium".into(), kind: Kind::Mod, path: "mods/sodium.jar".into(), dependency: false, locked: false, icon: None, requires: vec![], over_pack: false,
        }] }.save(&paths, &inst).unwrap();

        // The network-free half of export_mrpack: index entry for the tracked mod, overrides for the rest.
        let (sha1, sha512, size) = hashes(&game.join("mods/sodium.jar")).unwrap();
        let url = serve(jar.clone());
        let index = PackIndex {
            format_version: 1, game: "minecraft".into(), version_id: "1.0.0".into(), name: "Round Trip".into(),
            files: vec![pack_file("mods/sodium.jar", Kind::Mod, sha1, sha512, size, url)],
            dependencies: dependencies(&inst).unwrap(),
        };
        let pack = dir.path().join("out/rt.mrpack");
        let local: Vec<String> = Manifest::load(&paths, &inst).local_files(&paths, &inst).into_iter().map(|l| l.path).collect();
        assert_eq!(local, ["datapacks/dp.zip", "resourcepacks/Folder Pack", "mods/mine.jar", "datapacks/My DP"]);
        assert!(!options(&Content::new(Http::new(), None), &paths, &inst).files.iter().any(|f| f.path.starts_with("datapacks/")), "data packs are offered as local items, not config");
        let mut overrides = vec!["config/sodium.json".to_string(), "options.txt".into()];
        overrides.extend(local);
        write_mrpack(&pack, &index, &game, &overrides, &[]).unwrap();

        let c = Content::new(Http::new(), None);
        let r = crate::content::modpack::import_file(&c, &paths, &pack).await.unwrap();
        let new = r.instance;
        assert_ne!(new.id, inst.id);
        assert_eq!(new.name, "Round Trip");
        assert_eq!(new.minecraft, "1.21.4");
        assert_eq!(new.loader.kind, LoaderKind::Fabric);
        assert_eq!(new.loader.version.as_deref(), Some("0.16.14"));
        let g2 = new.game_dir(&paths);
        assert_eq!(std::fs::read(g2.join("mods/sodium.jar")).unwrap(), jar);
        assert_eq!(std::fs::read(g2.join("mods/mine.jar")).unwrap(), b"my own mod");
        assert_eq!(std::fs::read(g2.join("config/sodium.json")).unwrap(), b"{\"quality\":1}");
        assert_eq!(std::fs::read(g2.join("options.txt")).unwrap(), b"fov:90");
        assert!(g2.join("resourcepacks/Folder Pack/pack.mcmeta").exists());
        assert!(g2.join("datapacks/My DP/pack.mcmeta").exists());
        assert_eq!(std::fs::read(g2.join("datapacks/dp.zip")).unwrap(), b"zip");
        assert!(!g2.join("saves").exists());
        let m = Manifest::load(&paths, &new);
        assert_eq!(m.items.len(), 1);
        assert_eq!(m.items[0].path, "mods/sodium.jar");
        // The imported mod is tracked, so the local list only has the person's own files.
        let local: Vec<String> = m.local_files(&paths, &new).into_iter().map(|l| l.path).collect();
        assert_eq!(local, ["datapacks/dp.zip", "resourcepacks/Folder Pack", "mods/mine.jar", "datapacks/My DP"]);
        // The import recorded what came from the pack, for pack updates.
        let rec = crate::content::modpack::PackRecord::load(&paths, &new).unwrap();
        assert_eq!(rec.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["mods/sodium.jar"]);
        assert!(rec.overrides.iter().any(|f| f.path == "datapacks/My DP/pack.mcmeta"));
        assert!(rec.overrides.iter().any(|f| f.path == "config/sodium.json"));
    }
}
