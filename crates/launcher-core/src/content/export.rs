//! Export an instance as a Modrinth `.mrpack`.
//!
//! Content the launcher installed goes into `modrinth.index.json` as
//! downloads; config files and the person's own (local) mods go into
//! `overrides/`. CurseForge files whose authors block third-party downloads
//! are left out of the pack and reported back, never bundled.
//!
//! What to include is remembered per instance in
//! `instances/<id>/.perfectlauncher/export.json`, outside the game directory,
//! so it can never end up in a pack itself.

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
    "natives", "debug", "downloads", ".perfectlauncher", "usercache.json", "usernamecache.json", "realms_persistence.json",
    "command_history.txt", "launcher_profiles.json",
];
/// Top-level entries ticked by default: the usual modpack configuration.
const DEFAULT_ON: &[&str] = &["config", "defaultconfigs", "kubejs", "scripts", "global_packs", "openloader", "paxi"];

/// A config or other override file that can go into the pack.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportFile { pub path: String, pub size: u64, pub selected: bool }

/// A file the launcher didn't install, included unless the person opts it out.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportLocal { pub name: String, pub kind: Kind, pub path: String, pub selected: bool }

/// What the export dialog shows: every candidate, ticked per the saved choices.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportOptions {
    pub name: String,
    pub version: String,
    pub files: Vec<ExportFile>,
    pub local: Vec<ExportLocal>,
}

/// What the person picked in the dialog.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportSelection {
    pub name: String,
    pub version: String,
    /// Selected override files (game-dir relative).
    pub files: Vec<String>,
    /// Selected local files and folders (game-dir relative).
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
    out.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    out
}

pub fn options(paths: &Paths, inst: &Instance) -> ExportOptions {
    let prefs = Prefs::load(paths, inst);
    let excluded: HashSet<&str> = prefs.excluded.iter().map(String::as_str).collect();
    let included: HashSet<&str> = prefs.included.iter().map(String::as_str).collect();
    let pick = |p: &str, def: bool| if def { !excluded.contains(p) } else { included.contains(p) };
    let game = inst.game_dir(paths);
    let files = override_candidates(&game).into_iter()
        .map(|(path, size)| ExportFile { selected: pick(&path, default_on(&path)), path, size }).collect();
    let local = Manifest::load(paths, inst).local_files(paths, inst).into_iter()
        .map(|LocalFile { name, kind, path }| ExportLocal { selected: pick(&path, true), name, kind, path }).collect();
    ExportOptions { name: inst.name.clone(), version: prefs.version.unwrap_or_else(|| "1.0.0".into()), files, local }
}

/// Remember the selection as differences from the defaults. Choices about
/// files that no longer exist are kept, in case they come back.
fn remember(paths: &Paths, inst: &Instance, sel: &ExportSelection) -> Result<()> {
    let opts = options(paths, inst);
    let mut prefs = Prefs::load(paths, inst);
    let files: HashSet<&str> = sel.files.iter().map(String::as_str).collect();
    let local: HashSet<&str> = sel.local.iter().map(String::as_str).collect();
    let mut candidates: Vec<(&str, bool, bool)> = opts.files.iter().map(|f| (f.path.as_str(), default_on(&f.path), files.contains(f.path.as_str()))).collect();
    candidates.extend(opts.local.iter().map(|l| (l.path.as_str(), true, local.contains(l.path.as_str()))));
    let present: HashSet<&str> = candidates.iter().map(|c| c.0).collect();
    prefs.excluded.retain(|p| !present.contains(p.as_str()));
    prefs.included.retain(|p| !present.contains(p.as_str()));
    for (p, def, on) in candidates {
        if def && !on { prefs.excluded.push(p.to_string()); }
        if !def && on { prefs.included.push(p.to_string()); }
    }
    prefs.excluded.sort();
    prefs.included.sort();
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
        let resp = http.client.post(url).json(&serde_json::json!({ "hashes": chunk, "algorithm": "sha1" }))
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

/// The pack's index entries for installed content, the installed files that
/// must go into overrides instead (Modrinth doesn't know them), and what was
/// left out.
async fn plan(c: &Content, paths: &Paths, inst: &Instance) -> Result<(Vec<PackFile>, Vec<String>, Vec<Skipped>)> {
    let game = inst.game_dir(paths);
    let manifest = Manifest::load(paths, inst);
    struct Item { path: String, title: String, kind: Kind, source: Source, version_id: String, sha1: String, sha512: String, size: u64 }
    let mut items = vec![];
    for i in &manifest.items {
        if !safe_rel(&i.path) { continue; }
        let Ok((sha1, sha512, size)) = hashes(&game.join(&i.path)) else { continue }; // removed by hand
        items.push(Item { path: i.path.clone(), title: i.title.clone(), kind: i.kind, source: i.source, version_id: i.version_id.clone(), sha1, sha512, size });
    }
    let sha1s: Vec<String> = items.iter().map(|i| i.sha1.clone()).collect();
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

    let mut files = vec![];
    let mut overrides = vec![];
    let mut skipped = vec![];
    for i in items {
        if let Some(url) = known.get(&i.sha1) {
            files.push(pack_file(&i.path, i.kind, i.sha1, i.sha512, i.size, url.clone()));
            continue;
        }
        match i.source {
            // Not on Modrinth under this hash (e.g. an unidentified modpack file): ship the file itself.
            Source::Modrinth => overrides.push(i.path),
            Source::CurseForge => {
                let page = format!("https://www.curseforge.com/projects/{}", manifest.items.iter().find(|m| m.path == i.path).map(|m| m.project_id.as_str()).unwrap_or(""));
                match cf_urls.get(&i.version_id) {
                    Some(Some(url)) => files.push(pack_file(&i.path, i.kind, i.sha1, i.sha512, i.size, url.clone())),
                    Some(None) => skipped.push(Skipped { title: i.title, reason: "The author only allows downloads from CurseForge's website".into(), url: Some(page) }),
                    None => skipped.push(Skipped {
                        title: i.title,
                        reason: cf_problem.clone().unwrap_or_else(|| "CurseForge doesn't list this file any more".into()),
                        url: Some(page),
                    }),
                }
            }
        }
    }
    Ok((files, overrides, skipped))
}

/// Perfect Launcher's own metadata at the root of a pack (outside `overrides/`,
/// so it never lands in the game folder and other launchers ignore it).
pub const META_FILE: &str = "perfectlauncher.json";
/// The instance's picture icon in a pack, next to [`META_FILE`].
pub const META_PICTURE: &str = "perfectlauncher-icon.png";

/// What [`META_FILE`] says about the instance's icon.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PackMeta {
    pub version: u32,
    /// The icon shown: "symbol", "picture" or "default" (the loader badge).
    pub icon: String,
    /// The last symbol icon ("symbol:…"), shown or not.
    pub symbol: Option<String>,
    /// [`META_PICTURE`] when the instance has a picture icon, shown or not.
    pub picture: Option<String>,
}

