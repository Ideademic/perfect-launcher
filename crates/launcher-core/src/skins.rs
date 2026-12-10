//! Skins and capes: the Minecraft services profile API, skin PNG validation,
//! texture fetching, and the local skin library (`<data>/skins`).
//!
//! API (what the official launcher uses), all with the Minecraft access token as Bearer:
//! - `GET    /minecraft/profile`               profile with `skins[]` and `capes[]`
//! - `POST   /minecraft/profile/skins`         multipart `variant` (classic|slim) + `file` (PNG)
//! - `DELETE /minecraft/profile/skins/active`  back to a default skin
//! - `PUT    /minecraft/profile/capes/active`  `{"capeId": ...}`
//! - `DELETE /minecraft/profile/capes/active`  hide the cape
//!
//! The changing calls answer with the updated profile.

use crate::error::IoCtx;
use crate::http::{net_err, Http};
use crate::paths::Paths;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

const PROFILE: &str = "https://api.minecraftservices.com/minecraft/profile";
const SKINS: &str = "https://api.minecraftservices.com/minecraft/profile/skins";
const SKIN_ACTIVE: &str = "https://api.minecraftservices.com/minecraft/profile/skins/active";
const CAPE_ACTIVE: &str = "https://api.minecraftservices.com/minecraft/profile/capes/active";

/// Largest skin file accepted. Real skins are a few KB.
const MAX_SKIN_BYTES: usize = 1 << 20;

/// Arm width: Classic (Steve, 4px arms) or Slim (Alex, 3px arms).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Variant {
    #[default]
    #[serde(alias = "CLASSIC")]
    Classic,
    #[serde(alias = "SLIM")]
    Slim,
}

