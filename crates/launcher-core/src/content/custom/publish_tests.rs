//! Perfect Source Tool against a fake GitHub: a stateful in-memory server
//! with the Git Data API, the contents API and Releases, on 127.0.0.1.

use super::*;
use crate::content::custom::github::{GhRelease, GitHub, CHANGED};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

// ---------- the fake server ----------

#[derive(Default, Clone)]
struct Repo {
    private: bool,
    branch: String,
    refs: HashMap<String, String>,
    /// commit → (tree, parent, message)
    commits: HashMap<String, (String, Option<String>, String)>,
    trees: HashMap<String, BTreeMap<String, String>>,
    blobs: HashMap<String, Vec<u8>>,
    releases: Vec<Value>,
}

#[derive(Default)]
struct World { repos: HashMap<String, Repo>, next: u64, base: String }

fn sha_of(b: &[u8]) -> String { crate::skins::sha1_hex(b) }

fn b64_decode(s: &str) -> Vec<u8> {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = vec![];
    let (mut buf, mut bits) = (0u32, 0);
    for c in s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
        let v = T.iter().position(|x| *x == c).unwrap() as u32;
        buf = buf << 6 | v;
        bits += 6;
        if bits >= 8 { bits -= 8; out.push((buf >> bits) as u8); buf &= (1 << bits) - 1; }
    }
    out
}

impl World {
    fn id(&mut self) -> u64 { self.next += 1; self.next }
    fn commit(repo: &mut Repo, files: BTreeMap<String, String>, parent: Option<String>, message: &str, salt: u64) -> String {
        let tsha = sha_of(format!("{files:?}").as_bytes());
        repo.trees.insert(tsha.clone(), files);
        let csha = sha_of(format!("{tsha}{parent:?}{message}{salt}").as_bytes());
        repo.commits.insert(csha.clone(), (tsha, parent, message.into()));
        csha
    }
    fn repo_json(&self, full: &str, push: bool) -> Value {
        let r = &self.repos[full];
        json!({ "full_name": full, "name": full.split('/').nth(1), "private": r.private, "default_branch": r.branch,
            "html_url": format!("{}/{full}", self.base), "permissions": { "admin": push, "push": push, "pull": true } })
    }
    fn file_at(&self, full: &str, rf: &str, path: &str) -> Option<Vec<u8>> {
        let r = self.repos.get(full)?;
        let c = r.refs.get(rf).cloned().unwrap_or_else(|| rf.to_string());
        let (t, ..) = r.commits.get(&c)?;
        let sha = r.trees.get(t)?.get(path)?;
        r.blobs.get(sha).cloned()
    }
}

struct Fake { base: String, world: Arc<Mutex<World>> }

type Reply = (u16, Vec<u8>);
fn ok(v: Value) -> Reply { (200, serde_json::to_vec(&v).unwrap()) }
fn status(s: u16, m: &str) -> Reply { (s, serde_json::to_vec(&json!({ "message": m })).unwrap()) }

