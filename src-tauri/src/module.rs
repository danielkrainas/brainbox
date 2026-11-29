//! Learning modules: the entries of a Brainbox catalog.
//!
//! A module is one piece of learning (an article, a video, a quiz, an
//! interactive HTML page, or an external link) with a single entry point.
//! The shell is the engine: it renders every type itself (see the module
//! runtime), except `external`, which opens in the system browser.
//!
//! ```json
//! {
//!   "id": "fractions-intro",
//!   "title": "Introduction to fractions",
//!   "type": "quiz",
//!   "entry": "fractions/quiz.json",
//!   "subject": "Math", "ages": "8-10", "estimatedMinutes": 10,
//!   "completion": { "mode": "score", "pass": 0.7 }
//! }
//! ```
//!
//! Relative URLs (entry, icon, banner, package) resolve against the catalog.
//! A module with a `package` (a zip, see `packages`) has its `entry` inside
//! the zip instead.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::location::{resolve_image, Location};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModuleKind {
    /// Markdown (`.md`) or HTML to read.
    Article,
    /// A video file the shell plays.
    Video,
    /// A quiz definition (JSON) the shell runs and scores.
    Quiz,
    /// An interactive page run in a sandbox; it can report progress.
    Html,
    /// A web page opened in the system browser.
    External,
    /// A worksheet (PDF or image) the student prints and does on paper. An
    /// admin checks it against the `answerKey` and records the result.
    Printable,
}

/// File types a printable (and its answer key) may be: opened with the
/// system's viewer, so nothing that could run.
pub const PRINTABLE_EXTS: &[&str] = &["pdf", "png", "jpg", "jpeg", "gif", "webp"];

