//! GitHub's REST API with a write token, for Perfect Source Tool: the
//! signed-in user, repositories it can write to, the Git Data API (blobs,
//! trees, commits, refs) and Releases.
//!
//! The token only ever goes to the API host and the uploads host
//! (`api.github.com`, `uploads.github.com`, or a test server's). Any other
//! URL is refused before a request is made, and reqwest drops
//! `Authorization` when a redirect leaves the host.

use super::host::authority;
use crate::http::{net_err, Http};
use crate::{Error, Result};
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;

/// A failed ref update because the branch moved (someone else committed).
pub const CHANGED: &str = "SOURCE_CHANGED";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GhUser {
    pub login: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub html_url: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Permissions {
    #[serde(default)]
    pub admin: bool,
    #[serde(default)]
    pub push: bool,
    #[serde(default)]
    pub pull: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GhRepo {
    /// "owner/name".
    pub full_name: String,
    pub name: String,
    #[serde(default)]
    pub private: bool,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default = "main_branch")]
    pub default_branch: String,
    #[serde(default)]
    pub html_url: String,
    #[serde(default)]
    pub permissions: Permissions,
    #[serde(default)]
    pub pushed_at: Option<String>,
}

fn main_branch() -> String { "main".into() }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GhAsset {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub size: u64,
    /// `https://github.com/<o>/<r>/releases/download/<tag>/<name>`.
    #[serde(default)]
    pub browser_download_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GhRelease {
    pub id: u64,
    pub tag_name: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub html_url: String,
    #[serde(default)]
    pub upload_url: String,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub assets: Vec<GhAsset>,
}

/// A commit in the history list.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GhCommit {
    pub sha: String,
    pub message: String,
    pub author: String,
    pub date: String,
    pub html_url: String,
}

/// A file of a tree.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TreeEntry {
    pub path: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub sha: String,
    #[serde(default)]
    pub size: Option<u64>,
}

/// Progress of an upload: bytes sent, total.
pub type UploadProgress = Arc<dyn Fn(u64, u64) + Send + Sync>;

/// A GitHub API client with a token.
#[derive(Clone)]
pub struct GitHub {
    http: Http,
    token: String,
    /// `https://api.github.com` (or a test server's API root).
    pub api: String,
    /// `https://uploads.github.com` (or a test server's).
    pub uploads: String,
}

fn enc(s: &str) -> String { url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>().replace('+', "%20") }
/// A repository path or ref, each segment encoded.
fn enc_path(p: &str) -> String { p.split('/').map(enc).collect::<Vec<_>>().join("/") }

/// Whether `s` looks like "owner/name".
pub fn valid_repo(s: &str) -> bool {
    let ok = |p: &str| !p.is_empty() && p.len() <= 100 && p != "." && p != ".." && p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    matches!(s.split_once('/'), Some((o, n)) if ok(o) && ok(n))
}

/// "owner/name" from what a person pasted: "owner/name", or a github.com URL
/// (with or without ".git", "/tree/...", a trailing slash).
pub fn parse_repo(s: &str) -> Result<String> {
    let t = s.trim().trim_end_matches('/');
    let path = t.strip_prefix("https://").or_else(|| t.strip_prefix("http://")).map(|r| {
        r.trim_start_matches("www.").strip_prefix("github.com/").unwrap_or("")
    }).unwrap_or(t);
    let mut segs = path.split('/').filter(|x| !x.is_empty());
    let (o, n) = (segs.next().unwrap_or(""), segs.next().unwrap_or(""));
    let full = format!("{o}/{}", n.strip_suffix(".git").unwrap_or(n));
    if valid_repo(&full) { Ok(full) } else {
        Err(Error::Other(format!("“{}” isn't a GitHub repository. Write it as owner/name, or paste its github.com address.", s.trim())))
    }
}

impl GitHub {
    pub fn new(http: &Http, token: &str) -> Self {
        Self::with_hosts(http, token, "https://api.github.com", "https://uploads.github.com")
    }

    /// A client for another API root (a test server).
    pub fn with_hosts(http: &Http, token: &str, api: &str, uploads: &str) -> Self {
        GitHub { http: http.clone(), token: token.trim().to_string(), api: api.trim_end_matches('/').into(), uploads: uploads.trim_end_matches('/').into() }
    }

