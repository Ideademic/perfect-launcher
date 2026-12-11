//! Horizon instances leaving and arriving: shared packs (a `.mrpack` with the build and the
//! registry content in `perfectlauncher.json`) and Horizon's own `.hpack`, round trip and
//! update, against a registry and file server on localhost.

use super::export::{export_shared, META_FILE};
use super::modpack::{import_file, update_from_file};
use super::tests::serve;
use super::{hpack, Content, Installed, Kind, Manifest, Source};
use crate::horizon::registry::{Cached, Index};
use crate::http::Http;
use crate::instance::{Instance, Loader, LoaderKind};
use crate::paths::Paths;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;

const BUILD: &str = "nightly-2026-11-22-f1bb66f";
const PIN: &str = "f1bb66f353cf67f2aa4665293fc75c8d91186fc7";
const MIXINS: &str = "e59da9094f0c2fdda6c627fe9eff22dec6a906f0";

fn hmod(id: &str, version: &str, native: bool, filler: &str) -> Vec<u8> {
    let mut toml = format!("id = \"{id}\"\nname = \"{}\"\nversion = \"{version}\"\napi = \"0.2\"\n", id.to_uppercase());
    if native { toml.push_str(&format!("\n[native]\ngame = \"26.3\"\nhorizon = \"{PIN}\"\nmixins = \"{MIXINS}\"\n")); }
    let mut out = std::io::Cursor::new(vec![]);
    {
        let mut z = zip::ZipWriter::new(&mut out);
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("horizon-mod.toml", o).unwrap();
        z.write_all(toml.as_bytes()).unwrap();
        z.start_file("README.md", o).unwrap();
        z.write_all(filler.as_bytes()).unwrap();
        z.finish().unwrap();
    }
    out.into_inner()
}

/// A downloaded build record, so nothing asks Horizon's servers which builds exist.
fn have_build(paths: &Paths) {
    let dir = crate::horizon::build_dir(paths, BUILD);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(crate::horizon::builds::exe("horizon-client")), b"x").unwrap();
    let r = serde_json::json!({"id": BUILD, "title": "Nightly 2026-11-22 · f1bb66f", "tag": BUILD, "origin": "signed", "commit": PIN, "date": "2026-11-22",
        "minecraft": "26.3", "java_major": 25, "client_api": {}, "prepare_api": {}});
    std::fs::write(dir.join("build.json"), serde_json::to_vec(&r).unwrap()).unwrap();
}

/// Registry entries for `files` (id, version, kind, bytes); `url` makes each file's address.
fn index(files: &[(&str, &str, &str, &[u8])], url: impl Fn(&str, &str) -> String) -> Index {
    let mut projects: Vec<serde_json::Value> = vec![];
    for (id, version, kind, bytes) in files {
        let api = if *kind == "native-mod" { format!("native-1/{PIN}/{MIXINS}") } else { "0.2".into() };
        let v = serde_json::json!({"version": version, "published": "2026-11-23", "api": api, "game": "26.3",
            "file": {"name": format!("{id}.hmod"), "url": url(id, version), "size": bytes.len(), "sha256": crate::horizon::dist::sha256_hex(bytes)}});
        match projects.iter_mut().find(|p| p["id"] == *id) {
            Some(p) => p["versions"].as_array_mut().unwrap().insert(0, v),
            None => projects.push(serde_json::json!({"id": id, "kind": kind, "name": id.to_uppercase(), "versions": [v]})),
        }
    }
    serde_json::from_value(serde_json::json!({"schema": 1, "projects": projects})).unwrap()
}

fn github(id: &str, version: &str) -> String { format!("https://github.com/horizon-rust/horizon-mods/releases/download/{id}-{version}/{id}.hmod") }

fn content_with(paths: &Paths, ix: Index) -> Content {
    let c = Content::new(Http::new(), None).with_data(paths.root.clone());
    *c.horizon.lock().unwrap() = Some(Arc::new(Cached { index: ix, origin: "signed".into(), ..Default::default() }));
    c
}

fn put(game: &Path, rel: &str, bytes: &[u8]) {
    std::fs::create_dir_all(game.join(rel).parent().unwrap()).unwrap();
    std::fs::write(game.join(rel), bytes).unwrap();
}

