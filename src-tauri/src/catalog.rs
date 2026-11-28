//! A catalog: one publisher's list of learning modules (see `module`). The
//! shell can follow several catalogs (see `sources`).
//!
//! Unknown fields are ignored, so a Toybox catalog (with `games`) still
//! parses; it just has no modules.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::module::Module;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    #[serde(default)]
    pub version: String,

    // ---- Optional publisher info (relative URLs resolve against the
    // catalog) ----
    /// Display name of the catalog, e.g. "Backyard Science Club".
    #[serde(default)]
    pub name: Option<String>,
    /// Who publishes it.
    #[serde(default)]
    pub publisher: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub website: Option<String>,
    #[serde(default)]
    pub support_url: Option<String>,
    /// Accent color (`#rrggbb`) for this catalog's icon.
    #[serde(default)]
    pub accent: Option<String>,

    #[serde(default)]
    pub modules: Vec<Module>,
}

pub fn parse(bytes: &[u8]) -> Result<Catalog> {
    let catalog: Catalog = serde_json::from_slice(bytes)?;
    check_ids(catalog.modules.iter().map(|m| (m.id.as_str(), m.title.as_str())))?;
    for m in &catalog.modules {
        m.validate()?;
    }
    Ok(catalog)
}

/// Ids are used in keys (`<source>:<id>`) and URLs: keep them simple and
/// unique within the catalog.
fn check_ids<'a>(entries: impl Iterator<Item = (&'a str, &'a str)>) -> Result<()> {
    let mut seen = std::collections::HashSet::new();
    for (id, name) in entries {
        if id.trim().is_empty() {
            return Err(Error::msg(format!("module \"{name}\" has an empty id")));
        }
        if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.') || id.starts_with('.') {
            return Err(Error::msg(format!("module id \"{id}\" may only contain letters, digits, '-', '_' and '.'")));
        }
        if !seen.insert(id) {
            return Err(Error::msg(format!("duplicate module id \"{id}\"")));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_publisher_fields() {
        let c = parse(br##"{"name":"Backyard Science","publisher":"BSC","icon":"icon.png",
            "website":"https://bsc.example","supportUrl":"mailto:hi@bsc.example","accent":"#e0a030","modules":[]}"##).unwrap();
        assert_eq!(c.publisher.as_deref(), Some("BSC"));
        assert_eq!(c.support_url.as_deref(), Some("mailto:hi@bsc.example"));
        assert_eq!(c.accent.as_deref(), Some("#e0a030"));
        assert!(parse(br#"{"modules":[]}"#).unwrap().name.is_none());
    }

    #[test]
    fn toybox_catalogs_parse_with_no_modules() {
        let c = parse(br#"{"games":[{"id":"g","name":"G","version":"1"}]}"#).unwrap();
        assert!(c.modules.is_empty());
    }

    #[test]
    fn rejects_bad_ids() {
        let m = |id: &str| format!(r#"{{"id":"{id}","title":"A","type":"article","entry":"a.md"}}"#);
        assert!(parse(format!(r#"{{"modules":[{}]}}"#, m("a:b")).as_bytes()).is_err());
        assert!(parse(format!(r#"{{"modules":[{}]}}"#, m("../evil")).as_bytes()).is_err());
        assert!(parse(format!(r#"{{"modules":[{},{}]}}"#, m("a"), m("a")).as_bytes()).is_err());
    }
}
