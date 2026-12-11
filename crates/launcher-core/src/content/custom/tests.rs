//! Custom sources against a local HTTP server: a source folder, a private
//! "GitHub" (API paths under /api/v3, release assets that redirect to another
//! host), installs, updates, identification, modpacks, export and import.

use super::*;
use crate::content::export::{Choice, ExportSelection};
use crate::content::modpack::{self, PendingList};
use crate::content::{Kind, Manifest, SearchQuery, Source};
use crate::instance::{Instance, Loader, LoaderKind};
use crate::paths::Paths;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

// ---------- a tiny HTTP server ----------

#[derive(Clone, Default)]
struct Route {
    body: Vec<u8>,
    /// Answer 401 unless `Authorization` is exactly this.
    auth: Option<String>,
    /// Answer 302 to this URL.
    redirect: Option<String>,
    etag: Option<String>,
}

fn route(body: impl Into<Vec<u8>>) -> Route { Route { body: body.into(), ..Default::default() } }

/// A request seen: (path with query, Authorization, Accept).
type Seen = Arc<Mutex<Vec<(String, Option<String>, Option<String>)>>>;

struct Server { base: String, routes: Arc<Mutex<HashMap<String, Route>>>, seen: Seen }

impl Server {
    /// `host` is "127.0.0.1" or "localhost" (two names, so two hosts for token scoping).
    fn start(host: &str) -> Server {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let routes: Arc<Mutex<HashMap<String, Route>>> = Default::default();
        let seen: Seen = Default::default();
        let (r, s) = (routes.clone(), seen.clone());
        std::thread::spawn(move || {
            for conn in l.incoming() {
                let Ok(mut conn) = conn else { continue };
                let mut buf = vec![];
                let mut chunk = [0u8; 4096];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    match conn.read(&mut chunk) { Ok(0) | Err(_) => break, Ok(n) => buf.extend_from_slice(&chunk[..n]) }
                }
                let req = String::from_utf8_lossy(&buf).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let header = |name: &str| req.lines().find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.trim().eq_ignore_ascii_case(name).then(|| v.trim().to_string())
                });
                let (auth, accept, inm) = (header("authorization"), header("accept"), header("if-none-match"));
                s.lock().unwrap().push((path.clone(), auth.clone(), accept));
                let found = { let m = r.lock().unwrap(); m.get(&path).or_else(|| m.get(path.split('?').next().unwrap())).cloned() };
                let reply = |conn: &mut std::net::TcpStream, status: &str, extra: &str, body: &[u8]| {
                    let _ = write!(conn, "HTTP/1.1 {status}\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n", body.len());
                    let _ = conn.write_all(body);
                };
                match found {
                    None => reply(&mut conn, "404 Not Found", "", b"{}"),
                    Some(rt) if rt.auth.is_some() && auth != rt.auth => reply(&mut conn, "401 Unauthorized", "", b"{}"),
                    Some(Route { redirect: Some(to), .. }) => reply(&mut conn, "302 Found", &format!("Location: {to}\r\n"), b""),
                    Some(rt) if rt.etag.is_some() && inm == rt.etag => reply(&mut conn, "304 Not Modified", "", b""),
                    Some(rt) => {
                        let etag = rt.etag.as_ref().map(|e| format!("ETag: {e}\r\n")).unwrap_or_default();
                        reply(&mut conn, "200 OK", &etag, &rt.body)
                    }
                }
            }
        });
        Server { base: format!("http://{host}:{port}"), routes, seen }
    }
    fn put(&self, path: &str, r: Route) { self.routes.lock().unwrap().insert(path.to_string(), r); }
    fn json(&self, path: &str, v: serde_json::Value) { self.put(path, route(serde_json::to_vec(&v).unwrap())); }
    fn requests(&self, path_start: &str) -> Vec<(String, Option<String>, Option<String>)> {
        self.seen.lock().unwrap().iter().filter(|(p, ..)| p.starts_with(path_start)).cloned().collect()
    }
}

fn sha1(b: &[u8]) -> String { crate::skins::sha1_hex(b) }
fn sha512(b: &[u8]) -> String { use sha2::Digest as _; hex::encode(sha2::Sha512::digest(b)) }

#[allow(clippy::too_many_arguments)]
fn version(project: &str, id: &str, number: &str, date: &str, mc: &[&str], loaders: &[&str], url: &str, filename: &str, body: &[u8], deps: serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "id": id, "project_id": project, "name": number, "version_number": number, "version_type": "release", "date_published": date,
        "game_versions": mc, "loaders": loaders, "dependencies": deps,
        "files": [{ "url": url, "filename": filename, "primary": true, "size": body.len(), "hashes": { "sha1": sha1(body), "sha512": sha512(body) } }],
    })
}

fn hit(id: &str, title: &str, ptype: &str, stamp: &str) -> serde_json::Value {
    serde_json::json!({ "project_id": id, "slug": id, "title": title, "description": format!("{title} does things"), "author": "friend",
        "project_type": ptype, "downloads": 5, "date_modified": stamp })
}

fn project(id: &str, title: &str, ptype: &str, loaders: &[&str]) -> serde_json::Value {
    serde_json::json!({ "id": id, "slug": id, "title": title, "description": format!("{title} does things"), "project_type": ptype,
        "loaders": loaders, "game_versions": ["1.21.4"], "author": "friend" })
}

