//! Optional, anonymous progress sharing with a parent platform.
//!
//! Off unless an admin sets an endpoint (Settings > Progress sharing). Then
//! the progress event log (see `progress`) is POSTed there in batches:
//!
//! ```json
//! { "schema": "brainbox.progress/1", "sentAt": 1795850000, "events": [
//!   { "id": "uuid", "at": 1795849000, "kind": "completed", "profileId": "uuid",
//!     "moduleId": "fractions-check", "catalogUrl": "https://…/catalog.json",
//!     "score": 0.75, "completion": 1.0 } ] }
//! ```
//!
//! That is everything that is sent: no names, no titles, nothing else about
//! the student or the computer. `profileId` is the student's random local
//! UUID. A catalog on this computer (a file path, which could include the
//! user's name) is sent as `local:<hash>` instead of its path. Events are marked sent only after a 2xx response, so nothing is lost
//! while offline; `id` lets the receiver drop duplicates.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::error::{Error, Result};
use crate::progress::{EventKind, StudentProgress};
use crate::state::state;
use crate::util::now;

pub const SCHEMA: &str = "brainbox.progress/1";
const BATCH: usize = 200;
pub const INTERVAL: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    pub endpoint: Option<String>,
    /// Events not yet sent.
    pub pending: usize,
    pub last_attempt: Option<u64>,
    pub last_success: Option<u64>,
    pub last_error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Payload<'a> {
    pub schema: &'static str,
    pub sent_at: u64,
    pub events: Vec<OutEvent<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutEvent<'a> {
    pub id: &'a str,
    pub at: u64,
    pub kind: EventKind,
    pub profile_id: &'a str,
    pub module_id: &'a str,
    pub catalog_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<f32>,
    pub completion: f32,
}

/// Only https, or http to this computer (for testing a local server).
pub fn validate_endpoint(s: &str) -> Result<String> {
    let s = s.trim();
    let u = url::Url::parse(s).map_err(|_| Error::msg("That isn't a web address."))?;
    let local = matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    match u.scheme() {
        "https" => Ok(u.to_string()),
        "http" if local => Ok(u.to_string()),
        _ => Err(Error::msg("The address must start with https:// (http:// is only allowed for localhost).")),
    }
}

/// Web catalogs as they are; local ones (paths) as a stable, opaque id.
pub fn public_catalog_url(url: &str) -> String {
    let lower = url.trim().to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        return url.trim().to_string();
    }
    use sha2::{Digest, Sha256};
    format!("local:{}", &hex::encode(Sha256::digest(url.trim().as_bytes()))[..16])
}

pub fn pending(progress: &BTreeMap<String, StudentProgress>) -> usize {
    progress.values().map(|p| p.events.iter().filter(|e| !e.sent).count()).sum()
}

/// Up to `max` unsent events, oldest first, as (student id, event id).
pub fn next_batch(progress: &BTreeMap<String, StudentProgress>, max: usize) -> Vec<(String, String)> {
    // By time, then by position in the student's log (several events can
    // share a second).
    let mut all: Vec<(u64, &String, usize, &String)> = progress
        .iter()
        .flat_map(|(sid, p)| p.events.iter().enumerate().filter(|(_, e)| !e.sent).map(move |(i, e)| (e.at, sid, i, &e.id)))
        .collect();
    all.sort();
    all.into_iter().take(max).map(|(_, s, _, e)| (s.clone(), e.clone())).collect()
}

pub fn payload<'a>(progress: &'a BTreeMap<String, StudentProgress>, batch: &[(String, String)]) -> Payload<'a> {
    let events = batch
        .iter()
        .filter_map(|(sid, eid)| {
            let (sid, p) = progress.get_key_value(sid)?;
            let e = p.events.iter().find(|e| &e.id == eid)?;
            Some(OutEvent {
                id: &e.id,
                at: e.at,
                kind: e.kind,
                profile_id: sid,
                module_id: &e.module_id,
                catalog_url: public_catalog_url(&e.catalog_url),
                score: e.score,
                completion: e.completion,
            })
        })
        .collect();
    Payload { schema: SCHEMA, sent_at: now(), events }
}

pub async fn post(client: &reqwest::Client, endpoint: &str, body: Vec<u8>) -> Result<()> {
    client
        .post(endpoint)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .timeout(Duration::from_secs(30))
        .body(body)
        .send()
        .await?
        .error_for_status()?;
    Ok(())
}

pub fn status(app: &AppHandle) -> SyncStatus {
    let st = state(app);
    let mut s = st.sync_status.lock().unwrap().clone();
    s.endpoint = st.settings.lock().unwrap().sync_endpoint.clone();
    s.pending = pending(&st.progress.lock().unwrap());
    s
}

fn changed(app: &AppHandle) {
    let _ = app.emit("sync://changed", status(app));
}

