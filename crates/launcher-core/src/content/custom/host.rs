//! Where a custom source lives and how to read its files over HTTPS without
//! git: GitHub (raw.githubusercontent.com, or the contents API with a key),
//! GitLab and Gitea/Forgejo (their raw-file APIs), or any plain HTTPS folder.
//!
//! A source's API key only ever goes to its own host (for GitHub: github.com,
//! api.github.com and raw.githubusercontent.com). It's sent as
//! `Authorization`, which reqwest drops when a redirect leaves the host, so
//! GitHub's signed asset redirects never see it either.

use crate::http::{net_err, Http};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;

/// What kind of server a source's repository is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HostKind {
    Github,
    Gitlab,
    /// Gitea and Forgejo (Codeberg).
    Gitea,
    /// Files under a plain HTTPS base URL.
    Plain,
}

impl HostKind {
    pub fn label(self) -> &'static str {
        match self { HostKind::Github => "GitHub", HostKind::Gitlab => "GitLab", HostKind::Gitea => "Gitea / Forgejo", HostKind::Plain => "Web folder" }
    }
}

/// A source's repository, resolved from the URL the person entered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub kind: HostKind,
    /// `scheme://host[:port]`.
    pub origin: String,
    /// "owner/repo" ("group/subgroup/repo" on GitLab); empty for [`HostKind::Plain`].
    pub repo: String,
    /// Branch, tag or commit; None means the default branch.
    pub git_ref: Option<String>,
    /// [`HostKind::Plain`]: the folder's URL, without a trailing slash.
    pub base: String,
}

/// Hosts whose kind is known without asking them.
fn known_host(host: &str) -> Option<HostKind> {
    match host {
        "github.com" | "www.github.com" => Some(HostKind::Github),
        "gitlab.com" | "www.gitlab.com" | "gitlab.gnome.org" | "gitlab.freedesktop.org" | "framagit.org" => Some(HostKind::Gitlab),
        "codeberg.org" | "gitea.com" | "next.forgejo.org" | "git.disroot.org" => Some(HostKind::Gitea),
        _ => None,
    }
}

fn loopback(host: &str) -> bool { matches!(host, "127.0.0.1" | "localhost" | "[::1]" | "::1") }

/// `host[:port]` of a URL (the port only when it's in the URL).
pub fn authority(url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    let host = u.host_str()?.to_lowercase();
    Some(match u.port() { Some(p) => format!("{host}:{p}"), None => host })
}

/// The URL a person typed, normalized for comparing two sources: lowercase
/// scheme and host, no trailing slash or ".git".
pub fn normalize_url(url: &str) -> String {
    let t = url.trim().trim_end_matches('/');
    let t = t.strip_suffix(".git").unwrap_or(t);
    match url::Url::parse(t) {
        Ok(u) => {
            let host = u.host_str().unwrap_or("").to_lowercase();
            let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
            format!("{}://{host}{port}{}", u.scheme(), u.path().trim_end_matches('/'))
        }
        Err(_) => t.to_string(),
    }
}

/// Undo %XX escapes in a URL path segment (a '+' stays a '+').
pub(crate) fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%' && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) { out.push((h * 16 + l) as u8); i += 3; continue; }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn enc(s: &str) -> String { url::form_urlencoded::byte_serialize(s.as_bytes()).collect() }
/// Percent-encode each segment of a repository path, keeping the slashes.
fn enc_path(p: &str) -> String { p.split('/').map(|s| enc(s).replace('+', "%20")).collect::<Vec<_>>().join("/") }