/// A source folder at `<base><root>` with a mod that needs a library, a resource pack, and files under /files.
fn plain_source(s: &Server, root: &str, name: &str) {
    let b = &s.base;
    s.json(&format!("{root}/source.json"), serde_json::json!({ "format": 1, "name": name, "description": "Mods from friends", "color": "lavender" }));
    s.json(&format!("{root}/index.json"), serde_json::json!({ "format": 1, "projects": [
        hit("glow", "Glow Mod", "mod", "1"), hit("glowlib", "Glow Lib", "mod", "1"), hit("cozy", "Cozy Pack", "resourcepack", "1"),
    ]}));
    s.json(&format!("{root}/projects/glow.json"), project("glow", "Glow Mod", "mod", &["fabric"]));
    s.json(&format!("{root}/projects/glow/versions.json"), serde_json::json!([
        version("glow", "glow-1", "1.0", "2025-01-01T00:00:00Z", &["1.21.4"], &["fabric"], &format!("{b}/files/glow-1.jar"), "glow-1.jar", b"glow one",
            serde_json::json!([{ "project_id": "glowlib", "dependency_type": "required" }])),
        version("glow", "glow-forge", "1.0-forge", "2025-02-01T00:00:00Z", &["1.21.4"], &["forge"], &format!("{b}/files/glow-forge.jar"), "glow-forge.jar", b"forge", serde_json::json!([])),
    ]));
    s.json(&format!("{root}/projects/glowlib.json"), project("glowlib", "Glow Lib", "mod", &["fabric"]));
    s.json(&format!("{root}/projects/glowlib/versions.json"), serde_json::json!([
        version("glowlib", "lib-1", "0.1", "2025-01-01T00:00:00Z", &["1.21.4"], &["fabric"], &format!("{b}/files/glowlib.jar"), "glowlib.jar", b"lib", serde_json::json!([])),
    ]));
    s.json(&format!("{root}/projects/cozy.json"), project("cozy", "Cozy Pack", "resourcepack", &["minecraft"]));
    s.json(&format!("{root}/projects/cozy/versions.json"), serde_json::json!([
        version("cozy", "cozy-1", "1", "2025-01-01T00:00:00Z", &["1.21.4"], &["minecraft"], &format!("{b}/files/cozy.zip"), "cozy.zip", b"cozy zip", serde_json::json!([])),
    ]));
    s.put("/files/glow-1.jar", route(&b"glow one"[..]));
    s.put("/files/glow-forge.jar", route(&b"forge"[..]));
    s.put("/files/glowlib.jar", route(&b"lib"[..]));
    s.put("/files/cozy.zip", route(&b"cozy zip"[..]));
}

fn config(id: &str, name: &str, url: &str, host: Option<HostKind>) -> SourceConfig {
    SourceConfig { id: id.into(), name: name.into(), color: "lavender".into(), enabled: true, url: Some(url.into()), git_ref: None, host, renamed: false, recolored: false }
}

/// `custom` first, Modrinth and CurseForge turned off (no network in tests).
fn content(custom: Vec<SourceConfig>, keys: &[(&str, &str)]) -> Content {
    let mut list = custom;
    list.extend(builtins().into_iter().map(|mut b| { b.enabled = false; b }));
    Content::configured(Http::new(), &list, &keys.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(), None)
}

fn fabric_instance(paths: &Paths) -> Instance {
    let inst = Instance::new(paths, "Friends", "1.21.4", Loader { kind: LoaderKind::Fabric, version: Some("0.16.14".into()) });
    inst.save(paths).unwrap();
    inst
}

fn q(kind: Kind, text: &str) -> SearchQuery {
    SearchQuery { text: text.into(), kind, minecraft: Some("1.21.4".into()), loader: Some(LoaderKind::Fabric), offset: 0, limit: 20, sort: None, sources: None, categories: Default::default(), platform: Default::default() }
}

// ---------- tests ----------

