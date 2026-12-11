//! Identify files the person added by hand (and unidentified modpack files) on
//! both sites, so they get updates and icons like anything installed here:
//! Modrinth by SHA-1 (`/version_files`), CurseForge by its fingerprint
//! (`/fingerprints/432`, MurmurHash2 with seed 1 over the file's bytes minus
//! whitespace bytes 9, 10, 13 and 32).
//!
//! Results are cached per file in `instances/<id>/.perfectlauncher/identify.json`
//! (by path, size and modification time), so looking again is cheap.

use super::{curseforge, modrinth, Content, Installed, Kind, Manifest, Source};
use crate::error::IoCtx;
use crate::instance::Instance;
use crate::paths::Paths;
use crate::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

/// CurseForge's file fingerprint: 32-bit MurmurHash2, seed 1, over the bytes
/// with tabs, newlines, carriage returns and spaces left out.
pub fn curseforge_fingerprint(bytes: &[u8]) -> u32 {
    let data: Vec<u8> = bytes.iter().copied().filter(|b| !matches!(b, 9 | 10 | 13 | 32)).collect();
    murmur2(&data, 1)
}

fn murmur2(data: &[u8], seed: u32) -> u32 {
    const M: u32 = 0x5bd1_e995;
    let mut h: u32 = seed ^ (data.len() as u32);
    let (chunks, rest) = data.as_chunks::<4>();
    for c in chunks {
        let mut k = u32::from_le_bytes(*c);
        k = k.wrapping_mul(M);
        k ^= k >> 24;
        k = k.wrapping_mul(M);
        h = h.wrapping_mul(M) ^ k;
    }
    if !rest.is_empty() {
        if rest.len() >= 3 { h ^= (rest[2] as u32) << 16; }
        if rest.len() >= 2 { h ^= (rest[1] as u32) << 8; }
        h ^= rest[0] as u32;
        h = h.wrapping_mul(M);
    }
    h ^= h >> 13;
    h = h.wrapping_mul(M);
    h ^= h >> 15;
    h
}

/// What's known about one file, keyed by path in the cache.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Seen { size: u64, mtime: i64, sha1: String, fingerprint: u32, #[serde(default)] checked: bool, #[serde(default)] sha512: String }

#[derive(Debug, Default, Serialize, Deserialize)]
struct Cache { files: HashMap<String, Seen> }

fn cache_file(paths: &Paths, inst: &Instance) -> std::path::PathBuf {
    paths.instance_dir(&inst.id).join(".perfectlauncher").join("identify.json")
}

fn stamp(p: &Path) -> Option<(u64, i64)> {
    let m = std::fs::metadata(p).ok()?;
    let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64;
    Some((m.len(), t))
}

/// What identifying found.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Identified {
    /// Files now tracked, as their new manifest entries.
    pub items: Vec<Installed>,
    /// Per-site problems (e.g. no CurseForge key); the other site still counts.
    pub notices: Vec<String>,
}

/// A match on one site.
struct Match { source: Source, project: String, version: String, version_name: String, title: String, requires: Vec<String> }

impl Match {
    fn of(source: &Source, k: &modrinth::Known) -> Match {
        Match { source: source.clone(), project: k.project_id.clone(), version: k.version_id.clone(), version_name: k.version_name.clone(), title: k.title.clone(), requires: k.requires.clone() }
    }
}