fn handle(w: &mut World, method: &str, path: &str, auth: Option<&str>, body: &[u8]) -> Reply {
    let (p, query) = path.split_once('?').unwrap_or((path, ""));
    let q = |k: &str| query.split('&').find_map(|kv| kv.strip_prefix(&format!("{k}="))).map(crate::content::custom::host::pct_decode);
    let write = auth == Some("Bearer good");
    let read = write || auth == Some("Bearer read");
    let j: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    // Public reads: raw files and release downloads on the "web" host.
    let segs: Vec<String> = p.trim_start_matches('/').split('/').map(crate::content::custom::host::pct_decode).collect();
    if segs.first().map(String::as_str) != Some("api") {
        let full = format!("{}/{}", segs.first().cloned().unwrap_or_default(), segs.get(1).cloned().unwrap_or_default());
        let Some(r) = w.repos.get(&full) else { return status(404, "Not Found") };
        if r.private { return status(404, "Not Found"); }
        if segs.get(2).map(String::as_str) == Some("raw") && segs.len() > 4 {
            let rf = if segs[3] == "HEAD" { r.branch.clone() } else { segs[3].clone() };
            return w.file_at(&full, &rf, &segs[4..].join("/")).map(|b| (200, b)).unwrap_or(status(404, "Not Found"));
        }
        if segs.get(2).map(String::as_str) == Some("releases") && segs.len() == 6 {
            for rel in &r.releases {
                if rel["tag_name"] == segs[4] { for a in rel["assets"].as_array().unwrap() { if a["name"] == segs[5] { return (200, b64_decode(a["_data"].as_str().unwrap())); } } }
            }
        }
        return status(404, "Not Found");
    }
    if !read { return status(401, "Bad credentials"); }
    let segs = &segs[2..]; // after api/v3
    let s: Vec<&str> = segs.iter().map(String::as_str).collect();
    match (method, s.as_slice()) {
        ("GET", ["user"]) => ok(json!({ "login": "sam", "name": "Sam", "avatar_url": "https://avatars.example/sam" })),
        ("GET", ["user", "orgs"]) => ok(json!([{ "login": "friends" }])),
        ("GET", ["user", "repos"]) => { let mut v: Vec<&String> = w.repos.keys().collect(); v.sort(); let v: Vec<String> = v.into_iter().cloned().collect(); ok(Value::Array(v.iter().map(|f| w.repo_json(f, write)).collect())) }
        ("POST", ["user", "repos"]) | ("POST", ["orgs", _, "repos"]) => {
            if !write { return status(403, "Resource not accessible by personal access token"); }
            let owner = if s[0] == "orgs" { s[1].to_string() } else { "sam".into() };
            let full = format!("{owner}/{}", j["name"].as_str().unwrap());
            if w.repos.contains_key(&full) { return status(422, "Repository creation failed. name already exists on this account"); }
            let mut r = Repo { private: j["private"].as_bool().unwrap_or(false), branch: "main".into(), ..Default::default() };
            if j["auto_init"].as_bool().unwrap_or(false) {
                let readme = b"# init\n".to_vec();
                let bs = sha_of(&readme);
                r.blobs.insert(bs.clone(), readme);
                let salt = w.id();
                let c = World::commit(&mut r, BTreeMap::from([("README.md".to_string(), bs)]), None, "Initial commit", salt);
                r.refs.insert("main".into(), c);
            }
            w.repos.insert(full.clone(), r);
            (201, serde_json::to_vec(&w.repo_json(&full, true)).unwrap())
        }
        (_, ["repos", o, r, rest @ ..]) => {
            let full = format!("{o}/{r}");
            if !w.repos.contains_key(&full) { return status(404, "Not Found"); }
            let wants_write = method != "GET";
            if wants_write && !write { return status(403, "Resource not accessible by personal access token"); }
            let salt = w.id();
            let base = w.base.clone();
            let repo = w.repos.get_mut(&full).unwrap();
            match (method, rest) {
                ("GET", []) => { let v = w.repo_json(&full, write); ok(v) }
                ("GET", ["git", "ref", "heads", b @ ..]) => {
                    if repo.refs.is_empty() { return status(409, "Git Repository is empty."); }
                    match repo.refs.get(&b.join("/")) { Some(c) => ok(json!({ "object": { "sha": c } })), None => status(404, "Not Found") }
                }
                ("GET", ["git", "commits", c]) => match repo.commits.get(*c) { Some((t, ..)) => ok(json!({ "sha": c, "tree": { "sha": t } })), None => status(404, "Not Found") },
                ("GET", ["git", "trees", t]) => match repo.trees.get(*t) {
                    Some(m) => ok(json!({ "sha": t, "truncated": false, "tree": m.iter().map(|(p, s)| json!({ "path": p, "type": "blob", "sha": s })).collect::<Vec<_>>() })),
                    None => status(404, "Not Found"),
                },
                ("GET", ["git", "blobs", b]) => repo.blobs.get(*b).map(|d| (200, d.clone())).unwrap_or(status(404, "Not Found")),
                ("POST", ["git", "blobs"]) => {
                    let data = b64_decode(j["content"].as_str().unwrap());
                    let sha = sha_of(&data);
                    repo.blobs.insert(sha.clone(), data);
                    (201, serde_json::to_vec(&json!({ "sha": sha })).unwrap())
                }
                ("POST", ["git", "trees"]) => {
                    let Some(mut files) = repo.trees.get(j["base_tree"].as_str().unwrap()).cloned() else { return status(422, "base_tree not found") };
                    for e in j["tree"].as_array().unwrap() {
                        let path = e["path"].as_str().unwrap().to_string();
                        match e["sha"].as_str() {
                            Some(s) => { files.insert(path, s.into()); }
                            None => if files.remove(&path).is_none() { return status(422, "GitRPC::BadObjectState"); },
                        }
                    }
                    let tsha = sha_of(format!("{files:?}").as_bytes());
                    repo.trees.insert(tsha.clone(), files);
                    (201, serde_json::to_vec(&json!({ "sha": tsha })).unwrap())
                }
                ("POST", ["git", "commits"]) => {
                    let tree = j["tree"].as_str().unwrap().to_string();
                    let parent = j["parents"][0].as_str().map(String::from);
                    let csha = sha_of(format!("{tree}{parent:?}{}{salt}", j["message"]).as_bytes());
                    repo.commits.insert(csha.clone(), (tree, parent, j["message"].as_str().unwrap().into()));
                    (201, serde_json::to_vec(&json!({ "sha": csha })).unwrap())
                }
                ("PATCH", ["git", "refs", "heads", b @ ..]) => {
                    let b = b.join("/");
                    let new = j["sha"].as_str().unwrap();
                    let parent = repo.commits.get(new).and_then(|c| c.1.clone());
                    if repo.refs.get(&b) != parent.as_ref() { return status(422, "Update is not a fast forward"); }
                    repo.refs.insert(b, new.into());
                    ok(json!({}))
                }
                ("PUT", ["contents", path @ ..]) => {
                    let data = b64_decode(j["content"].as_str().unwrap());
                    let bs = sha_of(&data);
                    repo.blobs.insert(bs.clone(), data);
                    let br = repo.branch.clone();
                    let parent = repo.refs.get(&br).cloned();
                    let mut files = parent.as_ref().map(|p| repo.trees[&repo.commits[p].0].clone()).unwrap_or_default();
                    files.insert(path.join("/"), bs);
                    let c = World::commit(repo, files, parent, j["message"].as_str().unwrap_or(""), salt);
                    repo.refs.insert(br, c);
                    (201, b"{}".to_vec())
                }
                ("GET", ["contents", path @ ..]) => {
                    let rf = q("ref").unwrap_or_else(|| repo.branch.clone());
                    w.file_at(&full, &rf, &path.join("/")).map(|b| (200, b)).unwrap_or(status(404, "Not Found"))
                }
                ("GET", ["commits"]) => {
                    let mut out = vec![];
                    let mut at = repo.refs.get(&q("sha").unwrap_or_else(|| repo.branch.clone())).cloned();
                    while let Some(c) = at {
                        let (_, parent, msg) = &repo.commits[&c];
                        out.push(json!({ "sha": c, "html_url": "", "commit": { "message": msg, "author": { "name": "Sam", "date": "2026-12-10T00:00:00Z" } } }));
                        at = parent.clone();
                    }
                    ok(Value::Array(out))
                }
                ("GET", ["releases"]) => ok(Value::Array(repo.releases.iter().rev().cloned().collect())),
                ("GET", ["releases", "tags", tag]) => repo.releases.iter().find(|r| r["tag_name"] == *tag).cloned().map(ok).unwrap_or(status(404, "Not Found")),
                ("POST", ["releases"]) => {
                    if repo.refs.is_empty() { return status(422, "Repository is empty."); }
                    let tag = j["tag_name"].as_str().unwrap();
                    if repo.releases.iter().any(|r| r["tag_name"] == tag) { return status(422, "Validation Failed (already_exists)"); }
                    let rel = json!({ "id": salt, "tag_name": tag, "name": j["name"], "html_url": "", "assets": [],
                        "upload_url": format!("{base}/api/uploads/repos/{full}/releases/{salt}/assets{{?name,label}}") });
                    repo.releases.push(rel.clone());
                    (201, serde_json::to_vec(&rel).unwrap())
                }
                ("GET", ["releases", "assets", id]) => {
                    for rel in &repo.releases { for a in rel["assets"].as_array().unwrap() { if a["id"].as_u64().map(|n| n.to_string()).as_deref() == Some(*id) { return (200, b64_decode(a["_data"].as_str().unwrap())); } } }
                    status(404, "Not Found")
                }
                ("DELETE", ["releases", "assets", id]) => {
                    for rel in repo.releases.iter_mut() { rel["assets"].as_array_mut().unwrap().retain(|a| a["id"].as_u64().map(|n| n.to_string()).as_deref() != Some(*id)); }
                    (204, vec![])
                }
                _ => status(404, "Not Found"),
            }
        }
        _ => status(404, "Not Found"),
    }
}

fn handle_upload(w: &mut World, path: &str, auth: Option<&str>, body: &[u8]) -> Reply {
    if auth != Some("Bearer good") { return status(401, "Bad credentials"); }
    let (p, query) = path.split_once('?').unwrap_or((path, ""));
    let name = crate::content::custom::host::pct_decode(query.strip_prefix("name=").unwrap_or(""));
    let s: Vec<&str> = p.trim_start_matches("/api/uploads/repos/").split('/').collect();
    let full = format!("{}/{}", s[0], s[1]);
    let id: u64 = s[3].parse().unwrap();
    let aid = w.id();
    let base = w.base.clone();
    let repo = w.repos.get_mut(&full).unwrap();
    let rel = repo.releases.iter_mut().find(|r| r["id"] == id).unwrap();
    if rel["assets"].as_array().unwrap().iter().any(|a| a["name"] == name.as_str()) { return status(422, "Validation Failed (already_exists)"); }
    let tag = rel["tag_name"].as_str().unwrap().to_string();
    let a = json!({ "id": aid, "name": name, "size": body.len(), "url": format!("{base}/api/v3/repos/{full}/releases/assets/{aid}"),
        "browser_download_url": format!("{base}/{full}/releases/download/{tag}/{name}"), "_data": crate::content::icons::base64(body) });
    rel["assets"].as_array_mut().unwrap().push(a.clone());
    (201, serde_json::to_vec(&a).unwrap())
}