#[tokio::test]
async fn a_custom_source_works_like_the_sites() {
    let s = Server::start("127.0.0.1");
    plain_source(&s, "/src", "Friends' Mods");
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::new(dir.path());
    let c = content(vec![config("friends", "Friends' Mods", &format!("{}/src", s.base), None)], &[]);
    let friends = Source::Custom("friends".into());

    // Search: only what fits, from the cached files.
    let r = c.search(&q(Kind::Mod, "glow")).await;
    assert!(r.notices.is_empty(), "{:?}", r.notices);
    let titles: Vec<&str> = r.hits.iter().map(|h| h.title.as_str()).collect();
    assert_eq!(titles, ["Glow Mod", "Glow Lib"]);
    assert_eq!(r.hits[0].source, friends);
    assert_eq!(c.search(&q(Kind::ResourcePack, "")).await.hits.len(), 1);
    assert!(c.search(&SearchQuery { minecraft: Some("1.20.1".into()), ..q(Kind::Mod, "") }).await.hits.is_empty());

    // Versions for the instance: the Forge build is left out.
    let inst = fabric_instance(&paths);
    let v = c.versions(&friends, "glow", Some(&inst), Kind::Mod).await.unwrap();
    assert_eq!(v.iter().map(|f| f.version_id.as_str()).collect::<Vec<_>>(), ["glow-1"]);
    assert_eq!(v[0].required_deps, ["glowlib"]);

    // Install with its dependency, verified by hash.
    c.install(&paths, &inst, &friends, "glow", "Glow Mod", Kind::Mod).await.unwrap();
    let m = Manifest::load(&paths, &inst);
    let mut got: Vec<(&str, bool)> = m.items.iter().map(|i| (i.path.as_str(), i.dependency)).collect();
    got.sort();
    assert_eq!(got, [("mods/glow-1.jar", false), ("mods/glowlib.jar", true)]);
    assert!(m.items.iter().all(|i| i.source == friends));
    assert_eq!(std::fs::read(inst.game_dir(&paths).join("mods/glow-1.jar")).unwrap(), b"glow one");
    assert_eq!(m.dependents("mods/glowlib.jar").len(), 1);

    // A file the person added is recognised by its hash.
    std::fs::create_dir_all(inst.game_dir(&paths).join("resourcepacks")).unwrap();
    std::fs::write(inst.game_dir(&paths).join("resourcepacks/renamed.zip"), b"cozy zip").unwrap();
    let found = c.identify_local(&paths, &inst, false).await.unwrap();
    assert_eq!(found.items.len(), 1);
    assert_eq!((found.items[0].source.clone(), found.items[0].project_id.as_str(), found.items[0].kind), (friends.clone(), "cozy", Kind::ResourcePack));

    // A new version shows up as an update once the source changes (new Content: no memory of the old copy).
    s.json("/src/index.json", serde_json::json!({ "format": 1, "projects": [
        hit("glow", "Glow Mod", "mod", "2"), hit("glowlib", "Glow Lib", "mod", "1"), hit("cozy", "Cozy Pack", "resourcepack", "1"),
    ]}));
    s.json("/src/projects/glow/versions.json", serde_json::json!([
        version("glow", "glow-2", "2.0", "2025-03-01T00:00:00Z", &["1.21.4"], &["fabric"], &format!("{}/files/glow-2.jar", s.base), "glow-2.jar", b"glow two",
            serde_json::json!([{ "project_id": "glowlib", "dependency_type": "required" }])),
        version("glow", "glow-1", "1.0", "2025-01-01T00:00:00Z", &["1.21.4"], &["fabric"], &format!("{}/files/glow-1.jar", s.base), "glow-1.jar", b"glow one",
            serde_json::json!([{ "project_id": "glowlib", "dependency_type": "required" }])),
    ]));
    s.put("/files/glow-2.jar", route(&b"glow two"[..]));
    let c = content(vec![config("friends", "Friends' Mods", &format!("{}/src", s.base), None)], &[]);
    let u = c.check_updates(&paths, &inst).await;
    assert_eq!(u.updates.iter().map(|u| (u.project_id.as_str(), u.latest.as_str())).collect::<Vec<_>>(), [("glow", "2.0")]);
    c.update(&paths, &inst, Some((&friends, "glow"))).await.unwrap();
    assert!(inst.game_dir(&paths).join("mods/glow-2.jar").exists() && !inst.game_dir(&paths).join("mods/glow-1.jar").exists());

    // A broken checksum fails the install and changes nothing.
    s.put("/files/glow-2.jar", route(&b"tampered"[..]));
    std::fs::remove_file(inst.game_dir(&paths).join("mods/glow-2.jar")).unwrap();
    Manifest::forget_source(&paths, &inst, &friends).unwrap();
    assert!(c.install(&paths, &inst, &friends, "glow", "Glow Mod", Kind::Mod).await.is_err());
    assert!(!inst.game_dir(&paths).join("mods/glow-2.jar").exists());
}

#[tokio::test]
async fn refresh_uses_etags_and_only_rereads_changed_projects() {
    let s = Server::start("127.0.0.1");
    plain_source(&s, "/src", "Friends' Mods");
    let mut ix = s.routes.lock().unwrap()["/src/index.json"].clone();
    ix.etag = Some("\"v1\"".into());
    s.put("/src/index.json", ix);
    let loc = Location::parse(&format!("{}/src", s.base), None, None).unwrap();
    let http = Http::new();
    let first = Snapshot::refresh(&http, &loc, None, "Friends", None).await.unwrap();
    assert_eq!(first.projects.len(), 3);
    assert!(first.problems.iter().all(|p| !p.is_error()), "{:?}", first.problems);
    let before = s.requests("/src/projects/").len();
    // Unchanged index (304): no project is read again.
    let second = Snapshot::refresh(&http, &loc, None, "Friends", Some(&first)).await.unwrap();
    assert_eq!(second.projects.len(), 3);
    assert_eq!(s.requests("/src/projects/").len(), before);
    // One project's stamp changes: only that one is read.
    s.json("/src/index.json", serde_json::json!({ "format": 1, "projects": [
        hit("glow", "Glow Mod", "mod", "2"), hit("glowlib", "Glow Lib", "mod", "1"), hit("cozy", "Cozy Pack", "resourcepack", "1"),
    ]}));
    Snapshot::refresh(&http, &loc, None, "Friends", Some(&second)).await.unwrap();
    let reread: Vec<String> = s.requests("/src/projects/").into_iter().skip(before).map(|r| r.0).collect();
    assert_eq!(reread.len(), 2, "{reread:?}");
    assert!(reread.iter().all(|p| p.contains("/glow.json") || p.contains("/glow/versions.json")));
}