fn item(project: &str, version: &str, path: &str) -> Installed {
    Installed { source: Source::Horizon, project_id: project.into(), version_id: version.into(), version_name: version.into(), title: project.to_uppercase(),
        kind: Kind::Mod, path: path.into(), dependency: false, locked: false, icon: None, requires: vec![], over_pack: false }
}

fn zip_entry(pack: &Path, name: &str) -> Option<Vec<u8>> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(pack).unwrap()).unwrap();
    let mut e = z.by_name(name).ok()?;
    let mut b = vec![];
    e.read_to_end(&mut b).unwrap();
    Some(b)
}

/// A sender's Horizon instance: a registry content mod (on), a registry native mod (off),
/// the person's own .hmod, options and a mod's saved settings.
fn sender(paths: &Paths, day: &[u8], nat: &[u8]) -> Instance {
    have_build(paths);
    let inst = Instance::new(paths, "Cozy Horizon", "26.3", Loader { kind: LoaderKind::Horizon, version: Some(BUILD.into()) });
    inst.save(paths).unwrap();
    let game = inst.game_dir(paths);
    put(&game, "horizon-mods/day_counter.hmod", day);
    put(&game, "horizon-native-mods/nat.hmod.disabled", nat);
    put(&game, "horizon-mods/mine.hmod", &hmod("mine", "0.0.1", false, "my own"));
    put(&game, "options.txt", b"fov:90");
    put(&game, "horizon-mods/.horizon-mod-data/day_counter/settings.json", b"{\"corner\":\"top\"}");
    Manifest { items: vec![item("day_counter", "1.0.0", "horizon-mods/day_counter.hmod"), item("nat", "1.0.0", "horizon-native-mods/nat.hmod.disabled")] }
        .save(paths, &inst).unwrap();
    inst
}