/// The root files that carry an instance's icon: [`META_FILE`], the picture
/// as [`META_PICTURE`], and `icon.png` for other launchers (the picture, or
/// `symbol_png` — the symbol icon rendered by the UI — when a symbol is shown).
pub fn icon_files(paths: &Paths, inst: &Instance, symbol_png: Option<&[u8]>) -> Vec<(String, Vec<u8>)> {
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
    let meta = PackMeta { version: 1, icon: shown.into(), symbol, picture: picture.as_ref().map(|_| META_PICTURE.to_string()) };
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
    remember(paths, inst, sel)?;
    let deps = dependencies(inst)?;
    let (files, mut overrides, skipped) = plan(c, paths, inst).await?;
    // Only paths that are still offered, so a crafted selection can't pull in saves or the launcher's files.
    let opts = options(paths, inst);
    let allowed: HashSet<&str> = opts.files.iter().map(|f| f.path.as_str()).chain(opts.local.iter().map(|l| l.path.as_str())).collect();
    overrides.extend(sel.files.iter().chain(sel.local.iter()).filter(|p| allowed.contains(p.as_str())).cloned());
    let name = if sel.name.trim().is_empty() { inst.name.clone() } else { sel.name.trim().to_string() };
    let version = if sel.version.trim().is_empty() { "1.0.0".to_string() } else { sel.version.trim().to_string() };
    let index = PackIndex { format_version: 1, game: "minecraft".into(), version_id: version, name, files, dependencies: deps };
    let size = write_mrpack(dest, &index, &inst.game_dir(paths), &overrides, &icon_files(paths, inst, symbol_png))?;
    Ok(Exported { path: dest.display().to_string(), size, skipped })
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
        let o = options(&paths, &inst);
        let files: Vec<(&str, bool)> = o.files.iter().map(|f| (f.path.as_str(), f.selected)).collect();
        assert_eq!(files, [("config/a.toml", true), ("config/sub/b.json", true), ("options.txt", false)]);
        assert_eq!(o.local.len(), 1);
        assert!(o.local[0].selected);

        // Exclude the local mod and a config, include options.txt.
        let sel = ExportSelection { name: "Pack".into(), version: "2.0".into(), files: vec!["config/sub/b.json".into(), "options.txt".into()], local: vec![] };
        remember(&paths, &inst, &sel).unwrap();
        assert!(paths.instance_dir(&inst.id).join(".perfectlauncher/export.json").exists());
        put(&game, "mods/new.jar", b"y");
        let o = options(&paths, &inst);
        assert_eq!(o.version, "2.0");
        let files: Vec<(&str, bool)> = o.files.iter().map(|f| (f.path.as_str(), f.selected)).collect();
        assert_eq!(files, [("config/a.toml", false), ("config/sub/b.json", true), ("options.txt", true)]);
        let local: Vec<(&str, bool)> = o.local.iter().map(|l| (l.path.as_str(), l.selected)).collect();
        // A local mod added later defaults to included.
        assert_eq!(local, [("mods/mine.jar", false), ("mods/new.jar", true)]);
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
            title: "Sodium".into(), kind: Kind::Mod, path: "mods/sodium.jar".into(), dependency: false, locked: false, icon: None, requires: vec![],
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
        assert!(!options(&paths, &inst).files.iter().any(|f| f.path.starts_with("datapacks/")), "data packs are offered as local items, not config");
        let mut overrides = vec!["config/sodium.json".to_string(), "options.txt".into()];
        overrides.extend(local);
        write_mrpack(&pack, &index, &game, &overrides, &[]).unwrap();

        let c = Content { http: Http::new(), curseforge_key: None };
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