#[tokio::test]
async fn private_github_source_and_release_assets() {
    // "GitHub" at 127.0.0.1 (API under /api/v3, like GitHub Enterprise); release assets redirect to "localhost" (another host).
    let gh = Server::start("127.0.0.1");
    let cdn = Server::start("localhost");
    let token = "ghp_test_token";
    let bearer = Some(format!("Bearer {token}"));
    let api = format!("{}/api/v3/repos/me/friends", gh.base);
    let tag = "12-10-2026-update";
    let jar = b"private glow".to_vec();
    let release_url = format!("{}/me/friends/releases/download/{tag}/glow.jar", gh.base);
    let private = |body: Vec<u8>| Route { body, auth: bearer.clone(), ..Default::default() };
    let j = |v: serde_json::Value| serde_json::to_vec(&v).unwrap();
    gh.put("/api/v3/repos/me/friends/contents/source.json", private(j(serde_json::json!({ "format": 1, "name": "Friends' Mods" }))));
    gh.put("/api/v3/repos/me/friends/contents/index.json", private(j(serde_json::json!({ "format": 1, "projects": [hit("glow", "Glow Mod", "mod", "1")] }))));
    gh.put("/api/v3/repos/me/friends/contents/projects/glow.json", private(j(project("glow", "Glow Mod", "mod", &["fabric"]))));
    gh.put("/api/v3/repos/me/friends/contents/projects/glow/versions.json", private(j(serde_json::json!([
        version("glow", "g1", "1.0", "2025-01-01T00:00:00Z", &["1.21.4"], &["fabric"], &release_url, "glow.jar", &jar, serde_json::json!([])),
    ]))));
    gh.put(&format!("/api/v3/repos/me/friends/releases/tags/{tag}"), private(j(serde_json::json!({ "tag_name": tag, "assets": [
        { "id": 7, "name": "glow.jar", "url": format!("{api}/releases/assets/7"), "browser_download_url": release_url },
    ]}))));
    gh.put("/api/v3/repos/me/friends/releases/assets/7", Route { auth: bearer.clone(), redirect: Some(format!("{}/signed/glow.jar?sig=1", cdn.base)), ..Default::default() });
    cdn.put("/signed/glow.jar", route(jar.clone()));

    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::new(dir.path());
    let inst = fabric_instance(&paths);
    let cfg = config("friends", "Friends' Mods", &format!("{}/me/friends", gh.base), Some(HostKind::Github));

    // Without a key: a clear sentence, not a crash.
    let no_key = content(vec![cfg.clone()], &[]);
    let e = no_key.search(&q(Kind::Mod, "")).await;
    assert!(e.hits.is_empty());
    assert!(e.notices[0].contains("wasn't found") || e.notices[0].contains("API key"), "{:?}", e.notices);

    let c = content(vec![cfg], &[("friends", token)]);
    let r = c.search(&q(Kind::Mod, "glow")).await;
    assert_eq!(r.hits.len(), 1, "{:?}", r.notices);
    c.install(&paths, &inst, &Source::Custom("friends".into()), "glow", "Glow Mod", Kind::Mod).await.unwrap();
    assert_eq!(std::fs::read(inst.game_dir(&paths).join("mods/glow.jar")).unwrap(), jar);

    // Repository files were read through the contents API, raw, with the token.
    let reads = gh.requests("/api/v3/repos/me/friends/contents/");
    assert!(!reads.is_empty() && reads.iter().all(|(_, a, accept)| a == &bearer && accept.as_deref() == Some("application/vnd.github.raw")));
    // The asset went through the API with the token, as a binary download...
    let asset = gh.requests("/api/v3/repos/me/friends/releases/assets/7");
    assert_eq!(asset.len(), 1);
    assert_eq!((asset[0].1.as_ref(), asset[0].2.as_deref()), (bearer.as_ref(), Some("application/octet-stream")));
    // ...and the signed download on the other host never saw it.
    let signed = cdn.requests("/signed/");
    assert_eq!(signed.len(), 1);
    assert_eq!(signed[0].1, None, "the token must not follow the redirect to another host");
    // Nor does a plain link on another host get it.
    let (u, h) = c.authorize(&format!("{}/other.jar", cdn.base), Some(&Source::Custom("friends".into()))).await.unwrap();
    assert!(h.is_empty() && u.ends_with("/other.jar"));
}

#[tokio::test]
async fn priority_decides_which_source_identifies_a_file() {
    let s = Server::start("127.0.0.1");
    plain_source(&s, "/a", "Source A");
    plain_source(&s, "/b", "Source B");
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::new(dir.path());
    let inst = fabric_instance(&paths);
    std::fs::create_dir_all(inst.game_dir(&paths).join("mods")).unwrap();
    std::fs::write(inst.game_dir(&paths).join("mods/x.jar"), b"lib").unwrap();
    let (a, b) = (config("a", "Source A", &format!("{}/a", s.base), None), config("b", "Source B", &format!("{}/b", s.base), None));
    let c = content(vec![b.clone(), a.clone()], &[]);
    let found = c.identify_local(&paths, &inst, true).await.unwrap();
    assert_eq!(found.items[0].source, Source::Custom("b".into()));
    Manifest::forget_source(&paths, &inst, &Source::Custom("b".into())).unwrap();
    let c = content(vec![a, b], &[]);
    let found = c.identify_local(&paths, &inst, true).await.unwrap();
    assert_eq!(found.items[0].source, Source::Custom("a".into()));
    // Search shows the same project from both, grouped, the higher-priority source first.
    let r = c.search(&q(Kind::Mod, "Glow Lib")).await;
    assert_eq!(r.hits.len(), 1);
    assert_eq!((r.hits[0].source.clone(), r.hits[0].others[0].source.clone()), (Source::Custom("a".into()), Source::Custom("b".into())));
    assert_eq!(r.hits[0].downloads, 10);
}

#[tokio::test]
async fn validation_reports_problems() {
    let s = Server::start("127.0.0.1");
    plain_source(&s, "/src", "Friends' Mods");
    // A version with a relative file URL and a bad hash: that project is left out and reported.
    s.json("/src/projects/cozy/versions.json", serde_json::json!([{ "id": "c", "project_id": "cozy", "version_number": "1",
        "files": [{ "url": "files/cozy.zip", "filename": "cozy.zip", "hashes": { "sha1": "nope" } }] }]));
    let (loc, snap) = probe(&Http::new(), &format!("{}/src", s.base), None, None, None).await.unwrap();
    assert_eq!(loc.kind, HostKind::Plain);
    assert_eq!(snap.meta.name, "Friends' Mods");
    assert_eq!(snap.projects.len(), 2);
    let errors: Vec<String> = snap.problems.iter().filter(|p| p.is_error()).map(|p| p.to_string()).collect();
    assert!(errors.iter().any(|e| e.contains("projects/cozy/versions.json") && e.contains("absolute https")), "{errors:?}");
    assert!(errors.iter().any(|e| e.contains("40 hex")), "{errors:?}");
    // No source.json at all: an error sentence.
    let e = probe(&Http::new(), &format!("{}/nothing", s.base), None, None, None).await.unwrap_err().to_string();
    assert!(e.contains("source.json wasn't found"), "{e}");
}

