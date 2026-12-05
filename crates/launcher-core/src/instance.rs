//! Instances: a game directory plus `instance.json` describing what to run.

use crate::error::IoCtx;
use crate::paths::Paths;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoaderKind { Vanilla, Fabric, Quilt, Forge, NeoForge }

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
}

fn slug(name: &str) -> String {
    let s: String = name.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    if s.is_empty() { "instance".into() } else { s }
}

impl Instance {
    pub fn new(paths: &Paths, name: &str, minecraft: &str, loader: Loader) -> Self {
        let base = slug(name);
        let mut id = base.clone();
        let mut n = 2;
        while paths.instance_dir(&id).exists() { id = format!("{base}-{n}"); n += 1; }
        Instance {
            id, name: name.into(), minecraft: minecraft.into(), loader,
            memory_mb: None, java_path: None, jvm_args: vec![], icon: None,
            created: Some(chrono::Utc::now()), last_played: None, source: None,
        }
    }

    pub fn game_dir(&self, paths: &Paths) -> std::path::PathBuf { paths.instance_dir(&self.id).join("minecraft") }

    pub fn save(&self, paths: &Paths) -> Result<()> {
        let dir = paths.instance_dir(&self.id);
        std::fs::create_dir_all(self.game_dir(paths)).at(&dir)?;
        let file = dir.join("instance.json");
        let json = serde_json::to_vec_pretty(self).map_err(|e| Error::Other(e.to_string()))?;
        let tmp = file.with_extension("json.tmp");
        std::fs::write(&tmp, json).at(&tmp)?;
        std::fs::rename(&tmp, &file).at(&file)
    }

    pub fn load(paths: &Paths, id: &str) -> Result<Self> {
        let file = paths.instance_dir(id).join("instance.json");
        let data = std::fs::read(&file).at(&file)?;
        serde_json::from_slice(&data).map_err(|source| Error::Json { what: file.display().to_string(), source })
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
    #[test]
    fn slugs() {
        assert_eq!(super::slug("My Cool Pack!! 1.21"), "my-cool-pack-1-21");
        assert_eq!(super::slug("✨"), "instance");
    }
}
