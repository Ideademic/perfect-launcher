//! What Perfect Source Tool reads from a file someone adds as a version:
//! hashes and size, and from inside the file its kind, version number,
//! loaders and Minecraft versions (fabric.mod.json, quilt.mod.json,
//! mods.toml / neoforge.mods.toml, pack.mcmeta, modrinth.index.json).
//! Version ranges become concrete versions from Mojang's version list.

use crate::meta::VersionEntry;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use sha2::Digest as _;
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

/// A dependency the file names that's on Modrinth (or in this source).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SuggestedDep {
    /// "modrinth", or None for a project in this source.
    pub source: Option<String>,
    pub project_id: String,
    pub title: String,
    pub dependency_type: String,
}

/// What was found in a file.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct FileInfo {
    pub path: String,
    pub filename: String,
    pub size: u64,
    pub sha1: String,
    pub sha512: String,
    /// SHA-256 (what Horizon content is checked with).
    #[serde(default)]
    pub sha256: String,
    /// "horizon" for Horizon content (a horizon-mod.toml inside, or an .hshader); None: Java.
    #[serde(default)]
    pub platform: Option<String>,
    /// A Horizon native mod (`[native]` in horizon-mod.toml): compiled into the game.
    #[serde(default)]
    pub native: bool,
    /// A project type ("mod", "resourcepack", "shader", "datapack", "modpack"), when it's clear.
    pub project_type: Option<String>,
    /// The mod's id (fabric.mod.json / mods.toml).
    pub mod_id: Option<String>,
    pub name: Option<String>,
    pub version_number: Option<String>,
    pub description: Option<String>,
    pub loaders: Vec<String>,
    /// Concrete Minecraft versions, oldest first.
    pub game_versions: Vec<String>,
    /// The Minecraft requirement as written in the file (">=1.21 <1.21.2", "[1.20.1,1.21)", "pack_format 46").
    pub requirement: Option<String>,
    /// Required mod ids that aren't the game, a loader or a known library.
    pub depends: Vec<String>,
    pub suggested: Vec<SuggestedDep>,
    /// A modpack's file count.
    pub pack_files: Option<usize>,
    /// The icon inside the file, as a data: URL.
    pub icon: Option<String>,
    /// Things worth checking by hand.
    pub notes: Vec<String>,
}

/// Mod ids of well-known libraries → (Modrinth project id, title).
fn known_library(id: &str) -> Option<(&'static str, &'static str)> {
    let id = id.to_lowercase();
    Some(match id.as_str() {
        "fabric-api" | "fabric" => ("P7dR8mSH", "Fabric API"),
        s if s.starts_with("fabric-") && (s.ends_with("-v0") || s.ends_with("-v1") || s.ends_with("-v2") || s.ends_with("-v3") || s.ends_with("-api") || s.contains("-api-")) && s != "fabric-language-kotlin" => ("P7dR8mSH", "Fabric API"),
        "fabric-language-kotlin" => ("Ha28R6CL", "Fabric Language Kotlin"),
        "quilted_fabric_api" | "qsl" => ("qvIfYCYJ", "QFAPI / QSL"),
        "modmenu" => ("mOgUt4GM", "Mod Menu"),
        "cloth-config" | "cloth-config2" | "cloth_config" => ("9s6osm5g", "Cloth Config API"),
        "architectury" => ("lhGA9TYQ", "Architectury API"),
        "kotlinforforge" => ("ordsPcFz", "Kotlin for Forge"),
        "geckolib" => ("8BmcQJ2H", "GeckoLib"),
        "yet_another_config_lib_v3" | "yacl" => ("1eAoo2KR", "YetAnotherConfigLib"),
        _ => return None,
    })
}

/// The game, loaders and Java: never dependencies to list.
fn builtin_dep(id: &str) -> bool {
    matches!(id.to_lowercase().as_str(), "minecraft" | "java" | "fabricloader" | "fabric-loader" | "quilt_loader" | "quilt-loader" | "forge" | "neoforge" | "javafml" | "mixinextras")
}

