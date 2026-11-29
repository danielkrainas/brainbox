//! A catalog: one publisher's learning modules (see `module`), optionally
//! grouped into courses. The shell can follow several catalogs (see
//! `sources`).
//!
//! ```json
//! { "name": "…", "courses": [
//!     { "id": "fractions", "title": "Fractions", "modules": [ { "id": "fractions-intro", … }, … ] } ],
//!   "modules": [ { "id": "plants-drink", … } ] }
//! ```
//!
//! A course holds its modules in order; top-level `modules` are ones that
//! aren't in a course. A course can also list a top-level module by id
//! (`"modules": ["plants-drink", { "id": "fractions-intro", … }]`), which
//! moves it into the course; either way a module is in at most one course. Module ids are unique across the whole catalog, so a
//! module's key (`<sourceId>:<moduleId>`) doesn't depend on its course.
//! Parsing flattens everything into [`Catalog::modules`] (each course
//! module tagged with its course) and keeps the order in
//! [`Course::module_ids`].
//!
//! Unknown fields are ignored, so a Toybox catalog (with `games`) still
//! parses; it just has no modules.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::location::{resolve_image, Location};
use crate::module::{key, CourseRef, Module};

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
    pub courses: Vec<Course>,

    /// After [`parse`]: every module, standalone ones first, then each
    /// course's in order.
    #[serde(default)]
    pub modules: Vec<Module>,
}

/// An ordered group of modules, e.g. "Fractions" (read, watch, quiz).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Course {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub subject: Option<String>,
    #[serde(default)]
    pub ages: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub banner: Option<String>,
    /// As written in the catalog: modules, or ids of top-level modules.
    /// Moved into [`Catalog::modules`] by [`parse`].
    #[serde(default, skip_serializing)]
    pub modules: Vec<serde_json::Value>,
    /// The course's modules, in order (filled in by [`parse`]).
    #[serde(skip_deserializing)]
    pub module_ids: Vec<String>,
}

pub fn parse(bytes: &[u8]) -> Result<Catalog> {
    let mut catalog: Catalog = serde_json::from_slice(bytes)?;
    check_ids("course", catalog.courses.iter().map(|c| (c.id.as_str(), c.title.as_str())))?;
    // (course index, module id) for modules a course lists by id.
    let mut refs = Vec::new();
    for (i, c) in catalog.courses.iter_mut().enumerate() {
        if c.title.trim().is_empty() {
            return Err(Error::msg(format!("course \"{}\" has no title", c.id)));
        }
        let course = CourseRef { id: c.id.clone(), title: c.title.clone() };
        for v in std::mem::take(&mut c.modules) {
            if let serde_json::Value::String(id) = v {
                c.module_ids.push(id.clone());
                refs.push((i, id));
                continue;
            }
            let mut m: Module = serde_json::from_value(v).map_err(|e| Error::msg(format!("course \"{}\": {e}", c.id)))?;
            m.course = Some(course.clone());
            c.module_ids.push(m.id.clone());
            catalog.modules.push(m);
        }
    }
    check_ids("module", catalog.modules.iter().map(|m| (m.id.as_str(), m.title.as_str())))?;
    for (i, id) in refs {
        let c = &catalog.courses[i];
        let m = catalog
            .modules
            .iter_mut()
            .find(|m| m.id == id)
            .ok_or_else(|| Error::msg(format!("course \"{}\" lists module \"{id}\", which isn't in the catalog", c.id)))?;
        if let Some(other) = &m.course {
            return Err(Error::msg(format!("module \"{id}\" is in two courses (\"{}\" and \"{}\")", other.id, c.id)));
        }
        m.course = Some(CourseRef { id: c.id.clone(), title: c.title.clone() });
    }
    for m in &catalog.modules {
        m.validate()?;
    }
    Ok(catalog)
}

/// Ids are used in keys (`<source>:<id>`) and URLs: keep them simple and
/// unique within the catalog.
fn check_ids<'a>(what: &str, entries: impl Iterator<Item = (&'a str, &'a str)>) -> Result<()> {
    let mut seen = std::collections::HashSet::new();
    for (id, name) in entries {
        if id.trim().is_empty() {
            return Err(Error::msg(format!("{what} \"{name}\" has an empty id")));
        }
        if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.') || id.starts_with('.') {
            return Err(Error::msg(format!("{what} id \"{id}\" may only contain letters, digits, '-', '_' and '.'")));
        }
        if !seen.insert(id) {
            return Err(Error::msg(format!("duplicate {what} id \"{id}\"")));
        }
    }
    Ok(())
}

/// A course as the UI gets it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseView {
    /// `<sourceId>:<courseId>`.
    pub id: String,
    pub source_id: String,
    pub course_id: String,
    pub title: String,
    pub description: String,
    pub subject: Option<String>,
    pub ages: Option<String>,
    pub tags: Vec<String>,
    pub author: Option<String>,
    pub icon: Option<String>,
    pub banner: Option<String>,
    /// Module keys, in course order.
    pub modules: Vec<String>,
}

