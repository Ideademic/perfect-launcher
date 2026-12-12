//! On-disk layout. Shared data (libraries, assets, runtimes, versions) lives
//! once; each instance gets its own game directory.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Paths {
    pub root: PathBuf,
}

impl Paths {
    pub fn new(root: impl Into<PathBuf>) -> Self { Paths { root: root.into() } }

    /// `~/Library/Application Support/Perfect Launcher` on macOS,
    /// `%APPDATA%\Perfect Launcher` on Windows.
    pub fn default_root() -> PathBuf {
        dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("Perfect Launcher")
    }

    pub fn libraries(&self) -> PathBuf { self.root.join("libraries") }
    pub fn assets(&self) -> PathBuf { self.root.join("assets") }
    pub fn versions(&self) -> PathBuf { self.root.join("versions") }
    pub fn runtimes(&self) -> PathBuf { self.root.join("runtimes") }
    pub fn instances(&self) -> PathBuf { self.root.join("instances") }
    pub fn cache(&self) -> PathBuf { self.root.join("cache") }
    /// World backups: `backups/<instance id>/<world folder>/<timestamp>.zip`.
    pub fn backups(&self) -> PathBuf { self.root.join("backups") }
    pub fn natives(&self, version_id: &str) -> PathBuf { self.root.join("natives").join(version_id) }
    pub fn version_json(&self, id: &str) -> PathBuf { self.versions().join(id).join(format!("{id}.json")) }
    pub fn version_jar(&self, id: &str) -> PathBuf { self.versions().join(id).join(format!("{id}.jar")) }
    pub fn library(&self, rel: &str) -> PathBuf { self.libraries().join(rel) }
    pub fn asset_object(&self, hash: &str) -> PathBuf { self.assets().join("objects").join(&hash[..2]).join(hash) }
    pub fn asset_index(&self, id: &str) -> PathBuf { self.assets().join("indexes").join(format!("{id}.json")) }
    pub fn log_config(&self, id: &str) -> PathBuf { self.assets().join("log_configs").join(id) }
    pub fn settings_file(&self) -> PathBuf { self.root.join("settings.json") }
    pub fn accounts_file(&self) -> PathBuf { self.root.join("accounts.json") }
    /// The local skin library: `<sha1>.png` files plus `index.json`.
    pub fn skins(&self) -> PathBuf { self.root.join("skins") }
    /// Nostr sharing: friends, shares and what was received (`share::State`). Never the secret key.
    pub fn sharing(&self) -> PathBuf { self.root.join("sharing") }
    /// Perfect Source Tool's unsaved changes: `<owner>__<repo>/<branch>.json` plus `icons/<op id>.png`
    /// (see `content::custom::drafts`).
    pub fn source_tool_drafts(&self) -> PathBuf { self.root.join("source-tool-drafts") }

    pub fn instance_dir(&self, id: &str) -> PathBuf { self.instances().join(id) }
}

pub fn ensure_parent(p: &Path) -> std::io::Result<()> {
    if let Some(parent) = p.parent() { std::fs::create_dir_all(parent)?; }
    Ok(())
}
