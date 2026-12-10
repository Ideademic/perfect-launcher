//! Forge and NeoForge: download the official installer and run it headless
//! into our data folder. This is what the installers are designed for, so
//! it keeps working when their internal processors change.

use crate::download::{download_all, Job};
use crate::error::IoCtx;
use crate::http::Http;
use crate::paths::Paths;
use crate::{Error, Result};

#[derive(Debug, Clone, Copy)]
pub enum Flavor { Forge, NeoForge }

pub fn installer_url(flavor: Flavor, minecraft: &str, loader: &str) -> String {
    match flavor {
        Flavor::Forge => {
            let full = format!("{minecraft}-{loader}");
            format!("https://maven.minecraftforge.net/net/minecraftforge/forge/{full}/forge-{full}-installer.jar")
        }
        Flavor::NeoForge => format!("https://maven.neoforged.net/releases/net/neoforged/neoforge/{loader}/neoforge-{loader}-installer.jar"),
    }
}

/// Version id the installer writes into `versions/`.
pub fn profile_id(flavor: Flavor, minecraft: &str, loader: &str) -> String {
    match flavor {
        Flavor::Forge => format!("{minecraft}-forge-{loader}"),
        Flavor::NeoForge => format!("neoforge-{loader}"),
    }
}

pub async fn install(http: &Http, paths: &Paths, java: &std::path::Path, flavor: Flavor, minecraft: &str, loader: &str) -> Result<String> {
    let id = profile_id(flavor, minecraft, loader);
    if paths.version_json(&id).exists() { return Ok(id); }

    let url = installer_url(flavor, minecraft, loader);
    let jar = paths.cache().join("installers").join(url.rsplit('/').next().unwrap());
    download_all(http, vec![Job::new(&url, &jar)], 1, None).await?;

    // The installers refuse to run without a launcher_profiles.json.
    std::fs::create_dir_all(&paths.root).at(&paths.root)?;
    let profiles = paths.root.join("launcher_profiles.json");
    if !profiles.exists() { std::fs::write(&profiles, br#"{"profiles":{}}"#).at(&profiles)?; }

    let mut cmd = tokio::process::Command::new(java);
    #[cfg(windows)]
    cmd.creation_flags(crate::platform::CREATE_NO_WINDOW);
    let out = cmd
        .arg("-Djava.awt.headless=true")
        .arg("-jar").arg(&jar)
        .arg("--installClient").arg(&paths.root)
        .current_dir(&paths.root)
        .output().await
        .map_err(|e| Error::Other(format!("Couldn't start the {flavor:?} installer: {e}")))?;
    if !out.status.success() || !paths.version_json(&id).exists() {
        let log = String::from_utf8_lossy(&out.stdout);
        let tail: String = log.lines().rev().take(15).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n");
        return Err(Error::Other(format!("The {flavor:?} installer failed:\n{tail}")));
    }
    Ok(id)
}

/// Loader versions available for `minecraft`, newest first.
pub async fn versions(http: &Http, flavor: Flavor, minecraft: &str) -> Result<Vec<String>> {
    Ok(list(http, flavor, minecraft).await?.into_iter().map(|v| v.version).collect())
}

/// Loader versions for `minecraft`, newest first, each marked when it's a pre-release.
pub async fn list(http: &Http, flavor: Flavor, minecraft: &str) -> Result<Vec<super::LoaderVersionItem>> {
    match flavor {
        Flavor::Forge => {
            // {"1.20.1": ["1.20.1-47.2.0", ...]}
            let map: std::collections::HashMap<String, Vec<String>> =
                http.get_json("https://files.minecraftforge.net/net/minecraftforge/forge/maven-metadata.json").await?;
            let prefix = format!("{minecraft}-");
            let mut v: Vec<String> = map.get(minecraft).cloned().unwrap_or_default()
                .into_iter().filter_map(|s| s.strip_prefix(&prefix).map(str::to_string)).collect();
            v.reverse();
            // Forge has no pre-release suffixes; until a build is "recommended" for a
            // Minecraft version, Forge itself calls that version's builds beta.
            #[derive(serde::Deserialize)]
            struct Promos { promos: std::collections::HashMap<String, String> }
            let recommended = match http.get_json::<Promos>("https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json").await {
                Ok(p) => p.promos.contains_key(&format!("{minecraft}-recommended")),
                Err(_) => true,
            };
            Ok(v.into_iter().map(|version| super::LoaderVersionItem { pre: !recommended || super::is_pre(&version), version }).collect())
        }
        Flavor::NeoForge => {
            #[derive(serde::Deserialize)]
            struct Resp { versions: Vec<String> }
            let r: Resp = http.get_json("https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge").await?;
            let Some(prefix) = neoforge_prefix(minecraft) else { return Ok(vec![]) };
            let mut v: Vec<String> = r.versions.into_iter().filter(|s| s.starts_with(&prefix)).collect();
            v.reverse();
            Ok(v.into_iter().map(|version| super::LoaderVersionItem { pre: super::is_pre(&version), version }).collect())
        }
    }
}

/// The NeoForge version prefix for a Minecraft version. NeoForge encodes it:
/// 1.21.1 -> "21.1.", 1.21 -> "21.0.", and for year versions 26.4 -> "26.4.0.", 26.1.1 -> "26.1.1.".
pub fn neoforge_prefix(minecraft: &str) -> Option<String> {
    let parts: Vec<&str> = minecraft.split('.').collect();
    if parts.iter().any(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_digit())) { return None; }
    match parts.as_slice() {
        ["1", a, b] => Some(format!("{a}.{b}.")),
        ["1", a] => Some(format!("{a}.0.")),
        [y, m] => Some(format!("{y}.{m}.0.")),
        [y, m, p] => Some(format!("{y}.{m}.{p}.")),
        _ => None,
    }
}

#[cfg(test)]
mod prefix_tests {
    use super::neoforge_prefix as p;
    #[test]
    fn neoforge_prefixes() {
        assert_eq!(p("1.21.1").as_deref(), Some("21.1."));
        assert_eq!(p("1.21").as_deref(), Some("21.0."));
        assert_eq!(p("26.4").as_deref(), Some("26.4.0."));
        assert_eq!(p("26.1.1").as_deref(), Some("26.1.1."));
        assert_eq!(p("24w14potato"), None);
        assert_eq!(p("1.21.5-pre1"), None);
    }
}