impl Variant {
    pub fn as_str(self) -> &'static str { match self { Variant::Classic => "classic", Variant::Slim => "slim" } }
    /// Mojang writes "CLASSIC" / "SLIM"; anything unknown is Classic.
    pub fn parse(s: &str) -> Variant { if s.eq_ignore_ascii_case("slim") { Variant::Slim } else { Variant::Classic } }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileSkin {
    pub id: String,
    pub state: String,
    pub url: String,
    #[serde(default)]
    pub variant: Option<String>,
    #[serde(default)]
    pub alias: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileCape {
    pub id: String,
    pub state: String,
    pub url: String,
    #[serde(default)]
    pub alias: Option<String>,
}

/// The Minecraft profile as the services API returns it, with capes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McProfile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub skins: Vec<ProfileSkin>,
    #[serde(default)]
    pub capes: Vec<ProfileCape>,
}

impl McProfile {
    pub fn active_skin(&self) -> Option<&ProfileSkin> {
        self.skins.iter().find(|s| s.state == "ACTIVE").or(self.skins.first())
    }
    pub fn active_cape(&self) -> Option<&ProfileCape> { self.capes.iter().find(|c| c.state == "ACTIVE") }
}

/// Is this a 401 from the services API (token expired or revoked)?
pub fn is_unauthorized(e: &Error) -> bool { matches!(e, Error::Status { status: 401, .. }) }

/// Turn an API answer into the profile, or a user-facing error.
/// 401 stays an `Error::Status` so the caller can refresh the token and retry.
async fn profile_from(http: &Http, token: &str, url: &str, resp: reqwest::Response) -> Result<McProfile> {
    let status = resp.status().as_u16();
    match status {
        200..=299 => {
            let bytes = resp.bytes().await.map_err(|e| net_err(url, e))?;
            match serde_json::from_slice(&bytes) {
                Ok(p) => Ok(p),
                // Some answers are empty; read the profile again.
                Err(_) => profile(http, token).await,
            }
        }
        401 => Err(Error::Status { url: url.into(), status, body: String::new() }),
        429 => Err(Error::Other("Minecraft only allows a few skin and cape changes per minute. Wait a moment and try again.".into())),
        400 => {
            let body: serde_json::Value = resp.json().await.unwrap_or_default();
            let detail = body["errorMessage"].as_str().or(body["error"].as_str()).unwrap_or("").trim().to_string();
            Err(Error::Other(if detail.is_empty() { "Minecraft refused that change.".into() } else { format!("Minecraft refused that change: {detail}") }))
        }
        403 => Err(Error::Other("Minecraft didn't allow this change for this account.".into())),
        404 => Err(Error::Other("Minecraft couldn't find that skin or cape on this account.".into())),
        _ => Err(Error::Other(format!("Minecraft's servers answered with an error (HTTP {status}). Try again later."))),
    }
}

pub async fn profile(http: &Http, token: &str) -> Result<McProfile> {
    let resp = http.client.get(PROFILE).bearer_auth(token).send().await.map_err(|e| net_err(PROFILE, e))?;
    if resp.status().as_u16() == 404 {
        return Err(Error::Other("This account has no Minecraft profile.".into()));
    }
    Box::pin(profile_from(http, token, PROFILE, resp)).await
}

/// Upload a skin PNG (validated first) as the account's skin.
pub async fn upload_skin(http: &Http, token: &str, png: Vec<u8>, variant: Variant) -> Result<McProfile> {
    validate_skin(&png)?;
    let part = reqwest::multipart::Part::bytes(png).file_name("skin.png").mime_str("image/png").map_err(|e| net_err(SKINS, e))?;
    let form = reqwest::multipart::Form::new().text("variant", variant.as_str()).part("file", part);
    let resp = http.client.post(SKINS).bearer_auth(token).multipart(form).send().await.map_err(|e| net_err(SKINS, e))?;
    profile_from(http, token, SKINS, resp).await
}

/// Back to the default skin Minecraft picks for this account.
pub async fn reset_skin(http: &Http, token: &str) -> Result<McProfile> {
    let resp = http.client.delete(SKIN_ACTIVE).bearer_auth(token).send().await.map_err(|e| net_err(SKIN_ACTIVE, e))?;
    profile_from(http, token, SKIN_ACTIVE, resp).await
}

/// Show cape `id`, or hide the cape with `None`.
pub async fn set_cape(http: &Http, token: &str, id: Option<&str>) -> Result<McProfile> {
    let req = match id {
        Some(id) => http.client.put(CAPE_ACTIVE).json(&serde_json::json!({ "capeId": id })),
        None => http.client.delete(CAPE_ACTIVE),
    };
    let resp = req.bearer_auth(token).send().await.map_err(|e| net_err(CAPE_ACTIVE, e))?;
    profile_from(http, token, CAPE_ACTIVE, resp).await
}

// ---------- textures ----------

/// The content hash Mojang names a texture by: the last segment of its URL.
pub fn texture_key(url: &str) -> Option<String> {
    let key = url.rsplit('/').next()?;
    (!key.is_empty() && key.len() <= 128 && key.chars().all(|c| c.is_ascii_alphanumeric())).then(|| key.to_string())
}

/// Download a skin or cape texture (cached by its hash). Only Mojang's texture host is allowed.
pub async fn texture(http: &Http, paths: &Paths, url: &str) -> Result<Vec<u8>> {
    let url = url.replacen("http://", "https://", 1);
    let host = url::Url::parse(&url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default();
    if host != "textures.minecraft.net" { return Err(Error::Other("That texture isn't from Minecraft's servers.".into())); }
    let key = texture_key(&url).ok_or_else(|| Error::Other("That texture address isn't valid.".into()))?;
    let file = paths.cache().join("textures").join(format!("{key}.png"));
    if let Ok(b) = std::fs::read(&file) { return Ok(b); }
    let bytes = http.get_bytes(&url).await?;
    if png_size(&bytes).is_some() {
        std::fs::create_dir_all(file.parent().unwrap()).at(file.parent().unwrap())?;
        let _ = std::fs::write(&file, &bytes);
    }
    Ok(bytes)
}

pub fn data_url(png: &[u8]) -> String {
    use base64_lite::encode;
    format!("data:image/png;base64,{}", encode(png))
}

/// Minimal base64 so the engine doesn't need another dependency.
mod base64_lite {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    pub fn encode(d: &[u8]) -> String {
        let mut out = String::with_capacity(d.len().div_ceil(3) * 4);
        for c in d.chunks(3) {
            let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
            out.push(T[(n >> 18) as usize & 63] as char);
            out.push(T[(n >> 12) as usize & 63] as char);
            out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
            out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
        }
        out
    }
}

// ---------- validation ----------

/// Width and height from a PNG's IHDR header, or None if it isn't a PNG.
pub fn png_size(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() < 24 || !b.starts_with(b"\x89PNG\r\n\x1a\n") || &b[12..16] != b"IHDR" { return None; }
    let w = u32::from_be_bytes(b[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(b[20..24].try_into().ok()?);
    Some((w, h))
}

/// A skin must be a 64×64 (or legacy 64×32) PNG.
pub fn validate_skin(b: &[u8]) -> Result<()> {
    let Some((w, h)) = png_size(b) else { return Err(Error::Other("That file isn't a PNG picture. Skins are 64×64 PNG files.".into())) };
    if b.len() > MAX_SKIN_BYTES { return Err(Error::Other("That skin file is too large. Skins are small 64×64 PNG files.".into())); }
    if w != 64 || (h != 64 && h != 32) {
        return Err(Error::Other(format!("That picture is {w}×{h} pixels. Skins must be 64×64 (or the older 64×32).")));
    }
    Ok(())
}

pub fn sha1_hex(b: &[u8]) -> String { hex::encode(Sha1::digest(b)) }

// ---------- Minecraft's default skins ----------

/// Minecraft's default skins (1.19.3 and later), each in Classic ("wide") and Slim.
pub const DEFAULT_SKINS: [&str; 9] = ["steve", "alex", "ari", "efe", "kai", "makena", "noor", "sunny", "zuri"];

/// One default skin extracted from a client jar into `cache/default-skins/`.
#[derive(Debug, Clone)]
pub struct DefaultSkin { pub name: String, pub variant: Variant, pub file: std::path::PathBuf }

fn default_dir(paths: &Paths) -> std::path::PathBuf { paths.cache().join("default-skins") }
fn folder_of(v: Variant) -> &'static str { match v { Variant::Classic => "wide", Variant::Slim => "slim" } }

/// The default skins already extracted, in display order (all 18, or None).
pub fn cached_default_skins(paths: &Paths) -> Option<Vec<DefaultSkin>> {
    let dir = default_dir(paths);
    let mut out = vec![];
    for name in DEFAULT_SKINS {
        for v in [Variant::Classic, Variant::Slim] {
            let file = dir.join(format!("{}-{name}.png", folder_of(v)));
            if !file.is_file() { return None; }
            let mut title = name.to_string();
            title[..1].make_ascii_uppercase();
            out.push(DefaultSkin { name: title, variant: v, file });
        }
    }
    Some(out)
}

/// Copy the default skins out of a client jar. Ok(false) when the jar doesn't have them (before 1.19.3).
pub fn extract_default_skins(jar: &std::path::Path, paths: &Paths) -> Result<bool> {
    let f = std::fs::File::open(jar).at(jar)?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| Error::Archive { path: jar.into(), msg: e.to_string() })?;
    if z.by_name("assets/minecraft/textures/entity/player/wide/steve.png").is_err() { return Ok(false); }
    let dir = default_dir(paths);
    std::fs::create_dir_all(&dir).at(&dir)?;
    for name in DEFAULT_SKINS {
        for v in [Variant::Classic, Variant::Slim] {
            let entry = format!("assets/minecraft/textures/entity/player/{}/{name}.png", folder_of(v));
            let Ok(mut e) = z.by_name(&entry) else { continue };
            let mut bytes = vec![];
            std::io::Read::read_to_end(&mut e, &mut bytes).at(jar)?;
            if validate_skin(&bytes).is_err() { continue; }
            let out = dir.join(format!("{}-{name}.png", folder_of(v)));
            std::fs::write(&out, bytes).at(&out)?;
        }
    }
    Ok(true)
}

/// Minecraft's default skins, from a client jar the launcher already has, or
/// else from the newest release's client jar (downloaded once, then removed).
/// Mojang's art is only ever read from Mojang's own files, never bundled.
pub async fn default_skins(http: &Http, paths: &Paths) -> Result<Vec<DefaultSkin>> {
    if let Some(v) = cached_default_skins(paths) { return Ok(v); }
    // Newest jars first.
    let mut jars: Vec<(std::time::SystemTime, std::path::PathBuf)> = std::fs::read_dir(paths.versions()).into_iter().flatten().flatten()
        .map(|e| paths.version_jar(&e.file_name().to_string_lossy()))
        .filter(|j| j.is_file())
        .map(|j| (std::fs::metadata(&j).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), j))
        .collect();
    jars.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, jar) in jars {
        if extract_default_skins(&jar, paths).unwrap_or(false) {
            if let Some(v) = cached_default_skins(paths) { return Ok(v); }
        }
    }
    let manifest = crate::install::version_manifest(http, paths).await?;
    let v = crate::install::load_version(http, paths, &manifest.latest.release).await?;
    let client = v.downloads.get("client").ok_or_else(|| Error::Other("Minecraft's download list has no client.".into()))?;
    let tmp = default_dir(paths).join("client.jar");
    let job = crate::download::Job::new(&client.url, &tmp).sha1(client.sha1.clone()).size(client.size);
    let r = async {
        crate::download::download_all(http, vec![job], 1, None).await?;
        extract_default_skins(&tmp, paths)
    }.await;
    let _ = std::fs::remove_file(&tmp);
    r?;
    cached_default_skins(paths).ok_or_else(|| Error::Other("Minecraft's default skins couldn't be found.".into()))
}

// ---------- library ----------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LibrarySkin {
    /// SHA-1 of the PNG; also its file name.
    pub id: String,
    pub name: String,
    pub variant: Variant,
    pub added: chrono::DateTime<chrono::Utc>,
    /// Mojang texture keys this skin became after uploading (Mojang re-encodes
    /// the PNG), so the current skin can be recognised.
    #[serde(default)]
    pub textures: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SkinLibrary {
    #[serde(default)]
    pub skins: Vec<LibrarySkin>,
}

fn valid_id(id: &str) -> bool { id.len() == 40 && id.chars().all(|c| c.is_ascii_hexdigit()) }

fn not_found() -> Error { Error::Other("That skin isn't in your library any more.".into()) }

impl SkinLibrary {
    fn index(paths: &Paths) -> std::path::PathBuf { paths.skins().join("index.json") }