/// Look inside the file at `path`. `versions` is Mojang's version list (newest first).
pub fn inspect(path: &Path, versions: &[VersionEntry]) -> Result<FileInfo> {
    let data = std::fs::read(path).map_err(|source| Error::Io { path: path.to_path_buf(), source })?;
    let filename = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut info = FileInfo {
        path: path.display().to_string(), filename: filename.clone(), size: data.len() as u64,
        sha1: hex::encode(sha1::Sha1::digest(&data)), sha512: hex::encode(sha2::Sha512::digest(&data)),
        sha256: hex::encode(sha2::Sha256::digest(&data)), ..Default::default()
    };
    // Horizon shaders are their own format: only the extension says what they are.
    if filename.to_ascii_lowercase().ends_with(".hshader") {
        info.project_type = Some("shader".into());
        info.platform = Some("horizon".into());
        info.loaders = vec!["horizon".into()];
        info.game_versions = vec![crate::horizon::FALLBACK_MINECRAFT.into()];
        info.notes.push("A Horizon shader: check the Minecraft version it's for.".into());
        return Ok(info);
    }
    let Ok(mut zip) = zip::ZipArchive::new(std::io::Cursor::new(&data)) else {
        info.notes.push(format!("{filename} isn't a zip or jar file, so nothing could be read from inside it."));
        return Ok(info);
    };
    let names: Vec<String> = zip.file_names().filter_map(|n| n.ok().map(|n| n.to_string())).collect();
    let has = |n: &str| names.iter().any(|x| x == n);
    let dir = |p: &str| names.iter().any(|x| x.starts_with(p));
    let mut text = |n: &str| -> Option<String> {
        let mut s = String::new();
        zip.by_name(n).ok()?.read_to_string(&mut s).ok()?;
        Some(s)
    };
    let mut mc: Option<McSpec> = None;
    let mut deps: Vec<String> = vec![];

    // A Horizon mod (.hmod): horizon-mod.toml says everything.
    if let Some(m) = text("horizon-mod.toml").map(|s| crate::horizon::hmod::parse_manifest(&s)) {
        let m = m.map_err(|e| Error::Other(format!("{filename}'s horizon-mod.toml doesn't read: {e}")))?;
        info.project_type = Some("mod".into());
        info.platform = Some("horizon".into());
        info.loaders = vec!["horizon".into()];
        info.mod_id = Some(m.id.clone());
        info.name = Some(m.name.clone()).filter(|n| !n.is_empty());
        info.version_number = Some(m.version.clone()).filter(|v| !v.is_empty());
        info.depends = m.dependencies.keys().filter(|d| !matches!(d.as_str(), "horizon" | "minecraft")).cloned().collect();
        let game = m.native.as_ref().map(|n| n.game.clone()).filter(|g| !g.is_empty());
        info.native = m.native.is_some();
        info.game_versions = vec![game.unwrap_or_else(|| crate::horizon::FALLBACK_MINECRAFT.into())];
        if info.native { info.notes.push("A native mod: Horizon is built with it on each player's computer the first time.".into()); }
        return Ok(info);
    }

    if let Some(j) = text("modrinth.index.json").and_then(|s| lenient_json(&s)) {
        info.project_type = Some("modpack".into());
        info.name = j["name"].as_str().map(String::from);
        info.version_number = j["versionId"].as_str().map(String::from);
        info.description = j["summary"].as_str().map(String::from);
        info.pack_files = j["files"].as_array().map(Vec::len);
        let d = &j["dependencies"];
        if let Some(v) = d["minecraft"].as_str() { mc = Some(McSpec::Exact(v.to_string())); }
        for (key, loader) in [("fabric-loader", "fabric"), ("quilt-loader", "quilt"), ("forge", "forge"), ("neoforge", "neoforge")] {
            if d.get(key).is_some() { info.loaders.push(loader.into()); }
        }
    } else if has("fabric.mod.json") || has("quilt.mod.json") {
        info.project_type = Some("mod".into());
        if let Some(j) = text("fabric.mod.json").and_then(|s| lenient_json(&s)) {
            info.loaders.push("fabric".into());
            info.mod_id = j["id"].as_str().map(String::from);
            info.name = j["name"].as_str().map(String::from);
            info.version_number = j["version"].as_str().map(String::from);
            info.description = j["description"].as_str().map(String::from);
            if let Some(d) = j["depends"].as_object() {
                for (k, v) in d {
                    if k == "minecraft" { mc = Some(McSpec::Fabric(strings(v))); } else { deps.push(k.clone()); }
                }
            }
        }
        if let Some(j) = text("quilt.mod.json").and_then(|s| lenient_json(&s)) {
            info.loaders.push("quilt".into());
            let q = &j["quilt_loader"];
            info.mod_id = info.mod_id.take().or_else(|| q["id"].as_str().map(String::from));
            info.name = info.name.take().or_else(|| q["metadata"]["name"].as_str().map(String::from));
            info.version_number = info.version_number.take().or_else(|| q["version"].as_str().map(String::from));
            info.description = info.description.take().or_else(|| q["metadata"]["description"].as_str().map(String::from));
            for d in q["depends"].as_array().into_iter().flatten() {
                let (id, v) = match d { serde_json::Value::String(s) => (s.clone(), serde_json::Value::Null), o => (o["id"].as_str().unwrap_or_default().to_string(), o["versions"].clone()) };
                if id == "minecraft" { if mc.is_none() && !v.is_null() { mc = Some(McSpec::Fabric(strings(&v))); } }
                else if !id.is_empty() && !d["optional"].as_bool().unwrap_or(false) { deps.push(id); }
            }
        }
    } else if let Some((file, t)) = ["META-INF/neoforge.mods.toml", "META-INF/mods.toml"].into_iter().find_map(|f| text(f).map(|t| (f, t))) {
        info.project_type = Some("mod".into());
        let tables = toml_tables(&t);
        let first_mod = tables.iter().find(|(h, _)| h == "mods");
        if let Some((_, m)) = first_mod {
            info.mod_id = m.get("modId").cloned();
            info.name = m.get("displayName").cloned();
            info.description = m.get("description").map(|d| d.trim().to_string());
            info.version_number = m.get("version").cloned();
        }
        let mut neo = file.contains("neoforge");
        for (h, kv) in &tables {
            if !h.starts_with("dependencies.") { continue; }
            let id = kv.get("modId").cloned().unwrap_or_default();
            let required = kv.get("mandatory").map(|m| m == "true").or_else(|| kv.get("type").map(|t| t.eq_ignore_ascii_case("required"))).unwrap_or(true);
            if id == "neoforge" { neo = true; }
            if id == "minecraft" { if let Some(r) = kv.get("versionRange") { mc = Some(McSpec::Maven(r.clone())); } }
            else if required && !id.is_empty() { deps.push(id); }
        }
        info.loaders.push(if neo { "neoforge" } else { "forge" }.into());
        if info.version_number.as_deref().is_some_and(|v| v.contains("${")) {
            info.version_number = text("META-INF/MANIFEST.MF").and_then(|m| m.lines().find_map(|l| l.strip_prefix("Implementation-Version:").map(|v| v.trim().to_string())));
        }
    } else if has("pack.mcmeta") || dir("shaders/") {
        let datapack = dir("data/") && !dir("assets/");
        info.project_type = Some(if dir("shaders/") && !has("pack.mcmeta") { "shader" } else if datapack { "datapack" } else { "resourcepack" }.into());
        info.loaders = match info.project_type.as_deref() { Some("shader") => vec!["iris".into(), "optifine".into()], Some("datapack") => vec!["datapack".into()], _ => vec!["minecraft".into()] };
        if let Some(j) = text("pack.mcmeta").and_then(|s| lenient_json(&s)) {
            let p = &j["pack"];
            info.description = p["description"].as_str().map(String::from).filter(|d| !d.trim().is_empty());
            let fmt = |v: &serde_json::Value| -> Option<u32> { v.as_u64().map(|n| n as u32).or_else(|| v.as_f64().map(|f| f as u32)).or_else(|| v.as_array()?.first()?.as_u64().map(|n| n as u32)) };
            let (mut lo, mut hi) = (fmt(&p["pack_format"]), fmt(&p["pack_format"]));
            match &p["supported_formats"] {
                serde_json::Value::Array(a) if a.len() == 2 => { lo = fmt(&a[0]); hi = fmt(&a[1]); }
                serde_json::Value::Object(o) => { lo = o.get("min_inclusive").and_then(fmt); hi = o.get("max_inclusive").and_then(fmt); }
                v => if let Some(n) = fmt(v) { lo = Some(n); hi = Some(n); },
            }
            if let Some(n) = fmt(&p["min_format"]) { lo = Some(n); }
            if let Some(n) = fmt(&p["max_format"]) { hi = Some(n); }
            if let (Some(lo), Some(hi)) = (lo.or(hi), hi.or(lo)) { mc = Some(McSpec::PackFormat { datapack, lo: lo.min(hi), hi: lo.max(hi) }); }
        }
    } else if filename.to_lowercase().ends_with(".jar") {
        info.project_type = Some("mod".into());
        info.notes.push("No fabric.mod.json, quilt.mod.json or mods.toml inside: check the loaders and Minecraft versions.".into());
    }

    if let Some(spec) = &mc {
        info.requirement = Some(spec.describe());
        info.game_versions = spec.resolve(versions);
        if info.game_versions.is_empty() { info.notes.push(format!("No Minecraft version matched “{}”: pick them by hand.", spec.describe())); }
        if let McSpec::PackFormat { datapack, hi, .. } = spec && *hi > newest_format(*datapack) {
            info.notes.push("This pack format is newer than the ones Perfect Launcher knows: add the newest Minecraft versions by hand.".into());
        }
    }
    let mut seen = std::collections::HashSet::new();
    for d in deps {
        if builtin_dep(&d) || info.mod_id.as_deref() == Some(d.as_str()) { continue; }
        match known_library(&d) {
            Some((id, title)) => if seen.insert(id) {
                info.suggested.push(SuggestedDep { source: Some("modrinth".into()), project_id: id.into(), title: title.into(), dependency_type: "required".into() });
            },
            None => if !info.depends.contains(&d) { info.depends.push(d) },
        }
    }
    if info.version_number.as_deref().is_some_and(|v| v.trim().is_empty() || v.contains("${")) { info.version_number = None; }
    let kind = match info.project_type.as_deref() { Some("mod") => Some(super::super::Kind::Mod), Some("resourcepack") => Some(super::super::Kind::ResourcePack), _ => None };
    if let Some(k) = kind { info.icon = super::super::icons::embedded_icon(path, k); }
    Ok(info)
}

