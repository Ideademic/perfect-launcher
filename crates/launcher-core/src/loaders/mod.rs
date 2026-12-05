//! Mod loaders. Fabric and Quilt publish ready-made launcher profiles;
//! Forge and NeoForge are installed by running their official installers.

pub mod fabric;
pub mod forge;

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
    }
}
