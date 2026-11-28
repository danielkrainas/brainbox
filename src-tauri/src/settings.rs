//! App-wide settings (not per profile), in `settings.json`.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::util::write_atomic;

pub const FILE_NAME: &str = "settings.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// Download Brainbox updates in the background (installed on restart).
    #[serde(default = "yes")]
    pub auto_update_launcher: bool,
    /// Where to send anonymous progress events (off when `None`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync_endpoint: Option<String>,
}

fn yes() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Settings { auto_update_launcher: true, sync_endpoint: None }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Settings {
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_atomic(path, &serde_json::to_vec_pretty(self)?)
    }
}
