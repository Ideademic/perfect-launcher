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
    pub curseforge_key: Option<String>,
    /// Look for a new Perfect Launcher version on startup.
    pub auto_check_updates: bool,
    /// UI language ("en-US", "es-419", "es-ES", "pt-BR"); None follows the system.
    /// Rust doesn't translate anything yet; see LOCALIZATION.md.
    pub language: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            accent: "#3d7a4f".into(),
            scheme: "auto".into(),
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
            auto_check_updates: true,
            language: None,
        }
    }
}

impl Settings {
    pub fn load(paths: &Paths) -> Self {
        std::fs::read(paths.settings_file()).ok()
            .and_then(|d| serde_json::from_slice(&d).ok())
            .unwrap_or_default()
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