#[tokio::test]
async fn custom_modpacks_install_and_update_by_diff() {
    let s = Server::start("127.0.0.1");
    plain_source(&s, "/src", "Friends' Mods");
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::new(dir.path().join("data"));
    // Two pack versions: v2 drops the library and adds the resource pack.
    let make = |name: &str, files: &[(&str, &str, &[u8])]| -> Vec<u8> {
        use crate::content::export::{write_mrpack, PackFile, PackIndex};
        let index = PackIndex { format_version: 1, game: "minecraft".into(), version_id: name.into(), name: "Friends Pack".into(),
            files: files.iter().map(|(p, u, b)| PackFile { path: p.to_string(), hashes: HashMap::from([("sha1".into(), sha1(b))]), env: HashMap::new(),
                downloads: vec![format!("{}/files/{u}", s.base)], file_size: b.len() as u64 }).collect(),
            dependencies: HashMap::from([("minecraft".into(), "1.21.4".into()), ("fabric-loader".into(), "0.16.14".into())]) };
        let out = dir.path().join(format!("{name}.mrpack"));
        write_mrpack(&out, &index, dir.path(), &[], &[]).unwrap();
        std::fs::read(out).unwrap()
    };
    let v1 = make("1", &[("mods/glow-1.jar", "glow-1.jar", b"glow one"), ("mods/glowlib.jar", "glowlib.jar", b"lib")]);
    let v2 = make("2", &[("mods/glow-1.jar", "glow-1.jar", b"glow one"), ("resourcepacks/cozy.zip", "cozy.zip", b"cozy zip")]);
    s.put("/files/pack-1.mrpack", route(v1.clone()));
    s.put("/files/pack-2.mrpack", route(v2.clone()));
    let pack_versions = |both: bool| {
        let mut v = vec![version("pack", "p1", "1.0", "2025-01-01T00:00:00Z", &["1.21.4"], &["fabric"], &format!("{}/files/pack-1.mrpack", s.base), "pack-1.mrpack", &v1, serde_json::json!([]))];
        if both { v.insert(0, version("pack", "p2", "2.0", "2025-02-01T00:00:00Z", &["1.21.4"], &["fabric"], &format!("{}/files/pack-2.mrpack", s.base), "pack-2.mrpack", &v2, serde_json::json!([]))); }
        serde_json::Value::Array(v)
    };
    let index = |stamp: &str| serde_json::json!({ "format": 1, "projects": [
        hit("glow", "Glow Mod", "mod", "1"), hit("glowlib", "Glow Lib", "mod", "1"), hit("cozy", "Cozy Pack", "resourcepack", "1"), hit("pack", "Friends Pack", "modpack", stamp),
    ]});
    s.json("/src/index.json", index("1"));
    s.json("/src/projects/pack.json", project("pack", "Friends Pack", "modpack", &["fabric"]));
    s.json("/src/projects/pack/versions.json", pack_versions(false));
    let cfg = config("friends", "Friends' Mods", &format!("{}/src", s.base), None);
    let friends = Source::Custom("friends".into());

    let c = content(vec![cfg.clone()], &[]);
    assert_eq!(c.search(&SearchQuery { loader: None, ..q(Kind::Modpack, "") }).await.hits.len(), 1);
    let inst = modpack::install_from(&c, &paths, &friends, "pack").await.unwrap().instance;
    assert_eq!(inst.source.as_deref(), Some("custom:friends:pack:p1"));
    assert_eq!(modpack::parse_source("custom:friends:pack:p1"), Some((friends.clone(), "pack".into(), Some("p1".into()))));
    // The pack's files are tied to the custom source's projects.
    let m = Manifest::load(&paths, &inst);
    assert!(m.items.iter().all(|i| i.source == friends && !i.project_id.is_empty()), "{:?}", m.items);
    // The person adds their own file; then the pack updates.
    std::fs::write(inst.game_dir(&paths).join("mods/mine.jar"), b"mine").unwrap();
    s.json("/src/index.json", index("2"));
    s.json("/src/projects/pack/versions.json", pack_versions(true));
    let c = content(vec![cfg], &[]);
    let st = modpack::pack_status(&c, &paths, &inst).await.unwrap().unwrap();
    assert_eq!((st.title.as_str(), st.latest.as_ref().map(|l| l.version_name.as_str())), ("Friends Pack", Some("2.0")));
    let before = s.requests("/files/glow-1.jar").len();
    let r = modpack::update_pack(&c, &paths, &inst, None).await.unwrap();
    assert_eq!((r.changed, r.removed.clone()), (1, vec!["glowlib.jar".to_string()]));
    assert_eq!(s.requests("/files/glow-1.jar").len(), before, "an unchanged file isn't downloaded again");
    let game = inst.game_dir(&paths);
    assert!(game.join("resourcepacks/cozy.zip").exists() && !game.join("mods/glowlib.jar").exists() && game.join("mods/mine.jar").exists());
}

