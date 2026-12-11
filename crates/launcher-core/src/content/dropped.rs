//! Files dropped onto the window: work out what each one is by looking inside
//! (not by its name), and copy content into an instance's folders.
//!
//! - `fabric.mod.json`, `quilt.mod.json`, `META-INF/mods.toml`,
//!   `META-INF/neoforge.mods.toml` → a mod
//! - `modrinth.index.json`, or a CurseForge `manifest.json` → a modpack (a new instance)
//! - `pack.mcmeta` with `assets/` → a resource pack; with `data/` → a data pack
//! - `shaders/` → a shader pack

use super::{check_content_path, Kind, Manifest};
use crate::error::IoCtx;
use crate::instance::Instance;
use crate::paths::Paths;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// What a dropped file looks like.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Dropped {
    pub path: String,
    pub name: String,
    /// None when it can't be told (the UI asks "Add as…").
    pub kind: Option<Kind>,
    /// The kinds it could be, when ambiguous (e.g. both a resource and a data pack).
    #[serde(default)]
    pub could_be: Vec<Kind>,
}

/// Entry names of a zip/jar, or relative paths in a folder (two levels deep is enough).
fn names_in(path: &Path) -> Vec<String> {
    if path.is_dir() {
        let mut out = vec![];
        for e in std::fs::read_dir(path).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if e.path().is_dir() {
                out.push(format!("{n}/"));
                for e2 in std::fs::read_dir(e.path()).into_iter().flatten().flatten() {
                    out.push(format!("{n}/{}", e2.file_name().to_string_lossy()));
                }
            } else { out.push(n); }
        }
        return out;
    }
    let Ok(f) = std::fs::File::open(path) else { return vec![] };
    let Ok(z) = zip::ZipArchive::new(f) else { return vec![] };
    z.file_names().filter_map(|n| n.ok().map(|n| n.to_string())).collect()
}

/// Whether a CurseForge `manifest.json` (a modpack) is at the root.
fn curseforge_manifest(path: &Path) -> bool {
    let read = || -> Option<Vec<u8>> {
        if path.is_dir() { return std::fs::read(path.join("manifest.json")).ok(); }
        let mut z = zip::ZipArchive::new(std::fs::File::open(path).ok()?).ok()?;
        let mut e = z.by_name("manifest.json").ok()?;
        let mut b = vec![];
        std::io::Read::read_to_end(&mut e, &mut b).ok()?;
        Some(b)
    };
    read().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .is_some_and(|v| v.get("minecraft").is_some() && v.get("files").is_some())
}

/// Look inside a dropped file or folder.
pub fn classify(path: &Path) -> Dropped {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let lower = name.to_lowercase();
    let mut d = Dropped { path: path.display().to_string(), name, kind: None, could_be: vec![] };
    // A Horizon mod (its kind; only a Horizon instance takes it, see `add_file`).
    if lower.ends_with(".hmod") || path.join("horizon-mod.toml").is_file() { d.kind = Some(Kind::Mod); return d; }
    if lower.ends_with(".hshader") { d.kind = Some(Kind::Shader); return d; }
    // Horizon's modpacks become a new Horizon instance.
    if lower.ends_with(".hpack") || (lower.ends_with(".zip") && crate::horizon::hmod::zip_has(path, super::hpack::MANIFEST)) { d.kind = Some(Kind::Modpack); return d; }
    if !(path.is_dir() || lower.ends_with(".jar") || lower.ends_with(".zip") || lower.ends_with(".mrpack")) { return d; }
    let names = names_in(path);
    let has = |n: &str| names.iter().any(|x| x == n);
    let dir = |p: &str| names.iter().any(|x| x.starts_with(p));
    let mut kinds = vec![];
    if has("modrinth.index.json") || curseforge_manifest(path) { kinds.push(Kind::Modpack); }
    else if ["fabric.mod.json", "quilt.mod.json", "META-INF/mods.toml", "META-INF/neoforge.mods.toml"].iter().any(|n| has(n)) { kinds.push(Kind::Mod); }
    else {
        if has("pack.mcmeta") && dir("assets/") { kinds.push(Kind::ResourcePack); }
        if has("pack.mcmeta") && dir("data/") { kinds.push(Kind::DataPack); }
        if dir("shaders/") { kinds.push(Kind::Shader); }
    }
    // An old-style jar (mcmod.info, or nothing we know) is still a mod.
    if kinds.is_empty() && lower.ends_with(".jar") { kinds.push(Kind::Mod); }
    match kinds.len() {
        1 => d.kind = Some(kinds[0]),
        0 => d.could_be = vec![Kind::Mod, Kind::ResourcePack, Kind::Shader, Kind::DataPack],
        _ => d.could_be = kinds,
    }
    d
}

