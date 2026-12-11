//! Perfect Launcher core: everything needed to install and launch Minecraft,
//! with no UI dependency so it can be tested headless.

pub mod auth;
pub mod content;
pub mod crash;
pub mod download;
pub mod error;
pub mod horizon;
pub mod http;
pub mod instance;
pub mod java;
pub mod launch;
pub mod loaders;
pub mod maven;
pub mod meta;
pub mod nbt;
pub mod paths;
pub mod platform;
pub mod recycle;
pub mod rules;
pub mod runner;
pub mod share;
pub mod skins;
pub mod worlds;
pub mod install;

pub use error::{Error, Result};

pub const LAUNCHER_NAME: &str = "perfect-launcher";
pub const LAUNCHER_VERSION: &str = env!("CARGO_PKG_VERSION");
