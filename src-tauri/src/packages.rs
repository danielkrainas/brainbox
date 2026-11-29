//! Module packages: a module whose files come as one zip.
//!
//! ```json
//! { "id": "shapes", "type": "html", "entry": "index.html",
//!   "package": { "url": "shapes.zip", "sha256": "…", "size": 1234567 } }
//! ```
//!
//! (`"package": "shapes.zip"` is short for `{ "url": "shapes.zip" }`.)
//! `entry` is then a path inside the zip. The zip is downloaded once (resuming
//! if interrupted), checked against `sha256` when there is one, and unpacked
//! into `cache/packages/<sourceId>/<moduleId>/<key>/`. The module's files are
//! served from there, so the whole module works offline once it's unpacked.
//!
//! The cache key is the `sha256` if given, otherwise a hash of the URL and the
//! module's `version` (or, for a zip on disk, its size and modification time).
//! Publishing a new zip under the same URL without a `sha256` therefore needs
//! a new `version`. Once a new copy is unpacked, older ones are deleted.
//!
//! Assigned modules' packages are fetched in the background
//! ([`prefetch_assigned`]), so a student can use them without a connection.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter};

use crate::download::{self, DownloadSink};
use crate::error::{Error, Result};
use crate::location::Location;
use crate::module::Module;
use crate::state::state;

/// Where a module's zip is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "PackageSpec")]
pub struct Package {
    pub url: String,
    /// Lowercase hex sha256 of the zip, checked after downloading.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// Size in bytes, for showing before downloading.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum PackageSpec {
    Url(String),
    Full {
        url: String,
        #[serde(default)]
        sha256: Option<String>,
        #[serde(default)]
        size: Option<u64>,
    },
}

impl From<PackageSpec> for Package {
    fn from(s: PackageSpec) -> Self {
        match s {
            PackageSpec::Url(url) => Package { url, sha256: None, size: None },
            PackageSpec::Full { url, sha256, size } => Package { url, sha256: sha256.map(|h| h.trim().to_ascii_lowercase()), size },
        }
    }
}

impl Package {
    pub fn validate(&self, what: &str) -> Result<()> {
        if self.url.trim().is_empty() {
            return Err(Error::msg(format!("{what}: \"package\" has no url")));
        }
        if let Some(h) = &self.sha256 {
            if h.len() != 64 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(Error::msg(format!("{what}: the package's sha256 must be 64 hex characters")));
            }
        }
        Ok(())
    }
}

/// A path inside a package: relative, with no `..`, `\` or `:`.
pub fn check_inner_path(p: &str) -> bool {
    let parts: Vec<&str> = p.split('/').filter(|s| !s.is_empty() && *s != ".").collect();
    !p.starts_with('/') && !parts.is_empty() && !parts.iter().any(|s| *s == ".." || s.contains('\\') || s.contains(':') || s.contains('\0'))
}

/// The folder a module's packages are unpacked into.
fn module_dir(cache: &Path, source_id: &str, module_id: &str) -> PathBuf {
    cache.join("packages").join(source_id).join(module_id)
}

/// The cache key for this copy of the package (see the module docs).
fn cache_key(m: &Module, pkg: &Package, loc: &Location) -> String {
    if let Some(h) = &pkg.sha256 {
        return h[..32].to_string();
    }
    let mut hasher = Sha256::new();
    hasher.update(loc.display().as_bytes());
    hasher.update(b"\n");
    match loc {
        Location::Remote(_) => hasher.update(m.version.as_bytes()),
        Location::Local(p) => {
            if let Ok(md) = std::fs::metadata(p) {
                let mtime = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
                hasher.update(format!("{}:{mtime}", md.len()).as_bytes());
            }
        }
    }
    hex::encode(hasher.finalize())[..32].to_string()
}

/// One download/unpack per package at a time.
fn lock_for(dir: &Path) -> Arc<tokio::sync::Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    LOCKS.get_or_init(Default::default).lock().unwrap().entry(dir.to_path_buf()).or_default().clone()
}

/// Whether this copy of the package is already unpacked.
fn is_ready(cache: &Path, source_id: &str, m: &Module, pkg: &Package, loc: &Location) -> bool {
    module_dir(cache, source_id, &m.id).join(cache_key(m, pkg, loc)).is_dir()
}

