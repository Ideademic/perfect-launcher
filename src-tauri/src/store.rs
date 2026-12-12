//! Settings (plain JSON) and accounts (summaries in JSON, tokens in the OS keychain).

use launcher_core::auth::Account;
use launcher_core::paths::Paths;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Seed color for the Material 3 scheme.
    pub accent: String,
    /// "light" | "dark" | "auto"
    pub scheme: String,
    /// Animations: "system" (follow the OS's reduce-motion setting) | "reduced" | "full".
    pub motion: String,
    /// Color contrast: "system" (follow the OS's increase-contrast setting) | "standard" | "high".
    pub contrast: String,
    pub memory_mb: u32,
    pub concurrency: usize,
    pub show_snapshots: bool,
    pub close_on_launch: bool,
    pub java_path: Option<String>,
    /// Download Mojang's Java without asking when no installed Java fits.
    pub auto_download_java: bool,
    pub jvm_args: Vec<String>,
    pub resolution: Option<(u32, u32)>,
    /// Advanced override for the Azure app client ID. Empty or None uses the built-in one.
    pub client_id: Option<String>,
    /// Before Settings → Sources: the CurseForge key. Read once and moved to the keychain.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub curseforge_key: Option<String>,
    /// Settings → Sources, in priority order (API keys are in the keychain).
    pub sources: Vec<launcher_core::content::custom::SourceConfig>,
    /// Look for a new Perfect Launcher version on startup.
    pub auto_check_updates: bool,
    /// UI language ("en-US", "es-419", "es-ES", "pt-BR"); None follows the system.
    /// Rust doesn't translate anything yet; see LOCALIZATION.md.
    pub language: Option<String>,
    /// Sharing: Nostr relays for messages to and from friends.
    pub share_relays: Vec<String>,
    /// Sharing: Blossom servers packs are uploaded to (all of them at once).
    pub share_servers: Vec<String>,
    /// Check mods for problems the loader would refuse (missing or too old dependencies, duplicates…) before each launch.
    pub check_mods_before_launch: bool,
    /// Inbox categories ("friends", "packs", "downloads", "updates", "problems") that don't show in the inbox.
    pub inbox_muted: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            accent: "#3d7a4f".into(),
            scheme: "auto".into(),
            motion: "system".into(),
            contrast: "system".into(),
            memory_mb: 4096,
            concurrency: 24,
            show_snapshots: false,
            close_on_launch: false,
            java_path: None,
            auto_download_java: false,
            jvm_args: vec![],
            resolution: None,
            client_id: None,
            curseforge_key: None,
            sources: launcher_core::content::custom::builtins(),
            auto_check_updates: true,
            language: None,
            share_relays: launcher_core::share::default_relays(),
            share_servers: launcher_core::share::default_servers(),
            check_mods_before_launch: true,
            inbox_muted: vec![],
        }
    }
}

impl Settings {
    pub fn load(paths: &Paths) -> Self {
        let mut s: Settings = std::fs::read(paths.settings_file()).ok()
            .and_then(|d| serde_json::from_slice(&d).ok())
            .unwrap_or_default();
        // Settings from before Sources have none: the built-ins in their usual order.
        s.sources = launcher_core::content::custom::normalize(std::mem::take(&mut s.sources));
        s
    }