impl Fake {
    fn start() -> Fake {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        let world = Arc::new(Mutex::new(World { base: base.clone(), ..Default::default() }));
        let w = world.clone();
        std::thread::spawn(move || {
            for conn in l.incoming() {
                let Ok(mut conn) = conn else { continue };
                let w = w.clone();
                std::thread::spawn(move || {
                    let mut buf = vec![];
                    let mut chunk = [0u8; 8192];
                    let head_end = loop {
                        if let Some(i) = buf.windows(4).position(|x| x == b"\r\n\r\n") { break i + 4; }
                        match conn.read(&mut chunk) { Ok(0) | Err(_) => return, Ok(n) => buf.extend_from_slice(&chunk[..n]) }
                    };
                    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
                    let header = |name: &str| head.lines().find_map(|l| { let (k, v) = l.split_once(':')?; k.trim().eq_ignore_ascii_case(name).then(|| v.trim().to_string()) });
                    let mut body = buf[head_end..].to_vec();
                    if let Some(len) = header("content-length").and_then(|l| l.parse::<usize>().ok()) {
                        while body.len() < len { match conn.read(&mut chunk) { Ok(0) | Err(_) => break, Ok(n) => body.extend_from_slice(&chunk[..n]) } }
                    } else if header("transfer-encoding").is_some_and(|t| t.contains("chunked")) {
                        while !body.ends_with(b"0\r\n\r\n") { match conn.read(&mut chunk) { Ok(0) | Err(_) => break, Ok(n) => body.extend_from_slice(&chunk[..n]) } }
                        let mut out = vec![];
                        let mut rest = &body[..];
                        while let Some(i) = rest.windows(2).position(|x| x == b"\r\n") {
                            let n = usize::from_str_radix(String::from_utf8_lossy(&rest[..i]).trim(), 16).unwrap_or(0);
                            if n == 0 { break; }
                            out.extend_from_slice(&rest[i + 2..i + 2 + n]);
                            rest = &rest[i + 4 + n..];
                        }
                        body = out;
                    }
                    let mut first = head.split_whitespace();
                    let (method, path) = (first.next().unwrap_or("").to_string(), first.next().unwrap_or("/").to_string());
                    let auth = header("authorization");
                    let (code, out) = {
                        let mut w = w.lock().unwrap();
                        if path.starts_with("/api/uploads/") { handle_upload(&mut w, &path, auth.as_deref(), &body) }
                        else { handle(&mut w, &method, &path, auth.as_deref(), &body) }
                    };
                    let _ = write!(conn, "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n", out.len());
                    let _ = conn.write_all(&out);
                });
            }
        });
        Fake { base, world }
    }
    fn gh(&self, token: &str) -> GitHub { GitHub::with_hosts(&Http::new(), token, &format!("{}/api/v3", self.base), &format!("{}/api/uploads", self.base)) }
    fn file(&self, full: &str, path: &str) -> Option<Vec<u8>> {
        let w = self.world.lock().unwrap();
        let b = w.repos[full].branch.clone();
        w.file_at(full, &b, path)
    }
    fn json(&self, full: &str, path: &str) -> Value { serde_json::from_slice(&self.file(full, path).unwrap_or_else(|| panic!("{path} missing"))).unwrap() }
}

use serde_json::json;

fn png() -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    b.extend_from_slice(&64u32.to_be_bytes());
    b.extend_from_slice(&64u32.to_be_bytes());
    b.extend_from_slice(b"\x08\x06\0\0\0rest");
    b
}

fn meta(name: &str) -> MetaDoc { MetaDoc { meta: SourceMeta { format: 1, name: name.into(), description: "Mods we made".into(), color: Some("mint".into()), homepage: None }, extra: Map::new() } }

fn project_edit(title: &str, ptype: &str) -> Edit {
    Edit::Project { project: ProjectDoc { project: Project { title: title.into(), project_type: ptype.into(), description: format!("{title} things"), ..Default::default() }, extra: Map::new() }, is_new: true, icon: Box::default() }
}

fn version_edit(project: &str, number: &str, url: &str, data: &[u8], deps: Vec<format::Dependency>) -> Edit {
    use sha2::Digest as _;
    Edit::Version { project_id: project.into(), original_id: None, version: VersionDoc { version: Version {
        version_number: number.into(), game_versions: vec!["1.21.5".into(), "1.21.4".into()], loaders: vec!["fabric".into()], version_type: "release".into(), dependencies: deps,
        files: vec![format::VersionFile { url: url.into(), filename: format!("glow-{number}.jar"), primary: false, size: data.len() as u64,
            hashes: format::Hashes { sha1: Some(crate::skins::sha1_hex(data)), sha512: Some(hex::encode(sha2::Sha512::digest(data))), sha256: None } }],
        ..Default::default() }, extra: Map::new() } }
}

// ---------- tests ----------