#[tokio::test]
async fn shared_horizon_instances_arrive_as_horizon_and_update() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (Paths::new(dir.path().join("a")), Paths::new(dir.path().join("b")));
    let day1 = hmod("day_counter", "1.0.0", false, "one");
    let day2 = hmod("day_counter", "1.1.0", false, "two, longer");
    let nat = hmod("nat", "1.0.0", true, "native");
    let base = serve(HashMap::from([("day_counter-1.0.0".to_string(), day1.clone()), ("day_counter-1.1.0".into(), day2.clone()), ("nat-1.0.0".into(), nat.clone())]));
    // The sender's registry links to the files; the receiver's lists the same files at the registry's addresses.
    let local = |id: &str, v: &str| format!("{base}/{id}-{v}");
    let v1: [(&str, &str, &str, &[u8]); 2] = [("day_counter", "1.0.0", "mod", &day1), ("nat", "1.0.0", "native-mod", &nat)];
    let inst = sender(&a, &day1, &nat);
    let pack1 = dir.path().join("share-1.mrpack");
    export_shared(&content_with(&a, index(&v1, local)), &a, &inst, "1", &["options.txt".into()], &pack1, None).await.unwrap();

    // What the pack says: Horizon's build and its registry files; other launchers see Minecraft alone.
    let meta: serde_json::Value = serde_json::from_slice(&zip_entry(&pack1, META_FILE).unwrap()).unwrap();
    assert_eq!(meta["horizon"]["build"], BUILD);
    let content = meta["horizon"]["content"].as_array().unwrap();
    assert_eq!(content.iter().map(|c| (c["project"].as_str().unwrap(), c["enabled"].as_bool().unwrap(), c["path"].as_str().unwrap())).collect::<Vec<_>>(),
        [("day_counter", true, "horizon-mods/day_counter.hmod"), ("nat", false, "horizon-native-mods/nat.hmod")]);
    let index_json: serde_json::Value = serde_json::from_slice(&zip_entry(&pack1, "modrinth.index.json").unwrap()).unwrap();
    assert_eq!(index_json["dependencies"], serde_json::json!({"minecraft": "26.3"}));
    assert!(index_json["files"].as_array().unwrap().is_empty());
    assert!(zip_entry(&pack1, "overrides/horizon-mods/mine.hmod").is_some(), "the person's own mod goes as a file");
    assert!(zip_entry(&pack1, "overrides/horizon-mods/day_counter.hmod").is_none(), "registry mods go as links");

    // The friend imports it: a Horizon instance on the same build, every file checked against the registry.
    have_build(&b);
    let recv = |ix: Index| content_with(&b, ix);
    let got = import_file(&recv(index(&v1, github)), &b, &pack1).await.unwrap();
    assert!(got.pending.is_empty() && got.notes.is_empty(), "{:?} {:?}", got.pending, got.notes);
    let r = got.instance;
    assert_eq!((r.loader.kind, r.loader.version.as_deref(), r.minecraft.as_str()), (LoaderKind::Horizon, Some(BUILD), "26.3"));
    let g = r.game_dir(&b);
    assert_eq!(std::fs::read(g.join("horizon-mods/day_counter.hmod")).unwrap(), day1);
    assert_eq!(std::fs::read(g.join("horizon-native-mods/nat.hmod.disabled")).unwrap(), nat);
    assert!(g.join("horizon-mods/mine.hmod").is_file() && g.join("options.txt").is_file());
    let m = Manifest::load(&b, &r);
    let mut tracked: Vec<(String, String, String)> = m.items.iter().map(|i| (i.source.key(), i.project_id.clone(), i.path.clone())).collect();
    tracked.sort();
    assert_eq!(tracked, [("horizon".to_string(), "day_counter".to_string(), "horizon-mods/day_counter.hmod".to_string()),
        ("horizon".into(), "nat".into(), "horizon-native-mods/nat.hmod.disabled".into())]);
    let switches = std::fs::read_to_string(g.join("horizon-mods.txt")).unwrap();
    assert!(switches.contains("mod.day_counter:true") && switches.contains("mod.nat:false") && switches.contains("mod.mine:true"), "{switches}");

    // The friend plays: a world and a mod of their own. Then the sender updates a mod and shares again.
    put(&g, "saves/World/level.dat", b"world");
    put(&g, "horizon-mods/own.hmod", &hmod("own", "1.0.0", false, "theirs"));
    let a_game = inst.game_dir(&a);
    std::fs::write(a_game.join("horizon-mods/day_counter.hmod"), &day2).unwrap();
    Manifest { items: vec![item("day_counter", "1.1.0", "horizon-mods/day_counter.hmod"), item("nat", "1.0.0", "horizon-native-mods/nat.hmod.disabled")] }
        .save(&a, &inst).unwrap();
    let v2: [(&str, &str, &str, &[u8]); 3] = [("day_counter", "1.0.0", "mod", &day1), ("day_counter", "1.1.0", "mod", &day2), ("nat", "1.0.0", "native-mod", &nat)];
    let pack2 = dir.path().join("share-2.mrpack");
    export_shared(&content_with(&a, index(&v2, local)), &a, &inst, "2", &["options.txt".into()], &pack2, None).await.unwrap();
    let up = update_from_file(&recv(index(&v2, github)), &b, &r, &pack2, "1", "2").await.unwrap();
    assert_eq!(up.instance.loader.version.as_deref(), Some(BUILD));
    assert_eq!(std::fs::read(g.join("horizon-mods/day_counter.hmod")).unwrap(), day2);
    assert!(g.join("saves/World/level.dat").is_file() && g.join("horizon-mods/own.hmod").is_file(), "worlds and own content stay");
    assert!(g.join("horizon-native-mods/nat.hmod.disabled").is_file(), "disabled stays disabled");
    let day = Manifest::load(&b, &r).items.into_iter().find(|i| i.project_id == "day_counter").unwrap();
    assert_eq!((day.version_id.as_str(), day.source), ("1.1.0", Source::Horizon));

    // A file the registry doesn't list as it is never lands: it waits, with the registry's reason.
    let c = Paths::new(dir.path().join("c"));
    have_build(&c);
    let mut wrong = index(&v1, github);
    wrong.projects[0].versions[0].file.sha256 = "0".repeat(64);
    let got = import_file(&content_with(&c, wrong), &c, &pack1).await.unwrap();
    assert_eq!(got.pending.iter().map(|p| p.path.as_str()).collect::<Vec<_>>(), ["horizon-mods/day_counter.hmod"]);
    assert!(got.pending[0].error.contains("registry"), "{}", got.pending[0].error);
    assert!(!got.instance.game_dir(&c).join("horizon-mods/day_counter.hmod").exists());
}