/// Download progress for the UI: `package://progress` with
/// `{ id, done, total }` (bytes; `total` is null when unknown).
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    id: String,
    done: u64,
    total: Option<u64>,
}

struct Sink<'a> {
    app: &'a AppHandle,
    p: Progress,
    last: Instant,
}

impl Sink<'_> {
    fn emit(&mut self, force: bool) {
        if force || self.last.elapsed() > Duration::from_millis(200) {
            self.last = Instant::now();
            let _ = self.app.emit("package://progress", self.p.clone());
        }
    }
}

impl DownloadSink for Sink<'_> {
    fn set_total(&mut self, total: u64) {
        self.p.total = Some(total);
        self.emit(true);
    }
    fn add_bytes(&mut self, n: u64) {
        self.p.done += n;
        self.emit(false);
    }
    fn resume_from(&mut self, n: u64) {
        self.p.done = n;
    }
    fn finished(&mut self) {
        self.emit(true);
    }
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    std::io::copy(&mut f, &mut h)?;
    Ok(hex::encode(h.finalize()))
}

/// The folder a module's package is unpacked in, downloading and unpacking
/// it first if needed. `key` is the module's `<sourceId>:<moduleId>`.
pub async fn ensure(app: &AppHandle, key: &str, source_id: &str, m: &Module, pkg: &Package, loc: &Location) -> Result<PathBuf> {
    let st = state(app);
    let dir = module_dir(&st.paths.cache, source_id, &m.id);
    let ck = cache_key(m, pkg, loc);
    let out = dir.join(&ck);
    if out.is_dir() {
        return Ok(out);
    }
    let lock = lock_for(&dir);
    let _guard = lock.lock().await;
    if out.is_dir() {
        return Ok(out);
    }
    std::fs::create_dir_all(&dir)?;
    let never = AtomicBool::new(false);

    // Get the zip onto disk (a local one is used where it is).
    let (zip, downloaded) = match loc {
        Location::Local(p) => (p.clone(), false),
        Location::Remote(u) => {
            let part = dir.join(format!("{ck}.zip"));
            log::info!("package {key}: downloading {u}");
            let mut sink = Sink { app, p: Progress { id: key.to_string(), done: 0, total: pkg.size }, last: Instant::now() };
            let got = download::download(&st.client, loc, &part, &never, &mut sink)
                .await
                .map_err(|e| Error::msg(format!("Couldn't download this module: {e}")))?;
            if pkg.sha256.as_ref().is_some_and(|want| *want != got) {
                let _ = std::fs::remove_file(&part);
                return Err(Error::msg("The module's download didn't match its checksum. Try again later, or ask the catalog's publisher."));
            }
            (part, true)
        }
    };
    if !downloaded {
        if let Some(want) = &pkg.sha256 {
            let z = zip.clone();
            let got = tauri::async_runtime::spawn_blocking(move || sha256_file(&z)).await.map_err(|e| Error::msg(e.to_string()))??;
            if *want != got {
                return Err(Error::msg("The module's package doesn't match its checksum."));
            }
        }
    }

    // Unpack next to the final folder, then move it into place.
    let tmp = dir.join(format!("{ck}.tmp"));
    let _ = std::fs::remove_dir_all(&tmp);
    let (z, t) = (zip.clone(), tmp.clone());
    let res = tauri::async_runtime::spawn_blocking(move || download::extract(&z, &t, &AtomicBool::new(false), |_, _| {}))
        .await
        .map_err(|e| Error::msg(e.to_string()))?;
    if let Err(e) = res {
        let _ = std::fs::remove_dir_all(&tmp);
        if downloaded {
            let _ = std::fs::remove_file(&zip);
        }
        return Err(Error::msg(format!("Couldn't unpack this module: {e}")));
    }
    std::fs::rename(&tmp, &out)?;
    if downloaded {
        let _ = std::fs::remove_file(&zip);
    }
    // Older copies (and leftovers) of this module's package.
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            if e.file_name() != ck.as_str() {
                let p = e.path();
                let _ = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
            }
        }
    }
    log::info!("package {key}: ready");
    let _ = app.emit("package://ready", key);
    Ok(out)
}

