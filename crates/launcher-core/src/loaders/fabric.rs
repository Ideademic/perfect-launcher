//! Fabric and Quilt: their meta servers hand us a launcher profile JSON.

use crate::error::IoCtx;
use crate::http::Http;
use crate::paths::{ensure_parent, Paths};
use crate::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy)]
pub enum Flavor { Fabric, Quilt }

impl Flavor {
    fn meta(&self) -> &'static str {
        match self { Flavor::Fabric => "https://meta.fabricmc.net/v2", Flavor::Quilt => "https://meta.quiltmc.org/v3" }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoaderVersion { pub version: String, #[serde(default)] pub stable: Option<bool> }

#[derive(Debug, Deserialize)]
struct LoaderEntry { loader: LoaderVersion }

/// Loader versions compatible with `minecraft`, newest first.
pub async fn versions(http: &Http, flavor: Flavor, minecraft: &str) -> Result<Vec<LoaderVersion>> {
    let url = format!("{}/versions/loader/{}", flavor.meta(), minecraft);
    // Quilt answers 404 for Minecraft versions it doesn't support yet; that just means none.
    let entries: Vec<LoaderEntry> = match http.get_json(&url).await {
        Err(crate::Error::Status { status: 404, .. }) => vec![],
        r => r?,
    };
    Ok(entries.into_iter().map(|e| e.loader).collect())
}

pub async fn install(http: &Http, paths: &Paths, flavor: Flavor, minecraft: &str, loader: &str) -> Result<String> {
    let url = format!("{}/versions/loader/{}/{}/profile/json", flavor.meta(), minecraft, loader);
    let profile: serde_json::Value = http.get_json(&url).await?;
    let id = profile["id"].as_str().map(str::to_string)
        .unwrap_or_else(|| format!("{minecraft}-{loader}"));
    let path = paths.version_json(&id);
    if !path.exists() {
        ensure_parent(&path).at(&path)?;
        std::fs::write(&path, serde_json::to_vec_pretty(&profile).unwrap()).at(&path)?;
    }
    Ok(id)
}