#[tokio::test]
async fn another_version_of_a_pack_file_goes_beside_it() {
    let s = Server::start("127.0.0.1");
    plain_source(&s, "/src", "Friends' Mods");
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::new(dir.path().join("data"));
    let b = s.base.clone();
    // Glow has 1.0 (the pack's), 2.0 (the person's pick) and later 3.0 (the pack's next version).
    let glow = |with3: bool| {
        let mut v = vec![
            version("glow", "glow-2", "2.0", "2025-02-01T00:00:00Z", &["1.21.4"], &["fabric"], &format!("{b}/files/glow-2.jar"), "glow-2.jar", b"glow two", serde_json::json!([])),
            version("glow", "glow-1", "1.0", "2025-01-01T00:00:00Z", &["1.21.4"], &["fabric"], &format!("{b}/files/glow-1.jar"), "glow-1.jar", b"glow one", serde_json::json!([])),
        ];
        if with3 { v.insert(0, version("glow", "glow-3", "3.0", "2025-03-01T00:00:00Z", &["1.21.4"], &["fabric"], &format!("{b}/files/glow-3.jar"), "glow-3.jar", b"glow three", serde_json::json!([]))); }
        serde_json::Value::Array(v)
    };
    s.json("/src/projects/glow/versions.json", glow(false));
    s.put("/files/glow-2.jar", route(&b"glow two"[..]));
    s.put("/files/glow-3.jar", route(&b"glow three"[..]));
    let make = |name: &str, files: &[(&str, &str, &[u8])]| -> Vec<u8> {
        use crate::content::export::{write_mrpack, PackFile, PackIndex};
        let index = PackIndex { format_version: 1, game: "minecraft".into(), version_id: name.into(), name: "Friends Pack".into(),
            files: files.iter().map(|(p, u, b)| PackFile { path: p.to_string(), hashes: HashMap::from([("sha1".into(), sha1(b))]), env: HashMap::new(),
                downloads: vec![format!("{}/files/{u}", s.base)], file_size: b.len() as u64 }).collect(),
            dependencies: HashMap::from([("minecraft".into(), "1.21.4".into()), ("fabric-loader".into(), "0.16.14".into())]) };
        let out = dir.path().join(format!("{name}.mrpack"));
        write_mrpack(&out, &index, dir.path(), &[], &[]).unwrap();
        std::fs::read(out).unwrap()
    };
    let v1 = make("1", &[("mods/glow-1.jar", "glow-1.jar", b"glow one"), ("mods/glowlib.jar", "glowlib.jar", b"lib")]);
    let v2 = make("2", &[("mods/glow-3.jar", "glow-3.jar", b"glow three"), ("mods/glowlib.jar", "glowlib.jar", b"lib")]);
    s.put("/files/pack-1.mrpack", route(v1.clone()));
    s.put("/files/pack-2.mrpack", route(v2.clone()));
    let pack_versions = |both: bool| {
        let mut v = vec![version("pack", "p1", "1.0", "2025-01-01T00:00:00Z", &["1.21.4"], &["fabric"], &format!("{}/files/pack-1.mrpack", s.base), "pack-1.mrpack", &v1, serde_json::json!([]))];
        if both { v.insert(0, version("pack", "p2", "2.0", "2025-03-02T00:00:00Z", &["1.21.4"], &["fabric"], &format!("{}/files/pack-2.mrpack", s.base), "pack-2.mrpack", &v2, serde_json::json!([]))); }
        serde_json::Value::Array(v)
    };
    let index = |stamp: &str| serde_json::json!({ "format": 1, "projects": [
        hit("glow", "Glow Mod", "mod", stamp), hit("glowlib", "Glow Lib", "mod", "1"), hit("cozy", "Cozy Pack", "resourcepack", "1"), hit("pack", "Friends Pack", "modpack", stamp),
    ]});
    s.json("/src/index.json", index("1"));
    s.json("/src/projects/pack.json", project("pack", "Friends Pack", "modpack", &["fabric"]));
    s.json("/src/projects/pack/versions.json", pack_versions(false));
    let cfg = config("friends", "Friends' Mods", &format!("{}/src", s.base), None);
    let friends = Source::Custom("friends".into());
    let c = content(vec![cfg.clone()], &[]);
    let inst = modpack::install_from(&c, &paths, &friends, "pack").await.unwrap().instance;
    let game = inst.game_dir(&paths);
    let pack = || modpack::pack_content_paths(&paths, &inst);
    assert_eq!(pack(), ["mods/glow-1.jar", "mods/glowlib.jar"]);

    // The pack's own files never show updates (Glow 2.0 is out).
    assert!(c.check_updates(&paths, &inst).await.updates.is_empty());
    // They can't be removed, only disabled.
    assert!(modpack::check_removable(&paths, &inst, &["mods/glow-1.jar".into()]).is_err());
    assert!(c.remove(&paths, &inst, &friends, "glow").is_err());
    assert!(game.join("mods/glow-1.jar").exists());

    // Picking 2.0 keeps the pack's 1.0 (disabled) and makes 2.0 the person's own.
    c.install_version(&paths, &inst, &friends, "glow", "Glow Mod", Kind::Mod, Some("glow-2"), &[]).await.unwrap();
    assert!(game.join("mods/glow-1.jar.disabled").exists() && game.join("mods/glow-2.jar").exists() && !game.join("mods/glow-1.jar").exists());
    let m = Manifest::load(&paths, &inst);
    let glows: Vec<(&str, bool)> = m.items.iter().filter(|i| i.project_id == "glow").map(|i| (i.path.as_str(), i.over_pack)).collect();
    assert_eq!(glows.len(), 2);
    assert!(glows.contains(&("mods/glow-1.jar.disabled", false)) && glows.contains(&("mods/glow-2.jar", true)));
    assert_eq!(pack(), ["mods/glow-1.jar.disabled", "mods/glowlib.jar"]);
    // The same version as the pack's is refused (turn the pack's back on instead).
    assert!(c.install_version(&paths, &inst, &friends, "glow", "Glow Mod", Kind::Mod, Some("glow-1"), &[]).await.is_err());

    // The pack updates: its Glow moves to 3.0 but stays off; the person's 2.0 is untouched.
    s.json("/src/index.json", index("2"));
    s.json("/src/projects/glow/versions.json", glow(true));
    s.json("/src/projects/pack/versions.json", pack_versions(true));
    let c = content(vec![cfg.clone()], &[]);
    // Their own copy gets updates like any of their content.
    let u = c.check_updates(&paths, &inst).await;
    assert_eq!(u.updates.iter().map(|u| (u.project_id.as_str(), u.latest.as_str())).collect::<Vec<_>>(), [("glow", "3.0")]);
    let r = modpack::update_pack(&c, &paths, &inst, None).await.unwrap();
    assert_eq!(r.removed, ["glow-1.jar.disabled"]);
    let inst = r.instance;
    assert!(game.join("mods/glow-3.jar.disabled").exists() && !game.join("mods/glow-3.jar").exists());
    assert_eq!(std::fs::read(game.join("mods/glow-2.jar")).unwrap(), b"glow two");
    let m = Manifest::load(&paths, &inst);
    assert!(m.items.iter().any(|i| i.path == "mods/glow-2.jar" && i.over_pack));
    assert_eq!(modpack::pack_content_paths(&paths, &inst), ["mods/glow-3.jar.disabled", "mods/glowlib.jar"]);

    // Removing their copy leaves the pack's to turn back on.
    c.remove(&paths, &inst, &friends, "glow").unwrap();
    assert!(!game.join("mods/glow-2.jar").exists());
    Manifest::set_enabled(&paths, &inst, "mods/glow-3.jar.disabled", true).unwrap();
    assert!(game.join("mods/glow-3.jar").exists());
    assert!(c.remove(&paths, &inst, &friends, "glow").is_err());
}

