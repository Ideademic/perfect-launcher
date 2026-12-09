//! Modpack import: Modrinth `.mrpack` and CurseForge modpack zips.

use super::{curseforge, Content, Installed, Kind, Manifest, Source};
use crate::download::download_all;
use crate::error::IoCtx;
use crate::instance::{Instance, Loader, LoaderKind};
use crate::paths::{ensure_parent, Paths};
use crate::{Error, Result};
use serde::Deserialize;
use std::io::Read;
use std::path::Path;

#[derive(Debug, serde::Serialize)]
pub struct Imported {
    pub instance: Instance,
    /// Files the pack needs that the author only allows from their site: (name, page).
    pub manual: Vec<(String, String)>,
}

fn open_zip(path: &Path) -> Result<zip::ZipArchive<std::fs::File>> {
    let f = std::fs::File::open(path).at(path)?;
    zip::ZipArchive::new(f).map_err(|e| Error::Archive { path: path.into(), msg: e.to_string() })
}

fn read_entry(z: &mut zip::ZipArchive<std::fs::File>, name: &str, path: &Path) -> Result<Vec<u8>> {
    let mut e = z.by_name(name).map_err(|_| Error::Archive { path: path.into(), msg: format!("{name} is missing; is this really a modpack?") })?;
    let mut v = vec![];
    e.read_to_end(&mut v).at(path)?;
    Ok(v)
}

/// Copy `prefix/**` from the zip into `dest`, refusing paths that escape it.
fn extract_prefix(z: &mut zip::ZipArchive<std::fs::File>, prefix: &str, dest: &Path, path: &Path) -> Result<()> {
    let prefix = format!("{}/", prefix.trim_end_matches('/'));
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| Error::Archive { path: path.into(), msg: e.to_string() })?;
        let Some(name) = e.enclosed_name() else { continue };
        let name = name.to_string_lossy().replace('\\', "/");
        let Some(rel) = name.strip_prefix(&prefix) else { continue };
        if rel.is_empty() || e.is_dir() { continue; }
        let out = dest.join(rel);
        ensure_parent(&out).at(&out)?;
        let mut f = std::fs::File::create(&out).at(&out)?;
        std::io::copy(&mut e, &mut f).at(&out)?;
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MrIndex { name: String, files: Vec<MrFile>, dependencies: std::collections::HashMap<String, String> }
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MrFile { path: String, hashes: std::collections::HashMap<String, String>, env: Option<MrEnv>, downloads: Vec<String>, file_size: Option<u64> }
#[derive(Deserialize)]
struct MrEnv { client: Option<String> }

pub(crate) fn safe_rel(p: &str) -> bool {
    !p.starts_with('/') && !p.contains('\\') && !p.split('/').any(|c| c == ".." || c.is_empty()) && !p.contains(':')
}

