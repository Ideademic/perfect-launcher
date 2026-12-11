//! Horizon's signed lists (docs/security.md in horizon-rust/horizon, "Signed lists"):
//! `dist/releases.json` pins every offered build's files, `dist/registry.json` pins the
//! mod registry's index. Each is an envelope `{"payload": <base64>, "signatures": [...]}`,
//! every signature Ed25519 over `horizon dist v2 <kind>\n` + the payload, made with a key
//! the current roles file names. The roles chain starts at `roles-1.json` (built in),
//! signed by Horizon's root key (built in); `roles-<n+1>.json` is taken only when the
//! previous root signed it.
//!
//! A list is kept only when its `(epoch, seq)` is not below the one kept before (equal
//! only with identical bytes), so an older list can't be replayed. Dates never decide.
//! The keys and roles-1.json come from horizon-rust/horizon (LGPL-3.0-or-later):
//! `crates/horizon-release-sign/{root-keys.txt, roles-1.json, release-keys.txt}`.

use crate::error::IoCtx;
use crate::http::Http;
use crate::{Error, Result};
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

/// Where the lists and the files they pin are served from (`{tag}`, `{file}` filled in).
pub const DIST_BASE: &str = "https://dl.playhorizon.dev/{tag}/{file}";
/// The root key (threshold 1), as `root-keys.txt` has it.
const ROOT_KEYS: [&str; 1] = ["M552DlGPycMhcT7WEZ9xWhkUE+tAUO1KSNOx1sdQ9lU="];
const ROOT_THRESHOLD: usize = 1;
const ROLES_1: &[u8] = include_bytes!("roles-1.json");
/// The keys a build's `SHA256SUMS.sig` / `SHA256SUMS.v2.sig` is signed with (`release-keys.txt`).
pub const RELEASE_KEYS: [&str; 2] = [
    "MU4oiIQcCxkZvbwSjjXs7SySCuM6ywRQ3nGaJYZG0gw=",
    "m++JJAsVOqwwVfOArWR4yvwctB7mxJbeapvFs2ZcUfw=",
];
const MAX_ENVELOPE: usize = 4 << 20;
const MAX_ROLES: usize = 64 << 10;
/// Roles epochs followed in one refresh.
const MAX_STEPS: u64 = 16;

pub type PublicKey = [u8; 32];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Roles, Releases, Registry }

impl Kind {
    pub fn name(self) -> &'static str {
        match self { Kind::Roles => "roles", Kind::Releases => "releases", Kind::Registry => "registry" }
    }
    fn message(self, payload: &[u8]) -> Vec<u8> {
        let mut m = format!("horizon dist v2 {}\n", self.name()).into_bytes();
        m.extend_from_slice(payload);
        m
    }
}

/// Whether `signature` is `key`'s Ed25519 signature of `message`.
pub fn signed_by(key: &PublicKey, message: &[u8], signature: &[u8]) -> bool {
    use aws_lc_rs::signature::{UnparsedPublicKey, ED25519};
    UnparsedPublicKey::new(&ED25519, key).verify(message, signature).is_ok()
}

pub fn parse_key(text: &str) -> Option<PublicKey> {
    B64.decode(text.trim()).ok().and_then(|b| PublicKey::try_from(b.as_slice()).ok())
}

fn keys(list: &[String]) -> Vec<PublicKey> { list.iter().filter_map(|k| parse_key(k)).collect() }

#[derive(Deserialize)]
struct Envelope { payload: String, signatures: Vec<String> }

impl Envelope {
    fn parse(bytes: &[u8], cap: usize) -> std::result::Result<(Self, Vec<u8>), String> {
        if bytes.len() > cap { return Err("it is too large".into()); }
        let e: Envelope = serde_json::from_slice(bytes).map_err(|_| "it isn't a signed list".to_string())?;
        if e.signatures.len() > 16 { return Err("it has too many signatures".into()); }
        let payload = B64.decode(&e.payload).map_err(|_| "its payload isn't base64".to_string())?;
        Ok((e, payload))
    }
    /// How many of `keys` signed `kind`'s message (each key counted once).
    fn signers(&self, kind: Kind, payload: &[u8], keys: &[PublicKey]) -> usize {
        let message = kind.message(payload);
        let sigs: Vec<Vec<u8>> = self.signatures.iter().filter_map(|s| B64.decode(s).ok()).collect();
        keys.iter().filter(|k| sigs.iter().any(|s| signed_by(k, &message, s))).count()
    }
}

