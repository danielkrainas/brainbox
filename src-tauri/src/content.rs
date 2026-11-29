//! Module content: the `bbmod://` protocol that serves a module's files to
//! the player, and preparing articles for display.
//!
//! A module's files are served from `<origin>/<sourceId>/<moduleId>/`, which
//! maps to the folder its `entry` is in. Requests can't leave that folder.
//! Local catalogs are read from disk (with Range support so video can seek);
//! remote files are fetched network-first and kept in `cache/modules/` so a
//! module that has been opened once keeps working offline. A packaged module
//! (see `packages`) is served from its unpacked zip instead, rooted at the
//! zip's top level.
//!
//! Interactive (HTML) modules run in a sandboxed iframe on this origin. Their
//! pages get a Content-Security-Policy that only allows this origin: no
//! network access, no trackers, nothing outside the module's own files.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use tauri::http::{header, Request, Response, StatusCode};
use tauri::{AppHandle, UriSchemeResponder};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use crate::error::{Error, Result};
use crate::util::write_atomic;
use crate::location::Location;
use crate::state::{state, AppState};

pub const SCHEME: &str = "bbmod";

/// Largest slice served for an open-ended Range request (`bytes=N-`).
const MAX_RANGE_CHUNK: u64 = 4 * 1024 * 1024;

/// The protocol's origin as the webview sees it.
pub fn origin() -> &'static str {
    if cfg!(any(windows, target_os = "android")) {
        "http://bbmod.localhost"
    } else {
        "bbmod://localhost"
    }
}

/// Both spellings, for Content-Security-Policy source lists.
const CSP_SELF: &str = "bbmod: http://bbmod.localhost";

/// Where a module's files are served from (ends with `/`); relative URLs in
/// its content resolve against this.
pub fn module_base(source_id: &str, module_id: &str) -> String {
    format!("{}/{}/{}/", origin(), encode(source_id), encode(module_id))
}

/// Everything but RFC 3986 "unreserved" characters is escaped in a segment.
const SEGMENT: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');

fn encode(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, SEGMENT).to_string()
}

/// The folder an entry's files are served from, and the entry's file name
/// (URL-encoded, as it appears under [`module_base`]).
pub fn entry_parts(entry: &Location) -> Result<(Location, String)> {
    match entry {
        Location::Remote(u) => {
            let name = u.path_segments().and_then(|mut s| s.next_back()).filter(|n| !n.is_empty());
            let name = name.ok_or_else(|| Error::msg("the module's entry must be a file, not a folder"))?.to_string();
            Ok((Location::Remote(u.join("./")?), name))
        }
        Location::Local(p) => {
            let name = p.file_name().ok_or_else(|| Error::msg("the module's entry must be a file"))?.to_string_lossy().to_string();
            let dir = p.parent().map(Path::to_path_buf).unwrap_or_default();
            Ok((Location::Local(dir), encode_path(&name)))
        }
    }
}

/// Where a module's files come from.
pub struct ModuleFiles {
    /// The folder requests are confined to.
    pub root: Location,
    /// The entry's path under [`module_base`] (URL-encoded).
    pub entry_name: String,
    /// The entry file itself.
    pub entry: Location,
}

/// A module's files. For a packaged module this downloads and unpacks the
/// package first if needed.
pub async fn module_files(app: &AppHandle, key: &str, source_id: &str, m: &crate::module::Module, base: &Location) -> Result<ModuleFiles> {
    match m.package_location(Some(base)) {
        None => {
            let entry = m.entry_location(Some(base))?;
            let (root, entry_name) = entry_parts(&entry)?;
            Ok(ModuleFiles { root, entry_name, entry })
        }
        Some(pkg) => {
            let pkg_loc = pkg?;
            let spec = m.package.as_ref().expect("has a package");
            let dir = crate::packages::ensure(app, key, source_id, m, spec, &pkg_loc).await?;
            let root = Location::Local(dir);
            let rel = m.entry.trim();
            let entry = resolve_in(&root, rel)?;
            let clean: Vec<&str> = rel.split('/').filter(|s| !s.is_empty() && *s != ".").collect();
            Ok(ModuleFiles { root, entry_name: encode_path(&clean.join("/")), entry })
        }
    }
}

fn encode_path(p: &str) -> String {
    p.split('/').map(encode).collect::<Vec<_>>().join("/")
}

/// `rel` (already URL-decoded) inside `dir`. Refuses anything that would
/// leave it.
pub fn resolve_in(dir: &Location, rel: &str) -> Result<Location> {
    let parts: Vec<&str> = rel.split('/').filter(|s| !s.is_empty() && *s != ".").collect();
    let bad = parts.is_empty() || parts.iter().any(|s| *s == ".." || s.contains('\\') || s.contains(':') || s.contains('\0'));
    if bad || rel.starts_with('/') {
        return Err(Error::msg("invalid path"));
    }
    match dir {
        Location::Remote(u) => Ok(Location::Remote(u.join(&encode_path(&parts.join("/")))?)),
        Location::Local(d) => {
            let path = parts.iter().fold(d.clone(), |p, s| p.join(s));
            // Symlinks must not lead out either.
            if let (Ok(real), Ok(root)) = (std::fs::canonicalize(&path), std::fs::canonicalize(d)) {
                if !real.starts_with(&root) {
                    return Err(Error::msg("invalid path"));
                }
            }
            Ok(Location::Local(path))
        }
    }
}

