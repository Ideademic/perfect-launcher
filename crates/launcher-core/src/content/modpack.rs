//! Modpacks: import Modrinth `.mrpack` and CurseForge modpack zips, and update
//! an instance to another version of its pack.
//!
//! An import records what the pack put where in
//! `instances/<id>/.perfectlauncher/pack.json` (outside the game dir, so it's
//! never exported): the pack's content files and every override file with its
//! SHA-1 as written. An update uses that to tell the pack's files from the
//! person's own, and to see which config files they changed.

use super::{curseforge, is_disabled, modrinth, Content, FileRef, Installed, Kind, Manifest, Source};
use crate::download::{download_all, Job};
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

/// A pack version on a platform.
#[derive(Debug, Clone)]
pub struct Origin { pub source: Source, pub project: String, pub version_id: String, pub version_name: String }

impl Origin {
    /// `Instance::source`: "modrinth:<project>:<version>" or "curseforge:<project>:<file>".
    fn tag(&self) -> String { format!("{}:{}:{}", site_slug(self.source), self.project, self.version_id) }
}

fn site_slug(s: Source) -> &'static str { match s { Source::Modrinth => "modrinth", Source::CurseForge => "curseforge" } }

/// Read `Instance::source`: (platform, project, version if recorded).
pub fn parse_source(s: &str) -> Option<(Source, String, Option<String>)> {
    let mut it = s.splitn(3, ':');
    let source = match it.next()? { "modrinth" => Source::Modrinth, "curseforge" => Source::CurseForge, _ => return None };
    let project = it.next().filter(|p| !p.is_empty())?.to_string();
    let version = it.next().filter(|v| !v.is_empty()).map(String::from);
    Some((source, project, version))
}

// ---------- reading a pack ----------

struct PackFile { path: String, url: Option<String>, sha1: Option<String>, size: Option<u64>, page: String, item: Installed }
struct Override { path: String, index: usize, sha1: String }
struct Parsed {
    name: String,
    minecraft: String,
    loader: Loader,
    files_source: Source,
    files: Vec<PackFile>,
    overrides: Vec<Override>,
}

impl Parsed {
    fn entries(&self) -> Vec<PackEntry> {
        self.files.iter().map(|f| PackEntry {
            path: f.path.clone(), sha1: f.sha1.clone(), project: Some(f.item.project_id.clone()).filter(|p| !p.is_empty()),
        }).collect()
    }
    fn override_entries(&self) -> Vec<PackEntry> {
        self.overrides.iter().map(|o| PackEntry { path: o.path.clone(), sha1: Some(o.sha1.clone()), project: None }).collect()
    }
    fn record(&self, origin: Option<&Origin>) -> PackRecord {
        PackRecord {
            source: origin.map(|o| o.source), project: origin.map(|o| o.project.clone()),
            version_id: origin.map(|o| o.version_id.clone()), version_name: origin.map(|o| o.version_name.clone()),
            files_source: self.files_source, files: self.entries(), overrides: self.override_entries(),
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
        dependency: false, locked: false, icon: None, requires: vec![],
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

    let mut files = vec![];
    for f in &index.files {
        if f.env.as_ref().and_then(|e| e.client.as_deref()) == Some("unsupported") { continue; }
        if !safe_rel(&f.path) { continue; }
        let Some(url) = f.downloads.first() else { continue };
        files.push(PackFile {
            path: f.path.clone(), url: Some(url.clone()), sha1: f.hashes.get("sha1").map(|h| h.to_lowercase()), size: f.file_size,
            page: String::new(), item: blank_item(Source::Modrinth, &f.path),
        });
    }
    // Tie the pack's files to their Modrinth projects (best effort), so they
    // can be updated and recognised across pack versions.
    let hashes: Vec<String> = files.iter().filter_map(|f| f.sha1.clone()).collect();
    if let Ok(known) = modrinth::identify(&c.http, &hashes).await {
        let mut seen = HashSet::new();
        for f in &mut files {
            let Some(k) = f.sha1.as_ref().and_then(|h| known.get(h)) else { continue };
            // A pack can list the same project twice; keep one entry per project.
            if !seen.insert(k.project_id.clone()) { continue; }
            let i = &mut f.item;
            (i.project_id, i.version_id, i.version_name, i.requires) = (k.project_id.clone(), k.version_id.clone(), k.version_name.clone(), k.requires.clone());
            if !k.title.is_empty() { i.title = k.title.clone(); }
        }
    }
    let overrides = list_overrides(z, &["overrides", "client-overrides"], file)?;
    Ok(Parsed { name: index.name, minecraft, loader, files_source: Source::Modrinth, files, overrides })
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
                locked: false, icon: None, requires: f.required_deps.clone() },
            path, url: f.url, sha1: f.sha1.map(|h| h.to_lowercase()), size: f.size, page: f.page,
        }
    }).collect();
    let overrides = list_overrides(z, &[m.overrides.as_deref().unwrap_or("overrides")], file)?;
    Ok(Parsed { name: m.name, minecraft: m.minecraft.version, loader, files_source: Source::CurseForge, files, overrides })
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

