//! Icons for installed content: the project's icon from Modrinth or
//! CurseForge when we know the project, otherwise the icon packed inside the
//! file itself (a mod's declared icon, a pack's `pack.png`).

use super::{curseforge, Content, Kind, Manifest, Source};
use crate::http::{net_err, Http};
use crate::instance::Instance;
use crate::paths::Paths;
use serde::Deserialize;
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

/// Biggest embedded icon we'll inline, so a huge texture can't bloat the UI.
const MAX_EMBEDDED: u64 = 512 * 1024;

impl Content {
    /// Icon URL (https or data:) for each content file of an instance, keyed by
    /// its path relative to the game dir. Files without any icon are left out.
    /// Project icons are remembered in the manifest after the first lookup.
    pub async fn icons(&self, paths: &Paths, inst: &Instance) -> HashMap<String, String> {
        let mut manifest = Manifest::load(paths, inst);
        let missing = |src: &Source, m: &Manifest| -> Vec<String> {
            let mut ids: Vec<String> = m.items.iter().filter(|i| &i.source == src && i.icon.is_none() && !i.project_id.is_empty())
                .map(|i| i.project_id.clone()).collect();
            ids.sort(); ids.dedup(); ids
        };
        let mr_ids = missing(&Source::Modrinth, &manifest);
        let cf_ids = if self.cf().is_ok() { missing(&Source::CurseForge, &manifest) } else { vec![] };
        let (mr, cf) = futures::join!(modrinth_icons(&self.http, &mr_ids), async {
            match self.cf() { Ok(c) if !cf_ids.is_empty() => curseforge_icons(&c, &cf_ids).await, _ => None }
        });
        // Custom sources: from their cached files, not remembered in the manifest
        // (a repository icon is inlined as a data: URL and could be large).
        let mut custom_icons: HashMap<String, String> = HashMap::new();
        let mut customs: Vec<Source> = manifest.items.iter().filter(|i| matches!(i.source, Source::Custom(_))).map(|i| i.source.clone()).collect();
        customs.sort(); customs.dedup();
        for src in customs {
            let Ok(s) = self.snapshot(src.id()).await else { continue };
            for i in manifest.items.iter().filter(|i| i.source == src && !i.project_id.is_empty()) {
                if let Some(u) = s.icon_of(&i.project_id) { custom_icons.insert(i.path.clone(), u); }
            }
        }
        let mut changed = false;
        for (src, ids, found) in [(Source::Modrinth, mr_ids, mr), (Source::CurseForge, cf_ids, cf)] {
            // A failed lookup stays unknown (tried again next time); a project without an icon becomes "".
            let Some(found) = found else { continue };
            for i in manifest.items.iter_mut().filter(|i| i.source == src && ids.contains(&i.project_id)) {
                i.icon = Some(found.get(&i.project_id).cloned().unwrap_or_default());
                changed = true;
            }
        }
        if changed { let _ = manifest.save(paths, inst); }

        let game = inst.game_dir(paths);
        let mut out = HashMap::new();
        let mut embedded = vec![];
        for i in &manifest.items {
            match i.icon.as_deref().or(custom_icons.get(&i.path).map(String::as_str)) {
                Some(u) if !u.is_empty() => { out.insert(i.path.clone(), u.to_string()); }
                _ => embedded.push((i.path.clone(), i.kind)),
            }
        }
        embedded.extend(manifest.local_files(paths, inst).into_iter().map(|f| (f.path, f.kind)));
        let found = tokio::task::spawn_blocking(move || {
            embedded.into_iter().filter_map(|(p, k)| embedded_icon(&game.join(&p), k).map(|u| (p, u))).collect::<Vec<_>>()
        }).await.unwrap_or_default();
        out.extend(found);
        out
    }
}

async fn modrinth_icons(http: &Http, ids: &[String]) -> Option<HashMap<String, String>> {
    if ids.is_empty() { return Some(HashMap::new()); }
    #[derive(Deserialize)] struct P { id: String, icon_url: Option<String> }
    let mut out = HashMap::new();
    for chunk in ids.chunks(200) {
        let q: String = url::form_urlencoded::byte_serialize(serde_json::to_string(chunk).unwrap().as_bytes()).collect();
        let ps: Vec<P> = http.get_json(&format!("https://api.modrinth.com/v2/projects?ids={q}")).await.ok()?;
        out.extend(ps.into_iter().filter_map(|p| Some((p.id, p.icon_url.filter(|u| !u.is_empty())?))));
    }
    Some(out)
}