impl Location {
    /// Read a repository URL. `kind` forces the host kind (for self-hosted
    /// servers); otherwise known hosts are recognised and anything else is a
    /// plain web folder (see [`Location::detect`] to ask the server).
    /// `git_ref` overrides a branch named in the URL (`/tree/<ref>`, `/-/tree/<ref>`, `/src/branch/<ref>`).
    pub fn parse(url: &str, git_ref: Option<&str>, kind: Option<HostKind>) -> Result<Location> {
        let bad = |why: &str| Error::Other(format!("“{}” isn't a repository address Perfect Launcher can read: {why}", url.trim()));
        let u = url::Url::parse(url.trim()).map_err(|_| bad("it should look like https://github.com/owner/repo"))?;
        let host = u.host_str().ok_or_else(|| bad("it has no host"))?.to_lowercase();
        match u.scheme() {
            "https" => {}
            "http" if loopback(&host) => {}
            "http" => return Err(bad("it has to use https://")),
            _ => return Err(bad("only https:// addresses work (git@ and ssh:// need git, which isn't used)")),
        }
        if !u.username().is_empty() || u.password().is_some() {
            return Err(bad("put the API key in its own field instead of the address"));
        }
        let origin = format!("{}://{host}{}", u.scheme(), u.port().map(|p| format!(":{p}")).unwrap_or_default());
        let segs: Vec<String> = u.path_segments().map(|s| s.filter(|x| !x.is_empty()).map(pct_decode).collect()).unwrap_or_default();
        let explicit = git_ref.map(str::trim).filter(|r| !r.is_empty()).map(String::from);
        let kind = kind.or_else(|| known_host(&host)).unwrap_or(HostKind::Plain);
        let strip_git = |s: &str| s.strip_suffix(".git").unwrap_or(s).to_string();
        let (repo, url_ref) = match kind {
            HostKind::Github => {
                if segs.len() < 2 { return Err(bad("it needs the owner and the repository, like https://github.com/owner/repo")); }
                let r = match segs.get(2).map(String::as_str) { Some("tree" | "blob") if segs.len() > 3 => Some(segs[3..].join("/")), _ => None };
                (format!("{}/{}", segs[0], strip_git(&segs[1])), r)
            }
            HostKind::Gitlab => {
                let dash = segs.iter().position(|s| s == "-").unwrap_or(segs.len());
                if dash < 2 { return Err(bad("it needs the group and the project, like https://gitlab.com/group/project")); }
                let mut path: Vec<String> = segs[..dash].to_vec();
                if let Some(last) = path.last_mut() { *last = strip_git(last); }
                let r = match segs.get(dash + 1).map(String::as_str) { Some("tree" | "blob") if segs.len() > dash + 2 => Some(segs[dash + 2..].join("/")), _ => None };
                (path.join("/"), r)
            }
            HostKind::Gitea => {
                if segs.len() < 2 { return Err(bad("it needs the owner and the repository, like https://codeberg.org/owner/repo")); }
                let r = match (segs.get(2).map(String::as_str), segs.get(3).map(String::as_str)) {
                    (Some("src"), Some("branch" | "tag" | "commit")) if segs.len() > 4 => Some(segs[4..].join("/")),
                    _ => None,
                };
                (format!("{}/{}", segs[0], strip_git(&segs[1])), r)
            }
            HostKind::Plain => (String::new(), None),
        };
        let base = if kind == HostKind::Plain { u.as_str().split(['?', '#']).next().unwrap_or("").trim_end_matches('/').to_string() } else { String::new() };
        Ok(Location { kind, origin, repo, git_ref: explicit.or(url_ref), base })
    }

