//! Parallel, verified downloads. Files are written to a temp name and renamed
//! into place only after the SHA-1 matches, so a crash never leaves a broken
//! file that looks valid.

use crate::error::IoCtx;
use crate::http::{net_err, Http};
use crate::paths::ensure_parent;
use crate::{Error, Result};
use futures::{StreamExt, TryStreamExt};
use sha1::{Digest, Sha1};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::io::AsyncWriteExt;

#[derive(Debug, Clone)]
pub struct Job {
    pub url: String,
    pub dest: PathBuf,
    pub sha1: Option<String>,
    pub size: Option<u64>,
    pub executable: bool,
    pub headers: Vec<(String, String)>,
    /// Checked as well as `sha1` when given (custom sources may list only one of them).
    pub sha512: Option<String>,
    /// Checked as well when given (Horizon's builds and registry pin SHA-256).
    pub sha256: Option<String>,
}

impl Job {
    pub fn new(url: impl Into<String>, dest: impl Into<PathBuf>) -> Self {
        Job { url: url.into(), dest: dest.into(), sha1: None, size: None, executable: false, headers: vec![], sha512: None, sha256: None }
    }
    pub fn sha1(mut self, s: Option<String>) -> Self { self.sha1 = s; self }
    pub fn sha512(mut self, s: Option<String>) -> Self { self.sha512 = s; self }
    pub fn sha256(mut self, s: Option<String>) -> Self { self.sha256 = s; self }
    pub fn size(mut self, s: Option<u64>) -> Self { self.size = s; self }
}

#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
pub struct Progress {
    pub done_files: usize,
    pub total_files: usize,
    pub done_bytes: u64,
    pub total_bytes: u64,
}

pub type ProgressFn = Arc<dyn Fn(Progress) + Send + Sync>;

pub fn sha1_file(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha1::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 { break; }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

/// Is the file already present and correct? Size is checked always (cheap);
/// SHA-1 only when `verify_hash` is set.
pub fn is_valid(job: &Job, verify_hash: bool) -> bool {
    let Ok(meta) = std::fs::metadata(&job.dest) else { return false };
    if let Some(size) = job.size && meta.len() != size { return false; }
    if verify_hash
        && let Some(expected) = &job.sha1 {
            return sha1_file(&job.dest).map(|h| h.eq_ignore_ascii_case(expected)).unwrap_or(false);
        }
    true
}

async fn fetch_one(http: &Http, job: &Job, bytes_done: &AtomicU64) -> Result<()> {
    ensure_parent(&job.dest).at(&job.dest)?;
    let tmp = job.dest.with_extension(format!(
        "{}part",
        job.dest.extension().map(|e| format!("{}.", e.to_string_lossy())).unwrap_or_default()
    ));
    let mut last_err = None;
    for attempt in 0..4u32 {
        if attempt > 0 { tokio::time::sleep(std::time::Duration::from_millis(500 * 2u64.pow(attempt))).await; }
        match try_fetch(http, job, &tmp, bytes_done).await {
            Ok(()) => return Ok(()),
            // Don't retry a 404 or a bad checksum from the same URL more than once.
            Err(e @ Error::Status { status: 401 | 403 | 404, .. }) => { let _ = tokio::fs::remove_file(&tmp).await; return Err(e) }
            Err(e) => last_err = Some(e),
        }
    }
    let _ = tokio::fs::remove_file(&tmp).await;
    Err(last_err.unwrap())
}

async fn try_fetch(http: &Http, job: &Job, tmp: &Path, bytes_done: &AtomicU64) -> Result<()> {
    let mut req = http.get(&job.url);
    for (k, v) in &job.headers { req = req.header(k, v); }
    let resp = req.send().await.map_err(|e| net_err(&job.url, e))?;
    let resp = Http::check(&job.url, resp).await?;
    let mut file = tokio::fs::File::create(tmp).await.at(tmp)?;
    let mut hasher = Sha1::new();
    let mut hasher512 = job.sha512.as_ref().map(|_| sha2::Sha512::new());
    let mut hasher256 = job.sha256.as_ref().map(|_| sha2::Sha256::new());
    let mut stream = resp.bytes_stream();
    let mut written = 0u64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| { bytes_done.fetch_sub(written, Ordering::Relaxed); net_err(&job.url, e) })?;
        hasher.update(&chunk);
        if let Some(h) = &mut hasher512 { h.update(&chunk); }
        if let Some(h) = &mut hasher256 { h.update(&chunk); }
        file.write_all(&chunk).await.at(tmp)?;
        written += chunk.len() as u64;
        bytes_done.fetch_add(chunk.len() as u64, Ordering::Relaxed);
    }
    file.flush().await.at(tmp)?;
    drop(file);
    if let Some(expected) = &job.sha1 {
        let actual = hex::encode(hasher.finalize());
        if !actual.eq_ignore_ascii_case(expected) {
            bytes_done.fetch_sub(written, Ordering::Relaxed);
            let _ = tokio::fs::remove_file(tmp).await;
            return Err(Error::Checksum { path: job.dest.clone(), expected: expected.clone(), actual });
        }
    }
    if let (Some(expected), Some(h)) = (&job.sha512, hasher512) {
        let actual = hex::encode(h.finalize());
        if !actual.eq_ignore_ascii_case(expected) {
            bytes_done.fetch_sub(written, Ordering::Relaxed);
            let _ = tokio::fs::remove_file(tmp).await;
            return Err(Error::Checksum { path: job.dest.clone(), expected: expected.clone(), actual });
        }
    }
    if let (Some(expected), Some(h)) = (&job.sha256, hasher256) {
        let actual = hex::encode(h.finalize());
        if !actual.eq_ignore_ascii_case(expected) {
            bytes_done.fetch_sub(written, Ordering::Relaxed);
            let _ = tokio::fs::remove_file(tmp).await;
            return Err(Error::Checksum { path: job.dest.clone(), expected: expected.clone(), actual });
        }
    }
    #[cfg(unix)]
    if job.executable {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(tmp, std::fs::Permissions::from_mode(0o755)).at(tmp)?;
    }
    tokio::fs::rename(tmp, &job.dest).await.at(&job.dest)?;
    Ok(())
}