async fn curseforge_icons(c: &curseforge::Client<'_>, ids: &[String]) -> Option<HashMap<String, String>> {
    let nums: Vec<u64> = ids.iter().filter_map(|i| i.parse().ok()).collect();
    let url = "https://api.curseforge.com/v1/mods";
    let mut out = HashMap::new();
    for chunk in nums.chunks(500) {
        let resp = c.http.client.post(url).header("x-api-key", c.key)
            .json(&serde_json::json!({ "modIds": chunk })).send().await.map_err(|e| net_err(url, e)).ok()?;
        let r: curseforge::Data<Vec<curseforge::Mod>> = Http::check(url, resp).await.ok()?.json().await.ok()?;
        out.extend(r.data.into_iter().filter_map(|m| Some((m.id.to_string(), m.logo?.thumbnail_url.filter(|u| !u.is_empty())?))));
    }
    Some(out)
}

/// The icon inside a mod jar, pack zip or pack folder, as a data: URL.
pub fn embedded_icon(path: &Path, kind: Kind) -> Option<String> {
    if path.is_dir() {
        let f = path.join("pack.png");
        if std::fs::metadata(&f).ok()?.len() > MAX_EMBEDDED { return None; }
        return Some(data_url("pack.png", &std::fs::read(f).ok()?));
    }
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path).ok()?).ok()?;
    let mut text = |name: &str| -> Option<String> {
        let mut s = String::new();
        zip.by_name(name).ok()?.read_to_string(&mut s).ok()?;
        Some(s)
    };
    let mut candidates: Vec<String> = vec![];
    if kind == Kind::Mod {
        // Fabric tolerates raw newlines inside strings; serde doesn't.
        let lenient = |s: String| serde_json::from_str::<serde_json::Value>(&s).ok().or_else(|| serde_json::from_str(&s.replace(['\n', '\r', '\t'], " ")).ok());
        if let Some(j) = text("fabric.mod.json").and_then(lenient) {
            candidates.extend(icon_field(&j["icon"]));
        }
        if let Some(j) = text("quilt.mod.json").and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok()) {
            candidates.extend(icon_field(&j["quilt_loader"]["metadata"]["icon"]));
        }
        let re = regex::Regex::new(r#"(?m)^\s*logoFile\s*=\s*["']([^"']+)["']"#).unwrap();
        for f in ["META-INF/neoforge.mods.toml", "META-INF/mods.toml"] {
            if let Some(c) = text(f).and_then(|s| re.captures(&s).map(|c| c[1].to_string())) { candidates.push(c); }
        }
    }
    candidates.push("pack.png".into());
    for c in candidates {
        let name = c.trim_start_matches('/');
        let Ok(mut f) = zip.by_name(name) else { continue };
        if f.size() > MAX_EMBEDDED { continue; }
        let mut buf = vec![];
        if f.read_to_end(&mut buf).is_ok() && !buf.is_empty() { return Some(data_url(name, &buf)); }
    }
    None
}

/// fabric.mod.json's "icon" is a path, or {"size": path}: take the largest up to 128.
fn icon_field(v: &serde_json::Value) -> Vec<String> {
    match v {
        serde_json::Value::String(s) => vec![s.clone()],
        serde_json::Value::Object(m) => {
            let mut sized: Vec<(u32, String)> = m.iter().filter_map(|(k, v)| Some((k.parse().ok()?, v.as_str()?.to_string()))).collect();
            sized.sort_by_key(|(s, _)| if *s <= 128 { (0, 128 - *s) } else { (1, *s) });
            sized.into_iter().map(|(_, p)| p).collect()
        }
        _ => vec![],
    }
}

pub(crate) fn data_url(name: &str, data: &[u8]) -> String {
    let lower = name.to_lowercase();
    let mime = if lower.ends_with(".jpg") || lower.ends_with(".jpeg") { "image/jpeg" }
        else if lower.ends_with(".gif") { "image/gif" } else if lower.ends_with(".webp") { "image/webp" } else { "image/png" };
    format!("data:{mime};base64,{}", base64(data))
}

pub(crate) fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn base64_matches_rfc() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn picks_fabric_icon_then_pack_png() {
        let dir = tempfile::tempdir().unwrap();
        let jar = dir.path().join("m.jar");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("fabric.mod.json", o).unwrap();
        z.write_all(br#"{"icon":{"16":"a.png","128":"assets/m/icon.png","512":"big.png"}}"#).unwrap();
        z.start_file("assets/m/icon.png", o).unwrap();
        z.write_all(b"PNG").unwrap();
        z.finish().unwrap();
        assert_eq!(embedded_icon(&jar, Kind::Mod).unwrap(), format!("data:image/png;base64,{}", base64(b"PNG")));

        let pack = dir.path().join("p.zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&pack).unwrap());
        z.start_file("pack.png", o).unwrap();
        z.write_all(b"X").unwrap();
        z.finish().unwrap();
        assert!(embedded_icon(&pack, Kind::ResourcePack).is_some());
        assert!(embedded_icon(&dir.path().join("none.zip"), Kind::Shader).is_none());
    }
}
