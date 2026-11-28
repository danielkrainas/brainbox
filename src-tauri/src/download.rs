//! Downloading and unpacking files: resumable, hashed downloads and safe
//! zip extraction. Used by the self-updater (and available for whole-module
//! offline bundles later).

use std::fs::File;
use std::io::BufReader;
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::error::{Error, Result};
use crate::location::Location;

/// Receives download progress (the self-updater reports it to the UI).
pub trait DownloadSink {
    fn set_total(&mut self, total: u64);
    fn add_bytes(&mut self, n: u64);
    /// A resumed download already has `n` bytes (0: starting over).
    fn resume_from(&mut self, n: u64);
    fn finished(&mut self) {}
}

/// Free space to leave on the drive after a download or install.
const SPACE_MARGIN: u64 = 64 * 1024 * 1024;
/// Attempts per download when the connection drops (each resumes).
const DOWNLOAD_ATTEMPTS: u32 = 4;
/// Fail early, with a useful message, if `dir`'s drive can't take `needed`
/// more bytes.
pub fn ensure_space(dir: &Path, needed: u64) -> Result<()> {
    // Check the nearest folder that exists.
    let probe = dir.ancestors().find(|p| p.exists()).unwrap_or(dir);
    let Ok(free) = fs4::available_space(probe) else {
        return Ok(()); // Unknown: let the write itself fail if it must.
    };
    if free < needed.saturating_add(SPACE_MARGIN) {
        return Err(Error::msg(format!(
            "Not enough disk space: this needs about {} but only {} is free on the drive with {}. Free up some space and try again.",
            crate::support::human_bytes(needed),
            crate::support::human_bytes(free),
            probe.display()
        )));
    }
    Ok(())
}

/// Errors worth retrying: the connection, not the server's answer.
fn is_transient(e: &reqwest::Error) -> bool {
    e.is_timeout() || e.is_connect() || e.is_body() || e.is_request() || e.is_decode()
}

/// The total size from a `Content-Range: bytes a-b/total` header, if the
/// range starts at `offset`.
fn content_range_total(resp: &reqwest::Response, offset: u64) -> Option<Option<u64>> {
    let v = resp.headers().get(reqwest::header::CONTENT_RANGE)?.to_str().ok()?;
    let (range, total) = v.strip_prefix("bytes ")?.split_once('/')?;
    let start: u64 = range.split_once('-')?.0.trim().parse().ok()?;
    (start == offset).then(|| total.trim().parse().ok())
}

