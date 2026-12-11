//! Blossom (BUD-01/BUD-02): blobs addressed by their SHA-256 on plain HTTPS
//! servers. Uploads are `PUT /upload` with a signed kind 24242 authorization
//! event; downloads are `GET /<sha256>`. Only encrypted packs go up.

use crate::http::{net_err, Http};
use crate::{Error, Result};
use base64::Engine as _;
use nostr::prelude::*;
use std::time::Duration;

/// Kind of a Blossom authorization event.
pub const AUTH_KIND: u16 = 24242;
/// How long an upload authorization is valid.
const AUTH_TTL: u64 = 10 * 60;

/// The signed authorization event for uploading the blob `sha256`.
pub fn upload_auth(keys: &Keys, sha256: &str, size: u64) -> Result<Event> {
    let expires = Timestamp::from_secs(Timestamp::now().as_secs() + AUTH_TTL);
    EventBuilder::new(Kind::Custom(AUTH_KIND), format!("Upload a Perfect Launcher pack ({size} bytes)"))
        .tags([Tag::hashtag("upload"), Tag::custom("x", [sha256]), Tag::custom("size", [size.to_string()]), Tag::expiration(expires)])
        .finalize(keys)
        .map_err(|e| Error::Other(format!("Couldn't sign the upload: {e}")))
}

/// The `Authorization` header value for an event: "Nostr <base64 of its JSON>".
pub fn auth_header(event: &Event) -> String {
    format!("Nostr {}", base64::engine::general_purpose::STANDARD.encode(event.as_json()))
}

/// "https://host" with no trailing slash; None for anything not https (http only for localhost tests).
pub fn normalize_server(s: &str) -> Option<String> {
    let s = s.trim().trim_end_matches('/');
    let u = url::Url::parse(s).ok()?;
    let local = matches!(u.host_str(), Some("localhost" | "127.0.0.1"));
    (u.scheme() == "https" || (u.scheme() == "http" && local)).then(|| s.to_string()).filter(|_| u.host_str().is_some())
}

#[derive(serde::Deserialize)]
struct Descriptor { sha256: Option<String> }

/// Upload to one server; Ok when it stored the blob under the right hash.
async fn upload_one(http: &Http, server: &str, auth: &str, sha256: &str, blob: &[u8]) -> Result<()> {
    let url = format!("{server}/upload");
    let resp = http.client.put(&url)
        .header("Authorization", auth)
        .header("Content-Type", "application/octet-stream")
        .header("X-SHA-256", sha256)
        .timeout(Duration::from_secs(300))
        .body(blob.to_vec())
        .send().await.map_err(|e| net_err(&url, e))?;
    let status = resp.status();
    if !status.is_success() {
        let reason = resp.headers().get("x-reason").and_then(|v| v.to_str().ok()).map(str::to_string);
        let body = resp.text().await.unwrap_or_default();
        let why: String = reason.unwrap_or(body).chars().take(200).collect();
        return Err(Error::Other(format!("HTTP {}{}", status.as_u16(), if why.trim().is_empty() { String::new() } else { format!(": {}", why.trim()) })));
    }
    let d: Descriptor = resp.json().await.map_err(|e| net_err(&url, e))?;
    match d.sha256 {
        Some(h) if h.eq_ignore_ascii_case(sha256) => Ok(()),
        Some(_) => Err(Error::Other(format!("{server} stored the pack under another hash"))),
        // Some servers answer without a descriptor body field; trust the status.
        None => Ok(()),
    }
}

/// Upload `blob` to every server at once. Returns the servers that took it
/// and, for the rest, why not (server, sentence).
pub async fn upload(http: &Http, keys: &Keys, servers: &[String], blob: &[u8]) -> Result<(Vec<String>, Vec<(String, String)>)> {
    let sha256 = super::crypto::sha256_hex(blob);
    let auth = auth_header(&upload_auth(keys, &sha256, blob.len() as u64)?);
    let tries = servers.iter().filter_map(|s| normalize_server(s)).map(|server| {
        let (auth, sha256) = (auth.clone(), sha256.clone());
        async move {
            let r = upload_one(http, &server, &auth, &sha256, blob).await;
            (server, r)
        }
    });
    let mut ok = vec![];
    let mut failed = vec![];
    for (server, r) in futures::future::join_all(tries).await {
        match r {
            Ok(()) => ok.push(server),
            Err(e) => failed.push((server, e.to_string())),
        }
    }
    Ok((ok, failed))
}

/// Download blob `sha256` from the first server that has it (checking the hash).
/// None when no server has it any more.
pub async fn download(http: &Http, servers: &[String], sha256: &str) -> Option<Vec<u8>> {
    for server in servers.iter().filter_map(|s| normalize_server(s)) {
        let url = format!("{server}/{sha256}");
        let Ok(resp) = http.client.get(&url).timeout(Duration::from_secs(300)).send().await else { continue };
        if !resp.status().is_success() { continue; }
        let Ok(bytes) = resp.bytes().await else { continue };
        if super::crypto::sha256_hex(&bytes).eq_ignore_ascii_case(sha256) { return Some(bytes.to_vec()); }
    }
    None
}

/// Whether any server still has blob `sha256` (HEAD).
pub async fn available(http: &Http, servers: &[String], sha256: &str) -> bool {
    for server in servers.iter().filter_map(|s| normalize_server(s)) {
        let url = format!("{server}/{sha256}");
        if let Ok(r) = http.client.head(&url).timeout(Duration::from_secs(20)).send().await && r.status().is_success() { return true; }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upload_auth_event_shape() {
        let keys = Keys::generate();
        let sha = "ab".repeat(32);
        let ev = upload_auth(&keys, &sha, 99).unwrap();
        assert_eq!(ev.kind, Kind::Custom(24242));
        assert_eq!(ev.pubkey, keys.public_key());
        assert!(ev.verify().is_ok());
        let tags: Vec<Vec<String>> = ev.tags.iter().map(|t| t.as_slice().to_vec()).collect();
        assert!(tags.contains(&vec!["t".to_string(), "upload".to_string()]));
        assert!(tags.contains(&vec!["x".to_string(), sha.clone()]));
        let exp: u64 = tags.iter().find(|t| t[0] == "expiration").unwrap()[1].parse().unwrap();
        assert!(exp > Timestamp::now().as_secs());
        let header = auth_header(&ev);
        let json = base64::engine::general_purpose::STANDARD.decode(header.strip_prefix("Nostr ").unwrap()).unwrap();
        let back = Event::from_json(json).unwrap();
        assert_eq!(back.id, ev.id);
    }

    #[test]
    fn servers_must_be_https() {
        assert_eq!(normalize_server(" https://blossom.example/ ").as_deref(), Some("https://blossom.example"));
        assert_eq!(normalize_server("http://blossom.example"), None);
        assert_eq!(normalize_server("http://127.0.0.1:8080").as_deref(), Some("http://127.0.0.1:8080"));
        assert_eq!(normalize_server("wss://relay.example"), None);
        assert_eq!(normalize_server("nonsense"), None);
    }
}
