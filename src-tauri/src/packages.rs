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
//!
//! For the admin: [`status`] says whether a package is downloaded,
//! downloading or failed (`package://changed` when that changes), and
//! [`prune`] removes copies nothing uses any more: old versions, modules
//! gone from their catalog, and catalogs that were removed. Packages of a
//! catalog that's turned off are kept. Pruning runs after catalogs refresh,
//! and on demand from Settings.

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

/// A package's state, for the admin.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Status {
    /// Unpacked; `bytes` on disk.
    Ready { bytes: u64 },
    Missing,
    Downloading { done: u64, total: Option<u64> },
    Failed { error: String },
}

/// Downloads in progress and failed ones, by module key. Ready/missing
/// come from the disk.
fn live() -> &'static Mutex<HashMap<String, Status>> {
    static LIVE: OnceLock<Mutex<HashMap<String, Status>>> = OnceLock::new();
    LIVE.get_or_init(Default::default)
}

fn set_live(app: &AppHandle, key: &str, s: Option<Status>) {
    {
        let mut l = live().lock().unwrap();
        match s {
            Some(s) => l.insert(key.to_string(), s),
            None => l.remove(key),
        };
    }
    let _ = app.emit("package://changed", key);
}

/// Total size of the files under `p`.
fn dir_size(p: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(p) else { return 0 };
    rd.flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

/// The state of a module's package (`None`: it has no package).
pub fn status(app: &AppHandle, key: &str) -> Option<Status> {
    let st = state(app);
    let (m, base) = st.module_and_base(key)?;
    let pkg = m.package.as_ref()?;
    if let Some(s @ Status::Downloading { .. }) = live().lock().unwrap().get(key) {
        return Some(s.clone());
    }
    let (sid, _) = crate::util::split_key(key)?;
    if let Ok(loc) = Location::parse(&pkg.url, Some(&base)) {
        let dir = module_dir(&st.paths.cache, sid, &m.id).join(cache_key(&m, pkg, &loc));
        if dir.is_dir() {
            return Some(Status::Ready { bytes: dir_size(&dir) });
        }
    }
    Some(live().lock().unwrap().get(key).cloned().unwrap_or(Status::Missing))
}

/// Every loaded package module's state, by key.
pub fn all_status(app: &AppHandle) -> HashMap<String, Status> {
    let keys: Vec<String> = state(app).all_modules().into_iter().filter(|(_, m)| m.package.is_some()).map(|(k, _)| k).collect();
    keys.into_iter().filter_map(|k| Some((k.clone(), status(app, &k)?))).collect()
}

/// Download (if needed) one module's package in the background; the
/// outcome shows in [`status`].
pub fn download_now(app: &AppHandle, key: &str) -> Result<()> {
    let st = state(app);
    let (m, base) = st.module_and_base(key).ok_or_else(|| Error::msg("That module isn't in your catalogs any more."))?;
    let pkg = m.package.clone().ok_or_else(|| Error::msg("That module has no package."))?;
    let loc = Location::parse(&pkg.url, Some(&base))?;
    let sid = crate::util::split_key(key).map(|(s, _)| s.to_string()).unwrap_or_default();
    let (app, key) = (app.clone(), key.to_string());
    tauri::async_runtime::spawn(async move {
        if let Err(e) = ensure(&app, &key, &sid, &m, &pkg, &loc).await {
            log::warn!("package {key}: {e}");
        }
    });
    Ok(())
}

/// What's on disk: all packages, and the part [`prune`] would remove.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Storage {
    pub count: usize,
    pub bytes: u64,
    pub unused_count: usize,
    pub unused_bytes: u64,
}

/// Remove (or with `dry_run`, just measure) package copies nothing uses:
/// see the module docs. Modules being downloaded are skipped. Only runs
/// once catalogs have loaded, so a slow start doesn't look like "gone".
pub fn prune(app: &AppHandle, dry_run: bool) -> Storage {
    let st = state(app);
    let root = st.paths.cache.join("packages");
    let loaded = st.catalogs_loaded.load(Ordering::Relaxed);
    let known: HashSet<String> = st.sources.lock().unwrap().sources.iter().map(|s| s.id.clone()).collect();
    // source id -> (module id -> current cache key, or None without a package)
    let mut current: HashMap<String, HashMap<String, Option<String>>> = HashMap::new();
    {
        let cats = st.catalogs.read().unwrap();
        for (sid, cs) in cats.iter() {
            let Some(c) = cs.catalog.as_ref() else { continue };
            let mods = c
                .modules
                .iter()
                .map(|m| {
                    let k = m.package.as_ref().and_then(|p| Some(cache_key(m, p, &Location::parse(&p.url, Some(&cs.location)).ok()?)));
                    (m.id.clone(), k)
                })
                .collect();
            current.insert(sid.clone(), mods);
        }
    }
    let gone = |sid: &str| loaded && !known.contains(sid);
    let out = sweep(&root, &gone, &current, dry_run);
    if !dry_run && out.unused_bytes > 0 {
        log::info!("packages: removed {} unused copies ({} bytes)", out.unused_count, out.unused_bytes);
    }
    out
}