/// CurseForge's CDN wants the API key on downloads too.
fn pack_job(c: &Content, f: &PackFile, url: &str, dest: PathBuf) -> Job {
    let mut j = Job::new(url, dest).sha1(f.sha1.clone()).size(f.size);
    if f.item.source == Source::CurseForge && url.contains("forgecdn.net") {
        if let Some(k) = &c.curseforge_key { j.headers.push(("x-api-key".into(), k.clone())); }
    }
    j
}

fn file_name(path: &str) -> String { path.rsplit('/').next().unwrap_or(path).to_string() }

// ---------- import ----------

async fn import_parsed(c: &Content, paths: &Paths, p: Parsed, mut z: Zip, file: &Path, origin: Option<&Origin>) -> Result<Imported> {
    let mut inst = Instance::new(paths, &p.name, &p.minecraft, p.loader.clone());
    inst.source = origin.map(Origin::tag);
    // Saving first claims the id; a failure below removes the half-made instance again.
    inst.save(paths)?;
    // A pack exported by Perfect Launcher brings its icon (packs from the sites keep the loader badge).
    if origin.is_none() && restore_icon(&mut z, paths, &mut inst) { inst.save(paths)?; }
    let r = async {
        let game = inst.game_dir(paths);
        let mut jobs = vec![];
        let mut manual = vec![];
        let mut manifest = Manifest::default();
        for f in &p.files {
            match &f.url {
                Some(url) => jobs.push(pack_job(c, f, url, game.join(&f.path))),
                None => manual.push((file_name(&f.path), f.page.clone())),
            }
            manifest.items.push(f.item.clone());
        }
        download_all(&c.http, jobs, 12, None).await?;
        for o in &p.overrides { write_override(&mut z, o, &game, file)?; }
        manifest.save(paths, &inst)?;
        p.record(origin).save(paths, &inst)?;
        Ok(manual)
    }.await;
    match r {
        Ok(manual) => Ok(Imported { instance: inst, manual }),
        Err(err) => {
            let _ = std::fs::remove_dir_all(paths.instance_dir(&inst.id));
            Err(err)
        }
    }
}

/// Set `inst`'s icons from a pack's root. Perfect Launcher's metadata
/// (`perfectlauncher.json`, with the picture beside it) is the only source
/// when it's there: the root `icon.png` may just be a rendered symbol for other
/// launchers. Without it, the first of `icon.png`, `overrides/icon.png`,
/// `client-overrides/icon.png` becomes a picture (what Modrinth App reads).
/// Returns whether anything changed.
fn restore_icon(z: &mut Zip, paths: &Paths, inst: &mut Instance) -> bool {
    use super::export::{PackMeta, META_FILE};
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
    download_all(&c.http, vec![c.job(&url, dest.clone(), f)], 1, None).await?;
    Ok(dest)
}

/// Install the newest version of a modpack from either site.
pub async fn install_from(c: &Content, paths: &Paths, source: Source, project: &str) -> Result<Imported> {
    install_version_from(c, paths, source, project, None).await
}

/// Install a specific version of a modpack (the newest when None).
pub async fn install_version_from(c: &Content, paths: &Paths, source: Source, project: &str, version: Option<&str>) -> Result<Imported> {
    let f = match version {
        Some(v) => c.version_file(source, project, v).await?,
        None => c.versions(source, project, None, Kind::Modpack).await?.into_iter().next()
            .ok_or_else(|| Error::Other("This modpack has no downloadable versions.".into()))?,
    };
    let dest = download_pack(c, paths, &f).await?;
    let origin = Origin { source, project: project.to_string(), version_id: f.version_id.clone(), version_name: f.version_name.clone() };
    let r = async {
        let (p, z) = parse(c, &dest).await?;
        import_parsed(c, paths, p, z, &dest, Some(&origin)).await
    }.await;
    let _ = std::fs::remove_file(&dest);
    r
}

