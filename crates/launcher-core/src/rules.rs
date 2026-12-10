//! Mojang's `rules` evaluation for libraries and arguments.

use crate::platform::Platform;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rule {
    pub action: Action,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<OsRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub features: Option<HashMap<String, bool>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action { Allow, Disallow }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OsRule {
    pub name: Option<String>,
    pub arch: Option<String>,
    pub version: Option<String>,
}

/// Launcher features we can turn on. Anything not listed is "off".
#[derive(Debug, Clone, Default)]
pub struct Features {
    pub has_custom_resolution: bool,
    /// Launch straight into a world (1.20+ `--quickPlaySingleplayer`).
    pub is_quick_play_singleplayer: bool,
    /// Launch straight into a server (1.20+ `--quickPlayMultiplayer`).
    pub is_quick_play_multiplayer: bool,
}

impl Features {
    fn get(&self, name: &str) -> bool {
        match name {
            "has_custom_resolution" => self.has_custom_resolution,
            "is_quick_play_singleplayer" => self.is_quick_play_singleplayer,
            "is_quick_play_multiplayer" => self.is_quick_play_multiplayer,
            // is_demo_user, has_quick_plays_support (the quick play log), is_quick_play_realms, etc.
            _ => false,
        }
    }
}

fn os_matches(rule: &OsRule, p: &Platform) -> bool {
    if let Some(name) = &rule.name {
        // Some third-party profiles say "macos" instead of "osx".
        let ok = name == p.rule_os_name() || (name == "macos" && p.rule_os_name() == "osx");
        if !ok { return false; }
    }
    if let Some(arch) = &rule.arch {
        let ok = match arch.as_str() {
            "x86" => p.rule_arch() == "x86",
            "x86_64" | "amd64" => p.rule_arch() == "x86_64",
            "arm64" | "aarch64" => p.rule_arch() == "arm64",
            other => other == p.rule_arch(),
        };
        if !ok { return false; }
    }
    if let Some(re) = &rule.version {
        let v = Platform::os_version();
        if !v.is_empty() {
            if let Ok(re) = regex::Regex::new(re) {
                if !re.is_match(&v) { return false; }
            }
        }
    }
    true
}

/// Returns whether something guarded by `rules` applies on this platform.
/// No rules means allowed. Otherwise the last matching rule decides; if none
/// matches, it's disallowed.
pub fn allowed(rules: &[Rule], p: &Platform, f: &Features) -> bool {
    if rules.is_empty() { return true; }
    let mut result = false;
    for r in rules {
        let mut matches = true;
        if let Some(os) = &r.os { matches &= os_matches(os, p); }
        if let Some(feats) = &r.features {
            matches &= feats.iter().all(|(k, v)| f.get(k) == *v);
        }
        if matches { result = r.action == Action::Allow; }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{Arch, Os};
    fn mac_arm() -> Platform { Platform { os: Os::MacOs, arch: Arch::Aarch64 } }

    #[test]
    fn allow_all_but_osx() {
        let rules: Vec<Rule> = serde_json::from_str(r#"[{"action":"allow"},{"action":"disallow","os":{"name":"osx"}}]"#).unwrap();
        assert!(!allowed(&rules, &mac_arm(), &Features::default()));
        let linux = Platform { os: Os::Linux, arch: Arch::X86_64 };
        assert!(allowed(&rules, &linux, &Features::default()));
    }

    #[test]
    fn arch_rule() {
        let rules: Vec<Rule> = serde_json::from_str(r#"[{"action":"allow","os":{"name":"osx","arch":"arm64"}}]"#).unwrap();
        assert!(allowed(&rules, &mac_arm(), &Features::default()));
        let intel = Platform { os: Os::MacOs, arch: Arch::X86_64 };
        assert!(!allowed(&rules, &intel, &Features::default()));
    }

    #[test]
    fn features_off_by_default() {
        let rules: Vec<Rule> = serde_json::from_str(r#"[{"action":"allow","features":{"is_demo_user":true}}]"#).unwrap();
        assert!(!allowed(&rules, &mac_arm(), &Features::default()));
    }

    #[test]
    fn quick_play_features() {
        let rules: Vec<Rule> = serde_json::from_str(r#"[{"action":"allow","features":{"is_quick_play_multiplayer":true}}]"#).unwrap();
        assert!(!allowed(&rules, &mac_arm(), &Features::default()));
        assert!(allowed(&rules, &mac_arm(), &Features { is_quick_play_multiplayer: true, ..Default::default() }));
    }
}
