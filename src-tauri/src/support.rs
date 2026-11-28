//! Getting help: a log file and a copyable diagnostics report.

use std::fmt::Write as _;
use std::path::PathBuf;

use tauri::{AppHandle, Manager, Runtime};

use crate::util::now;
use crate::state::state;

/// Log file name (without `.log`), in the platform's log folder.
const LOG_NAME: &str = "brainbox";
/// Each log file is capped at this size; one older file is kept as well.
const LOG_MAX_BYTES: u128 = 1024 * 1024;
/// How much of the log goes into a diagnostics report.
const REPORT_LOG_LINES: usize = 80;

/// The logger: `log::info!` etc. go to stdout and to `<log dir>/brainbox.log`.
pub fn log_plugin<R: Runtime>() -> tauri::plugin::TauriPlugin<R> {
    use tauri_plugin_log::{RotationStrategy, Target, TargetKind, TimezoneStrategy};
    tauri_plugin_log::Builder::new()
        .clear_targets()
        .targets([Target::new(TargetKind::Stdout), Target::new(TargetKind::LogDir { file_name: Some(LOG_NAME.into()) })])
        .level(log::LevelFilter::Info)
        // Networking and windowing crates are chatty at info level.
        .level_for("reqwest", log::LevelFilter::Warn)
        .level_for("hyper", log::LevelFilter::Warn)
        .level_for("hyper_util", log::LevelFilter::Warn)
        .level_for("tao", log::LevelFilter::Warn)
        .level_for("wry", log::LevelFilter::Warn)
        .max_file_size(LOG_MAX_BYTES)
        .rotation_strategy(RotationStrategy::KeepSome(1))
        .timezone_strategy(TimezoneStrategy::UseLocal)
        .build()
}

pub fn log_dir(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_log_dir().ok()
}

fn log_file(app: &AppHandle) -> Option<PathBuf> {
    log_dir(app).map(|d| d.join(format!("{LOG_NAME}.log")))
}

/// The last `n` lines of the current log file.
fn recent_log(app: &AppHandle, n: usize) -> Vec<String> {
    let Some(text) = log_file(app).and_then(|p| std::fs::read(p).ok()) else {
        return vec![];
    };
    let text = String::from_utf8_lossy(&text);
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..].iter().map(|l| l.to_string()).collect()
}

fn platform() -> String {
    format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)
}

fn ago(t: Option<u64>) -> String {
    match t {
        None => "never".into(),
        Some(t) => {
            let s = now().saturating_sub(t);
            match s {
                0..=89 => format!("{s}s ago"),
                90..=5399 => format!("{}m ago", s / 60),
                5400..=172_799 => format!("{}h ago", s / 3600),
                _ => format!("{}d ago", s / 86_400),
            }
        }
    }
}

/// A plain-text report for asking for help: versions, platform, catalog
/// health, counts of local data, and the end of the log.
pub fn diagnostics(app: &AppHandle) -> String {
    let st = state(app);
    let mut out = String::new();
    let cfg = st.config.read().unwrap();
    let _ = writeln!(out, "{} {} (Brainbox) on {}", cfg.config.name, app.package_info().version, platform());
    let _ = writeln!(out, "Generated: {} (unix time)", now());
    let _ = writeln!(out, "Config: {}", cfg.source);
    for w in &cfg.warnings {
        let _ = writeln!(out, "  warning: {w}");
    }
    drop(cfg);
    let _ = writeln!(out, "Data folder: {}", st.paths.data.display());
    if let Some(d) = log_dir(app) {
        let _ = writeln!(out, "Log folder: {}", d.display());
    }
    if let Ok(free) = fs4::available_space(&st.paths.data) {
        let _ = writeln!(out, "Free space: {}", human_bytes(free));
    }

    let u = crate::selfupdate::status(app);
    let _ = writeln!(
        out,
        "App update: {:?}{}{}",
        u.phase,
        u.latest.map(|v| format!(", latest {v}")).unwrap_or_default(),
        u.error.map(|e| format!(", error: {e}")).unwrap_or_default()
    );

    let _ = writeln!(out, "\nCatalogs:");
    {
        let sources = st.sources.lock().unwrap();
        let cats = st.catalogs.read().unwrap();
        if sources.sources.is_empty() {
            let _ = writeln!(out, "  (none)");
        }
        for s in &sources.sources {
            let c = cats.get(&s.id);
            let health = match c {
                _ if !s.enabled => "turned off".to_string(),
                None => "not loaded".to_string(),
                Some(c) if c.catalog.is_none() => format!("failed: {}", c.error.as_deref().unwrap_or("unknown error")),
                Some(c) if c.offline => format!("offline copy ({})", c.error.as_deref().unwrap_or("unknown error")),
                Some(_) => "ok".to_string(),
            };
            let games = c.and_then(|c| c.catalog.as_ref()).map(|c| format!(", {} modules, version {}", c.modules.len(), c.version)).unwrap_or_default();
            let _ = writeln!(out, "  - [{}] {} <{}>: {health}{games}, checked {}", s.id, s.display_name(), s.url, ago(s.last_checked));
        }
    }

    // Counts only: no names or other personal details in a support report.
    {
        let profiles = st.profiles.lock().unwrap();
        let assignments = st.assignments.lock().unwrap();
        let progress = st.progress.lock().unwrap();
        let _ = writeln!(out, "\nProfiles: set up {}, {} students", profiles.is_set_up(), profiles.students.len());
        let _ = writeln!(out, "Assignments: {}", assignments.students.values().map(Vec::len).sum::<usize>());
        let _ = writeln!(
            out,
            "Progress records: {} ({} events)",
            progress.values().map(|p| p.modules.len()).sum::<usize>(),
            progress.values().map(|p| p.events.len()).sum::<usize>()
        );
    }

    let log = recent_log(app, REPORT_LOG_LINES);
    let _ = writeln!(out, "\nRecent log ({} lines):", log.len());
    for l in log {
        let _ = writeln!(out, "  {l}");
    }
    out
}

pub fn human_bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_sizes() {
        assert_eq!(human_bytes(512), "512 B");
        assert_eq!(human_bytes(1536), "1.5 KB");
        assert_eq!(human_bytes(5 * 1024 * 1024 * 1024), "5.0 GB");
    }
}
