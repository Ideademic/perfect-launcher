use std::path::PathBuf;

/// Errors carry a human sentence first; the UI shows `to_string()` directly.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Network problem while contacting {host}: {source}")]
    Http { host: String, #[source] source: reqwest::Error },
    #[error("{url} answered with HTTP {status}")]
    Status { url: String, status: u16, body: String },
    #[error("Downloaded file {path} is corrupt (expected SHA-1 {expected}, got {actual})")]
    Checksum { path: PathBuf, expected: String, actual: String },
    #[error("Couldn't read or write {path}: {source}")]
    Io { path: PathBuf, #[source] source: std::io::Error },
    #[error("Unexpected data from {what}: {source}")]
    Json { what: String, #[source] source: serde_json::Error },
    #[error("Couldn't unpack {path}: {msg}")]
    Archive { path: PathBuf, msg: String },
    #[error("Minecraft version {0} doesn't exist")]
    UnknownVersion(String),
    #[error("No Java runtime \"{component}\" is available for this computer ({platform})")]
    NoJava { component: String, platform: String },
    #[error("Sign-in failed: {0}")]
    Auth(String),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) trait IoCtx<T> {
    fn at(self, path: impl Into<PathBuf>) -> Result<T>;
}

impl<T> IoCtx<T> for std::io::Result<T> {
    fn at(self, path: impl Into<PathBuf>) -> Result<T> {
        self.map_err(|source| Error::Io { path: path.into(), source })
    }
}