    /// Like [`Location::parse`], but for a host it doesn't know, ask the
    /// server whether it's Gitea/Forgejo or GitLab before treating it as a
    /// plain web folder.
    pub async fn detect(http: &Http, url: &str, git_ref: Option<&str>, kind: Option<HostKind>) -> Result<Location> {
        let loc = Location::parse(url, git_ref, kind)?;
        if kind.is_some() || loc.kind != HostKind::Plain { return Ok(loc); }
        let host = authority(&loc.origin).unwrap_or_default();
        let host = host.split(':').next().unwrap_or("");
        if known_host(host).is_some() { return Ok(loc); }
        let segs = url::Url::parse(url.trim()).ok().and_then(|u| u.path_segments().map(|s| s.filter(|x| !x.is_empty()).count())).unwrap_or(0);
        if segs < 2 { return Ok(loc); }
        let probe = |p: &str| { let u = format!("{}{p}", loc.origin); async move {
            let r = http.client.get(&u).timeout(std::time::Duration::from_secs(8)).send().await.ok()?;
            let status = r.status().as_u16();
            Some((status, r.text().await.unwrap_or_default()))
        }};
        if let Some((200, body)) = probe("/api/v1/version").await
            && serde_json::from_str::<serde_json::Value>(&body).ok().is_some_and(|v| v.get("version").is_some()) {
                return Location::parse(url, git_ref, Some(HostKind::Gitea));
            }
        if let Some((status, body)) = probe("/api/v4/version").await
            && ((status == 200 && body.contains("\"version\"")) || (status == 401 && body.contains("401 Unauthorized"))) {
                return Location::parse(url, git_ref, Some(HostKind::Gitlab));
            }
        Ok(loc)
    }

    fn is_github_com(&self) -> bool { self.origin == "https://github.com" || self.origin == "https://www.github.com" }

    /// The host's API root (GitHub Enterprise and test servers use `<origin>/api/v3`).
    pub fn api(&self) -> String {
        match self.kind {
            HostKind::Github if self.is_github_com() => "https://api.github.com".into(),
            HostKind::Github => format!("{}/api/v3", self.origin),
            HostKind::Gitlab => format!("{}/api/v4", self.origin),
            HostKind::Gitea => format!("{}/api/v1", self.origin),
            HostKind::Plain => self.base.clone(),
        }
    }

    /// Where to read `path` (relative to the repository root), and extra headers.
    /// With a key, GitHub is read through its API (private repositories,
    /// always current); without one through raw.githubusercontent.com.
    pub fn file_url(&self, path: &str, keyed: bool) -> (String, Vec<(String, String)>) {
        let p = enc_path(path);
        match self.kind {
            HostKind::Github if keyed => {
                let q = self.git_ref.as_deref().map(|r| format!("?ref={}", enc(r))).unwrap_or_default();
                (format!("{}/repos/{}/contents/{p}{q}", self.api(), self.repo), vec![("Accept".into(), "application/vnd.github.raw".into())])
            }
            HostKind::Github => {
                let r = enc_path(self.git_ref.as_deref().unwrap_or("HEAD"));
                if self.is_github_com() { (format!("https://raw.githubusercontent.com/{}/{r}/{p}", self.repo), vec![]) }
                else { (format!("{}/{}/raw/{r}/{p}", self.origin, self.repo), vec![]) }
            }
            HostKind::Gitlab => (format!("{}/projects/{}/repository/files/{}/raw?ref={}", self.api(), enc(&self.repo), enc(path),
                enc(self.git_ref.as_deref().unwrap_or("HEAD"))), vec![]),
            HostKind::Gitea => {
                let q = self.git_ref.as_deref().map(|r| format!("?ref={}", enc(r))).unwrap_or_default();
                (format!("{}/repos/{}/raw/{p}{q}", self.api(), self.repo), vec![])
            }
            HostKind::Plain => (format!("{}/{p}", self.base), vec![]),
        }
    }

    /// The header carrying an API key: GitHub and GitLab take a bearer token,
    /// Gitea/Forgejo `token <key>`, anything else a bearer token.
    pub fn auth_header(&self, key: &str) -> (String, String) {
        match self.kind {
            HostKind::Gitea => ("Authorization".into(), format!("token {key}")),
            _ => ("Authorization".into(), format!("Bearer {key}")),
        }
    }