fn printable_ext_ok(path: &str) -> bool {
    let p = path.split(['?', '#']).next().unwrap_or_default();
    p.rsplit_once('.').is_some_and(|(_, e)| PRINTABLE_EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

/// How a module counts as completed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CompletionMode {
    /// Opened and read / watched to the end.
    View,
    /// Scored at least `pass` (0-1). Quizzes and HTML modules.
    Score,
    /// The student (or admin) marks it done.
    Manual,
    /// The HTML module says so through the runtime API.
    Reported,
    /// An admin grades it (printables). With `pass`, the grade must reach it.
    Graded,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Completion {
    pub mode: CompletionMode,
    /// Pass mark for `score`, 0-1. Without one, finishing counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pass: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Module {
    pub id: String,
    pub title: String,
    #[serde(rename = "type")]
    pub kind: ModuleKind,
    /// The content: a file/URL for every type (relative to the catalog), or
    /// a path inside `package`.
    pub entry: String,
    /// The module's files as one zip; see `packages`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<crate::packages::Package>,
    /// Content revision, recorded with progress so a parent can tell an
    /// attempt at an older version apart. Free text.
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: String,

    // ---- Optional metadata ----
    #[serde(default)]
    pub subject: Option<String>,
    /// Suggested ages, free text ("8-10", "7+").
    #[serde(default)]
    pub ages: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub estimated_minutes: Option<u32>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    /// Wide 16:9 artwork for cards.
    #[serde(default)]
    pub banner: Option<String>,
    #[serde(default)]
    pub featured: bool,
    /// Defaults by type; see [`Module::completion`].
    #[serde(default, rename = "completion")]
    pub completion_rule: Option<Completion>,
    /// Printables: the grading guide / answer sheet (a file like `entry`).
    /// Only admins can open it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer_key: Option<String>,
    /// Printables: how many marks it's out of (pre-fills grading).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<u32>,
    /// The course this module is in, set by `catalog::parse` (never read
    /// from the catalog's module entry itself).
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub course: Option<CourseRef>,
}

/// Which course a module belongs to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CourseRef {
    pub id: String,
    pub title: String,
}

impl Module {
    /// The completion rule, filling in the default for the type.
    pub fn completion(&self) -> Completion {
        self.completion_rule.unwrap_or(Completion {
            mode: match self.kind {
                ModuleKind::Article | ModuleKind::Video => CompletionMode::View,
                ModuleKind::Quiz => CompletionMode::Score,
                ModuleKind::Html => CompletionMode::Reported,
                ModuleKind::External => CompletionMode::Manual,
                ModuleKind::Printable => CompletionMode::Graded,
            },
            pass: None,
        })
    }

    /// Checks beyond what serde enforces. `what` names the module in errors.
    pub fn validate(&self) -> Result<()> {
        let what = format!("module \"{}\"", self.id);
        if self.title.trim().is_empty() {
            return Err(Error::msg(format!("{what} has no title")));
        }
        if self.entry.trim().is_empty() {
            return Err(Error::msg(format!("{what} has no entry")));
        }
        if let Some(p) = &self.package {
            p.validate(&what)?;
            if self.kind == ModuleKind::External {
                return Err(Error::msg(format!("{what}: an external module can't have a package")));
            }
            if !crate::packages::check_inner_path(self.entry.trim()) {
                return Err(Error::msg(format!("{what}: with a package, \"entry\" must be a path inside the zip")));
            }
        }
        if self.kind == ModuleKind::Printable {
            for (field, path) in [("entry", Some(&self.entry)), ("answerKey", self.answer_key.as_ref())] {
                if let Some(p) = path {
                    if !printable_ext_ok(p.trim()) {
                        return Err(Error::msg(format!("{what}: a printable's {field} must be a {} file", PRINTABLE_EXTS.join("/"))));
                    }
                }
            }
            if let Some(k) = &self.answer_key {
                if self.package.is_some() && !crate::packages::check_inner_path(k.trim()) {
                    return Err(Error::msg(format!("{what}: with a package, \"answerKey\" must be a path inside the zip")));
                }
            }
        } else if self.answer_key.is_some() || self.points.is_some() {
            return Err(Error::msg(format!("{what}: \"answerKey\" and \"points\" are only for printables")));
        }
        if self.points == Some(0) {
            return Err(Error::msg(format!("{what}: \"points\" must be at least 1")));
        }
        let c = self.completion();
        let ok = match c.mode {
            CompletionMode::View => matches!(self.kind, ModuleKind::Article | ModuleKind::Video),
            CompletionMode::Score => matches!(self.kind, ModuleKind::Quiz | ModuleKind::Html),
            CompletionMode::Reported => self.kind == ModuleKind::Html,
            CompletionMode::Graded => self.kind == ModuleKind::Printable,
            CompletionMode::Manual => true,
        };
        if !ok {
            return Err(Error::msg(format!("{what}: completion mode {:?} doesn't apply to {:?} modules", c.mode, self.kind).to_lowercase()));
        }
        if let Some(p) = c.pass {
            if !matches!(c.mode, CompletionMode::Score | CompletionMode::Graded) || !(0.0..=1.0).contains(&p) {
                return Err(Error::msg(format!("{what}: \"pass\" must be between 0 and 1, with mode \"score\" or \"graded\"")));
            }
        }
        Ok(())
    }

    /// Where the package zip is, for a module that has one.
    pub fn package_location(&self, base: Option<&Location>) -> Option<Result<Location>> {
        self.package.as_ref().map(|p| Location::parse(p.url.trim(), base))
    }

    /// The entry as a location (for modules without a package). `external`
    /// modules must be web pages.
    pub fn entry_location(&self, base: Option<&Location>) -> Result<Location> {
        let loc = Location::parse(self.entry.trim(), base)?;
        if self.kind == ModuleKind::External && !matches!(loc, Location::Remote(_)) {
            return Err(Error::msg(format!("{} is an external module, so its entry must be a web address", self.title)));
        }
        Ok(loc)
    }
}

/// What the UI gets: display-ready URLs and the effective completion rule.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleView {
    /// `<sourceId>:<moduleId>`, unique across catalogs.
    pub id: String,
    pub source_id: String,
    pub module_id: String,
    pub title: String,
    #[serde(rename = "type")]
    pub kind: ModuleKind,
    /// The entry's location, or for a packaged module its path in the zip.
    pub entry: Option<String>,
    /// The package zip's location, for a packaged module.
    pub package: Option<String>,
    pub package_size: Option<u64>,
    /// Why the entry can't be used, if it can't.
    pub entry_error: Option<String>,
    pub version: String,
    pub description: String,
    pub subject: Option<String>,
    pub ages: Option<String>,
    pub tags: Vec<String>,
    pub estimated_minutes: Option<u32>,
    pub author: Option<String>,
    pub icon: Option<String>,
    pub banner: Option<String>,
    pub featured: bool,
    pub completion: Completion,
    /// `<sourceId>:<courseId>` of the course it's in, if any.
    pub course_id: Option<String>,
    /// Printables: whether there's an answer key (its location isn't sent:
    /// students get this view too).
    pub has_answer_key: bool,
    pub points: Option<u32>,
    pub course_title: Option<String>,
}

impl ModuleView {
    pub fn from_module(m: &Module, base: Option<&Location>, source_id: &str) -> Self {
        let (entry, package) = match m.package_location(base) {
            Some(Ok(p)) => (Ok(Location::Local(m.entry.trim().into())), Some(p.display())),
            Some(Err(e)) => (Err(e), None),
            None => (m.entry_location(base), None),
        };
        ModuleView {
            id: key(source_id, &m.id),
            source_id: source_id.to_string(),
            module_id: m.id.clone(),
            title: m.title.clone(),
            kind: m.kind,
            entry_error: entry.as_ref().err().map(|e| e.to_string()),
            entry: entry.ok().map(|l| l.display()),
            package,
            package_size: m.package.as_ref().and_then(|p| p.size),
            version: m.version.clone(),
            description: m.description.clone(),
            subject: m.subject.clone().filter(|s| !s.trim().is_empty()),
            ages: m.ages.clone().filter(|s| !s.trim().is_empty()),
            tags: m.tags.clone(),
            estimated_minutes: m.estimated_minutes,
            author: m.author.clone().filter(|s| !s.trim().is_empty()),
            icon: resolve_image(&m.icon, base),
            banner: resolve_image(&m.banner, base),
            featured: m.featured,
            completion: m.completion(),
            course_id: m.course.as_ref().map(|c| key(source_id, &c.id)),
            has_answer_key: m.answer_key.is_some(),
            points: m.points,
            course_title: m.course.as_ref().map(|c| c.title.clone()),
        }
    }
}