fn cache_path(st: &AppState, url: &str) -> PathBuf {
    let key = hex::encode(Sha256::digest(url.as_bytes()));
    st.paths.cache.join("modules").join(&key[..2]).join(key)
}

/// Read a module file: from disk, or from the network with the cached copy
/// as a fallback (and refreshed on success).
pub async fn fetch_cached(st: &AppState, loc: &Location) -> Result<Vec<u8>> {
    match loc {
        Location::Local(_) => loc.fetch(&st.client).await,
        Location::Remote(u) => {
            let cache = cache_path(st, u.as_str());
            match loc.fetch(&st.client).await {
                Ok(bytes) => {
                    if let Err(e) = write_atomic(&cache, &bytes) {
                        log::warn!("couldn't cache {u}: {e}");
                    }
                    Ok(bytes)
                }
                Err(e) => std::fs::read(&cache).map_err(|_| e),
            }
        }
    }
}

pub fn mime(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "md" | "markdown" => "text/markdown; charset=utf-8",
        "txt" => "text/plain; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "ogv" => "video/ogg",
        "mp3" => "audio/mpeg",
        "ogg" | "oga" => "audio/ogg",
        "wav" => "audio/wav",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

// ---------------------------------------------------------------- protocol

pub fn handle(app: &AppHandle, req: Request<Vec<u8>>, responder: UriSchemeResponder) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let resp = match serve(&app, &req).await {
            Ok(r) => r,
            Err((status, msg)) => {
                if status != StatusCode::NOT_FOUND {
                    log::warn!("{SCHEME} {}: {msg}", req.uri().path());
                }
                Response::builder()
                    .status(status)
                    .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
                    .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                    .body(msg.into_bytes())
                    .unwrap()
            }
        };
        responder.respond(resp);
    });
}

type Served = std::result::Result<Response<Vec<u8>>, (StatusCode, String)>;

fn decode(s: &str) -> String {
    percent_encoding::percent_decode_str(s).decode_utf8_lossy().to_string()
}

async fn serve(app: &AppHandle, req: &Request<Vec<u8>>) -> Served {
    let not_found = |m: &str| (StatusCode::NOT_FOUND, m.to_string());
    let mut parts = req.uri().path().trim_start_matches('/').splitn(3, '/');
    let (sid, mid, rel) = match (parts.next(), parts.next(), parts.next()) {
        (Some(s), Some(m), Some(r)) if !s.is_empty() && !m.is_empty() => (decode(s), decode(m), decode(r)),
        _ => return Err(not_found("not a module file")),
    };
    let st = state(app);
    let key = crate::module::key(&sid, &mid);
    let (module, base) = st.module_and_base(&key).ok_or_else(|| not_found("no such module"))?;
    let files = module_files(app, &key, &sid, &module, &base).await.map_err(|e| not_found(&e.to_string()))?;
    let file = resolve_in(&files.root, &rel).map_err(|e| (StatusCode::FORBIDDEN, e.to_string()))?;
    // A printable's folder may hold its answer key: only its entry (for the
    // preview) is served.
    if module.kind == crate::module::ModuleKind::Printable && file.display() != files.entry.display() {
        return Err((StatusCode::FORBIDDEN, "not available".into()));
    }
    let name = rel.rsplit('/').next().unwrap_or_default();
    let builder = Response::builder()
        .header(header::CONTENT_TYPE, mime(name))
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(header::CACHE_CONTROL, "no-cache")
        .header("X-Content-Type-Options", "nosniff");
    let builder = if mime(name).starts_with("text/html") {
        builder.header(
            "Content-Security-Policy",
            format!(
                "default-src 'none'; script-src {CSP_SELF} 'unsafe-inline' 'unsafe-eval'; style-src {CSP_SELF} 'unsafe-inline'; \
                 img-src {CSP_SELF} data: blob:; media-src {CSP_SELF} data: blob:; font-src {CSP_SELF} data:; connect-src {CSP_SELF}; \
                 form-action 'none'; base-uri {CSP_SELF}"
            ),
        )
    } else {
        builder
    };

    let range = req.headers().get(header::RANGE).and_then(|v| v.to_str().ok());
    if let (Location::Local(path), Some(range)) = (&file, range) {
        return serve_range(path, range, builder).await;
    }
    let bytes = fetch_cached(&st, &file).await.map_err(|e| not_found(&e.to_string()))?;
    Ok(builder.header(header::ACCEPT_RANGES, "bytes").body(bytes).unwrap())
}