#[tokio::test]
async fn makes_and_edits_a_source_in_one_commit_each() {
    let f = Fake::start();
    let gh = f.gh("good");
    let (user, scopes) = gh.user().await.unwrap();
    assert_eq!((user.login.as_str(), scopes), ("sam", None));
    let repo = gh.create_repo(None, "mods", true, "Friends' mods").await.unwrap();
    assert_eq!((repo.full_name.as_str(), repo.private), ("sam/mods", true));
    assert!(gh.create_repo(None, "mods", true, "").await.unwrap_err().to_string().contains("already taken"));
    assert_eq!(gh.writable_repos().await.unwrap().len(), 1);

    let mut s = Session::load(&gh, "sam/mods", None).await.unwrap();
    assert!(!s.draft.initialized && !s.head.is_empty());
    assert!(s.save(&gh, project_edit("Glow", "mod"), &s.head.clone(), "sam").await.unwrap_err().to_string().contains("Set this repository up"));
    let head = s.head.clone();
    assert!(s.save(&gh, Edit::Init { meta: meta("Friends' Mods") }, &head, "sam").await.unwrap().saved);
    assert_eq!(f.json("sam/mods", "source.json")["name"], "Friends' Mods");
    assert_eq!(f.json("sam/mods", "index.json"), json!({ "format": 1, "projects": [] }));
    assert!(String::from_utf8(f.file("sam/mods", "README.md").unwrap()).unwrap().contains("https://github.com/sam/mods"));

    // A project with an icon.
    let Edit::Project { project, .. } = project_edit("Glow Mod", "mod") else { unreachable!() };
    let r = s.save(&gh, Edit::Project { project, is_new: true, icon: Box::new(IconChange::Set(png())) }, &s.head.clone(), "sam").await.unwrap();
    assert!(r.saved, "{:?}", r.problems);
    assert_eq!((r.project.as_deref(), r.message.as_str()), (Some("glow-mod"), "Add project Glow Mod"));
    assert!(r.problems.iter().any(|p| p.message.contains("No versions")), "a warning, not an error");
    assert_eq!(f.file("sam/mods", "icons/glow-mod.png").unwrap(), png());
    assert_eq!(f.json("sam/mods", "projects/glow-mod/versions.json"), json!([]));
    let p = f.json("sam/mods", "projects/glow-mod.json");
    assert_eq!((p["author"].as_str(), p["icon_url"].as_str(), p["slug"].as_str()), (Some("sam"), Some("icons/glow-mod.png"), Some("glow-mod")));
    let stamp1 = f.json("sam/mods", "index.json")["projects"][0]["date_modified"].as_str().unwrap().to_string();
    assert!(chrono::DateTime::parse_from_rfc3339(&stamp1).is_ok());

    // Upload a file to a release and add it as a version.
    let tag = default_tag(chrono::NaiveDate::from_ymd_opt(2026, 12, 10).unwrap());
    assert_eq!(tag, "12-10-2026-update");
    let rel: GhRelease = gh.create_release("sam/mods", &tag, &tag, "").await.unwrap();
    let seen = Arc::new(Mutex::new(vec![]));
    let s2 = seen.clone();
    let data = vec![7u8; 200_000];
    let asset = gh.upload_asset(&rel, &asset_name("glow 1.0.jar"), data.clone(), Some(Arc::new(move |d, t| s2.lock().unwrap().push((d, t))))).await.unwrap();
    assert_eq!(asset.name, "glow.1.0.jar");
    assert_eq!(*seen.lock().unwrap().last().unwrap(), (200_000, 200_000));
    let r = s.save(&gh, version_edit("glow-mod", "1.0", &asset.browser_download_url, &data, vec![]), &s.head.clone(), "sam").await.unwrap();
    assert!(r.saved && r.message == "Add Glow Mod 1.0", "{r:?}");
    let v = f.json("sam/mods", "projects/glow-mod/versions.json");
    assert_eq!((v[0]["id"].as_str(), v[0]["name"].as_str(), v[0]["files"][0]["primary"].as_bool()), (Some("glow-mod-1.0"), Some("Glow Mod 1.0"), Some(true)));
    assert_eq!(v[0]["game_versions"], json!(["1.21.4", "1.21.5"]));
    let ix = f.json("sam/mods", "index.json");
    assert_eq!(ix["projects"][0]["versions"], json!(["1.21.4", "1.21.5"]));
    assert_eq!(f.json("sam/mods", "projects/glow-mod.json")["loaders"], json!(["fabric"]));

    // A fresh load sees the same thing, icon included.
    let fresh = Session::load(&gh, "sam/mods", None).await.unwrap();
    assert_eq!(fresh.head, s.head);
    assert!(fresh.problems.is_empty(), "{:?}", fresh.problems);
    assert_eq!(fresh.draft.projects[0].versions.len(), 1);
    assert!(fresh.draft.projects[0].icon.as_deref().unwrap().starts_with("data:image/png;base64,"));
    assert_eq!(fresh.draft, s.draft);

    // Edit the version, then delete it and the project.
    let mut v = fresh.draft.projects[0].versions[0].clone();
    v.version.changelog = "Brighter.".into();
    let r = s.save(&gh, Edit::Version { project_id: "glow-mod".into(), version: v, original_id: Some("glow-mod-1.0".into()) }, &s.head.clone(), "sam").await.unwrap();
    assert_eq!(r.message, "Edit Glow Mod 1.0");
    assert_eq!(f.json("sam/mods", "projects/glow-mod/versions.json")[0]["changelog"], "Brighter.");
    let r = s.save(&gh, Edit::DeleteVersion { project_id: "glow-mod".into(), version_id: "glow-mod-1.0".into() }, &s.head.clone(), "sam").await.unwrap();
    assert_eq!(r.message, "Delete Glow Mod 1.0");
    gh.delete_asset("sam/mods", asset.id).await.unwrap();
    assert!(gh.release_by_tag("sam/mods", &tag).await.unwrap().unwrap().assets.is_empty());
    let r = s.save(&gh, Edit::DeleteProject { id: "glow-mod".into() }, &s.head.clone(), "sam").await.unwrap();
    assert!(r.saved);
    assert!(f.file("sam/mods", "projects/glow-mod.json").is_none() && f.file("sam/mods", "icons/glow-mod.png").is_none());
    assert_eq!(f.json("sam/mods", "index.json")["projects"], json!([]));

    let history: Vec<String> = gh.commits("sam/mods", "main", 20).await.unwrap().into_iter().map(|c| c.message).collect();
    assert_eq!(history, ["Delete project Glow Mod", "Delete Glow Mod 1.0", "Edit Glow Mod 1.0", "Add Glow Mod 1.0", "Add project Glow Mod",
        "Set up Friends' Mods as a Perfect Launcher source", "Initial commit"]);
}

#[tokio::test]
async fn never_overwrites_someone_elses_commit() {
    let f = Fake::start();
    let gh = f.gh("good");
    gh.create_repo(None, "src", false, "").await.unwrap();
    let mut a = Session::load(&gh, "sam/src", None).await.unwrap();
    let h = a.head.clone();
    a.save(&gh, Edit::Init { meta: meta("Src") }, &h, "sam").await.unwrap();
    let mut b = Session::load(&gh, "sam/src", None).await.unwrap();
    a.save(&gh, project_edit("One", "mod"), &a.head.clone(), "sam").await.unwrap();
    let before = f.json("sam/src", "index.json");
    let err = b.save(&gh, project_edit("Two", "mod"), &b.head.clone(), "sam").await.unwrap_err();
    assert_eq!(err.to_string(), CHANGED);
    assert_eq!(f.json("sam/src", "index.json"), before);
    // The UI's stale view is refused too.
    assert_eq!(a.save(&gh, project_edit("Three", "mod"), "0000", "sam").await.unwrap_err().to_string(), CHANGED);
    // A ref that moves between the check and the update isn't forced.
    let base = gh.commit_tree("sam/src", &a.head).await.unwrap();
    let c = gh.create_commit("sam/src", "stale", &base, &h).await.unwrap();
    assert_eq!(gh.update_ref("sam/src", "main", &c).await.unwrap_err().to_string(), CHANGED);
}

#[tokio::test]
async fn new_errors_are_shown_not_saved() {
    let f = Fake::start();
    let gh = f.gh("good");
    gh.create_repo(None, "src", false, "").await.unwrap();
    let mut s = Session::load(&gh, "sam/src", None).await.unwrap();
    s.save(&gh, Edit::Init { meta: meta("Src") }, &s.head.clone(), "sam").await.unwrap();
    s.save(&gh, project_edit("Glow", "mod"), &s.head.clone(), "sam").await.unwrap();
    let head = s.head.clone();
    let dep = format::Dependency { project_id: Some("nope".into()), dependency_type: "required".into(), ..Default::default() };
    let r = s.save(&gh, version_edit("glow", "1.0", "https://example.com/a.jar", b"x", vec![dep]), &head, "sam").await.unwrap();
    assert!(!r.saved);
    assert!(r.problems.iter().any(|p| p.message.contains("\"nope\"")), "{:?}", r.problems);
    assert_eq!(s.head, head, "nothing was committed");
    assert!(s.draft.projects[0].versions.is_empty());
    // Sentences for edits that can't work.
    assert!(s.save(&gh, project_edit("", "mod"), &head, "sam").await.unwrap_err().to_string().contains("title"));
    let Edit::Project { mut project, .. } = project_edit("Glow 2", "mod") else { unreachable!() };
    project.project.slug = "GLOW".into();
    assert!(s.save(&gh, Edit::Project { project, is_new: true, icon: Box::default() }, &head, "sam").await.unwrap_err().to_string().contains("slug"));
    let Edit::Project { project, .. } = project_edit("Big", "mod") else { unreachable!() };
    assert!(s.save(&gh, Edit::Project { project, is_new: true, icon: Box::new(IconChange::Set(b"GIF89a".to_vec())) }, &head, "sam").await.unwrap_err().to_string().contains("PNG"));
}

