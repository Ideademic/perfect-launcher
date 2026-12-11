//! The files of a custom source: the same JSON shapes as Modrinth's v2 API,
//! stored as static files (see SOURCES.md at the repository root).
//!
//! ```text
//! source.json                     SourceMeta
//! index.json                      Index (search hits for every project)
//! projects/<id>.json              Project
//! projects/<id>/versions.json     [Version]
//! ```

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// The format version this launcher reads.
pub const FORMAT: u32 = 1;

fn release() -> String { "release".into() }

/// `source.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SourceMeta {
    #[serde(default)]
    pub format: u32,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// A palette color name ("mint", "lavender", ...) suggested for the source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
}

/// `index.json`: one search hit per project.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Index {
    #[serde(default)]
    pub format: u32,
    pub projects: Vec<IndexHit>,
}

/// A project in `index.json`, shaped like a Modrinth search hit.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct IndexHit {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub icon_url: Option<String>,
    pub project_type: String,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub categories: Vec<String>,
    /// Minecraft versions.
    #[serde(default)]
    pub versions: Vec<String>,
    /// Changes whenever the project or its versions change; the launcher
    /// re-reads a project only when this differs from what it has.
    #[serde(default)]
    pub date_modified: String,
    /// "java" (the default) or "horizon": which game the project is for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
}

/// `projects/<id>.json`, shaped like Modrinth's Project.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Project {
    pub id: String,
    pub slug: String,
    pub title: String,
    /// The one-line summary.
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub body: String,
    pub project_type: String,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub loaders: Vec<String>,
    #[serde(default)]
    pub game_versions: Vec<String>,
    /// An https/data: URL, or a path in the repository (read with the source's key and inlined).
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    pub downloads: u64,
    /// Not in Modrinth's Project (it has a team); shown in search results.
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub source_url: Option<String>,
    #[serde(default)]
    pub wiki_url: Option<String>,
    #[serde(default)]
    pub issues_url: Option<String>,
    /// Modrinth's "required" / "optional" / "unsupported"; informational.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_side: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_side: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discord_url: Option<String>,
    /// Modrinth's license object (`{"id": "MIT", "name": "", "url": null}`); informational.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<License>,
    #[serde(default)]
    pub published: String,
    #[serde(default)]
    pub updated: String,
    /// "java" (the default) or "horizon": which game the project is for (SOURCES.md, "Horizon content").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
}