/// Fetch the packages of every assigned module that isn't unpacked yet, one
/// at a time, in the background. Failures are logged; the player tries again
/// when the module is opened.
pub fn prefetch_assigned(app: &AppHandle) {
    static RUNNING: AtomicBool = AtomicBool::new(false);
    static AGAIN: AtomicBool = AtomicBool::new(false);
    if RUNNING.swap(true, Ordering::SeqCst) {
        AGAIN.store(true, Ordering::SeqCst);
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            AGAIN.store(false, Ordering::SeqCst);
            for (key, sid, m, pkg, loc) in wanted(&app) {
                if let Err(e) = ensure(&app, &key, &sid, &m, &pkg, &loc).await {
                    log::warn!("package {key}: {e}");
                }
            }
            if !AGAIN.load(Ordering::SeqCst) {
                break;
            }
        }
        RUNNING.store(false, Ordering::SeqCst);
    });
}

type Wanted = (String, String, Module, Package, Location);

/// Assigned package modules of loaded catalogs that aren't unpacked yet.
fn wanted(app: &AppHandle) -> Vec<Wanted> {
    let st = state(app);
    let keys: HashSet<String> = st.assignments.lock().unwrap().students.values().flatten().map(|a| a.id.clone()).collect();
    let mut out = Vec::new();
    for key in keys {
        let Some((m, base)) = st.module_and_base(&key) else { continue };
        let Some(pkg) = m.package.clone() else { continue };
        let Ok(loc) = Location::parse(&pkg.url, Some(&base)) else { continue };
        let Some((sid, _)) = crate::util::split_key(&key) else { continue };
        if !is_ready(&st.paths.cache, sid, &m, &pkg, &loc) {
            out.push((key.clone(), sid.to_string(), m, pkg, loc));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(json: &str) -> Module {
        crate::catalog::parse(format!(r#"{{"modules":[{json}]}}"#).as_bytes()).unwrap().modules.remove(0)
    }

    #[test]
    fn package_shorthand_and_full_form() {
        let m = module(r#"{"id":"a","title":"A","type":"html","entry":"index.html","package":"a.zip"}"#);
        assert_eq!(m.package, Some(Package { url: "a.zip".into(), sha256: None, size: None }));
        let h = "AB".repeat(32);
        let m = module(&format!(r#"{{"id":"a","title":"A","type":"html","entry":"web/index.html","package":{{"url":"a.zip","sha256":"{h}","size":10}}}}"#));
        assert_eq!(m.package.as_ref().unwrap().sha256.as_deref(), Some("ab".repeat(32).as_str()));
    }

    #[test]
    fn rejects_bad_packages() {
        let bad = |json: &str| crate::catalog::parse(format!(r#"{{"modules":[{json}]}}"#).as_bytes()).is_err();
        assert!(bad(r#"{"id":"a","title":"A","type":"html","entry":"index.html","package":{"url":"a.zip","sha256":"abc"}}"#), "short hash");
        assert!(bad(r#"{"id":"a","title":"A","type":"html","entry":"../x.html","package":"a.zip"}"#), "entry leaves the zip");
        assert!(bad(r#"{"id":"a","title":"A","type":"html","entry":"/x.html","package":"a.zip"}"#), "absolute entry");
        assert!(bad(r#"{"id":"a","title":"A","type":"external","entry":"x.html","package":"a.zip"}"#), "external");
        assert!(bad(r#"{"id":"a","title":"A","type":"html","entry":"x.html","package":" "}"#), "blank url");
    }

    #[test]
    fn cache_keys() {
        let m = module(r#"{"id":"a","title":"A","type":"html","entry":"index.html","package":"a.zip","version":"1"}"#);
        let pkg = m.package.clone().unwrap();
        let loc = Location::parse("https://x.example/a.zip", None).unwrap();
        let k1 = cache_key(&m, &pkg, &loc);
        let mut m2 = m.clone();
        m2.version = "2".into();
        assert_ne!(k1, cache_key(&m2, &pkg, &loc), "a new version is a new copy");
        let with_hash = Package { sha256: Some("cd".repeat(32)), ..pkg };
        assert_eq!(cache_key(&m, &with_hash, &loc), "cd".repeat(16));
        assert!(check_inner_path("web/index.html") && check_inner_path("./a.md"));
        assert!(!check_inner_path("a/../../b") && !check_inner_path("") && !check_inner_path("C:/x"));
    }
}
