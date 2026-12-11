//! CurseForge API v1 (needs an API key). Authors can opt out of third-party
//! downloads; for those we return no URL and the UI sends the user to the
//! CurseForge page instead of working around the author's choice.

use super::{Compat, FileRef, Hit, Kind, SearchQuery, Source};
use crate::http::{net_err, Http};
use crate::instance::LoaderKind;
use crate::{Error, Result};
use serde::de::DeserializeOwned;
use serde::Deserialize;

const API: &str = "https://api.curseforge.com/v1";
pub const MINECRAFT: u32 = 432;

pub struct Client<'a> { pub http: &'a Http, pub key: &'a str }

/// Files per page of `/mods/{id}/files` (CurseForge's maximum).
pub const FILES_PAGE: u32 = 50;
/// CurseForge refuses `index + pageSize` above this.
pub const MAX_INDEX: u32 = 10_000;

fn enc(s: &str) -> String { url::form_urlencoded::byte_serialize(s.as_bytes()).collect() }

pub(crate) fn class_id(k: Kind) -> u32 { match k { Kind::Mod => 6, Kind::Modpack => 4471, Kind::ResourcePack => 12, Kind::Shader => 6552, Kind::DataPack => DATA_PACKS } }
/// CurseForge's "Data Packs" class.
pub const DATA_PACKS: u32 = 6945;
pub fn loader_type(k: LoaderKind) -> Option<u32> {
    match k { LoaderKind::Forge => Some(1), LoaderKind::Fabric => Some(4), LoaderKind::Quilt => Some(5), LoaderKind::NeoForge => Some(6), LoaderKind::Vanilla | LoaderKind::Horizon => None }
}

#[derive(Deserialize)] pub(crate) struct Data<T> { pub data: T, #[serde(default)] pagination: Option<Pagination> }
#[derive(Deserialize)] #[serde(rename_all = "camelCase")] struct Pagination { total_count: u64 }
#[derive(Deserialize)] #[serde(rename_all = "camelCase")]
pub(crate) struct Mod { pub id: u64, pub name: String, pub slug: String, pub summary: String, pub download_count: f64,
    #[serde(default)] pub class_id: Option<u32>,
    pub logo: Option<Logo>, #[serde(default)] pub authors: Vec<Author>, pub links: Option<Links> }
#[derive(Deserialize)] #[serde(rename_all = "camelCase")] pub(crate) struct Logo { pub thumbnail_url: Option<String> }
#[derive(Deserialize)] pub(crate) struct Author { pub name: String }
#[derive(Deserialize)] #[serde(rename_all = "camelCase")] pub(crate) struct Links { pub website_url: Option<String> }
#[derive(Deserialize)] #[serde(rename_all = "camelCase")]
pub(crate) struct File { pub id: u64, pub mod_id: u64, pub display_name: String, pub file_name: String, pub download_url: Option<String>,
    #[serde(default)] pub hashes: Vec<Hash>, pub file_length: u64, #[serde(default)] pub dependencies: Vec<FDep>,
    #[serde(default)] pub file_date: String, #[serde(default)] pub game_versions: Vec<String> }
#[derive(Deserialize)] pub(crate) struct Hash { pub value: String, pub algo: u32 }
#[derive(Deserialize)] #[serde(rename_all = "camelCase")] pub(crate) struct FDep { pub mod_id: u64, pub relation_type: u32 }

impl<'a> Client<'a> {
    pub(crate) async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<Data<T>> {
        let url = format!("{API}{path}");
        let resp = self.http.client.get(&url).header("x-api-key", self.key).header("Accept", "application/json")
            .send().await.map_err(|e| net_err(&url, e))?;
        if resp.status().as_u16() == 403 || resp.status().as_u16() == 401 {
            return Err(Error::Other("CurseForge rejected the API key.".into()));
        }
        let resp = Http::check(&url, resp).await?;
        resp.json().await.map_err(|e| net_err(&url, e))
    }

