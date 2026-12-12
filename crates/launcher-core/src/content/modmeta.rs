//! What a mod jar declares about itself, for the pre-launch mod check: its
//! mods (id, name, version, provided ids, environment), their dependencies
//! with version ranges and kinds, and the jars nested inside it
//! (Fabric/Quilt `jars`, Forge/NeoForge jar-in-jar).
//!
//! Reads fabric.mod.json, quilt.mod.json, META-INF/mods.toml and
//! META-INF/neoforge.mods.toml (all `[[mods]]`, `[[dependencies.<id>]]`).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Cursor, Read, Seek};
use std::path::Path;

/// Bumped whenever what's read changes, so cached results are read again.
pub const PARSER_VERSION: u32 = 1;
/// Biggest nested jar read into memory.
const MAX_NESTED: u64 = 32 << 20;
/// Jar-in-jar depth followed.
const MAX_DEPTH: u32 = 3;

/// Which metadata file a mod came from.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    /// No mod metadata (a plain library jar).
    #[default]
    None,
    Fabric,
    Quilt,
    /// META-INF/mods.toml.
    Forge,
    /// META-INF/neoforge.mods.toml (or a mods.toml that depends on neoforge).
    NeoForge,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum DepKind { Required, Recommends, Optional, Breaks, Conflicts, Incompatible, Discouraged }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Dep {
    pub id: String,
    pub kind: DepKind,
    /// Fabric/Quilt: alternatives (each may hold space-separated terms that
    /// must all hold); Forge: one Maven range. Empty: any version.
    #[serde(default)]
    pub range: Vec<String>,
    /// Forge: "BEFORE" / "AFTER" / "NONE".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ordering: Option<String>,
    /// Forge: "BOTH" / "CLIENT" / "SERVER".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<String>,
    /// Quilt: the dependency doesn't apply when this mod is present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unless: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct DeclaredMod {
    pub format: Format,
    pub id: String,
    pub name: String,
    pub version: String,
    /// Other ids this mod answers to.
    #[serde(default)]
    pub provides: Vec<String>,
    /// "*", "client" or "server".
    pub environment: String,
    #[serde(default)]
    pub deps: Vec<Dep>,
    /// Mods in jars nested inside this one (and theirs, nested again).
    #[serde(default)]
    pub nested: Vec<DeclaredMod>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ModMeta {
    /// The jar's main format (Quilt before Fabric before NeoForge before Forge); None for a library jar.
    pub format: Format,
    /// Every mod the jar declares, of every format it has metadata for.
    pub mods: Vec<DeclaredMod>,
}

impl ModMeta {
    /// Whether the jar has metadata of this format.
    pub fn has(&self, f: Format) -> bool { self.mods.iter().any(|m| m.format == f) }
    /// The mods of one format.
    pub fn of(&self, f: Format) -> impl Iterator<Item = &DeclaredMod> { self.mods.iter().filter(move |m| m.format == f) }
}

/// Lenient JSON: fabric.mod.json sometimes has raw newlines or tabs inside
/// strings (Fabric tolerates them), and some files start with a BOM.
pub(crate) fn lenient_json(s: &str) -> Option<serde_json::Value> {
    let s = s.trim_start_matches('\u{feff}');
    serde_json::from_str(s).ok().or_else(|| serde_json::from_str(&s.replace(['\n', '\r', '\t'], " ")).ok())
}

/// A string or an array of strings, as a list.
pub(crate) fn strings(v: &serde_json::Value) -> Vec<String> {
    match v {
        serde_json::Value::String(s) => vec![s.clone()],
        serde_json::Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
        _ => vec![],
    }
}

/// Read a jar file.
pub fn read_file(path: &Path) -> std::io::Result<ModMeta> {
    let f = std::fs::File::open(path)?;
    Ok(read_zip(std::io::BufReader::new(f), 0))
}

/// Read a jar from memory.
pub fn read_bytes(data: &[u8]) -> ModMeta { read_zip(Cursor::new(data), 0) }

fn read_zip<R: Read + Seek>(reader: R, depth: u32) -> ModMeta {
    let Ok(mut zip) = zip::ZipArchive::new(reader) else { return ModMeta::default() };
    let names: Vec<String> = zip.file_names().filter_map(|n| n.ok().map(|n| n.to_string())).collect();
    let mut text = |n: &str| -> Option<String> {
        let mut f = zip.by_name(n).ok()?;
        if f.size() > 4 << 20 { return None; }
        let mut s = String::new();
        f.read_to_string(&mut s).ok()?;
        Some(s)
    };
    let mut mods: Vec<DeclaredMod> = vec![];
    // (format of the mod that nests them, nested jar paths)
    let mut nested_paths: Vec<(Format, Vec<String>)> = vec![];

    if let Some(j) = text("quilt.mod.json").and_then(|s| lenient_json(&s))
        && let Some((m, jars)) = quilt(&j) {
        nested_paths.push((Format::Quilt, jars));
        mods.push(m);
    }
    if let Some(j) = text("fabric.mod.json").and_then(|s| lenient_json(&s))
        && let Some((m, jars)) = fabric(&j) {
        nested_paths.push((Format::Fabric, jars));
        mods.push(m);
    }
    let jar_version = text("META-INF/MANIFEST.MF").and_then(|m| m.lines().find_map(|l| l.strip_prefix("Implementation-Version:").map(|v| v.trim().to_string())));
    for (file, neo) in [("META-INF/neoforge.mods.toml", true), ("META-INF/mods.toml", false)] {
        let Some(t) = text(file) else { continue };
        let found = mods_toml(&t, neo, jar_version.as_deref());
        if found.is_empty() { continue; }
        let fmt = found[0].format;
        mods.extend(found);
        // Forge's jar-in-jar: META-INF/jarjar/metadata.json lists them; else whatever is in the folder.
        let listed: Vec<String> = text("META-INF/jarjar/metadata.json").and_then(|s| lenient_json(&s))
            .map(|j| j["jars"].as_array().into_iter().flatten().filter_map(|e| e["path"].as_str().map(String::from)).collect())
            .unwrap_or_default();
        let jars = if listed.is_empty() {
            names.iter().filter(|n| n.starts_with("META-INF/jarjar/") && n.ends_with(".jar")).cloned().collect()
        } else { listed };
        nested_paths.push((fmt, jars));
        // A jar with both files is read once (the NeoForge one wins).
        break;
    }

    if depth < MAX_DEPTH {
        for (fmt, paths) in nested_paths {
            let mut inner = vec![];
            for p in paths {
                let mut buf = vec![];
                let ok = zip.by_name(&p).ok().filter(|f| f.size() <= MAX_NESTED).and_then(|mut f| f.read_to_end(&mut buf).ok()).is_some();
                if ok { inner.extend(read_zip(Cursor::new(buf), depth + 1).mods); }
            }
            if let Some(owner) = mods.iter_mut().find(|m| m.format == fmt) { owner.nested.extend(inner); }
        }
    }
    let format = [Format::Quilt, Format::Fabric, Format::NeoForge, Format::Forge].into_iter().find(|f| mods.iter().any(|m| m.format == *f)).unwrap_or(Format::None);
    ModMeta { format, mods }
}

fn fabric(j: &serde_json::Value) -> Option<(DeclaredMod, Vec<String>)> {
    let id = j["id"].as_str()?.trim().to_string();
    if id.is_empty() { return None; }
    let mut deps = vec![];
    for (key, kind) in [("depends", DepKind::Required), ("recommends", DepKind::Recommends), ("suggests", DepKind::Optional),
                        ("breaks", DepKind::Breaks), ("conflicts", DepKind::Conflicts)] {
        for (dep, v) in j[key].as_object().into_iter().flatten() {
            deps.push(Dep { id: dep.trim().to_string(), kind, range: strings(v), ordering: None, side: None, unless: None });
        }
    }
    let jars = j["jars"].as_array().into_iter().flatten().filter_map(|e| e["file"].as_str().map(String::from)).collect();
    let m = DeclaredMod {
        format: Format::Fabric,
        name: j["name"].as_str().filter(|n| !n.trim().is_empty()).unwrap_or(&id).to_string(),
        version: j["version"].as_str().unwrap_or_default().to_string(),
        provides: strings(&j["provides"]),
        environment: match j["environment"].as_str() { Some("client") => "client", Some("server") => "server", _ => "*" }.into(),
        id, deps, nested: vec![],
    };
    Some((m, jars))
}

/// Quilt's ids may be "group:id"; the loader matches on the id.
fn quilt_id(s: &str) -> String { s.rsplit(':').next().unwrap_or(s).trim().to_string() }

/// Quilt's `versions`: a string, an array (any of them), or `{any: […]}` / `{all: […]}`.
fn quilt_versions(v: &serde_json::Value) -> Vec<String> {
    match v {
        serde_json::Value::Object(o) => {
            if let Some(a) = o.get("all") { vec![quilt_versions(a).join(" ")] }
            else if let Some(a) = o.get("any") { quilt_versions(a) }
            else { vec![] }
        }
        v => strings(v),
    }
}

fn quilt_deps(v: &serde_json::Value, kind: DepKind, out: &mut Vec<Dep>) {
    for d in v.as_array().into_iter().flatten() {
        match d {
            serde_json::Value::String(s) => out.push(Dep { id: quilt_id(s), kind, range: vec![], ordering: None, side: None, unless: None }),
            serde_json::Value::Object(o) => {
                let Some(id) = o.get("id").and_then(|i| i.as_str()) else { continue };
                let optional = o.get("optional").and_then(|b| b.as_bool()).unwrap_or(false);
                let unless = o.get("unless").and_then(|u| u.as_str().map(String::from).or_else(|| u["id"].as_str().map(String::from))).map(|u| quilt_id(&u));
                out.push(Dep {
                    id: quilt_id(id),
                    kind: if optional && kind == DepKind::Required { DepKind::Optional } else { kind },
                    range: o.get("versions").map(quilt_versions).unwrap_or_default(),
                    ordering: None, side: None, unless,
                });
            }
            // An array inside depends is "any one of these": not checked.
            _ => {}
        }
    }
}

fn quilt(j: &serde_json::Value) -> Option<(DeclaredMod, Vec<String>)> {
    let q = &j["quilt_loader"];
    let id = quilt_id(q["id"].as_str()?);
    if id.is_empty() { return None; }
    let mut deps = vec![];
    quilt_deps(&q["depends"], DepKind::Required, &mut deps);
    quilt_deps(&q["breaks"], DepKind::Breaks, &mut deps);
    let provides = q["provides"].as_array().into_iter().flatten()
        .filter_map(|p| p.as_str().map(quilt_id).or_else(|| p["id"].as_str().map(quilt_id))).collect();
    let jars = strings(&q["jars"]);
    let m = DeclaredMod {
        format: Format::Quilt,
        name: q["metadata"]["name"].as_str().filter(|n| !n.trim().is_empty()).unwrap_or(&id).to_string(),
        version: q["version"].as_str().unwrap_or_default().to_string(),
        provides,
        environment: match j["minecraft"]["environment"].as_str() { Some("client") => "client", Some("dedicated_server") | Some("server") => "server", _ => "*" }.into(),
        id, deps, nested: vec![],
    };
    Some((m, jars))
}

/// Tables of a mods.toml: (header, key → value). Root keys have header "".
/// A fallback for files the `toml` crate refuses: `[a]`, `[[a.b]]`,
/// `key = "str" | 'str' | '''multi''' | bare`.
pub(crate) fn toml_tables(s: &str) -> Vec<(String, HashMap<String, String>)> {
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

/// The same tables from a real TOML parse: `mods` entries and `dependencies.<id>` entries.
fn toml_crate_tables(s: &str) -> Option<Vec<(String, HashMap<String, String>)>> {
    let t: toml::Table = toml::from_str(s).ok()?;
    let flat = |v: &toml::Value| -> Option<HashMap<String, String>> {
        Some(v.as_table()?.iter().filter_map(|(k, v)| {
            let s = match v {
                toml::Value::String(s) => s.clone(),
                toml::Value::Boolean(b) => b.to_string(),
                toml::Value::Integer(i) => i.to_string(),
                toml::Value::Float(f) => f.to_string(),
                _ => return None,
            };
            Some((k.clone(), s))
        }).collect())
    };
    let mut out = vec![];
    for m in t.get("mods").and_then(|m| m.as_array()).into_iter().flatten() {
        if let Some(kv) = flat(m) { out.push(("mods".to_string(), kv)); }
    }
    for (owner, list) in t.get("dependencies").and_then(|d| d.as_table()).into_iter().flatten() {
        // Usually an array of tables; a single table also happens.
        let items: Vec<&toml::Value> = match list { toml::Value::Array(a) => a.iter().collect(), v => vec![v] };
        for d in items {
            if let Some(kv) = flat(d) { out.push((format!("dependencies.{owner}"), kv)); }
        }
    }
    Some(out)
}

/// Every mod in a mods.toml / neoforge.mods.toml. `jar_version` replaces `${file.jarVersion}`.
pub fn mods_toml(s: &str, neo_file: bool, jar_version: Option<&str>) -> Vec<DeclaredMod> {
    let tables = toml_crate_tables(s).unwrap_or_else(|| toml_tables(s));
    let mut mods: Vec<DeclaredMod> = vec![];
    for (h, kv) in &tables {
        if h != "mods" { continue; }
        let Some(id) = kv.get("modId").map(|i| i.trim().to_string()).filter(|i| !i.is_empty()) else { continue };
        let mut version = kv.get("version").cloned().unwrap_or_default();
        if version.contains("${file.jarVersion}") {
            version = match jar_version { Some(v) => version.replace("${file.jarVersion}", v), None => String::new() };
        }
        if version.contains("${") { version.clear(); }
        mods.push(DeclaredMod {
            format: Format::Forge,
            name: kv.get("displayName").filter(|n| !n.trim().is_empty()).cloned().unwrap_or_else(|| id.clone()),
            version, provides: vec![], environment: "*".into(), id, deps: vec![], nested: vec![],
        });
    }
    let mut neo = neo_file;
    for (h, kv) in &tables {
        let Some(owner) = h.strip_prefix("dependencies.") else { continue };
        let Some(id) = kv.get("modId").map(|i| i.trim().to_string()).filter(|i| !i.is_empty()) else { continue };
        if id == "neoforge" { neo = true; }
        let kind = match kv.get("type").map(|t| t.to_ascii_lowercase()) {
            Some(t) if t == "required" => DepKind::Required,
            Some(t) if t == "optional" => DepKind::Optional,
            Some(t) if t == "incompatible" => DepKind::Incompatible,
            Some(t) if t == "discouraged" => DepKind::Discouraged,
            Some(_) => continue,
            None => match kv.get("mandatory").map(|m| m.as_str()) { Some("false") => DepKind::Optional, _ => DepKind::Required },
        };
        let dep = Dep {
            id, kind,
            range: kv.get("versionRange").map(|r| r.trim().to_string()).filter(|r| !r.is_empty()).into_iter().collect(),
            ordering: kv.get("ordering").map(|o| o.trim().to_ascii_uppercase()).filter(|o| !o.is_empty()),
            side: kv.get("side").map(|o| o.trim().to_ascii_uppercase()).filter(|o| !o.is_empty()),
            unless: None,
        };
        let owner = owner.trim_matches('"');
        match mods.iter_mut().find(|m| m.id == owner) {
            Some(m) => m.deps.push(dep),
            // Dependencies under an id that isn't one of the file's mods belong to the first one.
            None => if let Some(m) = mods.first_mut() { m.deps.push(dep) },
        }
    }
    if neo { for m in &mut mods { m.format = Format::NeoForge; } }
    mods
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    /// A zip in memory with these text files and these binary (nested jar) files.
    pub(crate) fn jar(files: &[(&str, &str)], nested: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut buf = Cursor::new(vec![]);
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            for (n, c) in files {
                z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
                z.write_all(c.as_bytes()).unwrap();
            }
            for (n, c) in nested {
                z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
                z.write_all(c).unwrap();
            }
            z.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn reads_fabric_with_nested_provides_and_breaks() {
        let inner = jar(&[("fabric.mod.json", r#"{"id":"fabric-api-base","version":"0.4.1+e62f51a3ff","provides":["fabric-base"]}"#)], &[]);
        let outer = jar(&[("fabric.mod.json", r#"{
            "schemaVersion": 1, "id": "fabric-api", "name": "Fabric API", "version": "0.92.2+1.20.1", "environment": "*",
            "provides": ["fabric"], "jars": [{"file": "META-INF/jars/base.jar"}],
            "depends": {"fabricloader": ">=0.14.21", "minecraft": ["1.20.1", "1.20.2"]},
            "recommends": {"modmenu": "*"}, "suggests": {"x": "*"},
            "breaks": {"optifabric": "<1.13.0"}, "conflicts": {"sodium": "<0.5"},
            "description": "multi
line"
        }"#)], &[("META-INF/jars/base.jar", inner)]);
        let m = read_bytes(&outer);
        assert_eq!(m.format, Format::Fabric);
        let f = &m.mods[0];
        assert_eq!((f.id.as_str(), f.name.as_str(), f.version.as_str()), ("fabric-api", "Fabric API", "0.92.2+1.20.1"));
        assert_eq!(f.provides, vec!["fabric"]);
        let dep = |id: &str| f.deps.iter().find(|d| d.id == id).unwrap();
        assert_eq!(dep("minecraft").range, vec!["1.20.1", "1.20.2"]);
        assert_eq!(dep("fabricloader").kind, DepKind::Required);
        assert_eq!(dep("modmenu").kind, DepKind::Recommends);
        assert_eq!(dep("x").kind, DepKind::Optional);
        assert_eq!(dep("optifabric").kind, DepKind::Breaks);
        assert_eq!(dep("sodium").kind, DepKind::Conflicts);
        assert_eq!(f.nested.len(), 1);
        assert_eq!(f.nested[0].id, "fabric-api-base");
        assert_eq!(f.nested[0].provides, vec!["fabric-base"]);
    }

    #[test]
    fn reads_quilt_with_unless_and_optional() {
        let j = jar(&[("quilt.mod.json", r#"{"schema_version":1,"quilt_loader":{"group":"org.x","id":"qmod","version":"1.2.0",
            "metadata":{"name":"Q Mod"},"provides":["qalias",{"id":"org.x:other","version":"1.0"}],
            "depends":["quilt_loader",{"id":"minecraft","versions":{"any":["1.20.1","1.20.2"]}},{"id":"qsl","versions":">=6.0","unless":"fabric-api"},
                       {"id":"opt","optional":true},{"id":"ranged","versions":{"all":[">=1.0","<2.0"]}}],
            "breaks":[{"id":"bad","versions":"<3"}]},"minecraft":{"environment":"client"}}"#)], &[]);
        let m = read_bytes(&j);
        assert_eq!(m.format, Format::Quilt);
        let q = &m.mods[0];
        assert_eq!((q.id.as_str(), q.name.as_str(), q.environment.as_str()), ("qmod", "Q Mod", "client"));
        assert_eq!(q.provides, vec!["qalias", "other"]);
        let dep = |id: &str| q.deps.iter().find(|d| d.id == id).unwrap();
        assert_eq!(dep("minecraft").range, vec!["1.20.1", "1.20.2"]);
        assert_eq!(dep("qsl").unless.as_deref(), Some("fabric-api"));
        assert_eq!(dep("opt").kind, DepKind::Optional);
        assert_eq!(dep("ranged").range, vec![">=1.0 <2.0"]);
        assert_eq!(dep("bad").kind, DepKind::Breaks);
        assert_eq!(dep("quilt_loader").range, Vec::<String>::new());
    }

    #[test]
    fn reads_every_mod_of_a_mods_toml() {
        let toml = r#"
modLoader="javafml"
loaderVersion="[47,)"
license="MIT"
[[mods]]
modId="alpha"
version="${file.jarVersion}"
displayName="Alpha"
[[mods]]
modId="beta"
version="2.0"
[[dependencies.alpha]]
    modId="forge"
    mandatory=true
    versionRange="[47,)"
    ordering="NONE"
    side="BOTH"
[[dependencies.alpha]]
    modId="jei"
    mandatory=false
    versionRange="[15,)"
    ordering="AFTER"
    side="CLIENT"
[[dependencies.beta]]
    modId="alpha"
    mandatory=true
    versionRange="[1.0,)"
    ordering="AFTER"
    side="SERVER"
"#;
        let j = jar(&[("META-INF/mods.toml", toml), ("META-INF/MANIFEST.MF", "Manifest-Version: 1.0\nImplementation-Version: 1.4.2\n")], &[]);
        let m = read_bytes(&j);
        assert_eq!(m.format, Format::Forge);
        assert_eq!(m.mods.len(), 2);
        let a = &m.mods[0];
        assert_eq!((a.id.as_str(), a.version.as_str(), a.name.as_str()), ("alpha", "1.4.2", "Alpha"));
        assert_eq!(a.deps[0], Dep { id: "forge".into(), kind: DepKind::Required, range: vec!["[47,)".into()], ordering: Some("NONE".into()), side: Some("BOTH".into()), unless: None });
        assert_eq!(a.deps[1].kind, DepKind::Optional);
        assert_eq!(a.deps[1].ordering.as_deref(), Some("AFTER"));
        assert_eq!(m.mods[1].deps[0].side.as_deref(), Some("SERVER"));
        assert_eq!(m.mods[1].name, "beta");
    }

    #[test]
    fn reads_neoforge_types_and_jarjar() {
        let inner = jar(&[("META-INF/neoforge.mods.toml", "[[mods]]\nmodId=\"inner\"\nversion=\"3.1\"\n")], &[]);
        let toml = r#"
[[mods]]
modId="neo"
version="1.0"
[[dependencies.neo]]
modId="neoforge"
type="required"
versionRange="[21.1,)"
[[dependencies.neo]]
modId="oldthing"
type="incompatible"
versionRange="[1,2)"
[[dependencies.neo]]
modId="meh"
type="discouraged"
"#;
        let j = jar(&[("META-INF/neoforge.mods.toml", toml),
                      ("META-INF/jarjar/metadata.json", r#"{"jars":[{"identifier":{"group":"x","artifact":"inner"},"path":"META-INF/jarjar/inner.jar","isObfuscated":false}]}"#)],
                    &[("META-INF/jarjar/inner.jar", inner)]);
        let m = read_bytes(&j);
        assert_eq!(m.format, Format::NeoForge);
        let n = &m.mods[0];
        assert_eq!(n.deps.iter().map(|d| d.kind).collect::<Vec<_>>(), vec![DepKind::Required, DepKind::Incompatible, DepKind::Discouraged]);
        assert_eq!(n.nested[0].id, "inner");
        assert_eq!(n.nested[0].version, "3.1");
    }

    #[test]
    fn broken_toml_still_reads_leniently_and_plain_jars_are_none() {
        // Unquoted junk the toml crate refuses.
        let toml = "[[mods]]\nmodId=\"lenient\"\nversion=\"1.0\"\ndescription='''never closed\n[[dependencies.lenient]]\nmodId=\"x\"\n";
        let mods = mods_toml(toml, false, None);
        assert_eq!(mods[0].id, "lenient");
        let lib = read_bytes(&jar(&[("com/x/Y.class", "")], &[]));
        assert_eq!(lib.format, Format::None);
        assert!(lib.mods.is_empty());
        assert_eq!(read_bytes(b"not a zip"), ModMeta::default());
    }
}
