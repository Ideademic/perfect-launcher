//! What a shared instance's content looked like when it was pushed, to tell
//! the creator when there's something new to push and to tell receivers what
//! an update changes. Cheap: file sizes and modification times, no hashing.

use super::message::Changes;
use crate::content::{Manifest, is_disabled};
use crate::instance::Instance;
use crate::paths::Paths;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapItem {
    /// "modrinth:AANobbMI" for a site project, "file:mods/x.jar" for the person's own file.
    pub key: String,
    pub title: String,
    /// Game-dir relative, without ".disabled".
    pub path: String,
    pub enabled: bool,
    pub size: u64,
    /// Unix seconds.
    pub modified: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub minecraft: String,
    /// "fabric 0.16.14", "vanilla".
    pub loader: String,
    pub items: Vec<SnapItem>,
}

/// "fabric 0.16.14", or just "vanilla".
pub fn loader_label(inst: &Instance) -> String {
    let kind = serde_json::to_value(inst.loader.kind).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
    match inst.loader.version.as_deref().filter(|v| !v.is_empty()) {
        Some(v) => format!("{kind} {v}"),
        None => kind,
    }
}

/// The instance's content now.
pub fn take(paths: &Paths, inst: &Instance) -> Snapshot {
    let game = inst.game_dir(paths);
    let m = Manifest::load(paths, inst);
    let stat = |rel: &str| -> Option<(u64, i64)> {
        let md = std::fs::metadata(game.join(rel)).ok()?;
        let modified = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
        Some((if md.is_dir() { 0 } else { md.len() }, modified))
    };
    let mut items = vec![];
    for i in &m.items {
        let Some((size, modified)) = stat(&i.path) else { continue };
        let path = i.path.trim_end_matches(".disabled").to_string();
        let key = if i.project_id.is_empty() { format!("file:{path}") } else { format!("{}:{}", i.source.key(), i.project_id) };
        items.push(SnapItem { key, title: i.title.clone(), enabled: !is_disabled(&i.path), path, size, modified });
    }
    for f in m.local_files(paths, inst) {
        let Some((size, modified)) = stat(&f.path) else { continue };
        let path = f.path.trim_end_matches(".disabled").to_string();
        items.push(SnapItem { key: format!("file:{path}"), title: f.name.trim_end_matches(".disabled").to_string(), enabled: !is_disabled(&f.path), path, size, modified });
    }
    items.sort_by(|a, b| a.key.cmp(&b.key).then(a.path.cmp(&b.path)));
    items.dedup_by(|a, b| a.key == b.key && a.path == b.path);
    Snapshot { minecraft: inst.minecraft.clone(), loader: loader_label(inst), items }
}

/// Whether anything a push would send is different from `old`.
pub fn changed(old: &Snapshot, new: &Snapshot) -> bool { old != new }

/// What changed from `old` (what a friend has) to `new`. With no `old`
/// everything counts as added.
pub fn diff(old: Option<&Snapshot>, new: &Snapshot, folders: &[String]) -> Changes {
    let empty = Snapshot::default();
    let o = old.unwrap_or(&empty);
    let by_key = |s: &Snapshot| -> BTreeMap<String, SnapItem> { s.items.iter().filter(|i| i.enabled).map(|i| (i.key.clone(), i.clone())).collect() };
    let (a, b) = (by_key(o), by_key(new));
    let mut c = Changes { folders: folders.to_vec(), ..Default::default() };
    for (k, item) in &b {
        match a.get(k) {
            None => c.added.push(item.title.clone()),
            Some(prev) if prev.path != item.path || prev.size != item.size || prev.modified != item.modified => c.updated.push(item.title.clone()),
            Some(_) => {}
        }
    }
    for (k, item) in &a {
        if !b.contains_key(k) { c.removed.push(item.title.clone()); }
    }
    if old.is_some() {
        if o.minecraft != new.minecraft { c.minecraft = Some((o.minecraft.clone(), new.minecraft.clone())); }
        if o.loader != new.loader { c.loader = Some((o.loader.clone(), new.loader.clone())); }
    }
    for l in [&mut c.added, &mut c.removed, &mut c.updated] { l.sort_by_key(|s| s.to_lowercase()); }
    c.capped()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(key: &str, title: &str, path: &str, size: u64) -> SnapItem {
        SnapItem { key: key.into(), title: title.into(), path: path.into(), enabled: true, size, modified: 10 }
    }
    fn snap(items: Vec<SnapItem>) -> Snapshot { Snapshot { minecraft: "1.21.4".into(), loader: "fabric 0.16.14".into(), items } }

    #[test]
    fn detects_added_removed_and_updated() {
        let old = snap(vec![item("modrinth:sodium", "Sodium", "mods/sodium-1.jar", 5), item("modrinth:iris", "Iris", "mods/iris.jar", 7), item("file:mods/mine.jar", "mine.jar", "mods/mine.jar", 1)]);
        let new = snap(vec![item("modrinth:sodium", "Sodium", "mods/sodium-2.jar", 6), item("file:mods/mine.jar", "mine.jar", "mods/mine.jar", 1), item("curseforge:238222", "JEI", "mods/jei.jar", 3)]);
        assert!(changed(&old, &new));
        let c = diff(Some(&old), &new, &["config".into()]);
        assert_eq!(c.added, vec!["JEI"]);
        assert_eq!(c.removed, vec!["Iris"]);
        assert_eq!(c.updated, vec!["Sodium"]);
        assert_eq!(c.folders, vec!["config"]);
        assert!(c.minecraft.is_none());
    }

    #[test]
    fn unchanged_content_needs_no_push() {
        let a = snap(vec![item("modrinth:sodium", "Sodium", "mods/sodium.jar", 5)]);
        assert!(!changed(&a, &a.clone()));
        assert!(diff(Some(&a), &a, &[]).is_empty());
    }

    #[test]
    fn disabling_counts_as_removing_and_version_changes_show() {
        let old = snap(vec![item("modrinth:sodium", "Sodium", "mods/sodium.jar", 5)]);
        let mut new = old.clone();
        new.items[0].enabled = false;
        new.minecraft = "1.21.5".into();
        assert!(changed(&old, &new));
        let c = diff(Some(&old), &new, &[]);
        assert_eq!(c.removed, vec!["Sodium"]);
        assert_eq!(c.minecraft, Some(("1.21.4".into(), "1.21.5".into())));
    }

    #[test]
    fn first_share_lists_everything_as_added() {
        let new = snap(vec![item("modrinth:b", "Beta", "mods/b.jar", 1), item("modrinth:a", "alpha", "mods/a.jar", 1)]);
        let c = diff(None, &new, &[]);
        assert_eq!(c.added, vec!["alpha", "Beta"]);
        assert!(c.minecraft.is_none() && c.loader.is_none());
    }

    #[test]
    fn takes_a_snapshot_of_an_instance() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        let inst = Instance::new(&paths, "Snap", "1.21.4", crate::instance::Loader { kind: crate::instance::LoaderKind::Fabric, version: Some("0.16.14".into()) });
        inst.save(&paths).unwrap();
        let mods = inst.game_dir(&paths).join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::write(mods.join("mine.jar"), b"jar").unwrap();
        std::fs::write(mods.join("off.jar.disabled"), b"jar2").unwrap();
        let s = take(&paths, &inst);
        assert_eq!(s.loader, "fabric 0.16.14");
        let keys: Vec<(&str, bool)> = s.items.iter().map(|i| (i.key.as_str(), i.enabled)).collect();
        assert_eq!(keys, vec![("file:mods/mine.jar", true), ("file:mods/off.jar", false)]);
    }
}