    pub async fn search(&self, q: &SearchQuery) -> Result<(Vec<Hit>, u64)> {
        let mut path = format!("/mods/search?gameId={MINECRAFT}&classId={}&searchFilter={}&sortField={}&sortOrder=desc&pageSize={}&index={}",
            class_id(q.kind), url::form_urlencoded::byte_serialize(q.text.as_bytes()).collect::<String>(),
            // 1 relevance ("featured"), 3 last updated, 6 total downloads.
            match q.sort() { super::Sort::Downloads => 6, super::Sort::Updated => 3, super::Sort::Relevance => 1 }, q.limit.clamp(1, 50), q.offset);
        if let Some(mc) = &q.minecraft { path.push_str(&format!("&gameVersion={}", enc(mc))); }
        if matches!(q.kind, Kind::Mod | Kind::Modpack)
            && let Some(t) = q.loader.and_then(loader_type) { path.push_str(&format!("&modLoaderType={t}")); }
        // Tags: CurseForge category ids (at most 10).
        let cats: Vec<u64> = q.categories.get(&Source::CurseForge).into_iter().flatten().filter_map(|c| c.parse().ok()).take(10).collect();
        if !cats.is_empty() { path.push_str(&format!("&categoryIds={}", enc(&serde_json::to_string(&cats).unwrap()))); }
        let r: Data<Vec<Mod>> = self.get(&path).await?;
        let total = r.pagination.map(|p| p.total_count).unwrap_or(0);
        Ok((r.data.into_iter().map(hit).collect(), total))
    }

    pub async fn files(&self, project: &str, compat: Option<Compat<'_>>) -> Result<Vec<FileRef>> {
        Ok(self.files_page(project, compat, 0).await?.0)
    }

    /// One page ([`FILES_PAGE`] files, newest first) of a project's files from
    /// `index`, and how many there are in all (before the Quilt filter).
    pub async fn files_page(&self, project: &str, compat: Option<Compat<'_>>, index: u32) -> Result<(Vec<FileRef>, u64)> {
        let mut path = format!("/mods/{project}/files?pageSize={FILES_PAGE}&index={index}");
        let quilt = compat.is_some_and(|c| c.loader == Some(LoaderKind::Quilt));
        if let Some(c) = compat {
            if let Some(mc) = c.minecraft { path.push_str(&format!("&gameVersion={}", enc(mc))); }
            // Quilt runs Fabric mods too: ask for any loader and keep both below.
            if !quilt && let Some(t) = c.loader.and_then(loader_type) { path.push_str(&format!("&modLoaderType={t}")); }
        }
        let r: Data<Vec<File>> = self.get(&path).await?;
        let total = r.pagination.as_ref().map(|p| p.total_count).unwrap_or(0);
        let page = format!("https://www.curseforge.com/projects/{project}");
        let mut out: Vec<FileRef> = r.data.into_iter().map(|f| file_ref(f, &page))
            .filter(|f| !quilt || f.loaders.is_empty() || f.loaders.iter().any(|l| l == "quilt" || l == "fabric")).collect();
        super::sort_newest_first(&mut out);
        Ok((out, total))
    }

    pub async fn file(&self, project: &str, file: &str) -> Result<FileRef> {
        let r: Data<File> = self.get(&format!("/mods/{project}/files/{file}")).await?;
        Ok(file_ref(r.data, &format!("https://www.curseforge.com/projects/{project}")))
    }

    /// Bulk lookup used by modpack import.
    pub async fn files_by_id(&self, ids: &[u64]) -> Result<Vec<FileRef>> {
        let url = format!("{API}/mods/files");
        let mut out = vec![];
        for chunk in ids.chunks(500) {
            let resp = self.http.client.post(&url).header("x-api-key", self.key)
                .json(&serde_json::json!({ "fileIds": chunk })).send().await.map_err(|e| net_err(&url, e))?;
            let r: Data<Vec<File>> = Http::check(&url, resp).await?.json().await.map_err(|e| net_err(&url, e))?;
            out.extend(r.data.into_iter().map(|f| { let page = format!("https://www.curseforge.com/projects/{}", f.mod_id); file_ref(f, &page) }));
        }
        Ok(out)
    }

    pub async fn title(&self, project: &str) -> Result<String> {
        Ok(self.info(project).await?.title)
    }