/// `bytes=start-end` / `bytes=start-` / `bytes=-suffix` of a local file.
pub fn parse_range(range: &str, len: u64) -> Option<(u64, u64)> {
    let spec = range.trim().strip_prefix("bytes=")?.split(',').next()?.trim();
    let (a, b) = spec.split_once('-')?;
    let (start, end) = match (a.trim(), b.trim()) {
        ("", suffix) => {
            let n: u64 = suffix.parse().ok()?;
            (len.saturating_sub(n), len.checked_sub(1)?)
        }
        (s, "") => {
            let s: u64 = s.parse().ok()?;
            (s, (s + MAX_RANGE_CHUNK - 1).min(len.checked_sub(1)?))
        }
        (s, e) => (s.parse().ok()?, e.parse::<u64>().ok()?.min(len.checked_sub(1)?)),
    };
    (start <= end && start < len).then_some((start, end))
}

async fn serve_range(path: &Path, range: &str, builder: tauri::http::response::Builder) -> Served {
    let err = |e: std::io::Error| (StatusCode::NOT_FOUND, e.to_string());
    let mut f = tokio::fs::File::open(path).await.map_err(err)?;
    let len = f.metadata().await.map_err(err)?.len();
    let Some((start, end)) = parse_range(range, len) else {
        return Err((StatusCode::RANGE_NOT_SATISFIABLE, format!("bad range {range}")));
    };
    f.seek(std::io::SeekFrom::Start(start)).await.map_err(err)?;
    let mut buf = vec![0; (end - start + 1) as usize];
    f.read_exact(&mut buf).await.map_err(err)?;
    Ok(builder
        .status(StatusCode::PARTIAL_CONTENT)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}"))
        .body(buf)
        .unwrap())
}

// ---------------------------------------------------------------- articles

/// An article's HTML, safe to put in the shell's own page: markdown is
/// rendered, everything is sanitised (no scripts, styles, forms or event
/// handlers) and relative URLs point at the module's files.
pub fn prepare_article(bytes: &[u8], file_name: &str, base: &str) -> Result<String> {
    let text = String::from_utf8_lossy(bytes);
    let lower = file_name.to_ascii_lowercase();
    let html = if lower.ends_with(".md") || lower.ends_with(".markdown") || lower.ends_with(".txt") {
        use pulldown_cmark::{html, Options, Parser};
        let mut out = String::new();
        html::push_html(&mut out, Parser::new_ext(&text, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS));
        out
    } else {
        text.into_owned()
    };
    let base = url::Url::parse(base)?;
    Ok(ammonia::Builder::default()
        .url_relative(ammonia::UrlRelative::RewriteWithBase(base))
        .add_url_schemes(&[SCHEME])
        .add_clean_content_tags(&["title"])
        .link_rel(Some("noopener noreferrer"))
        .clean(&html)
        .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_entries() {
        let (dir, name) = entry_parts(&Location::parse("https://cdn.example/mods/shapes/index.html", None).unwrap()).unwrap();
        assert_eq!((dir.display().as_str(), name.as_str()), ("https://cdn.example/mods/shapes/", "index.html"));
        let (dir, name) = entry_parts(&Location::Local(PathBuf::from("/cat/articles/my plants.md"))).unwrap();
        assert_eq!((dir.display().as_str(), name.as_str()), ("/cat/articles", "my%20plants.md"));
    }

    #[test]
    fn stays_inside_the_module_folder() {
        let remote = Location::parse("https://cdn.example/mods/shapes/", None).unwrap();
        assert_eq!(resolve_in(&remote, "img/a.png").unwrap().display(), "https://cdn.example/mods/shapes/img/a.png");
        for bad in ["../secret.json", "img/../../x", "/etc/passwd", "", "C:/x", "a\\..\\b"] {
            assert!(resolve_in(&remote, bad).is_err(), "{bad:?}");
        }
        let local = Location::Local(PathBuf::from("/cat/mods/shapes"));
        assert!(resolve_in(&local, "../../etc/passwd").is_err());
        assert_eq!(resolve_in(&local, "./js/app.js").unwrap().display(), "/cat/mods/shapes/js/app.js");
    }

    #[test]
    fn parses_ranges() {
        assert_eq!(parse_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_range("bytes=900-2000", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=0-", 10 * MAX_RANGE_CHUNK), Some((0, MAX_RANGE_CHUNK - 1)));
        assert_eq!(parse_range("bytes=1000-", 1000), None);
        assert_eq!(parse_range("items=0-1", 1000), None);
        assert_eq!(parse_range("bytes=0-", 0), None);
    }

    #[test]
    fn articles_are_sanitised() {
        let base = "bbmod://localhost/s/m/";
        let html = prepare_article(
            b"# Hi\n\n![leaf](img/leaf.png)\n\n<script>alert(1)</script><img src=x onerror=alert(1)><a href=\"https://example.com\">x</a>",
            "a.md",
            base,
        )
        .unwrap();
        assert!(html.contains("<h1>Hi</h1>"));
        assert!(html.contains(r#"src="bbmod://localhost/s/m/img/leaf.png""#), "{html}");
        assert!(!html.contains("<script") && !html.contains("onerror"), "{html}");
        assert!(html.contains("noopener"));
        let doc = prepare_article(b"<html><head><title>T</title><style>p{}</style></head><body><p>Body</p></body></html>", "a.html", base).unwrap();
        assert_eq!(doc.trim(), "<p>Body</p>");
    }
}