    /// Move a CurseForge key from settings.json (where it was before Sources)
    /// into the keychain. Keeps it in the file if the keychain can't take it.
    pub fn migrate_curseforge_key(&mut self, paths: &Paths) {
        let Some(key) = self.curseforge_key.clone().filter(|k| !k.trim().is_empty()) else { return };
        if load_source_key("curseforge").is_none() && save_source_key("curseforge", Some(key.trim())).is_err() { return; }
        self.curseforge_key = None;
        let _ = self.save(paths);
    }
    pub fn save(&self, paths: &Paths) -> Result<(), String> {
        std::fs::create_dir_all(&paths.root).map_err(|e| e.to_string())?;
        let tmp = paths.settings_file().with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self).unwrap()).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, paths.settings_file()).map_err(|e| e.to_string())
    }
    pub fn client_id(&self) -> Option<String> {
        self.client_id.clone().filter(|s| !s.trim().is_empty())
            .or_else(|| option_env!("PERFECT_LAUNCHER_CLIENT_ID").filter(|s| !s.trim().is_empty()).map(str::to_string))
            .or_else(|| Some(DEFAULT_CLIENT_ID.to_string()))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountSummary {
    pub uuid: String,
    pub name: String,
    pub skin_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AccountList {
    pub active: Option<String>,
    pub accounts: Vec<AccountSummary>,
}

/// Perfect Launcher's own Azure app registration. A public OAuth client ID, not a secret.
/// Forks should register their own and set PERFECT_LAUNCHER_CLIENT_ID at build time.
pub const DEFAULT_CLIENT_ID: &str = "a453a229-82e1-4246-b54b-07f60903ea72";

const KEYCHAIN_SERVICE: &str = "Perfect Launcher";

impl AccountList {
    pub fn load(paths: &Paths) -> Self {
        std::fs::read(paths.accounts_file()).ok()
            .and_then(|d| serde_json::from_slice(&d).ok())
            .unwrap_or_default()
    }
    pub fn save(&self, paths: &Paths) -> Result<(), String> {
        std::fs::create_dir_all(&paths.root).map_err(|e| e.to_string())?;
        std::fs::write(paths.accounts_file(), serde_json::to_vec_pretty(self).unwrap()).map_err(|e| e.to_string())
    }
    pub fn upsert(&mut self, a: &Account) {
        let summary = AccountSummary {
            uuid: a.profile.id.clone(),
            name: a.profile.name.clone(),
            skin_url: a.profile.skins.iter().find(|s| s.state == "ACTIVE").map(|s| s.url.replacen("http://", "https://", 1)),
        };
        match self.accounts.iter_mut().find(|x| x.uuid == summary.uuid) {
            Some(x) => *x = summary,
            None => self.accounts.push(summary),
        }
        if self.active.is_none() { self.active = Some(a.profile.id.clone()); }
    }
    pub fn remove(&mut self, uuid: &str) {
        self.accounts.retain(|a| a.uuid != uuid);
        if self.active.as_deref() == Some(uuid) { self.active = self.accounts.first().map(|a| a.uuid.clone()); }
        let _ = keyring::Entry::new(KEYCHAIN_SERVICE, uuid).and_then(|e| e.delete_credential());
    }
}

pub fn save_secret(a: &Account) -> Result<(), String> {
    let entry = keyring::Entry::new(KEYCHAIN_SERVICE, &a.profile.id).map_err(|e| e.to_string())?;
    entry.set_password(&serde_json::to_string(a).unwrap()).map_err(|e| format!("Couldn't save to the Keychain: {e}"))
}

pub fn load_secret(uuid: &str) -> Result<Account, String> {
    let entry = keyring::Entry::new(KEYCHAIN_SERVICE, uuid).map_err(|e| e.to_string())?;
    let s = entry.get_password().map_err(|_| "This account needs to sign in again.".to_string())?;
    serde_json::from_str(&s).map_err(|e| e.to_string())
}

/// The sharing identity's secret key (nsec): only ever in the keychain.
fn share_key_entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new(KEYCHAIN_SERVICE, "sharing:nostr-key").map_err(|e| e.to_string())
}

/// The sharing identity's secret key (bech32 nsec), if there is one.
pub fn load_share_key() -> Option<String> {
    share_key_entry().ok()?.get_password().ok().filter(|k| !k.is_empty())
}

pub fn save_share_key(nsec: &str) -> Result<(), String> {
    share_key_entry()?.set_password(nsec).map_err(|e| format!("Couldn't save your sharing key to the keychain: {e}"))
}

/// The keychain entry of a source's API key ("modrinth", "curseforge" or a custom id).
fn source_entry(id: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(KEYCHAIN_SERVICE, &format!("source-key:{id}")).map_err(|e| e.to_string())
}

/// A source's API key from the keychain, if it has one.
pub fn load_source_key(id: &str) -> Option<String> {
    source_entry(id).ok()?.get_password().ok().filter(|k| !k.is_empty())
}

/// Save (or with None / "", delete) a source's API key in the keychain.
pub fn save_source_key(id: &str, key: Option<&str>) -> Result<(), String> {
    let entry = source_entry(id)?;
    match key.map(str::trim).filter(|k| !k.is_empty()) {
        Some(k) => entry.set_password(k).map_err(|e| format!("Couldn't save the API key to the keychain: {e}")),
        None => match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("Couldn't remove the API key from the keychain: {e}")),
        },
    }
}