    pub fn load(paths: &Paths) -> Self {
        std::fs::read(Self::index(paths)).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default()
    }

    pub fn save(&self, paths: &Paths) -> Result<()> {
        let dir = paths.skins();
        std::fs::create_dir_all(&dir).at(&dir)?;
        let tmp = dir.join("index.json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self).unwrap()).at(&tmp)?;
        std::fs::rename(&tmp, Self::index(paths)).at(Self::index(paths))
    }

    pub fn file(paths: &Paths, id: &str) -> Result<std::path::PathBuf> {
        if !valid_id(id) { return Err(not_found()); }
        Ok(paths.skins().join(format!("{id}.png")))
    }

    pub fn read(&self, paths: &Paths, id: &str) -> Result<Vec<u8>> {
        if !self.skins.iter().any(|s| s.id == id) { return Err(not_found()); }
        let f = Self::file(paths, id)?;
        std::fs::read(&f).map_err(|_| not_found())
    }

    pub fn get(&self, id: &str) -> Option<&LibrarySkin> { self.skins.iter().find(|s| s.id == id) }

    /// Add a skin (validated). The same picture is stored once: adding it again
    /// keeps the existing entry (and its name) but takes the new variant.
    /// Returns the entry and whether it was new. Call `save` afterwards.
    pub fn add(&mut self, paths: &Paths, png: &[u8], name: &str, variant: Variant) -> Result<(LibrarySkin, bool)> {
        validate_skin(png)?;
        let id = sha1_hex(png);
        if let Some(s) = self.skins.iter_mut().find(|s| s.id == id) {
            s.variant = variant;
            return Ok((s.clone(), false));
        }
        let f = Self::file(paths, &id)?;
        std::fs::create_dir_all(paths.skins()).at(paths.skins())?;
        std::fs::write(&f, png).at(&f)?;
        let name = name.trim();
        let entry = LibrarySkin {
            id, name: if name.is_empty() { "Skin".into() } else { name.chars().take(64).collect() },
            variant, added: chrono::Utc::now(), textures: vec![],
        };
        self.skins.insert(0, entry.clone());
        Ok((entry, true))
    }

    pub fn rename(&mut self, id: &str, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() { return Err(Error::Other("Give the skin a name.".into())); }
        let s = self.skins.iter_mut().find(|s| s.id == id).ok_or_else(not_found)?;
        s.name = name.chars().take(64).collect();
        Ok(())
    }

    pub fn set_variant(&mut self, id: &str, variant: Variant) -> Result<()> {
        self.skins.iter_mut().find(|s| s.id == id).ok_or_else(not_found)?.variant = variant;
        Ok(())
    }

    pub fn remove(&mut self, paths: &Paths, id: &str) -> Result<()> {
        let n = self.skins.len();
        self.skins.retain(|s| s.id != id);
        if self.skins.len() == n { return Err(not_found()); }
        let _ = std::fs::remove_file(Self::file(paths, id)?);
        Ok(())
    }

    /// Remember that skin `id`, uploaded, became Mojang texture `key`.
    pub fn note_texture(&mut self, id: &str, key: &str) {
        for s in &mut self.skins { s.textures.retain(|k| k != key); }
        if let Some(s) = self.skins.iter_mut().find(|s| s.id == id) { s.textures.push(key.to_string()); }
    }

    /// The library entry for the account's current skin: by Mojang texture key,
    /// or by the texture's own SHA-1 (skins imported from the account).
    pub fn current(&self, key: Option<&str>, texture_sha1: Option<&str>) -> Option<&LibrarySkin> {
        self.skins.iter().find(|s| key.is_some_and(|k| s.textures.iter().any(|t| t == k)))
            .or_else(|| self.skins.iter().find(|s| texture_sha1 == Some(s.id.as_str())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `PL_CLIENT_JAR=<path to a 1.19.3+ client jar> cargo test -p launcher-core real_jar -- --ignored`
    #[test]
    #[ignore]
    fn extracts_default_skins_from_a_real_jar() {
        let jar = std::env::var("PL_CLIENT_JAR").expect("PL_CLIENT_JAR");
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        assert!(extract_default_skins(std::path::Path::new(&jar), &paths).unwrap());
        assert_eq!(cached_default_skins(&paths).unwrap().len(), 18);
    }

    #[test]
    fn extracts_default_skins_from_a_jar() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        // A 64x64 PNG header is all validate_skin looks at.
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend(64u32.to_be_bytes()); png.extend(64u32.to_be_bytes()); png.extend([0u8; 8]);
        let jar = dir.path().join("client.jar");
        {
            let mut w = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
            for name in DEFAULT_SKINS { for f in ["wide", "slim"] {
                w.start_file(format!("assets/minecraft/textures/entity/player/{f}/{name}.png"), zip::write::SimpleFileOptions::default()).unwrap();
                std::io::Write::write_all(&mut w, &png).unwrap();
            } }
            w.finish().unwrap();
        }
        assert!(cached_default_skins(&paths).is_none());
        assert!(extract_default_skins(&jar, &paths).unwrap());
        let v = cached_default_skins(&paths).unwrap();
        assert_eq!(v.len(), 18);
        assert_eq!((v[0].name.as_str(), v[0].variant, v[1].variant), ("Steve", Variant::Classic, Variant::Slim));
        assert_eq!(v[17].name, "Zuri");
    }

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        b.extend(w.to_be_bytes());
        b.extend(h.to_be_bytes());
        b.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
        b
    }

    #[test]
    fn png_dimensions() {
        assert_eq!(png_size(&png(64, 64)), Some((64, 64)));
        assert_eq!(png_size(&png(300, 7)), Some((300, 7)));
        assert_eq!(png_size(b"GIF89a................"), None);
        assert_eq!(png_size(&png(64, 64)[..20]), None);
    }

    #[test]
    fn skin_validation() {
        assert!(validate_skin(&png(64, 64)).is_ok());
        assert!(validate_skin(&png(64, 32)).is_ok());
        let e = validate_skin(&png(128, 128)).unwrap_err().to_string();
        assert!(e.contains("128×128"), "{e}");
        assert!(validate_skin(&png(64, 48)).is_err());
        assert!(validate_skin(b"not a png at all, just text").unwrap_err().to_string().contains("isn't a PNG"));
        let mut big = png(64, 64);
        big.resize(MAX_SKIN_BYTES + 1, 0);
        assert!(validate_skin(&big).is_err());
    }

    #[test]
    fn variants() {
        assert_eq!(Variant::parse("SLIM"), Variant::Slim);
        assert_eq!(Variant::parse("CLASSIC"), Variant::Classic);
        assert_eq!(Variant::parse("whatever"), Variant::Classic);
        assert_eq!(serde_json::from_str::<Variant>("\"SLIM\"").unwrap(), Variant::Slim);
        assert_eq!(serde_json::to_string(&Variant::Slim).unwrap(), "\"slim\"");
    }

    #[test]
    fn texture_keys() {
        assert_eq!(texture_key("http://textures.minecraft.net/texture/1a4af718455d4aab528e7a61f86fa25e6a369d1768dcb13f7df319a713eb810b").as_deref(),
                   Some("1a4af718455d4aab528e7a61f86fa25e6a369d1768dcb13f7df319a713eb810b"));
        assert_eq!(texture_key("https://textures.minecraft.net/texture/../x"), Some("x".into()));
        assert_eq!(texture_key("https://textures.minecraft.net/texture/a.b"), None);
        assert_eq!(texture_key("https://textures.minecraft.net/"), None);
    }

    #[test]
    fn base64() {
        assert_eq!(base64_lite::encode(b""), "");
        assert_eq!(base64_lite::encode(b"f"), "Zg==");
        assert_eq!(base64_lite::encode(b"fo"), "Zm8=");
        assert_eq!(base64_lite::encode(b"foobar"), "Zm9vYmFy");
        assert!(data_url(b"\x89PNG").starts_with("data:image/png;base64,iVBORw"));
    }

    #[test]
    fn profile_parsing() {
        let p: McProfile = serde_json::from_str(r#"{"id":"abc","name":"Steve",
            "skins":[{"id":"s1","state":"ACTIVE","url":"http://textures.minecraft.net/texture/aa","textureKey":"aa","variant":"SLIM"}],
            "capes":[{"id":"c1","state":"INACTIVE","url":"http://textures.minecraft.net/texture/bb","alias":"Migrator"},
                     {"id":"c2","state":"ACTIVE","url":"http://textures.minecraft.net/texture/cc","alias":"Vanilla"}],
            "profileActions":{}}"#).unwrap();
        assert_eq!(p.active_skin().unwrap().variant.as_deref(), Some("SLIM"));
        assert_eq!(p.active_cape().unwrap().id, "c2");
        let p: McProfile = serde_json::from_str(r#"{"id":"abc","name":"Steve"}"#).unwrap();
        assert!(p.active_skin().is_none() && p.active_cape().is_none());
    }

    #[test]
    fn library_index() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        let mut lib = SkinLibrary::load(&paths);
        assert!(lib.skins.is_empty());

        let a = png(64, 64);
        let mut b = png(64, 32);
        b.push(1);
        let (ea, new) = lib.add(&paths, &a, "  Knight  ", Variant::Classic).unwrap();
        assert!(new);
        assert_eq!(ea.name, "Knight");
        assert_eq!(ea.id, sha1_hex(&a));
        assert!(paths.skins().join(format!("{}.png", ea.id)).exists());

        // Same picture again: deduped, keeps the name, takes the new variant.
        let (again, new) = lib.add(&paths, &a, "Other name", Variant::Slim).unwrap();
        assert!(!new);
        assert_eq!(again.name, "Knight");
        assert_eq!(lib.skins.len(), 1);
        assert_eq!(lib.get(&ea.id).unwrap().variant, Variant::Slim);

        let (eb, _) = lib.add(&paths, &b, "", Variant::Classic).unwrap();
        assert_eq!(eb.name, "Skin");
        assert_eq!(lib.skins[0].id, eb.id, "newest first");
        assert!(lib.add(&paths, &png(32, 32), "bad", Variant::Classic).is_err());

        lib.rename(&ea.id, "Paladin").unwrap();
        assert!(lib.rename(&ea.id, "   ").is_err());
        assert!(lib.rename("nope", "x").is_err());

        // Current skin by texture key, moving the key between entries.
        lib.note_texture(&ea.id, "k1");
        assert_eq!(lib.current(Some("k1"), None).unwrap().id, ea.id);
        lib.note_texture(&eb.id, "k1");
        assert_eq!(lib.current(Some("k1"), None).unwrap().id, eb.id);
        assert!(lib.get(&ea.id).unwrap().textures.is_empty());
        // ...or by the texture's own hash.
        assert_eq!(lib.current(Some("zz"), Some(&ea.id)).unwrap().id, ea.id);
        assert!(lib.current(None, None).is_none());

        lib.save(&paths).unwrap();
        let mut lib = SkinLibrary::load(&paths);
        assert_eq!(lib.skins.len(), 2);
        assert_eq!(lib.get(&ea.id).unwrap().name, "Paladin");
        assert_eq!(lib.read(&paths, &ea.id).unwrap(), a);

        lib.remove(&paths, &ea.id).unwrap();
        assert!(!paths.skins().join(format!("{}.png", ea.id)).exists());
        assert!(lib.remove(&paths, &ea.id).is_err());
        assert!(lib.read(&paths, &ea.id).is_err());
        assert!(SkinLibrary::file(&paths, "../../etc/passwd").is_err());
    }
}