#[tokio::test]
async fn horizon_instances_export_and_import_as_hpack() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (Paths::new(dir.path().join("a")), Paths::new(dir.path().join("b")));
    let day1 = hmod("day_counter", "1.0.0", false, "one");
    let nat = hmod("nat", "1.0.0", true, "native");
    let inst = sender(&a, &day1, &nat);
    let game = inst.game_dir(&a);
    // A resource pack (goes in) and a shader (can't).
    put(&game, "resourcepacks/Glow Pack.zip", b"zip");
    put(&game, "shaderpacks/alvorada.hshader", b"shader");
    let files: [(&str, &str, &str, &[u8]); 2] = [("day_counter", "1.0.0", "mod", &day1), ("nat", "1.0.0", "native-mod", &nat)];
    let dest = dir.path().join("cozy.hpack");
    let opts = hpack::HpackOptions { name: "Cozy Horizon".into(), version: "2.0.0".into(), description: "Calm.".into() };
    let out = hpack::export(&content_with(&a, index(&files, github)), &a, &inst, &opts, &dest).await.unwrap();

    // Horizon's schema: the mods by id, version and SHA-256, only allowed overrides.
    let h = hpack::read(&dest).unwrap();
    assert_eq!((h.manifest.id.as_str(), h.manifest.name.as_str(), h.manifest.version.as_str(), h.manifest.game.as_str()), ("cozy_horizon", "Cozy Horizon", "2.0.0", "26.3"));
    let mods: Vec<(&str, &str, bool)> = h.manifest.mods.iter().map(|m| (m.id.as_str(), m.version.as_str(), m.on)).collect();
    assert_eq!(mods, [("day_counter", "1.0.0", true), ("nat", "1.0.0", false)]);
    assert_eq!(h.manifest.mods[0].sha256, crate::horizon::dist::sha256_hex(&day1));
    assert_eq!(h.overrides, ["horizon-mods/.horizon-mod-data/day_counter/settings.json", "options.txt", "resourcepacks/Glow Pack.zip"]);
    let skipped: Vec<&str> = out.skipped.iter().map(|s| s.title.as_str()).collect();
    assert!(skipped.contains(&"mine.hmod") && skipped.contains(&"alvorada.hshader"), "{skipped:?}");

    // Import it elsewhere: every mod from the registry, checked, in its folder, switched as the pack says.
    have_build(&b);
    let base = serve(HashMap::from([
        ("horizon-rust/horizon-mods/releases/download/day_counter-1.0.0/day_counter.hmod".to_string(), day1.clone()),
        ("horizon-rust/horizon-mods/releases/download/nat-1.0.0/nat.hmod".into(), nat.clone()),
    ]));
    *hpack::TEST_MIRROR.lock().unwrap() = Some(base);
    let got = hpack::import_on(&content_with(&b, index(&files, github)), &b, &dest, Some((BUILD.into(), "26.3".into()))).await;
    *hpack::TEST_MIRROR.lock().unwrap() = None;
    let r = got.unwrap().instance;
    assert_eq!((r.name.as_str(), r.loader.kind, r.loader.version.as_deref()), ("Cozy Horizon", LoaderKind::Horizon, Some(BUILD)));
    let g = r.game_dir(&b);
    assert_eq!(std::fs::read(g.join("horizon-mods/day_counter.hmod")).unwrap(), day1);
    assert_eq!(std::fs::read(g.join("horizon-native-mods/nat.hmod.disabled")).unwrap(), nat);
    assert_eq!(std::fs::read(g.join("options.txt")).unwrap(), b"fov:90");
    assert!(g.join("resourcepacks/Glow Pack.zip").is_file() && g.join("horizon-mods/.horizon-mod-data/day_counter/settings.json").is_file());
    let switches = std::fs::read_to_string(g.join("horizon-mods.txt")).unwrap();
    assert!(switches.contains("mod.day_counter:true") && switches.contains("mod.nat:false"), "{switches}");
    assert_eq!(Manifest::load(&b, &r).items.len(), 2);

    // A pack naming a file the registry doesn't list is refused, and nothing is left behind.
    let mut wrong = index(&files, github);
    wrong.projects[0].versions[0].file.sha256 = "1".repeat(64);
    let err = hpack::import_on(&content_with(&b, wrong), &b, &dest, Some((BUILD.into(), "26.3".into()))).await.unwrap_err();
    assert!(err.to_string().contains("day_counter"), "{err}");
    assert_eq!(Instance::list(&b).len(), 1);
}