/// Download every job, `concurrency` at a time, without stopping at the
/// first failure. Returns the failures as (job index, error).
pub async fn download_each(http: &Http, jobs: &[Job], concurrency: usize) -> Vec<(usize, Error)> {
    async fn one(http: &Http, n: usize, job: &Job, done: &AtomicU64) -> (usize, Result<()>) {
        if is_valid(job, true) { return (n, Ok(())); }
        (n, fetch_one(http, job, done).await)
    }
    let done = AtomicU64::new(0);
    let futs: Vec<_> = jobs.iter().enumerate().map(|(n, job)| one(http, n, job, &done)).collect();
    let results: Vec<(usize, Result<()>)> = futures::stream::iter(futs).buffer_unordered(concurrency.max(1)).collect().await;
    let mut failed: Vec<(usize, Error)> = results.into_iter().filter_map(|(n, r)| r.err().map(|e| (n, e))).collect();
    failed.sort_by_key(|(n, _)| *n);
    failed
}

/// Download everything that's missing, `concurrency` at a time.
pub async fn download_all(http: &Http, jobs: Vec<Job>, concurrency: usize, progress: Option<ProgressFn>) -> Result<()> {
    // De-duplicate by destination.
    let mut seen = std::collections::HashSet::new();
    let jobs: Vec<Job> = jobs.into_iter().filter(|j| seen.insert(j.dest.clone())).collect();
    let pending: Vec<Job> = jobs.into_iter().filter(|j| !is_valid(j, false)).collect();

    let total_files = pending.len();
    let total_bytes: u64 = pending.iter().filter_map(|j| j.size).sum();
    let done_files = Arc::new(AtomicUsize::new(0));
    let done_bytes = Arc::new(AtomicU64::new(0));
    let report = |p: &Option<ProgressFn>| {
        if let Some(cb) = p {
            cb(Progress {
                done_files: done_files.load(Ordering::Relaxed),
                total_files,
                done_bytes: done_bytes.load(Ordering::Relaxed),
                total_bytes,
            });
        }
    };
    report(&progress);

    futures::stream::iter(pending.into_iter().map(|job| {
        let done_files = done_files.clone();
        let done_bytes = done_bytes.clone();
        let progress = progress.clone();
        async move {
            fetch_one(http, &job, &done_bytes).await?;
            done_files.fetch_add(1, Ordering::Relaxed);
            if let Some(cb) = &progress {
                cb(Progress {
                    done_files: done_files.load(Ordering::Relaxed),
                    total_files,
                    done_bytes: done_bytes.load(Ordering::Relaxed),
                    total_bytes,
                });
            }
            Ok::<(), Error>(())
        }
    }))
    .buffer_unordered(concurrency.max(1))
    .try_collect::<Vec<()>>()
    .await?;
    Ok(())
}