/// Copy a dropped file or folder into the instance's folder for `kind`.
/// Returns its content path (e.g. "mods/x.jar"). Refuses to overwrite.
pub fn add_file(paths: &Paths, inst: &Instance, src: &Path, kind: Kind) -> Result<String> {
    if kind == Kind::Modpack { return Err(Error::Other("Modpacks are imported as a new instance.".into())); }
    let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).ok_or_else(|| Error::Other("That file has no name.".into()))?;
    let horizon_file = { let l = name.to_lowercase(); l.ends_with(".hmod") || l.ends_with(".hshader") || src.join("horizon-mod.toml").is_file() };
    let horizon = inst.loader.kind == crate::instance::LoaderKind::Horizon;
    if horizon_file && !horizon { return Err(Error::Other(format!("{name} is for Horizon, not Minecraft: Java Edition. Add it to a Horizon instance."))); }
    if horizon && kind == Kind::Mod && !horizon_file { return Err(Error::Other(format!("{name} is a Java mod: Horizon can't load it."))); }
    // A native mod goes where Horizon builds it from (`horizon-native-mods/`).
    let native = horizon && kind == Kind::Mod && crate::horizon::hmod::read_manifest(src).is_ok_and(|m| m.is_native());
    let folder = kind.folder_for_file(inst, native);
    let rel = format!("{folder}/{name}");
    check_content_path(&rel)?;
    let game = inst.game_dir(paths);
    let dest = game.join(&rel);
    let taken = |p: &str| game.join(p).exists();
    if taken(&rel) || taken(&format!("{rel}.disabled")) {
        return Err(Error::Other(format!("{name} is already in {folder}.")));
    }
    if Manifest::load(paths, inst).items.iter().any(|i| i.path == rel) {
        return Err(Error::Other(format!("{name} is already in {folder}.")));
    }
    crate::paths::ensure_parent(&dest).at(&dest)?;
    if src.is_dir() { copy_dir(src, &dest)?; } else { std::fs::copy(src, &dest).at(&dest)?; }
    super::sync_horizon(paths, inst);
    Ok(rel)
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to).at(to)?;
    for e in std::fs::read_dir(from).at(from)?.flatten() {
        let (s, d) = (e.path(), to.join(e.file_name()));
        if e.file_type().map(|t| t.is_dir()).unwrap_or(false) { copy_dir(&s, &d)?; }
        else if s.is_file() { std::fs::copy(&s, &d).at(&d)?; }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::{Loader, LoaderKind};

    fn zip_with(path: &Path, entries: &[(&str, &str)]) {
        let mut w = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (n, body) in entries {
            w.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            std::io::Write::write_all(&mut w, body.as_bytes()).unwrap();
        }
        w.finish().unwrap();
    }

    #[test]
    fn tells_content_apart_by_what_is_inside() {
        let dir = tempfile::tempdir().unwrap();
        let p = |n: &str| dir.path().join(n);
        zip_with(&p("a.jar"), &[("fabric.mod.json", "{}")]);
        zip_with(&p("neo.jar"), &[("META-INF/neoforge.mods.toml", "")]);
        zip_with(&p("old.jar"), &[("mcmod.info", "")]);
        zip_with(&p("rp.zip"), &[("pack.mcmeta", "{}"), ("assets/minecraft/x.png", "")]);
        zip_with(&p("dp.zip"), &[("pack.mcmeta", "{}"), ("data/x/y.json", "")]);
        zip_with(&p("both.zip"), &[("pack.mcmeta", "{}"), ("assets/a", ""), ("data/b", "")]);
        zip_with(&p("shader.zip"), &[("shaders/final.fsh", "")]);
        zip_with(&p("pack.mrpack"), &[("modrinth.index.json", "{}")]);
        zip_with(&p("cf.zip"), &[("manifest.json", r#"{"minecraft":{},"files":[]}"#)]);
        zip_with(&p("mystery.zip"), &[("readme.txt", "")]);
        std::fs::create_dir_all(p("Folder Pack/assets")).unwrap();
        std::fs::write(p("Folder Pack/pack.mcmeta"), "{}").unwrap();
        let k = |n: &str| classify(&p(n)).kind;
        assert_eq!(k("a.jar"), Some(Kind::Mod));
        assert_eq!(k("neo.jar"), Some(Kind::Mod));
        assert_eq!(k("old.jar"), Some(Kind::Mod));
        assert_eq!(k("rp.zip"), Some(Kind::ResourcePack));
        assert_eq!(k("dp.zip"), Some(Kind::DataPack));
        assert_eq!(k("shader.zip"), Some(Kind::Shader));
        assert_eq!(k("pack.mrpack"), Some(Kind::Modpack));
        assert_eq!(k("cf.zip"), Some(Kind::Modpack));
        assert_eq!(k("Folder Pack"), Some(Kind::ResourcePack));
        let both = classify(&p("both.zip"));
        assert_eq!((both.kind, both.could_be), (None, vec![Kind::ResourcePack, Kind::DataPack]));
        assert_eq!(classify(&p("mystery.zip")).kind, None);

        let paths = Paths::new(dir.path().join("data"));
        let inst = Instance::new(&paths, "T", "1.21.4", Loader { kind: LoaderKind::Fabric, version: None });
        inst.save(&paths).unwrap();
        assert_eq!(add_file(&paths, &inst, &p("a.jar"), Kind::Mod).unwrap(), "mods/a.jar");
        assert!(add_file(&paths, &inst, &p("a.jar"), Kind::Mod).is_err(), "no overwriting");
        assert_eq!(add_file(&paths, &inst, &p("Folder Pack"), Kind::ResourcePack).unwrap(), "resourcepacks/Folder Pack");
        assert!(inst.game_dir(&paths).join("resourcepacks/Folder Pack/pack.mcmeta").is_file());
    }
}
