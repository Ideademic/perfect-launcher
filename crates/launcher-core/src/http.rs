//! Shared HTTP client with a proper User-Agent (Modrinth requires one).

use crate::{Error, Result};
use serde::de::DeserializeOwned;
use std::time::Duration;

#[derive(Clone)]
pub struct Http {
    pub client: reqwest::Client,
}

fn host_of(url: &str) -> String {
    url::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_else(|| url.to_string())
}

pub(crate) fn net_err(url: &str, e: reqwest::Error) -> Error {
    Error::Http { host: host_of(url), source: e }
}

impl Http {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .user_agent(format!("PerfectLauncher/{} (github.com/perfect-launcher)", crate::LAUNCHER_VERSION))
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(60))
            .build()
            .expect("HTTP client");
        Http { client }
    }

    pub async fn check(url: &str, resp: reqwest::Response) -> Result<reqwest::Response> {
        let status = resp.status();
        if status.is_success() { return Ok(resp); }
        let body = resp.text().await.unwrap_or_default();
        Err(Error::Status { url: url.to_string(), status: status.as_u16(), body: body.chars().take(500).collect() })
    }

    pub async fn get_json<T: DeserializeOwned>(&self, url: &str) -> Result<T> {
        let resp = self.client.get(url).send().await.map_err(|e| net_err(url, e))?;
        let resp = Self::check(url, resp).await?;
        let bytes = resp.bytes().await.map_err(|e| net_err(url, e))?;
        serde_json::from_slice(&bytes).map_err(|source| Error::Json { what: url.to_string(), source })
    }

    pub async fn get_bytes(&self, url: &str) -> Result<Vec<u8>> {
        let resp = self.client.get(url).send().await.map_err(|e| net_err(url, e))?;
        let resp = Self::check(url, resp).await?;
        resp.bytes().await.map(|b| b.to_vec()).map_err(|e| net_err(url, e))
    }
}

impl Default for Http {
    fn default() -> Self { Self::new() }
}