#[derive(Deserialize)]
struct Header { format: u64, role: String, epoch: u64, seq: u64, #[serde(default)] issued_at: Option<String> }

#[derive(Deserialize, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Floors { #[serde(default)] pub releases: u64, #[serde(default)] pub registry: u64 }

#[derive(Deserialize)]
struct RootBody { keys: Vec<String>, threshold: usize }
#[derive(Deserialize)]
struct RolesBody { root: RootBody, releases: Vec<String>, registry: Vec<String>, #[serde(default)] floors: Floors }

/// Trusted roles: which keys sign which list, from a verified roles file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Roles {
    pub epoch: u64,
    root: Vec<PublicKey>,
    threshold: usize,
    pub releases: Vec<PublicKey>,
    pub registry: Vec<PublicKey>,
    pub floors: Floors,
    pub bytes: Vec<u8>,
}

impl Roles {
    /// The built-in root as epoch 0: it trusts only `roles-1.json`.
    fn root() -> Roles {
        Roles { epoch: 0, root: ROOT_KEYS.iter().filter_map(|k| parse_key(k)).collect(), threshold: ROOT_THRESHOLD,
                releases: vec![], registry: vec![], floors: Floors::default(), bytes: vec![] }
    }

    /// `roles-<epoch + 1>.json`, once this root's threshold and its own root's signed it.
    pub fn next(&self, bytes: &[u8]) -> std::result::Result<Roles, String> {
        let (env, payload) = Envelope::parse(bytes, MAX_ROLES)?;
        if env.signers(Kind::Roles, &payload, &self.root) < self.threshold {
            return Err(format!("it lacks the signatures of roles epoch {}", self.epoch));
        }
        let head: Header = serde_json::from_slice(&payload).map_err(|e| format!("its header doesn't parse ({e})"))?;
        if head.format != 2 || head.role != "roles" { return Err("it isn't a roles file".into()); }
        if head.epoch != self.epoch + 1 { return Err(format!("it is epoch {}, not {}", head.epoch, self.epoch + 1)); }
        let body: RolesBody = serde_json::from_slice(&payload).map_err(|e| format!("its roles don't parse ({e})"))?;
        let root = keys(&body.root.keys);
        if body.root.threshold == 0 || body.root.threshold > root.len() { return Err("its root threshold is impossible".into()); }
        if env.signers(Kind::Roles, &payload, &root) < body.root.threshold { return Err("it lacks its own root's signatures".into()); }
        Ok(Roles { epoch: head.epoch, root, threshold: body.root.threshold, releases: keys(&body.releases), registry: keys(&body.registry),
                   floors: body.floors, bytes: bytes.to_vec() })
    }

    /// The roles the launcher starts from: the root's own `roles-1.json`.
    pub fn built_in() -> Roles {
        Roles::root().next(ROLES_1).expect("the built-in roles-1.json verifies with the built-in root key")
    }

    fn keys(&self, kind: Kind) -> &[PublicKey] {
        match kind { Kind::Releases => &self.releases, Kind::Registry => &self.registry, Kind::Roles => &[] }
    }
    fn floor(&self, kind: Kind) -> u64 {
        match kind { Kind::Releases => self.floors.releases, Kind::Registry => self.floors.registry, Kind::Roles => u64::MAX }
    }
}

/// A verified list.
#[derive(Clone, Debug)]
pub struct List { pub epoch: u64, pub seq: u64, pub issued_at: Option<String>, pub payload: Vec<u8>, pub bytes: Vec<u8> }

/// `bytes` as a `kind` list signed under `roles`.
pub fn check_list(kind: Kind, bytes: &[u8], roles: &Roles) -> std::result::Result<List, String> {
    let (env, payload) = Envelope::parse(bytes, MAX_ENVELOPE)?;
    if env.signers(kind, &payload, roles.keys(kind)) == 0 {
        return Err(format!("no {} key of epoch {} signed it", kind.name(), roles.epoch));
    }
    let head: Header = serde_json::from_slice(&payload).map_err(|e| format!("its header doesn't parse ({e})"))?;
    if head.format != 2 || head.role != kind.name() { return Err(format!("it isn't a {} list", kind.name())); }
    if head.epoch != roles.epoch { return Err(format!("it is from epoch {}, not the current {}", head.epoch, roles.epoch)); }
    if head.seq < roles.floor(kind) { return Err("it is older than the lists still accepted".into()); }
    Ok(List { epoch: head.epoch, seq: head.seq, issued_at: head.issued_at, payload, bytes: bytes.to_vec() })
}

/// `fresh` given the list kept before: it may not go back, and the same `(epoch, seq)` must be the same bytes.
pub fn accept(fresh: &List, kept: Option<&List>) -> std::result::Result<(), String> {
    let Some(k) = kept else { return Ok(()) };
    if (fresh.epoch, fresh.seq) < (k.epoch, k.seq) { return Err("it is older than the list already checked".into()); }
    if (fresh.epoch, fresh.seq) == (k.epoch, k.seq) && fresh.bytes != k.bytes { return Err("it differs from the list already checked".into()); }
    Ok(())
}

/// `base` filled in for one fetch, each part percent-encoded so list data is never URL syntax.
pub fn fill(base: &str, tag: &str, file: &str) -> String {
    let part = |t: &str| -> String {
        t.bytes().map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'@' | b'+' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        }).collect()
    };
    base.replace("{tag}", &part(tag)).replace("{file}", &part(file))
}

