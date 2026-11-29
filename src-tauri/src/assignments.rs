//! Which modules each student has been assigned. Stored in
//! `assignments.json` in the app data directory.
//!
//! An assignment points at a module by `<sourceId>:<moduleId>` and also keeps
//! the catalog URL (what anonymous progress events will carry) and a small
//! snapshot of the module, so a student's list still makes sense while its
//! catalog is offline, turned off or removed. Re-adding a removed catalog
//! reuses its source id, which reconnects its assignments.
//!
//! A student can also *follow* a course. Following assigns the course's
//! modules, and when its catalog later adds modules to the course they're
//! assigned too ([`Assignments::sync_follows`]). A follow remembers which of
//! the course's modules it has already seen, so a module the admin unassigns
//! by hand stays unassigned.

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
    /// Student id -> the courses they follow.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub follows: BTreeMap<String, Vec<Follow>>,
}

fn one() -> u32 {
    1
}

impl Default for Assignments {
    fn default() -> Self {
        Assignments { version: 1, students: BTreeMap::new(), follows: BTreeMap::new() }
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

/// A student following a course: new modules in it get assigned to them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Follow {
    /// `<sourceId>:<courseId>`, the same as `CourseView::id`.
    pub id: String,
    pub source_id: String,
    pub course_id: String,
    pub catalog_url: String,
    pub followed_at: u64,
    /// Snapshot of the course title.
    pub title: String,
    /// Keys of the course's modules this follow has already handled
    /// (assigned, or there when it started). Only modules not in here get
    /// assigned automatically.
    #[serde(default)]
    pub seen: Vec<String>,
}

impl Follow {
    pub fn new(source_id: &str, course_id: &str, title: &str, catalog_url: &str, module_keys: Vec<String>) -> Self {
        Follow {
            id: module::key(source_id, course_id),
            source_id: source_id.to_string(),
            course_id: course_id.to_string(),
            catalog_url: catalog_url.to_string(),
            followed_at: now(),
            title: title.to_string(),
            seen: module_keys,
        }
    }
}

/// A loaded course, as [`Assignments::sync_follows`] needs it.
pub struct CourseInfo {
    pub title: String,
    /// Module keys, in course order.
    pub modules: Vec<String>,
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
        self.follows.remove(student_id);
    }

    pub fn follows_of(&self, student_id: &str) -> &[Follow] {
        self.follows.get(student_id).map_or(&[], Vec::as_slice)
    }

    /// Start following a course. Following again keeps the original follow
    /// and adds `f.seen` to what it has seen.
    pub fn follow(&mut self, student_id: &str, f: Follow) {
        let list = self.follows.entry(student_id.to_string()).or_default();
        match list.iter_mut().find(|x| x.id == f.id) {
            Some(cur) => {
                for k in f.seen {
                    if !cur.seen.contains(&k) {
                        cur.seen.push(k);
                    }
                }
            }
            None => list.push(f),
        }
    }

    /// Stop following a course. Its modules stay assigned.
    pub fn unfollow(&mut self, student_id: &str, course_key: &str) {
        if let Some(list) = self.follows.get_mut(student_id) {
            list.retain(|f| f.id != course_key);
            if list.is_empty() {
                self.follows.remove(student_id);
            }
        }
    }

    /// Assign followed courses' modules that the follows haven't seen yet,
    /// from the loaded catalogs (courses and modules by key). Follows of
    /// courses that aren't loaded are left alone. Returns how many modules
    /// were assigned, and whether anything changed.
    pub fn sync_follows(&mut self, courses: &HashMap<String, CourseInfo>, modules: &HashMap<String, Module>) -> (usize, bool) {
        let (mut added, mut changed) = (0, false);
        for (student, follows) in self.follows.iter_mut() {
            let list = self.students.entry(student.clone()).or_default();
            for f in follows.iter_mut() {
                let Some(c) = courses.get(&f.id) else { continue };
                if f.title != c.title {
                    f.title = c.title.clone();
                    changed = true;
                }
                for k in &c.modules {
                    if f.seen.contains(k) {
                        continue;
                    }
                    let Some(m) = modules.get(k) else { continue };
                    f.seen.push(k.clone());
                    changed = true;
                    if !list.iter().any(|a| &a.id == k) {
                        list.push(Assignment::new(&f.source_id, m, &f.catalog_url));
                        added += 1;
                    }
                }
            }
        }
        self.students.retain(|_, l| !l.is_empty());
        (added, changed)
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

    fn course_catalog(ids: &[&str]) -> (HashMap<String, CourseInfo>, HashMap<String, Module>) {
        let ms: Vec<String> = ids.iter().map(|id| format!(r#"{{"id":"{id}","title":"{id}","type":"article","entry":"https://x/{id}.md"}}"#)).collect();
        let json = format!(r#"{{"courses":[{{"id":"co","title":"Course","modules":[{}]}}]}}"#, ms.join(","));
        let cat = crate::catalog::parse(json.as_bytes()).unwrap();
        let co = &cat.courses[0];
        let courses = HashMap::from([("c:co".to_string(), CourseInfo { title: co.title.clone(), modules: co.module_ids.iter().map(|m| module::key("c", m)).collect() })]);
        let modules = cat.modules.iter().map(|m| (module::key("c", &m.id), m.clone())).collect();
        (courses, modules)
    }

    #[test]
    fn follows_pick_up_new_modules_once() {
        let mut s = Assignments::default();
        s.assign("kid", [a("c:one"), a("c:two")]);
        s.follow("kid", Follow::new("c", "co", "Course", "https://x/catalog.json", vec!["c:one".into(), "c:two".into()]));

        let (courses, modules) = course_catalog(&["one", "two"]);
        assert_eq!(s.sync_follows(&courses, &modules), (0, false), "nothing new");

        // The catalog adds a module: it gets assigned, in the course.
        let (courses, modules) = course_catalog(&["one", "two", "three"]);
        assert_eq!(s.sync_follows(&courses, &modules), (1, true));
        let added = s.for_student("kid").iter().find(|x| x.id == "c:three").unwrap();
        assert_eq!(added.course.as_ref().map(|c| c.id.as_str()), Some("co"));
        assert_eq!(s.sync_follows(&courses, &modules), (0, false));

        // Unassigned by hand: it stays unassigned.
        s.unassign("kid", &["c:three".into()]);
        assert_eq!(s.sync_follows(&courses, &modules), (0, false));

        // Not loaded: left alone. Unfollowed: no more new modules.
        assert_eq!(s.sync_follows(&HashMap::new(), &HashMap::new()), (0, false));
        s.unfollow("kid", "c:co");
        assert!(s.follows.is_empty());
        let (courses, modules) = course_catalog(&["one", "two", "three", "four"]);
        assert_eq!(s.sync_follows(&courses, &modules), (0, false));
        assert_eq!(s.for_student("kid").len(), 2);
    }

    #[test]
    fn following_again_merges_and_removing_a_student_drops_follows() {
        let mut s = Assignments::default();
        s.follow("kid", Follow::new("c", "co", "Course", "u", vec!["c:one".into()]));
        s.follow("kid", Follow::new("c", "co", "Course", "u", vec!["c:one".into(), "c:two".into()]));
        assert_eq!(s.follows_of("kid").len(), 1);
        assert_eq!(s.follows_of("kid")[0].seen, ["c:one", "c:two"]);
        s.remove_student("kid");
        assert!(s.follows.is_empty());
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