#[tokio::test]
async fn empty_repositories_and_read_only_tokens() {
    let f = Fake::start();
    let gh = f.gh("good");
    f.world.lock().unwrap().repos.insert("sam/empty".into(), Repo { branch: "main".into(), ..Default::default() });
    let mut s = Session::load(&gh, "sam/empty", None).await.unwrap();
    assert_eq!(s.head, "");
    assert!(s.save(&gh, Edit::Init { meta: meta("Empty") }, "", "sam").await.unwrap().saved);
    assert!(!s.head.is_empty());
    assert_eq!(f.json("sam/empty", "source.json")["name"], "Empty");
    assert!(f.file("sam/empty", "README.md").is_some());

    let reader = f.gh("read");
    assert!(Session::load(&reader, "sam/empty", None).await.unwrap_err().to_string().contains("can't change it"));
    assert!(f.gh("wrong").user().await.unwrap_err().to_string().contains("didn't accept the token"));
    assert!(gh.repo("sam/missing").await.unwrap_err().to_string().contains("wasn't found"));
}

#[tokio::test]
async fn preview_reads_it_like_the_launcher() {
    let f = Fake::start();
    let gh = f.gh("good");
    gh.create_repo(None, "priv", true, "").await.unwrap();
    let mut s = Session::load(&gh, "sam/priv", None).await.unwrap();
    s.save(&gh, Edit::Init { meta: meta("Private Mods") }, &s.head.clone(), "sam").await.unwrap();
    s.save(&gh, project_edit("Glow", "mod"), &s.head.clone(), "sam").await.unwrap();
    let rel = gh.create_release("sam/priv", "t1", "t1", "").await.unwrap();
    let data = b"glow jar".to_vec();
    let a = gh.upload_asset(&rel, "glow.jar", data.clone(), None).await.unwrap();
    let r = s.save(&gh, version_edit("glow", "1.0", &a.browser_download_url, &data, vec![]), &s.head.clone(), "sam").await.unwrap();
    assert!(r.saved, "{:?}", r.problems);

    let url = format!("{}/sam/priv", f.base);
    let p = preview(&Http::new(), &url, None, Some("read")).await;
    assert_eq!((p.name.as_str(), p.projects, p.versions, p.error.clone()), ("Private Mods", 1, 1, None), "{p:?}");
    assert_eq!(p.files, [FileCheck { project: "Glow".into(), filename: "glow-1.0.jar".into(), ok: true, error: None }]);
    let p = preview(&Http::new(), &url, None, None).await;
    assert!(p.error.is_some(), "a private source needs the key");
}

#[test]
fn names_ids_and_icons() {
    assert_eq!(slugify("  Glow Mod: Reloaded!! ", false), "glow-mod-reloaded");
    assert_eq!(slugify("Glow 1.2.0+fabric", true), "glow-1.2.0-fabric");
    assert_eq!(unique_tag("12-10-2026-update", &["12-10-2026-update".into(), "12-10-2026-update-2".into()]), "12-10-2026-update-3");
    assert_eq!(unique_tag("a", &[]), "a");
    assert_eq!(asset_name("My Mod (1).jar"), "My.Mod..1..jar");
    assert_eq!(unique_asset_name("glow.jar", &["GLOW.jar".into(), "glow-2.jar".into()]), "glow-3.jar");
    assert_eq!(unique_asset_name("README", &["README".into()]), "README-2");
    let mut v: Vec<String> = ["1.21.10", "25w02a", "1.21.4", "1.9", "1.21.4"].iter().map(|s| s.to_string()).collect();
    sort_game_versions(&mut v);
    assert_eq!(v, ["1.9", "1.21.4", "1.21.10", "25w02a"]);
    assert_eq!(png_size(&png()), Some((64, 64)));
    assert_eq!(png_size(b"nope"), None);
}

#[test]
fn edits_arrive_as_the_ui_sends_them() {
    let e: Edit = serde_json::from_value(json!({ "kind": "version", "project_id": "glow", "original_id": null, "version": {
        "id": "", "project_id": "", "version_number": "1.0", "files": [], "custom_field": 5 } })).unwrap();
    let Edit::Version { version, .. } = e else { panic!() };
    assert_eq!(version.extra["custom_field"], 5);
    assert_eq!(serde_json::to_value(&version).unwrap()["custom_field"], 5);
    let e: Edit = serde_json::from_value(json!({ "kind": "project", "is_new": true, "project": { "id": "", "slug": "", "title": "X", "project_type": "mod", "license": { "id": "MIT" } } })).unwrap();
    assert!(matches!(e, Edit::Project { is_new: true, .. }));
    assert!(serde_json::from_value::<Edit>(json!({ "kind": "delete_version", "project_id": "a", "version_id": "b" })).is_ok());

    // Applying without a server: the index follows the projects.
    let mut d = Draft { initialized: true, meta: meta("S"), projects: vec![] };
    let c = apply(&mut d, project_edit("Glow", "mod"), "2026-12-10T00:00:00Z", "me", "me/s").unwrap();
    assert_eq!(c.writes.iter().map(|w| w.0.as_str()).collect::<Vec<_>>(), ["projects/glow.json", "projects/glow/versions.json", "index.json"]);
    let c = apply(&mut d, project_edit("Glow", "mod"), "2026-12-10T00:00:00Z", "me", "me/s").unwrap();
    assert_eq!(c.project.as_deref(), Some("glow-2"));
    let ix = build_index(&d);
    assert_eq!(ix.projects.iter().map(|h| (h.project_id.as_str(), h.date_modified.as_str())).collect::<Vec<_>>(),
        [("glow", "2026-12-10T00:00:00Z"), ("glow-2", "2026-12-10T00:00:00Z")]);
}

// ---------- unsaved changes ----------

use super::super::drafts::{self, DraftFile, DraftOp};

impl Fake {
    /// Paths whose contents differ between two commits.
    fn changed(&self, full: &str, a: &str, b: &str) -> Vec<String> {
        let w = self.world.lock().unwrap();
        let r = &w.repos[full];
        let files = |c: &str| r.trees[&r.commits[c].0].clone();
        let (x, y) = (files(a), files(b));
        let mut out: Vec<String> = x.keys().chain(y.keys()).filter(|p| x.get(*p) != y.get(*p)).cloned().collect();
        out.sort();
        out.dedup();
        out
    }
    fn message(&self, full: &str, c: &str) -> String { self.world.lock().unwrap().repos[full].commits[c].2.clone() }
}

