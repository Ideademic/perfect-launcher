//! Horizon content files and the game folder's switches (docs/api/content.md):
//! a `.hmod`'s `horizon-mod.toml`, and the files that turn content on and off:
//! `horizon-mods.txt` (`mod.<id>:true`), `horizon-graphics.txt`
//! (`pickedShaderPack:<name>`) and `options.txt` (`resourcePacks:[...]`).

use crate::error::IoCtx;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

/// Where Horizon mods go in the game folder.
pub const MODS_DIR: &str = "horizon-mods";
/// Where native mods go: Horizon builds them into a game of their own (`native`), the game never
/// loads them from [`MODS_DIR`].
pub const NATIVE_DIR: &str = "horizon-native-mods";
pub const MODS_FILE: &str = "horizon-mods.txt";
pub const GRAPHICS_FILE: &str = "horizon-graphics.txt";
/// The most a `horizon-mod.toml` is read.
const MAX_MANIFEST: u64 = 256 * 1024;

/// What a `.hmod`'s `horizon-mod.toml` says (the parts the launcher uses).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Manifest {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub api: Option<String>,
    #[serde(default)]
    pub native: Option<Native>,
    /// Mod id → requirement (a semver string, or a table with `version` and `optional`).
    #[serde(default)]
    pub dependencies: BTreeMap<String, toml::Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Native {
    #[serde(default)]
    pub game: String,
    /// The exact Horizon commit the mod is made for.
    #[serde(default)]
    pub horizon: String,
    /// The exact horizon-mixins commit.
    #[serde(default)]
    pub mixins: String,
}

/// A required (non-optional) dependency: its mod id and semver requirement ("*" when none).
#[derive(Debug, Clone, PartialEq)]
pub struct Requirement { pub id: String, pub version: String, pub optional: bool }

impl Manifest {
    pub fn requirements(&self) -> Vec<Requirement> {
        self.dependencies.iter().map(|(id, v)| match v {
            toml::Value::String(s) => Requirement { id: id.clone(), version: s.clone(), optional: false },
            toml::Value::Table(t) => Requirement {
                id: id.clone(),
                version: t.get("version").and_then(|v| v.as_str()).unwrap_or("*").to_string(),
                optional: t.get("optional").and_then(|v| v.as_bool()).unwrap_or(false),
            },
            _ => Requirement { id: id.clone(), version: "*".into(), optional: false },
        }).collect()
    }
    pub fn is_native(&self) -> bool { self.native.is_some() }
}

/// Whether `id` is a mod id (`[a-z0-9_]{1,64}`).
pub fn valid_id(id: &str) -> bool { !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') }

/// The manifest of a `.hmod` (a zip with `horizon-mod.toml` at its root), or of a mod folder.
pub fn read_manifest(path: &Path) -> Result<Manifest> {
    let text = if path.is_dir() {
        std::fs::read_to_string(path.join("horizon-mod.toml")).at(path.join("horizon-mod.toml"))?
    } else {
        let f = std::fs::File::open(path).at(path)?;
        let mut z = zip::ZipArchive::new(f).map_err(|e| Error::Archive { path: path.into(), msg: e.to_string() })?;
        let mut entry = z.by_name("horizon-mod.toml").map_err(|_| Error::Other(format!("{} has no horizon-mod.toml: it isn't a Horizon mod.", name_of(path))))?;
        let mut s = String::new();
        entry.by_ref().take(MAX_MANIFEST).read_to_string(&mut s).map_err(|e| Error::Archive { path: path.into(), msg: e.to_string() })?;
        s
    };
    parse_manifest(&text).map_err(|e| Error::Other(format!("{}'s horizon-mod.toml doesn't read: {e}", name_of(path))))
}

pub fn parse_manifest(text: &str) -> std::result::Result<Manifest, String> {
    let m: Manifest = toml::from_str(text).map_err(|e| e.to_string())?;
    if !valid_id(&m.id) { return Err(format!("\"{}\" isn't a mod id", m.id)); }
    Ok(m)
}

fn name_of(p: &Path) -> String { p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() }

/// Whether a zip holds an entry named `name` (at its root, or anywhere when `anywhere`).
pub fn zip_has(path: &Path, name: &str) -> bool {
    let Ok(f) = std::fs::File::open(path) else { return false };
    let Ok(z) = zip::ZipArchive::new(f) else { return false };
    let want = name.trim_end_matches('/');
    let prefix = format!("{want}/");
    z.file_names().flatten().any(|n| n == want || n.trim_end_matches('/') == want || n.starts_with(prefix.as_str()))
}

// ---------- key:value switch files ----------

/// Lines of a `key:value` file (missing file: none).
fn read_lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path).map(|s| s.lines().map(String::from).collect()).unwrap_or_default()
}

