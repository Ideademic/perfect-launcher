//! Horizon's mod registry: the "Horizon Mods" source. Its `index.json`
//! (docs/modding/src/reference/registry-index.md) lists every project with its
//! versions, pinned by SHA-256. It's read as Horizon's signed `dist/registry.json`
//! pins it (an object on dl.playhorizon.dev checked by size and SHA-256), or from
//! GitHub Pages when the signed list can't be had, and kept in `cache/horizon/`.
//! Searching, filtering and paging run on that copy.
//!
//! Installing follows docs/api/content.md, "Before installing a file": the address
//! has the index's shape, size ≤ 64 MiB and equal to the entry's, the SHA-256
//! matches, a project with a minisign `key` has a valid signature by it, nothing
//! revoked is installed, and the file's own manifest matches the entry.

use super::dist::{self, Kind as ListKind};
use crate::content::{FileRef, Hit, Kind, Platform, ProjectInfo, SearchQuery, Sort, Source};
use crate::http::Http;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;

pub const PAGES_INDEX: &str = "https://horizon-rust.github.io/horizon-mods/index.json";
pub const SITE: &str = "https://playhorizon.dev/mods";
/// The largest file the registry may list.
pub const MAX_FILE: u64 = 64 << 20;
/// The largest index read.
const MAX_INDEX: usize = 32 << 20;
/// A copy older than this is read again before use.
const STALE_MINUTES: i64 = 30;
/// The index schema this launcher reads.
pub const SCHEMA: u32 = 1;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Index {
    pub schema: u32,
    #[serde(default)]
    pub generated: String,
    #[serde(default)]
    pub projects: Vec<Project>,
    #[serde(default)]
    pub revoked: Vec<Revoked>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub kind: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub icon: Option<String>,
    /// The author's minisign public key: every version must be signed with it.
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub stars: u64,
    #[serde(default)]
    pub updated: String,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub screenshots: Vec<String>,
    #[serde(default)]
    pub versions: Vec<Version>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Version {
    pub version: String,
    #[serde(default)]
    pub published: String,
    #[serde(default)]
    pub changelog: String,
    /// A mod's API line ("0.2"); a native mod's "native-1/<horizon>/<mixins>"; a modpack's format.
    #[serde(default)]
    pub api: String,
    #[serde(default)]
    pub game: String,
    pub file: RFile,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RFile {
    pub name: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
    #[serde(default)]
    pub signature: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Revoked {
    pub id: String,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub reason: String,
}

/// The copy kept in `cache/horizon/index.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Cached {
    pub index: Index,
    #[serde(default)]
    pub checked: Option<chrono::DateTime<chrono::Utc>>,
    /// "signed" (dl.playhorizon.dev, pinned by Horizon's signed list) or "pages" (GitHub Pages).
    #[serde(default)]
    pub origin: String,
    #[serde(default)]
    pub etag: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

/// What a Horizon build loads (`content` in `horizon-client --launch-api`).
#[derive(Debug, Clone, PartialEq)]
pub struct Support { pub mod_api: Vec<String>, pub shader_api: Vec<String>, pub native: bool }

impl Default for Support {
    fn default() -> Self { Support { mod_api: vec!["0.2".into()], shader_api: vec!["0.2".into()], native: true } }
}

impl Support {
    pub fn from_api(api: &serde_json::Value) -> Self {
        let list = |p: &str| api.pointer(p).and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect::<Vec<_>>());
        let d = Support::default();
        Support {
            mod_api: list("/content/mod/api").unwrap_or(d.mod_api),
            shader_api: list("/content/shader/api").unwrap_or(d.shader_api),
            native: api.pointer("/content/native_mod/rebuild").and_then(|v| v.as_bool()).unwrap_or(true),
        }
    }
}

/// Our content kind of a registry kind; None for kinds this launcher doesn't offer.
pub fn kind_of(k: &str) -> Option<Kind> {
    Some(match k {
        "mod" | "native-mod" => Kind::Mod,
        "modpack" => Kind::Modpack,
        "resourcepack" => Kind::ResourcePack,
        "shader" | "shaderpack" => Kind::Shader,
        "datapack" => Kind::DataPack,
        _ => return None,
    })
}

/// A native mod's pinned Horizon and horizon-mixins commits, from its `api` ("native-1/<horizon>/<mixins>").
pub fn native_pins(api: &str) -> Option<(String, String)> {
    let mut p = api.strip_prefix("native-1/")?.split('/');
    let (h, m) = (p.next()?, p.next()?);
    let ok = |c: &str| c.len() == 40 && c.chars().all(|x| x.is_ascii_hexdigit());
    (ok(h) && ok(m)).then(|| (h.to_string(), m.to_string()))
}

/// Whether `url` has a shape the index may name (registry-index.md, `file`): the registry's
/// releases (on dl.playhorizon.dev or GitHub), or a release asset of the project's own repository.
pub fn allowed_url(url: &str, project: &str, version: &str, name: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    if rest.contains(['?', '#', '\\']) || rest.contains("..") { return false; }
    let parts: Vec<&str> = rest.split('/').collect();
    let file_ok = parts.last() == Some(&name) && !name.is_empty();
    let release = format!("{project}-{version}");
    match parts.as_slice() {
        ["dl.playhorizon.dev", "mods", "releases", tag, _] => file_ok && *tag == release,
        ["github.com", "horizon-rust", "horizon-mods", "releases", "download", tag, _] => file_ok && *tag == release,
        ["github.com", owner, repo, "releases", "download", tag, _] => file_ok && !owner.is_empty() && !repo.is_empty() && !tag.is_empty(),
        _ => false,
    }
}

impl Index {
    pub fn project(&self, id: &str) -> Option<&Project> { self.projects.iter().find(|p| p.id == id) }

    /// Why a file of project `id` with this SHA-256 was taken down, if it was.
    pub fn revoked_reason(&self, id: &str, sha256: Option<&str>) -> Option<&str> {
        self.revoked.iter().find(|r| r.id == id && r.sha256.as_deref().is_none_or(|h| Some(h) == sha256.map(|s| s.to_ascii_lowercase()).as_deref()))
            .map(|r| r.reason.as_str())
    }

    fn version_usable(&self, p: &Project, v: &Version, support: &Support) -> bool {
        if self.revoked_reason(&p.id, Some(&v.file.sha256)).is_some() { return false; }
        if v.file.size > MAX_FILE || !allowed_url(&v.file.url, &p.id, &v.version, &v.file.name) { return false; }
        match p.kind.as_str() {
            "mod" => support.mod_api.iter().any(|a| *a == v.api),
            "native-mod" => support.native && native_pins(&v.api).is_some(),
            "shader" => v.api.is_empty() || support.shader_api.iter().any(|a| *a == v.api),
            _ => true,
        }
    }

    /// A project as a search hit.
    pub fn hit(&self, p: &Project) -> Hit {
        Hit {
            source: Source::Horizon, id: p.id.clone(), slug: p.id.clone(), title: if p.name.is_empty() { p.id.clone() } else { p.name.clone() },
            summary: p.summary.clone(), author: p.authors.join(", "), icon: p.icon.clone().filter(|i| i.starts_with("https://")),
            downloads: p.downloads, url: format!("{SITE}/{}", p.id), others: vec![], platform: Platform::Horizon, native: p.kind == "native-mod",
        }
    }

    fn is_kind(p: &Project, kind: Kind) -> bool { kind_of(&p.kind) == Some(kind) }

    /// Search like the other sources: by kind, Minecraft version, tags and words.
    pub fn search(&self, q: &SearchQuery, support: &Support) -> (Vec<Hit>, u64) {
        let words: Vec<String> = q.text.to_lowercase().split_whitespace().map(String::from).collect();
        let tags: Vec<&str> = q.categories.get(&Source::Horizon).into_iter().flatten().map(String::as_str).collect();
        let revoked_all: HashSet<&str> = self.revoked.iter().filter(|r| r.sha256.is_none()).map(|r| r.id.as_str()).collect();
        let mut found: Vec<(u32, &Project)> = self.projects.iter().filter(|p| Self::is_kind(p, q.kind) && !revoked_all.contains(p.id.as_str())).filter_map(|p| {
            if !tags.iter().all(|t| p.categories.iter().any(|c| c == t)) { return None; }
            let usable: Vec<&Version> = p.versions.iter().filter(|v| self.version_usable(p, v, support)).collect();
            if usable.is_empty() { return None; }
            if let Some(mc) = &q.minecraft && !usable.iter().any(|v| v.game.is_empty() || v.game == *mc) { return None; }
            let title = p.name.to_lowercase();
            let hay = format!("{title} {} {} {} {}", p.id, p.summary.to_lowercase(), p.authors.join(" ").to_lowercase(), p.tags.join(" "));
            if !words.iter().all(|w| hay.contains(w.as_str())) { return None; }
            let text = q.text.trim().to_lowercase();
            let score = if text.is_empty() { 0 } else if title == text || p.id == text { 3 } else if title.starts_with(&text) { 2 } else if title.contains(&text) { 1 } else { 0 };
            Some((score, p))
        }).collect();
        let updated = |p: &Project| p.versions.iter().map(|v| v.published.as_str()).max().unwrap_or(p.updated.as_str()).to_string();
        match q.sort() {
            Sort::Downloads => found.sort_by_key(|(_, p)| std::cmp::Reverse(p.downloads)),
            Sort::Updated => found.sort_by_key(|(_, p)| std::cmp::Reverse(updated(p))),
            Sort::Relevance => found.sort_by_key(|(s, p)| (std::cmp::Reverse(*s), std::cmp::Reverse(p.downloads))),
        }
        let total = found.len() as u64;
        let hits = found.into_iter().skip(q.offset as usize).take(q.limit.clamp(1, 100) as usize).map(|(_, p)| self.hit(p)).collect();
        (hits, total)
    }

    /// Every category of `kind`'s projects, sorted.
    pub fn categories(&self, kind: Kind) -> Vec<String> {
        let mut v: Vec<String> = self.projects.iter().filter(|p| Self::is_kind(p, kind)).flat_map(|p| p.categories.iter().cloned()).collect();
        v.sort();
        v.dedup();
        v
    }

    fn file_ref(&self, p: &Project, v: &Version) -> FileRef {
        // A mod goes in as <id>.hmod (docs/api/content.md).
        let filename = if matches!(p.kind.as_str(), "mod" | "native-mod") { format!("{}.hmod", p.id) } else { v.file.name.clone() };
        FileRef {
            source: Source::Horizon, project_id: p.id.clone(), version_id: v.version.clone(), version_name: v.version.clone(), filename,
            url: Some(v.file.url.clone()), sha1: None, size: Some(v.file.size), required_deps: vec![], page: format!("{SITE}/{}", p.id),
            published: v.published.clone(), game_versions: if v.game.is_empty() { vec![] } else { vec![v.game.clone()] },
            loaders: vec!["horizon".into()], sha512: None, external_deps: vec![], sha256: Some(v.file.sha256.to_ascii_lowercase()),
            native: p.kind == "native-mod",
        }
    }

    /// Versions of a project that this build loads (and fit `minecraft`), newest first.
    pub fn versions(&self, project: &str, minecraft: Option<&str>, support: &Support) -> Result<Vec<FileRef>> {
        let p = self.project(project).ok_or_else(|| Error::Other(format!("Horizon's registry doesn't have {project} any more.")))?;
        let mut out: Vec<FileRef> = p.versions.iter()
            .filter(|v| self.version_usable(p, v, support))
            .filter(|v| minecraft.is_none_or(|mc| v.game.is_empty() || v.game == mc))
            .map(|v| self.file_ref(p, v)).collect();
        // The index lists versions newest first; dates are days, so keep that order on ties.
        out.sort_by(|a, b| b.published.cmp(&a.published));
        Ok(out)
    }

    pub fn version(&self, project: &str, version: &str) -> Result<FileRef> {
        let p = self.project(project).ok_or_else(|| Error::Other(format!("Horizon's registry doesn't have {project} any more.")))?;
        let v = p.versions.iter().find(|v| v.version == version).ok_or_else(|| Error::Other(format!("Horizon's registry doesn't have that version of {} any more.", p.name)))?;
        if let Some(r) = self.revoked_reason(&p.id, Some(&v.file.sha256)) {
            return Err(Error::Other(format!("{} {} was taken down from Horizon's registry: {r}", p.name, v.version)));
        }
        Ok(self.file_ref(p, v))
    }

    pub fn info(&self, project: &str) -> Result<ProjectInfo> {
        let p = self.project(project).ok_or_else(|| Error::Other(format!("Horizon's registry doesn't have {project} any more.")))?;
        Ok(ProjectInfo { title: if p.name.is_empty() { p.id.clone() } else { p.name.clone() }, slug: p.id.clone(), kind: kind_of(&p.kind).unwrap_or(Kind::Mod) })
    }

    /// The newest usable version of mod `id` meeting a Cargo-style semver requirement.
    pub fn resolve(&self, id: &str, req: &str, minecraft: Option<&str>, support: &Support) -> Option<FileRef> {
        let r = semver::VersionReq::parse(req.trim()).ok();
        self.versions(id, minecraft, support).ok()?.into_iter().find(|f| {
            match (&r, semver::Version::parse(f.version_name.trim())) { (Some(r), Ok(v)) => r.matches(&v), (None, _) => true, (Some(_), Err(_)) => req.trim() == "*" }
        })
    }

    /// Check a downloaded file before it reaches the game folder (content.md, "Before installing a file").
    pub fn check_file(&self, project: &str, version: &str, path: &Path) -> Result<()> {
        let p = self.project(project).ok_or_else(|| Error::Other(format!("Horizon's registry doesn't have {project} any more.")))?;
        let v = p.versions.iter().find(|v| v.version == version).ok_or_else(|| Error::Other(format!("Horizon's registry doesn't have {} {version} any more.", p.name)))?;
        let name = if p.name.is_empty() { &p.id } else { &p.name };
        if !allowed_url(&v.file.url, &p.id, &v.version, &v.file.name) {
            return Err(Error::Other(format!("{name}'s download address isn't one Horizon's registry allows, so it wasn't installed.")));
        }
        let bytes = std::fs::read(path).map_err(|e| Error::Other(format!("Couldn't read the download of {name}: {e}")))?;
        if bytes.len() as u64 > MAX_FILE || bytes.len() as u64 != v.file.size {
            return Err(Error::Other(format!("{name}'s download isn't the size Horizon's registry lists, so it wasn't installed.")));
        }
        if dist::sha256_hex(&bytes) != v.file.sha256.to_ascii_lowercase() {
            return Err(Error::Other(format!("{name}'s download doesn't match Horizon's registry, so it wasn't installed.")));
        }
        if let Some(r) = self.revoked_reason(&p.id, Some(&v.file.sha256)) {
            return Err(Error::Other(format!("{name} {version} was taken down from Horizon's registry: {r}")));
        }
        if let Some(key) = p.key.as_deref().filter(|k| !k.trim().is_empty()) {
            let ok = (|| {
                let pk = minisign_verify::PublicKey::from_base64(key.trim()).ok()?;
                let sig = minisign_verify::Signature::decode(v.file.signature.as_deref()?).ok()?;
                pk.verify(&bytes, &sig, true).ok()
            })();
            if ok.is_none() {
                return Err(Error::Other(format!("{name} {version} isn't signed by its author's key, so it wasn't installed.")));
            }
        }
        match p.kind.as_str() {
            "mod" | "native-mod" => {
                let m = super::hmod::read_manifest(path)?;
                if m.id != p.id || m.version != v.version {
                    return Err(Error::Other(format!("{name}'s file says it's {} {}, not what Horizon's registry lists.", m.id, m.version)));
                }
                if (p.kind == "native-mod") != m.is_native() {
                    return Err(Error::Other(format!("{name}'s file isn't the kind of mod Horizon's registry lists.")));
                }
                if p.kind == "mod" && m.api.as_deref().is_some_and(|a| a != v.api) {
                    return Err(Error::Other(format!("{name}'s file is for another version of Horizon's mod API than its registry entry.")));
                }
            }
            "resourcepack" | "datapack" if !super::hmod::zip_has(path, "pack.mcmeta") => {
                return Err(Error::Other(format!("{name} has no pack.mcmeta: it isn't a pack.")));
            }
            "shader" if !super::hmod::zip_has(path, "horizon-shaders.toml") => {
                return Err(Error::Other(format!("{name} has no horizon-shaders.toml: it isn't a Horizon shader pack.")));
            }
            "shaderpack" if !super::hmod::zip_has(path, "shaders/") => {
                return Err(Error::Other(format!("{name} has no shaders/ folder: it isn't a shader pack.")));
            }
            _ => {}
        }
        Ok(())
    }
}

/// The registry index, read again when the cached copy is old: Horizon's signed list
/// first, GitHub Pages when that fails, the copy kept when both do.
pub async fn load(http: &Http, store: Option<&dist::Store>, cache: Option<&Path>, force: bool) -> Result<Cached> {
    let file = cache.map(|c| c.join("index.json"));
    let kept: Option<Cached> = file.as_ref().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok());
    let fresh = kept.as_ref().and_then(|k| k.checked).is_some_and(|t| chrono::Utc::now() - t < chrono::Duration::minutes(STALE_MINUTES));
    if let Some(k) = &kept && fresh && !force && k.error.is_none() { return Ok(k.clone()); }
    let result = fetch(http, store, kept.as_ref()).await;
    let out = match (result, kept) {
        (Ok(c), _) => c,
        (Err(e), Some(mut k)) if !k.index.projects.is_empty() => { k.error = Some(e.to_string()); k.checked = Some(chrono::Utc::now()); k }
        (Err(e), _) => return Err(e),
    };
    if let Some(f) = &file {
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let tmp = f.with_extension("part");
        if std::fs::write(&tmp, serde_json::to_vec(&out).unwrap()).is_ok() { let _ = std::fs::rename(&tmp, f); }
    }
    Ok(out)
}

fn parse_index(bytes: &[u8]) -> Result<Index> {
    let ix: Index = serde_json::from_slice(bytes).map_err(|e| Error::Other(format!("Horizon's mod index doesn't read: {e}")))?;
    if ix.schema > SCHEMA { return Err(Error::Other("Horizon's mod index is newer than this Perfect Launcher reads. Update Perfect Launcher.".into())); }
    Ok(ix)
}

async fn fetch(http: &Http, store: Option<&dist::Store>, kept: Option<&Cached>) -> Result<Cached> {
    let mut why = String::new();
    if let Some(store) = store {
        match signed(http, store).await {
            Ok(ix) => return Ok(Cached { index: ix, checked: Some(chrono::Utc::now()), origin: "signed".into(), etag: None, error: None }),
            Err(e) => why = e.to_string(),
        }
    }
    // GitHub Pages, with its ETag.
    let mut req = http.get(PAGES_INDEX);
    if let Some(etag) = kept.filter(|k| k.origin == "pages").and_then(|k| k.etag.clone()) { req = req.header("If-None-Match", etag); }
    let resp = req.send().await.map_err(|e| Error::Other(format!("Horizon's mod index couldn't be read: {e}{}", if why.is_empty() { String::new() } else { format!(" ({why})") })))?;
    if resp.status() == reqwest::StatusCode::NOT_MODIFIED && let Some(k) = kept {
        return Ok(Cached { checked: Some(chrono::Utc::now()), error: None, ..k.clone() });
    }
    let resp = Http::check(PAGES_INDEX, resp).await?;
    let etag = resp.headers().get("etag").and_then(|v| v.to_str().ok()).map(String::from);
    let bytes = resp.bytes().await.map_err(|e| Error::Other(e.to_string()))?;
    if bytes.len() > MAX_INDEX { return Err(Error::Other("Horizon's mod index is larger than expected.".into())); }
    Ok(Cached { index: parse_index(&bytes)?, checked: Some(chrono::Utc::now()), origin: "pages".into(), etag, error: None })
}

/// The index Horizon's signed `dist/registry.json` pins.
async fn signed(http: &Http, store: &dist::Store) -> Result<Index> {
    let list = store.refresh(http, ListKind::Registry).await?;
    let body: dist::Registry = serde_json::from_slice(&list.payload).map_err(|e| Error::Other(format!("Horizon's registry list doesn't read: {e}")))?;
    if body.index.size as usize > MAX_INDEX { return Err(Error::Other("Horizon's mod index is larger than expected.".into())); }
    let mut last = String::new();
    for base in body.bases() {
        let url = dist::fill(&base, "objects", &body.index.sha256);
        match dist::fetch_capped(http, &url, MAX_INDEX).await {
            Ok(bytes) if bytes.len() as u64 == body.index.size && dist::sha256_hex(&bytes) == body.index.sha256 => return parse_index(&bytes),
            Ok(_) => last = "the index doesn't match its signed pin".into(),
            Err(e) => last = e.to_string(),
        }
    }
    Err(Error::Other(format!("Horizon's signed mod index couldn't be read: {last}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index() -> Index {
        serde_json::from_value(serde_json::json!({
            "schema": 1,
            "projects": [
                {"id": "coords_hud", "kind": "mod", "name": "Coordinates HUD", "summary": "Where you are.", "authors": ["Horizon"], "downloads": 50, "categories": ["utility"],
                 "versions": [
                    {"version": "0.2.0", "published": "2026-11-02", "api": "0.2", "game": "26.3",
                     "file": {"name": "coords_hud.hmod", "url": "https://dl.playhorizon.dev/mods/releases/coords_hud-0.2.0/coords_hud.hmod", "size": 10, "sha256": "aa"}},
                    {"version": "0.1.0", "published": "2026-10-24", "api": "0.1", "game": "26.3",
                     "file": {"name": "coords_hud.hmod", "url": "https://dl.playhorizon.dev/mods/releases/coords_hud-0.1.0/coords_hud.hmod", "size": 10, "sha256": "bb"}}]},
                {"id": "torch", "kind": "native-mod", "name": "Accel Torch", "downloads": 90, "categories": ["utility", "technology"],
                 "versions": [{"version": "1.0.0", "published": "2026-11-20", "api": "native-1/f1bb66f353cf67f2aa4665293fc75c8d91186fc7/e59da9094f0c2fdda6c627fe9eff22dec6a906f0", "game": "26.3",
                     "file": {"name": "torch.hmod", "url": "https://github.com/someone/torch/releases/download/v1/torch.hmod", "size": 10, "sha256": "cc"}}]},
                {"id": "gone", "kind": "mod", "name": "Gone", "versions": [{"version": "1.0.0", "api": "0.2", "game": "26.3",
                     "file": {"name": "gone.hmod", "url": "https://dl.playhorizon.dev/mods/releases/gone-1.0.0/gone.hmod", "size": 10, "sha256": "dd"}}]},
                {"id": "sneaky", "kind": "mod", "name": "Sneaky", "versions": [{"version": "1.0.0", "api": "0.2", "game": "26.3",
                     "file": {"name": "sneaky.hmod", "url": "https://example.com/sneaky.hmod", "size": 10, "sha256": "ee"}}]},
                {"id": "glow", "kind": "shader", "name": "Glow", "versions": [{"version": "1.0.0", "api": "0.2", "game": "26.3",
                     "file": {"name": "glow-1.0.0.hshader", "url": "https://dl.playhorizon.dev/mods/releases/glow-1.0.0/glow-1.0.0.hshader", "size": 10, "sha256": "ff"}}]}
            ],
            "revoked": [{"id": "gone", "reason": "Taken down."}, {"id": "coords_hud", "sha256": "aa", "reason": "Bug."}]
        })).unwrap()
    }

    #[test]
    fn search_filters_kinds_revoked_and_bad_addresses() {
        let ix = index();
        let s = Support::default();
        let mut q = SearchQuery::new("", Kind::Mod);
        q.platform = Platform::Horizon;
        let (hits, total) = ix.search(&q, &s);
        // Gone is revoked; Sneaky's file is somewhere the registry may not point; Coordinates HUD's newest is revoked, but 0.1.0's API isn't loaded.
        assert_eq!(total, 1);
        assert_eq!((hits[0].id.as_str(), hits[0].native, hits[0].platform), ("torch", true, Platform::Horizon));
        let old = Support { mod_api: vec!["0.1".into(), "0.2".into()], ..Support::default() };
        let (hits, _) = ix.search(&q, &old);
        assert_eq!(hits.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["torch", "coords_hud"]);
        q.categories.insert(Source::Horizon, vec!["technology".into()]);
        assert_eq!(ix.search(&q, &old).1, 1);
        let shaders = ix.search(&SearchQuery { platform: Platform::Horizon, ..SearchQuery::new("glow", Kind::Shader) }, &s);
        assert_eq!(shaders.1, 1);
        assert_eq!(ix.categories(Kind::Mod), ["technology", "utility"]);
    }

    #[test]
    fn versions_and_revocations() {
        let ix = index();
        let old = Support { mod_api: vec!["0.1".into(), "0.2".into()], ..Support::default() };
        let v = ix.versions("coords_hud", Some("26.3"), &old).unwrap();
        assert_eq!(v.iter().map(|f| f.version_id.as_str()).collect::<Vec<_>>(), ["0.1.0"]);
        assert_eq!(v[0].filename, "coords_hud.hmod");
        assert_eq!(v[0].loaders, ["horizon"]);
        assert!(ix.version("coords_hud", "0.2.0").is_err());
        assert_eq!(ix.revoked_reason("gone", Some("anything")), Some("Taken down."));
        assert_eq!(ix.revoked_reason("coords_hud", Some("BB")), None);
        assert_eq!(native_pins("native-1/f1bb66f353cf67f2aa4665293fc75c8d91186fc7/e59da9094f0c2fdda6c627fe9eff22dec6a906f0").unwrap().0, "f1bb66f353cf67f2aa4665293fc75c8d91186fc7");
        assert!(ix.resolve("coords_hud", "^0.1", None, &old).is_some());
        assert!(ix.resolve("coords_hud", "^0.3", None, &old).is_none());
    }

    #[test]
    fn allowed_addresses() {
        assert!(allowed_url("https://dl.playhorizon.dev/mods/releases/a-1.0/a.hmod", "a", "1.0", "a.hmod"));
        assert!(allowed_url("https://github.com/horizon-rust/horizon-mods/releases/download/a-1.0/a.hmod", "a", "1.0", "a.hmod"));
        assert!(allowed_url("https://github.com/me/a/releases/download/v1/a.hmod", "a", "1.0", "a.hmod"));
        assert!(!allowed_url("https://dl.playhorizon.dev/mods/releases/b-1.0/a.hmod", "a", "1.0", "a.hmod"));
        assert!(!allowed_url("http://dl.playhorizon.dev/mods/releases/a-1.0/a.hmod", "a", "1.0", "a.hmod"));
        assert!(!allowed_url("https://evil.example/a.hmod", "a", "1.0", "a.hmod"));
        assert!(!allowed_url("https://github.com/me/a/releases/download/v1/other.hmod", "a", "1.0", "a.hmod"));
    }

    #[test]
    fn checks_downloaded_files() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("coords_hud.hmod");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        z.start_file("horizon-mod.toml", zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b"id = \"coords_hud\"\nversion = \"0.1.0\"\napi = \"0.1\"\n").unwrap();
        z.finish().unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let mut ix = index();
        {
            let f = &mut ix.projects[0].versions[1].file;
            f.size = bytes.len() as u64;
            f.sha256 = dist::sha256_hex(&bytes);
        }
        ix.check_file("coords_hud", "0.1.0", &path).unwrap();
        // A key the file isn't signed with.
        ix.projects[0].key = Some("RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3".into());
        assert!(ix.check_file("coords_hud", "0.1.0", &path).unwrap_err().to_string().contains("signed"));
        ix.projects[0].key = None;
        ix.projects[0].versions[1].file.sha256 = "0".repeat(64);
        assert!(ix.check_file("coords_hud", "0.1.0", &path).is_err());
    }
}