/// A source with a project "glow" (one version) and "cozy", committed.
async fn started(gh: &GitHub, name: &str) -> Session {
    gh.create_repo(None, name, false, "").await.unwrap();
    let full = format!("sam/{name}");
    let mut s = Session::load(gh, &full, None).await.unwrap();
    s.save(gh, Edit::Init { meta: meta("Src") }, &s.head.clone(), "sam").await.unwrap();
    s.save(gh, project_edit("Glow", "mod"), &s.head.clone(), "sam").await.unwrap();
    s.save(gh, project_edit("Cozy", "mod"), &s.head.clone(), "sam").await.unwrap();
    let r = s.save(gh, version_edit("glow", "1.0", "https://example.com/glow-1.0.jar", b"one", vec![]), &s.head.clone(), "sam").await.unwrap();
    assert!(r.saved, "{:?}", r.problems);
    s
}

fn edit_project(s: &Session, id: &str, f: impl FnOnce(&mut ProjectDoc)) -> Edit {
    let mut p = s.draft.projects.iter().find(|p| p.id() == id).unwrap().project.clone();
    f(&mut p);
    Edit::Project { project: p, is_new: false, icon: Box::default() }
}

#[tokio::test]
async fn staged_changes_go_in_one_commit() {
    let f = Fake::start();
    let gh = f.gh("good");
    let mut s = started(&gh, "one").await;
    let head = s.head.clone();
    // A new project, an edit of it (merged into the first), a version of it, and the source's details.
    let Edit::Project { project, .. } = project_edit("Shine", "mod") else { unreachable!() };
    let r = s.stage(Edit::Project { project, is_new: true, icon: Box::new(IconChange::Set(png())) }, "sam", vec![], vec![]).unwrap();
    assert!(r.staged && r.project.as_deref() == Some("shine"), "{r:?}");
    s.stage(edit_project(&s, "shine", |p| p.project.description = "Shiny.".into()), "sam", vec![], vec![]).unwrap();
    s.stage(version_edit("shine", "0.1", "https://example.com/shine.jar", b"shine", vec![]), "sam", vec!["https://example.com/shine.jar".into()], vec![]).unwrap();
    let mut m = s.draft.meta.clone();
    m.meta.description = "Even more mods".into();
    s.stage(Edit::Source { meta: m }, "sam", vec![], vec![]).unwrap();
    assert_eq!(s.head, head, "nothing is committed while staging");
    assert_eq!(f.json("sam/one", "source.json")["description"], "Mods we made");
    let changes = s.changes();
    assert_eq!(changes.iter().map(|c| (c.kind.as_str(), c.state.as_str())).collect::<Vec<_>>(), [("project", "new"), ("version", "new"), ("source", "modified")]);
    assert_eq!(changes[0].message, "Add project Shine");
    assert!(changes.iter().all(|c| c.conflict.is_none()));

    let c = s.commit_all(&gh, &head, None).await.unwrap();
    assert!(c.saved, "{:?}", c.problems);
    assert_eq!(c.message, "Add project Shine and 2 more");
    assert_eq!(gh.commits("sam/one", "main", 20).await.unwrap().len(), 6, "one commit for all three");
    assert_eq!(f.changed("sam/one", &head, &s.head), ["icons/shine.png", "index.json", "projects/shine.json", "projects/shine/versions.json", "source.json"]);
    assert_eq!(f.message("sam/one", &s.head), "Add project Shine and 2 more\n\n- Add project Shine\n- Add Shine 0.1\n- Edit source details");
    assert_eq!(f.json("sam/one", "projects/shine.json")["description"], "Shiny.");
    assert_eq!(f.json("sam/one", "projects/shine/versions.json")[0]["id"], "shine-0.1");
    assert!(s.ops.is_empty() && s.changes().is_empty());
    // A fresh load sees what the tool shows, and the changed project is as of the commit.
    let fresh = Session::load(&gh, "sam/one", None).await.unwrap();
    assert_eq!(fresh.draft, s.draft);
    let ix = f.json("sam/one", "index.json");
    let stamp = |id: &str| ix["projects"].as_array().unwrap().iter().find(|h| h["project_id"] == id).unwrap()["date_modified"].as_str().unwrap().to_string();
    assert!(stamp("shine") >= stamp("glow"));
    assert!(s.commit_all(&gh, &s.head.clone(), None).await.unwrap_err().to_string().contains("no changes"));
}

#[tokio::test]
async fn discarding_a_change_is_like_never_staging_it() {
    let f = Fake::start();
    let gh = f.gh("good");
    let mut s = started(&gh, "two").await;
    s.stage(edit_project(&s, "glow", |p| p.project.description = "Brighter.".into()), "sam", vec![], vec![]).unwrap();
    let mut m = s.draft.meta.clone();
    m.meta.name = "Renamed".into();
    s.stage(Edit::Source { meta: m }, "sam", vec![], vec![]).unwrap();
    s.stage(edit_project(&s, "cozy", |p| p.project.description = "Warm.".into()), "sam", vec![], vec![]).unwrap();
    let (first, middle, last) = (s.ops[0].clone(), s.ops[1].clone(), s.ops[2].clone());
    let d = s.discard(&middle.id, false).unwrap();
    assert!(d.done && d.dependents.is_empty() && d.removed.len() == 1);
    assert_eq!(s.draft, drafts::replay(&s.base, &[first, last], &s.repo).0);
    assert_eq!(s.draft.meta, s.base.meta);
    assert_eq!(s.changes().len(), 2);
    assert!(s.discard(&middle.id, false).is_err());
    // Editing the same thing twice is one change; deleting a version only the draft has leaves nothing.
    s.stage(edit_project(&s, "glow", |p| p.project.description = "Brightest.".into()), "sam", vec![], vec![]).unwrap();
    assert_eq!(s.ops.len(), 2);
    s.stage(version_edit("glow", "2.0", "https://example.com/glow-2.0.jar", b"two", vec![]), "sam", vec![], vec![]).unwrap();
    assert_eq!(s.ops.len(), 3);
    let r = s.stage(Edit::DeleteVersion { project_id: "glow".into(), version_id: "glow-2.0".into() }, "sam", vec![], vec!["https://example.com/glow-2.0.jar".into()]).unwrap();
    assert_eq!(s.ops.len(), 2);
    assert_eq!(r.delete_now, ["https://example.com/glow-2.0.jar"], "only the draft used it");
    // Deleting a published version: its file goes after the commit.
    let r = s.stage(Edit::DeleteVersion { project_id: "glow".into(), version_id: "glow-1.0".into() }, "sam", vec![], vec!["https://example.com/glow-1.0.jar".into()]).unwrap();
    assert!(r.delete_now.is_empty());
    assert_eq!(s.ops.last().unwrap().assets_to_delete, ["https://example.com/glow-1.0.jar"]);
    let c = s.commit_all(&gh, &s.head.clone(), Some("Tidy up")).await.unwrap();
    assert!(c.saved);
    assert_eq!(c.delete_after, ["https://example.com/glow-1.0.jar"]);
    assert_eq!(f.message("sam/two", &s.head), "Tidy up\n\n- Edit Glow\n- Edit Cozy\n- Delete Glow 1.0");
}