    /// The hosts (`host[:port]`) this source's key may be sent to.
    pub fn key_hosts(&self) -> Vec<String> {
        if self.kind == HostKind::Github && self.is_github_com() {
            return vec!["github.com".into(), "www.github.com".into(), "api.github.com".into(), "raw.githubusercontent.com".into()];
        }
        let o = if self.kind == HostKind::Plain { &self.base } else { &self.origin };
        authority(o).into_iter().collect()
    }

    /// Whether this source's key may go with a request to `url`.
    pub fn may_send_key(&self, url: &str) -> bool {
        let Ok(u) = url::Url::parse(url) else { return false };
        // Never over plain http to anything but this machine.
        if u.scheme() != "https" && !(u.scheme() == "http" && u.host_str().is_some_and(loopback)) { return false; }
        authority(url).is_some_and(|a| self.key_hosts().contains(&a))
    }

    /// The web page of the repository.
    pub fn page(&self) -> String {
        match self.kind {
            HostKind::Plain => self.base.clone(),
            HostKind::Github => match &self.git_ref { Some(r) => format!("{}/{}/tree/{r}", self.origin, self.repo), None => format!("{}/{}", self.origin, self.repo) },
            HostKind::Gitlab => match &self.git_ref { Some(r) => format!("{}/{}/-/tree/{r}", self.origin, self.repo), None => format!("{}/{}", self.origin, self.repo) },
            HostKind::Gitea => match &self.git_ref { Some(r) => format!("{}/{}/src/branch/{r}", self.origin, self.repo), None => format!("{}/{}", self.origin, self.repo) },
        }
    }
}

/// A file read from a source.
pub enum Fetched {
    /// The cached copy is still current (HTTP 304).
    NotModified,
    Body { bytes: Vec<u8>, etag: Option<String>, modified: Option<String> },
}

/// Why reading a source failed, for a useful sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    /// 401 or 403: the key is missing, wrong or can't read this.
    Denied,
    /// 404 (GitHub also says this for private repositories the key can't see).
    NotFound,
    Other(String),
}

/// Read `path` from the source, as of `etag`/`modified` when given.
pub async fn fetch(http: &Http, loc: &Location, key: Option<&str>, path: &str, etag: Option<&str>, modified: Option<&str>) -> std::result::Result<Fetched, FetchError> {
    let (url, headers) = loc.file_url(path, key.is_some());
    let mut req = http.client.get(&url);
    for (k, v) in headers { req = req.header(k, v); }
    if let Some(k) = key && loc.may_send_key(&url) {
        let (h, v) = loc.auth_header(k);
        req = req.header(h, v);
    }
    if let Some(e) = etag { req = req.header("If-None-Match", e); }
    if let Some(m) = modified { req = req.header("If-Modified-Since", m); }
    let resp = req.send().await.map_err(|e| FetchError::Other(net_err(&url, e).to_string()))?;
    match resp.status().as_u16() {
        304 => Ok(Fetched::NotModified),
        401 | 403 => Err(FetchError::Denied),
        404 => Err(FetchError::NotFound),
        s if !(200..300).contains(&s) => Err(FetchError::Other(format!("the server answered {s}"))),
        _ => {
            let header = |n: &str| resp.headers().get(n).and_then(|v| v.to_str().ok()).map(String::from);
            let (etag, modified) = (header("etag"), header("last-modified"));
            let bytes = resp.bytes().await.map_err(|e| FetchError::Other(net_err(&url, e).to_string()))?.to_vec();
            Ok(Fetched::Body { bytes, etag, modified })
        }
    }
}

/// A GitHub release's assets: name → API asset URL.
type Assets = HashMap<String, String>;

/// Release asset lists looked up while resolving downloads, per "repo@tag".
#[derive(Default)]
pub struct AssetMemo(Mutex<HashMap<String, Assets>>);