    /// The token goes only to the API and uploads hosts, over https (or http to this machine).
    fn may_send(&self, url: &str) -> bool {
        let Ok(u) = url::Url::parse(url) else { return false };
        let local = matches!(u.host_str(), Some("127.0.0.1" | "localhost"));
        if u.scheme() != "https" && !(u.scheme() == "http" && local) { return false; }
        let a = authority(url);
        a.is_some() && (a == authority(&self.api) || a == authority(&self.uploads))
    }

    fn request(&self, method: Method, url: &str) -> Result<reqwest::RequestBuilder> {
        if !self.may_send(url) { return Err(Error::Other(format!("GitHub gave an unexpected address ({}), so the token wasn't sent there.", authority(url).unwrap_or_default()))); }
        Ok(self.http.client.request(method, url)
            .header("Authorization", format!("Bearer {}", self.token))
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28"))
    }

    /// Send, and turn GitHub's error answers into sentences. `what` names the thing for 404s.
    async fn send(&self, rb: reqwest::RequestBuilder, url: &str, what: &str) -> Result<reqwest::Response> {
        let resp = rb.send().await.map_err(|e| net_err(url, e))?;
        let status = resp.status().as_u16();
        if (200..300).contains(&status) { return Ok(resp); }
        let remaining = resp.headers().get("x-ratelimit-remaining").and_then(|v| v.to_str().ok()).map(String::from);
        let body = resp.text().await.unwrap_or_default();
        Err(describe(status, &body, what, remaining.as_deref()))
    }

    async fn json<T: DeserializeOwned>(&self, method: Method, path: &str, body: Option<Value>, what: &str) -> Result<T> {
        let url = if path.starts_with("http") { path.to_string() } else { format!("{}{path}", self.api) };
        let mut rb = self.request(method, &url)?;
        if let Some(b) = body { rb = rb.json(&b); }
        let resp = self.send(rb, &url, what).await?;
        let bytes = resp.bytes().await.map_err(|e| net_err(&url, e))?;
        serde_json::from_slice(&bytes).map_err(|source| Error::Json { what: "GitHub".into(), source })
    }

    /// The token's user, and its scopes when it's a classic token (fine-grained tokens have none).
    pub async fn user(&self) -> Result<(GhUser, Option<Vec<String>>)> {
        let url = format!("{}/user", self.api);
        let resp = self.send(self.request(Method::GET, &url)?, &url, "Your account").await?;
        let scopes = resp.headers().get("x-oauth-scopes").and_then(|v| v.to_str().ok())
            .map(|s| s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect());
        let user = resp.json().await.map_err(|e| net_err(&url, e))?;
        Ok((user, scopes))
    }

    /// Repositories the token can push to, most recently pushed first.
    pub async fn writable_repos(&self) -> Result<Vec<GhRepo>> {
        let mut out = vec![];
        for page in 1..=10 {
            let batch: Vec<GhRepo> = self.json(Method::GET, &format!("/user/repos?per_page=100&sort=pushed&page={page}"), None, "Your repositories").await?;
            let n = batch.len();
            out.extend(batch.into_iter().filter(|r| r.permissions.push || r.permissions.admin));
            if n < 100 { break; }
        }
        Ok(out)
    }

    /// Organizations the user belongs to (where they may be able to create repositories).
    pub async fn orgs(&self) -> Result<Vec<String>> {
        #[derive(Deserialize)] struct Org { login: String }
        let o: Vec<Org> = self.json(Method::GET, "/user/orgs?per_page=100", None, "Your organizations").await?;
        Ok(o.into_iter().map(|o| o.login).collect())
    }

    pub async fn repo(&self, full: &str) -> Result<GhRepo> {
        self.json(Method::GET, &format!("/repos/{full}"), None, &format!("The repository {full}")).await
    }

    /// Create a repository (under `org`, or the user), with a first commit so
    /// files and releases can be added at once.
    pub async fn create_repo(&self, org: Option<&str>, name: &str, private: bool, description: &str) -> Result<GhRepo> {
        let path = match org { Some(o) => format!("/orgs/{o}/repos"), None => "/user/repos".into() };
        let body = json!({ "name": name, "private": private, "description": description, "auto_init": true, "has_wiki": false, "has_projects": false });
        match self.json(Method::POST, &path, Some(body), "Creating the repository").await {
            Err(Error::Other(m)) if m.starts_with("GitHub refused") => Err(Error::Other(format!(
                "GitHub refused to create the repository. A fine-grained token can only create repositories when its Repository access is \
                \"All repositories\" (a token limited to selected repositories can't, whatever its permissions) and Administration is read and write; \
                {}. Or create the repository on github.com and open it here: then Contents: read and write is enough.{}",
                if org.is_some() { "to create it in an organization, the token's Resource owner must be that organization (and the organization may have to approve the token)" }
                else { "it creates it under the account that owns the token" },
                m.split_once(" (GitHub: ").map(|(_, g)| format!(" (GitHub: {}", g.split_once(". Permissions").map(|x| x.0).unwrap_or(g))).unwrap_or_default()))),
            r => r,
        }
    }

    /// The commit a branch points at; None when the repository is empty.
    pub async fn head(&self, full: &str, branch: &str) -> Result<Option<String>> {
        let url = format!("{}/repos/{full}/git/ref/heads/{}", self.api, enc_path(branch));
        let resp = self.request(Method::GET, &url)?.send().await.map_err(|e| net_err(&url, e))?;
        match resp.status().as_u16() {
            // 409: "Git Repository is empty."
            404 | 409 => Ok(None),
            s if (200..300).contains(&s) => {
                #[derive(Deserialize)] struct Obj { sha: String }
                #[derive(Deserialize)] struct Ref { object: Obj }
                let r: Ref = resp.json().await.map_err(|e| net_err(&url, e))?;
                Ok(Some(r.object.sha))
            }
            s => { let body = resp.text().await.unwrap_or_default(); Err(describe(s, &body, &format!("The branch {branch}"), None)) }
        }
    }

    /// The tree of a commit.
    pub async fn commit_tree(&self, full: &str, commit: &str) -> Result<String> {
        #[derive(Deserialize)] struct T { sha: String }
        #[derive(Deserialize)] struct C { tree: T }
        let c: C = self.json(Method::GET, &format!("/repos/{full}/git/commits/{commit}"), None, "The commit").await?;
        Ok(c.tree.sha)
    }

    /// Every file in a tree.
    pub async fn tree(&self, full: &str, tree: &str) -> Result<Vec<TreeEntry>> {
        #[derive(Deserialize)] struct T { tree: Vec<TreeEntry>, #[serde(default)] truncated: bool }
        let t: T = self.json(Method::GET, &format!("/repos/{full}/git/trees/{tree}?recursive=1"), None, "The repository's files").await?;
        if t.truncated { return Err(Error::Other(format!("{full} has too many files for GitHub to list at once. Keep the source in a repository of its own."))); }
        Ok(t.tree.into_iter().filter(|e| e.kind == "blob").collect())
    }

    /// A file's bytes by blob id.
    pub async fn blob(&self, full: &str, sha: &str) -> Result<Vec<u8>> {
        let url = format!("{}/repos/{full}/git/blobs/{sha}", self.api);
        let rb = self.request(Method::GET, &url)?.header("Accept", "application/vnd.github.raw");
        let resp = self.send(rb, &url, "A file").await?;
        Ok(resp.bytes().await.map_err(|e| net_err(&url, e))?.to_vec())
    }

    pub async fn create_blob(&self, full: &str, bytes: &[u8]) -> Result<String> {
        #[derive(Deserialize)] struct B { sha: String }
        let b: B = self.json(Method::POST, &format!("/repos/{full}/git/blobs"), Some(json!({ "content": crate::content::icons::base64(bytes), "encoding": "base64" })), "The repository").await?;
        Ok(b.sha)
    }

    /// A tree on top of `base`: each entry sets a path to a blob, or (None) deletes it.
    pub async fn create_tree(&self, full: &str, base: &str, entries: &[(String, Option<String>)]) -> Result<String> {
        let tree: Vec<Value> = entries.iter().map(|(p, sha)| json!({ "path": p, "mode": "100644", "type": "blob", "sha": sha })).collect();
        #[derive(Deserialize)] struct T { sha: String }
        let t: T = self.json(Method::POST, &format!("/repos/{full}/git/trees"), Some(json!({ "base_tree": base, "tree": tree })), "The repository").await?;
        Ok(t.sha)
    }

    pub async fn create_commit(&self, full: &str, message: &str, tree: &str, parent: &str) -> Result<String> {
        #[derive(Deserialize)] struct C { sha: String }
        let c: C = self.json(Method::POST, &format!("/repos/{full}/git/commits"), Some(json!({ "message": message, "tree": tree, "parents": [parent] })), "The repository").await?;
        Ok(c.sha)
    }

    /// Move a branch to `sha`, only as a fast-forward. A branch that moved
    /// since gives [`CHANGED`].
    pub async fn update_ref(&self, full: &str, branch: &str, sha: &str) -> Result<()> {
        let url = format!("{}/repos/{full}/git/refs/heads/{}", self.api, enc_path(branch));
        let resp = self.request(Method::PATCH, &url)?.json(&json!({ "sha": sha, "force": false })).send().await.map_err(|e| net_err(&url, e))?;
        match resp.status().as_u16() {
            s if (200..300).contains(&s) => Ok(()),
            409 | 422 => Err(Error::Other(CHANGED.into())),
            s => { let body = resp.text().await.unwrap_or_default(); Err(describe(s, &body, &format!("The branch {branch}"), None)) }
        }
    }

    /// Create a file with the contents API: the way to put a first commit in an empty repository.
    pub async fn put_file(&self, full: &str, path: &str, bytes: &[u8], message: &str) -> Result<()> {
        let _: Value = self.json(Method::PUT, &format!("/repos/{full}/contents/{}", enc_path(path)),
            Some(json!({ "message": message, "content": crate::content::icons::base64(bytes) })), "The repository").await?;
        Ok(())
    }

    /// The newest commits of a branch.
    pub async fn commits(&self, full: &str, branch: &str, n: u32) -> Result<Vec<GhCommit>> {
        #[derive(Deserialize)] struct Who { #[serde(default)] name: String, #[serde(default)] date: String }
        #[derive(Deserialize)] struct Inner { message: String, author: Option<Who> }
        #[derive(Deserialize)] struct C { sha: String, commit: Inner, #[serde(default)] html_url: String }
        let cs: Vec<C> = self.json(Method::GET, &format!("/repos/{full}/commits?sha={}&per_page={n}", enc(branch)), None, "The history").await?;
        Ok(cs.into_iter().map(|c| {
            let (author, date) = c.commit.author.map(|a| (a.name, a.date)).unwrap_or_default();
            GhCommit { sha: c.sha, message: c.commit.message, author, date, html_url: c.html_url }
        }).collect())
    }

    /// Releases, newest first (up to 100).
    pub async fn releases(&self, full: &str) -> Result<Vec<GhRelease>> {
        self.json(Method::GET, &format!("/repos/{full}/releases?per_page=100"), None, &format!("The releases of {full}")).await
    }

    pub async fn release_by_tag(&self, full: &str, tag: &str) -> Result<Option<GhRelease>> {
        let url = format!("{}/repos/{full}/releases/tags/{}", self.api, enc_path(tag));
        let resp = self.request(Method::GET, &url)?.send().await.map_err(|e| net_err(&url, e))?;
        match resp.status().as_u16() {
            404 => Ok(None),
            s if (200..300).contains(&s) => Ok(Some(resp.json().await.map_err(|e| net_err(&url, e))?)),
            s => { let body = resp.text().await.unwrap_or_default(); Err(describe(s, &body, "The release", None)) }
        }
    }

    /// Create a published release (and its tag, on the default branch).
    pub async fn create_release(&self, full: &str, tag: &str, name: &str, body: &str) -> Result<GhRelease> {
        self.json(Method::POST, &format!("/repos/{full}/releases"), Some(json!({ "tag_name": tag, "name": name, "body": body, "draft": false, "prerelease": false })),
            &format!("The repository {full}")).await
    }

    /// Upload a file to a release as `name`.
    pub async fn upload_asset(&self, release: &GhRelease, name: &str, data: Vec<u8>, progress: Option<UploadProgress>) -> Result<GhAsset> {
        let base = release.upload_url.split('{').next().unwrap_or_default();
        if base.is_empty() { return Err(Error::Other("GitHub didn't say where to upload files for this release.".into())); }
        let url = format!("{base}?name={}", enc(name));
        let total = data.len() as u64;
        let chunks: Vec<Vec<u8>> = data.chunks(64 * 1024).map(<[u8]>::to_vec).collect();
        let mut sent = 0u64;
        let stream = futures::stream::iter(chunks.into_iter().map(move |c| {
            sent += c.len() as u64;
            if let Some(p) = &progress { p(sent, total); }
            Ok::<Vec<u8>, std::io::Error>(c)
        }));
        let rb = self.request(Method::POST, &url)?
            .header("Content-Type", "application/octet-stream")
            .header("Content-Length", total.to_string())
            .timeout(std::time::Duration::from_secs(1800))
            .body(reqwest::Body::wrap_stream(stream));
        let resp = self.send(rb, &url, "The release").await?;
        resp.json().await.map_err(|e| net_err(&url, e))
    }

    pub async fn delete_asset(&self, full: &str, id: u64) -> Result<()> {
        let url = format!("{}/repos/{full}/releases/assets/{id}", self.api);
        self.send(self.request(Method::DELETE, &url)?, &url, "That file").await.map(|_| ())
    }
}

/// A sentence for GitHub's answer `status`.
fn describe(status: u16, body: &str, what: &str, remaining: Option<&str>) -> Error {
    let message = serde_json::from_str::<Value>(body).ok().and_then(|v| {
        let m = v["message"].as_str().map(String::from)?;
        let details: Vec<String> = v["errors"].as_array().map(|a| a.iter().filter_map(|e| e["message"].as_str().or(e["code"].as_str()).map(String::from)).collect()).unwrap_or_default();
        Some(if details.is_empty() { m } else { format!("{m} ({})", details.join("; ")) })
    }).unwrap_or_default();
    let lower = message.to_lowercase();
    Error::Other(match status {
        401 => "GitHub didn't accept the token. It may have expired or been revoked: paste a new one.".into(),
        403 | 429 if remaining == Some("0") || lower.contains("rate limit") => "GitHub's rate limit was reached. Wait a few minutes and try again.".into(),
        // Fine-grained tokens are refused like this even with the right permissions when the
        // repository isn't one the token was given, or an organization hasn't approved it.
        403 => format!("GitHub refused this for {}{}. Permissions alone aren't enough for a fine-grained token: \
            its Repository access must include this repository (\"All repositories\", or pick it under \"Only select repositories\"), \
            and for an organization's repository the token's Resource owner must be that organization and the organization may have to approve the token. \
            A classic token with the repo scope avoids all of this.",
            what.to_lowercase(), if message.is_empty() { String::new() } else { format!(" (GitHub: {message})") }),
        404 => format!("{what} wasn't found on GitHub, or the token can't see it."),
        409 if lower.contains("empty") => "The repository is empty.".into(),
        422 if lower.contains("already_exists") || lower.contains("already exists") || lower.contains("name already exists") =>
            format!("That name is already taken on GitHub. {message}"),
        s => if message.is_empty() { format!("GitHub answered {s}.") } else { format!("GitHub answered {s}: {message}") },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_repository_names() {
        assert_eq!(parse_repo("me/mods").unwrap(), "me/mods");
        assert_eq!(parse_repo(" https://github.com/Me/My.Mods.git/ ").unwrap(), "Me/My.Mods");
        assert_eq!(parse_repo("https://www.github.com/me/mods/tree/main").unwrap(), "me/mods");
        for bad in ["me", "https://gitlab.com/me/mods", "me/mo ds", "../x", "me/.."] {
            assert!(parse_repo(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn token_stays_on_github() {
        let gh = GitHub::new(&Http::new(), "t");
        for ok in ["https://api.github.com/user", "https://uploads.github.com/repos/a/b/releases/1/assets?name=x"] {
            assert!(gh.may_send(ok), "{ok}");
        }
        for no in ["http://api.github.com/user", "https://github.com/a/b", "https://objects.githubusercontent.com/x", "https://api.github.com.evil.example/x", "https://evil.example/?https://api.github.com"] {
            assert!(!gh.may_send(no), "{no}");
            assert!(gh.request(Method::GET, no).is_err(), "{no}");
        }
    }

    #[test]
    fn errors_read_as_sentences() {
        assert!(describe(401, "{}", "x", None).to_string().contains("token"));
        assert!(describe(403, r#"{"message":"API rate limit exceeded"}"#, "x", None).to_string().contains("rate limit"));
        assert!(describe(404, "{}", "The repository me/x", None).to_string().starts_with("The repository me/x wasn't found"));
        assert!(describe(422, r#"{"message":"Repository creation failed.","errors":[{"message":"name already exists on this account"}]}"#, "x", None).to_string().contains("already taken"));
    }
}
