//! Instances: a game directory plus `instance.json` describing what to run.

use crate::error::IoCtx;
use crate::paths::Paths;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoaderKind { Vanilla, Fabric, Quilt, Forge, NeoForge, Horizon }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Loader {
    pub kind: LoaderKind,
    /// Loader version (e.g. Fabric "0.16.9", NeoForge "21.1.77"). None for vanilla.
    pub version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Instance {
    pub id: String,
    pub name: String,
    pub minecraft: String,
    pub loader: Loader,
    #[serde(default)]
    pub memory_mb: Option<u32>,
    #[serde(default)]
    pub java_path: Option<String>,
    #[serde(default)]
    pub jvm_args: Vec<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub created: Option<chrono::DateTime<chrono::Utc>>,
    #[serde(default)]
    pub last_played: Option<chrono::DateTime<chrono::Utc>>,
    /// Where this came from (e.g. "modrinth:<project>:<version>").
    #[serde(default)]
    pub source: Option<String>,
    /// Game window size for this instance; None uses the global setting.
    #[serde(default)]
    pub resolution: Option<(u32, u32)>,
    /// Total time played, in seconds.
    #[serde(default)]
    pub playtime_secs: u64,
    /// Length of the last session, in seconds.
    #[serde(default)]
    pub last_session_secs: Option<u64>,
    /// Pinned to the top of the Library.
    #[serde(default)]
    pub pinned: bool,
    /// The last symbol icon ("symbol:…"), kept while a picture or the loader badge is shown.
    #[serde(default)]
    pub symbol_icon: Option<String>,
    /// The last picture icon ("image:<file>"), kept (file and all) while another icon is shown.
    #[serde(default)]
    pub picture_icon: Option<String>,
}

/// The picture file of an "image:<file>" icon, when it's a safe name in the instance folder.
pub fn icon_picture_file(icon: &str) -> Option<&str> {
    icon.strip_prefix("image:").filter(|f| f.starts_with("icon-") && f.ends_with(".png") && !f.contains(['/', '\\']) && !f.contains(".."))
}

/// Whether `icon` is a well-formed "symbol:<shape>:<#rrggbb>:<symbol>".
pub fn is_symbol_icon(icon: &str) -> bool {
    let p: Vec<&str> = icon.split(':').collect();
    let word = |s: &str| !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    p.len() == 4 && p[0] == "symbol" && word(p[1]) && word(p[3])
        && p[2].len() == 7 && p[2].starts_with('#') && p[2][1..].chars().all(|c| c.is_ascii_hexdigit())
}

fn slug(name: &str) -> String {
    let s: String = name.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    if s.is_empty() { "instance".into() } else { s }
}

/// Reject anything that isn't a plain, single folder name under `instances/`
/// (ids come from the UI, so `..`, separators, drive letters and absolute
/// paths must never reach a file system call).
pub fn check_id(id: &str) -> Result<()> {
    use std::path::{Component, Path};
    let bad = id.is_empty() || id == "." || id == ".."
        || id.contains(['/', '\\', ':', '\0'])
        || {
            let mut c = Path::new(id).components();
            !matches!((c.next(), c.next()), (Some(Component::Normal(_)), None))
        };
    if bad { Err(Error::Other("That instance doesn't exist.".into())) } else { Ok(()) }
}

/// A folder name under `instances/` for `name` that isn't taken yet, by an
/// instance or by world backups left from a deleted instance with that id.
fn free_id(paths: &Paths, name: &str) -> String {
    let base = slug(name);
    let mut id = base.clone();
    let mut n = 2;
    while paths.instance_dir(&id).exists() || paths.backups().join(&id).exists() { id = format!("{base}-{n}"); n += 1; }
    id
}

/// Files a copy of an instance must not take along (relative to the instance
/// folder): shortcuts belong to the original, so deleting the copy can't remove them;
/// the sharing link too, so a copy isn't the shared instance (or a second receiver of it).
const NOT_COPIED: [&str; 3] = [".perfectlauncher/shortcuts.json", ".perfectlauncher/shortcut.ico", crate::share::LINK_FILE];

/// Copy a folder's contents into `to` (created), except `skip` (paths relative
/// to the first `from`, '/'-separated). Symlinks stay links on Unix.
fn copy_dir(from: &std::path::Path, to: &std::path::Path, rel: &str, skip: &[&str]) -> Result<()> {
    std::fs::create_dir_all(to).at(to)?;
    for e in std::fs::read_dir(from).at(from)? {
        let e = e.at(from)?;
        let (src, dest) = (e.path(), to.join(e.file_name()));
        let here = format!("{rel}{}", e.file_name().to_string_lossy());
        if skip.contains(&here.as_str()) { continue; }
        let ty = e.file_type().at(&src)?;
        if ty.is_dir() {
            copy_dir(&src, &dest, &format!("{here}/"), skip)?;
        } else if ty.is_symlink() {
            #[cfg(unix)]
            { let target = std::fs::read_link(&src).at(&src)?; std::os::unix::fs::symlink(target, &dest).at(&dest)?; }
            #[cfg(not(unix))]
            { if src.is_file() { std::fs::copy(&src, &dest).at(&dest)?; } }
        } else {
            std::fs::copy(&src, &dest).at(&dest)?;
        }
    }
    Ok(())
}

impl Instance {
    pub fn new(paths: &Paths, name: &str, minecraft: &str, loader: Loader) -> Self {
        let id = free_id(paths, name);
        Instance {
            id, name: name.into(), minecraft: minecraft.into(), loader,
            memory_mb: None, java_path: None, jvm_args: vec![], icon: None,
            created: Some(chrono::Utc::now()), last_played: None, source: None,
            resolution: None, playtime_secs: 0, last_session_secs: None, pinned: false,
            symbol_icon: None, picture_icon: None,
        }
    }

    pub fn game_dir(&self, paths: &Paths) -> std::path::PathBuf { paths.instance_dir(&self.id).join("minecraft") }

    /// Remember the current icon as the last symbol or picture, so switching away keeps it.
    pub fn remember_icon(&mut self) {
        match self.icon.as_deref() {
            Some(i) if is_symbol_icon(i) => self.symbol_icon = Some(i.to_string()),
            Some(i) if icon_picture_file(i).is_some() => self.picture_icon = Some(i.to_string()),
            _ => {}
        }
    }

    pub fn save(&self, paths: &Paths) -> Result<()> {
        let mut this = self.clone();
        this.remember_icon();
        let dir = paths.instance_dir(&self.id);
        std::fs::create_dir_all(self.game_dir(paths)).at(&dir)?;
        let file = dir.join("instance.json");
        let json = serde_json::to_vec_pretty(&this).map_err(|e| Error::Other(e.to_string()))?;
        let tmp = file.with_extension("json.tmp");
        std::fs::write(&tmp, json).at(&tmp)?;
        std::fs::rename(&tmp, &file).at(&file)
    }

    pub fn load(paths: &Paths, id: &str) -> Result<Self> {
        check_id(id)?;
        let file = paths.instance_dir(id).join("instance.json");
        let data = std::fs::read(&file).at(&file)?;
        serde_json::from_slice(&data).map_err(|source| Error::Json { what: file.display().to_string(), source })
    }

    /// Copy the whole instance folder (game files, content.json,
    /// .perfectlauncher, icon picture) to a new instance called `name`.
    /// Shortcuts stay with the original. Play time starts over.
    pub fn duplicate(&self, paths: &Paths, name: &str) -> Result<Instance> {
        let mut copy = self.clone();
        copy.id = free_id(paths, name);
        copy.name = name.to_string();
        copy.created = Some(chrono::Utc::now());
        copy.last_played = None;
        copy.playtime_secs = 0;
        copy.last_session_secs = None;
        copy.pinned = false;
        let dest = paths.instance_dir(&copy.id);
        if let Err(err) = copy_dir(&paths.instance_dir(&self.id), &dest, "", &NOT_COPIED).and_then(|_| copy.save(paths)) {
            let _ = std::fs::remove_dir_all(&dest);
            return Err(err);
        }
        Ok(copy)
    }

    /// Add a finished session's length to the play time (re-reading the file,
    /// so edits made while the game ran aren't lost).
    pub fn record_session(paths: &Paths, id: &str, secs: u64) -> Result<()> {
        let mut inst = Self::load(paths, id)?;
        inst.playtime_secs = inst.playtime_secs.saturating_add(secs);
        inst.last_session_secs = Some(secs);
        inst.save(paths)
    }

    pub fn list(paths: &Paths) -> Vec<Self> {
        let Ok(rd) = std::fs::read_dir(paths.instances()) else { return vec![] };
        let mut v: Vec<Self> = rd.flatten()
            .filter_map(|e| Self::load(paths, &e.file_name().to_string_lossy()).ok())
            .collect();
        v.sort_by(|a, b| b.last_played.cmp(&a.last_played).then(a.name.cmp(&b.name)));
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_copies_everything_under_a_new_id() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        let mut a = Instance::new(&paths, "Survival", "1.21.4", Loader { kind: LoaderKind::Fabric, version: Some("0.16.9".into()) });
        a.last_played = Some(chrono::Utc::now());
        a.save(&paths).unwrap();
        let root = paths.instance_dir(&a.id);
        let files = ["content.json", ".perfectlauncher/export.json", "minecraft/mods/a.jar", "minecraft/saves/w/level.dat"];
        for f in files.iter().chain(&NOT_COPIED) {
            std::fs::create_dir_all(root.join(f).parent().unwrap()).unwrap();
            std::fs::write(root.join(f), f).unwrap();
        }
        let b = a.duplicate(&paths, "Survival (copy)").unwrap();
        assert_eq!(b.id, "survival-copy");
        assert!(b.last_played.is_none());
        let loaded = Instance::load(&paths, &b.id).unwrap();
        assert_eq!((loaded.name.as_str(), loaded.minecraft.as_str()), ("Survival (copy)", "1.21.4"));
        for f in files {
            assert_eq!(std::fs::read_to_string(paths.instance_dir(&b.id).join(f)).unwrap(), f);
        }
        // Shortcuts belong to the original.
        for f in NOT_COPIED { assert!(!paths.instance_dir(&b.id).join(f).exists(), "{f}"); }
        // The original is untouched; another copy gets the next free id.
        assert_eq!(Instance::load(&paths, &a.id).unwrap().name, "Survival");
        assert_eq!(a.duplicate(&paths, "Survival (copy)").unwrap().id, "survival-copy-2");
    }

    #[test]
    fn ids_are_single_folder_names() {
        for ok in ["survival", "my-pack-2", "..dots"] { assert!(check_id(ok).is_ok(), "{ok}"); }
        for bad in ["", ".", "..", "a/b", "a\\b", "../x", "/abs", "C:", "C:\\x", "\\\\server\\share"] {
            assert!(check_id(bad).is_err(), "{bad}");
        }
        let dir = tempfile::tempdir().unwrap();
        assert!(Instance::load(&Paths::new(dir.path()), "../outside").is_err());
    }

    #[test]
    fn new_ids_skip_left_over_backups() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        std::fs::create_dir_all(paths.backups().join("survival")).unwrap();
        let i = Instance::new(&paths, "Survival", "1.21.4", Loader { kind: LoaderKind::Vanilla, version: None });
        assert_eq!(i.id, "survival-2");
    }

    #[test]
    fn sessions_add_up() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        let i = Instance::new(&paths, "T", "1.21.4", Loader { kind: LoaderKind::Vanilla, version: None });
        i.save(&paths).unwrap();
        Instance::record_session(&paths, &i.id, 60).unwrap();
        Instance::record_session(&paths, &i.id, 90).unwrap();
        let i = Instance::load(&paths, &i.id).unwrap();
        assert_eq!((i.playtime_secs, i.last_session_secs), (150, Some(90)));
    }

    #[test]
    fn slugs() {
        assert_eq!(super::slug("My Cool Pack!! 1.21"), "my-cool-pack-1-21");
        assert_eq!(super::slug("✨"), "instance");
    }
}