fn lenient_json(s: &str) -> Option<serde_json::Value> {
    let s = s.trim_start_matches('\u{feff}');
    serde_json::from_str(s).ok().or_else(|| serde_json::from_str(&s.replace(['\n', '\r', '\t'], " ")).ok())
}

fn strings(v: &serde_json::Value) -> Vec<String> {
    match v {
        serde_json::Value::String(s) => vec![s.clone()],
        serde_json::Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
        _ => vec![],
    }
}

/// Tables of a mods.toml: (header, key → value). Root keys have header "".
/// Enough TOML for mods.toml: `[a]`, `[[a.b]]`, `key = "str" | 'str' | '''multi''' | bare`.
fn toml_tables(s: &str) -> Vec<(String, HashMap<String, String>)> {
    let mut out: Vec<(String, HashMap<String, String>)> = vec![(String::new(), HashMap::new())];
    let mut lines = s.lines();
    while let Some(line) = lines.next() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') { continue; }
        if l.starts_with('[') {
            let h = l.trim_start_matches('[').split(']').next().unwrap_or("").trim().replace(['"', '\''], "");
            out.push((h, HashMap::new()));
            continue;
        }
        let Some((k, v)) = l.split_once('=') else { continue };
        let (k, v) = (k.trim().trim_matches('"').to_string(), v.trim());
        let value = if let Some(q) = ["'''", "\"\"\""].into_iter().find(|q| v.starts_with(q)) {
            let rest = &v[3..];
            if let Some(end) = rest.find(q) { rest[..end].to_string() } else {
                let mut acc = rest.to_string();
                for more in lines.by_ref() {
                    if let Some(end) = more.find(q) { acc.push('\n'); acc.push_str(&more[..end]); break; }
                    acc.push('\n'); acc.push_str(more);
                }
                acc
            }
        } else if let Some(q) = ['"', '\''].into_iter().find(|q| v.starts_with(*q)) {
            v[1..].split(q).next().unwrap_or("").to_string()
        } else {
            v.split('#').next().unwrap_or("").trim().to_string()
        };
        out.last_mut().unwrap().1.insert(k, value);
    }
    out
}

