//! Shared HTTP client with a proper User-Agent (Modrinth requires one).

use crate::{Error, Result};
use serde::de::DeserializeOwned;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone)]
pub struct Http {
    pub client: reqwest::Client,
    /// Headers sent only to one host: (host, header, value). Used for an
    /// optional Modrinth API key; never sent anywhere else. reqwest drops
    /// `Authorization` when a redirect leaves the host.
    scoped: Arc<Vec<(String, String, String)>>,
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
        Http { client, scoped: Arc::new(vec![]) }
    }

    /// A copy that also sends `header: value` to `host` (exactly that host, no other).
    pub fn with_scoped(&self, host: &str, header: &str, value: &str) -> Http {
        let mut v = (*self.scoped).clone();
        v.retain(|(h, k, _)| !(h == host && k.eq_ignore_ascii_case(header)));
        v.push((host.to_string(), header.to_string(), value.to_string()));
        Http { client: self.client.clone(), scoped: Arc::new(v) }
    }

    fn scope(&self, url: &str, mut req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if self.scoped.is_empty() { return req; }
        let host = url::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_string));
        for (h, k, v) in self.scoped.iter() {
            if host.as_deref() == Some(h.as_str()) { req = req.header(k, v); }
        }
        req
    }

    /// A GET with this client's host-scoped headers.
    pub fn get(&self, url: &str) -> reqwest::RequestBuilder { self.scope(url, self.client.get(url)) }
    /// A POST with this client's host-scoped headers.
    pub fn post(&self, url: &str) -> reqwest::RequestBuilder { self.scope(url, self.client.post(url)) }

    pub async fn check(url: &str, resp: reqwest::Response) -> Result<reqwest::Response> {
        let status = resp.status();
        if status.is_success() { return Ok(resp); }
        let body = resp.text().await.unwrap_or_default();
        Err(Error::Status { url: url.to_string(), status: status.as_u16(), body: body.chars().take(500).collect() })
    }

    pub async fn get_json<T: DeserializeOwned>(&self, url: &str) -> Result<T> {
        let resp = self.get(url).send().await.map_err(|e| net_err(url, e))?;
        let resp = Self::check(url, resp).await?;
        let bytes = resp.bytes().await.map_err(|e| net_err(url, e))?;
        serde_json::from_slice(&bytes).map_err(|source| Error::Json { what: url.to_string(), source })
    }

    pub async fn get_bytes(&self, url: &str) -> Result<Vec<u8>> {
        let resp = self.get(url).send().await.map_err(|e| net_err(url, e))?;
        let resp = Self::check(url, resp).await?;
        resp.bytes().await.map(|b| b.to_vec()).map_err(|e| net_err(url, e))
    }
}

impl Default for Http {
    fn default() -> Self { Self::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scoped_headers_only_go_to_their_host() {
        let h = Http::new().with_scoped("api.modrinth.com", "Authorization", "secret");
        let r = h.get("https://api.modrinth.com/v2/search").build().unwrap();
        assert_eq!(r.headers().get("authorization").unwrap(), "secret");
        for other in ["https://cdn.modrinth.com/x.jar", "https://api.modrinth.com.evil.example/x", "https://example.com/?api.modrinth.com"] {
            assert!(h.get(other).build().unwrap().headers().get("authorization").is_none(), "{other}");
        }
    }
}