// ---------- the bodies ----------

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct File { pub name: String, pub sha256: String, pub size: u64 }

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Tag { pub tag: String, #[serde(default)] pub title: String, #[serde(default)] pub sums: String, #[serde(default)] pub files: Vec<File> }

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Object { pub sha256: String, pub size: u64, #[serde(default)] pub date: String }

/// `dist/releases.json`'s body.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Default)]
pub struct Releases {
    #[serde(default)] pub tags: Vec<Tag>,
    #[serde(default)] pub objects: BTreeMap<String, Object>,
    #[serde(default)] pub bases: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Pin { pub sha256: String, pub size: u64 }

/// `dist/registry.json`'s body.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Registry { pub index: Pin, #[serde(default)] pub bases: Vec<String> }

fn https_bases(bases: &[String]) -> Vec<String> {
    let mut v: Vec<String> = bases.iter().filter(|b| b.starts_with("https://") && b.contains("{tag}") && b.contains("{file}")).cloned().collect();
    if v.is_empty() { v.push(DIST_BASE.into()); }
    v
}

impl Releases { pub fn bases(&self) -> Vec<String> { https_bases(&self.bases) } }
impl Registry { pub fn bases(&self) -> Vec<String> { https_bases(&self.bases) } }

// ---------- the record kept on disk ----------

/// Keeps the newest verified roles and lists in `<data>/horizon/lists/`.
pub struct Store { pub dir: PathBuf }

impl Store {
    pub fn new(dir: impl Into<PathBuf>) -> Self { Store { dir: dir.into() } }

    fn read(&self, name: &str) -> Option<Vec<u8>> { std::fs::read(self.dir.join(name)).ok() }
    fn write(&self, name: &str, bytes: &[u8]) -> Result<()> {
        std::fs::create_dir_all(&self.dir).at(&self.dir)?;
        let f = self.dir.join(name);
        let tmp = f.with_extension("part");
        std::fs::write(&tmp, bytes).at(&tmp)?;
        std::fs::rename(&tmp, &f).at(&f)
    }

    /// The roles kept (verified again from the built-in ones up), or the built-in ones.
    pub fn roles(&self) -> Roles {
        let mut roles = Roles::built_in();
        if let Some(chain) = self.read("roles-chain.json").and_then(|b| serde_json::from_slice::<Vec<String>>(&b).ok()) {
            for r in chain {
                let Ok(bytes) = B64.decode(r) else { break };
                match roles.next(&bytes) { Ok(n) => roles = n, Err(_) => break }
            }
        }
        roles
    }

    fn save_chain(&self, added: &[Vec<u8>]) -> Result<()> {
        let mut chain: Vec<String> = self.read("roles-chain.json").and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        chain.extend(added.iter().map(|b| B64.encode(b)));
        self.write("roles-chain.json", &serde_json::to_vec(&chain).unwrap())
    }

    /// The `kind` list kept, when it still verifies under `roles`.
    pub fn kept(&self, kind: Kind, roles: &Roles) -> Option<List> {
        let bytes = self.read(&format!("{}.json", kind.name()))?;
        check_list(kind, &bytes, roles).ok()
    }

    /// Fetch newer roles and the `kind` list from Horizon; keep it when it verifies and doesn't go back.
    /// Falls back to the kept list (with the reason) when the fetch fails.
    pub async fn refresh(&self, http: &Http, kind: Kind) -> Result<List> {
        let mut roles = self.roles();
        let mut added = vec![];
        for _ in 0..MAX_STEPS {
            let url = fill(DIST_BASE, "dist", &format!("roles-{}.json", roles.epoch + 1));
            let Ok(bytes) = fetch_capped(http, &url, MAX_ROLES).await else { break };
            match roles.next(&bytes) { Ok(n) => { roles = n; added.push(bytes); } Err(_) => break }
        }
        if !added.is_empty() { self.save_chain(&added)?; }
        let kept = self.kept(kind, &roles);
        let url = fill(DIST_BASE, "dist", &format!("{}.json", kind.name()));
        let fresh = match fetch_capped(http, &url, MAX_ENVELOPE).await {
            Ok(bytes) => check_list(kind, &bytes, &roles).and_then(|l| accept(&l, kept.as_ref()).map(|_| l)),
            Err(e) => Err(e.to_string()),
        };
        match (fresh, kept) {
            (Ok(l), _) => { self.write(&format!("{}.json", kind.name()), &l.bytes)?; Ok(l) }
            (Err(_), Some(k)) => Ok(k),
            (Err(e), None) => Err(Error::Other(format!("Horizon's signed {} list couldn't be checked: {e}", kind.name()))),
        }
    }
}

/// `url`'s body, refused past `cap` bytes.
pub async fn fetch_capped(http: &Http, url: &str, cap: usize) -> Result<Vec<u8>> {
    let bytes = http.get_bytes(url).await?;
    if bytes.len() > cap { return Err(Error::Other(format!("{url} is larger than expected."))); }
    Ok(bytes)
}

/// Check a build's `SHA256SUMS` against its signature file (one base64 Ed25519 signature
/// per line over `horizon release <tag>\n` + the sums, by a release key). Returns the
/// (file name, sha256) pairs it lists.
pub fn verify_sums(tag: &str, sums: &[u8], signature: &str) -> std::result::Result<Vec<(String, String)>, String> {
    let keys: Vec<PublicKey> = RELEASE_KEYS.iter().filter_map(|k| parse_key(k)).collect();
    let mut message = format!("horizon release {tag}\n").into_bytes();
    message.extend_from_slice(sums);
    let ok = signature.lines().filter_map(|l| B64.decode(l.trim()).ok()).any(|s| keys.iter().any(|k| signed_by(k, &message, &s)));
    if !ok { return Err(format!("the checksums of {tag} aren't signed by a Horizon release key")); }
    Ok(parse_sums(sums))
}

/// `sha256sum`-style lines: "<hex>  <name>".
pub fn parse_sums(sums: &[u8]) -> Vec<(String, String)> {
    String::from_utf8_lossy(sums).lines().filter_map(|l| {
        let (hex, name) = l.split_once(char::is_whitespace)?;
        Some((name.trim().trim_start_matches('*').to_string(), hex.trim().to_ascii_lowercase()))
    }).collect()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(bytes))
}

pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    use sha2::Digest;
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut h = sha2::Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 { break; }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_roles_verify() {
        let r = Roles::built_in();
        assert_eq!(r.epoch, 1);
        assert_eq!(r.releases.len(), 1);
        assert_eq!(r.registry.len(), 1);
        // A changed roles file doesn't.
        let mut bad = ROLES_1.to_vec();
        let i = bad.iter().position(|b| *b == b'"').unwrap() + 20;
        bad[i] ^= 1;
        assert!(Roles::root().next(&bad).is_err());
    }

    #[test]
    fn lists_go_forward_only() {
        let a = List { epoch: 1, seq: 5, issued_at: None, payload: vec![], bytes: b"a".to_vec() };
        let b = List { epoch: 1, seq: 6, issued_at: None, payload: vec![], bytes: b"b".to_vec() };
        assert!(accept(&b, Some(&a)).is_ok());
        assert!(accept(&a, Some(&b)).is_err());
        assert!(accept(&a, Some(&a)).is_ok());
        let a2 = List { bytes: b"x".to_vec(), ..a.clone() };
        assert!(accept(&a2, Some(&a)).is_err());
    }

    #[test]
    fn fill_encodes_parts() {
        assert_eq!(fill(DIST_BASE, "dist", "releases.json"), "https://dl.playhorizon.dev/dist/releases.json");
        assert_eq!(fill(DIST_BASE, "a/b", "c d"), "https://dl.playhorizon.dev/a%2Fb/c%20d");
    }

    #[test]
    fn sums_parse() {
        let s = parse_sums(b"abc  horizon-linux-x86_64.tar.gz\nDEF *sdk.json\n");
        assert_eq!(s, [("horizon-linux-x86_64.tar.gz".to_string(), "abc".to_string()), ("sdk.json".to_string(), "def".to_string())]);
    }
}
