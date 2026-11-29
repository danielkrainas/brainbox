//! Backups of everything local to this computer: profiles (with the
//! password/PIN hashes, so they keep working), assignments, progress, the
//! catalog list and settings. One JSON file the parent keeps somewhere safe.
//!
//! Restoring replaces all of that. Catalog source ids are chosen when a
//! catalog is added, so they can differ between computers: restoring re-adds
//! each catalog by URL and rewrites every assignment and progress key to the
//! local id.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::assignments::Assignments;
use crate::error::{Error, Result};
use crate::profiles::ProfileStore;
use crate::progress::StudentProgress;
use crate::settings::Settings;
use crate::sources::SourceList;
use crate::util::{key, now, split_key};

pub const FORMAT: &str = "brainbox-backup";
const VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Backup {
    pub format: String,
    pub version: u32,
    pub created_at: u64,
    #[serde(default)]
    pub app_version: String,
    pub profiles: ProfileStore,
    #[serde(default)]
    pub assignments: Assignments,
    /// Student id -> progress.
    #[serde(default)]
    pub progress: BTreeMap<String, StudentProgress>,
    #[serde(default)]
    pub catalogs: Vec<BackupCatalog>,
    #[serde(default)]
    pub settings: Settings,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupCatalog {
    pub id: String,
    pub url: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

/// What a backup holds, for the confirmation dialog (no names).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub created_at: u64,
    pub app_version: String,
    pub students: usize,
    pub assignments: usize,
    pub progress_records: usize,
    pub catalogs: usize,
}

impl Backup {
    pub fn new(
        app_version: &str,
        profiles: &ProfileStore,
        assignments: &Assignments,
        progress: &BTreeMap<String, StudentProgress>,
        sources: &SourceList,
        settings: &Settings,
    ) -> Backup {
        Backup {
            format: FORMAT.into(),
            version: VERSION,
            created_at: now(),
            app_version: app_version.into(),
            profiles: profiles.clone(),
            assignments: assignments.clone(),
            progress: progress.clone(),
            catalogs: sources
                .sources
                .iter()
                .map(|s| BackupCatalog { id: s.id.clone(), url: s.url.clone(), label: s.label.clone(), enabled: s.enabled })
                .collect(),
            settings: settings.clone(),
        }
    }

    pub fn parse(bytes: &[u8]) -> Result<Backup> {
        let v: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| Error::msg("That file isn't a Brainbox backup."))?;
        if v.get("format").and_then(|f| f.as_str()) != Some(FORMAT) {
            return Err(Error::msg("That file isn't a Brainbox backup."));
        }
        let b: Backup = serde_json::from_value(v).map_err(|e| Error::msg(format!("This backup is damaged: {e}")))?;
        if b.version > VERSION {
            return Err(Error::msg("This backup was made by a newer version of Brainbox. Update Brainbox, then try again."));
        }
        if !b.profiles.is_set_up() {
            return Err(Error::msg("This backup has no admin password, so it can't be restored."));
        }
        Ok(b)
    }

    pub fn summary(&self) -> Summary {
        Summary {
            created_at: self.created_at,
            app_version: self.app_version.clone(),
            students: self.profiles.students.len(),
            assignments: self.assignments.students.values().map(Vec::len).sum(),
            progress_records: self.progress.values().map(|p| p.modules.len()).sum(),
            catalogs: self.catalogs.len(),
        }
    }

    /// Fit the backup to this computer's catalog list: add its catalogs
    /// (re-using any already here, by URL) and rewrite assignment and
    /// progress keys to the local source ids. Returns the new source list,
    /// assignments and progress.
    pub fn plan(&self, local: &SourceList) -> Result<(SourceList, Assignments, BTreeMap<String, StudentProgress>)> {
        let mut sources = local.clone();
        let mut ids: HashMap<String, String> = HashMap::new();
        for c in &self.catalogs {
            match sources.add(&c.url, c.label.clone()) {
                Ok((id, added)) => {
                    if added && !c.enabled {
                        if let Some(s) = sources.get_mut(&id) {
                            s.enabled = false;
                        }
                    }
                    ids.insert(c.id.clone(), id);
                }
                Err(e) => log::warn!("backup: skipping catalog {}: {e}", c.url),
            }
        }
        let remap = |k: &str| -> String {
            match split_key(k) {
                Some((sid, mid)) => ids.get(sid).map_or_else(|| k.to_string(), |new| key(new, mid)),
                None => k.to_string(),
            }
        };

        let mut assignments = self.assignments.clone();
        for a in assignments.students.values_mut().flatten() {
            if let Some(new) = ids.get(&a.source_id) {
                a.source_id = new.clone();
                a.id = key(new, &a.module_id);
            }
        }
        for f in assignments.follows.values_mut().flatten() {
            if let Some(new) = ids.get(&f.source_id) {
                f.source_id = new.clone();
                f.id = key(new, &f.course_id);
            }
            f.seen = f.seen.iter().map(|k| remap(k)).collect();
        }
        let progress = self
            .progress
            .iter()
            .map(|(student, p)| {
                let mut p = p.clone();
                p.modules = p.modules.into_iter().map(|(k, v)| (remap(&k), v)).collect();
                (student.clone(), p)
            })
            .collect();
        Ok((sources, assignments, progress))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assignments::Assignment;
    use crate::module::ModuleKind;
    use crate::profiles::NewStudent;

    fn backup_with(catalog_id: &str, url: &str) -> Backup {
        let mut profiles = ProfileStore::default();
        profiles.onboard("hash".into(), vec![NewStudent { alias: "Ada".into(), first_name: None }]).unwrap();
        let kid = profiles.students[0].id.clone();
        let mut assignments = Assignments::default();
        assignments.assign(
            &kid,
            [Assignment {
                id: key(catalog_id, "m1"),
                source_id: catalog_id.into(),
                module_id: "m1".into(),
                catalog_url: url.into(),
                assigned_at: 1,
                title: "M1".into(),
                kind: ModuleKind::Article,
                subject: None,
                course: None,
            }],
        );
        assignments.follow(&kid, crate::assignments::Follow::new(catalog_id, "co", "Course", url, vec![key(catalog_id, "m1")]));
        let mut progress = BTreeMap::new();
        let mut p = StudentProgress::default();
        let m = crate::catalog::parse(br#"{"modules":[{"id":"m1","title":"M1","type":"article","entry":"a.md"}]}"#).unwrap().modules.remove(0);
        let k = key(catalog_id, "m1");
        p.apply(&crate::progress::Subject { key: &k, module: &m, catalog_url: url }, crate::progress::Report::Opened).unwrap();
        progress.insert(kid, p);
        let mut sources = SourceList::default();
        sources.sources.push(crate::sources::Source { id: catalog_id.into(), url: url.into(), enabled: true, ..Default::default() });
        Backup::new("0.1.0", &profiles, &assignments, &progress, &sources, &Settings::default())
    }

    #[test]
    fn round_trips_and_summarises() {
        let b = backup_with("abc123", "https://x.example/catalog.json");
        let again = Backup::parse(&serde_json::to_vec(&b).unwrap()).unwrap();
        let s = again.summary();
        assert_eq!((s.students, s.assignments, s.progress_records, s.catalogs), (1, 1, 1, 1));
    }

    #[test]
    fn remaps_catalog_ids_to_this_computer() {
        let b = backup_with("old-id", "https://x.example/catalog.json");
        // This computer already follows the same catalog under another id.
        let mut local = SourceList::default();
        let (local_id, _) = local.add("https://x.example/catalog.json", None).unwrap();
        assert_ne!(local_id, "old-id");
        let (sources, assignments, progress) = b.plan(&local).unwrap();
        assert_eq!(sources.sources.len(), 1, "no duplicate catalog");
        let a = assignments.students.values().next().unwrap()[0].clone();
        assert_eq!((a.source_id.as_str(), a.id.clone()), (local_id.as_str(), key(&local_id, "m1")));
        let p = progress.values().next().unwrap();
        assert!(p.modules.contains_key(&key(&local_id, "m1")));
        let f = assignments.follows.values().next().unwrap()[0].clone();
        assert_eq!((f.source_id.as_str(), f.id.clone(), f.seen), (local_id.as_str(), key(&local_id, "co"), vec![key(&local_id, "m1")]));
    }

    #[test]
    fn adds_missing_catalogs() {
        let b = backup_with("old-id", "https://x.example/catalog.json");
        let (sources, assignments, _) = b.plan(&SourceList::default()).unwrap();
        let s = &sources.sources[0];
        assert_eq!(s.url, "https://x.example/catalog.json");
        assert_eq!(assignments.students.values().next().unwrap()[0].source_id, s.id);
    }

    #[test]
    fn rejects_other_files() {
        assert!(Backup::parse(b"{}").is_err());
        assert!(Backup::parse(b"not json").is_err());
        assert!(Backup::parse(br#"{"format":"brainbox-backup","version":99,"createdAt":1,"profiles":{}}"#).is_err());
        // A store that was never set up has no admin password.
        assert!(Backup::parse(br#"{"format":"brainbox-backup","version":1,"createdAt":1,"profiles":{}}"#).is_err());
    }
}