/// [`prune`] over a packages folder. `gone(sourceId)`: the catalog was
/// removed. `current`: loaded catalogs' modules and their current cache key.
fn sweep(root: &Path, gone: &dyn Fn(&str) -> bool, current: &HashMap<String, HashMap<String, Option<String>>>, dry_run: bool) -> Storage {
    let mut out = Storage::default();
    let Ok(sources) = std::fs::read_dir(root) else { return out };
    for sdir in sources.flatten() {
        let sid = sdir.file_name().to_string_lossy().to_string();
        let gone_source = gone(&sid);
        let cat = current.get(&sid);
        let Ok(mods) = std::fs::read_dir(sdir.path()) else { continue };
        for mdir in mods.flatten() {
            let mid = mdir.file_name().to_string_lossy().to_string();
            // Turned off or not loaded yet: keep everything.
            let keep_all = !gone_source && cat.is_none();
            let lock = lock_for(&mdir.path());
            let Ok(_guard) = lock.try_lock() else { continue };
            let want = if gone_source { None } else { cat.and_then(|c| c.get(&mid)).cloned().flatten() };
            let Ok(copies) = std::fs::read_dir(mdir.path()) else { continue };
            for e in copies.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                let p = e.path();
                let is_dir = p.is_dir();
                let b = if is_dir { dir_size(&p) } else { e.metadata().map_or(0, |m| m.len()) };
                let keep = keep_all || want.as_ref().is_some_and(|k| name == *k || name == format!("{k}.zip"));
                if keep {
                    out.bytes += b;
                    out.count += usize::from(is_dir);
                    continue;
                }
                out.unused_count += usize::from(is_dir);
                out.unused_bytes += b;
                if dry_run {
                    out.bytes += b;
                    out.count += usize::from(is_dir);
                } else {
                    let _ = if is_dir { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
                }
            }
            if !dry_run {
                let _ = std::fs::remove_dir(mdir.path()); // only if now empty
            }
        }
        if !dry_run {
            let _ = std::fs::remove_dir(sdir.path());
        }
    }
    out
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
            live().lock().unwrap().insert(self.p.id.clone(), Status::Downloading { done: self.p.done, total: self.p.total });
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
    let out = module_dir(&st.paths.cache, source_id, &m.id).join(cache_key(m, pkg, loc));
    if out.is_dir() {
        return Ok(out);
    }
    let res = fetch(app, key, source_id, m, pkg, loc).await;
    match &res {
        Ok(_) => set_live(app, key, None),
        Err(e) => set_live(app, key, Some(Status::Failed { error: e.to_string() })),
    }
    res
}

async fn fetch(app: &AppHandle, key: &str, source_id: &str, m: &Module, pkg: &Package, loc: &Location) -> Result<PathBuf> {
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
    set_live(app, key, Some(Status::Downloading { done: 0, total: pkg.size }));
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
    fn sweeps_unused_copies() {
        let root = std::env::temp_dir().join(format!("bb-sweep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let put = |rel: &str, n: usize| {
            let p = root.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, vec![0u8; n]).unwrap();
        };
        put("s1/keep/cur/index.html", 10);
        put("s1/keep/old/index.html", 20); // an old version
        put("s1/keep/cur.zip", 5); // partial download of the current one: kept
        put("s1/dropped/k/index.html", 30); // module no longer in the catalog
        put("s1/nopkg/k/index.html", 40); // module no longer has a package
        put("off/m/k/index.html", 50); // catalog turned off: kept
        put("gone/m/k/index.html", 60); // catalog removed
        let current = HashMap::from([(
            "s1".to_string(),
            HashMap::from([("keep".to_string(), Some("cur".to_string())), ("nopkg".to_string(), None)]),
        )]);
        let gone = |s: &str| s == "gone";

        let dry = sweep(&root, &gone, &current, true);
        assert_eq!((dry.count, dry.bytes, dry.unused_count, dry.unused_bytes), (6, 215, 4, 150));
        assert!(root.join("s1/keep/old").exists(), "dry run removes nothing");

        let after = sweep(&root, &gone, &current, false);
        assert_eq!((after.count, after.bytes, after.unused_count, after.unused_bytes), (2, 65, 4, 150));
        assert!(root.join("s1/keep/cur").exists() && root.join("s1/keep/cur.zip").exists() && root.join("off/m/k").exists());
        assert!(!root.join("s1/keep/old").exists() && !root.join("s1/dropped").exists() && !root.join("s1/nopkg").exists() && !root.join("gone").exists());
        let _ = std::fs::remove_dir_all(&root);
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