fn write_lines(path: &Path, lines: &[String]) -> Result<()> {
    crate::paths::ensure_parent(path).at(path)?;
    let mut text = lines.join("\n");
    text.push('\n');
    std::fs::write(path, text).at(path)
}

/// Set `key` to `value` in a `key:value` file, keeping every other line. True when it changed.
pub fn set_value(path: &Path, key: &str, value: &str) -> Result<bool> {
    let mut lines = read_lines(path);
    let want = format!("{key}:{value}");
    let mut found = false;
    let mut changed = false;
    for l in lines.iter_mut() {
        if l.split_once(':').is_some_and(|(k, _)| k == key) {
            found = true;
            if *l != want { *l = want.clone(); changed = true; }
        }
    }
    if !found { lines.push(want); changed = true; }
    if changed { write_lines(path, &lines)?; }
    Ok(changed)
}

pub fn get_value(path: &Path, key: &str) -> Option<String> {
    read_lines(path).into_iter().find_map(|l| l.split_once(':').filter(|(k, _)| *k == key).map(|(_, v)| v.to_string()))
}

/// Turn mod `id` on or off for the next start (`horizon-mods.txt`).
pub fn set_mod_enabled(game_dir: &Path, id: &str, on: bool) -> Result<bool> {
    set_value(&game_dir.join(MODS_FILE), &format!("mod.{id}"), if on { "true" } else { "false" })
}

/// Make `horizon-mods.txt` match the files in `horizon-mods/` and `horizon-native-mods/`: each `.hmod` (or mod folder) on,
/// each `.hmod.disabled` off, and every id in `off` (revoked files) off whatever its name.
/// Returns the ids that are on.
pub fn sync_enabled(game_dir: &Path, off: &[String]) -> Result<Vec<String>> {
    let mut on = vec![];
    // Native mods (`horizon-native-mods/`) are switched the same way: the build only takes the ones on.
    let entries: Vec<std::fs::DirEntry> = [MODS_DIR, NATIVE_DIR].iter()
        .flat_map(|d| std::fs::read_dir(game_dir.join(d)).into_iter().flatten().flatten()).collect();
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') { continue; }
        let path = e.path();
        let enabled = name.ends_with(".hmod") || (path.is_dir() && path.join("horizon-mod.toml").is_file());
        let disabled = name.ends_with(".hmod.disabled");
        if !enabled && !disabled { continue; }
        let id = read_manifest(&path).map(|m| m.id).unwrap_or_else(|_| name.trim_end_matches(".disabled").trim_end_matches(".hmod").to_string());
        if !valid_id(&id) { continue; }
        let wanted = enabled && !off.contains(&id);
        set_mod_enabled(game_dir, &id, wanted)?;
        if wanted { on.push(id); }
    }
    Ok(on)
}

/// Clear `pickedShaderPack` when the pack it names isn't an enabled file in `shaderpacks/` any more.
pub fn sync_shader(game_dir: &Path) -> Result<()> {
    let f = game_dir.join(GRAPHICS_FILE);
    if let Some(picked) = get_value(&f, "pickedShaderPack").filter(|p| !p.is_empty())
        && !game_dir.join("shaderpacks").join(&picked).exists() {
            set_value(&f, "pickedShaderPack", "")?;
        }
    Ok(())
}