/// How a file names its Minecraft versions.
#[derive(Debug, Clone, PartialEq)]
pub enum McSpec {
    /// One version id (modpacks).
    Exact(String),
    /// fabric.mod.json / quilt.mod.json predicates; any one may match.
    Fabric(Vec<String>),
    /// A Maven version range from mods.toml.
    Maven(String),
    /// pack.mcmeta formats.
    PackFormat { datapack: bool, lo: u32, hi: u32 },
}

impl McSpec {
    pub fn describe(&self) -> String {
        match self {
            McSpec::Exact(v) => v.clone(),
            McSpec::Fabric(v) => v.join(" || "),
            McSpec::Maven(r) => r.clone(),
            McSpec::PackFormat { lo, hi, .. } if lo == hi => format!("pack_format {lo}"),
            McSpec::PackFormat { lo, hi, .. } => format!("pack_format {lo}–{hi}"),
        }
    }

    /// The versions in `list` (Mojang's, newest first) that match, oldest first.
    /// Ranges match releases; an exact id matches any version.
    pub fn resolve(&self, list: &[VersionEntry]) -> Vec<String> {
        let mut out: Vec<String> = list.iter().filter(|v| {
            let release = v.kind == "release";
            match self {
                McSpec::Exact(x) => &v.id == x,
                McSpec::Fabric(preds) => preds.iter().any(|p| fabric_matches(p, &v.id, release)),
                McSpec::Maven(r) => release && maven_matches(r, &v.id),
                McSpec::PackFormat { datapack, lo, hi } => release && pack_formats(*datapack).iter()
                    .any(|(f, a, b)| (*lo..=*hi).contains(f) && cmp_mc(&v.id, a).is_ge() && cmp_mc(&v.id, b).is_le()),
            }
        }).map(|v| v.id.clone()).collect();
        out.reverse();
        out
    }
}