/// How to download `url` as `loc`'s source with `key`: the URL to fetch and
/// the headers to send. The key is only added for the source's own hosts;
/// a GitHub release download (`/<owner>/<repo>/releases/download/<tag>/<file>`)
/// becomes the API asset URL, which is the only way to fetch a private
/// repository's asset with a token.
pub async fn resolve_download(http: &Http, loc: &Location, key: Option<&str>, url: &str, memo: &AssetMemo) -> Result<(String, Vec<(String, String)>)> {
    let Some(key) = key.filter(|k| !k.is_empty()) else { return Ok((url.to_string(), vec![])) };
    if !loc.may_send_key(url) { return Ok((url.to_string(), vec![])) }
    let auth = loc.auth_header(key);
    if loc.kind == HostKind::Github && let Ok(u) = url::Url::parse(url) {
        let web_host = authority(&loc.origin).unwrap_or_default();
        let host = authority(url).unwrap_or_default();
        let on_web = host == web_host || (loc.is_github_com() && host == "github.com");
        let segs: Vec<&str> = u.path_segments().map(|s| s.collect()).unwrap_or_default();
        if on_web && segs.len() >= 6 && segs[2] == "releases" && segs[3] == "download" {
            let (owner, repo, tag, name) = (segs[0], segs[1], segs[4..segs.len() - 1].join("/"), segs[segs.len() - 1]);
            let decode = pct_decode;
            let memo_key = format!("{owner}/{repo}@{tag}");
            let cached = memo.0.lock().unwrap().get(&memo_key).cloned();
            let assets = match cached {
                Some(a) => a,
                None => {
                    let api = format!("{}/repos/{owner}/{repo}/releases/tags/{tag}", loc.api());
                    let resp = http.client.get(&api).header(&auth.0, &auth.1).header("Accept", "application/vnd.github+json")
                        .send().await.map_err(|e| net_err(&api, e))?;
                    let resp = Http::check(&api, resp).await?;
                    #[derive(Deserialize)] struct Rel { assets: Vec<A> }
                    #[derive(Deserialize)] struct A { name: String, url: String }
                    let rel: Rel = resp.json().await.map_err(|e| net_err(&api, e))?;
                    let a: Assets = rel.assets.into_iter().map(|a| (a.name, a.url)).collect();
                    memo.0.lock().unwrap().insert(memo_key, a.clone());
                    a
                }
            };
            let name = decode(name);
            let asset = assets.get(&name).ok_or_else(|| Error::Other(format!("The release {} of {owner}/{repo} has no file named {name}.", decode(&tag))))?;
            // Only follow an asset URL on the same API host.
            if authority(asset) != authority(&loc.api()) { return Err(Error::Other(format!("GitHub gave an unexpected address for {name}."))); }
            return Ok((asset.clone(), vec![auth, ("Accept".into(), "application/octet-stream".into())]));
        }
        // github.com/<o>/<r>/raw/<ref>/<path> redirects to raw.githubusercontent.com, which would drop the key.
        if loc.is_github_com() && host == "github.com" && segs.len() >= 5 && segs[2] == "raw" {
            return Ok((format!("https://raw.githubusercontent.com/{}/{}/{}", segs[0], segs[1], segs[3..].join("/")), vec![auth]));
        }
    }
    Ok((url.to_string(), vec![auth]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_repository_urls() {
        let l = Location::parse("https://github.com/Me/Pack.git/", None, None).unwrap();
        assert_eq!((l.kind, l.repo.as_str(), l.git_ref.as_deref()), (HostKind::Github, "Me/Pack", None));
        assert_eq!(l.file_url("index.json", false).0, "https://raw.githubusercontent.com/Me/Pack/HEAD/index.json");
        let (u, h) = l.file_url("projects/a b.json", true);
        assert_eq!(u, "https://api.github.com/repos/Me/Pack/contents/projects/a%20b.json");
        assert_eq!(h[0].1, "application/vnd.github.raw");

        let l = Location::parse("https://github.com/me/pack/tree/release/1.x", None, None).unwrap();
        assert_eq!(l.git_ref.as_deref(), Some("release/1.x"));
        assert_eq!(l.file_url("source.json", true).0, "https://api.github.com/repos/me/pack/contents/source.json?ref=release%2F1.x");
        // An explicit ref wins over the URL's.
        assert_eq!(Location::parse("https://github.com/me/pack/tree/main", Some("dev"), None).unwrap().git_ref.as_deref(), Some("dev"));

        let l = Location::parse("https://gitlab.com/group/sub/proj/-/tree/main", None, None).unwrap();
        assert_eq!((l.kind, l.repo.as_str(), l.git_ref.as_deref()), (HostKind::Gitlab, "group/sub/proj", Some("main")));
        assert_eq!(l.file_url("projects/x.json", false).0,
            "https://gitlab.com/api/v4/projects/group%2Fsub%2Fproj/repository/files/projects%2Fx.json/raw?ref=main");

        let l = Location::parse("https://codeberg.org/me/mods/src/branch/dev", None, None).unwrap();
        assert_eq!((l.kind, l.repo.as_str(), l.git_ref.as_deref()), (HostKind::Gitea, "me/mods", Some("dev")));
        assert_eq!(l.file_url("index.json", false).0, "https://codeberg.org/api/v1/repos/me/mods/raw/index.json?ref=dev");
        assert_eq!(l.auth_header("k").1, "token k");

        // A self-hosted Forgejo, named explicitly.
        let l = Location::parse("https://git.example.net/me/mods", None, Some(HostKind::Gitea)).unwrap();
        assert_eq!(l.file_url("a.json", false).0, "https://git.example.net/api/v1/repos/me/mods/raw/a.json");

        let l = Location::parse("https://example.com/mc/source/", None, None).unwrap();
        assert_eq!((l.kind, l.base.as_str()), (HostKind::Plain, "https://example.com/mc/source"));
        assert_eq!(l.file_url("index.json", true).0, "https://example.com/mc/source/index.json");

        for bad in ["git@github.com:me/x.git", "http://example.com/x", "https://github.com/onlyowner", "https://user:pw@github.com/a/b", "not a url"] {
            assert!(Location::parse(bad, None, None).is_err(), "{bad}");
        }
        assert!(Location::parse("http://127.0.0.1:8080/src", None, None).is_ok());
    }

    #[test]
    fn keys_stay_on_their_host() {
        let gh = Location::parse("https://github.com/me/private", None, None).unwrap();
        for ok in ["https://api.github.com/repos/me/x", "https://github.com/me/x/releases/download/t/a.jar", "https://raw.githubusercontent.com/me/x/HEAD/a"] {
            assert!(gh.may_send_key(ok), "{ok}");
        }
        for no in ["https://objects.githubusercontent.com/x", "https://cdn.modrinth.com/a.jar", "https://github.com.evil.example/x", "http://github.com/x",
                   "https://evil.example/?https://github.com/"] {
            assert!(!gh.may_send_key(no), "{no}");
        }
        let gl = Location::parse("https://gitlab.example.org/a/b", None, Some(HostKind::Gitlab)).unwrap();
        assert!(gl.may_send_key("https://gitlab.example.org/api/v4/projects/1/packages/generic/x/1/a.jar"));
        assert!(!gl.may_send_key("https://gitlab.com/x"));
        let local = Location::parse("http://127.0.0.1:9000/src", None, None).unwrap();
        assert!(local.may_send_key("http://127.0.0.1:9000/files/a.jar"));
        assert!(!local.may_send_key("http://127.0.0.1:9001/files/a.jar"), "another port is another host");
        assert!(!local.may_send_key("http://localhost:9000/files/a.jar"));
    }

    #[test]
    fn urls_compare_normalized() {
        assert_eq!(normalize_url("https://GitHub.com/Me/Pack.git/"), "https://github.com/Me/Pack");
        assert_eq!(normalize_url("https://github.com/Me/Pack"), normalize_url("https://github.com/Me/Pack/"));
    }
}