/// Copy `loc` to `dest`, hashing as we go. Returns the hex sha256.
///
/// Web downloads resume: if `dest` already holds the start of the file it's
/// continued with a `Range` request (falling back to a full download if the
/// server doesn't support that), and a dropped connection is retried from
/// where it stopped. Fails early if the drive is too full.
pub async fn download(
    client: &reqwest::Client,
    loc: &Location,
    dest: &Path,
    cancel: &AtomicBool,
    rep: &mut impl DownloadSink,
) -> Result<String> {
    let cancelled = || Error::msg("Cancelled");
    let dir = dest.parent().unwrap_or(Path::new("."));
    let mut hasher = Sha256::new();
    match loc {
        Location::Remote(url) => {
            // Hash what's already there.
            let mut offset = 0u64;
            if let Ok(mut f) = tokio::fs::File::open(dest).await {
                let mut buf = vec![0u8; 256 * 1024];
                loop {
                    let n = f.read(&mut buf).await?;
                    if n == 0 {
                        break;
                    }
                    hasher.update(&buf[..n]);
                    offset += n as u64;
                }
            }
            if offset > 0 {
                log::info!("resuming {url} from byte {offset}");
                rep.resume_from(offset);
            }

            let mut failures = 0u32;
            loop {
                if cancel.load(Ordering::Relaxed) {
                    return Err(cancelled());
                }
                let mut req = client.get(url.clone());
                if offset > 0 {
                    req = req.header(reqwest::header::RANGE, format!("bytes={offset}-"));
                }
                let resp = match req.send().await {
                    Ok(r) => r,
                    Err(e) if is_transient(&e) && failures + 1 < DOWNLOAD_ATTEMPTS => {
                        failures += 1;
                        log::warn!("download of {url} failed ({e}); retrying ({failures})");
                        tokio::time::sleep(Duration::from_secs(1 << failures)).await;
                        continue;
                    }
                    Err(e) => return Err(e.into()),
                };
                let status = resp.status();
                if offset > 0 && status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
                    // `bytes */<size>` equal to what we have: it's all here.
                    let size = resp.headers().get(reqwest::header::CONTENT_RANGE).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("bytes */")).and_then(|t| t.trim().parse::<u64>().ok());
                    if size == Some(offset) {
                        rep.set_total(offset);
                        break;
                    }
                    // Our partial file doesn't fit the server's: start over.
                    log::warn!("server rejected resuming {url}; downloading it from the start");
                    (offset, hasher) = (0, Sha256::new());
                    rep.resume_from(0);
                    let _ = tokio::fs::remove_file(dest).await;
                    continue;
                }
                let resp = resp.error_for_status()?;
                let ranged = offset > 0 && resp.status() == reqwest::StatusCode::PARTIAL_CONTENT;
                let total = if ranged {
                    match content_range_total(&resp, offset) {
                        Some(t) => t,
                        None => return Err(Error::msg("The server sent the wrong part of the file. Please try again.")),
                    }
                } else {
                    if offset > 0 {
                        // The server ignored the Range header: full body.
                        (offset, hasher) = (0, Sha256::new());
                        rep.resume_from(0);
                    }
                    resp.content_length()
                };
                if let Some(t) = total {
                    rep.set_total(t);
                    ensure_space(dir, t.saturating_sub(offset))?;
                }
                let mut file = if ranged {
                    tokio::fs::OpenOptions::new().append(true).open(dest).await?
                } else {
                    tokio::fs::File::create(dest).await?
                };

                let mut stream = resp.bytes_stream();
                let mut progressed = false;
                let mut stream_err = None;
                while let Some(chunk) = stream.next().await {
                    if cancel.load(Ordering::Relaxed) {
                        file.flush().await?;
                        return Err(cancelled());
                    }
                    match chunk {
                        Ok(chunk) => {
                            hasher.update(&chunk);
                            file.write_all(&chunk).await?;
                            offset += chunk.len() as u64;
                            rep.add_bytes(chunk.len() as u64);
                            progressed = true;
                        }
                        Err(e) => {
                            stream_err = Some(e);
                            break;
                        }
                    }
                }
                // Make sure what we have is on disk, to resume from.
                file.flush().await?;
                file.sync_data().await.ok();
                match stream_err {
                    None => break,
                    Some(e) => {
                        failures = if progressed { 0 } else { failures + 1 };
                        if failures + 1 >= DOWNLOAD_ATTEMPTS || !is_transient(&e) {
                            return Err(Error::msg(format!("The download was interrupted ({e}). Try again to continue where it stopped.")));
                        }
                        log::warn!("download of {url} interrupted at byte {offset} ({e}); resuming");
                        tokio::time::sleep(Duration::from_secs(1 << failures)).await;
                    }
                }
            }
        }
        Location::Local(path) => {
            let mut src = tokio::fs::File::open(path)
                .await
                .map_err(|e| Error::msg(format!("Could not open {}: {e}", path.display())))?;
            let len = src.metadata().await?.len();
            rep.set_total(len);
            ensure_space(dir, len)?;
            let mut file = tokio::fs::File::create(dest).await?;
            let mut buf = vec![0u8; 256 * 1024];
            loop {
                if cancel.load(Ordering::Relaxed) {
                    return Err(cancelled());
                }
                let n = src.read(&mut buf).await?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
                file.write_all(&buf[..n]).await?;
                rep.add_bytes(n as u64);
            }
            file.flush().await?;
        }
    }
    rep.finished();
    Ok(hex::encode(hasher.finalize()))
}