#[tokio::test]
async fn discarding_a_new_project_takes_its_versions() {
    let f = Fake::start();
    let gh = f.gh("good");
    let mut s = started(&gh, "three").await;
    s.stage(project_edit("Shine", "mod"), "sam", vec![], vec![]).unwrap();
    s.stage(version_edit("shine", "0.1", "https://example.com/shine.jar", b"shine", vec![]), "sam", vec!["https://example.com/shine.jar".into()], vec![]).unwrap();
    s.stage(edit_project(&s, "cozy", |p| p.project.description = "Warm.".into()), "sam", vec![], vec![]).unwrap();
    let project = s.ops[0].id.clone();
    let d = s.discard(&project, false).unwrap();
    assert!(!d.done && d.removed.is_empty());
    assert_eq!(d.dependents.iter().map(|c| c.message.as_str()).collect::<Vec<_>>(), ["Add Shine 0.1"]);
    assert_eq!(s.ops.len(), 3, "nothing discarded without the cascade");
    let d = s.discard(&project, true).unwrap();
    assert!(d.done);
    assert_eq!(d.removed.iter().flat_map(|o| o.assets.clone()).collect::<Vec<_>>(), ["https://example.com/shine.jar"]);
    assert_eq!(s.changes().iter().map(|c| c.message.as_str()).collect::<Vec<_>>(), ["Edit Cozy"]);
    assert!(!s.draft.projects.iter().any(|p| p.id() == "shine"));
    // Deleting a project only the draft has drops everything staged for it.
    s.stage(project_edit("Shine", "mod"), "sam", vec![], vec![]).unwrap();
    s.stage(version_edit("shine", "0.1", "https://example.com/shine.jar", b"shine", vec![]), "sam", vec![], vec![]).unwrap();
    s.stage(Edit::DeleteProject { id: "shine".into() }, "sam", vec![], vec![]).unwrap();
    assert_eq!(s.changes().iter().map(|c| c.message.as_str()).collect::<Vec<_>>(), ["Edit Cozy"]);
}

#[tokio::test]
async fn rebasing_keeps_what_github_didnt_touch() {
    let f = Fake::start();
    let gh = f.gh("good");
    let mut s = started(&gh, "four").await;
    s.stage(edit_project(&s, "cozy", |p| p.project.description = "Mine.".into()), "sam", vec![], vec![]).unwrap();
    s.stage(version_edit("glow", "2.0", "https://example.com/glow-2.0.jar", b"two", vec![]), "sam", vec![], vec![]).unwrap();
    // Someone else edits Glow's details (not staged here) and Cozy's (staged here).
    let mut o = Session::load(&gh, "sam/four", None).await.unwrap();
    o.save(&gh, edit_project(&o, "glow", |p| p.project.description = "Theirs.".into()), &o.head.clone(), "sam").await.unwrap();
    o.save(&gh, edit_project(&o, "cozy", |p| p.project.description = "Theirs too.".into()), &o.head.clone(), "sam").await.unwrap();
    assert_eq!(s.commit_all(&gh, &s.head.clone(), None).await.unwrap_err().to_string(), CHANGED);
    s.rebase(&gh).await.unwrap();
    assert_eq!(s.head, o.head);
    let c = s.changes();
    let cozy = c.iter().find(|c| c.project.as_deref() == Some("cozy")).unwrap();
    assert_eq!(cozy.conflict.as_ref().map(|c| (c.reason.as_str(), c.can_keep)), Some(("Changed on GitHub since you made this change.", true)));
    assert!(c.iter().find(|c| c.kind == "version").unwrap().conflict.is_none());
    let glow = s.draft.projects.iter().find(|p| p.id() == "glow").unwrap();
    assert_eq!((glow.project.project.description.as_str(), glow.versions.len()), ("Theirs.", 2), "their edit and my version");
    assert!(s.commit_all(&gh, &s.head.clone(), None).await.unwrap_err().to_string().contains("conflict"));
    // Keep mine.
    s.resolve(&cozy.id, true).unwrap();
    assert!(s.changes().iter().all(|c| c.conflict.is_none()));
    assert!(s.commit_all(&gh, &s.head.clone(), None).await.unwrap().saved);
    assert_eq!(f.json("sam/four", "projects/cozy.json")["description"], "Mine.");
    assert_eq!(f.json("sam/four", "projects/glow.json")["description"], "Theirs.");

    // A project deleted on GitHub: keeping the edit can't work, taking theirs drops it.
    s.stage(edit_project(&s, "cozy", |p| p.project.description = "Again.".into()), "sam", vec![], vec![]).unwrap();
    let mut o = Session::load(&gh, "sam/four", None).await.unwrap();
    o.save(&gh, Edit::DeleteProject { id: "cozy".into() }, &o.head.clone(), "sam").await.unwrap();
    s.rebase(&gh).await.unwrap();
    let id = s.ops[0].id.clone();
    assert_eq!(s.changes()[0].conflict.as_ref().map(|c| c.reason.as_str()), Some("Deleted on GitHub since you made this change."));
    s.resolve(&id, true).unwrap();
    let c = s.changes()[0].conflict.clone().unwrap();
    assert!(!c.can_keep && c.reason.contains("isn't in this source"), "{c:?}");
    s.resolve(&id, false).unwrap();
    assert!(s.ops.is_empty() && s.draft == s.base);
}

#[tokio::test]
async fn a_new_id_github_took_is_a_conflict() {
    let f = Fake::start();
    let gh = f.gh("good");
    let mut s = started(&gh, "five").await;
    s.stage(project_edit("Shine", "mod"), "sam", vec![], vec![]).unwrap();
    s.stage(version_edit("shine", "0.1", "https://example.com/shine.jar", b"shine", vec![]), "sam", vec![], vec![]).unwrap();
    let mut o = Session::load(&gh, "sam/five", None).await.unwrap();
    o.save(&gh, project_edit("Shine", "resourcepack"), &o.head.clone(), "sam").await.unwrap();
    s.rebase(&gh).await.unwrap();
    let c = s.changes();
    assert_eq!(c[0].conflict.as_ref().map(|c| (c.reason.as_str(), c.can_keep)), Some(("GitHub already has a project with the id “shine”.", false)));
    assert!(c[1].conflict.as_ref().is_some_and(|c| !c.can_keep), "its version waits on it");
    // Never renamed: GitHub's project is what the draft shows.
    assert_eq!(s.draft.projects.iter().filter(|p| p.id().starts_with("shine")).map(|p| p.project.project.project_type.as_str()).collect::<Vec<_>>(), ["resourcepack"]);
}

#[tokio::test]
async fn commits_that_would_add_errors_are_refused() {
    let f = Fake::start();
    let gh = f.gh("good");
    let mut s = started(&gh, "six").await;
    let dep = format::Dependency { project_id: Some("cozy".into()), dependency_type: "required".into(), ..Default::default() };
    assert!(s.stage(version_edit("glow", "2.0", "https://example.com/glow-2.0.jar", b"two", vec![dep]), "sam", vec![], vec![]).unwrap().staged);
    // Cozy is deleted on GitHub: the version now needs a project that isn't there.
    let mut o = Session::load(&gh, "sam/six", None).await.unwrap();
    o.save(&gh, Edit::DeleteProject { id: "cozy".into() }, &o.head.clone(), "sam").await.unwrap();
    s.rebase(&gh).await.unwrap();
    assert!(s.changes()[0].conflict.is_none());
    let head = s.head.clone();
    let c = s.commit_all(&gh, &head, None).await.unwrap();
    assert!(!c.saved && c.problems.iter().any(|p| p.message.contains("\"cozy\"")), "{c:?}");
    assert_eq!(s.head, head);
    assert_eq!(s.ops.len(), 1, "still there to fix");
}