pub async fn import_mrpack(c: &Content, paths: &Paths, file: &Path, source: Option<String>) -> Result<Imported> {
    let mut z = open_zip(file)?;
    let index: MrIndex = serde_json::from_slice(&read_entry(&mut z, "modrinth.index.json", file)?)
        .map_err(|e| Error::Json { what: "modrinth.index.json".into(), source: e })?;
    let mc = index.dependencies.get("minecraft").cloned().ok_or_else(|| Error::Other("The pack doesn't say which Minecraft version it needs.".into()))?;
    let d = &index.dependencies;
    let loader = if let Some(v) = d.get("neoforge") { Loader { kind: LoaderKind::NeoForge, version: Some(v.clone()) } }
        else if let Some(v) = d.get("forge") { Loader { kind: LoaderKind::Forge, version: Some(v.clone()) } }
        else if let Some(v) = d.get("quilt-loader") { Loader { kind: LoaderKind::Quilt, version: Some(v.clone()) } }
        else if let Some(v) = d.get("fabric-loader") { Loader { kind: LoaderKind::Fabric, version: Some(v.clone()) } }
        else { Loader { kind: LoaderKind::Vanilla, version: None } };

    let mut inst = Instance::new(paths, &index.name, &mc, loader);
    inst.source = source;
    inst.save(paths)?;
    let game = inst.game_dir(paths);

    let mut jobs = vec![];
    let mut manifest = Manifest::default();
    for f in &index.files {
        if f.env.as_ref().and_then(|e| e.client.as_deref()) == Some("unsupported") { continue; }
        if !safe_rel(&f.path) { continue; }
        let Some(url) = f.downloads.first() else { continue };
        jobs.push(crate::download::Job::new(url, game.join(&f.path)).sha1(f.hashes.get("sha1").cloned()).size(f.file_size));
        let kind = if f.path.starts_with("resourcepacks/") { Kind::ResourcePack } else if f.path.starts_with("shaderpacks/") { Kind::Shader } else { Kind::Mod };
        manifest.items.push(Installed {
            source: Source::Modrinth, project_id: String::new(), version_id: String::new(), version_name: String::new(),
            title: f.path.rsplit('/').next().unwrap_or(&f.path).to_string(), kind, path: f.path.clone(), dependency: false, locked: false, icon: None,
        });
    }
    download_all(&c.http, jobs, 12, None).await?;
    extract_prefix(&mut z, "overrides", &game, file)?;
    extract_prefix(&mut z, "client-overrides", &game, file)?;
    // Tie the pack's files back to their Modrinth projects so they can be updated.
    super::identify_modrinth(&c.http, &mut manifest, &game).await;
    manifest.save(paths, &inst)?;
    Ok(Imported { instance: inst, manual: vec![] })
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

pub async fn import_curseforge(c: &Content, paths: &Paths, file: &Path, source: Option<String>) -> Result<Imported> {
    let client = c.cf()?;
    let mut z = open_zip(file)?;
    let m: CfManifest = serde_json::from_slice(&read_entry(&mut z, "manifest.json", file)?)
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
    let mut inst = Instance::new(paths, &m.name, &m.minecraft.version, loader);
    inst.source = source;
    inst.save(paths)?;
    let game = inst.game_dir(paths);

    let ids: Vec<u64> = m.files.iter().filter(|f| f.required).map(|f| f.file_id).collect();
    let files = client.files_by_id(&ids).await?;
    // Decide folders from each project's class (mod / resource pack / shader).
    let class_of = class_lookup(&client, &files.iter().filter_map(|f| f.project_id.parse().ok()).collect::<Vec<u64>>()).await.unwrap_or_default();

    let mut jobs = vec![];
    let mut manual = vec![];
    let mut manifest = Manifest::default();
    for f in &files {
        let kind = match class_of.get(&f.project_id).copied() { Some(12) => Kind::ResourcePack, Some(6552) => Kind::Shader, _ => Kind::Mod };
        let rel = format!("{}/{}", kind.folder(), f.filename);
        match &f.url {
            Some(url) => jobs.push(c.job(url, game.join(&rel), f)),
            None => manual.push((f.filename.clone(), f.page.clone())),
        }
        manifest.items.push(Installed { source: Source::CurseForge, project_id: f.project_id.clone(), version_id: f.version_id.clone(),
            version_name: f.version_name.clone(), title: f.version_name.clone(), kind, path: rel, dependency: false, locked: false, icon: None });
    }
    download_all(&c.http, jobs, 12, None).await?;
    extract_prefix(&mut z, m.overrides.as_deref().unwrap_or("overrides"), &game, file)?;
    manifest.save(paths, &inst)?;
    Ok(Imported { instance: inst, manual })
}

async fn class_lookup(client: &curseforge::Client<'_>, ids: &[u64]) -> Result<std::collections::HashMap<String, u32>> {
    let url = "https://api.curseforge.com/v1/mods";
    let resp = client.http.client.post(url).header("x-api-key", client.key).json(&serde_json::json!({ "modIds": ids }))
        .send().await.map_err(|e| crate::http::net_err(url, e))?;
    let r: serde_json::Value = crate::http::Http::check(url, resp).await?.json().await.map_err(|e| crate::http::net_err(url, e))?;
    Ok(r["data"].as_array().map(|a| a.iter().filter_map(|m| Some((m["id"].as_u64()?.to_string(), m["classId"].as_u64()? as u32))).collect()).unwrap_or_default())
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
    let url = f.url.clone().ok_or_else(|| Error::Other(format!("The author only allows downloading this pack from {}", f.page)))?;
    let dest = paths.cache().join("modpacks").join(&f.filename);
    download_all(&c.http, vec![c.job(&url, dest.clone(), &f)], 1, None).await?;
    let tag = Some(format!("{}:{}:{}", match source { Source::Modrinth => "modrinth", Source::CurseForge => "curseforge" }, project, f.version_id));
    let r = match source {
        Source::Modrinth => import_mrpack(c, paths, &dest, tag).await,
        Source::CurseForge => import_curseforge(c, paths, &dest, tag).await,
    };
    let _ = std::fs::remove_file(&dest);
    r
}

/// Import a pack file the user picked, detecting the format.
pub async fn import_file(c: &Content, paths: &Paths, file: &Path) -> Result<Imported> {
    let mut z = open_zip(file)?;
    if z.by_name("modrinth.index.json").is_ok() { return import_mrpack(c, paths, file, None).await; }
    if z.by_name("manifest.json").is_ok() { return import_curseforge(c, paths, file, None).await; }
    Err(Error::Other("That file isn't a Modrinth (.mrpack) or CurseForge modpack.".into()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn rejects_escaping_paths() {
        assert!(super::safe_rel("mods/a.jar"));
        assert!(!super::safe_rel("../evil.jar"));
        assert!(!super::safe_rel("/etc/passwd"));
        assert!(!super::safe_rel("mods//a.jar"));
        assert!(!super::safe_rel("C:/x"));
    }
}
