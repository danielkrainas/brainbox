//! Small helpers shared across the backend.

use std::path::Path;

use crate::error::Result;

/// Write a file so readers never see it half-written.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Seconds since the Unix epoch.
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// `<sourceId>:<id>`: an entry's key across catalogs.
pub fn key(source_id: &str, id: &str) -> String {
    format!("{source_id}:{id}")
}

pub fn split_key(key: &str) -> Option<(&str, &str)> {
    key.split_once(':').filter(|(s, i)| !s.is_empty() && !i.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip() {
        assert_eq!(split_key(&key("src", "mod")), Some(("src", "mod")));
        assert_eq!(split_key("nocolon"), None);
        assert_eq!(split_key(":x"), None);
    }
}