/// Take resource packs named in `off` out of `options.txt`'s `resourcePacks` (revoked files).
pub fn remove_resource_packs(game_dir: &Path, off: &[String]) -> Result<bool> {
    let f = game_dir.join("options.txt");
    let Some(v) = get_value(&f, "resourcePacks") else { return Ok(false) };
    let Ok(list) = serde_json::from_str::<Vec<String>>(&v) else { return Ok(false) };
    let kept: Vec<String> = list.iter().filter(|p| !off.iter().any(|o| p.as_str() == format!("file/{o}"))).cloned().collect();
    if kept.len() == list.len() { return Ok(false); }
    set_value(&f, "resourcePacks", &serde_json::to_string(&kept).unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hmod(dir: &Path, name: &str, toml: &str) -> std::path::PathBuf {
        use std::io::Write;
        let p = dir.join(name);
        let mut z = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
        z.start_file("horizon-mod.toml", zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(toml.as_bytes()).unwrap();
        z.finish().unwrap();
        p
    }

    #[test]
    fn reads_manifests_and_dependencies() {
        let m = parse_manifest(r#"
id = "coords_hud"
name = "Coordinates HUD"
version = "0.1.0"
api = "0.2"
[native]
game = "26.3"
horizon = "f1bb66f353cf67f2aa4665293fc75c8d91186fc7"
mixins = "e59da9094f0c2fdda6c627fe9eff22dec6a906f0"
[dependencies]
base = "^1"
extra = { version = ">=0.2", optional = true }
"#).unwrap();
        assert!(m.is_native());
        assert_eq!(m.native.as_ref().unwrap().horizon, "f1bb66f353cf67f2aa4665293fc75c8d91186fc7");
        let r = m.requirements();
        assert_eq!(r[0], Requirement { id: "base".into(), version: "^1".into(), optional: false });
        assert!(r[1].optional);
        assert!(parse_manifest("id = \"Bad Id\"").is_err());
    }

    #[test]
    fn switches_follow_the_files() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path();
        std::fs::create_dir_all(game.join(MODS_DIR)).unwrap();
        hmod(&game.join(MODS_DIR), "a.hmod", "id = \"a\"\nversion = \"1\"");
        hmod(&game.join(MODS_DIR), "b.hmod.disabled", "id = \"b\"\nversion = \"1\"");
        hmod(&game.join(MODS_DIR), "c.hmod", "id = \"c\"\nversion = \"1\"");
        std::fs::write(game.join(MODS_FILE), "wasm.memory_cap_mib:2048\nmod.b:true\n").unwrap();
        let mut on = sync_enabled(game, &["c".into()]).unwrap();
        on.sort();
        assert_eq!(on, ["a"]);
        let text = std::fs::read_to_string(game.join(MODS_FILE)).unwrap();
        assert!(text.contains("wasm.memory_cap_mib:2048") && text.contains("mod.a:true") && text.contains("mod.b:false") && text.contains("mod.c:false"));

        std::fs::write(game.join(GRAPHICS_FILE), "pickedShaderPack:gone.hshader\nother:1\n").unwrap();
        sync_shader(game).unwrap();
        assert_eq!(get_value(&game.join(GRAPHICS_FILE), "pickedShaderPack").as_deref(), Some(""));

        std::fs::write(game.join("options.txt"), "resourcePacks:[\"vanilla\",\"file/bad.zip\",\"file/ok.zip\"]\n").unwrap();
        assert!(remove_resource_packs(game, &["bad.zip".into()]).unwrap());
        assert_eq!(get_value(&game.join("options.txt"), "resourcePacks").as_deref(), Some("[\"vanilla\",\"file/ok.zip\"]"));
    }
}