#[tokio::test]
async fn export_links_custom_files_and_import_asks_for_the_source() {
    // A private source: everything needs the token, files included.
    let s = Server::start("127.0.0.1");
    plain_source(&s, "/src", "Friends' Mods");
    let token = "secret-key";
    for r in s.routes.lock().unwrap().values_mut() { r.auth = Some(format!("Bearer {token}")); }
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::new(dir.path().join("data"));
    let cfg = config("friends", "Friends' Mods", &format!("{}/src", s.base), None);
    let friends = Source::Custom("friends".into());
    let c = content(vec![cfg.clone()], &[("friends", token)]);
    let inst = fabric_instance(&paths);
    c.install(&paths, &inst, &friends, "glow", "Glow Mod", Kind::Mod).await.unwrap();
    std::fs::write(inst.game_dir(&paths).join("mods/mine.jar"), b"mine").unwrap();

    // Links for the source (the library embedded instead), the person's file embedded.
    let sel = ExportSelection { name: "Shared".into(), version: "1".into(), files: vec![], local: vec![],
        sections: HashMap::from([("custom:friends".into(), Choice::Reference)]), items: HashMap::from([("mods/glowlib.jar".into(), Choice::File)]) };
    let out = dir.path().join("shared.mrpack");
    crate::content::export::export_mrpack(&c, &paths, &inst, &sel, &out, None).await.unwrap();
    let mut z = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
    let mut text = |n: &str| { let mut s = String::new(); z.by_name(n).unwrap().read_to_string(&mut s).unwrap(); s };
    let index: serde_json::Value = serde_json::from_str(&text("modrinth.index.json")).unwrap();
    assert_eq!(index["files"].as_array().unwrap().len(), 1);
    assert_eq!(index["files"][0]["downloads"][0], format!("{}/files/glow-1.jar", s.base));
    assert_eq!(index["files"][0]["hashes"]["sha512"], sha512(b"glow one"));
    let meta = text("perfectlauncher.json");
    assert!(!meta.contains(token), "an API key never goes into a pack");
    let meta: serde_json::Value = serde_json::from_str(&meta).unwrap();
    assert_eq!(meta["sources"][0]["name"], "Friends' Mods");
    assert_eq!(meta["sources"][0]["files"][0], "mods/glow-1.jar");
    let names: Vec<String> = z.file_names().filter_map(|n| n.ok()).map(|n| n.to_string()).collect();
    assert!(names.contains(&"overrides/mods/glowlib.jar".to_string()) && names.contains(&"overrides/mods/mine.jar".to_string()));

    // Someone without the source imports it: the instance is made, the private file waits.
    let other = Paths::new(dir.path().join("other"));
    let none = content(vec![], &[]);
    let imp = modpack::import_file(&none, &other, &out).await.unwrap();
    assert_eq!(imp.missing_sources.len(), 1);
    assert_eq!(imp.missing_sources[0].url, cfg.url.clone().unwrap());
    assert_eq!(imp.pending.len(), 1);
    assert_eq!(imp.pending[0].path, "mods/glow-1.jar");
    assert!(imp.pending[0].error.contains("refused") && imp.pending[0].source.is_some(), "{}", imp.pending[0].error);
    assert_eq!(PendingList::load(&other, &imp.instance).items.len(), 1);
    assert!(imp.instance.game_dir(&other).join("mods/glowlib.jar").exists());

    // They add the source with the key and try again: the file comes in, tracked from the source.
    let added = content(vec![cfg], &[("friends", token)]);
    let left = modpack::retry_pending(&added, &other, &imp.instance, None).await.unwrap();
    assert!(left.is_empty(), "{left:?}");
    assert_eq!(std::fs::read(imp.instance.game_dir(&other).join("mods/glow-1.jar")).unwrap(), b"glow one");
    let m = Manifest::load(&other, &imp.instance);
    assert!(m.items.iter().any(|i| i.path == "mods/glow-1.jar" && i.source == friends && i.project_id == "glow"), "{:?}", m.items);
    // The embedded library is recognised by hash too.
    assert!(m.items.iter().any(|i| i.path == "mods/glowlib.jar" && i.source == friends), "{:?}", m.items);
    assert!(PendingList::load(&other, &imp.instance).items.is_empty());
}