pub fn extract(zip_path: &Path, dest: &Path, cancel: &AtomicBool, mut on_progress: impl FnMut(usize, usize)) -> Result<()> {
    let mut archive = zip::ZipArchive::new(BufReader::new(File::open(zip_path)?))
        .map_err(|e| Error::msg(format!("The download is not a valid zip file ({e}).")))?;
    std::fs::create_dir_all(dest)?;
    // Check there's room for everything before writing anything.
    let unpacked = (0..archive.len()).filter_map(|i| archive.by_index_raw(i).ok().map(|e| e.size())).fold(0u64, u64::saturating_add);
    ensure_space(dest, unpacked)?;
    let total = archive.len();
    for i in 0..total {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::msg("Cancelled"));
        }
        let mut entry = archive.by_index(i)?;
        // enclosed_name() rejects absolute paths and `..` traversal (zip-slip).
        let Some(rel) = entry.enclosed_name() else { continue };
        let out = dest.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mode = entry.unix_mode();

        #[cfg(unix)]
        if mode.is_some_and(|m| m & 0o170000 == 0o120000) {
            // Symlink (common inside macOS .app bundles).
            use std::io::Read;
            let mut target = String::new();
            entry.read_to_string(&mut target)?;
            if !Path::new(&target).is_absolute() {
                let _ = std::fs::remove_file(&out);
                std::os::unix::fs::symlink(&target, &out)?;
            }
            on_progress(i + 1, total);
            continue;
        }

        let mut f = File::create(&out)?;
        std::io::copy(&mut entry, &mut f)?;
        drop(f);

        #[cfg(unix)]
        if let Some(m) = mode {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&out, std::fs::Permissions::from_mode((m & 0o777) | 0o600))?;
        }
        #[cfg(not(unix))]
        let _ = mode;

        on_progress(i + 1, total);
    }
    on_progress(total, total);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    struct NullSink(u64);
    impl DownloadSink for NullSink {
        fn set_total(&mut self, _: u64) {}
        fn add_bytes(&mut self, n: u64) {
            self.0 += n;
        }
        fn resume_from(&mut self, n: u64) {
            self.0 = n;
        }
    }

    /// A one-file HTTP server whose first response drops the connection
    /// halfway; later requests honour `Range`. Returns the URL and the Range
    /// headers it saw.
    fn flaky_server(body: Vec<u8>) -> (String, std::sync::mpsc::Receiver<Option<String>>) {
        use std::io::{BufRead, BufReader as StdBufReader};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/file.zip", listener.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for (n, conn) in listener.incoming().enumerate() {
                let mut conn = conn.unwrap();
                let mut range = None;
                let mut reader = StdBufReader::new(conn.try_clone().unwrap());
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        range = Some(v.trim().trim_end_matches('-').to_string());
                    }
                }
                tx.send(range.clone()).unwrap();
                let len = body.len();
                if n == 0 {
                    let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n");
                    conn.write_all(head.as_bytes()).unwrap();
                    conn.write_all(&body[..len / 2]).unwrap();
                    // Drop the connection mid-body.
                } else {
                    let from: usize = range.as_deref().map_or(0, |r| r.parse().unwrap());
                    let head = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {from}-{}/{len}\r\nConnection: close\r\n\r\n",
                        len - from,
                        len - 1
                    );
                    conn.write_all(head.as_bytes()).unwrap();
                    conn.write_all(&body[from..]).unwrap();
                }
            }
        });
        (url, rx)
    }

    #[test]
    fn resumes_interrupted_downloads() {
        let body: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let (url, ranges) = flaky_server(body.clone());
        let dir = std::env::temp_dir().join(format!("brainbox-resume-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("file.zip.part");
        let _ = std::fs::remove_file(&dest);

        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let client = reqwest::Client::new();
        let loc = Location::parse(&url, None).unwrap();
        let mut sink = NullSink(0);
        let digest = rt.block_on(download(&client, &loc, &dest, &AtomicBool::new(false), &mut sink)).unwrap();

        assert_eq!(digest, hex::encode(Sha256::digest(&body)));
        assert_eq!(std::fs::read(&dest).unwrap(), body);
        assert_eq!(sink.0, body.len() as u64);
        assert_eq!(ranges.recv().unwrap(), None, "first request is a plain GET");
        assert_eq!(ranges.recv().unwrap(), Some((body.len() / 2).to_string()), "second continues where the first stopped");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn checks_for_free_space() {
        assert!(ensure_space(&std::env::temp_dir(), 1).is_ok());
        let err = ensure_space(&std::env::temp_dir(), u64::MAX / 2).unwrap_err().to_string();
        assert!(err.starts_with("Not enough disk space"), "{err}");
    }

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("brainbox-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn make_zip(path: &Path, files: &[(&str, &str)]) {
        let mut z = zip::ZipWriter::new(File::create(path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        for (name, body) in files {
            z.start_file(*name, opts).unwrap();
            z.write_all(body.as_bytes()).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn extracts_files_with_permissions() {
        let root = tmpdir("extract");
        let zip_path = root.join("a.zip");
        make_zip(&zip_path, &[("App/run.sh", "#!/bin/sh\n"), ("App/data/x.txt", "1")]);
        let out = root.join("out");
        extract(&zip_path, &out, &AtomicBool::new(false), |_, _| {}).unwrap();
        assert!(out.join("App/run.sh").is_file() && out.join("App/data/x.txt").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn extract_skips_path_traversal() {
        let root = tmpdir("slip");
        let zip_path = root.join("evil.zip");
        make_zip(&zip_path, &[("../../escaped.txt", "x"), ("ok.txt", "y")]);
        let out = root.join("out");
        extract(&zip_path, &out, &AtomicBool::new(false), |_, _| {}).unwrap();
        assert!(out.join("ok.txt").exists());
        assert!(!root.join("escaped.txt").exists() && !root.parent().unwrap().join("escaped.txt").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn not_a_zip_gives_friendly_error() {
        let root = tmpdir("notzip");
        let p = root.join("x.zip");
        std::fs::write(&p, "<html>404</html>").unwrap();
        let err = extract(&p, &root.join("o"), &AtomicBool::new(false), |_, _| {}).unwrap_err();
        assert!(err.to_string().contains("not a valid zip"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