/// A release id as numbers: "1.21" → [1, 21]. None for snapshots and the like.
fn nums(v: &str) -> Option<Vec<u64>> {
    let v = v.trim();
    if v.is_empty() { return None; }
    v.split('.').map(|p| p.parse().ok()).collect()
}

/// Compare two release ids (missing parts are 0). Non-releases compare equal.
pub fn cmp_mc(a: &str, b: &str) -> std::cmp::Ordering {
    let (Some(mut x), Some(mut y)) = (nums(a), nums(b)) else { return std::cmp::Ordering::Equal };
    let n = x.len().max(y.len());
    x.resize(n, 0);
    y.resize(n, 0);
    x.cmp(&y)
}

/// One fabric.mod.json version predicate (space-separated terms, all must match).
fn fabric_matches(pred: &str, v: &str, release: bool) -> bool {
    let pred = pred.trim();
    if pred.is_empty() || pred == "*" { return release; }
    if pred == v { return true; }
    if !release { return false; }
    pred.split_whitespace().all(|term| {
        let (op, ver) = match term.find(|c: char| c.is_ascii_digit()) { Some(i) => term.split_at(i), None => return term == "*" };
        // "1.21-" / "1.21-alpha.1": the pre-release marker doesn't matter for releases.
        let ver = ver.split(['-', '+']).next().unwrap_or(ver);
        if ver.contains(['x', 'X', '*']) {
            let prefix: Vec<&str> = ver.split('.').take_while(|p| !matches!(*p, "x" | "X" | "*")).collect();
            let vs: Vec<&str> = v.split('.').collect();
            return op.is_empty() && prefix.iter().enumerate().all(|(i, p)| vs.get(i).is_some_and(|x| x == p));
        }
        if nums(ver).is_none() { return false; }
        let c = cmp_mc(v, ver);
        match op {
            "" | "=" => c.is_eq(),
            ">=" => c.is_ge(),
            ">" => c.is_gt(),
            "<=" => c.is_le(),
            "<" => c.is_lt(),
            "~" => {
                let n = nums(ver).unwrap_or_default();
                let upper = match n.as_slice() { [a] => vec![a + 1], [a, b, ..] => vec![*a, b + 1], [] => return false };
                c.is_ge() && cmp_mc(v, &upper.iter().map(u64::to_string).collect::<Vec<_>>().join(".")).is_lt()
            }
            "^" => {
                let n = nums(ver).unwrap_or_default();
                // Minecraft's "major" is effectively the second number (1.21 → 1.22).
                let upper = match n.as_slice() { [0, b, ..] => vec![0, b + 1], [a, ..] if *a > 1 => vec![a + 1], [a, b, ..] => vec![*a, b + 1], [a] => vec![a + 1], [] => return false };
                c.is_ge() && cmp_mc(v, &upper.iter().map(u64::to_string).collect::<Vec<_>>().join(".")).is_lt()
            }
            _ => false,
        }
    })
}

/// A Maven range ("[1.20.1,1.21)", "[1.21]", "[1.20,)", "1.20.1"); several are OR'ed.
fn maven_matches(range: &str, v: &str) -> bool {
    let r = range.replace(' ', "");
    if r.is_empty() || r == "*" { return true; }
    if !r.starts_with(['[', '(']) { return cmp_mc(v, &r).is_eq(); }
    let mut parts = vec![];
    let mut cur = String::new();
    for ch in r.chars() {
        cur.push(ch);
        if ch == ']' || ch == ')' { parts.push(std::mem::take(&mut cur)); }
    }
    parts.iter().any(|p| {
        let p = p.trim_start_matches(',');
        if p.len() < 2 { return false; }
        let (open, close) = (p.starts_with('['), p.ends_with(']'));
        let inner = &p[1..p.len() - 1];
        match inner.split_once(',') {
            None => cmp_mc(v, inner).is_eq(),
            Some((lo, hi)) => {
                let lo_ok = lo.is_empty() || if open { cmp_mc(v, lo).is_ge() } else { cmp_mc(v, lo).is_gt() };
                let hi_ok = hi.is_empty() || if close { cmp_mc(v, hi).is_le() } else { cmp_mc(v, hi).is_lt() };
                lo_ok && hi_ok
            }
        }
    })
}