impl CourseView {
    pub fn from_course(c: &Course, base: Option<&Location>, source_id: &str) -> Self {
        let nonblank = |s: &Option<String>| s.clone().filter(|s| !s.trim().is_empty());
        CourseView {
            id: key(source_id, &c.id),
            source_id: source_id.to_string(),
            course_id: c.id.clone(),
            title: c.title.clone(),
            description: c.description.clone(),
            subject: nonblank(&c.subject),
            ages: nonblank(&c.ages),
            tags: c.tags.clone(),
            author: nonblank(&c.author),
            icon: resolve_image(&c.icon, base),
            banner: resolve_image(&c.banner, base),
            modules: c.module_ids.iter().map(|m| key(source_id, m)).collect(),
        }
    }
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
    fn flattens_courses_in_order() {
        let c = parse(br#"{"modules":[{"id":"solo","title":"Solo","type":"article","entry":"s.md"}],
            "courses":[{"id":"fr","title":"Fractions","modules":[
                {"id":"fr-read","title":"Read","type":"article","entry":"r.md"},
                {"id":"fr-quiz","title":"Quiz","type":"quiz","entry":"q.json"}]}]}"#).unwrap();
        let ids: Vec<_> = c.modules.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["solo", "fr-read", "fr-quiz"]);
        assert_eq!(c.courses[0].module_ids, ["fr-read", "fr-quiz"]);
        assert!(c.courses[0].modules.is_empty());
        assert!(c.modules[0].course.is_none());
        assert_eq!(c.modules[2].course.as_ref().map(|r| r.title.as_str()), Some("Fractions"));
        let v = CourseView::from_course(&c.courses[0], None, "s1");
        assert_eq!((v.id.as_str(), v.modules.as_slice()), ("s1:fr", ["s1:fr-read".to_string(), "s1:fr-quiz".to_string()].as_slice()));
    }

    #[test]
    fn courses_can_list_modules_by_id() {
        let c = parse(br#"{"modules":[{"id":"a","title":"A","type":"article","entry":"a.md"},{"id":"b","title":"B","type":"article","entry":"b.md"}],
            "courses":[{"id":"co","title":"Co","modules":["b",{"id":"x","title":"X","type":"quiz","entry":"x.json"},"a"]}]}"#).unwrap();
        assert_eq!(c.courses[0].module_ids, ["b", "x", "a"]);
        assert!(c.modules.iter().all(|m| m.course.as_ref().map(|r| r.id.as_str()) == Some("co")));

        let m = r#"{"id":"a","title":"A","type":"article","entry":"a.md"}"#;
        assert!(parse(br#"{"courses":[{"id":"co","title":"Co","modules":["nope"]}]}"#).is_err(), "unknown id");
        assert!(parse(format!(r#"{{"modules":[{m}],"courses":[{{"id":"c","title":"C","modules":["a"]}},{{"id":"d","title":"D","modules":["a"]}}]}}"#).as_bytes()).is_err(), "two courses");
        assert!(parse(format!(r#"{{"courses":[{{"id":"c","title":"C","modules":[{m}]}},{{"id":"d","title":"D","modules":["a"]}}]}}"#).as_bytes()).is_err(), "inline and by id");
        assert!(parse(br#"{"courses":[{"id":"c","title":"C","modules":[{"id":"a"}]}]}"#).is_err(), "bad inline module");
    }

    #[test]
    fn rejects_bad_courses() {
        let m = |id: &str| format!(r#"{{"id":"{id}","title":"A","type":"article","entry":"a.md"}}"#);
        // Module ids are unique across courses and standalone modules.
        assert!(parse(format!(r#"{{"modules":[{}],"courses":[{{"id":"c","title":"C","modules":[{}]}}]}}"#, m("a"), m("a")).as_bytes()).is_err());
        assert!(parse(format!(r#"{{"courses":[{{"id":"c","title":"C","modules":[{}]}},{{"id":"d","title":"D","modules":[{}]}}]}}"#, m("a"), m("a")).as_bytes()).is_err());
        assert!(parse(br#"{"courses":[{"id":"c","title":"C"},{"id":"c","title":"D"}]}"#).is_err(), "duplicate course");
        assert!(parse(br#"{"courses":[{"id":"c:d","title":"C"}]}"#).is_err(), "bad course id");
        assert!(parse(br#"{"courses":[{"id":"c","title":" "}]}"#).is_err(), "blank title");
        // A module can't claim a course itself.
        let c = parse(br#"{"modules":[{"id":"a","title":"A","type":"article","entry":"a.md","course":{"id":"x","title":"X"}}]}"#).unwrap();
        assert!(c.modules[0].course.is_none());
    }

    #[test]
    fn rejects_bad_ids() {
        let m = |id: &str| format!(r#"{{"id":"{id}","title":"A","type":"article","entry":"a.md"}}"#);
        assert!(parse(format!(r#"{{"modules":[{}]}}"#, m("a:b")).as_bytes()).is_err());
        assert!(parse(format!(r#"{{"modules":[{}]}}"#, m("../evil")).as_bytes()).is_err());
        assert!(parse(format!(r#"{{"modules":[{},{}]}}"#, m("a"), m("a")).as_bytes()).is_err());
    }
}