impl Content {
    /// Identify untracked content files and unidentified pack files of `inst`.
    /// `force` looks again at files that weren't found before.
    pub async fn identify_local(&self, paths: &Paths, inst: &Instance, force: bool) -> Result<Identified> {
        let game = inst.game_dir(paths);
        let manifest = Manifest::load(paths, inst);
        // Untracked files, plus tracked ones nobody could identify (from a modpack).
        let mut wanted: Vec<(String, Kind)> = manifest.local_files(paths, inst).into_iter()
            .filter(|f| game.join(&f.path).is_file()).map(|f| (f.path, f.kind)).collect();
        wanted.extend(manifest.items.iter().filter(|i| i.project_id.is_empty()).map(|i| (i.path.clone(), i.kind)));
        let mut cache: Cache = std::fs::read(cache_file(paths, inst)).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default();
        cache.files.retain(|p, _| wanted.iter().any(|(w, _)| w == p));

        // Hash what changed since last time; skip files already looked up unless forced.
        let mut ask: Vec<(String, Kind, Seen)> = vec![];
        for (rel, kind) in &wanted {
            let full = game.join(rel);
            let Some((size, mtime)) = stamp(&full) else { continue };
            let seen = match cache.files.get(rel) {
                // (Caches from before custom sources have no SHA-512: hash those again.)
                Some(s) if s.size == size && s.mtime == mtime && !s.sha512.is_empty() => s.clone(),
                old => {
                    let Ok(bytes) = std::fs::read(&full) else { continue };
                    use sha2::Digest as _;
                    let checked = old.is_some_and(|o| o.size == size && o.mtime == mtime && o.checked);
                    Seen { size, mtime, sha1: crate::skins::sha1_hex(&bytes), fingerprint: curseforge_fingerprint(&bytes), checked,
                           sha512: hex::encode(sha2::Sha512::digest(&bytes)) }
                }
            };
            if force || !seen.checked { ask.push((rel.clone(), *kind, seen.clone())); }
            cache.files.insert(rel.clone(), seen);
        }

        let mut out = Identified::default();
        if !ask.is_empty() {
            let mut found: HashMap<String, Match> = HashMap::new();
            // Each enabled source in priority order, asking only about files not found yet.
            for src in &self.order {
                let rest: Vec<&(String, Kind, Seen)> = ask.iter().filter(|(r, ..)| !found.contains_key(r)).collect();
                if rest.is_empty() { break; }
                match src {
                    Source::Modrinth => match modrinth::identify(&self.http, &rest.iter().map(|(_, _, s)| s.sha1.clone()).collect::<Vec<_>>()).await {
                        Ok(known) => for (rel, _, s) in rest {
                            if let Some(k) = known.get(&s.sha1) { found.insert(rel.clone(), Match::of(src, k)); }
                        },
                        Err(e) => out.notices.push(super::prefixed("Modrinth", e)),
                    },
                    // No key: the other sources are enough; nothing to report.
                    Source::CurseForge => if let Ok(cf) = self.cf() {
                        match cf.fingerprints(&rest.iter().map(|(_, _, s)| s.fingerprint).collect::<Vec<_>>()).await {
                            Ok(known) => for (rel, _, s) in rest {
                                if let Some(k) = known.get(&s.fingerprint) {
                                    found.insert(rel.clone(), Match { source: Source::CurseForge, project: k.project_id.clone(), version: k.version_id.clone(),
                                        version_name: k.version_name.clone(), title: k.title.clone(), requires: k.requires.clone() });
                                }
                            },
                            Err(e) => out.notices.push(super::prefixed("CurseForge", e)),
                        }
                    },
                    // Horizon's registry pins SHA-256, which these files aren't looked up by.
                    Source::Horizon => {}
                    // Custom sources: their cached files' hashes, no request per file.
                    Source::Custom(id) => match self.snapshot(id).await {
                        Ok(snap) => {
                            let index = snap.hashes();
                            for (rel, _, s) in rest {
                                if let Some(k) = snap.known(&index, &[&s.sha1, &s.sha512]) { found.insert(rel.clone(), Match::of(src, &k)); }
                            }
                        }
                        Err(e) => out.notices.push(super::prefixed(&self.name_of(src), e)),
                    },
                }
            }
            // Only mark files as looked up when the sites answered.
            if out.notices.is_empty() {
                for (rel, ..) in &ask { if let Some(s) = cache.files.get_mut(rel) { s.checked = true; } }
            }
            // Record the matches, one entry per path and per project.
            let mut m = Manifest::load(paths, inst);
            for (rel, kind, _) in &ask {
                let Some(f) = found.remove(rel) else { continue };
                if m.items.iter().any(|i| i.source == f.source && i.project_id == f.project && i.kind == *kind && i.path != *rel) { continue; }
                let old = m.items.iter().find(|i| i.path == *rel).cloned();
                let item = Installed {
                    source: f.source, project_id: f.project, version_id: f.version, version_name: f.version_name,
                    title: if f.title.is_empty() { old.as_ref().map(|o| o.title.clone()).unwrap_or_else(|| file_title(rel)) } else { f.title },
                    kind: *kind, path: rel.clone(), dependency: old.as_ref().is_some_and(|o| o.dependency),
                    locked: old.as_ref().is_some_and(|o| o.locked), icon: None, requires: f.requires, over_pack: false,
                };
                m.put(item.clone());
                out.items.push(item);
            }
            if !out.items.is_empty() { m.save(paths, inst)?; }
        }
        let f = cache_file(paths, inst);
        crate::paths::ensure_parent(&f).at(&f)?;
        std::fs::write(&f, serde_json::to_vec(&cache).unwrap()).at(&f)?;
        Ok(out)
    }
}

fn file_title(rel: &str) -> String {
    rel.rsplit('/').next().unwrap_or(rel).trim_end_matches(".disabled").to_string()
}

impl curseforge::Client<'_> {
    /// Files CurseForge knows by fingerprint: fingerprint → what it is.
    pub(crate) async fn fingerprints(&self, fps: &[u32]) -> Result<HashMap<u32, curseforge::KnownFile>> {
        curseforge::fingerprints(self, fps).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprints_match_curseforge() {
        // Murmur2 (seed 1) reference values, and whitespace being ignored.
        assert_eq!(murmur2(b"", 1), 0x5bd1_5e36);
        assert_eq!(curseforge_fingerprint(b"a b\tc\r\nd"), curseforge_fingerprint(b"abcd"));
        assert_ne!(curseforge_fingerprint(b"abcd"), curseforge_fingerprint(b"abce"));
    }

    /// `PL_CF_KEY=<key> PL_CF_JAR=<a jar on CurseForge> cargo test -p launcher-core cf_live -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn cf_live_lookup() {
        let key = std::env::var("PL_CF_KEY").unwrap();
        let bytes = std::fs::read(std::env::var("PL_CF_JAR").unwrap()).unwrap();
        let fp = curseforge_fingerprint(&bytes);
        let http = crate::http::Http::new();
        let c = curseforge::Client { http: &http, key: &key };
        let r = c.fingerprints(&[fp]).await.unwrap();
        let k = r.get(&fp).expect("CurseForge knows the file");
        assert!(!k.title.is_empty() && !k.project_id.is_empty(), "{} {}", k.title, k.project_id);
    }

    /// `PL_CF_JAR=<a mod jar from CurseForge> PL_CF_FP=<its fingerprint from the CurseForge API> cargo test -p launcher-core cf_real -- --ignored`
    #[test]
    #[ignore]
    fn cf_real_fingerprint() {
        let bytes = std::fs::read(std::env::var("PL_CF_JAR").unwrap()).unwrap();
        let want: u32 = std::env::var("PL_CF_FP").unwrap().parse().unwrap();
        assert_eq!(curseforge_fingerprint(&bytes), want);
    }
}