    /// A project's title, slug and type.
    pub async fn info(&self, project: &str) -> Result<super::ProjectInfo> {
        let r: Data<Mod> = self.get(&format!("/mods/{project}")).await?;
        let kind = match r.data.class_id {
            Some(12) => Kind::ResourcePack,
            Some(6552) => Kind::Shader,
            Some(4471) => Kind::Modpack,
            Some(DATA_PACKS) => Kind::DataPack,
            _ => Kind::Mod,
        };
        Ok(super::ProjectInfo { title: r.data.name, slug: r.data.slug, kind })
    }
}

/// A file CurseForge recognised by its fingerprint.
pub struct KnownFile { pub project_id: String, pub version_id: String, pub version_name: String, pub title: String, pub requires: Vec<String> }

/// Look up files by fingerprint (see `identify::curseforge_fingerprint`). Unknown ones are left out.
pub(crate) async fn fingerprints(c: &Client<'_>, fps: &[u32]) -> Result<std::collections::HashMap<u32, KnownFile>> {
    use std::collections::HashMap;
    #[derive(Deserialize)] #[serde(rename_all = "camelCase")]
    struct Res { #[serde(default)] exact_matches: Vec<Exact> }
    #[derive(Deserialize)]
    struct Exact { file: File }
    #[derive(Deserialize)] #[serde(rename_all = "camelCase")]
    struct FileFp { file_fingerprint: u32 }
    let mut out = HashMap::new();
    if fps.is_empty() { return Ok(out); }
    let mut files = vec![];
    let url = format!("{API}/fingerprints/{MINECRAFT}");
    for chunk in fps.chunks(500) {
        let resp = c.http.client.post(&url).header("x-api-key", c.key).header("Accept", "application/json")
            .json(&serde_json::json!({ "fingerprints": chunk })).send().await.map_err(|e| net_err(&url, e))?;
        if matches!(resp.status().as_u16(), 401 | 403) { return Err(Error::Other("CurseForge rejected the API key.".into())); }
        // Each match's file carries its fingerprint; read it alongside the regular fields.
        let v: serde_json::Value = Http::check(&url, resp).await?.json().await.map_err(|e| net_err(&url, e))?;
        let r: Data<Res> = serde_json::from_value(v.clone()).map_err(|e| Error::Json { what: url.clone(), source: e })?;
        let fps: Vec<u32> = v["data"]["exactMatches"].as_array().into_iter().flatten()
            .map(|m| serde_json::from_value::<FileFp>(m["file"].clone()).map(|f| f.file_fingerprint).unwrap_or(0)).collect();
        files.extend(r.data.exact_matches.into_iter().zip(fps).map(|(m, fp)| (fp, m.file)));
    }
    // Project names, in one request.
    let mut ids: Vec<u64> = files.iter().map(|(_, f)| f.mod_id).collect();
    ids.sort(); ids.dedup();
    let murl = format!("{API}/mods");
    let resp = c.http.client.post(&murl).header("x-api-key", c.key).header("Accept", "application/json")
        .json(&serde_json::json!({ "modIds": ids })).send().await.map_err(|e| net_err(&murl, e))?;
    let mods: Data<Vec<Mod>> = Http::check(&murl, resp).await?.json().await.map_err(|e| net_err(&murl, e))?;
    let names: HashMap<u64, String> = mods.data.into_iter().map(|m| (m.id, m.name)).collect();
    for (fp, f) in files {
        out.insert(fp, KnownFile {
            project_id: f.mod_id.to_string(), version_id: f.id.to_string(), version_name: f.display_name.clone(),
            title: names.get(&f.mod_id).cloned().unwrap_or_default(),
            requires: f.dependencies.iter().filter(|d| d.relation_type == 3).map(|d| d.mod_id.to_string()).collect(),
        });
    }
    Ok(out)
}

pub(crate) fn hit(m: Mod) -> Hit {
    Hit {
        source: Source::CurseForge, id: m.id.to_string(), slug: m.slug.clone(), title: m.name, summary: m.summary,
        author: m.authors.first().map(|a| a.name.clone()).unwrap_or_default(),
        icon: m.logo.and_then(|l| l.thumbnail_url), downloads: m.download_count as u64,
        url: m.links.and_then(|l| l.website_url).unwrap_or_else(|| format!("https://www.curseforge.com/minecraft/mc-mods/{}", m.slug)),
        others: vec![], platform: crate::content::Platform::Java, native: false,
    }
}

/// CurseForge mixes Minecraft versions, loaders and other tags ("Client",
/// "Java 21") in one list; keep the versions and the loaders.
fn split_game_versions(tags: &[String]) -> (Vec<String>, Vec<String>) {
    let versions = tags.iter().filter(|t| t.starts_with(|c: char| c.is_ascii_digit())).cloned().collect();
    let loaders = tags.iter().map(|t| t.to_lowercase()).filter(|t| matches!(t.as_str(), "forge" | "neoforge" | "fabric" | "quilt")).collect();
    (versions, loaders)
}

fn file_ref(f: File, page: &str) -> FileRef {
    let (game_versions, loaders) = split_game_versions(&f.game_versions);
    FileRef {
        published: f.file_date, game_versions, loaders,
        source: Source::CurseForge, project_id: f.mod_id.to_string(), version_id: f.id.to_string(), version_name: f.display_name,
        filename: f.file_name, url: f.download_url.filter(|u| !u.is_empty()),
        sha1: f.hashes.iter().find(|h| h.algo == 1).map(|h| h.value.clone()), size: Some(f.file_length),
        required_deps: f.dependencies.iter().filter(|d| d.relation_type == 3).map(|d| d.mod_id.to_string()).collect(),
        page: page.to_string(), sha512: None, external_deps: vec![], sha256: None, native: false,
    }
}