/// The platform a project's `platform` field names (Java when left out).
pub fn platform_of(p: Option<&str>) -> crate::content::Platform {
    if p == Some("horizon") { crate::content::Platform::Horizon } else { crate::content::Platform::Java }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct License {
    /// An SPDX id ("MIT", "LGPL-3.0-only") or "LicenseRef-..." for others.
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub url: Option<String>,
}

/// An element of `projects/<id>/versions.json`, shaped like Modrinth's Version.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Version {
    pub id: String,
    pub project_id: String,
    #[serde(default)]
    pub name: String,
    pub version_number: String,
    #[serde(default)]
    pub changelog: String,
    #[serde(default)]
    pub game_versions: Vec<String>,
    #[serde(default)]
    pub loaders: Vec<String>,
    #[serde(default = "release")]
    pub version_type: String,
    #[serde(default)]
    pub date_published: String,
    #[serde(default)]
    pub dependencies: Vec<Dependency>,
    pub files: Vec<VersionFile>,
    /// Horizon projects: a native mod (Rust source the game is built with).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub native: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Dependency {
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub version_id: Option<String>,
    #[serde(default)]
    pub file_name: Option<String>,
    /// "required", "optional", "incompatible" or "embedded".
    pub dependency_type: String,
    /// Where `project_id` lives: "modrinth", "curseforge", or left out for
    /// this source. `project_id: "modrinth:P7dR8mSH"` means the same.
    #[serde(default)]
    pub source: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct VersionFile {
    /// Absolute URL; can be anywhere (GitHub Releases, a CDN, ...).
    pub url: String,
    pub filename: String,
    #[serde(default)]
    pub primary: bool,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub hashes: Hashes,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Hashes {
    #[serde(default)]
    pub sha1: Option<String>,
    #[serde(default)]
    pub sha512: Option<String>,
    /// Optional; Horizon projects may give it (Horizon's own registry pins SHA-256).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

/// Where a dependency lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DepTarget { Same(String), Modrinth(String), CurseForge(String) }

impl Dependency {
    pub fn target(&self) -> Option<DepTarget> {
        let id = self.project_id.as_deref().filter(|p| !p.is_empty())?;
        let (src, id) = match (self.source.as_deref(), id.split_once(':')) {
            (Some(s), _) => (s, id),
            (None, Some((s @ ("modrinth" | "curseforge"), rest))) => (s, rest),
            _ => ("", id),
        };
        Some(match src { "modrinth" => DepTarget::Modrinth(id.into()), "curseforge" => DepTarget::CurseForge(id.into()), _ => DepTarget::Same(id.into()) })
    }
}

/// Project types this launcher understands.
pub const PROJECT_TYPES: [&str; 6] = ["mod", "modpack", "resourcepack", "shader", "datapack", "plugin"];
const LOADERS: [&str; 13] = ["fabric", "quilt", "forge", "neoforge", "minecraft", "datapack", "iris", "optifine", "canvas", "vanilla", "liteloader", "rift", "horizon"];

/// Project and version ids: letters, digits, '-', '_' and '.', up to 64.
pub fn valid_project_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id != "." && id != ".." && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn hex_of(s: &str, len: usize) -> bool { s.len() == len && s.chars().all(|c| c.is_ascii_hexdigit()) }

/// A problem found in a source's files.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Problem {
    /// "error" (the project or file can't be used) or "warning".
    pub level: String,
    /// The file, relative to the repository root.
    pub file: String,
    pub message: String,
}

impl Problem {
    pub fn error(file: impl Into<String>, message: impl Into<String>) -> Self { Problem { level: "error".into(), file: file.into(), message: message.into() } }
    pub fn warning(file: impl Into<String>, message: impl Into<String>) -> Self { Problem { level: "warning".into(), file: file.into(), message: message.into() } }
    pub fn is_error(&self) -> bool { self.level == "error" }
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}: {}: {}", self.level, self.file, self.message) }
}

pub fn check_meta(m: &SourceMeta) -> Vec<Problem> {
    let mut p = vec![];
    if m.format != FORMAT { p.push(Problem::error("source.json", format!("\"format\" must be {FORMAT} (it's {}).", m.format))); }
    if m.name.trim().is_empty() { p.push(Problem::error("source.json", "\"name\" is empty.")); }
    if let Some(c) = &m.color && !super::PALETTE.contains(&c.as_str()) {
        p.push(Problem::warning("source.json", format!("\"color\" \"{c}\" isn't one of: {}.", super::PALETTE.join(", "))));
    }
    p
}

pub fn check_index(ix: &Index) -> Vec<Problem> {
    let mut p = vec![];
    let f = "index.json";
    if ix.format != FORMAT { p.push(Problem::error(f, format!("\"format\" must be {FORMAT} (it's {}).", ix.format))); }
    let (mut ids, mut slugs) = (HashSet::new(), HashSet::new());
    for h in &ix.projects {
        if !valid_project_id(&h.project_id) { p.push(Problem::error(f, format!("project_id \"{}\" may only use letters, digits, '-', '_' and '.'.", h.project_id))); }
        if !ids.insert(h.project_id.as_str()) { p.push(Problem::error(f, format!("project_id \"{}\" is listed twice.", h.project_id))); }
        if !slugs.insert(h.slug.to_lowercase()) { p.push(Problem::error(f, format!("slug \"{}\" is used twice.", h.slug))); }
        if h.slug.contains(['/', '\\', ':']) || h.slug.is_empty() { p.push(Problem::error(f, format!("slug \"{}\" is empty or has '/', '\\' or ':'.", h.slug))); }
        if !PROJECT_TYPES.contains(&h.project_type.as_str()) {
            p.push(Problem::error(f, format!("{}: project_type \"{}\" isn't one of {}.", h.project_id, h.project_type, PROJECT_TYPES.join(", "))));
        }
        if h.title.trim().is_empty() { p.push(Problem::warning(f, format!("{}: title is empty.", h.project_id))); }
        if h.date_modified.is_empty() {
            p.push(Problem::warning(f, format!("{}: no date_modified, so the launcher re-reads this project on every refresh.", h.project_id)));
        }
    }
    p
}

/// Check one project's files. `same` are the project ids in this source
/// (for dependencies). Returns problems; any error means the project is skipped.
pub fn check_project(hit: &IndexHit, project: &Project, versions: &[Version], same: &HashSet<&str>) -> Vec<Problem> {
    let pf = format!("projects/{}.json", hit.project_id);
    let vf = format!("projects/{}/versions.json", hit.project_id);
    let mut p = vec![];
    if project.id != hit.project_id { p.push(Problem::error(&pf, format!("\"id\" is \"{}\" but index.json lists it as \"{}\".", project.id, hit.project_id))); }
    if project.slug != hit.slug { p.push(Problem::warning(&pf, format!("\"slug\" \"{}\" differs from index.json's \"{}\".", project.slug, hit.slug))); }
    if project.project_type != hit.project_type { p.push(Problem::error(&pf, format!("\"project_type\" \"{}\" differs from index.json's \"{}\".", project.project_type, hit.project_type))); }
    if let Some(pl) = project.platform.as_deref() && !matches!(pl, "java" | "horizon") {
        p.push(Problem::error(&pf, format!("\"platform\" \"{pl}\" must be \"java\" or \"horizon\".")));
    }
    if hit.platform.as_deref().unwrap_or("java") != project.platform.as_deref().unwrap_or("java") {
        p.push(Problem::error(&pf, format!("\"platform\" differs from index.json's for {}.", hit.project_id)));
    }
    let horizon = project.platform.as_deref() == Some("horizon");
    if horizon && project.project_type == "plugin" { p.push(Problem::error(&pf, "Horizon projects can't be plugins.")); }
    if let Some(i) = project.icon_url.as_deref().filter(|i| !i.is_empty())
        && !(i.starts_with("https://") || i.starts_with("data:image/")) && !super::super::modpack::safe_rel(i) {
            p.push(Problem::warning(&pf, format!("icon_url \"{i}\" should be https://, data:image/… or a path in the repository.")));
        }
    if versions.is_empty() { p.push(Problem::warning(&vf, "No versions: nothing can be installed.")); }
    let mut vids = HashSet::new();
    for v in versions {
        let at = |m: String| format!("version {}: {m}", if v.id.is_empty() { &v.version_number } else { &v.id });
        if !valid_project_id(&v.id) { p.push(Problem::error(&vf, at(format!("id \"{}\" may only use letters, digits, '-', '_' and '.'.", v.id)))); }
        if !vids.insert(v.id.as_str()) { p.push(Problem::error(&vf, at("this id is used twice.".into()))); }
        if v.project_id != hit.project_id { p.push(Problem::error(&vf, at(format!("project_id is \"{}\", not \"{}\".", v.project_id, hit.project_id)))); }
        if v.version_number.trim().is_empty() { p.push(Problem::error(&vf, at("version_number is empty.".into()))); }
        if chrono::DateTime::parse_from_rfc3339(&v.date_published).is_err() {
            p.push(Problem::warning(&vf, at("date_published isn't an RFC 3339 date (like 2025-06-01T12:00:00Z), so it sorts last.".into())));
        }
        if !matches!(v.version_type.as_str(), "release" | "beta" | "alpha") { p.push(Problem::warning(&vf, at(format!("version_type \"{}\" isn't release, beta or alpha.", v.version_type)))); }
        if v.game_versions.is_empty() && hit.project_type != "modpack" { p.push(Problem::warning(&vf, at("no game_versions: it shows for every Minecraft version.".into()))); }
        for l in &v.loaders {
            if !LOADERS.contains(&l.as_str()) { p.push(Problem::warning(&vf, at(format!("loader \"{l}\" isn't one the launcher knows.")))); }
        }
        if hit.project_type == "mod" && v.loaders.is_empty() && !horizon { p.push(Problem::warning(&vf, at("no loaders: it shows for every mod loader.".into()))); }
        if horizon && !v.loaders.iter().any(|l| l == "horizon") { p.push(Problem::warning(&vf, at("a Horizon project's versions should list the loader \"horizon\".".into()))); }
        if !horizon && v.loaders.iter().any(|l| l == "horizon") { p.push(Problem::warning(&vf, at("lists the loader \"horizon\" but the project isn't marked \"platform\": \"horizon\".".into()))); }
        if v.native && !horizon { p.push(Problem::warning(&vf, at("\"native\" only means something for Horizon mods.".into()))); }
        if v.files.is_empty() { p.push(Problem::error(&vf, at("no files.".into()))); }
        if v.files.len() > 1 && v.files.iter().filter(|f| f.primary).count() != 1 {
            p.push(Problem::warning(&vf, at("several files but not exactly one \"primary\": the first one is used.".into())));
        }
        for f in &v.files {
            let ok_url = url::Url::parse(&f.url).ok().is_some_and(|u| u.scheme() == "https" || (u.scheme() == "http" && matches!(u.host_str(), Some("127.0.0.1" | "localhost"))));
            if !ok_url { p.push(Problem::error(&vf, at(format!("file url \"{}\" must be an absolute https:// address.", f.url)))); }
            if f.filename.is_empty() || f.filename.contains(['/', '\\']) || f.filename.starts_with('.') {
                p.push(Problem::error(&vf, at(format!("filename \"{}\" must be a plain file name.", f.filename))));
            }
            if horizon && hit.project_type == "mod" && !f.filename.ends_with(".hmod") {
                p.push(Problem::warning(&vf, at(format!("{}: Horizon mods should be .hmod files.", f.filename))));
            }
            if let Some(h) = f.hashes.sha256.as_deref().filter(|h| !h.is_empty()) && !hex_of(h, 64) {
                p.push(Problem::error(&vf, at(format!("{}: sha256 must be 64 hex digits.", f.filename))));
            }
            let sha1 = f.hashes.sha1.as_deref().filter(|h| !h.is_empty());
            let sha512 = f.hashes.sha512.as_deref().filter(|h| !h.is_empty());
            if let Some(h) = sha1 && !hex_of(h, 40) { p.push(Problem::error(&vf, at(format!("{}: sha1 must be 40 hex digits.", f.filename)))); }
            if let Some(h) = sha512 && !hex_of(h, 128) { p.push(Problem::error(&vf, at(format!("{}: sha512 must be 128 hex digits.", f.filename)))); }
            if sha1.is_none() && sha512.is_none() && f.hashes.sha256.as_deref().is_none_or(str::is_empty) {
                p.push(Problem::warning(&vf, at(format!("{}: no hashes, so the download can't be verified and the file can't be recognised later.", f.filename))));
            }
            if f.size == 0 { p.push(Problem::warning(&vf, at(format!("{}: size is missing.", f.filename)))); }
            if hit.project_type == "modpack" && !horizon && !f.filename.ends_with(".mrpack") {
                p.push(Problem::warning(&vf, at(format!("{}: modpack files should be .mrpack files.", f.filename))));
            }
        }
        for d in &v.dependencies {
            if !matches!(d.dependency_type.as_str(), "required" | "optional" | "incompatible" | "embedded") {
                p.push(Problem::warning(&vf, at(format!("dependency_type \"{}\" isn't required, optional, incompatible or embedded.", d.dependency_type))));
            }
            match d.target() {
                None if d.version_id.is_none() => p.push(Problem::warning(&vf, at("a dependency has no project_id.".into()))),
                Some(DepTarget::Same(id)) if !same.contains(id.as_str()) => {
                    let level = if d.dependency_type == "required" { Problem::error } else { Problem::warning };
                    p.push(level(vf.clone(), at(format!("depends on \"{id}\", which isn't in this source (for Modrinth or CurseForge add \"source\": \"modrinth\" or \"curseforge\")."))));
                }
                _ => {}
            }
            if let Some(s) = d.source.as_deref() && !matches!(s, "modrinth" | "curseforge") {
                p.push(Problem::warning(&vf, at(format!("dependency source \"{s}\" should be \"modrinth\", \"curseforge\" or left out."))));
            }
        }
    }
    p
}

/// Every file hash in the given versions → (project id, version id).
pub fn hash_index<'a>(versions: impl Iterator<Item = &'a Version>) -> HashMap<String, (String, String)> {
    let mut m = HashMap::new();
    for v in versions {
        for f in &v.files {
            for h in [&f.hashes.sha1, &f.hashes.sha512].into_iter().flatten() {
                m.entry(h.to_lowercase()).or_insert_with(|| (v.project_id.clone(), v.id.clone()));
            }
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dependency_targets() {
        let d = |p: &str, s: Option<&str>| Dependency { project_id: Some(p.into()), dependency_type: "required".into(), source: s.map(String::from), ..Default::default() };
        assert_eq!(d("abc", None).target(), Some(DepTarget::Same("abc".into())));
        assert_eq!(d("P7dR8mSH", Some("modrinth")).target(), Some(DepTarget::Modrinth("P7dR8mSH".into())));
        assert_eq!(d("modrinth:P7dR8mSH", None).target(), Some(DepTarget::Modrinth("P7dR8mSH".into())));
        assert_eq!(d("curseforge:306612", None).target(), Some(DepTarget::CurseForge("306612".into())));
        assert_eq!(Dependency { dependency_type: "required".into(), ..Default::default() }.target(), None);
    }

    #[test]
    fn reads_modrinth_shaped_json() {
        // A real Modrinth version object (trimmed) parses as-is.
        let v: Version = serde_json::from_str(r#"{"id":"IZskON6d","project_id":"AANobbMI","author_id":"x","featured":false,"name":"Sodium 0.6",
            "version_number":"mc1.21.4-0.6.5-fabric","changelog":"","date_published":"2025-01-01T00:00:00Z","downloads":5,"version_type":"release",
            "status":"listed","game_versions":["1.21.4"],"loaders":["fabric"],"dependencies":[{"version_id":null,"project_id":"P7dR8mSH","file_name":null,"dependency_type":"optional"}],
            "files":[{"hashes":{"sha1":"aa","sha512":"bb"},"url":"https://cdn.modrinth.com/a.jar","filename":"a.jar","primary":true,"size":3,"file_type":null}]}"#).unwrap();
        assert_eq!((v.files[0].hashes.sha512.as_deref(), v.dependencies[0].target()), (Some("bb"), Some(DepTarget::Same("P7dR8mSH".into()))));
    }

    #[test]
    fn validation_finds_problems() {
        let hit = IndexHit { project_id: "a".into(), slug: "a".into(), title: "A".into(), project_type: "mod".into(), date_modified: "1".into(), ..Default::default() };
        let project = Project { id: "a".into(), slug: "a".into(), title: "A".into(), project_type: "mod".into(), ..Default::default() };
        let good = Version {
            id: "v1".into(), project_id: "a".into(), version_number: "1.0".into(), version_type: "release".into(), date_published: "2025-01-01T00:00:00Z".into(),
            game_versions: vec!["1.21.4".into()], loaders: vec!["fabric".into()],
            files: vec![VersionFile { url: "https://github.com/me/x/releases/download/t/a.jar".into(), filename: "a.jar".into(), primary: true, size: 3,
                hashes: Hashes { sha1: Some("a".repeat(40)), sha512: None, sha256: None } }],
            dependencies: vec![Dependency { project_id: Some("P7dR8mSH".into()), source: Some("modrinth".into()), dependency_type: "required".into(), ..Default::default() }],
            ..Default::default()
        };
        let same: HashSet<&str> = ["a"].into();
        assert!(check_project(&hit, &project, std::slice::from_ref(&good), &same).is_empty());
        let mut bad = good.clone();
        bad.files[0].url = "files/a.jar".into();
        bad.files[0].hashes.sha1 = Some("xyz".into());
        bad.dependencies[0].source = None;
        bad.dependencies[0].project_id = Some("missing".into());
        let p = check_project(&hit, &project, &[bad], &same);
        let errors: Vec<&str> = p.iter().filter(|p| p.is_error()).map(|p| p.message.as_str()).collect();
        assert_eq!(errors.len(), 3, "{errors:?}");
        assert!(errors.iter().any(|m| m.contains("absolute https")) && errors.iter().any(|m| m.contains("40 hex")) && errors.iter().any(|m| m.contains("\"missing\"")));

        let ix = Index { format: 1, projects: vec![hit.clone(), IndexHit { project_type: "thing".into(), slug: "A".into(), ..hit }] };
        let p = check_index(&ix);
        assert!(p.iter().any(|p| p.message.contains("listed twice")) && p.iter().any(|p| p.message.contains("used twice")) && p.iter().any(|p| p.message.contains("\"thing\"")));
        assert!(check_meta(&SourceMeta { format: 2, name: " ".into(), ..Default::default() }).len() == 2);
    }
}
