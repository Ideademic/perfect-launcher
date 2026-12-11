//! Modrinth API v2. No key needed; a descriptive User-Agent is required.

use super::{loader_slug, Compat, FileRef, Hit, Kind, SearchQuery, Source};
use crate::http::Http;
use crate::instance::LoaderKind;
use crate::Result;
use serde::Deserialize;

const API: &str = "https://api.modrinth.com/v2";

fn enc(s: &str) -> String { url::form_urlencoded::byte_serialize(s.as_bytes()).collect() }

#[derive(Deserialize)]
struct SearchResp { hits: Vec<RHit>, total_hits: u64 }
#[derive(Deserialize)]
struct RHit { project_id: String, slug: String, title: String, description: String, author: String, icon_url: Option<String>, downloads: u64, project_type: String }

pub async fn search(http: &Http, q: &SearchQuery) -> Result<(Vec<Hit>, u64)> {
    let ptype = match q.kind { Kind::Mod => "mod", Kind::Modpack => "modpack", Kind::ResourcePack => "resourcepack", Kind::Shader => "shader", Kind::DataPack => "datapack" };
    let mut facets = vec![format!(r#"["project_type:{ptype}"]"#)];
    if let Some(mc) = &q.minecraft { facets.push(format!(r#"["versions:{mc}"]"#)); }
    if (q.kind == Kind::Mod || q.kind == Kind::Modpack)
        && let Some(l) = q.loader.and_then(loader_slug) {
        // Quilt runs Fabric mods too.
        facets.push(if l == "quilt" { r#"["categories:quilt","categories:fabric"]"#.to_string() } else { format!(r#"["categories:{l}"]"#) });
    }
    // Tags: each one must match (one facet group per tag).
    for c in q.categories.get(&Source::Modrinth).into_iter().flatten() {
        facets.push(serde_json::to_string(&[format!("categories:{c}")]).unwrap());
    }
    let url = format!("{API}/search?query={}&facets={}&limit={}&offset={}&index={}",
        enc(&q.text), enc(&format!("[{}]", facets.join(","))), q.limit.clamp(1, 100), q.offset,
        match q.sort() { super::Sort::Downloads => "downloads", super::Sort::Updated => "updated", super::Sort::Relevance => "relevance" });
    let r: SearchResp = http.get_json(&url).await?;
    Ok((r.hits.into_iter().map(|h| Hit {
        source: Source::Modrinth,
        // Many data packs are mods too (project_type "mod"): link to the data pack page.
        url: format!("https://modrinth.com/{}/{}", if q.kind == Kind::DataPack { "datapack" } else { h.project_type.as_str() }, h.slug),
        id: h.project_id, slug: h.slug, title: h.title, summary: h.description, author: h.author, icon: h.icon_url, downloads: h.downloads,
        others: vec![], platform: crate::content::Platform::Java, native: false,
    }).collect(), r.total_hits))
}

#[derive(Deserialize)]
pub(crate) struct Version {
    pub id: String,
    pub project_id: String,
    pub version_number: String,
    pub files: Vec<VFile>,
    #[serde(default)]
    pub dependencies: Vec<Dep>,
    #[serde(default)]
    pub date_published: String,
    #[serde(default)]
    pub game_versions: Vec<String>,
    #[serde(default)]
    pub loaders: Vec<String>,
}
#[derive(Deserialize)]
pub(crate) struct VFile { pub url: String, pub filename: String, pub primary: bool, pub hashes: Hashes, pub size: u64 }
#[derive(Deserialize)]
pub(crate) struct Hashes { pub sha1: Option<String>, #[serde(default)] pub sha512: Option<String> }
#[derive(Deserialize)]
pub(crate) struct Dep { pub project_id: Option<String>, pub dependency_type: String }

pub async fn versions(http: &Http, project: &str, compat: Option<Compat<'_>>, kind: Kind) -> Result<Vec<FileRef>> {
    let mut url = format!("{API}/project/{}/version", enc(project));
    let mut query = vec![];
    if let Some(c) = compat {
        if let Some(mc) = c.minecraft { query.push(format!("game_versions={}", enc(&format!(r#"["{mc}"]"#)))); }
        // Quilt can run Fabric mods.
        let loaders = match c.loader {
            Some(LoaderKind::Quilt) => r#"["quilt","fabric"]"#.to_string(),
            Some(k) => loader_slug(k).map(|l| format!(r#"["{l}"]"#)).unwrap_or_default(),
            None => String::new(),
        };
        if !loaders.is_empty() { query.push(format!("loaders={}", enc(&loaders))); }
    }
    // A project can ship the same content as a mod jar and as a data pack zip;
    // the "datapack" loader picks the zip.
    if kind == Kind::DataPack { query.push(format!("loaders={}", enc(r#"["datapack"]"#))); }
    if !query.is_empty() { url.push('?'); url.push_str(&query.join("&")); }
    let vs: Vec<Version> = http.get_json(&url).await?;
    Ok(vs.into_iter().filter_map(|v| file_ref(v, kind == Kind::DataPack)).collect())
}

/// One version by id.
pub async fn version(http: &Http, id: &str) -> Result<FileRef> {
    let v: Version = http.get_json(&format!("{API}/version/{}", enc(id))).await?;
    let datapack = !v.loaders.is_empty() && v.loaders.iter().all(|l| l == "datapack");
    file_ref(v, datapack).ok_or_else(|| crate::Error::Other("That version has no files to download.".into()))
}

/// `datapack`: prefer a zip over a jar when a version has both.
fn file_ref(v: Version, datapack: bool) -> Option<FileRef> {
    let zip = if datapack { v.files.iter().find(|f| f.filename.ends_with(".zip")) } else { None };
    let f = zip.or(v.files.iter().find(|f| f.primary)).or(v.files.first())?;
    Some(FileRef {
        source: Source::Modrinth, project_id: v.project_id.clone(), version_id: v.id.clone(), version_name: v.version_number.clone(),
        filename: f.filename.clone(), url: Some(f.url.clone()), sha1: f.hashes.sha1.clone(), size: Some(f.size),
        required_deps: v.dependencies.iter().filter(|d| d.dependency_type == "required").filter_map(|d| d.project_id.clone()).collect(),
        page: format!("https://modrinth.com/project/{}", v.project_id),
        published: v.date_published, game_versions: v.game_versions, loaders: v.loaders,
        sha512: f.hashes.sha512.clone(), external_deps: vec![], sha256: None, native: false,
    })
}

pub async fn title(http: &Http, project: &str) -> Result<String> {
    Ok(info(http, project).await?.title)
}

/// A project's title, slug and type.
pub async fn info(http: &Http, project: &str) -> Result<super::ProjectInfo> {
    #[derive(Deserialize)] struct P { title: String, slug: String, project_type: String, #[serde(default)] loaders: Vec<String> }
    let p: P = http.get_json(&format!("{API}/project/{}", enc(project))).await?;
    let kind = match p.project_type.as_str() {
        "resourcepack" => Kind::ResourcePack,
        "shader" => Kind::Shader,
        "modpack" => Kind::Modpack,
        // Data packs are listed as "mod" projects with only the "datapack" loader.
        _ if !p.loaders.is_empty() && p.loaders.iter().all(|l| l == "datapack") => Kind::DataPack,
        _ => Kind::Mod,
    };
    Ok(super::ProjectInfo { title: p.title, slug: p.slug, kind })
}

/// A file Modrinth recognises by its hash.
pub struct Known { pub project_id: String, pub version_id: String, pub version_name: String, pub title: String, pub requires: Vec<String> }

/// Look up files by SHA-1, so pack files can be tied back to their projects.
/// Returns hash → what it is; unknown hashes are left out.
pub async fn identify(http: &Http, sha1s: &[String]) -> Result<std::collections::HashMap<String, Known>> {
    use std::collections::HashMap;
    let mut out = HashMap::new();
    if sha1s.is_empty() { return Ok(out); }
    let url = format!("{API}/version_files");
    let mut versions: HashMap<String, Version> = HashMap::new();
    for chunk in sha1s.chunks(500) {
        let resp = http.post(&url).json(&serde_json::json!({ "hashes": chunk, "algorithm": "sha1" }))
            .send().await.map_err(|e| crate::http::net_err(&url, e))?;
        let r: HashMap<String, Version> = Http::check(&url, resp).await?.json().await.map_err(|e| crate::http::net_err(&url, e))?;
        versions.extend(r);
    }
    #[derive(Deserialize)] struct P { id: String, title: String }
    let mut ids: Vec<&str> = versions.values().map(|v| v.project_id.as_str()).collect();
    ids.sort(); ids.dedup();
    let mut titles = HashMap::new();
    for chunk in ids.chunks(200) {
        let ps: Vec<P> = http.get_json(&format!("{API}/projects?ids={}", enc(&serde_json::to_string(chunk).unwrap()))).await?;
        titles.extend(ps.into_iter().map(|p| (p.id, p.title)));
    }
    for (hash, v) in versions {
        let title = titles.get(&v.project_id).cloned().unwrap_or_default();
        let requires = v.dependencies.iter().filter(|d| d.dependency_type == "required").filter_map(|d| d.project_id.clone()).collect();
        out.insert(hash.to_lowercase(), Known { project_id: v.project_id, version_id: v.id, version_name: v.version_number, title, requires });
    }
    Ok(out)
}