/// Import a pack file the user picked, detecting the format.
pub async fn import_file(c: &Content, paths: &Paths, file: &Path) -> Result<Imported> {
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

async fn project_meta(c: &Content, source: Source, project: &str) -> Result<(String, Option<String>, String)> {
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

async fn pack_versions(c: &Content, source: Source, project: &str) -> Result<Vec<FileRef>> {
    let mut v = c.versions(source, project, None, Kind::Modpack).await?;
    super::sort_newest_first(&mut v);
    Ok(v)
}

/// The pack of a modpack instance and its newest fitting version; None when
/// the instance isn't from a pack on Modrinth or CurseForge.
pub async fn pack_status(c: &Content, paths: &Paths, inst: &Instance) -> Result<Option<PackStatus>> {
    let Some((source, project, current_id)) = inst.source.as_deref().and_then(parse_source) else { return Ok(None) };
    let record = PackRecord::load(paths, inst);
    let (meta, versions) = futures::join!(project_meta(c, source, &project), pack_versions(c, source, &project));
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
pub(crate) struct NewFile { pub path: String, pub sha1: Option<String>, pub project: Option<String> }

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
pub(crate) fn plan_files(old: &[PackEntry], new: &[NewFile], manifest: &Manifest, source: Source, disk: &dyn Fn(&str) -> Option<String>) -> FilePlan {
    // The installed item for a pack path: at that path (maybe disabled), else the same project.
    let find = |path: &str, project: Option<&str>| -> Option<&Installed> {
        let off = format!("{path}.disabled");
        manifest.items.iter().find(|i| i.path == path || i.path == off).or_else(|| {
            let p = project.filter(|p| !p.is_empty())?;
            manifest.items.iter().find(|i| i.source == source && i.project_id == p && i.kind == Kind::of_path(path))
        })
    };
    let mut plan = FilePlan::default();
    let mut keep: HashSet<String> = HashSet::new();
    let lock = |plan: &mut FilePlan, keep: &mut HashSet<String>, i: &Installed| {
        if !plan.locked.contains(&i.title) { plan.locked.push(i.title.clone()); }
        keep.insert(i.path.clone());
    };
    for (n, f) in new.iter().enumerate() {
        let item = find(&f.path, f.project.as_deref());
        if let Some(i) = item.filter(|i| i.locked) { lock(&mut plan, &mut keep, i); continue; }
        let off = format!("{}.disabled", f.path);
        let disabled = match item {
            Some(i) => is_disabled(&i.path),
            None => disk(&f.path).is_none() && disk(&off).is_some(),
        };
        let dest = if disabled { off } else { f.path.clone() };
        let same = matches!((disk(&dest), &f.sha1), (Some(a), Some(b)) if a.eq_ignore_ascii_case(b));
        if same { plan.unchanged.push((n, dest.clone())); } else { plan.download.push((n, dest.clone())); }
        if let Some(i) = item { if i.path != dest { plan.delete.push(i.path.clone()); } }
        keep.insert(dest);
    }
    let new_paths: HashSet<&str> = new.iter().map(|f| f.path.as_str()).collect();
    let new_projects: HashSet<&str> = new.iter().filter_map(|f| f.project.as_deref()).filter(|p| !p.is_empty()).collect();
    for o in old {
        if new_paths.contains(o.path.as_str()) || o.project.as_deref().is_some_and(|p| new_projects.contains(p)) { continue; }
        let item = find(&o.path, o.project.as_deref());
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
async fn rebuild_record(c: &Content, paths: &Paths, source: Source, project: &str, version: &str) -> Result<(Vec<PackEntry>, Vec<PackEntry>)> {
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
    let versions = pack_versions(c, source, &project).await?;
    let target = match version {
        Some(v) => match versions.iter().find(|f| f.version_id == v) { Some(f) => f.clone(), None => c.version_file(source, &project, v).await? },
        None => newest_compatible(&versions, inst, current_id.as_deref()).cloned()
            .ok_or_else(|| Error::Other("This pack is already up to date.".into()))?,
    };
    let record = PackRecord::load(paths, inst);
    let from = record.as_ref().and_then(|r| r.version_name.clone())
        .or_else(|| current_id.as_ref().and_then(|id| versions.iter().find(|v| &v.version_id == id).map(|v| v.version_name.clone())))
        .unwrap_or_else(|| "an unknown version".into());

    let zip = download_pack(c, paths, &target).await?;
    let r = apply_update(c, paths, inst, &zip, record, source, &project, current_id.as_deref(), &target, from).await;
    let _ = std::fs::remove_file(&zip);
    r
}

#[allow(clippy::too_many_arguments)]
async fn apply_update(c: &Content, paths: &Paths, inst: &Instance, zip: &Path, record: Option<PackRecord>, source: Source, project: &str,
                      current_id: Option<&str>, target: &FileRef, from: String) -> Result<PackUpdated> {
    let (p, mut z) = parse(c, zip).await?;
    let mut notes = vec![];
    let manifest = Manifest::load(paths, inst);
    let new: Vec<NewFile> = p.files.iter().map(|f| NewFile {
        path: f.path.clone(), sha1: f.sha1.clone(), project: Some(f.item.project_id.clone()).filter(|p| !p.is_empty()),
    }).collect();

    let (old_files, old_overrides) = match record {
        Some(r) => (r.files, Some(r.overrides)),
        None => {
            let rebuilt = match current_id { Some(v) => rebuild_record(c, paths, source, project, v).await.ok(), None => None };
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
                        .map(|i| PackEntry { path: i.path.trim_end_matches(".disabled").to_string(), sha1: None, project: Some(i.project_id.clone()).filter(|p| !p.is_empty()) })
                        .collect();
                    (files, None)
                }
            }
        }
    };

    let game = inst.game_dir(paths);
    let disk = |rel: &str| disk_sha1(&game, rel);
    let plan = plan_files(&old_files, &new, &manifest, p.files_source, &disk);
    let new_overrides = p.override_entries();
    let oplan = plan_overrides(old_overrides.as_deref(), &new_overrides, &disk);

    // New files first: if a download fails, nothing has been removed yet. A
    // changed file at the same path downloads beside it and replaces it after.
    let staging = paths.instance_dir(&inst.id).join(".perfectlauncher").join("staging")
        .join(format!("pack-{}", chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()));
    let mut jobs = vec![];
    let mut swaps = vec![];
    let mut manual = vec![];
    for (n, dest) in &plan.download {
        let f = &p.files[*n];
        match &f.url {
            Some(url) => {
                if std::fs::symlink_metadata(game.join(dest)).is_ok() {
                    let tmp = staging.join(format!("{}-{}", swaps.len(), file_name(dest)));
                    jobs.push(pack_job(c, f, url, tmp.clone()));
                    swaps.push((tmp, dest.clone()));
                } else {
                    jobs.push(pack_job(c, f, url, game.join(dest)));
                }
            }
            None => manual.push((file_name(&f.path), f.page.clone())),
        }
    }
    if let Err(err) = download_all(&c.http, jobs, 12, None).await {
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
        .map(|i| ((i.source, i.project_id.clone()), i.icon.clone())).collect();
    let gone: HashSet<&str> = plan.delete.iter().map(String::as_str).collect();
    m.items.retain(|i| !gone.contains(i.path.as_str()));
    for (n, dest) in &plan.download {
        let mut item = p.files[*n].item.clone();
        item.path = dest.clone();
        item.icon = icons.get(&(item.source, item.project_id.clone())).cloned().flatten();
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
    m.save(paths, inst)?;

    let mut updated = inst.clone();
    if updated.minecraft != p.minecraft {
        notes.push(format!("Minecraft changes from {} to {}. Worlds opened in a newer version can't go back, so back them up before playing.", updated.minecraft, p.minecraft));
    }
    let origin = Origin { source, project: project.to_string(), version_id: target.version_id.clone(), version_name: target.version_name.clone() };
    updated.source = Some(origin.tag());
    updated.minecraft = p.minecraft.clone();
    updated.loader = p.loader.clone();
    updated.save(paths)?;
    p.record(Some(&origin)).save(paths, &updated)?;

    Ok(PackUpdated {
        instance: updated, from, to: target.version_name.clone(), changed: plan.download.len(),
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
        PackEntry { path: path.into(), sha1: Some(sha1.into()), project: Some(project.into()).filter(|p: &String| !p.is_empty()) }
    }
    fn nf(path: &str, sha1: &str, project: &str) -> NewFile {
        NewFile { path: path.into(), sha1: Some(sha1.into()), project: Some(project.into()).filter(|p: &String| !p.is_empty()) }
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
        let plan = plan_files(&old, &new, &manifest, Source::Modrinth, &disk);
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
        let plan = plan_files(&old, &[], &manifest, Source::Modrinth, &disk_of(&[("mods/a.jar", "a")]));
        assert!(plan.delete.is_empty());
        assert_eq!(plan.locked, ["A"]);
    }

    #[test]
    fn pack_files_user_updated_mod_is_replaced_by_pack_version() {
        // The person updated a pack mod in the launcher (new path, not in the record).
        let old = [entry("mods/x-1.jar", "x1", "x")];
        let manifest = Manifest { items: vec![item("mods/x-3.jar", "x", false)] };
        let disk = disk_of(&[("mods/x-3.jar", "x3")]);
        let plan = plan_files(&old, &[nf("mods/x-2.jar", "x2", "x")], &manifest, Source::Modrinth, &disk);
        assert_eq!(plan.download, [(0, "mods/x-2.jar".to_string())]);
        assert_eq!(plan.delete, ["mods/x-3.jar"]);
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

        let c = Content { http: crate::http::Http::new(), curseforge_key: None };
        let mut inst = import_file(&c, &paths, &v1).await.unwrap().instance;
        inst.source = Some("modrinth:proj:v1".into());
        inst.save(&paths).unwrap();
        let game = inst.game_dir(&paths);
        // The person edits a config, disables a pack mod and adds their own.
        std::fs::write(game.join("config/y.toml"), b"mine").unwrap();
        Manifest::set_enabled(&paths, &inst, "mods/b.jar", false).unwrap();
        std::fs::write(game.join("mods/own.jar"), b"own").unwrap();

        let target = FileRef { source: Source::Modrinth, project_id: "proj".into(), version_id: "v2".into(), version_name: "2.0".into(),
            filename: "v2.mrpack".into(), url: None, sha1: None, size: None, required_deps: vec![], page: String::new(),
            published: String::new(), game_versions: vec![], loaders: vec![] };
        let r = apply_update(&c, &paths, &inst, &v2, PackRecord::load(&paths, &inst), Source::Modrinth, "proj", Some("v1"), &target, "1.0".into())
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
    }

    #[tokio::test]
    async fn failed_downloads_leave_things_as_they_were() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path().join("data"));
        let base = serve(HashMap::from([("a1".to_string(), b"a one".to_vec()), ("b1".into(), b"b one".to_vec())]));
        // "missing" isn't served, so its checksum fails.
        let broken = make_pack(dir.path(), "broken", "1.21.1", &base, &[("mods/a.jar", "a1", b"a one"), ("mods/m.jar", "missing", b"m")], &[]);
        let c = Content { http: crate::http::Http::new(), curseforge_key: None };
        assert!(import_file(&c, &paths, &broken).await.is_err());
        assert!(Instance::list(&paths).is_empty(), "a failed import leaves no half instance");

        let v1 = make_pack(dir.path(), "v1", "1.21.1", &base, &[("mods/b.jar", "b1", b"b one")], &[]);
        let inst = import_file(&c, &paths, &v1).await.unwrap().instance;
        // v2 changes b.jar (same path) to a file that can't be downloaded.
        let v2 = make_pack(dir.path(), "v2", "1.21.1", &base, &[("mods/b.jar", "missing", b"b two")], &[]);
        let target = FileRef { source: Source::Modrinth, project_id: "proj".into(), version_id: "v2".into(), version_name: "2.0".into(),
            filename: "v2.mrpack".into(), url: None, sha1: None, size: None, required_deps: vec![], page: String::new(),
            published: String::new(), game_versions: vec![], loaders: vec![] };
        let r = apply_update(&c, &paths, &inst, &v2, PackRecord::load(&paths, &inst), Source::Modrinth, "proj", None, &target, "1.0".into()).await;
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
        let c = Content { http: crate::http::Http::new(), curseforge_key: None };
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
        let c = Content { http: crate::http::Http::new(), curseforge_key: None };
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
            game_versions: vec![], loaders: loaders.iter().map(|s| s.to_string()).collect() };
        let vs = [f("4", &["neoforge"]), f("3", &["forge"]), f("2", &["forge"]), f("1", &[])];
        assert_eq!(newest_compatible(&vs, &inst, Some("2")).map(|f| f.version_id.as_str()), Some("3"));
        assert!(newest_compatible(&vs, &inst, Some("3")).is_none());
        assert_eq!(newest_compatible(&vs, &inst, None).map(|f| f.version_id.as_str()), Some("3"));
    }
}
