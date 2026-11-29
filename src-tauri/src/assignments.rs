//! Which modules each student has been assigned. Stored in
//! `assignments.json` in the app data directory.
//!
//! An assignment points at a module by `<sourceId>:<moduleId>` and also keeps
//! the catalog URL (what anonymous progress events will carry) and a small
//! snapshot of the module, so a student's list still makes sense while its
//! catalog is offline, turned off or removed. Re-adding a removed catalog
//! reuses its source id, which reconnects its assignments.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::util::{now, write_atomic};
use crate::module::{self, CourseRef, Module, ModuleKind};

pub const FILE_NAME: &str = "assignments.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Assignments {
    #[serde(default = "one")]
    pub version: u32,
    /// Student id -> their assignments, oldest first.
    #[serde(default)]
    pub students: BTreeMap<String, Vec<Assignment>>,
}

fn one() -> u32 {
    1
}

impl Default for Assignments {
    fn default() -> Self {
        Assignments { version: 1, students: BTreeMap::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Assignment {
    /// `<sourceId>:<moduleId>`, the same as `ModuleView::id`.
    pub id: String,
    pub source_id: String,
    pub module_id: String,
    pub catalog_url: String,
    pub assigned_at: u64,
    // Snapshot, for when the module isn't in the loaded catalogs.
    pub title: String,
    #[serde(rename = "type")]
    pub kind: ModuleKind,
    #[serde(default)]
    pub subject: Option<String>,
    /// The course the module is in (its id within the catalog, and title).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub course: Option<CourseRef>,
}

impl Assignment {
    pub fn new(source_id: &str, m: &Module, catalog_url: &str) -> Self {
        Assignment {
            id: module::key(source_id, &m.id),
            source_id: source_id.to_string(),
            module_id: m.id.clone(),
            catalog_url: catalog_url.to_string(),
            assigned_at: now(),
            title: m.title.clone(),
            kind: m.kind,
            subject: m.subject.clone(),
            course: m.course.clone(),
        }
    }
}

impl Assignments {
    pub fn load(path: &Path) -> Assignments {
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
                log::warn!("{FILE_NAME} is corrupt ({e}); starting fresh");
                let _ = std::fs::rename(path, path.with_extension("json.corrupt"));
                Assignments::default()
            }),
            Err(_) => Assignments::default(),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_atomic(path, &serde_json::to_vec_pretty(self)?)
    }

    pub fn for_student(&self, student_id: &str) -> &[Assignment] {
        self.students.get(student_id).map_or(&[], Vec::as_slice)
    }

    /// Assign, skipping ones the student already has. Returns how many were new.
    pub fn assign(&mut self, student_id: &str, items: impl IntoIterator<Item = Assignment>) -> usize {
        let list = self.students.entry(student_id.to_string()).or_default();
        let mut added = 0;
        for a in items {
            if !list.iter().any(|x| x.id == a.id) {
                list.push(a);
                added += 1;
            }
        }
        added
    }

    pub fn unassign(&mut self, student_id: &str, module_ids: &[String]) {
        if let Some(list) = self.students.get_mut(student_id) {
            list.retain(|a| !module_ids.contains(&a.id));
            if list.is_empty() {
                self.students.remove(student_id);
            }
        }
    }

    pub fn remove_student(&mut self, student_id: &str) {
        self.students.remove(student_id);
    }

    /// Refresh snapshots from the loaded catalogs' modules (by key). Returns
    /// whether any changed.
    pub fn refresh_snapshots(&mut self, modules: &HashMap<String, Module>) -> bool {
        let mut changed = false;
        for a in self.students.values_mut().flatten() {
            if let Some(m) = modules.get(&a.id) {
                if a.title != m.title || a.kind != m.kind || a.subject != m.subject || a.course != m.course {
                    (a.title, a.kind, a.subject, a.course) = (m.title.clone(), m.kind, m.subject.clone(), m.course.clone());
                    changed = true;
                }
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(id: &str) -> Assignment {
        let (s, m) = id.split_once(':').unwrap();
        Assignment {
            id: id.into(),
            source_id: s.into(),
            module_id: m.into(),
            catalog_url: "https://x/catalog.json".into(),
            assigned_at: 1,
            title: m.into(),
            kind: ModuleKind::Article,
            subject: None,
            course: None,
        }
    }

    #[test]
    fn assigning_twice_is_a_no_op() {
        let mut s = Assignments::default();
        assert_eq!(s.assign("kid", [a("c:one"), a("c:two")]), 2);
        assert_eq!(s.assign("kid", [a("c:one"), a("c:three")]), 1);
        let ids: Vec<_> = s.for_student("kid").iter().map(|x| x.id.as_str()).collect();
        assert_eq!(ids, ["c:one", "c:two", "c:three"]);
    }

    #[test]
    fn unassigning_the_last_module_drops_the_student() {
        let mut s = Assignments::default();
        s.assign("kid", [a("c:one"), a("c:two")]);
        s.unassign("kid", &["c:one".into()]);
        assert_eq!(s.for_student("kid").len(), 1);
        s.unassign("kid", &["c:two".into()]);
        assert!(s.students.is_empty());
        assert!(s.for_student("nobody").is_empty());
    }

    #[test]
    fn snapshots_follow_the_catalog() {
        let mut s = Assignments::default();
        s.assign("kid", [a("c:one")]);
        let m = crate::catalog::parse(br#"{"modules":[{"id":"one","title":"Renamed","type":"quiz","entry":"https://x/q.json"}]}"#).unwrap();
        let views = HashMap::from([("c:one".to_string(), m.modules[0].clone())]);
        assert!(s.refresh_snapshots(&views));
        assert_eq!(s.for_student("kid")[0].title, "Renamed");
        assert_eq!(s.for_student("kid")[0].kind, ModuleKind::Quiz);
        assert!(!s.refresh_snapshots(&views), "unchanged the second time");

        // Moved into a course.
        let c = crate::catalog::parse(br#"{"courses":[{"id":"co","title":"Course","modules":[{"id":"one","title":"Renamed","type":"quiz","entry":"https://x/q.json"}]}]}"#).unwrap();
        let views = HashMap::from([("c:one".to_string(), c.modules[0].clone())]);
        assert!(s.refresh_snapshots(&views));
        assert_eq!(s.for_student("kid")[0].course.as_ref().map(|c| c.id.as_str()), Some("co"));
    }
}