#[test]
fn drafts_are_kept_on_disk_with_their_icons() {
    let dir = tempfile::tempdir().unwrap();
    let mut d = Draft { initialized: true, meta: meta("S"), projects: vec![] };
    apply(&mut d, project_edit("Glow", "mod"), "2026-12-10T00:00:00Z", "me", "me/s").unwrap();
    let base = d.clone();
    let Edit::Project { project, .. } = project_edit("Shine", "mod") else { unreachable!() };
    let mut ops = vec![];
    let op = |id: &str, edit: Edit| DraftOp { id: id.into(), at: "2026-12-11T00:00:00Z".into(), edit, icon: Default::default(), message: String::new(), assets: vec![id.into()], assets_to_delete: vec![], base: None };
    let mut shine = project.clone();
    shine.project.id = "shine".into();
    drafts::merge(&mut ops, op("a", Edit::Project { project: shine, is_new: true, icon: Box::new(IconChange::Set(png())) }));
    let mut glow = base.projects[0].project.clone();
    glow.project.description = "x".into();
    drafts::merge(&mut ops, op("b", Edit::Project { project: glow, is_new: false, icon: Box::new(IconChange::Remove) }));
    let file = DraftFile { repo: "Sam/Mods".into(), branch: "feature/new-icons".into(), files_repo: "sam/files".into(), base_head: "abc".into(), ops };
    drafts::save_draft(dir.path(), &file).unwrap();
    let path = drafts::draft_path(dir.path(), "sam/mods", "feature/new-icons");
    assert_eq!(path, dir.path().join("sam__mods").join("feature%2Fnew-icons.json"));
    assert!(dir.path().join("sam__mods/icons/a.png").exists());
    let back = drafts::load_draft(dir.path(), "SAM/mods", "feature/new-icons").unwrap();
    assert_eq!((back.files_repo.as_str(), back.base_head.as_str(), back.ops.len()), ("sam/files", "abc", 2));
    assert!(matches!(&back.ops[0].edit, Edit::Project { icon, is_new: true, .. } if **icon == IconChange::Set(png())));
    assert!(matches!(&back.ops[1].edit, Edit::Project { icon, .. } if **icon == IconChange::Remove));
    assert_eq!(drafts::replay(&base, &back.ops, "me/s").0, drafts::replay(&base, &file.ops, "me/s").0);
    assert_eq!(drafts::list_drafts(dir.path()), [drafts::DraftSummary { repo: "Sam/Mods".into(), branch: "feature/new-icons".into(), changes: 2 }]);
    // Fewer ops: the gone op's icon goes; none: the file goes.
    let mut less = back.clone();
    less.ops.remove(0);
    drafts::save_draft(dir.path(), &less).unwrap();
    assert!(!dir.path().join("sam__mods/icons/a.png").exists());
    less.ops.clear();
    drafts::save_draft(dir.path(), &less).unwrap();
    assert!(!path.exists() && drafts::load_draft(dir.path(), "sam/mods", "feature/new-icons").is_none());
    assert!(drafts::list_drafts(dir.path()).is_empty());
    // Branch names that differ only in case are different branches; a leading dot is encoded.
    assert_ne!(drafts::draft_path(dir.path(), "a/b", "Main"), drafts::draft_path(dir.path(), "a/b", "main"));
    assert_eq!(drafts::draft_path(dir.path(), "a/b", ".x").file_name().unwrap(), "%2Ex.json");
}

#[test]
fn commit_messages_list_every_change() {
    let m = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(drafts::commit_message(&m(&["Edit Glow"]), None), "Edit Glow");
    assert_eq!(drafts::commit_message(&m(&["Edit Glow"]), Some("  ")), "Edit Glow");
    assert_eq!(drafts::commit_message(&m(&["A", "B", "C"]), None), "A and 2 more\n\n- A\n- B\n- C");
    assert_eq!(drafts::commit_message(&m(&["A", "B"]), Some("Big update")), "Big update\n\n- A\n- B");
}

// ---------- preview in Browse ----------

/// Launcher types (which don't implement PartialEq) as JSON.
fn js<T: Serialize>(v: &T) -> Value { serde_json::to_value(v).unwrap() }

#[tokio::test]
async fn the_preview_is_what_the_launcher_shows() {
    use crate::content::custom::snapshot::Snapshot;
    use crate::content::{Kind, SearchQuery, Source};
    let f = Fake::start();
    let gh = f.gh("good");
    let mut s = started(&gh, "seven").await;
    let r = s.save(&gh, edit_project(&s, "glow", |p| {
        p.project.body = "# Glow\n\nOres that **glow**.".into();
        p.project.source_url = Some("https://example.com/glow".into());
        p.project.categories = vec!["decoration".into()];
    }), &s.head.clone(), "sam").await.unwrap();
    assert!(r.saved);
    let Edit::Project { project, .. } = edit_project(&s, "cozy", |_| {}) else { unreachable!() };
    s.save(&gh, Edit::Project { project, is_new: false, icon: Box::new(IconChange::Set(png())) }, &s.head.clone(), "sam").await.unwrap();

    let url = format!("{}/sam/seven", f.base);
    let loc = Location::parse(&url, None, Some(HostKind::Github)).unwrap();
    let launcher = Snapshot::refresh(&Http::new(), &loc, None, "Src", None).await.unwrap();
    let tool = snapshot_of(&s.draft);
    let src = Source::Custom("preview".into());
    for id in ["glow", "cozy"] {
        assert_eq!(js(&launcher.project_page(&src, "Src", id).unwrap()), js(&tool.project_page(&src, "Src", id).unwrap()));
        assert_eq!(js(&launcher.versions(&src, "p", id, None, Kind::Mod).unwrap()), js(&tool.versions(&src, "p", id, None, Kind::Mod).unwrap()));
    }
    let q = SearchQuery::new("", Kind::Mod);
    assert_eq!(js(&launcher.search(&src, "p", &q).0), js(&tool.search(&src, "p", &q).0));
    assert_eq!(launcher.problems, tool.problems);
    assert!(tool.project_page(&src, "Src", "glow").unwrap().body.contains("**glow**"));
    assert!(tool.project_page(&src, "Src", "cozy").unwrap().icon.unwrap().starts_with("data:image/png;base64,"));

    // Staged changes show at once, through the launcher's own search.
    s.stage(project_edit("Shine", "mod"), "sam", vec![], vec![]).unwrap();
    let c = crate::content::Content::with_snapshot(Http::new(), "preview", "Src", "mint", "https://github.com/sam/seven", snapshot_of(&s.draft));
    let found = c.search(&SearchQuery::new("shine", Kind::Mod)).await;
    assert_eq!(found.hits.iter().map(|h| (h.source.key(), h.id.clone())).collect::<Vec<_>>(), [("custom:preview".to_string(), "shine".to_string())]);
}