/// Send everything pending (if sharing is on). Returns how many were sent.
pub async fn run(app: &AppHandle) -> Result<usize> {
    let st = state(app);
    let Ok(_guard) = st.sync_lock.try_lock() else { return Ok(0) };
    let Some(endpoint) = st.settings.lock().unwrap().sync_endpoint.clone() else { return Ok(0) };
    let mut sent = 0;
    loop {
        let (batch, body) = {
            let progress = st.progress.lock().unwrap();
            let batch = next_batch(&progress, BATCH);
            let body = serde_json::to_vec(&payload(&progress, &batch))?;
            (batch, body)
        };
        if batch.is_empty() {
            break;
        }
        st.sync_status.lock().unwrap().last_attempt = Some(now());
        if let Err(e) = post(&st.client, &endpoint, body).await {
            st.sync_status.lock().unwrap().last_error = Some(e.to_string());
            log::warn!("progress sync to {endpoint} failed: {e}");
            changed(app);
            return Err(e);
        }
        {
            let mut progress = st.progress.lock().unwrap();
            let mut touched = std::collections::BTreeSet::new();
            for (sid, eid) in &batch {
                if let Some(e) = progress.get_mut(sid).and_then(|p| p.events.iter_mut().find(|e| &e.id == eid)) {
                    e.sent = true;
                    touched.insert(sid.clone());
                }
            }
            for sid in touched {
                if let Err(e) = progress[&sid].save(&st.paths.progress_file(&sid)) {
                    log::warn!("couldn't save progress after syncing: {e}");
                }
            }
        }
        sent += batch.len();
    }
    {
        let mut s = st.sync_status.lock().unwrap();
        s.last_success = Some(now());
        s.last_error = None;
    }
    if sent > 0 {
        log::info!("sent {sent} progress events");
    }
    changed(app);
    Ok(sent)
}

/// Sync in the background (after progress changes, on a timer).
pub fn spawn(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let _ = run(&app).await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::progress::{Report, Subject};

    fn sample() -> BTreeMap<String, StudentProgress> {
        let m = crate::catalog::parse(br#"{"modules":[{"id":"m1","title":"Secret Title","type":"article","entry":"a.md"}]}"#).unwrap().modules.remove(0);
        let mut p = StudentProgress::default();
        let subject = Subject { key: "src:m1", module: &m, catalog_url: "https://cat.example/catalog.json" };
        p.apply(&subject, Report::Opened).unwrap();
        p.apply(&subject, Report::Finished { score: None }).unwrap();
        BTreeMap::from([("student-uuid".to_string(), p)])
    }

    #[test]
    fn endpoints_must_be_https_or_local() {
        assert!(validate_endpoint("https://platform.example/events").is_ok());
        assert!(validate_endpoint("http://localhost:8080/e").is_ok());
        assert!(validate_endpoint("http://127.0.0.1:9/e").is_ok());
        assert!(validate_endpoint("http://platform.example/events").is_err());
        assert!(validate_endpoint("ftp://x").is_err());
        assert!(validate_endpoint("not a url").is_err());
    }

    #[test]
    fn payload_carries_only_anonymous_fields() {
        let progress = sample();
        let batch = next_batch(&progress, 10);
        assert_eq!(batch.len(), 2);
        let json = serde_json::to_value(payload(&progress, &batch)).unwrap();
        assert_eq!(json["schema"], SCHEMA);
        let e = &json["events"][1];
        assert_eq!(e["kind"], "completed");
        assert_eq!(e["profileId"], "student-uuid");
        assert_eq!(e["moduleId"], "m1");
        assert_eq!(e["catalogUrl"], "https://cat.example/catalog.json");
        let mut keys: Vec<_> = e.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["at", "catalogUrl", "completion", "id", "kind", "moduleId", "profileId"]);
        assert!(!json.to_string().contains("Secret Title"));
    }

    #[test]
    fn local_catalog_paths_are_not_sent() {
        assert_eq!(public_catalog_url("https://cat.example/c.json"), "https://cat.example/c.json");
        let id = public_catalog_url("/home/someone/catalogs/catalog.json");
        assert!(id.starts_with("local:") && !id.contains("someone"), "{id}");
        assert_eq!(id, public_catalog_url("/home/someone/catalogs/catalog.json"), "stable");
    }

    #[test]
    fn batches_skip_sent_events_and_respect_the_limit() {
        let mut progress = sample();
        assert_eq!(pending(&progress), 2);
        assert_eq!(next_batch(&progress, 1).len(), 1);
        progress.get_mut("student-uuid").unwrap().events[0].sent = true;
        assert_eq!(pending(&progress), 1);
        let b = next_batch(&progress, 10);
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].1, progress["student-uuid"].events[1].id);
    }

    #[test]
    fn posts_json_and_reports_http_errors() {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/events", listener.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for (n, conn) in listener.incoming().enumerate() {
                let mut conn = conn.unwrap();
                let mut reader = BufReader::new(conn.try_clone().unwrap());
                let mut len = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; len];
                reader.read_exact(&mut body).unwrap();
                tx.send(body).unwrap();
                let status = if n == 0 { "200 OK" } else { "500 Internal Server Error" };
                conn.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).unwrap();
            }
        });
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let client = reqwest::Client::new();
        let progress = sample();
        let body = serde_json::to_vec(&payload(&progress, &next_batch(&progress, 10))).unwrap();
        rt.block_on(post(&client, &url, body.clone())).unwrap();
        let got: serde_json::Value = serde_json::from_slice(&rx.recv().unwrap()).unwrap();
        assert_eq!(got["events"].as_array().unwrap().len(), 2);
        assert!(rt.block_on(post(&client, &url, body)).is_err(), "a 500 is an error, so nothing is marked sent");
    }
}