/// pack_format → the releases that use it: (format, first, last).
fn pack_formats(datapack: bool) -> &'static [(u32, &'static str, &'static str)] {
    const RESOURCE: &[(u32, &str, &str)] = &[
        (1, "1.6.1", "1.8.9"), (2, "1.9", "1.10.2"), (3, "1.11", "1.12.2"), (4, "1.13", "1.14.4"), (5, "1.15", "1.16.1"),
        (6, "1.16.2", "1.16.5"), (7, "1.17", "1.17.1"), (8, "1.18", "1.18.2"), (9, "1.19", "1.19.2"), (12, "1.19.3", "1.19.3"),
        (13, "1.19.4", "1.19.4"), (15, "1.20", "1.20.1"), (18, "1.20.2", "1.20.2"), (22, "1.20.3", "1.20.4"), (32, "1.20.5", "1.20.6"),
        (34, "1.21", "1.21.1"), (42, "1.21.2", "1.21.3"), (46, "1.21.4", "1.21.4"), (55, "1.21.5", "1.21.5"), (63, "1.21.6", "1.21.6"),
        (64, "1.21.7", "1.21.8"), (69, "1.21.9", "1.21.10"),
    ];
    const DATA: &[(u32, &str, &str)] = &[
        (4, "1.13", "1.14.4"), (5, "1.15", "1.16.1"), (6, "1.16.2", "1.16.5"), (7, "1.17", "1.17.1"), (8, "1.18", "1.18.1"),
        (9, "1.18.2", "1.18.2"), (10, "1.19", "1.19.3"), (12, "1.19.4", "1.19.4"), (15, "1.20", "1.20.1"), (18, "1.20.2", "1.20.2"),
        (26, "1.20.3", "1.20.4"), (41, "1.20.5", "1.20.6"), (48, "1.21", "1.21.1"), (57, "1.21.2", "1.21.3"), (61, "1.21.4", "1.21.4"),
        (71, "1.21.5", "1.21.5"), (80, "1.21.6", "1.21.6"), (81, "1.21.7", "1.21.8"), (88, "1.21.9", "1.21.10"),
    ];
    if datapack { DATA } else { RESOURCE }
}

