//! Horizon (playhorizon.dev, horizon-rust/horizon): a Rust reimplementation of
//! Minecraft: Java Edition, run here as one more "loader". Perfect Launcher
//! downloads Horizon's game builds itself (checked against Horizon's signed lists),
//! prepares the resources from the player's own Minecraft files with the build's
//! `horizon-prepare`, and starts `horizon-client` straight into the game through
//! Horizon's Launch API (docs/api/launch.md). Content comes from Horizon's mod
//! registry ([`registry`]) and custom sources' Horizon projects.
//!
//! On disk, under the data folder:
//! ```text
//! horizon/lists/                 signed lists kept (dist::Store)
//! horizon/builds/<id>/           an unpacked game build + build.json (kept while any instance uses it)
//! horizon/prepared/<id>/         horizon-prepare's resources for that build
//! horizon/server-jars/<mc>.jar   the vanilla server jar the first prepare reads
//! horizon/native/builds/<key>/   finished native mod builds (see `native`)
//! horizon/launcher/<version>/     Horizon's launcher, only ever run headless for `native-build` (see `tool`)
//! horizon/hl-data/, hl-home/      that tool's data and game folders (hl-data/rust: its one Rust, see `rust`)
//! horizon/rust-source.json       where that Rust came from, when it's the person's own
//! cache/horizon/                 the registry index
//! ```

pub mod builds;
pub mod dist;
pub mod hmod;
pub mod native;
pub mod prepare;
pub mod registry;
pub mod rust;
pub mod tool;

use crate::paths::Paths;
use std::path::PathBuf;

/// The Minecraft version Horizon builds are made for when a build can't be asked.
pub const FALLBACK_MINECRAFT: &str = "26.3";
/// The Java the preparer runs when a build can't be asked.
pub const FALLBACK_JAVA: u32 = 25;
/// The project's page.
pub const WEBSITE: &str = "https://playhorizon.dev";

pub fn root(paths: &Paths) -> PathBuf { paths.root.join("horizon") }
pub fn builds_dir(paths: &Paths) -> PathBuf { root(paths).join("builds") }
pub fn build_dir(paths: &Paths, id: &str) -> PathBuf { builds_dir(paths).join(id) }
pub fn prepared_dir(paths: &Paths, id: &str) -> PathBuf { root(paths).join("prepared").join(id) }
pub fn server_jar(paths: &Paths, minecraft: &str) -> PathBuf { root(paths).join("server-jars").join(format!("{minecraft}.jar")) }
pub fn lists(paths: &Paths) -> dist::Store { dist::Store::new(root(paths).join("lists")) }
pub fn cache_dir(paths: &Paths) -> PathBuf { paths.cache().join("horizon") }

/// A build id from the UI or an instance: one plain folder name.
pub fn check_build_id(id: &str) -> crate::Result<()> {
    let ok = !id.is_empty() && id.len() <= 100 && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@' | '+')) && id != "." && id != "..";
    if ok { Ok(()) } else { Err(crate::Error::Other("That Horizon build isn't one Perfect Launcher knows.".into())) }
}

/// "Nightly 2026-12-06 · 11cd443" for a build id like "nightly-2026-12-06-11cd443".
pub fn build_label(id: &str) -> String {
    if let Some(rest) = id.strip_prefix("nightly-")
        && rest.len() > 11 && rest.as_bytes().get(10) == Some(&b'-') {
            return format!("Nightly {} · {}", &rest[..10], &rest[11..]);
        }
    id.to_string()
}