#[test]
fn sources_list_normalizes_and_makes_ids() {
    let list = normalize(vec![
        SourceConfig { id: "curseforge".into(), name: "x".into(), color: "nope".into(), enabled: false, url: Some("https://e".into()), git_ref: None, host: None, renamed: false, recolored: false },
        config("friends", "Friends", "https://github.com/a/b", None),
        config("friends", "Dupe", "https://github.com/a/c", None),
        config("Bad Id", "Bad", "https://github.com/a/d", None),
    ]);
    let ids: Vec<&str> = list.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["curseforge", "friends", "modrinth", "horizon"]);
    assert_eq!((list[0].name.as_str(), list[0].url.as_ref(), list[0].enabled), ("CurseForge", None, false));
    assert!(PALETTE.contains(&list[0].color.as_str()));
    assert_eq!(new_id("Friends' Mods!", &list), "friends-mods");
    assert_eq!(new_id("Friends", &list), "friends-2");
    assert_eq!(new_id("✨", &list), "source");
    assert_eq!(new_id("Modrinth", &list), "modrinth-2");
    assert_eq!(pick_color(Some("teal"), &list), "teal");
    assert_ne!(pick_color(Some("lavender"), &list), "lavender", "taken");
}

#[test]
fn sources_serialize_as_before() {
    for (s, json) in [(Source::Modrinth, r#""modrinth""#), (Source::CurseForge, r#""curseforge""#), (Source::Custom("friends-mods".into()), r#""custom:friends-mods""#)] {
        assert_eq!(serde_json::to_string(&s).unwrap(), json);
        assert_eq!(serde_json::from_str::<Source>(json).unwrap(), s);
    }
    assert!(serde_json::from_str::<Source>(r#""github""#).is_err());
    assert!(serde_json::from_str::<Source>(r#""custom:Bad Id""#).is_err());
    // An old pack.json (no per-file source) still loads.
    let r: modpack::PackRecord = serde_json::from_str(r#"{"source":"curseforge","project":"1","version_id":"2","version_name":"v","files_source":"curseforge",
        "files":[{"path":"mods/a.jar","sha1":"x","project":"9"}],"overrides":[]}"#).unwrap();
    assert_eq!((r.files_source, r.files[0].source.clone()), (Source::CurseForge, None));
}

#[test]
fn name_and_color_follow_source_json_unless_changed() {
    let meta = |name: &str, color: Option<&str>| format::SourceMeta { name: name.into(), color: color.map(String::from), ..Default::default() };
    let mut c = config("mat-group", "mat-group", "https://github.com/me/mat", Some(HostKind::Github));
    assert!(c.follow(&meta("MAT Group", Some("blush"))));
    assert_eq!((c.name.as_str(), c.color.as_str()), ("MAT Group", "blush"));
    assert!(!c.follow(&meta("MAT Group", Some("blush"))));
    // Not a palette color, or no name: keep what's there.
    assert!(!c.follow(&meta("  ", Some("hotpink"))));
    c.renamed = true; c.recolored = true;
    assert!(!c.follow(&meta("Other", Some("mint"))));
    assert_eq!((c.name.as_str(), c.color.as_str()), ("MAT Group", "blush"));
}

#[tokio::test]
async fn simultaneous_lookups_share_one_refresh_and_saving_never_fails_them() {
    let s = Server::start("127.0.0.1");
    plain_source(&s, "/src", "Friends' Mods");
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("sources");
    let mut list = vec![config("friends", "Friends", &format!("{}/src", s.base), Some(HostKind::Plain))];
    list.extend(builtins().into_iter().map(|mut b| { b.enabled = false; b }));
    let make = || Content::configured(Http::new(), &list, &HashMap::new(), Some(cache.clone()));
    // Several Contents at once (search, matching, tags each make their own), no cached copy yet.
    let cs: Vec<Content> = (0..6).map(|_| make()).collect();
    let query = q(Kind::Mod, "");
    let rs = futures::future::join_all(cs.iter().map(|c| c.search(&query))).await;
    for r in &rs {
        assert!(r.notices.is_empty(), "{:?}", r.notices);
        assert!(!r.hits.is_empty());
    }
    // Read once, not six times.
    assert_eq!(s.requests("/src/source.json").len(), 1);
    // Nothing temporary is left behind.
    let names: Vec<String> = std::fs::read_dir(&cache).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["friends.json"]);
}

#[test]
fn saving_a_snapshot_from_many_threads_at_once_works() {
    let dir = tempfile::tempdir().unwrap();
    let snap = Snapshot::default();
    std::thread::scope(|sc| {
        let hs: Vec<_> = (0..16).map(|_| sc.spawn(|| save_snapshot(dir.path(), "x", &snap))).collect();
        for h in hs { h.join().unwrap().unwrap(); }
    });
    assert!(load_snapshot(dir.path(), "x").is_some());
}