/// A module's key across catalogs: `<sourceId>:<moduleId>`.
pub fn key(source_id: &str, module_id: &str) -> String {
    crate::util::key(source_id, module_id)
}

#[cfg(test)]
mod tests {
    use crate::catalog::parse;

    use super::*;

    fn one(json: &str) -> Result<Module> {
        let c = parse(format!(r#"{{"modules":[{json}]}}"#).as_bytes())?;
        Ok(c.modules.into_iter().next().unwrap())
    }

    #[test]
    fn parses_the_doc_example() {
        let m = one(r#"{"id":"fractions-intro","title":"Introduction to fractions","type":"quiz","entry":"fractions/quiz.json",
            "subject":"Math","ages":"8-10","estimatedMinutes":10,"completion":{"mode":"score","pass":0.7}}"#).unwrap();
        assert_eq!(m.kind, ModuleKind::Quiz);
        assert_eq!(m.completion(), Completion { mode: CompletionMode::Score, pass: Some(0.7) });
        let base = Location::parse("https://cdn.example.com/learn/catalog.json", None).unwrap();
        let v = ModuleView::from_module(&m, Some(&base), "s1");
        assert_eq!(v.id, "s1:fractions-intro");
        assert_eq!(v.entry.as_deref(), Some("https://cdn.example.com/learn/fractions/quiz.json"));
    }

    #[test]
    fn completion_defaults_by_type() {
        let mode = |t: &str| one(&format!(r#"{{"id":"a","title":"A","type":"{t}","entry":"https://x/a"}}"#)).unwrap().completion().mode;
        assert_eq!(mode("article"), CompletionMode::View);
        assert_eq!(mode("video"), CompletionMode::View);
        assert_eq!(mode("quiz"), CompletionMode::Score);
        assert_eq!(mode("html"), CompletionMode::Reported);
        assert_eq!(mode("external"), CompletionMode::Manual);
    }

    #[test]
    fn rejects_bad_modules() {
        assert!(one(r#"{"id":"a","title":"A","type":"podcast","entry":"x"}"#).is_err(), "unknown type");
        assert!(one(r#"{"id":"a","title":" ","type":"article","entry":"x"}"#).is_err(), "blank title");
        assert!(one(r#"{"id":"a","title":"A","type":"article","entry":""}"#).is_err(), "blank entry");
        assert!(one(r#"{"id":"a","title":"A","type":"article","entry":"x","completion":{"mode":"score"}}"#).is_err());
        assert!(one(r#"{"id":"a","title":"A","type":"quiz","entry":"x","completion":{"mode":"score","pass":70}}"#).is_err());
        assert!(one(r#"{"id":"a:b","title":"A","type":"article","entry":"x"}"#).is_err(), "bad id");
        assert!(parse(br#"{"modules":[{"id":"a","title":"A","type":"article","entry":"x"},{"id":"a","title":"B","type":"video","entry":"y"}]}"#).is_err());
    }

    #[test]
    fn printables() {
        let m = one(r#"{"id":"w","title":"W","type":"printable","entry":"w.pdf","answerKey":"w-key.PDF","points":10}"#).unwrap();
        assert_eq!(m.completion(), Completion { mode: CompletionMode::Graded, pass: None });
        let v = ModuleView::from_module(&m, None, "s");
        assert!(v.has_answer_key && v.points == Some(10));
        assert!(serde_json::to_string(&v).unwrap().find("w-key").is_none(), "the key's location isn't in the view");
        assert!(one(r#"{"id":"w","title":"W","type":"printable","entry":"w.png","completion":{"mode":"graded","pass":0.7}}"#).is_ok());
        assert!(one(r#"{"id":"w","title":"W","type":"printable","entry":"w.pdf","completion":{"mode":"manual"}}"#).is_ok());
        assert!(one(r#"{"id":"w","title":"W","type":"printable","entry":"w.exe"}"#).is_err(), "not a document");
        assert!(one(r#"{"id":"w","title":"W","type":"printable","entry":"w.pdf","answerKey":"k.sh"}"#).is_err());
        assert!(one(r#"{"id":"w","title":"W","type":"printable","entry":"w.pdf","points":0}"#).is_err());
        assert!(one(r#"{"id":"a","title":"A","type":"article","entry":"a.md","answerKey":"k.pdf"}"#).is_err(), "key on a non-printable");
        assert!(one(r#"{"id":"a","title":"A","type":"quiz","entry":"q.json","completion":{"mode":"graded"}}"#).is_err());
    }

    #[test]
    fn external_modules_must_be_web_pages() {
        let m = one(r#"{"id":"a","title":"A","type":"external","entry":"page.html"}"#).unwrap();
        let local = Location::parse("/tmp/catalog.json", None).unwrap();
        let v = ModuleView::from_module(&m, Some(&local), "s");
        assert!(v.entry.is_none() && v.entry_error.is_some());
    }
}
