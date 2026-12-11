//! Mod loaders. Fabric and Quilt publish ready-made launcher profiles;
//! Forge and NeoForge are installed by running their official installers.

pub mod fabric;
pub mod forge;

/// A loader version and whether it's a pre-release (beta, alpha, rc...).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct LoaderVersionItem { pub version: String, pub pre: bool }

/// Pre-release by its name: "26.4.0.1-beta", "0.20.0-beta.9", "1.0.0-rc.1", "0.1-alpha".
pub fn is_pre(version: &str) -> bool {
    let v = version.to_ascii_lowercase();
    ["alpha", "beta", "-rc", ".rc", "-pre", "snapshot"].iter().any(|t| v.contains(t))
}

/// Versions of a loader for `minecraft`, newest first, with pre-releases marked.
pub async fn list(http: &Http, kind: crate::instance::LoaderKind, minecraft: &str) -> crate::Result<Vec<LoaderVersionItem>> {
    use crate::instance::LoaderKind as K;
    let fab = |v: Vec<fabric::LoaderVersion>| v.into_iter().map(|v| LoaderVersionItem { pre: is_pre(&v.version), version: v.version }).collect();
    Ok(match kind {
        K::Vanilla => vec![],
        K::Fabric => fab(fabric::versions(http, fabric::Flavor::Fabric, minecraft).await?),
        K::Quilt => fab(fabric::versions(http, fabric::Flavor::Quilt, minecraft).await?),
        K::Forge => forge::list(http, forge::Flavor::Forge, minecraft).await?,
        K::NeoForge => forge::list(http, forge::Flavor::NeoForge, minecraft).await?,
        // Horizon's builds: see `horizon::builds::list` (they come with their Minecraft version).
        K::Horizon => vec![],
    })
}

use crate::http::Http;
use crate::instance::{Loader, LoaderKind};
use crate::paths::Paths;
use crate::Result;

/// Make sure the profile for this loader exists and return the version id to launch.
pub async fn ensure_profile(http: &Http, paths: &Paths, java: &std::path::Path, minecraft: &str, loader: &Loader) -> Result<String> {
    let need_version = || loader.version.clone().ok_or_else(|| crate::Error::Other("No loader version chosen".into()));
    match loader.kind {
        LoaderKind::Vanilla => Ok(minecraft.to_string()),
        LoaderKind::Fabric => fabric::install(http, paths, fabric::Flavor::Fabric, minecraft, &need_version()?).await,
        LoaderKind::Quilt => fabric::install(http, paths, fabric::Flavor::Quilt, minecraft, &need_version()?).await,
        LoaderKind::Forge => forge::install(http, paths, java, forge::Flavor::Forge, minecraft, &need_version()?).await,
        LoaderKind::NeoForge => forge::install(http, paths, java, forge::Flavor::NeoForge, minecraft, &need_version()?).await,
        // Horizon isn't a Java profile: it starts through `horizon::prepare` instead.
        LoaderKind::Horizon => Ok(minecraft.to_string()),
    }
}