fn newest_format(datapack: bool) -> u32 { pack_formats(datapack).last().map(|r| r.0).unwrap_or(0) }

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn manifest() -> Vec<VersionEntry> {
        let ids = [("25w02a", "snapshot"), ("1.21.4", "release"), ("1.21.4-rc1", "snapshot"), ("1.21.3", "release"), ("1.21.2", "release"), ("1.21.1", "release"), ("1.21", "release"),
            ("1.20.6", "release"), ("1.20.5", "release"), ("1.20.4", "release"), ("1.20.3", "release"), ("1.20.2", "release"), ("1.20.1", "release"), ("1.20", "release"), ("1.19.4", "release")];
        ids.iter().map(|(id, k)| VersionEntry { id: id.to_string(), kind: k.to_string(), url: String::new(), sha1: None, release_time: String::new() }).collect()
    }

    fn zip_with(path: &Path, files: &[(&str, &str)]) {
        let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (n, c) in files {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(c.as_bytes()).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn fabric_predicates() {
        let m = manifest();
        let r = |p: &[&str]| McSpec::Fabric(p.iter().map(|s| s.to_string()).collect()).resolve(&m);
        assert_eq!(r(&["~1.21.2"]), ["1.21.2", "1.21.3", "1.21.4"]);
        assert_eq!(r(&[">=1.21 <1.21.2"]), ["1.21", "1.21.1"]);
        assert_eq!(r(&["1.20.x"]), ["1.20", "1.20.1", "1.20.2", "1.20.3", "1.20.4", "1.20.5", "1.20.6"]);
        assert_eq!(r(&["1.21.4", "1.20.1"]), ["1.20.1", "1.21.4"]);
        assert_eq!(r(&[">=1.21.3-"]), ["1.21.3", "1.21.4"]);
        assert_eq!(r(&["25w02a"]), ["25w02a"]);
        assert_eq!(r(&["*"]).len(), 13, "every release, no snapshots");
        assert_eq!(r(&["^1.20.5"]), ["1.20.5", "1.20.6"]);
    }

    #[test]
    fn maven_ranges() {
        let m = manifest();
        let r = |s: &str| McSpec::Maven(s.into()).resolve(&m);
        assert_eq!(r("[1.20.1,1.20.3)"), ["1.20.1", "1.20.2"]);
        assert_eq!(r("[1.21.3,)"), ["1.21.3", "1.21.4"]);
        assert_eq!(r("[1.21.1]"), ["1.21.1"]);
        assert_eq!(r("(,1.19.4]"), ["1.19.4"]);
        assert_eq!(r("[1.20,1.20.1],[1.21.4,)"), ["1.20", "1.20.1", "1.21.4"]);
    }

    #[test]
    fn reads_a_fabric_mod() {
        let dir = tempfile::tempdir().unwrap();
        let jar = dir.path().join("glow-1.2.0.jar");
        zip_with(&jar, &[("fabric.mod.json", r#"{"schemaVersion":1,"id":"glow","version":"1.2.0","name":"Glow","description":"Glowing
ores.","depends":{"fabricloader":">=0.16","minecraft":"~1.21.2","fabric-api":"*","glowlib":">=1"},"icon":"assets/glow/icon.png"}"#), ("assets/glow/icon.png", "PNG")]);
        let i = inspect(&jar, &manifest()).unwrap();
        assert_eq!((i.project_type.as_deref(), i.mod_id.as_deref(), i.version_number.as_deref(), i.name.as_deref()), (Some("mod"), Some("glow"), Some("1.2.0"), Some("Glow")));
        assert_eq!(i.loaders, ["fabric"]);
        assert_eq!(i.game_versions, ["1.21.2", "1.21.3", "1.21.4"]);
        assert_eq!(i.requirement.as_deref(), Some("~1.21.2"));
        assert_eq!(i.suggested.iter().map(|d| d.project_id.as_str()).collect::<Vec<_>>(), ["P7dR8mSH"]);
        assert_eq!(i.depends, ["glowlib"]);
        let bytes = std::fs::read(&jar).unwrap();
        assert_eq!((i.size, i.sha1.as_str()), (bytes.len() as u64, crate::skins::sha1_hex(&bytes).as_str()));
        assert_eq!(i.sha512.len(), 128);
        assert!(i.icon.unwrap().starts_with("data:image/png;base64,"));
    }

    #[test]
    fn reads_forge_and_neoforge_mods() {
        let dir = tempfile::tempdir().unwrap();
        let toml = r#"modLoader="javafml"
loaderVersion="[47,)"
license="MIT"
[[mods]]
modId="cozy" # the id
version="${file.jarVersion}"
displayName="Cozy Things"
description='''
Makes things
cozy.'''
[[dependencies.cozy]]
    modId="forge"
    mandatory=true
    versionRange="[47,)"
[[dependencies.cozy]]
    modId="minecraft"
    mandatory=true
    versionRange="[1.20.1,1.20.3)"
[[dependencies.cozy]]
    modId="geckolib"
    mandatory=true
[[dependencies.cozy]]
    modId="jei"
    mandatory=false
"#;
        let jar = dir.path().join("cozy.jar");
        zip_with(&jar, &[("META-INF/mods.toml", toml), ("META-INF/MANIFEST.MF", "Manifest-Version: 1.0\r\nImplementation-Version: 2.0.1\r\n")]);
        let i = inspect(&jar, &manifest()).unwrap();
        assert_eq!((i.mod_id.as_deref(), i.version_number.as_deref(), i.name.as_deref()), (Some("cozy"), Some("2.0.1"), Some("Cozy Things")));
        assert_eq!(i.description.as_deref(), Some("Makes things\ncozy."));
        assert_eq!((i.loaders.clone(), i.game_versions.clone()), (vec!["forge".to_string()], vec!["1.20.1".to_string(), "1.20.2".to_string()]));
        assert_eq!(i.suggested[0].title, "GeckoLib");
        assert!(i.depends.is_empty(), "optional jei isn't listed: {:?}", i.depends);

        let neo = dir.path().join("neo.jar");
        zip_with(&neo, &[("META-INF/neoforge.mods.toml", "[[mods]]\nmodId=\"n\"\nversion=\"3\"\n[[dependencies.n]]\nmodId=\"minecraft\"\ntype=\"required\"\nversionRange=\"[1.21.1]\"\n")]);
        let i = inspect(&neo, &manifest()).unwrap();
        assert_eq!((i.loaders.clone(), i.game_versions.clone(), i.version_number.as_deref()), (vec!["neoforge".to_string()], vec!["1.21.1".to_string()], Some("3")));
    }

    #[test]
    fn reads_horizon_mods_and_shaders() {
        let dir = tempfile::tempdir().unwrap();
        let m = dir.path().join("minimap.hmod");
        zip_with(&m, &[("horizon-mod.toml", "id = \"minimap\"\nname = \"Minimap\"\nversion = \"0.4.0\"\n[native]\ngame = \"26.3\"\nhorizon = \"f1bb66f\"\nmixins = \"2b81c0e\"\n[dependencies]\nhorizon = \"*\"\nmaplib = \">=1\"\n")]);
        let i = inspect(&m, &manifest()).unwrap();
        assert_eq!((i.project_type.as_deref(), i.platform.as_deref(), i.native, i.mod_id.as_deref()), (Some("mod"), Some("horizon"), true, Some("minimap")));
        assert_eq!((i.loaders.clone(), i.game_versions.clone(), i.depends.clone()), (vec!["horizon".to_string()], vec!["26.3".to_string()], vec!["maplib".to_string()]));
        assert_eq!(i.sha256.len(), 64);
        let s = dir.path().join("alvorada.hshader");
        std::fs::write(&s, b"not a zip").unwrap();
        let i = inspect(&s, &manifest()).unwrap();
        assert_eq!((i.project_type.as_deref(), i.platform.as_deref(), i.native), (Some("shader"), Some("horizon"), false));
    }

    #[test]
    fn reads_packs_and_modpacks() {
        let dir = tempfile::tempdir().unwrap();
        let rp = dir.path().join("cozy.zip");
        zip_with(&rp, &[("pack.mcmeta", r#"{"pack":{"pack_format":34,"supported_formats":[34,42],"description":"Cozy"}}"#), ("assets/minecraft/x.png", "")]);
        let i = inspect(&rp, &manifest()).unwrap();
        assert_eq!((i.project_type.as_deref(), i.loaders.clone()), (Some("resourcepack"), vec!["minecraft".to_string()]));
        assert_eq!(i.game_versions, ["1.21", "1.21.1", "1.21.2", "1.21.3"]);

        let dp = dir.path().join("dp.zip");
        zip_with(&dp, &[("pack.mcmeta", r#"{"pack":{"pack_format":61,"description":"x"}}"#), ("data/x/function/a.mcfunction", "")]);
        let i = inspect(&dp, &manifest()).unwrap();
        assert_eq!((i.project_type.as_deref(), i.game_versions.clone()), (Some("datapack"), vec!["1.21.4".to_string()]));

        let new = dir.path().join("new.zip");
        zip_with(&new, &[("pack.mcmeta", r#"{"pack":{"min_format":[99,0],"max_format":[99,0],"description":"x"}}"#), ("assets/a", "")]);
        let i = inspect(&new, &manifest()).unwrap();
        assert!(i.game_versions.is_empty() && i.notes.len() == 2, "{:?}", i.notes);

        let mr = dir.path().join("pack.mrpack");
        zip_with(&mr, &[("modrinth.index.json", r#"{"formatVersion":1,"game":"minecraft","versionId":"1.4","name":"Friends Pack","files":[{},{}],"dependencies":{"minecraft":"1.21.1","fabric-loader":"0.16.9"}}"#)]);
        let i = inspect(&mr, &manifest()).unwrap();
        assert_eq!((i.project_type.as_deref(), i.version_number.as_deref(), i.pack_files), (Some("modpack"), Some("1.4"), Some(2)));
        assert_eq!((i.loaders.clone(), i.game_versions.clone()), (vec!["fabric".to_string()], vec!["1.21.1".to_string()]));

        let sh = dir.path().join("shader.zip");
        zip_with(&sh, &[("shaders/composite.fsh", "")]);
        assert_eq!(inspect(&sh, &manifest()).unwrap().project_type.as_deref(), Some("shader"));
        let plain = dir.path().join("notes.txt");
        std::fs::write(&plain, "hi").unwrap();
        let i = inspect(&plain, &manifest()).unwrap();
        assert_eq!((i.project_type, i.size), (None, 2));
    }
}
